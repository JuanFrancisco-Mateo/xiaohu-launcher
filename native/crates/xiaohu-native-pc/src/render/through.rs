//! Bytes the engine writes for the card go straight there, without a copy in its own memory first (`XIAOHU_NATIVE_PC_WRITES_THROUGH=0`: with one, as ever).
//!
//! On the console a lock hands out the very memory the card reads. Here it hands out the title's, and all of the buffer is copied at the unlock (`buffers.rs`). For
//! the places below that is not needed: what they do between the lock and the unlock is known instruction by instruction.
//!
//! * [`COPIERS`]: between its lock and its unlock each does nothing but call `memcpy` once, with the lock's pointer as the target. That one call is ours, and
//!   copies from where the engine has the bytes to the card. No pointer to the card's memory is given away, how much is written is known exactly, and it does not
//!   matter in how many pieces the card's memory lies.
//! * [`LOCKER`]: a loop that writes entries of 64 bytes from first to last, with two stores each, and reads none. It gets the card's memory as the lock's pointer,
//!   as EngineHook does it for every buffer. That needs one piece: the memory behind the buffers is dealt out by 64 KiB, and where these do not lie in a row the
//!   lock says what it always said.
//!
//! **What must hold, and why it does:**
//!
//! 1. *Nobody reads the title's memory of such a buffer*, for its bytes are old from then on. Every function of the title that names one of these rings was read:
//!    they take the number of its current buffer, its view (`+0x28`) or its state, or give it back. None takes its memory (`+0x18`, `+0x38`) or locks it. Should
//!    somebody fill one in another way all the same, the log counts it (`by strangers`).
//! 2. *Whoever copies the title's memory to the card again finds it as new as the card's*: before the engine fills one as ever, what is behind the new bytes comes
//!    back from the card ([`Through::behind`]). So the part can be held off and let go at any time.
//! 3. *Memory the card has of its own, that the processor writes in place.* Without Resizable BAR, in memory both see, and in the frames' data all is as ever.
//! 4. *The order.* The bytes are there before the unlock returns, as they are with a copy at the unlock: nothing changes for lists, queues and rays. That a
//!    frame still on its way does not read what is written now is the engine's own rule for these rings (two or three buffers, one a frame), and both ways need it.
//!
//! `XIAOHU_NATIVE_PC_WRITES_THROUGH=check` writes both ways and compares (the log: `differed`).
//!
//! (Whose the idea is: NOTICE.md, EngineHook. Written anew here.)
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use crate::engine::parts::WRITES_THROUGH;

/// The title's `memcpy`, and its function that locks the current buffer of a ring to write.
const COPIES: usize = 0x5F4_0560;
pub(super) const LOCKS: usize = 0x4DB_7900;

/// Calls of `memcpy` that fill a locked buffer. Behind each: the variable with its ring, entries and bytes of one (as far as the title's code says them).
const COPIERS: [usize; 7] = [
    0xB5_C84F,   // [0x983C140]: 24,000 of 0x40, all of them each time
    0x27B_0478,  // [0x78A99C0]: 0x200 each
    0x16F_0537,  // [0x8406410]: up to 0x2000 of 0x44 (rays: this one and the next three)
    0x16F_0638,  // [0x8406418]: 0x6000 or 0x10000 of 0x30
    0x16F_07F8,  // [0x8406428]: 0x14 each
    0x16F_1E29,  // [0x8406370]: 0x1800 or 0x4000 of 0xB0
    0x550_D12B,  // [0x8527C30]: 0x34BC of 0x14, all of them each time
];

/// The call that locks the instances a structure for rays is built from.
const LOCKER: usize = 0x7_57C9;

/// Where [`install`] looks into the program, for tests with an image of their own that has only some pages.
#[cfg(test)]
pub(super) fn looks_at() -> impl Iterator<Item = usize> {
    COPIERS.into_iter().chain([LOCKER])
}

/// The bytes of a call at `at` of the function at `to`.
const fn call(at: usize, to: usize) -> [u8; 5] {
    let by = (to as i64 - at as i64 - 5) as i32;
    let [a, b, c, d] = by.to_le_bytes();
    [0xE8, a, b, c, d]
}

/// How a buffer is filled just now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    AsEver,
    Straight,
    /// Both, and compared.
    Checked,
}

fn checks() -> bool {
    static CHECKS: OnceLock<bool> = OnceLock::new();
    *CHECKS.get_or_init(|| std::env::var("XIAOHU_NATIVE_PC_WRITES_THROUGH").is_ok_and(|v| v.trim().eq_ignore_ascii_case("check")))
}

