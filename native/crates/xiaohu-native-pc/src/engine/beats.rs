//! Whose turn it is in which frame: the light caches, the gathering of the light around and the fog (`XIAOHU_NATIVE_PC_BEATS_APART=1`, the part `beats_apart`;
//! off until a run has shown that frames are more even with it).
//!
//! [`super::probe_rest`], [`super::gather_rest`] and [`super::fog_rest`] each do 30 times a second what the title does in every frame, so at 60 frames a second
//! each rests in every other one. The first two were meant to take turns: the one counts a period from the last frame in which it had to run, the other a
//! period and a half. That holds while both last had to in the same frame. Behind a load they do not: in five runs of the parking save (1 Jan 2027) the gathering
//! went on 18 to 28 frames before the caches. And in play a turn of the view makes the gathering run but not the caches, and a lamp near by the caches but not
//! the gathering. From then on it is chance whether they fall into the same frame, and a dear frame then follows a cheap one. One frame of more than 25 ms puts
//! it right, as all have to run in it.
//!
//! **How.** With the part all go by one period that never moves: the caches' turns lie at its beginning, the gathering's in its middle ([`HALF_US`]), and the
//! fog's with the gathering's. Whoever had to run has its next turn at its next place that is half a period away or more ([`next_place`]), so after 17 to 50 ms.
//! Over 60 frames a second no frame then has both, and under 60 no more than there have to be.
//!
//! The reflections keep their own count: what rests of them is a tenth of a millisecond.
//!
//! The line `the beats:` counts with the part and without it, so that a run says what there was to win.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::*};
use std::time::Instant;

use super::parts::BEATS_APART;
use super::probe_rest::Step;
use super::water_rest::PERIOD_US;

/// The middle of the period.
pub(super) const HALF_US: u64 = 16_667;

/// One clock for all of them (microseconds).
pub(super) fn now_us() -> u64 {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    BEGAN.get_or_init(Instant::now).elapsed().as_micros() as u64
}

/// Whether all go by one period just now.
pub(super) fn common() -> bool {
    BEATS_APART.on()
}

/// The first time at `place` in a period that is half a period or more from now.
pub(super) fn next_place(now_us: u64, place_us: u64) -> u64 {
    let (from, place) = (now_us + HALF_US - 1, place_us % PERIOD_US);
    place + from.saturating_sub(place).div_ceil(PERIOD_US) * PERIOD_US
}

// ---------------------------------------------------------------------------
// The count.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub(super) enum Who {
    Fog,
    Caches,
    Gather,
}

/// Of a frame, two bits for each [`Who`]: it ran, and it was free to rest.
const RAN: u8 = 1;
const FREE: u8 = 2;

fn bits(who: Who, step: Step) -> u8 {
    let ran = if step == Step::Rests { 0 } else { RAN };
    let free = if matches!(step, Step::Rests | Step::Due) { FREE } else { 0 };
    (ran | free) << (2 * who as u8)
}

/// What a frame counts as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Had {
    /// One of the two had to run, or is not there.
    Bound,
    Neither,
    One,
    Both,
}

fn had(frame: u8) -> Had {
    let of = |who: Who| (frame >> (2 * who as u8)) & 3;
    let (caches, gather) = (of(Who::Caches), of(Who::Gather));
    if (caches & gather & FREE) == 0 {
        return Had::Bound;
    }
    match (caches & RAN) + (gather & RAN) {
        0 => Had::Neither,
        1 => Had::One,
        _ => Had::Both,
    }
}

/// Whether the fog was made at its turn in the frame, and then whether the caches ran in it too.
fn fog(frame: u8) -> Option<bool> {
    ((frame & 3) == (RAN | FREE)).then_some(((frame >> (2 * Who::Caches as u8)) & RAN) != 0)
}

static FRAME: AtomicU8 = AtomicU8::new(0);
/// Since the last line: frames by [`Had`]; those in which the fog was made at its turn, and of them those with the caches.
static FRAMES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static FOGS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// What one of them does in the frame that begins. (The title asks in the order of [`Who`], on one thread; the gathering is the last.)
pub(super) fn chose(who: Who, step: Step) {
    let frame = FRAME.load(Relaxed) | bits(who, step);
    if !matches!(who, Who::Gather) {
        return FRAME.store(frame, Relaxed);
    }
    FRAME.store(0, Relaxed);
    FRAMES[had(frame) as usize].fetch_add(1, Relaxed);
    if let Some(beside) = fog(frame) {
        FOGS[0].fetch_add(1, Relaxed);
        FOGS[1].fetch_add(beside.into(), Relaxed);
    }
}

/// For the log: in how many frames since the last time the two fell together.
pub(crate) fn line() -> Option<String> {
    told(FRAMES.each_ref().map(|n| n.swap(0, Relaxed)), FOGS.each_ref().map(|n| n.swap(0, Relaxed)))
}

