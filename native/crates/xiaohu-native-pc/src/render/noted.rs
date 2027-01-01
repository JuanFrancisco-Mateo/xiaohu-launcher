//! Of two large buffers that the engine locks once a frame, and of which it fills a few entries, only these go to the card
//! (`XIAOHU_NATIVE_PC_NOTED_SLOTS=1`; off until it is measured). At their unlock all of them was copied, 3.2 MiB a frame. What was written is known from the
//! title's code, which was read for it:
//!
//! * The bones, `0x7BE0328` (0x28000 entries of 16 bytes, a row of three buffers). The pointer of its lock (`+0x7BE0330`) is read by one instruction, in
//!   [`SLOT`]; that function is called from one place and is in no table. It says where the entries of a body's part begin and how many they are, and its caller
//!   hands just that to the function that writes them (`+0x4299DD0`), on the same thread. That one writes from an entry inside the stretch on (the third
//!   number of what [`SLOT`] gives), so the whole stretch is noted, not what a body writes of it. Without a lock the pointer is nought, and nothing is written.
//! * The vehicles, `0xA92D460` (0x58C bytes for each entry). The pointer of its lock (`+0xA92D468`) is read by one instruction, which keeps it in `rbx` for three
//!   calls of `memcpy` that fill an entry (0x258, 0x280 and 0xB4 bytes), and nobody jumps in between.
//!
//! These four calls are ours, do as they did, and note the bytes. The rest of a buffer is as it was at its unlock before, and that the card has.
//!
//! **What must hold, and why it does:**
//!
//! 1. *Each buffer by itself.* A row has three buffers with memory of their own, and the engine counts on what it wrote into one three frames ago (it keeps, for
//!    each body, in which of them its bones are). So notes are kept by address, and of a buffer seen for the first time, or after one went that lay there, all
//!    is copied.
//! 2. *Who writes late.* A note is taken before the bytes are written. Should a thread get the pointer just before the unlock and write behind it, a copy of
//!    all would bring its bytes at the buffer's next unlock. So what was noted before a buffer's last unlock is copied once more at the next, and a note for
//!    another buffer of the row waits for that one.
//! 3. *Nobody else writes them.* That is what was read above; `=check` looks at every unlock whether the card would have what the buffer holds, counts where
//!    it would not (`had changed elsewhere`), and copies all of it then. And every [`AGAIN`]th unlock of a buffer copies all of it in any case.
//! 4. *Held off, all is as ever*, and the notes go on: it can be let go again at any unlock.
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::engine::parts::NOTED_SLOTS;

/// To its first argument go a pointer (0: nowhere) and behind it, in 32 bits, how many entries.
const SLOT: usize = 0x4F9_A2E0;
const SLOT_CALL: (usize, [u8; 5]) = (0x2B9_C297, [0xE8, 0x44, 0xE0, 0x3F, 0x02]);
/// The bytes of one of its entries.
const ENTRY: u64 = 16;
const COPIES: [(usize, [u8; 5]); 3] =
    [(0x26_477F, [0xE8, 0xDC, 0xBD, 0xCD, 0x05]), (0x26_4795, [0xE8, 0xC6, 0xBD, 0xCD, 0x05]), (0x26_47AB, [0xE8, 0xB0, 0xBD, 0xCD, 0x05])];
/// The locks of the two, by which their unlock is known.
const LOCKS: [usize; 2] = [0x7BE_0330, 0xA92_D468];

/// So many notes are kept at once. With more, nothing is known of any buffer.
const MOST: usize = 8192;
/// So many buffers are known of each of the two (a row has up to three).
const ROW: usize = 4;
/// Every so many unlocks of a buffer all of it is copied.
const AGAIN: u64 = 256;
/// What lies no further apart is copied in one piece.
const NEAR: usize = 256;

/// A buffer of which the card has all that was not noted since.
struct Known {
    at: u64,
    len: u64,
    unlocks: u64,
    /// What was noted before its last unlock, in bytes from its first.
    last: Vec<Range<usize>>,
}

struct Notes {
    /// Where the engine was about to write, and how many bytes.
    written: Vec<(u64, u64)>,
    /// There were more than [`MOST`].
    lost: bool,
    known: Vec<Known>,
    /// For `=check`: what the card has of a buffer.
    has: Vec<(u64, Vec<u8>)>,
}

static NOTES: [Mutex<Notes>; 2] = [const { Mutex::new(Notes::new()) }; 2];
static BASE: AtomicUsize = AtomicUsize::new(0);
static CHECKS: AtomicBool = AtomicBool::new(false);
/// Unlocks of which only a part was copied, the bytes copied and those that were not, and how often something else had changed.
static PARTLY: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn notes(of: usize) -> MutexGuard<'static, Notes> {
    NOTES[of].lock().unwrap_or_else(PoisonError::into_inner)
}

