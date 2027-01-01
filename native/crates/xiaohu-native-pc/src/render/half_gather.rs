//! The probes' light worked out for every other point alone (`XIAOHU_NATIVE_GI_HALF_GATHER=1`, off by itself).
//!
//! Two programs give each point of the picture the light of the probes round it, in every frame ([`GATHERS`]); a third mixes that with the
//! frames before ([`MIXES`]). With the switch the two light the points whose x and y make an even sum, as a way of the title's own does (the
//! converter's `lower/half_light.rs`), and the third, which is ours on NVIDIA's cards, first gives each of the others the light of the four beside it,
//! by how near they are in depth (`shaders/replace/light_nearby.hlsli`).
//!
//! Each of the three asks for a word of its own ([`super::plan::Source::Halves`]), so a pack made before this has nobody who asks, and nothing changes.
//! A point that is left out and not filled would show what lay in its memory. So the filling comes first and goes last: the two begin only when the
//! third has been told to fill for some frames without a break, and it goes on for as many after they stopped.
//!
//! `XIAOHU_NATIVE_GI_HALF_GATHER=turns`, for a test: [`TURN`] frames so and as many as ever, in one run, with a line in the log at each turn.
//!
//! Not with Ray Reconstruction (which wants what the rays say as it is), and not in cutscenes (faces from near).
//!
//! **Without ray tracing** the switch does nothing: another one does, `XIAOHU_NATIVE_GI_HALF_GATHER_RAYLESS=1` (the part `half_gather_rayless`, off by
//! itself). The two programs run there as well, in full, 0.9 to 1.0 ms of an RTX 4070's 22 at 2560x1440 (run `opus-hitsrest-gpu`, 1 Jan 2027), though
//! `raise` of ours writes over the light they make (`render/estimate.rs`): what is left of their work is what rough things reflect of it, and that is
//! filled for a point left out as it is with rays. One pass of ours reads the light between the two and the third, at any point, to tell a room from the
//! open (`tell_rooms`), and a point that is left out has there whatever lay in that memory. So without rays one frame in [`WHOLE_EVERY`] gathers every
//! point, and `tell_rooms` runs in those frames alone ([`left_out_just_now`]): what it says is the light of a whole frame, eight frames old at the most.
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use crate::engine::parts::HALF_GATHER_RAYLESS;

const SWITCH: &str = "XIAOHU_NATIVE_GI_HALF_GATHER";
/// Without ray tracing: every so many frames the two light every point.
const WHOLE_EVERY: u64 = 8;

/// `CS_FinalGather_0_1_1_0` and `CS_FinalGather_1_1_1_0`.
const GATHERS: [u64; 2] = [0x2dc3_64df_5d32_78b8, 0x940c_2635_dc13_12f4];
/// `CS_ScreenProbes_TemporalResolve_ReflectiveCaustics`.
const MIXES: u64 = 0x34fb_51b8_a031_2e82;

/// So many frames the filling comes before and goes on after. (Lists are recorded on several threads, some a frame or two behind.)
const BESIDE: u64 = 4;
/// (Four looks of the card's clock.)
const TURN: u64 = 1200;

#[derive(Debug, Default)]
struct State {
    /// The last frame in which the third was told to fill, and since when it was without a break.
    filled: Option<u64>,
    since: u64,
    /// The last frame in which the two left points out.
    halved: Option<u64>,
    /// Without ray tracing: the last frame in which the two lit every point.
    whole: Option<u64>,
}

impl State {
    fn is_near(of: Option<u64>, frame: u64) -> bool {
        of.is_some_and(|last| frame <= last.saturating_add(BESIDE))
    }

    /// Whether the third fills now.
    fn fills(&mut self, frame: u64, wanted: bool) -> bool {
        if !(wanted || Self::is_near(self.halved, frame)) {
            self.filled = None;
            return false;
        }
        if !Self::is_near(self.filled, frame) {
            self.since = frame;
        }
        self.filled = self.filled.max(Some(frame));
        true
    }

    /// Whether the two leave every other point out now.
    fn halves(&mut self, frame: u64, wanted: bool) -> bool {
        let on = wanted && Self::is_near(self.filled, frame) && frame >= self.since.saturating_add(BESIDE);
        if on {
            self.halved = self.halved.max(Some(frame));
        }
        on
    }

