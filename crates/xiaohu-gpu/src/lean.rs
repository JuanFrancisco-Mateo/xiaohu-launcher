//! `XIAOHU_LEAN_RECORDER` (off): what a recording thread keeps of one command
//! list, in memory it has at hand. The same commands are recorded.
//!
//! The title records some two hundred lists a frame, each about ten draws long,
//! and some three hundred draw states go round between them. When a state's
//! turn comes again its memory lies in another core's cache or in none: each
//! first look into it stands for 30 to 100 ns, and on a processor with a small
//! cache at the upper end. Stack samples of 24 Dec 2026 (walking, 2,200 draws
//! a frame) had 10 of our 117 on two such places:
//!
//! - **The flags of the view slots a list named** (`crate::draw`'s `Seen`): a
//!   byte for every slot of the staging region, 256 KiB a state, of which a
//!   list touches some hundred at places all over it. [`SlotFlags`] holds those
//!   hundred alone, in a KiB or two.
//! - **The pipelines a list holds**: three hash sets asked and filled at each
//!   pipeline new to the list, and a question to the runtime for each object.
//!   [`Pointers`] is one set, and what it says is new is held with no more
//!   questions (`HostList::hold_pipeline`).
//!
//! - **The words of its descriptor tables**, some ten at a time, went straight to
//!   upload memory. That is write-combining, on the card itself with Resizable
//!   BAR: a line begun there has to be out before the next locked instruction
//!   goes on, and one comes with every table. [`NearWords`] gathers them and
//!   writes them in whole lines, at the latest when the list closes. They lie
//!   where they lay.
//!
//! The same switch lets the lock-free look at the buffers the GPU owns hold
//! more than 32 of them (`crate::regions`): past that each of the some
//! thousand small copies of a submission took a lock all threads share.

/// The flags of the slots one list named, by slot: open addressing, a word is
/// the slot plus one above its flags, 0 none. At most half full. Nothing is
/// taken out but by [`SlotFlags::clear`].
#[derive(Default)]
pub(crate) struct SlotFlags {
    words: Vec<u32>,
    /// Slots with a word.
    len: usize,
}

impl SlotFlags {
    const FIRST: usize = 256;
    /// Slots from here on have no word: they read as never named, which only
    /// has their work done again. (The region has 2^18.)
    pub(crate) const SLOTS: usize = (1 << 24) - 1;

    /// Where slot `n`'s word is, or the free place it would take. `words` is
    /// not empty, its length a power of two, and it has a free place.
    #[inline(always)]
    fn place(words: &[u32], n: usize) -> usize {
        let mask = words.len() - 1;
        // (The high bits of the product: neighbours go apart.)
        let mut at = ((n as u32).wrapping_mul(0x9E37_79B1) >> (32 - words.len().trailing_zeros())) as usize;
        loop {
            at &= mask;
            let word = words[at];
            if word == 0 || (word >> 8) as usize == n + 1 {
                return at;
            }
            at += 1;
        }
    }

    #[inline(always)]
    pub(crate) fn get(&self, n: usize) -> u8 {
        if self.len == 0 || n >= Self::SLOTS {
            return 0;
        }
        self.words[Self::place(&self.words, n)] as u8
    }

    /// Slot `n`'s word, whose low byte is its flags, to change: made if it has
    /// none. `None` for a slot that can have none.
    #[inline(always)]
    pub(crate) fn flags(&mut self, n: usize) -> Option<&mut u32> {
        if n >= Self::SLOTS {
            return None;
        }
        if (self.len + 1) * 2 > self.words.len() {
            self.grow();
        }
        let at = Self::place(&self.words, n);
        let word = &mut self.words[at];
        if *word == 0 {
            *word = (n as u32 + 1) << 8;
            self.len += 1;
        }
        Some(word)
    }

    #[cold]
    #[inline(never)]
    fn grow(&mut self) {
        let more = (self.words.len() * 2).max(Self::FIRST);
        let old = std::mem::replace(&mut self.words, vec![0; more]);
        for word in old.into_iter().filter(|&w| w != 0) {
            let at = Self::place(&self.words, (word >> 8) as usize - 1);
            self.words[at] = word;
        }
    }

    /// Takes `mask`'s bits off the flags of `slots`, which all have a word.
    #[inline]
    pub(crate) fn take_off(&mut self, slots: &[u32], mask: u8) {
        for &n in slots {
            let at = Self::place(&self.words, n as usize);
            self.words[at] &= !u32::from(mask);
        }
    }

    /// No slot has a word. A table one long list made large goes back to what
    /// the last one needed: a short one must not empty it whole.
    #[inline]
    pub(crate) fn clear(&mut self) {
        if self.len != 0 {
            let enough = (self.len * 4).next_power_of_two().max(Self::FIRST);
            self.words.truncate(enough);
            self.words.fill(0);
            self.len = 0;
        }
    }

    /// The bytes the table keeps.
    pub(crate) fn bytes(&self) -> usize {
        self.words.capacity() * size_of::<u32>()
    }
}

