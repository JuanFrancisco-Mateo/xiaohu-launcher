//! Colour tables that change nothing are not made anew in every frame (`XIAOHU_NATIVE_PC_TABLES_REST=1`; off until it is measured).
//!
//! Behind the picture the engine writes seven tables of 33 x 33 x 33 colours with [`SAME`], a program that gives every colour back as it is: stand-ins for
//! gradings that no place asks for. In the frames that were written down one of the seven was read, and six by nobody. What it writes goes by two numbers alone,
//! the step between two colours and how many there are ([`AT`]); it reads no texture.
//!
//! So each is written once and then left alone while it is still there: the texture is the same one, the two numbers are, and nobody else wrote it. The last
//! is known by how often the texture was given to somebody who writes ([`Tex::times_written`]): the engine does that for this program once a frame, so more than
//! once since the last look was somebody else. Every table is written again after [`AGAIN`] frames all the same.
//!
//! The engine's barriers stay as they are. If anything of this is not as it was thought, the engine's program runs.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::engine::Pipe;
use super::plan::Plan;
use super::recorder::Recorder;
use super::textures::Tex;
use crate::engine::parts::TABLES_REST;

/// `CS_LUT3DIdentity`.
pub(super) const SAME: u64 = 0x0560_ac64_6b35_8460;
/// Where its two numbers lie in its constants.
const AT: u64 = 1824;
const BYTES: u64 = 8;
/// A table is written again after so many frames, whatever is known of it.
const AGAIN: u64 = 64;
/// More tables than the engine has of them. (One that is gone falls out by its age.)
const MOST: usize = 32;

/// A table that was written.
struct Kept {
    id: u32,
    numbers: [u32; 2],
    /// How often it had been given to somebody who writes when it was last looked at.
    writes: u32,
    /// The frame in which it was written.
    made: u64,
}

struct Tables(Vec<Kept>);

static TABLES: Mutex<Tables> = Mutex::new(Tables(Vec::new()));
/// Since the last line: left alone, written, and those of which not everything was known.
static LEFT: AtomicU64 = AtomicU64::new(0);
static MADE: AtomicU64 = AtomicU64::new(0);
static UNKNOWN: AtomicU64 = AtomicU64::new(0);

fn tables() -> MutexGuard<'static, Tables> {
    TABLES.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Tables {
    /// Whether the texture still holds the table of these numbers. If not, it is taken down as written now: the caller sees to that.
    fn is_there(&mut self, id: u32, numbers: [u32; 2], writes: u32, frame: u64) -> bool {
        let young = |k: &Kept| k.made <= frame && frame - k.made < AGAIN;
        if let Some(k) = self.0.iter_mut().find(|k| k.id == id) {
            // (Once is for the program that is about to run.)
            let there = young(&*k) && k.numbers == numbers && writes.wrapping_sub(k.writes) <= 1;
            k.writes = writes;
            if !there {
                (k.numbers, k.made) = (numbers, frame);
            }
            return there;
        }
        if self.0.len() >= MOST {
            self.0.retain(young);
        }
        if self.0.len() < MOST {
            self.0.push(Kept { id, numbers, writes, made: frame });
        }
        false
    }
}

/// Whether tables may rest now.
pub(super) fn rests() -> bool {
    TABLES_REST.on()
}

impl Recorder {
    /// Whether the table the program [`SAME`] is about to write is there already.
    ///
    /// # Safety
    /// As [`Recorder::says`], for a dispatch of that program, behind its barriers and with its arguments set; if the answer is no, it is recorded.
    pub(super) unsafe fn table_is_there(&mut self, pipe: Pipe, plan: &Plan) -> bool {
        // SAFETY: the caller's.
        let Some((tex, numbers)) = (unsafe { self.table_said(pipe, plan) }) else {
            UNKNOWN.fetch_add(1, Relaxed);
            return false;
        };
        let frame = self.shared().space.frames();
        let there = tables().is_there(tex.id, numbers, tex.times_written(), frame);
        (if there { &LEFT } else { &MADE }).fetch_add(1, Relaxed);
        there
    }