/// Those that lie no further apart than [`NEAR`] as one, the first first.
fn joined(mut all: Vec<Range<usize>>) -> Vec<Range<usize>> {
    all.sort_unstable_by_key(|r| r.start);
    let mut rows: Vec<Range<usize>> = Vec::with_capacity(all.len());
    for r in all {
        match rows.last_mut() {
            Some(last) if r.start <= last.end + NEAR => last.end = last.end.max(r.end),
            _ => rows.push(r),
        }
    }
    rows
}

impl Notes {
    const fn new() -> Notes {
        Notes { written: Vec::new(), lost: false, known: Vec::new(), has: Vec::new() }
    }

    fn add(&mut self, at: u64, len: u64) {
        if at == 0 || len == 0 {
            return;
        }
        if self.written.len() < MOST {
            self.written.push((at, len));
        } else {
            self.lost = true;
        }
    }

    /// The buffer of `len` bytes at `at` is unlocked: what of it is to be copied, in bytes from its first. `None`: all of it.
    fn taken(&mut self, at: u64, len: u64, works: bool) -> Option<Vec<Range<usize>>> {
        let end = at + len;
        if std::mem::take(&mut self.lost) {
            self.written.clear();
            self.known.clear();
        }
        let Notes { written, known, .. } = self;
        let mut now = Vec::new();
        // (A note for another buffer of the row waits for that one's unlock; one for none that is known is of no use: of that all is copied.)
        written.retain(|&(from, bytes)| {
            let to = from.saturating_add(bytes);
            if from < end && to > at {
                now.push((from.max(at) - at) as usize..(to.min(end) - at) as usize);
                return false;
            }
            known.iter().any(|k| from < k.at + k.len && to > k.at)
        });
        let now = joined(now);
        let Some(k) = known.iter_mut().find(|k| k.at == at && k.len == len) else {
            known.retain(|k| k.at >= end || k.at + k.len <= at);
            if known.len() == ROW {
                known.remove(0);
            }
            known.push(Known { at, len, unlocks: 1, last: now });
            return None;
        };
        k.unlocks += 1;
        let before = std::mem::replace(&mut k.last, now.clone());
        (works && !k.unlocks.is_multiple_of(AGAIN)).then(|| joined(now.into_iter().chain(before).collect()))
    }

    /// For `=check`: with `parts` of `now` copied, whether the card has what the buffer holds. If not, all of it is copied, and the first byte that differs is
    /// said.
    fn compared(&mut self, at: u64, now: &[u8], parts: Option<Vec<Range<usize>>>) -> (Option<Vec<Range<usize>>>, Option<usize>) {
        let had = self.has.iter().position(|(a, has)| *a == at && has.len() == now.len());
        let (Some(parts), Some(had)) = (parts, had) else {
            self.has.retain(|(a, _)| *a != at);
            if self.has.len() == ROW {
                self.has.remove(0);
            }
            self.has.push((at, now.to_vec()));
            return (None, None);
        };
        let has = &mut self.has[had].1;
        parts.iter().for_each(|r| has[r.clone()].copy_from_slice(&now[r.clone()]));
        match has.iter().zip(now).position(|(a, b)| a != b) {
            None => (Some(parts), None),
            Some(first) => {
                has.copy_from_slice(now);
                (None, Some(first))
            }
        }
    }

    /// Nothing is known any more of what lies in these bytes.
    fn gone(&mut self, at: u64, len: u64) {
        let apart = |a: u64, n: u64| a >= at + len || a + n <= at;
        self.known.retain(|k| apart(k.at, k.len));
        self.has.retain(|(a, has)| apart(*a, has.len() as u64));
    }
}

/// Which of the two the lock is of, if this is in place.
pub(super) fn of(lock: usize) -> Option<usize> {
    if !NOTED_SLOTS.is_in_place() { None } else { LOCKS.iter().position(|&at| BASE.load(Relaxed) + at == lock) }
}