    /// Whether the two light every point in this frame although they leave points out in this run: without ray tracing, where [`WHOLE_EVERY`] frames have gone
    /// by since they last did (see the head). `on`: [`Self::halves`]. (Counted from that frame, not by the frame's own number: where the light rests in every
    /// other frame, `engine/gather_rest.rs`, the two are not even asked there, and the numbers that are left may never be a multiple of eight.)
    fn whole_again(&mut self, rays: bool, frame: u64, on: bool) -> bool {
        // (Both programs of a frame do the same.)
        let whole = !on || !rays && self.whole.is_none_or(|last| frame == last || frame >= last.saturating_add(WHOLE_EVERY));
        if whole {
            self.whole = self.whole.max(Some(frame));
        }
        whole
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    Never,
    Always,
    InTurns,
}

impl Asked {
    fn now(self, frame: u64) -> bool {
        match self {
            Self::Never => false,
            Self::Always => true,
            Self::InTurns => (frame / TURN).is_multiple_of(2),
        }
    }
}

/// What this run asks for. `with_rays`: [`SWITCH`] says so, or the word for faster ray tracing, and `turns`: it says `turns`; `without`: the part for a run
/// without ray tracing is wanted. Each counts in its own kind of run alone.
fn chosen(rays: bool, with_rays: bool, turns: bool, without: bool) -> Asked {
    match (rays, with_rays, without) {
        (true, true, _) if turns => Asked::InTurns,
        (true, true, _) | (false, _, true) => Asked::Always,
        _ => Asked::Never,
    }
}

fn asked() -> Asked {
    static ASKED: OnceLock<Asked> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let turns = std::env::var(SWITCH).is_ok_and(|v| v.trim().eq_ignore_ascii_case("turns"));
        let with_rays = turns || xiaohu_native_core::switch::on(SWITCH) || super::faster_rays::asks(SWITCH);
        let without = HALF_GATHER_RAYLESS.wanted();
        // (Nobody is asked whether rays find anything where neither switch says a word: as before.)
        if !with_rays && !without {
            return Asked::Never;
        }
        let rays = super::light::rays();
        let asked = chosen(rays, with_rays, turns, without);
        if asked == Asked::Never {
            if with_rays && !rays {
                tracing::info!("PC renderer: ray tracing is off, so every point's bounced light is worked out as ever ({SWITCH} counts with it alone; without it {SWITCH}_RAYLESS)");
            }
            return Asked::Never;
        }
        // (No other card's pack has the two that leave points out, and an Intel card's has the third: it would fill points that are lit.)
        if !super::card::is_nvidias() {
            tracing::info!("PC renderer: every point's bounced light is worked out as ever ({SWITCH} counts with an NVIDIA card alone)");
            return Asked::Never;
        }
        if !rays {
            tracing::info!("PC renderer: ray tracing is off, and the probes' light is worked out for every other point all the same, for every point in one frame of {WHOLE_EVERY} ({SWITCH}_RAYLESS)");
        }
        asked
    })
}

thread_local! {
    /// What [`word`] said to the last of the two this thread recorded.
    static LEFT_OUT: Cell<bool> = const { Cell::new(false) };
}

/// Whether the dispatch of the two that this thread recorded last left every other point out: its pictures then hold this frame's light at the others
/// alone. (For the pass of ours that follows right behind it, `render/estimate.rs`. A pack without the words never asks, and nothing is left out.)
pub(super) fn left_out_just_now() -> bool {
    LEFT_OUT.with(Cell::get)
}

