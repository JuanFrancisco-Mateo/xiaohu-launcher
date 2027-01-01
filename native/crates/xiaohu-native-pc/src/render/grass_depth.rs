//! Does the title ask the depth before it draws a plant of the ground? A look at what it says to its own program (`XIAOHU_NATIVE_GRASS_LOOK=1`, off by itself:
//! it changes nothing and is for one run).
//!
//! `CS_Grass_BatchCull` goes over every plant of the ground that is near, one in a thread, and puts those that are to be drawn into lists, by their distance.
//! Among its tests is one against a pyramid of the depth: the ball round the plant, four texels of the level in which it is no larger than one. The record of
//! the view says whether that test is made ([`DEPTH`]) and which pyramids it asks, by their places in the view heap ([`PYRAMIDS`]); no table of the program has
//! them, so nothing that writes down a frame shows them.
//!
//! In the car park a part of the ground's plants costs half a millisecond and puts next to nothing into the picture (a trace of 1 Jan 2027, `PM-TRACE2.md`).
//! If the test is off, the title's own program could be told to make it. If it is on, only a finer one leaves out more.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

use super::files;

const SWITCH: &str = "XIAOHU_NATIVE_GRASS_LOOK";

/// `CS_Grass_BatchCull`.
const CULLS: u64 = 0x9209_777e_8fac_e9dd;
/// Where it has the list of its jobs, a word a group, and the records all of these name by their distance from its begin: the table's place among the root's
/// parameters, and the entry.
pub(super) const JOBS: (u8, u32) = (1, 0);
pub(super) const RECORDS: (u8, u32) = (0, 86);

/// In the record of the view: what is asked there, the scale of its depth, and the two pyramids (one or none of them).
const ASKS: u64 = 276;
const SCALE: u64 = 280;
const PYRAMIDS: [u64; 2] = [924, 928];
/// Its bit for the test against the depth.
const DEPTH: u32 = 32;
/// The bits of a pyramid's word that are a place in the view heap.
const PLACE: u32 = 0x07FF_FFFF;
/// One look in so many frames.
const EVERY: u64 = 64;

/// The frame from which on the next look is due.
static NEXT: AtomicU64 = AtomicU64::new(0);
/// Since the last line: looks that found the test on, off, and that found no view.
static LOOKS: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
/// What the last look found: the view's word, and for each pyramid the number of its texture and one (0: none).
static FOUND: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];

fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on(SWITCH))
}

/// Whether to look at the dispatch of this program in this frame.
#[inline]
pub(super) fn of(hash: u64, frame: u64) -> bool {
    if hash != CULLS || !wanted() || frame < NEXT.load(Relaxed) {
        return false;
    }
    NEXT.store(frame + EVERY, Relaxed);
    true
}

/// What the view of a job says: its word, and the pyramids' places in the view heap.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    asks: u32,
    pyramids: [Option<u32>; 2],
}

/// The view of the first job. `word`: reads one of the title's memory. None: there is nothing that looks like one.
fn view(jobs: u64, records: u64, word: impl Fn(u64) -> Option<u32>) -> Option<View> {
    let at = |offset: u32, more: u64| records.checked_add(u64::from(offset))?.checked_add(more);
    let job = word(jobs)?;
    let view = word(at(job, 0)?)?;
    let asks = word(at(view, ASKS)?)?;
    let scale = f32::from_bits(word(at(view, SCALE)?)?);
    // (Nobody else says what these bytes are, and what is no view would say anything.)
    if asks >= 1 << 16 || !(scale > 0.0 && scale < 1000.0) {
        return None;
    }
    let mut pyramids = [None; 2];
    for (pyramid, more) in pyramids.iter_mut().zip(PYRAMIDS) {
        *pyramid = Some(word(at(view, more)?)?).filter(|word| *word != 0).map(|word| word & PLACE);
    }
    Some(View { asks, pyramids })
}

