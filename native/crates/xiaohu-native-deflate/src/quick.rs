//! A quick unpacker for the processor, and the packer for it: LZ4's block format, after its public description (Yann Collet, `doc/lz4_Block_format.md` of lz4/lz4). The code is
//! our own.
//!
//! What is packed is a row of sequences: a byte that says how many bytes come as they are and how long the copy behind them is, those bytes, and from how far
//! back the copy comes (two bytes, up to 65,535). Nothing is said in fewer than eight bits, so it packs worse than DEFLATE and unpacks several times as fast.
//!
//! Packing is done once and ahead of time, and may take its time: for each place the longest copy there is, and of all ways to put those together the one with the fewest bytes.
//! Unpacking is as quick for it, or quicker. How long what comes out is has to be known.

/// What is packed makes no sense, or is of another length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wrong;

/// The shortest copy, and from how far back one may come.
const LEAST: usize = 4;
const BACK: usize = 65_535;
/// The last bytes are never part of a copy, and no copy begins so near the end: other unpackers count on that.
const LAST: usize = 5;
const NEAR: usize = 12;

fn four(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..at + 4).map(|four| u32::from_le_bytes([four[0], four[1], four[2], four[3]]))
}

/// How many bytes from `there` on are the same as from `at` on, up to `most`. (`there` is before `at`, and `at + most` within all of them.)
fn alike(bytes: &[u8], there: usize, at: usize, most: usize) -> usize {
    let (one, other) = (&bytes[there..there + most], &bytes[at..at + most]);
    let eight = |bytes: &[u8]| u64::from_le_bytes(std::array::from_fn(|n| bytes[n]));
    let mut same = 0;
    for (a, b) in one.chunks_exact(8).zip(other.chunks_exact(8)) {
        let differs = eight(a) ^ eight(b);
        if differs != 0 {
            return same + differs.trailing_zeros() as usize / 8;
        }
        same += 8;
    }
    same + one[same..].iter().zip(&other[same..]).take_while(|(a, b)| a == b).count()
}

/// Packs. (Its tables, some megabytes for what is long: one for each thread.)
pub struct Packer {
    /// The last place with such four bytes, by a key of them, and for each place the one before it. (As one more than it is: nought is nothing.)
    head: Vec<u32>,
    before: Vec<u32>,
    /// Of each place in the block in hand: the longest copy for it, how long and from how far back; how many bytes all takes from there on; and how long the copy is that is made
    /// there. (Nought: none.)
    found: Vec<(u32, u16)>,
    costs: Vec<u32>,
    takes: Vec<u32>,
}

impl Default for Packer {
    fn default() -> Packer {
        Packer { head: vec![0; 1 << Self::BITS], before: vec![0; BACK + 1], found: Vec::new(), costs: Vec::new(), takes: Vec::new() }
    }
}

impl Packer {
    const BITS: u32 = 16;
    /// So many places with the same four bytes are looked at, and none any more once there is a copy as long as this. (Of real textures 12 keep one byte in a hundred more than 96
    /// do, and most of the time goes into these looks.)
    const LOOKS: usize = 16;
    const ENOUGH: usize = 512;
    /// A copy may be made shorter than it could be, for the sake of the next one. One that is no longer than this is tried in each length, a longer one only as a whole.
    const EACH: usize = 128;
    /// What is put together at once. (The copies of one block end with it; they may come from the one before.)
    const BLOCK: usize = 256 << 10;

    fn key(four: u32) -> usize {
        (four.wrapping_mul(0x9E37_79B1) >> (32 - Self::BITS)) as usize
    }

    /// Notes what stands at `at`.
    fn note(&mut self, bytes: &[u8], at: usize) {
        if let Some(four) = four(bytes, at) {
            let key = Self::key(four);
            self.before[at & BACK] = self.head[key];
            self.head[key] = at as u32 + 1;
        }
    }

    /// A longer copy for what is at `at` than `best`, if there is one, up to `most` bytes: how long, and from how far back.
    fn longest(&self, bytes: &[u8], at: usize, most: usize, mut best: (usize, usize)) -> (usize, usize) {
        let Some(wanted) = four(bytes, at) else { return best };
        let mut place = self.head[Self::key(wanted)] as usize;
        for _ in 0..Self::LOOKS {
            if best.0 >= most.min(Self::ENOUGH) {
                break;
            }
            let Some(there) = place.checked_sub(1).filter(|&there| there < at && at - there <= BACK) else { break };
            if bytes[there + best.0] == bytes[at + best.0] {
                let long = alike(bytes, there, at, most);
                if long > best.0 && long >= LEAST {
                    best = (long, at - there);
                }
            }
            // (They become older with every step. Whatever says otherwise is no place any more.)
            let older = self.before[there & BACK] as usize;
            if older >= place {
                break;
            }
            place = older;
        }
        best
    }

