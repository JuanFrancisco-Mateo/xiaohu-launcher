//! `XIAOHU_SKIP_ZEROS`: the parts of a buffer object that hold only zeros, and
//! held only zeros on the card before, are not sent up again.
//!
//! Licensed under GPL-3.0-or-later.
//!
//! **Why.** A buffer object of the class of `crate::bufobj` goes up whole at
//! every close of a write lock, and at every submission of a list that uses it
//! while a lock is open. Measured on 22 Dec 2026 in one run (parking, standing):
//! 74 uploads and 17.6 MB a frame, of which 97 % are byte for byte what went up
//! last and 88 % are zeros, in steps of 64 bytes: rings of which the title fills
//! a part. In blocks of [`BLOCK`] it can be less, and while driving nobody has
//! looked; `told` says what a run leaves out. All of it is read, written into upload memory (over the bus
//! where that lies on the card) and copied, and the uploads under an open lock
//! are made by the thread that submits.
//!
//! **What is done.** The bytes are read block by block ([`BLOCK`]). A block of
//! zeros over one that is zeros on the card already is left out; everything else
//! goes up, in runs, cut together from upload memory. Nothing is guessed from
//! hashes and no second copy of the bytes is kept: one bit a block.
//!
//! **What the bit says** ([`Zeros`]): once all uploads queued so far have run,
//! the card's bytes there are zeros. It is set only from bytes this module put
//! into an upload itself, so what another thread writes between the two looks
//! cannot make it wrong. It is asked only while the copy has a whole upload
//! behind it (`Shadow::upload_ready`) and its object is in the class, that is,
//! while no shader and no copy of the title's writes it; every other upload of
//! the copy takes the bits away ([`Zeros::forget`], [`Zeros::forget_span`]).
//! All of it under the lock of the uploads (`OWNED_SENDS`), in the order in
//! which they are queued.

/// Bytes looked at together: one bit, one read.
pub(crate) const BLOCK: usize = 4 << 10;
/// Blocks that may be left out between two runs: fewer than this go up with
/// them, one copy command in place of two.
const GAP: u64 = 4 * BLOCK as u64;
/// Runs of one upload; what comes after joins the last.
pub(crate) const RUNS: usize = 16;

/// One block of our own memory, on a cache line.
#[repr(C, align(64))]
struct Bytes([u8; BLOCK]);

/// Which blocks of a copy are zeros on the card.
#[derive(Default)]
pub(crate) struct Zeros {
    known: Vec<u64>,
}

/// What of a copy has to go up: ranges in it, apart and in order.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Plan {
    runs: [(u64, u64); RUNS],
    count: usize,
}

impl Plan {
    pub(crate) fn runs(&self) -> &[(u64, u64)] {
        &self.runs[..self.count]
    }

    /// The upload memory it takes: the runs one behind the other.
    pub(crate) fn bytes(&self) -> u64 {
        self.runs().iter().map(|&(from, to)| to - from).sum()
    }

    fn add(&mut self, from: u64, to: u64) {
        if let Some(last) = self.count.checked_sub(1)
            && (self.count == RUNS || from - self.runs[last].1 < GAP)
        {
            self.runs[last].1 = to;
            return;
        }
        self.runs[self.count] = (from, to);
        self.count += 1;
    }
}

fn all_zero(bytes: &[u8]) -> bool {
    let mut parts = bytes.chunks_exact(256);
    parts.by_ref().all(|part| {
        // (No early way out inside a part: the compiler makes wide ORs of it.)
        part.chunks_exact(8).fold(0u64, |or, word| or | u64::from_ne_bytes(word.try_into().unwrap_or([1; 8]))) == 0
    }) && parts.remainder().iter().all(|&byte| byte == 0)
}

impl Zeros {
    fn knows(&self, block: usize) -> bool {
        self.known.get(block / 64).is_some_and(|word| word >> (block % 64) & 1 != 0)
    }