/// A set of addresses, one cache line a question: open addressing, 0 none, at
/// most half full, nothing taken out but by [`Pointers::clear`].
#[derive(Default)]
pub(crate) struct Pointers {
    words: Vec<usize>,
    len: usize,
}

impl Pointers {
    const FIRST: usize = 128;

    #[inline(always)]
    fn place(words: &[usize], p: usize) -> usize {
        let mask = words.len() - 1;
        // (Objects lie on 8 or 16 bytes: the low bits say little.)
        let mut at = ((p >> 3).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - words.len().trailing_zeros())) as usize;
        loop {
            at &= mask;
            let word = words[at];
            if word == 0 || word == p {
                return at;
            }
            at += 1;
        }
    }

    /// Whether `p` is new to the set, which has it from now on. A null address
    /// is not kept: always new.
    #[inline]
    pub(crate) fn insert(&mut self, p: usize) -> bool {
        if p == 0 {
            return true;
        }
        if (self.len + 1) * 2 > self.words.len() {
            self.grow();
        }
        let at = Self::place(&self.words, p);
        if self.words[at] == p {
            return false;
        }
        self.words[at] = p;
        self.len += 1;
        true
    }

    #[cold]
    #[inline(never)]
    fn grow(&mut self) {
        let more = (self.words.len() * 2).max(Self::FIRST);
        let old = std::mem::replace(&mut self.words, vec![0; more]);
        for p in old.into_iter().filter(|&p| p != 0) {
            let at = Self::place(&self.words, p);
            self.words[at] = p;
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Nothing is in it; its room goes back to what was last needed, as
    /// [`SlotFlags::clear`].
    #[inline]
    pub(crate) fn clear(&mut self) {
        if self.len != 0 {
            let enough = (self.len * 4).next_power_of_two().max(Self::FIRST);
            self.words.truncate(enough);
            self.words.fill(0);
            self.len = 0;
        }
    }

    /// The bytes the set keeps.
    pub(crate) fn bytes(&self) -> usize {
        self.words.capacity() * size_of::<usize>()
    }
}

/// Words bound for write-combining memory, each run with its place there, until
/// [`NearWords::out`].
#[derive(Default)]
pub(crate) struct NearWords {
    words: Vec<u32>,
    /// Where each run goes, and how many of `words` it is: one after the other.
    runs: Vec<(usize, usize)>,
}

impl NearWords {
    /// The most that waits: 8 KiB, some two hundred tables.
    const MOST: usize = 2048;

    /// `words` go to `to` with the next [`NearWords::out`]; a table right behind
    /// the one before it joins its run.
    ///
    /// # Safety
    /// `to` is room for them that nothing else writes or reads until they are
    /// out, or [`NearWords::forget`] was called.
    pub(crate) unsafe fn put(&mut self, to: *mut u32, words: &[u32]) {
        if self.words.len() + words.len() > Self::MOST {
            self.out();
            if words.len() > Self::MOST {
                // SAFETY: as the caller says.
                unsafe { copy_out(to, words) };
                return;
            }
        }
        self.words.extend_from_slice(words);
        match self.runs.last_mut() {
            Some((at, len)) if *at + *len * size_of::<u32>() == to as usize => *len += words.len(),
            _ => self.runs.push((to as usize, words.len())),
        }
    }

    /// Everything goes to its place, and out of this processor's buffers.
    pub(crate) fn out(&mut self) {
        let mut from = 0;
        for (at, len) in self.runs.drain(..) {
            // SAFETY: `put`'s caller gave this place for these words, and they
            // were neither written nor forgotten since.
            unsafe { copy_out(at as *mut u32, &self.words[from..from + len]) };
            from += len;
        }
        self.words.clear();
    }

    /// What waits goes nowhere: its place is given back.
    pub(crate) fn forget(&mut self) {
        self.words.clear();
        self.runs.clear();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }
}

/// Copies `from` to `to`, whole cache lines past the caches, and lets nothing of
/// it wait in the processor's write-combining buffers.
///
/// # Safety
/// `to` is room for `from`, on 4 bytes, and does not overlap it.
unsafe fn copy_out(to: *mut u32, from: &[u32]) {
    use core::arch::x86_64::{__m256i, _mm_sfence, _mm256_loadu_si256, _mm256_stream_si256};
    const LINE: usize = 16;
    let head = (to.align_offset(LINE * size_of::<u32>())).min(from.len());
    let lines = (from.len() - head) / LINE;
    // SAFETY: every place is within `from.len()` words of either; the lines
    // begin on 64 bytes of `to`. (AVX2 is what the crate is built for.)
    unsafe {
        std::ptr::copy_nonoverlapping(from.as_ptr(), to, head);
        for k in 0..lines {
            let (f, t) = (from.as_ptr().add(head + k * LINE), to.add(head + k * LINE));
            _mm256_stream_si256(t.cast::<__m256i>(), _mm256_loadu_si256(f.cast()));
            _mm256_stream_si256(t.add(8).cast::<__m256i>(), _mm256_loadu_si256(f.add(8).cast()));
        }
        let done = head + lines * LINE;
        std::ptr::copy_nonoverlapping(from.as_ptr().add(done), to.add(done), from.len() - done);
        _mm_sfence();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dice(u64);

    impl Dice {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            ((self.next() >> 11) % n as u64) as usize
        }
    }

    #[test]
    fn slot_flags_answer_as_a_byte_a_slot_does() {
        let mut dice = Dice(0x1234_5678_9ABC_DEF1);
        for span in [40, 300, 5_000, 1 << 18] {
            let (mut small, mut whole) = (SlotFlags::default(), vec![0u8; span]);
            for list in 0..12 {
                let mut named = Vec::new();
                for _ in 0..[50, 400, 9_000][list % 3] {
                    let n = dice.below(span);
                    if dice.below(3) != 0 {
                        let bits = dice.next() as u8;
                        if whole[n] == 0 && bits != 0 {
                            named.push(n as u32);
                        }
                        whole[n] |= bits;
                        *small.flags(n).unwrap() |= u32::from(bits);
                    }
                    if dice.below(200) == 0 {
                        let mask = dice.next() as u8;
                        named.iter().for_each(|&n| whole[n as usize] &= !mask);
                        small.take_off(&named, mask);
                    }
                    let q = dice.below(span);
                    assert_eq!((small.get(q), small.get(n)), (whole[q], whole[n]));
                }
                assert!((0..span).all(|n| small.get(n) == whole[n]));
                assert!(small.words.len().is_power_of_two() && small.len * 2 <= small.words.len());
                small.clear();
                whole.fill(0);
                assert!((0..span).all(|n| small.get(n) == 0));
            }
        }
    }

    #[test]
    fn a_slot_no_word_can_name_reads_as_never_named() {
        let mut small = SlotFlags::default();
        assert_eq!(small.get(0), 0);
        assert!(small.flags(SlotFlags::SLOTS).is_none() && small.flags(usize::MAX).is_none());
        *small.flags(SlotFlags::SLOTS - 1).unwrap() |= 5;
        *small.flags(0).unwrap() |= 9;
        assert_eq!((small.get(SlotFlags::SLOTS - 1), small.get(0)), (5, 9));
        assert_eq!((small.get(SlotFlags::SLOTS), small.get(usize::MAX)), (0, 0));
    }

    #[test]
    fn a_short_list_does_not_empty_a_long_ones_table() {
        let mut small = SlotFlags::default();
        (0..10_000).for_each(|n| *small.flags(n * 7).unwrap() |= 1);
        assert_eq!(small.words.len(), 32_768);
        small.clear();
        *small.flags(3).unwrap() |= 1;
        small.clear();
        assert_eq!((small.words.len(), small.get(3)), (SlotFlags::FIRST, 0));
    }

    #[test]
    fn gathered_words_lie_where_straight_ones_do() {
        let mut dice = Dice(31);
        let mut near = NearWords::default();
        for list in 0..200 {
            let (mut straight, mut gathered) = (vec![7u32; 60_000], vec![7u32; 60_000]);
            let mut at = dice.below(40);
            let mut told = 0;
            for table in 0..[3, 40, 700][list % 3] {
                let len = 1 + dice.below(if table % 50 == 9 { 3_000 } else { 40 });
                // (Constants on 256 bytes lie between two tables now and then.)
                if dice.below(5) == 0 {
                    at = at.next_multiple_of(64) + 64;
                }
                if at + len > straight.len() {
                    break;
                }
                let words: Vec<u32> = (0..len).map(|_| dice.next() as u32).collect();
                straight[at..at + len].copy_from_slice(&words);
                // SAFETY: the test's own room, a new place each time.
                unsafe { near.put(gathered.as_mut_ptr().add(at), &words) };
                (at, told) = (at + len, told + len);
                assert!(near.words.len() <= NearWords::MOST);
            }
            near.out();
            assert!(near.is_empty() && near.words.is_empty() && told > 0);
            assert!(straight == gathered);
        }
    }

    #[test]
    fn forgotten_words_are_written_nowhere() {
        let mut room = vec![5u32; 64];
        let mut near = NearWords::default();
        // SAFETY: the test's own room.
        unsafe { near.put(room.as_mut_ptr(), &[1, 2, 3]) };
        assert!(!near.is_empty());
        near.forget();
        near.out();
        assert!(near.is_empty() && room.iter().all(|&w| w == 5));
    }

    #[test]
    fn pointers_are_new_once_as_in_a_hash_set() {
        let mut dice = Dice(77);
        let (mut small, mut whole) = (Pointers::default(), std::collections::HashSet::new());
        for list in 0..60 {
            for _ in 0..[8, 90, 3_000][list % 3] {
                // (Objects of a kind lie a fixed step apart.)
                let p = 0x1_8000_0000 + dice.below(4_000) * [16, 0x120, 0x1000][list % 3];
                assert_eq!(small.insert(p), whole.insert(p));
            }
            assert!(small.words.len().is_power_of_two() && small.len * 2 <= small.words.len());
            assert_eq!(small.len, whole.len());
            small.clear();
            whole.clear();
            assert!(small.is_empty());
        }
        assert!(small.insert(0) && small.insert(0) && small.is_empty());
    }
}
