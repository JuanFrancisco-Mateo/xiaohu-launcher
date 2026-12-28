//! The convolution of [`super::convolver`] with its numbers laid out for the sum, which is most of the work (`XIAOHU_NATIVE_SOUND_TILES`, on; `0`: as
//! it was).
//!
//! A response of five seconds is two million floats, and as many are kept of the sound. Here the same 32 points of all parts lie one after the other
//! ([`Tile`]): the sum of those points stays in the processor's registers from the first part to the last, the memory is read from front to back, and
//! points a part has nothing at are passed over. NOTICE#11 measured 0.26 ms a block before and 0.11 after, with a long response. The sums are made in
//! another order, so an echo differs from the other form's in the last bits of its samples.
//!
//! From NOTICE#11 (GPL-3.0-or-later); the tiles came there from NOTICE#05 (GPL-3.0-or-later).
use std::arch::x86_64::*;

use super::convolver::{BLOCK, PART, POINTS, Parts, SCALE, SILENCE, transform};

type Spectrum = [f32; PART];

/// So many points lie together, and so many times that a part has.
const TILE: usize = 32;
const TILES: usize = BLOCK / TILE;

/// Some neighbouring points of one part.
#[repr(C, align(256))]
#[derive(Clone, Copy)]
struct Tile {
    real: [f32; TILE],
    imaginary: [f32; TILE],
}

const NOTHING: Tile = Tile { real: [0.0; TILE], imaginary: [0.0; TILE] };

#[derive(Default)]
pub struct Tiled {
    /// The response: the first tile of every part, then the second of every part, and so on; and which tiles of a part have something in them, a bit for
    /// each.
    response: Vec<Tile>,
    filled: Vec<u32>,
    /// The spectra of the last blocks, one for each part, laid out as the response, and whether there was a sound in each.
    spectra: Vec<Tile>,
    heard: Vec<bool>,
    /// Which of them is the last block's. The one before it comes after it, and so on around: as the parts of the response do.
    newest: usize,
    /// The blocks that count for the next echo: where each is, and the part of the response as old as it.
    pairs: Vec<[usize; 2]>,
    /// Room to work in.
    parts: Option<Box<[Parts; 2]>>,
}

impl Tiled {
    /// Before the first block for a `response`, of which nothing is needed after this: nothing has been heard yet.
    pub fn begin(&mut self, response: &[Spectrum]) {
        let count = response.len();
        // (The memory stays: the next response here has room in it.)
        self.response.clear();
        self.response.resize(count * TILES, NOTHING);
        // (What was heard before is never looked at: nothing of it counts as heard.)
        self.spectra.resize(self.spectra.len().max(count * TILES), NOTHING);
        self.filled.clear();
        for (part, spectrum) in response.iter().enumerate() {
            let mut filled = 0;
            for (at, points) in spectrum.chunks_exact(2 * TILE).enumerate() {
                if points.iter().any(|&x| x != 0.0) {
                    filled |= 1 << at;
                    let tile = &mut self.response[at * count + part];
                    for (point, pair) in points.chunks_exact(2).enumerate() {
                        (tile.real[point], tile.imaginary[point]) = (pair[0], pair[1]);
                    }
                }
            }
            self.filled.push(filled);
        }
        self.heard.clear();
        self.heard.resize(count, false);
        self.newest = 0;
        self.pairs.reserve(count);
    }