#[cfg(test)]
thread_local! {
    /// The way on this thread.
    pub(super) static TEST: std::cell::Cell<Option<Way>> = const { std::cell::Cell::new(None) };
}

pub(super) fn now() -> Way {
    #[cfg(test)]
    if let Some(way) = TEST.get() {
        return way;
    }
    match WRITES_THROUGH.is_in_place() && WRITES_THROUGH.works() {
        false => Way::AsEver,
        true if checks() => Way::Checked,
        true => Way::Straight,
    }
}

/// What was done with a buffer that is locked, until its unlock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Open {
    /// So many bytes from the first on are on the card, and not in the title's memory.
    Copied(u64),
    /// So many are in both.
    Both(u64),
    /// The engine writes to the card's memory itself; the title's address of it.
    HandedOut(u64),
    /// It writes to its own as ever, and that is to be compared at the unlock.
    ToCompare,
}

thread_local! {
    /// By the lock's pointer. (A buffer is unlocked by the thread that locked it; two can be open at once.)
    static OPEN: RefCell<Vec<(usize, Open)>> = const { RefCell::new(Vec::new()) };
}

/// So many are remembered at once: one that is never unlocked goes some time.
const AT_ONCE: usize = 8;

pub(super) fn opens(from: usize, how: Open) {
    OPEN.with_borrow_mut(|all| {
        all.retain(|o| o.0 != from);
        if all.len() == AT_ONCE {
            all.remove(0);
        }
        all.push((from, how));
    });
}

/// What was done with the buffer whose lock said `from`, once.
pub(super) fn closes(from: usize) -> Option<Open> {
    OPEN.with_borrow_mut(|all| all.iter().position(|o| o.0 == from).map(|n| all.swap_remove(n).1))
}

/// Whether only the caller of the unlock knows how much was written ([`super::written::bytes`]).
pub(super) fn asks_how_many(from: usize) -> bool {
    OPEN.with_borrow(|all| all.iter().any(|o| o.0 == from && matches!(o.1, Open::HandedOut(_) | Open::ToCompare)))
}

/// Why one was filled as ever.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Not {
    /// It is not in the books, or shares its bytes with another one, or is of another kind.
    Known,
    /// The card has no memory of its own there that the processor writes in place.
    InPlace,
    /// Its memory lies in several pieces (only [`LOCKER`] minds).
    OnePiece,
}

/// See the module. One for all buffers.
#[derive(Default)]
pub(super) struct Through {
    /// By address: so many bytes from the first on are older in the title's memory than on the card.
    behind: Mutex<HashMap<u64, u64>>,
    any: AtomicUsize,
    /// Buffers, the bytes the engine wrote to the card, and the bytes that were not copied at their unlocks.
    buffers: AtomicU64,
    wrote: AtomicU64,
    spared: AtomicU64,
    /// What went there by our own copies, and how long that took: the measure for what was spared.
    copied: AtomicU64,
    ns: AtomicU64,
    /// Frames with one of them, and the last of these.
    frames: AtomicU64,
    last: AtomicU64,
    not: [AtomicU64; 3],
    strangers: AtomicU64,
    came_back: AtomicU64,
    compared: AtomicU64,
    differed: AtomicU64,
}

impl Through {
    fn behind(&self) -> MutexGuard<'_, HashMap<u64, u64>> {
        self.behind.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `len` bytes at `address` are newer on the card than in the title's memory.
    pub(super) fn is_behind(&self, address: u64, len: u64) {
        let mut all = self.behind();
        let there = all.entry(address).or_default();
        *there = len.max(*there);
        self.any.store(all.len(), Release);
    }

    /// The title's memory there is about to be filled, or is gone: how many bytes of it were old.
    pub(super) fn is_no_longer(&self, address: u64) -> Option<u64> {
        if self.any.load(Acquire) == 0 {
            return None;
        }
        let mut all = self.behind();
        let was = all.remove(&address);
        self.any.store(all.len(), Release);
        was
    }

    /// Bytes came back from the card.
    pub(super) fn brought_back(&self, bytes: u64) {
        self.came_back.fetch_add(bytes, Relaxed);
    }

    /// A buffer is unlocked that nobody here filled: one of ours must not be among them.
    pub(super) fn filled_as_ever(&self, address: u64) {
        if self.any.load(Acquire) == 0 || !self.behind().contains_key(&address) {
            return;
        }
        if self.strangers.fetch_add(1, Relaxed) == 0 {
            tracing::error!("PC renderer: the buffer at {address:#x}, which the engine fills straight on the card, was filled in another way (counted from here on; XIAOHU_NATIVE_PC_WRITES_THROUGH=0 has all filled as ever)");
        }
        self.is_no_longer(address);
    }

