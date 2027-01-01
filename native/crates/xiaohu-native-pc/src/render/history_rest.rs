//! The engine's own smoothing over time goes without its search for what was hidden a frame ago, where DLSS or FSR makes the picture
//! (`XIAOHU_NATIVE_PC_HISTORY_REST=1`; off until it is measured and looked at).
//!
//! With an upscaler the engine leaves out its own smoothing of the picture, but it goes on making a smoothed picture of half the drawn width and height
//! (`CS_SceneColorTemporalResolveDualOutputDOFAware`): that is what the haze spreads light from and what things out of focus are blurred from. For that alone two
//! programs run over every drawn point: [`DEPTHS`] moves this frame's depth to where it was, [`MASK`] compares it with the last frame's and says how much of
//! each point was hidden then (0: nothing). In 131 whole frames that were written down (streets by day and night, rooms, a tunnel, a boat; with rays, without, with
//! Ray Reconstruction) nobody else read what they write.
//!
//! Here neither runs, and the mask says nought everywhere: nothing was hidden. Where nothing moves it says that anyway. Else the smoothing keeps more of the frame
//! before at the edges of what moves (0.95 and not a quarter), but still holds it within what the points around have now, as it does with every point. So at
//! the most the blur behind something that moves is a few frames late there.
//!
//! The nought is written in every frame, by the pass that stands in for rays without a hit (`Recorder::was_hidden_nowhere`, `estimate.rs`): so it holds for a
//! texture made anew, and for one whose memory somebody else has had.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::upscaler;
use crate::engine::parts::HISTORY_REST;

/// `CS_ReconstructSurfaces`.
const DEPTHS: u64 = 0x11bb_ed94_ee7a_3243;
/// `CS_Disocclusion`.
const MASK: u64 = 0x488b_12f5_81b3_7bfc;
/// Where [`MASK`] has the picture it writes its answer to (the other it writes, 6, is for itself in the next frame), and that one's format: a byte a point.
pub(super) const ANSWER: (u8, u32) = (1, 7);
pub(super) const ANSWERS_FORMAT: u32 = 61;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Depths,
    Mask,
}

/// Masks that were nought since the last line, and those whose picture was not found (the engine's program ran).
static NOUGHT: AtomicU64 = AtomicU64::new(0);
static MISSED: AtomicU64 = AtomicU64::new(0);

/// Which of the two a program of compute is.
#[inline]
pub(super) fn of(hash: u64) -> Option<Step> {
    match hash {
        DEPTHS => Some(Step::Depths),
        MASK => Some(Step::Mask),
        _ => None,
    }
}

/// Whether they rest now. (One of the two alone does no harm: without the depths the engine clears their picture all the same, and the mask goes by the kinds
/// of things; without the mask nobody reads the depths.)
pub(super) fn rests() -> bool {
    chosen(|| HISTORY_REST.on(), upscaler::will_be_own, crate::script_watch::cutscene_plays)
}

/// `own`: the engine makes the picture itself, and its smoothing of the whole picture may want the mask. In cutscenes much is out of focus, and there is time.
fn chosen(wanted: impl FnOnce() -> bool, own: impl FnOnce() -> bool, cutscene: impl FnOnce() -> bool) -> bool {
    wanted() && !own() && !cutscene()
}

/// The mask's picture was there to be made nought, or not.
pub(super) fn counts(there: bool) {
    let of = if there { &NOUGHT } else { &MISSED };
    of.fetch_add(1, Relaxed);
}

/// For the log: since the last time.
pub(super) fn line() -> Option<String> {
    said(NOUGHT.swap(0, Relaxed), MISSED.swap(0, Relaxed))
}

fn said(nought: u64, missed: u64) -> Option<String> {
    (nought + missed > 0).then(|| {
        format!(
            "the engine's smoothing for haze and blur: {nought} frames without the search for what was hidden before, {missed} in which its picture was not \
             found (XIAOHU_NATIVE_PC_HISTORY_REST=0: always with it)"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_two_programs_are_meant() {
        assert_eq!(of(0x11bb_ed94_ee7a_3243), Some(Step::Depths));
        assert_eq!(of(0x488b_12f5_81b3_7bfc), Some(Step::Mask));
        // The smoothing itself, the enlarged depth, and a program nobody knows.
        for other in [0xc89f_7bd3_8af4_f529, 0x53bf_43a0_abcc_da0e, 0] {
            assert_eq!(of(other), None, "{other:x}");
        }
    }

    #[test]
    fn they_rest_only_where_another_makes_the_picture_and_no_film_plays() {
        assert!(chosen(|| true, || false, || false));
        assert!(!chosen(|| true, || true, || false), "the engine's own upscaler");
        assert!(!chosen(|| true, || false, || true), "a cutscene");
        assert!(!chosen(|| false, || unreachable!("off costs no more than the question"), || unreachable!()));
    }

    #[test]
    fn the_line_comes_only_if_there_is_something_to_say() {
        assert_eq!(said(0, 0), None);
        assert!(said(300, 0).unwrap().contains("300 frames without"));
        assert!(said(0, 2).unwrap().contains("2 in which its picture was not found"));
    }
}