    /// The echo of all blocks so far for the time of the block `sound`; from the first sample to the last its strength goes from the first of `gains` to
    /// the second.
    #[target_feature(enable = "avx2,fma")]
    pub fn block(&mut self, sound: &[f32; BLOCK], gains: [f32; 2]) -> &[f32; BLOCK] {
        let Tiled { response, filled, spectra, heard, newest, pairs, parts } = self;
        let [parts, spare] = &mut **parts.get_or_insert_with(|| Box::new([[[0.0; POINTS]; 2]; 2]));
        let count = heard.len();
        *newest = (*newest + count.saturating_sub(1)) % count.max(1);
        let [real, imaginary] = parts;
        imaginary.fill(0.0);
        real[BLOCK..].fill(0.0);
        for (to, &sample) in real.iter_mut().zip(sound) {
            // (What is not a number would stay in the echo for as long as the response is.)
            *to = if sample.is_finite() && sample.abs() > SILENCE { sample } else { 0.0 };
        }
        // The tiles the response has something in at all: the others of the sound are never needed.
        let ever = filled.iter().fold(0, |all, one| all | one);
        if let Some(heard) = heard.get_mut(*newest) {
            *heard = real[..BLOCK].iter().any(|&sample| sample != 0.0);
            if *heard {
                transform(parts, spare);
                for at in (0..TILES).filter(|at| ever >> at & 1 != 0) {
                    let tile = &mut spectra[at * count + *newest];
                    tile.real.copy_from_slice(&parts[0][at * TILE..][..TILE]);
                    tile.imaginary.copy_from_slice(&parts[1][at * TILE..][..TILE]);
                }
            }
        }
        pairs.clear();
        pairs.extend((*newest..count).chain(0..*newest).enumerate().filter(|&(part, at)| heard[at] && filled[part] != 0).map(|(part, at)| [at, part]));
        let now = pairs.iter().fold(0, |all, &[_, part]| all | filled[part]);
        if now == 0 {
            spare[1].fill(0.0);
            return spare[1].first_chunk().expect("a block is half the points");
        }
        // Backwards, with real and imaginary parts in each other's places. The sound is real, so the upper half of its spectrum mirrors the lower.
        let [imaginary, real] = parts;
        for at in 0..TILES {
            let sum = if now >> at & 1 != 0 {
                let of = at * count..(at + 1) * count;
                add_products(&spectra[of.clone()], &response[of], pairs, filled, at)
            } else {
                NOTHING
            };
            real[at * TILE..][..TILE].copy_from_slice(&sum.real);
            imaginary[at * TILE..][..TILE].copy_from_slice(&sum.imaginary);
        }
        (real[BLOCK], imaginary[BLOCK]) = (0.0, 0.0);
        for at in 1..BLOCK {
            (real[POINTS - at], imaginary[POINTS - at]) = (real[at], -imaginary[at]);
        }
        transform(parts, spare);
        let echo: &mut [f32; BLOCK] = spare[1].first_chunk_mut().expect("a block is half the points");
        let step = (gains[1] - gains[0]) / BLOCK as f32;
        for (at, (to, &sample)) in echo.iter_mut().zip(&parts[1][BLOCK..]).enumerate() {
            *to = sample * SCALE * (gains[0] + step * at as f32);
        }
        echo
    }
}