/// Looks at the jobs at `jobs` with the records at `records`, both the title's addresses. `texture`: the number of the texture at a place of the view heap.
pub(super) fn look(jobs: Option<u64>, records: Option<u64>, texture: impl Fn(u32) -> Option<u32>) {
    let word = |at: u64| {
        let mut bytes = [0; 4];
        files::copied(at, &mut bytes).then(|| u32::from_le_bytes(bytes))
    };
    let Some(found) = jobs.zip(records).and_then(|(jobs, records)| view(jobs, records, word)) else {
        LOOKS[2].fetch_add(1, Relaxed);
        return;
    };
    LOOKS[usize::from((found.asks & DEPTH) == 0)].fetch_add(1, Relaxed);
    FOUND[0].store(found.asks, Relaxed);
    for (to, place) in FOUND[1..].iter().zip(found.pyramids) {
        // (A place with a texture nobody here knows is told apart from none.)
        to.store(place.map_or(0, |place| texture(place).map_or(u32::MAX, |id| id + 1)), Relaxed);
    }
}

/// For the log: since the last time.
pub(super) fn line() -> Option<String> {
    said(LOOKS.each_ref().map(|n| n.swap(0, Relaxed)), FOUND.each_ref().map(|n| n.load(Relaxed)))
}

fn said([on, off, not]: [u32; 3], [asks, first, second]: [u32; 3]) -> Option<String> {
    let named = |id: u32| match id {
        0 => "none".to_owned(),
        u32::MAX => "one nobody knows".to_owned(),
        id => format!("tex{}", id - 1),
    };
    (on + off + not > 0).then(|| {
        format!(
            "the ground's plants: the title's own test against the depth was on in {on} looks and off in {off}, and {not} found no view; the last view asks {asks:#x}, \
             with the pyramids {} and {} ({SWITCH})",
            named(first),
            named(second)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: [u64; 2] = [0x1000, 0x2_8470_0000];

    /// A title's memory with one job, whose view has these four words.
    fn seen(asks: u32, scale: f32, pyramids: [u32; 2]) -> Option<View> {
        let (job, of) = (0x4_0000, 0x900);
        let words = [
            (AT[0], job),
            (AT[1] + u64::from(job), of),
            (AT[1] + u64::from(of) + 276, asks),
            (AT[1] + u64::from(of) + 280, scale.to_bits()),
            (AT[1] + u64::from(of) + 924, pyramids[0]),
            (AT[1] + u64::from(of) + 928, pyramids[1]),
        ];
        view(AT[0], AT[1], |at| words.iter().find(|(place, _)| *place == at).map(|(_, word)| *word))
    }

    #[test]
    fn a_view_says_whether_the_depth_is_asked_and_which() {
        assert_eq!(seen(0x124, 1.0, [0, 0x8000_0123]), Some(View { asks: 0x124, pyramids: [None, Some(0x123)] }));
        assert_eq!(seen(0x4, 1.5, [7, 0]), Some(View { asks: 4, pyramids: [Some(7), None] }));
    }

    #[test]
    fn what_is_no_view_is_not_taken_for_one() {
        for (asks, scale) in [(0x1_0000, 1.0), (u32::MAX, 1.0), (4, 0.0), (4, -1.0), (4, f32::NAN), (4, f32::INFINITY)] {
            assert_eq!(seen(asks, scale, [0, 1]), None, "{asks:#x} {scale}");
        }
        // Nothing to read, or a place past the end of all memory.
        assert_eq!(view(AT[0], AT[1], |_| None), None);
        assert_eq!(view(AT[0], u64::MAX, |_| Some(8)), None);
    }

    #[test]
    fn nobody_looks_who_was_not_asked() {
        assert!(!of(0, 100) && !of(0x4fb4_1636_9fc5_0b6e, 100));
        if std::env::var_os(SWITCH).is_none() {
            assert!(!of(CULLS, 100));
        }
    }

    #[test]
    fn the_line_says_what_was_found() {
        assert_eq!(said([0; 3], [0x24, 0, 59]), None);
        let line = said([7, 0, 1], [0x24, 0, 59]).unwrap();
        assert!(line.contains("on in 7 looks and off in 0, and 1 found no view") && line.contains("asks 0x24, with the pyramids none and tex58"), "{line}");
        assert!(said([0, 3, 0], [4, u32::MAX, 0]).unwrap().contains("one nobody knows and none"));
    }
}