    fn note(&mut self, block: usize, zero: bool) {
        let (word, bit) = (block / 64, 1u64 << (block % 64));
        if zero {
            if self.known.len() <= word {
                self.known.resize(word + 1, 0);
            }
            self.known[word] |= bit;
        } else if let Some(word) = self.known.get_mut(word) {
            *word &= !bit;
        }
    }

    /// Something else went to the copy, or nobody can say what it holds.
    pub(crate) fn forget(&mut self) {
        self.known.clear();
    }

    /// As [`Zeros::forget`], for `[from, to)` of the copy alone.
    pub(crate) fn forget_span(&mut self, from: u64, to: u64) {
        let (from, to) = (from as usize, to as usize);
        for block in from / BLOCK..to.div_ceil(BLOCK).min(self.known.len() * 64) {
            self.note(block, false);
        }
    }

    /// Looks through the copy's `len` bytes in title memory for what has to go
    /// up. `sound`: a whole upload is behind the copy, so the bits may be asked.
    /// `read` brings the bytes from an offset on; `None` where it could not.
    pub(crate) fn look(&self, len: usize, sound: bool, mut read: impl FnMut(usize, &mut [u8]) -> bool) -> Option<Plan> {
        let mut plan = Plan::default();
        let mut bytes = Bytes([0; BLOCK]);
        for (block, at) in (0..len).step_by(BLOCK).enumerate() {
            let asked = sound && self.knows(block);
            let end = len.min(at + BLOCK);
            if asked {
                let bytes = &mut bytes.0[..end - at];
                if !read(at, bytes) {
                    return None;
                }
                if all_zero(bytes) {
                    continue;
                }
            }
            plan.add(at as u64, end as u64);
        }
        Some(plan)
    }

    /// Reads the runs of `plan` and hands their bytes to `put`, one behind the
    /// other, with where they belong in the upload memory cut for the plan
    /// ([`Plan::bytes`]). The bits are set from these bytes. False, and no bit
    /// left, where they could not be read: the upload holds no right bytes.
    pub(crate) fn fill(
        &mut self,
        plan: &Plan,
        mut read: impl FnMut(usize, &mut [u8]) -> bool,
        mut put: impl FnMut(usize, &[u8]),
    ) -> bool {
        let mut bytes = Bytes([0; BLOCK]);
        let mut cut = 0;
        for &(from, to) in plan.runs() {
            for at in (from as usize..to as usize).step_by(BLOCK) {
                let bytes = &mut bytes.0[..(to as usize).min(at + BLOCK) - at];
                if !read(at, bytes) {
                    self.forget();
                    return false;
                }
                put(cut, bytes);
                self.note(at / BLOCK, all_zero(bytes));
                cut += bytes.len();
            }
        }
        true
    }
}

/// What the uploads of buffer objects cost, with the zeros left out and without:
/// for one run that has both (`skip_zeros` of `XIAOHU_AT`).
pub(crate) mod told {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    /// Uploads, their bytes, those sent, and the nanoseconds of all of it.
    struct Side([AtomicU64; 4]);
    static SIDES: [Side; 2] = [const { Side([const { AtomicU64::new(0) }; 4]) }; 2];
    static SAID_MS: AtomicU64 = AtomicU64::new(0);
    const EVERY_MS: u64 = 20_000;

    /// One upload of `bytes`, of which `sent` went up, in `ns`.
    pub(crate) fn one(skipping: bool, bytes: u64, sent: u64, ns: u64) {
        for (sum, n) in SIDES[usize::from(skipping)].0.iter().zip([1, bytes, sent, ns]) {
            sum.fetch_add(n, Relaxed);
        }
    }

    /// What there is to say at `now_ms`, [`EVERY_MS`] after the last time: the
    /// sums since the start, with the zeros left out and without.
    pub(crate) fn due(now_ms: u64) -> Option<[[u64; 4]; 2]> {
        let last = SAID_MS.load(Relaxed);
        if now_ms.saturating_sub(last) < EVERY_MS
            || SAID_MS.compare_exchange(last, now_ms, Relaxed, Relaxed).is_err()
        {
            return None;
        }
        Some([1, 0].map(|side: usize| SIDES[side].0.each_ref().map(|sum| sum.load(Relaxed))))
    }