    pub(super) fn not(&self, why: Not) {
        self.not[why as usize].fetch_add(1, Relaxed);
    }

    /// Our own copy to the card took so long.
    pub(super) fn copied(&self, bytes: u64, took: Duration) {
        self.copied.fetch_add(bytes, Relaxed);
        self.ns.fetch_add(took.as_nanos() as u64, Relaxed);
    }

    /// One was unlocked in frame `frame`: the engine wrote `wrote` bytes, and `spared` would have been copied now.
    /// Which one it was.
    pub(super) fn unlocked(&self, wrote: u64, spared: u64, frame: u64) -> u64 {
        self.wrote.fetch_add(wrote, Relaxed);
        self.spared.fetch_add(spared, Relaxed);
        if self.last.swap(frame + 1, Relaxed) != frame + 1 {
            self.frames.fetch_add(1, Relaxed);
        }
        self.buffers.fetch_add(1, Relaxed)
    }

    /// What was compared of a buffer at `address`; `at`: where the two first differ.
    pub(super) fn compared(&self, address: u64, at: Option<u64>) {
        /// How many are told of.
        const TOLD: u64 = 20;
        self.compared.fetch_add(1, Relaxed);
        if let Some(at) = at
            && self.differed.fetch_add(1, Relaxed) < TOLD
        {
            tracing::error!("PC renderer: the buffer at {address:#x} is not on the card at {at:#x} what the engine has in its memory");
        }
    }

    pub(super) fn line(&self) -> String {
        if !WRITES_THROUGH.is_in_place() {
            return String::new();
        }
        self.says()
    }

    pub(super) fn says(&self) -> String {
        let n = |v: &AtomicU64| v.load(Relaxed) as f64;
        let mib = |v: &AtomicU64| n(v) / f64::from(1 << 20);
        let frames = n(&self.frames).max(1.0);
        let each = n(&self.ns) / 1e6 / mib(&self.copied).max(1e-9);
        let [known, in_place, one_piece] = [Not::Known, Not::InPlace, Not::OnePiece].map(|w| self.not[w as usize].load(Relaxed));
        let mut line = format!(
            "; straight to the card in {} frames: {:.1} buffers a frame, {:.2} MiB written there, {:.2} MiB not copied at the unlock, some {:.3} ms spared (by {each:.3} ms for each MiB our \
             copies there took); as ever: {known} not known, {in_place} without memory for it, {one_piece} in pieces; {:.1} MiB came back, {} by strangers",
            self.frames.load(Relaxed),
            n(&self.buffers) / frames,
            mib(&self.wrote) / frames,
            mib(&self.spared) / frames,
            mib(&self.spared) * each / frames,
            mib(&self.came_back),
            self.strangers.load(Relaxed),
        );
        let compared = self.compared.load(Relaxed);
        if compared != 0 {
            line += &format!("; {compared} compared, {} differed", self.differed.load(Relaxed));
        }
        line
    }
}

/// What is compared of a buffer of `len` bytes whose first `written` the engine wrote, in its look number `turn`: the first and the last page written, and a
/// piece that goes on through all of it. (To read the card's memory is slow, so not all at once. Where the card's programs write too, `len` is `written`.)
pub(super) fn looked_at(written: u64, len: u64, turn: u64) -> [Range<u64>; 3] {
    const PAGE: u64 = 4 << 10;
    const PIECE: u64 = 32 << 10;
    let from = (turn % len.div_ceil(PIECE).max(1)) * PIECE;
    [0..written.min(PAGE), written.saturating_sub(PAGE)..written, from..(from + PIECE).min(len)]
}

