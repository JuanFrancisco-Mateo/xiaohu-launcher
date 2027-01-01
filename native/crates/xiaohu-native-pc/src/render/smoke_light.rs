//! The bounced light on glass, smoke and particles has its constants in the frames in which the light caches rest (`XIAOHU_NATIVE_PC_SMOKE_LIGHT=1`, the
//! part `smoke_light`; off until a run has shown the pictures).
//!
//! With ray tracing the title keeps that light in a small volume in front of the camera and sends rays for it in every frame ([`TRACES`]). That program
//! leans on what the light caches' passes left bound: their constants, at [`CONSTANTS`]. In a frame in which the caches rest (`engine/probe_rest.rs`, on with
//! `XIAOHU_NATIVE_FASTER_RAYS`) none of those passes is recorded, and nothing is bound there. It then reads nought for the length of its rays and for the
//! number of the frame: no ray finds anything, none of `CS_RaytracingResolve` has a hit of theirs to shade, and a cell counts as one that sees the sky. In
//! 15 of 321 whole frames that were written down with rays it stood so; the three of them that were gone through were frames at rest.
//!
//! The constants themselves are right in such a frame: the title writes them in each (`tables()` there), always to one place, and the two programs that
//! smooth this light read them from it. So an empty entry is given what the last frame had there ([`Kept`]).
//!
//! It costs what the rays cost where they are long again, in every other frame at 60 a second.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

use super::records::{self, Words};
use crate::engine::parts::SMOKE_LIGHT;

/// `CS_GatherAlphaVBuffer_WithFar`.
const TRACES: u64 = 0x36f0_4a4e_d0ad_1d9b;
/// Where it has the caches' constants: the table's place among the root's parameters, and the entry. And their size.
pub(super) const CONSTANTS: (u8, u32) = (1, 13);
const BYTES: u32 = 0x230;
/// Older ones are not used: the caches rest for a few frames at the most.
const OLDEST: u64 = 60;
/// The place does not change in a run. If it does this often, nothing is kept any more (what was kept is never given back, for lists may name it).
const PLACES: u32 = 16;

/// The constants the program had last.
struct Kept {
    /// A copy of the engine's record of them, that stays.
    record: Option<&'static Words>,
    frame: u64,
    places: u32,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept::new());
/// Since the last line: how often the program ran, how often without its constants, and how often it was given them.
static RAN: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

impl Kept {
    const fn new() -> Kept {
        Kept { record: None, frame: 0, places: 0 }
    }

    /// The entry shows `words` in this frame: what it is to show instead, if it is empty and something may stand in.
    fn sees(&mut self, words: Option<&Words>, frame: u64) -> Option<&'static Words> {
        match words.and_then(records::constants_of) {
            Some((address, size)) if address != 0 && size == BYTES => {
                if self.record.and_then(records::constants_of) != Some((address, size)) {
                    self.record = (self.places < PLACES).then(|| {
                        self.places += 1;
                        &*Box::leak(Box::new(records::constants(address, size, records::NOWHERE)))
                    });
                }
                self.frame = frame;
                None
            }
            // (Something else there: nobody knows what it is.)
            Some((address, _)) if address != 0 => None,
            _ => self.record.filter(|_| frame.saturating_sub(self.frame) <= OLDEST),
        }
    }
}

/// Whether the program of this sum is the one.
#[inline]
pub(super) fn of(hash: u64) -> bool {
    hash == TRACES
}

/// It is to run with `words` at [`CONSTANTS`] (`None`: nothing was ever bound there): the record that stands in, if one does.
pub(super) fn stands_in(words: Option<&Words>, frame: u64) -> Option<u64> {
    let empty = words.and_then(records::constants_of).is_none_or(|(address, _)| address == 0);
    // (Asked each time: so the part is in place from the first frame on, and a scene may hold it.)
    let on = SMOKE_LIGHT.on();
    let kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner).sees(words, frame).filter(|_| on);
    RAN[0].fetch_add(1, Relaxed);
    RAN[1].fetch_add(empty.into(), Relaxed);
    RAN[2].fetch_add(kept.is_some().into(), Relaxed);
    kept.map(|record| std::ptr::from_ref(record) as u64)
}

/// For the log: since the last time.
pub(super) fn line() -> Option<String> {
    said(RAN.each_ref().map(|n| n.swap(0, Relaxed)))
}

fn said([ran, empty, given]: [u64; 3]) -> Option<String> {
    (empty > 0).then(|| {
        format!(
            "the light on glass and smoke: its rays went out {ran} times, {empty} of them in a frame at rest without their constants, which {given} were given again \
             (XIAOHU_NATIVE_PC_SMOKE_LIGHT; without them no ray finds anything)"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(address: u64, size: u32) -> Words {
        records::constants(address, size, records::NOWHERE)
    }

    #[test]
    fn an_empty_entry_is_given_what_was_there_last() {
        let mut kept = Kept::new();
        let (there, null) = (at(0x1_5fff_fc00, BYTES), at(0, 0));
        // Nothing was there yet.
        assert!(kept.sees(Some(&null), 1).is_none() && kept.sees(None, 1).is_none());
        // A frame that has them keeps them, and is left alone.
        assert!(kept.sees(Some(&there), 2).is_none());
        for empty in [Some(&null), None] {
            assert_eq!(kept.sees(empty, 3).and_then(records::constants_of), Some((0x1_5fff_fc00, BYTES)));
        }
        // Not long after, and not for ever.
        assert!(kept.sees(None, 2 + OLDEST).is_some() && kept.sees(None, 3 + OLDEST).is_none());
    }

    #[test]
    fn what_is_something_else_stays_and_is_not_kept() {
        let mut kept = Kept::new();
        assert!(kept.sees(Some(&at(0x1000, 0x50)), 1).is_none());
        assert!(kept.sees(None, 1).is_none(), "another size was kept");
    }

    #[test]
    fn one_place_is_kept_once_and_too_many_end_it() {
        let mut kept = Kept::new();
        (1..100).for_each(|frame| _ = kept.sees(Some(&at(0x1000, BYTES)), frame));
        assert_eq!(kept.places, 1);
        (2..100).for_each(|n| _ = kept.sees(Some(&at(n * 0x1000, BYTES)), 100));
        assert!(kept.places == PLACES && kept.sees(None, 100).is_none());
    }

    #[test]
    fn the_line_comes_only_if_something_was_missing() {
        assert_eq!(said([300, 0, 0]), None);
        assert!(said([300, 150, 0]).unwrap().contains("150 of them in a frame at rest without their constants, which 0 were given"));
        assert!(of(0x36f0_4a4e_d0ad_1d9b) && !of(0xb80c_d30e_37e3_fa05));
    }
}