    /// One side in words.
    pub(crate) fn words([uploads, bytes, sent, ns]: [u64; 4]) -> String {
        let each = |n: u64| n as f64 / uploads.max(1) as f64;
        format!(
            "{uploads} uploads of {} MB, {} MB sent, {:.1} us each ({:.0} KB asked, {:.0} KB sent)",
            bytes >> 20,
            sent >> 20,
            each(ns) / 1e3,
            each(bytes) / 1024.0,
            each(sent) / 1024.0,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: u64 = BLOCK as u64;

    /// A copy as `crate::shadow` keeps one: title memory, the card, and what a
    /// whole upload before this left.
    struct Copy {
        title: Vec<u8>,
        card: Vec<u8>,
        zeros: Zeros,
        sound: bool,
    }

    impl Copy {
        /// The card holds what no one knows.
        fn new(len: usize) -> Copy {
            Copy { title: vec![0; len], card: vec![0xee; len], zeros: Zeros::default(), sound: false }
        }

        /// One close: the bytes sent.
        fn close(&mut self) -> u64 {
            let title = &self.title;
            let read = |at: usize, into: &mut [u8]| {
                into.copy_from_slice(&title[at..at + into.len()]);
                true
            };
            let plan = self.zeros.look(title.len(), self.sound, read).unwrap();
            let mut upload = vec![0xcc; plan.bytes() as usize];
            assert!(self.zeros.fill(&plan, read, |at, bytes| upload[at..at + bytes.len()].copy_from_slice(bytes)));
            let mut cut = 0;
            for &(from, to) in plan.runs() {
                let len = (to - from) as usize;
                self.card[from as usize..to as usize].copy_from_slice(&upload[cut..cut + len]);
                cut += len;
            }
            self.sound = true;
            plan.bytes()
        }
    }

    #[test]
    fn zeros_go_up_once_and_the_card_is_right_after_every_close() {
        let len = 40 * BLOCK + 100;
        let mut copy = Copy::new(len);
        copy.title[..3 * BLOCK].fill(7);
        assert_eq!(copy.close(), len as u64, "nothing is known of the card yet");
        assert_eq!(copy.card, copy.title);
        assert_eq!(copy.close(), 3 * B, "the zeros are there already");
        assert_eq!(copy.card, copy.title);
        // The ring is filled further on, and its end.
        copy.title[20 * BLOCK + 5] = 1;
        copy.title[len - 1] = 2;
        assert_eq!(copy.close(), 3 * B + B + 100);
        assert_eq!(copy.card, copy.title);
        // Back to zeros: sent once more, then no longer.
        copy.title.fill(0);
        assert_eq!(copy.close(), 3 * B + B + 100);
        assert_eq!(copy.card, copy.title);
        assert_eq!(copy.close(), 0);
        assert_eq!(copy.card, copy.title);
    }

    #[test]
    fn any_order_of_writes_and_other_uploads_leaves_the_card_right() {
        // (A small generator of our own: the same run every time.)
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % below as u64) as usize
        };
        for len in [2 * BLOCK, 37 * BLOCK + 12, 130 * BLOCK] {
            let mut copy = Copy::new(len);
            for _ in 0..400 {
                for _ in 0..next(6) {
                    let from = next(len);
                    let to = (from + 1 + next(3 * BLOCK)).min(len);
                    let value = if next(2) == 0 { 0 } else { 1 + next(255) as u8 };
                    copy.title[from..to].fill(value);
                }
                match next(10) {
                    // A whole upload that knows nothing of the bits.
                    0 => {
                        copy.zeros.forget();
                        copy.card = copy.title.clone();
                    }
                    // A close that sends only what its lock wrote.
                    1 => {
                        let from = next(len);
                        let to = (from + 1 + next(2 * BLOCK)).min(len);
                        copy.zeros.forget_span(from as u64, to as u64);
                        copy.title[from..to].fill(9);
                        copy.card[from..to].fill(9);
                    }
                    // An upload that found no memory: the next one is whole.
                    2 => {
                        copy.sound = false;
                        copy.card.fill(0x55);
                    }
                    _ => {}
                }
                copy.close();
                assert!(copy.card == copy.title);
            }
        }
    }