fn told([bound, neither, one, both]: [u64; 4], [fogs, beside]: [u64; 2]) -> Option<String> {
    let free = neither + one + both;
    (free > 0).then(|| {
        let fog = if fogs > 0 { format!("; the fog was made at its turn in {fogs}, {beside} of them with the caches") } else { String::new() };
        format!(
            "the beats: of {free} frames in which the light caches and the gathering were both free to rest {both} had both, {one} one of them and {neither} neither \
             ({bound} more in which one had to run){fog}"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::super::probe_rest::{Beat, Change};
    use super::*;

    /// The caches, the gathering and the fog over `frames` of `frame_us`; `has_to(n)`: whether each has to run in this one. The frames by [`Had`], and in how
    /// many the fog was made, and with the caches.
    fn plays(frame_us: u64, frames: u64, common: bool, has_to: impl Fn(u64) -> [bool; 3]) -> ([u64; 4], [u64; 2]) {
        let mut beats = [Beat::new(0), Beat::new(HALF_US), Beat::placed(0, HALF_US)];
        let (mut counts, mut fogs) = ([0; 4], [0; 2]);
        for n in 1..frames {
            let now = n * frame_us;
            let mut frame = 0;
            for ((beat, must), who) in beats.iter_mut().zip(has_to(n)).zip([Who::Caches, Who::Gather, Who::Fog]) {
                beat.frame(now, false);
                frame |= bits(who, beat.choose_in(now, true, Change::Nothing, must, common));
            }
            if now > 5_000_000 {
                counts[had(frame) as usize] += 1;
                if let Some(beside) = fog(frame) {
                    fogs[0] += 1;
                    fogs[1] += u64::from(beside);
                }
            }
        }
        (counts, fogs)
    }

    #[test]
    fn a_place_is_half_a_period_away_or_more_and_never_one_and_a_half() {
        for now in (0..200_000).step_by(37) {
            for place in [0, HALF_US] {
                let next = next_place(now, place);
                assert_eq!(next % PERIOD_US, place, "{now}");
                assert!((HALF_US - 1..HALF_US + PERIOD_US).contains(&(next - now)), "{now} {place}: {next}");
            }
        }
    }

    /// As in the parking save: the gathering goes on some frames before the caches, and nobody has to run any more.
    #[test]
    fn with_the_part_a_load_does_not_bring_them_together() {
        let load = |lead: u64| move |n: u64| [n < 200 + lead, n < 200, n < 200];
        for lead in 0..40 {
            for frame_us in [16_260, 16_600, 13_333, 11_111] {
                let ([_, _, one, both], [fogs, beside]) = plays(frame_us, 2_000, true, load(lead));
                assert!(both <= one / 50, "{lead}, {frame_us}: {both} with both, {one} with one");
                assert!(fogs > 100 && beside <= fogs / 50, "{lead}, {frame_us}: {beside} of {fogs} fogs with the caches");
            }
        }
        // And without it there is a lead with which they run in the same frames nearly always.
        let worst = (0..40).map(|lead| plays(16_667, 2_000, false, load(lead)).0[Had::Both as usize]).max();
        assert!(worst > Some(700), "{worst:?}");
    }

    /// In play the one or the other has to run now and then.
    #[test]
    fn with_the_part_lamps_and_turns_of_the_view_do_not_either() {
        let has_to = |n: u64| [n % 97 == 0, n % 131 < 20, false];
        let (apart, _) = plays(16_260, 20_000, true, has_to);
        let (chance, _) = plays(16_260, 20_000, false, has_to);
        assert!(apart[Had::Both as usize] * 20 < chance[Had::Both as usize], "{apart:?} {chance:?}");
    }

    /// Under 60 frames a second some have to have both, and none then has neither.
    #[test]
    fn under_sixty_no_more_have_both_than_must() {
        for frame_us in [18_000, 20_000, 23_000] {
            let ([_, neither, one, both], _) = plays(frame_us, 4_000, true, |_| [false; 3]);
            let must = 2.0 * frame_us as f64 / PERIOD_US as f64 - 1.0;
            let have = both as f64 / (neither + one + both) as f64;
            assert!((have - must).abs() < 0.03 && neither <= one / 50, "{frame_us}: {have} {must} {neither}");
        }
    }

    /// Each still runs 30 times a second, and waits no longer than the gathering may today.
    #[test]
    fn with_the_part_nobody_rests_more() {
        for frame_us in [8_333, 11_111, 16_260, 16_667, 20_000] {
            for place in [0, HALF_US] {
                // (From the third second on: the first two are calm, as behind a load.)
                let (mut beat, mut ran, mut last, mut longest) = (Beat::new(place), 0, 0, 0);
                let frames = 23_000_000 / frame_us;
                for n in 1..frames {
                    let now = n * frame_us;
                    beat.frame(now, false);
                    if beat.choose_in(now, true, Change::Nothing, n % 173 == 0, true) != Step::Rests {
                        ran += u64::from(now > 3_000_000);
                        longest = longest.max(now - last);
                        last = now;
                    }
                }
                assert!((595..=605 + 2 * frames / 173).contains(&ran), "{frame_us} {place}: {ran}");
                assert!(longest < HALF_US + PERIOD_US + frame_us, "{frame_us} {place}: {longest}");
            }
        }
    }

    #[test]
    fn the_line_is_there_only_where_both_may_rest() {
        assert_eq!(told([300, 0, 0, 0], [0, 0]), None);
        let line = told([10, 5, 280, 5], [140, 2]).unwrap();
        assert!(line.contains("of 290 frames") && line.contains("5 had both, 280 one") && line.ends_with("in 140, 2 of them with the caches"), "{line}");
        assert_eq!([had(0), had(bits(Who::Caches, Step::Calm) | bits(Who::Gather, Step::Due))], [Had::Bound; 2]);
    }
}