/// One of the two is unlocked: what of its `len` bytes at the title's address `at` is to be copied, in bytes from the first. `None`: all of it. `may`: its
/// memory is where the engine wrote, and the card's programs do not write it.
///
/// # Safety
/// `from` is the memory of the lock, readable for `len` bytes.
pub(super) unsafe fn taken(of: usize, at: u64, from: *const u8, len: u64, may: bool) -> Option<Vec<Range<usize>>> {
    let mut notes = notes(of);
    let mut parts = notes.taken(at, len, may && NOTED_SLOTS.works());
    if CHECKS.load(Relaxed) {
        // SAFETY: the caller's; the engine is through with writing it, as far as anybody knows: that is what is looked for.
        let now = unsafe { std::slice::from_raw_parts(from, len as usize) };
        let differs;
        (parts, differs) = notes.compared(at, now, parts);
        if let Some(first) = differs
            && PARTLY[3].fetch_add(1, Relaxed) < 16
        {
            tracing::warn!("PC renderer: buffers: {} at {at:#x} had changed at byte {first:#x} with no note of it", ["the bones", "the vehicles"][of]);
        }
    }
    drop(notes);
    let parts = parts?;
    let bytes = parts.iter().map(|r| r.len() as u64).sum::<u64>();
    [1, bytes, len - bytes].iter().zip(&PARTLY).for_each(|(&n, sum)| _ = sum.fetch_add(n, Relaxed));
    Some(parts)
}

/// A buffer is made where these bytes lie, or the one that lay there is gone.
pub(super) fn gone(at: u64, len: u64) {
    if NOTED_SLOTS.is_in_place() {
        (0..2).for_each(|of| notes(of).gone(at, len.max(1)));
    }
}

pub(super) fn line() -> String {
    let [unlocks, copied, left, wrong] = [0, 1, 2, 3].map(|n: usize| PARTLY[n].load(Relaxed));
    if !NOTED_SLOTS.is_in_place() {
        return String::new();
    }
    format!("; of the bones and the vehicles {unlocks} unlocks copied what the engine wrote ({} KiB, {} MiB left out), {wrong} had changed elsewhere", copied >> 10, left >> 20)
}

extern "system" fn slot(out: usize, body: u64, part: u64) -> u64 {
    // SAFETY: the title's function, called as it was here; it fills what it is given, which is its caller's (32 bytes).
    unsafe {
        let result = std::mem::transmute::<usize, extern "system" fn(usize, u64, u64) -> u64>(BASE.load(Relaxed) + SLOT)(out, body, part);
        let (at, entries) = ((out as *const u64).read_unaligned(), ((out + 8) as *const u32).read_unaligned());
        notes(0).add(at, u64::from(entries) * ENTRY);
        result
    }
}

extern "system" fn copies(to: usize, from: usize, bytes: usize) -> usize {
    notes(1).add(to as u64, bytes as u64);
    // SAFETY: what the engine asked its `memcpy` for.
    unsafe { std::ptr::copy_nonoverlapping(from as *const u8, to as *mut u8, bytes) };
    to
}