/// The word of program `program` in `frame`.
pub(super) fn word(program: Option<u64>, frame: u64) -> u32 {
    static STATE: Mutex<State> = Mutex::new(State { filled: None, since: 0, halved: None, whole: None });
    static LAST: AtomicBool = AtomicBool::new(false);
    static SAID: AtomicBool = AtomicBool::new(false);
    let asked = asked();
    if asked == Asked::Never {
        return 0;
    }
    let rays = super::light::rays();
    // (Without ray tracing it is a part that may take turns or be held off by a scene: asked in every frame.)
    let wanted = asked.now(frame) && !super::rr::makes() && !crate::script_watch::cutscene_plays() && (rays || HALF_GATHER_RAYLESS.on());
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let on = match program {
        Some(MIXES) => state.fills(frame, wanted),
        Some(p) if GATHERS.contains(&p) => {
            let on = state.halves(frame, wanted);
            let turned = LAST.swap(on, Relaxed) != on;
            if turned && (asked == Asked::InTurns || !SAID.swap(true, Relaxed)) {
                let which = if on { "every other point, and the rest take that of the four beside them" } else { "every point again" };
                tracing::info!(frame, "PC renderer: the probes' light is worked out for {which} ({SWITCH})");
            }
            // (The third goes on filling in such a frame: it is told by what the two did in the frames beside it.)
            let left_out = !state.whole_again(rays, frame, on);
            LEFT_OUT.with(|said| said.set(left_out));
            left_out
        }
        _ => false,
    };
    u32::from(on)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame as the title has it: the two, then the third.
    fn frame(s: &mut State, n: u64, wanted: bool) -> (bool, bool) {
        let halves = s.halves(n, wanted);
        (halves, s.fills(n, wanted))
    }

    #[test]
    fn no_point_is_left_out_that_is_not_filled() {
        let mut s = State::default();
        let mut began = None;
        for n in 100..400 {
            // (Switched back and forth, for a long and a short while.)
            let wanted = !(150..200).contains(&n) && n != 250 && !(300..302).contains(&n);
            let (halves, fills) = frame(&mut s, n, wanted);
            assert!(!halves || fills, "frame {n}");
            assert!(!halves || wanted, "frame {n}");
            if halves {
                began.get_or_insert(n);
            }
        }
        assert_eq!(began, Some(100 + BESIDE));
        assert!(frame(&mut s, 400, true).0);
    }

    #[test]
    fn each_switch_counts_in_its_own_kind_of_run() {
        // With rays: the switch, or the word for faster ray tracing; the part for runs without them changes nothing.
        assert_eq!([chosen(true, true, false, false), chosen(true, true, true, true), chosen(true, false, false, true)], [Asked::Always, Asked::InTurns, Asked::Never]);
        // Without: the part alone, and never in turns of its own (it takes turns as a part does).
        assert_eq!([chosen(false, true, true, false), chosen(false, false, false, true), chosen(false, true, true, true)], [Asked::Never, Asked::Always, Asked::Always]);
        assert_eq!(chosen(false, false, false, false), Asked::Never);
    }

    /// Without rays a pass of ours reads the two's light at points they leave out: it must never be older than the frames between two whole ones.
    #[test]
    fn without_rays_every_point_is_lit_in_one_frame_of_eight_and_the_filling_never_stops() {
        // (`apart`: 2 where the light rests in every other frame, and the two are not recorded there, whichever of the frames that are.)
        for (apart, at) in [(1, 0), (2, 0), (2, 1), (3, 2)] {
            let mut s = State::default();
            let (mut whole, mut halved, mut all) = (100, 0, 0);
            for n in 100..1000 {
                if n % apart == at {
                    let on = s.halves(n, true);
                    let left_out = [(); 2].map(|()| !s.whole_again(false, n, on));
                    assert!(left_out[0] == left_out[1], "both programs of frame {n} alike");
                    if left_out[0] {
                        halved += 1;
                        assert!(n - whole < WHOLE_EVERY, "frame {n}, and the last whole one is {whole}");
                    } else {
                        whole = n;
                    }
                    all += 1;
                }
                assert!(s.fills(n, true), "frame {n}");
            }
            assert!(halved * 2 > all, "{halved} of {all}, one of {apart}");
        }
        // With rays nothing reads between the two and the third: no frame is whole but those in which nothing is left out anyway.
        let mut s = State::default();
        assert!((0..64).all(|n| !s.whole_again(true, n, true)) && s.whole_again(true, 64, false));
    }

    #[test]
    fn nothing_is_left_out_where_nobody_asked() {
        assert!(!left_out_just_now());
        LEFT_OUT.with(|said| said.set(true));
        assert!(left_out_just_now());
        // (Another thread records its own dispatches.)
        assert!(!std::thread::spawn(left_out_just_now).join().unwrap());
        LEFT_OUT.with(|said| said.set(false));
    }

    #[test]
    fn a_test_takes_turns() {
        assert!((0..TURN).all(|n| Asked::InTurns.now(n)) && (TURN..2 * TURN).all(|n| !Asked::InTurns.now(n)) && Asked::InTurns.now(2 * TURN));
        assert!(Asked::Always.now(TURN) && !Asked::Never.now(0));
    }

    #[test]
    fn without_the_third_the_two_never_begin_and_soon_stop() {
        let mut s = State::default();
        assert!((0..100).all(|n| !s.halves(n, true)));
        for n in 100..120 {
            frame(&mut s, n, true);
        }
        assert!(s.halves(120, true));
        assert!((120 + BESIDE..200).all(|n| !s.halves(n, true)), "the title mixes with another program now");
        // And from the beginning when it comes back.
        s.fills(200, true);
        assert!(!s.halves(201, true));
    }

    #[test]
    fn the_filling_goes_on_after_the_two_have_stopped() {
        let mut s = State::default();
        for n in 0..20 {
            frame(&mut s, n, true);
        }
        let on: Vec<bool> = (20..30).map(|n| frame(&mut s, n, false).1).collect();
        assert_eq!(on.iter().filter(|f| **f).count() as u64, BESIDE);
        assert!(on[..BESIDE as usize].iter().all(|f| *f));
    }

    #[test]
    fn a_list_that_is_a_frame_behind_changes_nothing() {
        let mut s = State::default();
        for n in 0..20 {
            frame(&mut s, n, true);
        }
        assert_eq!(frame(&mut s, 18, true), (true, true));
        assert_eq!(frame(&mut s, 20, true), (true, true));
        assert_eq!((s.filled, s.halved), (Some(20), Some(20)));
    }
}