/// The sum of the products of the sound's spectra and the parts of the response as old as they are, at the points of tile `at`. Of both, `sound` and
/// `response` are the tiles of these points.
#[target_feature(enable = "avx2,fma")]
fn add_products(sound: &[Tile], response: &[Tile], pairs: &[[usize; 2]], filled: &[u32], at: usize) -> Tile {
    const EIGHTS: usize = TILE / 8;
    let (mut real, mut imaginary) = ([_mm256_setzero_ps(); EIGHTS], [_mm256_setzero_ps(); EIGHTS]);
    for &[then, part] in pairs {
        if filled[part] >> at & 1 == 0 {
            continue;
        }
        let (x, y) = (&sound[then], &response[part]);
        for eight in 0..EIGHTS {
            let of = |from: &[f32; TILE]| {
                // SAFETY: eight floats of the 32.
                unsafe { _mm256_loadu_ps(from.as_ptr().add(8 * eight)) }
            };
            let (xr, xi, yr, yi) = (of(&x.real), of(&x.imaginary), of(&y.real), of(&y.imaginary));
            real[eight] = _mm256_fnmadd_ps(xi, yi, _mm256_fmadd_ps(xr, yr, real[eight]));
            imaginary[eight] = _mm256_fmadd_ps(xi, yr, _mm256_fmadd_ps(xr, yi, imaginary[eight]));
        }
    }
    let mut sum = NOTHING;
    for eight in 0..EIGHTS {
        // SAFETY: as above.
        unsafe {
            _mm256_storeu_ps(sum.real.as_mut_ptr().add(8 * eight), real[eight]);
            _mm256_storeu_ps(sum.imaginary.as_mut_ptr().add(8 * eight), imaginary[eight]);
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::super::convolver::testing::spectra;
    use super::*;
    use crate::xma::testing::Dice;

    fn noise(dice: &mut Dice) -> f32 {
        dice.below(2001) as f32 / 1000.0 - 1.0
    }

    /// Sample by sample: what the echo is by definition, twice as strong (see [`SCALE`]).
    fn slowly(sound: &[f32], response: &[f32]) -> Vec<f32> {
        let echo = |at: usize| (0..response.len().min(at + 1)).map(|age| sound[at - age] as f64 * response[age] as f64).sum::<f64>();
        (0..sound.len()).map(|at| (2.0 * echo(at)) as f32).collect()
    }
    /// A sound of `blocks` blocks. (Every sample twice, so that nothing is at the highest point of its spectrum, which the engine leaves out.)
    fn sound(dice: &mut Dice, blocks: usize) -> Vec<f32> {
        (0..blocks * BLOCK / 2).flat_map(|_| [noise(dice); 2]).collect()
    }
    fn echo(convolver: &mut Tiled, sound: &[f32], gains: [f32; 2]) -> Vec<f32> {
        let blocks = sound.as_chunks().0.iter();
        // SAFETY: the tests need such a processor, as the game does.
        blocks.flat_map(|block| unsafe { *convolver.block(block, gains) }).collect()
    }
    fn close(a: &[f32], b: &[f32], most: f32) {
        assert_eq!(a.len(), b.len());
        for (at, (a, b)) in a.iter().zip(b).enumerate() {
            assert!((a - b).abs() < most, "sample {at}: {a} is not {b}");
        }
    }

    #[test]
    fn the_echo_is_the_slow_convolutions() {
        let mut dice = Dice(8);
        // Longer than the response, so that the oldest blocks are written over, and with a length that is no whole number of blocks.
        let (sound, response) =
            (sound(&mut dice, 9), (0..3 * BLOCK + 77).map(|at| noise(&mut dice) * (-(at as f32) / 900.0).exp()).collect::<Vec<_>>());
        let parts = spectra(&response);
        assert_eq!(parts.len(), 5);
        let mut convolver = Tiled::default();
        convolver.begin(&parts);
        let whole = slowly(&sound, &response);
        close(&echo(&mut convolver, &sound, [1.0; 2]), &whole, 2e-3);
        // Used again, for a shorter response: nothing is left of the first.
        let short = spectra(&response[..1500]);
        convolver.begin(&short);
        close(&echo(&mut convolver, &sound, [1.0; 2]), &slowly(&sound, &response[..1500]), 2e-3);
    }

    /// Rooms of the game's have parts without high tones, and parts with nothing at all.
    #[test]
    fn points_with_nothing_in_the_response_are_left_out_and_nothing_else_is() {
        let mut dice = Dice(11);
        let mut parts = spectra(&(0..6 * BLOCK).map(|_| noise(&mut dice)).collect::<Vec<_>>());
        parts[0].fill(0.0);
        parts[3].fill(-0.0);
        parts[2][700..].fill(0.0);
        parts[5][..128].fill(0.0);
        let mut sound = sound(&mut dice, 12);
        // The third block is silent: there is a gap in the pairs too.
        sound[2 * BLOCK..3 * BLOCK].fill(0.0);
        let mut convolver = Tiled::default();
        convolver.begin(&parts);
        assert_eq!((convolver.filled[0], convolver.filled[2], convolver.filled[3], convolver.filled[5]), (0, 0x7FF, 0, !3));
        let echo = echo(&mut convolver, &sound, [1.0; 2]);
        // The same by definition, point by point, from the spectra of the blocks with silence behind them.
        // SAFETY: the tests need such a processor, as the game does.
        let transform = |x: &mut Parts| unsafe { transform(x, &mut Box::new([[0.0; POINTS]; 2])) };
        let blocks: Vec<Box<Parts>> = (sound.chunks_exact(BLOCK))
            .map(|block| {
                let mut x = Box::new([[0.0; POINTS]; 2]);
                x[0][..BLOCK].copy_from_slice(block);
                transform(&mut x);
                x
            })
            .collect();
        for now in 0..blocks.len() {
            let mut sum = Box::new([[0.0; POINTS]; 2]);
            for (part, x) in parts.iter().zip(blocks[..=now].iter().rev()) {
                for point in 0..BLOCK {
                    let (xr, xi, yr, yi) = (x[0][point], x[1][point], part[2 * point], part[2 * point + 1]);
                    let (real, imaginary) = (xr * yr - xi * yi, xr * yi + xi * yr);
                    // (The places of the two are changed, to go backwards.)
                    for (at, real, imaginary) in [(point, real, imaginary), (POINTS - point, real, -imaginary)].into_iter().take(if point == 0 { 1 } else { 2 }) {
                        sum[1][at] += real;
                        sum[0][at] += imaginary;
                    }
                }
            }
            transform(&mut sum);
            let wanted: Vec<f32> = sum[1][BLOCK..].iter().map(|x| x * SCALE).collect();
            close(&echo[now * BLOCK..][..BLOCK], &wanted, 2e-3);
        }
    }

    #[test]
    fn the_strength_goes_from_one_to_the_other_within_a_block() {
        let mut dice = Dice(9);
        let sound = sound(&mut dice, 1);
        let parts = spectra(&[0.5]);
        let mut convolver = Tiled::default();
        convolver.begin(&parts);
        let wanted: Vec<f32> = sound.iter().enumerate().map(|(at, x)| x * (0.25 + 0.5 * at as f32 / BLOCK as f32)).collect();
        close(&echo(&mut convolver, &sound, [0.25, 0.75]), &wanted, 1e-5);
    }

    #[test]
    fn silence_and_what_is_no_number_leave_nothing_behind() {
        let mut dice = Dice(10);
        let parts = spectra(&(0..2 * BLOCK).map(|_| noise(&mut dice)).collect::<Vec<_>>());
        let mut convolver = Tiled::default();
        convolver.begin(&parts);
        let mut strange = sound(&mut dice, 1);
        strange[7] = f32::NAN;
        strange[8] = f32::INFINITY;
        strange[9] = 1e-30;
        assert!(echo(&mut convolver, &strange, [1.0; 2]).iter().all(|x| x.is_finite()));
        // As long as the response reaches, and then nothing, not even something small.
        let after = echo(&mut convolver, &[0.0; 4 * BLOCK], [1.0; 2]);
        assert!(after[..2 * BLOCK].iter().any(|&x| x != 0.0) && after[2 * BLOCK..].iter().all(|&x| x == 0.0));
        // No response at all is no echo.
        convolver.begin(&[]);
        assert!(echo(&mut convolver, &strange, [1.0; 2]).iter().all(|&x| x == 0.0));
    }

    /// Both forms side by side, as a room has them: with gaps in the sound, and a response that is used after another one.
    #[test]
    fn it_is_the_echo_of_the_other_form() {
        use super::super::convolver::Convolver;
        let mut dice = Dice(12);
        let (mut tiled, mut plain) = (Tiled::default(), Convolver::new());
        for blocks in [7, 3] {
            let response = spectra(&(0..blocks * BLOCK - 5).map(|_| noise(&mut dice)).collect::<Vec<_>>());
            let mut sound = sound(&mut dice, 11);
            sound[4 * BLOCK..5 * BLOCK].fill(0.0);
            tiled.begin(&response);
            plain.begin(response.len());
            for block in sound.as_chunks().0 {
                // SAFETY: the tests need such a processor, as the game does.
                let (a, b) = unsafe { (*tiled.block(block, [0.5, 1.0]), *plain.block(&response, block, [0.5, 1.0])) };
                close(&a, &b, 2e-3);
            }
        }
    }
}