    /// The one volume it writes, and its two numbers. `None`: there is not just one of each, or the texture shares its memory with others.
    ///
    /// # Safety
    /// As [`Self::table_is_there`].
    unsafe fn table_said(&mut self, pipe: Pipe, plan: &Plan) -> Option<(Arc<Tex>, [u32; 2])> {
        // (What it takes from the heap by a number alone may be either, and is looked at as both.)
        let by_number = || plan.slot_entries.iter().copied();
        let written = plan.stages.iter().flat_map(|s| &s.uavs).flat_map(|run| &run.views).map(|(_, v)| (v.slot, v.entry));
        let mut table: Option<Arc<Tex>> = None;
        for place in written.chain(by_number()) {
            // SAFETY: the caller's.
            let Some(tex) = unsafe { self.picture_said(pipe, place) }.filter(|t| t.title.volume() && t.written()) else { continue };
            if table.as_ref().is_some_and(|had| had.id != tex.id) {
                return None;
            }
            table = Some(tex);
        }
        let table = table.filter(|t| t.alias_slot.is_none())?;
        let constants = plan.stages.iter().flat_map(|s| s.cbvs.iter().map(|v| (v.slot, v.entry)).chain(s.raw_srvs.iter().map(|v| (v.slot, v.entry))));
        let mut numbers: Option<[u32; 2]> = None;
        for (slot, entry) in constants.chain(by_number()) {
            // SAFETY: the caller's.
            let Some((address, len)) = (unsafe { self.bytes_said(pipe, slot, entry) }) else { continue };
            if len < AT + BYTES {
                continue;
            }
            let mut now = [0u32; 2];
            // SAFETY: the room is that large; the engine wrote a dispatch's constants before it asks for the dispatch.
            if !unsafe { self.shared().space.read(address + AT, now.as_mut_ptr().cast(), BYTES) } || numbers.is_some_and(|had| had != now) {
                return None;
            }
            numbers = Some(now);
        }
        // (A table of no colours would say that these are not its numbers.)
        Some((table, numbers.filter(|n| n[1] != 0)?))
    }
}

/// For the log: since the last time.
pub(super) fn line() -> Option<String> {
    let [left, made, unknown] = [&LEFT, &MADE, &UNKNOWN].map(|n| n.swap(0, Relaxed));
    said(left, made, unknown)
}

fn said(left: u64, made: u64, unknown: u64) -> Option<String> {
    (left + made + unknown > 0).then(|| {
        format!(
            "the colour tables: {left} that change nothing were still there and left alone, {made} were written, {unknown} more were written because not \
             everything was known of them (XIAOHU_NATIVE_PC_TABLES_REST=0: always all)"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A step of a 32nd, and 33 colours a side.
    const NUMBERS: [u32; 2] = [0x3d00_0000, 33];

    #[test]
    fn a_table_is_written_once_and_then_left_alone() {
        let mut t = Tables(Vec::new());
        assert!(!t.is_there(7, NUMBERS, 1, 100), "nobody wrote it yet");
        for n in 1..AGAIN {
            assert!(t.is_there(7, NUMBERS, 1 + n as u32, 100 + n), "{n}");
        }
        // It is written again now and then, and rests from there on.
        assert!(!t.is_there(7, NUMBERS, 1 + AGAIN as u32, 100 + AGAIN));
        assert!(t.is_there(7, NUMBERS, 2 + AGAIN as u32, 101 + AGAIN));
        // Another texture is another table.
        assert!(!t.is_there(8, NUMBERS, 2 + AGAIN as u32, 101 + AGAIN));
    }

    #[test]
    fn whoever_else_writes_it_has_it_written_again() {
        let mut t = Tables(Vec::new());
        assert!(!t.is_there(7, NUMBERS, 5, 10));
        assert!(t.is_there(7, NUMBERS, 6, 11));
        // Given to a writer twice: one of them was somebody else. (So it is with the part held off for a while, too.)
        assert!(!t.is_there(7, NUMBERS, 8, 12));
        assert!(t.is_there(7, NUMBERS, 9, 13));
        // The count goes round.
        assert!(!t.is_there(9, NUMBERS, u32::MAX, 13));
        assert!(t.is_there(9, NUMBERS, 0, 14));
    }

    #[test]
    fn other_numbers_are_another_table() {
        let mut t = Tables(Vec::new());
        assert!(!t.is_there(7, NUMBERS, 1, 10));
        let other = [NUMBERS[0], 17];
        assert!(!t.is_there(7, other, 2, 11));
        assert!(t.is_there(7, other, 3, 12));
        assert!(!t.is_there(7, NUMBERS, 4, 13));
    }

    #[test]
    fn what_is_gone_makes_room() {
        let mut t = Tables(Vec::new());
        for id in 0..MOST as u32 {
            assert!(!t.is_there(id, NUMBERS, 1, 10));
        }
        // Full of young ones: the next is not kept, and is written every time.
        assert!(!t.is_there(99, NUMBERS, 1, 11) && !t.is_there(99, NUMBERS, 2, 12));
        assert_eq!(t.0.len(), MOST);
        // When they are old they go.
        assert!(!t.is_there(99, NUMBERS, 3, 10 + AGAIN));
        assert!(t.is_there(99, NUMBERS, 4, 11 + AGAIN));
        assert_eq!(t.0.len(), 1);
    }

    #[test]
    fn the_line_comes_only_if_there_is_something_to_say() {
        assert_eq!(said(0, 0, 0), None);
        assert!(said(2100, 7, 0).unwrap().contains("2100 that change nothing"));
        assert!(said(0, 0, 3).unwrap().contains("3 more were written"));
    }
}