/// Puts `fills` and `locks` in the places of the title's calls, if it is wanted. If it fails all is as ever.
///
/// # Safety
/// `base` is where the game's program is mapped, of the build this is for, and nothing of it runs yet; the two take and give what `memcpy` and the title's lock do.
pub(super) unsafe fn install(base: usize, fills: usize, locks: usize) {
    if !checks() && !WRITES_THROUGH.wanted() {
        return;
    }
    let sites = || COPIERS.into_iter().map(move |at| (at, call(at, COPIES), fills)).chain([(LOCKER, call(LOCKER, LOCKS), locks)]);
    // SAFETY: the caller's: places in the program.
    if let Some((at, ..)) = sites().find(|&(at, was, _)| unsafe { std::ptr::read_unaligned((base + at) as *const [u8; 5]) } != was) {
        return WRITES_THROUGH.is_not(&format!("another call at title+{at:#x}"));
    }
    for (at, was, by) in sites() {
        // SAFETY: the caller's: a call, just compared. (Those that are ours already do as ever while the part is not in place.)
        if let Err(e) = unsafe { xiaohu_native_loader::call_site(base + at, &was, by) } {
            return WRITES_THROUGH.is_not(&format!("the call at title+{at:#x}: {e}"));
        }
    }
    WRITES_THROUGH.is_there(if checks() { "eight buffers are filled straight on the card and in its memory, and compared" } else { "eight buffers are filled straight on the card" });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the title has them.
    #[test]
    fn the_calls_are_the_titles() {
        let are = COPIERS.map(|at| call(at, COPIES));
        let title = [
            [0xE8, 0x0C, 0x3D, 0x3E, 0x05],
            [0xE8, 0xE3, 0x00, 0x79, 0x03],
            [0xE8, 0x24, 0x00, 0x85, 0x04],
            [0xE8, 0x23, 0xFF, 0x84, 0x04],
            [0xE8, 0x63, 0xFD, 0x84, 0x04],
            [0xE8, 0x32, 0xE7, 0x84, 0x04],
            [0xE8, 0x30, 0x34, 0xA3, 0x00],
        ];
        assert_eq!(are, title);
        assert_eq!(call(LOCKER, LOCKS), [0xE8, 0x32, 0x21, 0xD4, 0x04]);
    }

    #[test]
    fn a_lock_is_open_until_its_unlock_and_only_here() {
        opens(0x10, Open::Copied(5));
        opens(0x20, Open::HandedOut(0x7000));
        assert!(asks_how_many(0x20) && !asks_how_many(0x10) && !asks_how_many(0x30));
        assert!(std::thread::spawn(|| closes(0x10).is_none()).join().unwrap());
        opens(0x10, Open::Copied(6));
        assert_eq!([closes(0x10), closes(0x10), closes(0x20)], [Some(Open::Copied(6)), None, Some(Open::HandedOut(0x7000))]);
        // What is never unlocked goes.
        (0..=AT_ONCE).for_each(|n| opens(0x100 + n, Open::ToCompare));
        assert_eq!((closes(0x100), closes(0x101)), (None, Some(Open::ToCompare)));
        (0..=AT_ONCE).for_each(|n| _ = closes(0x100 + n));
    }

    #[test]
    fn how_old_the_titles_memory_is() {
        let t = Through::default();
        assert_eq!(t.is_no_longer(0x1000), None);
        t.is_behind(0x1000, 50);
        t.is_behind(0x1000, 20);
        t.is_behind(0x9000, 7);
        assert_eq!([t.is_no_longer(0x1000), t.is_no_longer(0x1000), t.is_no_longer(0x9000)], [Some(50), None, Some(7)]);
        // Somebody else filled one of them.
        t.is_behind(0x1000, 50);
        t.filled_as_ever(0x9000);
        assert_eq!(t.strangers.load(Relaxed), 0);
        t.filled_as_ever(0x1000);
        t.filled_as_ever(0x1000);
        assert_eq!((t.strangers.load(Relaxed), t.is_no_longer(0x1000)), (1, None));
    }

    #[test]
    fn all_of_a_buffer_is_looked_at_in_time() {
        for (written, len) in [(0, 100), (100, 100), (5_000, 70_000), (200_000, 1 << 20), (1 << 20, 1 << 20)] {
            let mut seen = vec![false; len as usize];
            for turn in 0..32 {
                for r in looked_at(written, len, turn) {
                    assert!(r.start <= r.end && r.end <= len, "{r:?} of {len}");
                    seen[r.start as usize..r.end as usize].fill(true);
                }
            }
            assert!(seen.iter().all(|&s| s), "{written} of {len}");
        }
    }

    #[test]
    fn the_line_says_what_a_frame_was_spared() {
        let t = Through::default();
        for frame in [7, 7, 9] {
            t.copied(1 << 20, Duration::from_micros(100));
            t.unlocked(1 << 20, 4 << 20, frame);
        }
        t.not(Not::OnePiece);
        let line = t.says();
        assert!(line.contains("in 2 frames: 1.5 buffers a frame, 1.50 MiB written there, 6.00 MiB not copied at the unlock, some 0.600 ms spared"), "{line}");
        assert!(line.contains("1 in pieces") && !line.contains("differed"), "{line}");
        t.compared(0x1000, Some(3));
        t.compared(0x1000, None);
        assert!(t.says().ends_with("; 2 compared, 1 differed"));
    }
}