    /// Finds the copies for a block, `from..upto`. None begins from `begins` on.
    fn look(&mut self, bytes: &[u8], from: usize, upto: usize, begins: usize) {
        self.found.clear();
        self.found.resize(upto - from, (0, 0));
        let mut last = (0, 0);
        for at in from..begins.min(upto) {
            // (What is one byte behind the beginning of a copy is one, too. Where one thing comes again and again that is nearly all the work.)
            let mut best = if last.0 > LEAST { (last.0 - 1, last.1) } else { (0, 0) };
            if best.0 < Self::ENOUGH {
                best = self.longest(bytes, at, upto - at, best);
            }
            self.note(bytes, at);
            if best.0 >= LEAST {
                self.found[at - from] = (best.0 as u32, best.1 as u16);
            }
            last = best;
        }
    }

    /// Of all ways to say a block of `n` bytes with these copies one with the fewest bytes, from its end to its beginning.
    fn choose(&mut self, n: usize) {
        self.costs.clear();
        self.costs.resize(n + 1, 0);
        self.takes.clear();
        self.takes.resize(n, 0);
        // How many bytes go as they are before the next copy.
        let mut plain = 0;
        for i in (0..n).rev() {
            let mut cost = self.costs[i + 1] + 1 + (beyond(plain + 1) - beyond(plain)) as u32;
            let mut take = 0;
            let long = self.found[i].0 as usize;
            for length in if long > Self::EACH { long..=long } else { LEAST..=long } {
                let with = self.costs[i + length] + 3 + beyond(length - LEAST) as u32;
                // (Of two as good the longer one: fewer steps to unpack. Bytes as they are cost no step of their own.)
                if with < cost || with == cost && take != 0 {
                    (cost, take) = (with, length);
                }
            }
            (self.costs[i], self.takes[i]) = (cost, take as u32);
            plain = if take == 0 { plain + 1 } else { 0 };
        }
    }

    /// Packs these bytes, at most four GiB of them. (It may become longer than they are: whoever calls keeps them as they are then.)
    pub fn pack(&mut self, bytes: &[u8]) -> Option<Vec<u8>> {
        u32::try_from(bytes.len()).ok()?;
        self.head.fill(0);
        let mut out = Vec::with_capacity(bytes.len() / 2 + 64);
        let (begins, end) = (bytes.len().saturating_sub(NEAR - 1), bytes.len().saturating_sub(LAST));
        // From `plain` on nothing is written yet.
        let (mut plain, mut from) = (0, 0);
        while from < begins {
            let upto = if begins - from <= Self::BLOCK { end } else { from + Self::BLOCK };
            self.look(bytes, from, upto, begins);
            self.choose(upto - from);
            let mut at = from;
            while at < upto {
                let long = self.takes[at - from] as usize;
                if long == 0 {
                    at += 1;
                    continue;
                }
                sequence(&mut out, &bytes[plain..at], Some((long, self.found[at - from].1)));
                at += long;
                plain = at;
            }
            from = upto;
        }
        sequence(&mut out, &bytes[plain..], None);
        Some(out)
    }
}

/// How many bytes of its own a length takes that does not fit into its half of a byte.
fn beyond(length: usize) -> usize {
    length.checked_sub(15).map_or(0, |rest| 1 + rest / 255)
}

/// What of a length does not fit into its half of a byte.
fn more(out: &mut Vec<u8>, length: usize) {
    if let Some(mut rest) = length.checked_sub(15) {
        while rest >= 255 {
            out.push(255);
            rest -= 255;
        }
        out.push(rest as u8);
    }
}

/// These bytes as they are, and a copy: how long, and from how far back.
fn sequence(out: &mut Vec<u8>, plain: &[u8], copy: Option<(usize, u16)>) {
    let long = copy.map_or(0, |(long, _)| long - LEAST);
    out.push((plain.len().min(15) << 4 | long.min(15)) as u8);
    more(out, plain.len());
    out.extend_from_slice(plain);
    if let Some((_, back)) = copy {
        out.extend_from_slice(&back.to_le_bytes());
        more(out, long);
    }
}

