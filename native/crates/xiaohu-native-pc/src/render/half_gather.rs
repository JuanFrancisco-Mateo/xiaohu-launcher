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
//! Not with ray tracing off (our own estimate stands in the light's place), not with Ray Reconstruction (which wants what the rays say as it is), and
//! not in cutscenes (faces from near).
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

const SWITCH: &str = "XIAOHU_NATIVE_GI_HALF_GATHER";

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

fn asked() -> Asked {
    static ASKED: OnceLock<Asked> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let turns = std::env::var(SWITCH).is_ok_and(|v| v.trim().eq_ignore_ascii_case("turns"));
        if !turns && !xiaohu_native_core::switch::on(SWITCH) && !super::faster_rays::asks(SWITCH) {
            return Asked::Never;
        }
        // (No other card's pack has the two that leave points out, and an Intel card's has the third: it would fill points that are lit.)
        if !super::card::is_nvidias() {
            tracing::info!("PC renderer: every point's bounced light is worked out as ever ({SWITCH} counts with an NVIDIA card alone)");
            return Asked::Never;
        }
        if !super::light::rays() {
            tracing::info!("PC renderer: ray tracing is off, so every point's bounced light is worked out as ever ({SWITCH} counts with it alone)");
            return Asked::Never;
        }
        if turns { Asked::InTurns } else { Asked::Always }
    })
}

/// The word of program `program` in `frame`.
pub(super) fn word(program: Option<u64>, frame: u64) -> u32 {
    static STATE: Mutex<State> = Mutex::new(State { filled: None, since: 0, halved: None });
    static LAST: AtomicBool = AtomicBool::new(false);
    static SAID: AtomicBool = AtomicBool::new(false);
    let asked = asked();
    if asked == Asked::Never {
        return 0;
    }
    let wanted = asked.now(frame) && !super::rr::makes() && !crate::script_watch::cutscene_plays();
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
            on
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