/// Puts ours in the places of the four calls, if it is wanted. If one of them is not what it was, all is as ever.
///
/// # Safety
/// `base` is where the game's program is mapped, of the build this is for, and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    CHECKS.store(std::env::var("XIAOHU_NATIVE_PC_NOTED_SLOTS").is_ok_and(|v| v.trim().eq_ignore_ascii_case("check")), Relaxed);
    if !CHECKS.load(Relaxed) && !NOTED_SLOTS.wanted() {
        return;
    }
    BASE.store(base, Relaxed);
    let sites = COPIES.map(|(at, was)| (at, was, copies as *const () as usize)).into_iter().chain([(SLOT_CALL.0, SLOT_CALL.1, slot as *const () as usize)]);
    let sites: Vec<_> = sites.collect();
    // (All of them first: with some of them ours and others not, notes would be taken that nobody asks for.)
    // SAFETY: the caller's: the title's code is mapped there.
    if let Some((at, ..)) = sites.iter().find(|(at, was, _)| unsafe { std::slice::from_raw_parts((base + at) as *const u8, 5) } != was) {
        return NOTED_SLOTS.is_not(&format!("the call at title+{at:#x} is another"));
    }
    for (at, was, by) in sites {
        // SAFETY: the caller's; it is compared once more. (Those that are ours already do as ever while the part is not in place.)
        if let Err(e) = unsafe { xiaohu_native_loader::call_site(base + at, &was, by) } {
            return NOTED_SLOTS.is_not(&format!("the call at title+{at:#x}: {e}"));
        }
    }
    NOTED_SLOTS.is_there("of the bones' and the vehicles' buffers only the entries the engine wrote are copied to the card");
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u64 = 0x10_0000;
    const B: u64 = 0x20_0000;
    const LEN: u64 = 0x1_0000;

    #[test]
    fn the_calls_are_those_of_the_two_functions() {
        let to = |(at, code): (usize, [u8; 5])| (at as i64 + 5 + i64::from(i32::from_le_bytes([code[1], code[2], code[3], code[4]]))) as usize;
        assert_eq!(to(SLOT_CALL), SLOT);
        // (The title's `memcpy`, as `through.rs` has it.)
        assert!(COPIES.into_iter().all(|site| site.1[0] == 0xE8 && to(site) == 0x5F4_0560));
    }

    #[test]
    fn a_buffer_seen_for_the_first_time_goes_whole_and_then_what_was_noted() {
        let mut n = Notes::new();
        n.add(A + 0x100, 0x40);
        assert_eq!(n.taken(A, LEN, true), None);
        // (What was noted before the last unlock goes once more: its bytes may have been written behind it.)
        assert_eq!(n.taken(A, LEN, true), Some(vec![0x100..0x140]));
        assert_eq!(n.taken(A, LEN, true), Some(vec![]));
        n.add(A + 0x4000, 0x10);
        n.add(A + 0x4000 + 0x10 + NEAR as u64, 0x10);
        n.add(A + 0x8000, 0x20);
        n.add(A + LEN - 8, 0x100);
        n.add(0, 0x100);
        n.add(A, 0);
        assert_eq!(n.taken(A, LEN, true), Some(vec![0x4000..0x4020 + NEAR, 0x8000..0x8020, (LEN - 8) as usize..LEN as usize]));
        assert!(n.written.is_empty());
    }

    #[test]
    fn each_buffer_of_a_row_has_its_own_notes() {
        let mut n = Notes::new();
        assert_eq!((n.taken(A, LEN, true), n.taken(B, LEN, true)), (None, None));
        n.add(A + 0x10, 0x10);
        // (A thread that got the pointer before the unlock of A notes this behind it: it waits for A's next unlock.)
        assert_eq!(n.taken(A, LEN, true), Some(vec![0x10..0x20]));
        n.add(A + 0x800, 0x10);
        n.add(B + 0x30, 0x10);
        assert_eq!(n.taken(B, LEN, true), Some(vec![0x30..0x40]));
        assert_eq!(n.written, vec![(A + 0x800, 0x10)]);
        assert_eq!(n.taken(A, LEN, true), Some(vec![0x10..0x20, 0x800..0x810]));
        // (One of another length there is another buffer; and a note for no buffer that is known does not stay.)
        n.add(0x90_0000, 0x10);
        assert_eq!(n.taken(A, LEN / 2, true), None);
        assert!(n.written.is_empty() && n.known.iter().all(|k| k.at != A || k.len == LEN / 2));
    }

    #[test]
    fn held_off_all_goes_and_the_notes_go_on() {
        let mut n = Notes::new();
        assert_eq!(n.taken(A, LEN, false), None);
        n.add(A + 0x10, 0x10);
        assert_eq!(n.taken(A, LEN, false), None);
        n.add(A + 0x400, 0x10);
        assert_eq!(n.taken(A, LEN, true), Some(vec![0x10..0x20, 0x400..0x410]));
    }

    #[test]
    fn now_and_then_and_with_too_many_notes_all_goes() {
        let mut n = Notes::new();
        let whole: Vec<u64> = (1..=2 * AGAIN).filter(|_| n.taken(A, LEN, true).is_none()).collect();
        assert_eq!(whole, [1, AGAIN, 2 * AGAIN]);
        (0..=MOST as u64).for_each(|i| n.add(A + i, 1));
        assert!(n.lost);
        assert_eq!(n.taken(A, LEN, true), None);
        assert_eq!(n.taken(A, LEN, true), Some(vec![]));
    }

    #[test]
    fn one_that_is_gone_is_not_known() {
        let mut n = Notes::new();
        assert_eq!((n.taken(A, LEN, true), n.taken(B, LEN, true)), (None, None));
        n.gone(A + LEN - 1, 1);
        assert_eq!((n.taken(A, LEN, true), n.taken(B, LEN, true)), (None, Some(vec![])));
    }

    #[test]
    fn the_check_finds_what_nobody_noted() {
        let mut n = Notes::new();
        let mut now = vec![1u8; LEN as usize];
        let unlock = |n: &mut Notes, now: &[u8]| {
            let parts = n.taken(A, LEN, true);
            n.compared(A, now, parts)
        };
        assert_eq!(unlock(&mut n, &now), (None, None));
        now[0x20] = 2;
        n.add(A + 0x20, 1);
        assert_eq!(unlock(&mut n, &now), (Some(vec![0x20..0x21]), None));
        now[0x9000] = 3;
        assert_eq!(unlock(&mut n, &now), (None, Some(0x9000)));
        // (All of it went then.)
        assert_eq!(unlock(&mut n, &now), (Some(vec![]), None));
    }
}