/// Bytes written at once where there is room behind them.
const WIDE: usize = 16;

/// A length whose half of a byte said 15 or less.
fn length(packed: &[u8], at: &mut usize, said: u8) -> Result<usize, Wrong> {
    let mut length = usize::from(said);
    if said == 15 {
        loop {
            let one = *packed.get(*at).ok_or(Wrong)?;
            *at += 1;
            length += usize::from(one);
            if one < 255 {
                break;
            }
        }
    }
    Ok(length)
}

/// Copies `n` bytes that begin `back` before `at` to `at`. They may be among those it writes. (All is within `out`.)
fn again(out: &mut [u8], at: usize, back: usize, n: usize) {
    let from = at - back;
    if back >= WIDE && n <= 2 * WIDE && at + 2 * WIDE <= out.len() {
        // (Two times sixteen are quicker than to ask how many there are.)
        for i in [0, WIDE] {
            out.copy_within(from + i..from + i + WIDE, at + i);
        }
    } else if back >= n {
        out.copy_within(from..from + n, at);
    } else {
        // What is there twice is there four times after the next step.
        let mut done = 0;
        while done < n {
            let some = (back + done).min(n - done);
            out.copy_within(from..from + some, at + done);
            done += some;
        }
    }
}

/// Unpacks what fills `out` exactly. (After an error there is anything in it.)
pub fn unpack(packed: &[u8], out: &mut [u8]) -> Result<(), Wrong> {
    let (mut at, mut to) = (0, 0);
    loop {
        let said = *packed.get(at).ok_or(Wrong)?;
        at += 1;
        let plain = length(packed, &mut at, said >> 4)?;
        if plain <= WIDE && at + WIDE <= packed.len() && to + WIDE <= out.len() {
            out[to..to + WIDE].copy_from_slice(&packed[at..at + WIDE]);
        } else {
            let from = packed.get(at..at + plain).ok_or(Wrong)?;
            out.get_mut(to..to + plain).ok_or(Wrong)?.copy_from_slice(from);
        }
        (at, to) = (at + plain, to + plain);
        if at == packed.len() {
            // The last one has no copy.
            return if to == out.len() { Ok(()) } else { Err(Wrong) };
        }
        let Some(&[low, high]) = packed.get(at..at + 2) else { return Err(Wrong) };
        let back = usize::from(u16::from_le_bytes([low, high]));
        at += 2;
        let n = length(packed, &mut at, said & 15)? + LEAST;
        if back == 0 || back > to || n > out.len() - to {
            return Err(Wrong);
        }
        again(out, to, back, n);
        to += n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dice(u32);
    impl Dice {
        fn next(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(0x9E37_79B1).rotate_left(13) ^ 0x5bd1_e995;
            self.0 >> 3
        }
    }

    fn noise(n: usize, seed: u32) -> Vec<u8> {
        let mut dice = Dice(seed | 1);
        (0..n).map(|_| dice.next() as u8).collect()
    }

    /// Noise in which pieces come again, near and far, short and long.
    fn often_the_same(n: usize, seed: u32) -> Vec<u8> {
        let mut dice = Dice(seed | 1);
        let mut all = noise(8, seed);
        while all.len() < n {
            let far: usize = if dice.next().is_multiple_of(3) { 40 } else { 100_000 };
            let back = 1 + dice.next() as usize % far.min(all.len());
            let from = all.len() - back;
            for i in 0..dice.next() as usize % 60 {
                all.push(all[from + i]);
            }
            for _ in 0..dice.next() % 25 {
                all.push(dice.next() as u8);
            }
        }
        all.truncate(n);
        all
    }

    fn samples() -> Vec<Vec<u8>> {
        let mut all: Vec<Vec<u8>> = (0..70).flat_map(|n| [noise(n, n as u32), vec![5; n], often_the_same(n, n as u32)]).collect();
        // (The last ones are longer than what is put together at once.)
        for n in [255, 270, 285, 4096, 65_535, 65_536, 65_537, 300_000] {
            all.extend([noise(n, 1), vec![0; n], often_the_same(n, 2), noise(n / 3 + 1, 3).repeat(3)]);
        }
        all.extend((1..40).map(|n| noise(n, n as u32).repeat(1000 / n)));
        all
    }

    #[test]
    fn what_was_packed_comes_back() {
        let mut packer = Packer::default();
        for bytes in samples() {
            let packed = packer.pack(&bytes).expect("packed");
            assert!(packed.len() <= bytes.len() + bytes.len() / 255 + 16);
            let mut out = vec![0xEE; bytes.len()];
            assert_eq!(unpack(&packed, &mut out), Ok(()), "{} bytes", bytes.len());
            assert!(out == bytes, "{} bytes", bytes.len());
            // Another length is wrong.
            assert_eq!(unpack(&packed, &mut vec![0; bytes.len() + 1]), Err(Wrong));
            assert!(bytes.is_empty() || unpack(&packed, &mut vec![0; bytes.len() - 1]).is_err());
        }
        assert!(packer.pack(&often_the_same(100_000, 9)).expect("packed").len() < 60_000);
        assert!(packer.pack(&vec![0; 300_000]).expect("packed").len() < 2000);
    }

    /// The same bytes are packed the same way, whatever was packed before them.
    #[test]
    fn a_packer_remembers_nothing() {
        let (mut packer, bytes) = (Packer::default(), often_the_same(80_000, 4));
        let first = packer.pack(&bytes);
        packer.pack(&often_the_same(300_000, 5));
        assert!(packer.pack(&bytes) == first && Packer::default().pack(&bytes) == first);
    }

    /// Streams made by hand, by the description.
    #[test]
    fn the_format_is_the_public_one() {
        let mut out = [0; 13];
        assert_eq!((unpack(&[0x35, b'a', b'b', b'c', 3, 0, 0x10, b'x'], &mut out), &out), (Ok(()), b"abcabcabcabcx"));
        // (The copy ends five bytes before the end: 3 as they are, 16 from 3 back, 5 as they are.)
        let packed = Packer::default().pack(&b"abc".repeat(8)).expect("packed");
        assert_eq!(packed, [&[0x3C, b'a', b'b', b'c', 3, 0, 0x50][..], b"bcabc"].concat());
        // 48 and 280 as the description says them, and how many bytes that takes.
        for (length, said) in [(14, &[][..]), (15, &[0][..]), (48, &[33][..]), (269, &[254][..]), (270, &[255, 0][..]), (280, &[255, 10][..])] {
            let mut out = Vec::new();
            more(&mut out, length);
            assert_eq!((&out[..], beyond(length)), (said, said.len()));
        }
        assert_eq!(unpack(&[0], &mut []), Ok(()));
    }

    /// The description's two rules for the end: five bytes as they are, and no copy that begins in the last twelve.
    #[test]
    fn the_end_is_as_others_want_it() {
        let mut packer = Packer::default();
        for bytes in samples() {
            let packed = packer.pack(&bytes).expect("packed");
            let (mut at, mut to) = (0, 0);
            loop {
                let said = packed[at];
                at += 1;
                let plain = length(&packed, &mut at, said >> 4).expect("a length");
                (at, to) = (at + plain, to + plain);
                if at == packed.len() {
                    assert!(plain >= LAST || plain == bytes.len(), "{} bytes", bytes.len());
                    break;
                }
                assert!(to + NEAR <= bytes.len(), "{} bytes", bytes.len());
                at += 2;
                to += length(&packed, &mut at, said & 15).expect("a length") + LEAST;
            }
        }
    }

    /// Whatever is broken: an error or other bytes, never a panic.
    #[test]
    fn broken_ones_do_no_harm() {
        let (mut packer, mut dice, mut wrong) = (Packer::default(), Dice(5), 0);
        for bytes in [often_the_same(3000, 1), noise(500, 2), vec![0; 5000]] {
            let good = packer.pack(&bytes).expect("packed");
            let mut out = vec![0; bytes.len()];
            for n in 0..20_000 {
                let mut bad = good.clone();
                let at = dice.next() as usize % good.len();
                if n % 2 == 0 {
                    bad[at] = dice.next() as u8;
                } else {
                    bad.truncate(at);
                }
                wrong += u32::from(unpack(&bad, &mut out).is_err());
            }
        }
        // (Each one that was cut off, at the least.)
        assert!(wrong >= 30_000, "{wrong}");
        for back in [0u8, 2] {
            assert_eq!(unpack(&[0x10, 7, back, 0, 0x50, 1, 2, 3, 4, 5], &mut [0; 10]), Err(Wrong));
        }
        assert_eq!(unpack(&[0xF0, 255, 255, 255], &mut [0; 10]), Err(Wrong));
    }
}