    #[test]
    fn bytes_that_change_between_the_two_looks_leave_no_wrong_bit() {
        let len = 12 * BLOCK;
        let mut copy = Copy::new(len);
        copy.close();
        // Blocks 0 and 2 are written, 1 is zeros between them and goes along.
        copy.title[0] = 1;
        copy.title[2 * BLOCK] = 1;
        let title = copy.title.clone();
        let read = |at: usize, into: &mut [u8]| {
            into.copy_from_slice(&title[at..at + into.len()]);
            true
        };
        let plan = copy.zeros.look(len, true, read).unwrap();
        assert_eq!(plan.runs(), [(0, 3 * B)]);
        // Another thread writes block 1 now, and clears it before the next close.
        let mut late = title.clone();
        late[BLOCK..2 * BLOCK].fill(8);
        let card = &mut copy.card;
        assert!(copy.zeros.fill(
            &plan,
            |at, into| {
                into.copy_from_slice(&late[at..at + into.len()]);
                true
            },
            |at, bytes| card[at..at + bytes.len()].copy_from_slice(bytes),
        ));
        assert_eq!(copy.card[BLOCK], 8);
        copy.close();
        assert_eq!(copy.card, copy.title, "block 1 went up as zeros again");
    }

    #[test]
    fn runs_join_over_small_gaps_and_at_the_last_place() {
        let mut plan = Plan::default();
        plan.add(0, B);
        plan.add(4 * B, 5 * B);
        assert_eq!(plan.runs(), [(0, 5 * B)], "three blocks between them");
        plan.add(9 * B, 10 * B);
        assert_eq!(plan.runs(), [(0, 5 * B), (9 * B, 10 * B)], "four are left out");
        for i in 0..2 * RUNS as u64 {
            plan.add((100 + 10 * i) * B, (101 + 10 * i) * B);
        }
        assert_eq!(plan.runs().len(), RUNS);
        assert_eq!(plan.runs()[RUNS - 1].1, (101 + 10 * (2 * RUNS as u64 - 1)) * B);
        assert!(plan.runs().windows(2).all(|w| w[0].1 < w[1].0));
    }

    #[test]
    fn memory_that_cannot_be_read_leaves_no_bit() {
        let mut copy = Copy::new(8 * BLOCK);
        copy.close();
        assert!(copy.zeros.look(8 * BLOCK, true, |at, _| at != 5 * BLOCK).is_none());
        let mut plan = Plan::default();
        plan.add(0, 8 * B);
        assert!(!copy.zeros.fill(&plan, |at, _| at != 5 * BLOCK, |_, _| {}));
        assert!((0..8).all(|block| !copy.zeros.knows(block)));
    }

    #[test]
    fn one_byte_anywhere_is_no_zero() {
        for len in [1, 7, 255, 256, 257, 1000, BLOCK] {
            let mut bytes = vec![0u8; len];
            assert!(all_zero(&bytes));
            for at in [0, len / 2, len - 1] {
                bytes[at] = 1;
                assert!(!all_zero(&bytes), "{len} {at}");
                bytes[at] = 0;
            }
        }
    }

    #[test]
    fn the_line_says_both_sides() {
        assert_eq!(
            told::words([4, 4 << 20, 1 << 20, 80_000]),
            "4 uploads of 4 MB, 1 MB sent, 20.0 us each (1024 KB asked, 256 KB sent)"
        );
        assert_eq!(told::words([0; 4]), "0 uploads of 0 MB, 0 MB sent, 0.0 us each (0 KB asked, 0 KB sent)");
    }
}
