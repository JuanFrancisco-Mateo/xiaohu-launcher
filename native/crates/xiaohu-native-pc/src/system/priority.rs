//! The process's priority class (docs/PC_SYSTEM.md, "Threads").
//!
//! `XIAOHU_NATIVE_PROCESS_PRIORITY`: unset it is `auto`; `1` or `above`, `high`,
//! and `0`, `off` or `normal` leave it as it is. Ported from Classic's
//! `XIAOHU_PROCESS_PRIORITY` (`apps/xiaohu/src/process_priority.rs`), which
//! measured it on 24 Dec 2026 on a PC with 16 logical processors and 14 busy
//! programs beside the game: one frame in a hundred over 28 and 29 ms with the
//! class kept against 78 without, the longest 33 and 35 against 219.
//!
//! When it is on, the class is also kept: Windows was seen in Classic to give it
//! back to normal while the game ran, and every thread of the game with it. So
//! once a second, from the frame that is shown ([`look`]), the class is looked
//! at: put back when it went back to normal, and lowered again when `auto` no
//! longer wants it.
//!
//! `auto` is the careful form: above normal only on a PC with at least
//! [`AUTO_LEAST_PROCESSORS`] logical processors, only while the game's window is
//! in front, and only once the world is drawn. Before that our shader workers
//! fill every processor, and raised they would stand before a voice chat or a
//! recorder for minutes.
use std::ffi::OsStr;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetPriorityClass, HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS,
    NORMAL_PRIORITY_CLASS, REALTIME_PRIORITY_CLASS, SetPriorityClass,
};

use super::tasks::lock;

const VAR: &str = "XIAOHU_NATIVE_PROCESS_PRIORITY";
/// Accepted values (read as `xiaohu_native_core::switch::word_in` reads them).
const ACCEPTED: [&str; 7] = ["0", "off", "normal", "1", "above", "high", "auto"];
/// Below this many logical processors `auto` changes nothing. The game keeps 9
/// to 12 of them busy, so on 6, 8 or 12 a raised game leaves next to nothing to
/// the programs of normal priority beside it.
const AUTO_LEAST_PROCESSORS: usize = 16;
/// How often the class is looked at.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// After this many times it is left as it is: somebody else insists.
const MOST_GIVEN_BACK: u32 = 60;

/// The class `XIAOHU_NATIVE_PROCESS_PRIORITY` asks for. `REALTIME_PRIORITY_CLASS`
/// is intentionally absent and never selectable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Priority {
    AboveNormal,
    High,
    /// Above normal in play and in front, on a PC with processors to spare.
    Auto,
}

impl Priority {
    /// Raw Win32 `dwPriorityClass` value for `SetPriorityClass`.
    const fn class(self) -> u32 {
        match self {
            Self::AboveNormal | Self::Auto => ABOVE_NORMAL_PRIORITY_CLASS,
            Self::High => HIGH_PRIORITY_CLASS,
        }
    }
}

/// Reads `XIAOHU_NATIVE_PROCESS_PRIORITY`: unset or blank is `auto`; `0`, `off`,
/// `normal` or an unknown word (which `word_in` warns about) leave the process
/// alone.
fn wanted(value: Option<&OsStr>) -> Option<Priority> {
    if value.is_none_or(|v| v.to_str().is_some_and(|s| s.trim().is_empty())) {
        return Some(Priority::Auto);
    }
    match xiaohu_native_core::switch::word_in(VAR, value, &ACCEPTED) {
        Some("1" | "above") => Some(Priority::AboveNormal),
        Some("high") => Some(Priority::High),
        Some("auto") => Some(Priority::Auto),
        _ => None,
    }
}

fn auto_applies(processors: usize) -> bool {
    processors >= AUTO_LEAST_PROCESSORS
}

/// The mode that holds on a PC with `processors` logical processors: `auto` does
/// nothing with fewer than [`AUTO_LEAST_PROCESSORS`].
fn armed(mode: Option<Priority>, processors: usize) -> Option<Priority> {
    match mode {
        Some(Priority::Auto) if !auto_applies(processors) => None,
        mode => mode,
    }
}

/// What one look does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Leave,
    Raise,
    Lower,
}

/// Whether the raised class went back to normal. Any other class was chosen by
/// somebody (Task Manager, a tool of the player's) and stays.
fn class_lost(asked: u32, now: u32) -> bool {
    asked != NORMAL_PRIORITY_CLASS && now == NORMAL_PRIORITY_CLASS
}

/// What one look does, without asking Windows anything. `may_raise`: the
/// window is in front and the world is drawn (`auto` only). `held`: the class
/// is above normal through us; an above normal that is not ours stays, as does
/// any other class.
fn decision(mode: Option<Priority>, may_raise: bool, held: bool, now: u32) -> Step {
    match mode {
        None => Step::Leave,
        Some(Priority::Auto) => {
            if may_raise && now == NORMAL_PRIORITY_CLASS {
                Step::Raise
            } else if !may_raise && held && now == ABOVE_NORMAL_PRIORITY_CLASS {
                Step::Lower
            } else {
                Step::Leave
            }
        }
        // The class we set went back to normal: put it back.
        Some(fixed) if class_lost(fixed.class(), now) => Step::Raise,
        Some(_) => Step::Leave,
    }
}

/// Which losses are written down: the first three, then every tenth.
fn loss_is_logged(count: u32) -> bool {
    count <= 3 || count.is_multiple_of(10)
}

fn class_label(raw: u32) -> &'static str {
    match raw {
        0 => "unknown (GetPriorityClass failed)",
        IDLE_PRIORITY_CLASS => "IDLE_PRIORITY_CLASS",
        BELOW_NORMAL_PRIORITY_CLASS => "BELOW_NORMAL_PRIORITY_CLASS",
        NORMAL_PRIORITY_CLASS => "NORMAL_PRIORITY_CLASS",
        ABOVE_NORMAL_PRIORITY_CLASS => "ABOVE_NORMAL_PRIORITY_CLASS",
        HIGH_PRIORITY_CLASS => "HIGH_PRIORITY_CLASS",
        REALTIME_PRIORITY_CLASS => "REALTIME_PRIORITY_CLASS",
        _ => "other",
    }
}

/// The class Windows says this process has.
fn class_now() -> u32 {
    // SAFETY: reads the class of the current process.
    unsafe { GetPriorityClass(GetCurrentProcess()) }
}

/// Sets the class and says whether the process has it now. The answer of
/// `SetPriorityClass` is not enough: in a job object that holds the class it
/// reports success and changes nothing (measured in Classic, 24 Dec 2026).
fn set_and_read(class: u32) -> bool {
    // SAFETY: a plain class on the current process, and reading it.
    unsafe { SetPriorityClass(GetCurrentProcess(), class) != 0 && GetPriorityClass(GetCurrentProcess()) == class }
}

struct State {
    /// The mode in force; none: nothing is looked at any more.
    mode: Option<Priority>,
    /// `auto`: the class is above normal through us. A fixed class: ours from the start.
    held: bool,
    /// The first raise of `auto` was said in the log.
    said: bool,
    /// The first time `auto` put the class back to normal was said in the log.
    left: bool,
    losses: u32,
    last: Option<Instant>,
}

impl Default for State {
    fn default() -> Self {
        Self { mode: None, held: false, said: false, left: false, losses: 0, last: None }
    }
}

static STATE: Mutex<State> = Mutex::new(State { mode: None, held: false, said: false, left: false, losses: 0, last: None });
/// `auto` is on and wants a look each second (what the frame path takes first, without a lock).
static LOOKING: AtomicBool = AtomicBool::new(false);

/// Reads `XIAOHU_NATIVE_PROCESS_PRIORITY` once as the renderer comes up: sets a
/// fixed class now, or arms `auto` for the looks once a second. Failures from
/// `SetPriorityClass` or `GetPriorityClass` (including under Wine/Proton) are
/// logged and never stop the start.
pub(crate) fn begin() {
    let asked = wanted(std::env::var_os(VAR).as_deref());
    let processors = xiaohu_native_core::processors::usable();
    let Some(mode) = armed(asked, processors) else {
        if asked.is_some() {
            tracing::info!(processors, least = AUTO_LEAST_PROCESSORS, "process priority: unchanged, too few processors for auto ({VAR})");
        } else {
            tracing::info!("process priority: unchanged ({VAR} off)");
        }
        return;
    };
    let mut state = lock(&STATE);
    if mode == Priority::Auto {
        *state = State { mode: Some(mode), last: Some(Instant::now()), ..State::default() };
        LOOKING.store(true, Relaxed);
        return;
    }
    let class = mode.class();
    let raised = set_and_read(class);
    tracing::info!(requested = class_label(class), raised, actual = class_label(class_now()), "process priority: applied ({VAR})");
    // (When the process did not get it, there is nothing to keep, and no look each second.)
    *state = State { mode: raised.then_some(mode), held: raised, last: Some(Instant::now()), ..State::default() };
    LOOKING.store(raised, Relaxed);
}

/// With every frame shown: once a second the class is raised, lowered or put
/// back ([`decision`]). Nothing before [`begin`] turned a mode on.
pub(crate) fn look(now: Instant) {
    if !LOOKING.load(Relaxed) {
        return;
    }
    let mut state = lock(&STATE);
    let Some(mode) = state.mode else {
        LOOKING.store(false, Relaxed);
        return;
    };
    if state.last.is_some_and(|last| now.saturating_duration_since(last) < LOOK_EVERY) {
        return;
    }
    state.last = Some(now);
    if state.losses >= MOST_GIVEN_BACK {
        if mode == Priority::Auto {
            // SAFETY: a plain class on the current process.
            unsafe { SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS) };
        }
        state.mode = None;
        LOOKING.store(false, Relaxed);
        tracing::info!(losses = state.losses, "process priority: left at normal, something keeps taking it back ({VAR})");
        return;
    }
    let class = mode.class();
    let may_raise = !super::window::is_behind() && crate::render::frames::world_drawn();
    let actual = class_now();
    match decision(Some(mode), may_raise, state.held, actual) {
        Step::Leave => {
            // Gone while it was not wanted: nothing to give back.
            if mode == Priority::Auto && !may_raise && actual == NORMAL_PRIORITY_CLASS {
                state.held = false;
            }
        }
        Step::Raise => {
            let raised = set_and_read(class);
            if state.held {
                state.losses += 1;
                if loss_is_logged(state.losses) {
                    tracing::info!(
                        losses = state.losses,
                        given_back = raised,
                        wanted = class_label(class),
                        "process priority: the class went back to normal while the game ran ({VAR})"
                    );
                }
            } else if !state.said {
                state.said = true;
                tracing::info!(raised, "process priority: above normal from now on while the game is in front ({VAR}=auto)");
            }
            if !raised {
                state.mode = None;
                LOOKING.store(false, Relaxed);
                tracing::info!(losses = state.losses, "process priority: left at normal, something keeps taking it back ({VAR})");
                return;
            }
            state.held = true;
        }
        Step::Lower => {
            // SAFETY: a plain class on the current process.
            let lowered = unsafe { SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS) != 0 };
            state.held = false;
            if !state.left {
                state.left = true;
                tracing::info!(lowered, "process priority: normal again while the game is not in front ({VAR}=auto)");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_it_is_auto_and_off_stays_off() {
        assert_eq!(wanted(None), Some(Priority::Auto));
        assert_eq!(wanted(Some(OsStr::new(" "))), Some(Priority::Auto));
        assert_eq!(wanted(Some(OsStr::new(""))), Some(Priority::Auto));
        for off in ["0", "off", "normal", "realtime", "bogus"] {
            assert_eq!(wanted(Some(OsStr::new(off))), None, "{off}");
        }
        assert_eq!(wanted(Some(OsStr::new("above"))), Some(Priority::AboveNormal));
    }

    #[test]
    fn parse_process_priority_table() {
        let cases: &[(Option<&str>, Option<Priority>)] = &[
            // Unset / blank -> auto (the default).
            (None, Some(Priority::Auto)),
            (Some(""), Some(Priority::Auto)),
            (Some("   "), Some(Priority::Auto)),
            (Some(" \t\r\n "), Some(Priority::Auto)),
            // Explicit off / normal (case and padding ignored).
            (Some("0"), None),
            (Some(" 0 "), None),
            (Some("off"), None),
            (Some("OFF"), None),
            (Some("normal"), None),
            (Some(" Normal\r"), None),
            // Above normal (`1` / `above`).
            (Some("1"), Some(Priority::AboveNormal)),
            (Some(" 1 "), Some(Priority::AboveNormal)),
            (Some("above"), Some(Priority::AboveNormal)),
            (Some("ABOVE"), Some(Priority::AboveNormal)),
            (Some(" Above\r"), Some(Priority::AboveNormal)),
            // High.
            (Some("high"), Some(Priority::High)),
            (Some("HIGH"), Some(Priority::High)),
            (Some(" High "), Some(Priority::High)),
            // Auto.
            (Some("auto"), Some(Priority::Auto)),
            (Some(" Auto "), Some(Priority::Auto)),
            (Some("AUTO"), Some(Priority::Auto)),
            // Unknown words (and NEVER realtime) -> change nothing.
            (Some("realtime"), None),
            (Some("REALTIME"), None),
            (Some("2"), None),
            (Some("on"), None),
            (Some("true"), None),
            (Some("above_normal"), None),
            (Some("below"), None),
            (Some("idle"), None),
            (Some("bogus"), None),
        ];
        for &(value, expected) in cases {
            let actual = wanted(value.map(OsStr::new));
            assert_eq!(actual, expected, "value={value:?} -> expected {expected:?}, got {actual:?}");
        }
    }

    #[test]
    fn auto_leaves_small_processors_alone() {
        // 0: they could not be counted.
        for processors in [0, 4, 6, 8, 12, 15] {
            assert!(!auto_applies(processors), "{processors}");
            assert_eq!(armed(Some(Priority::Auto), processors), None, "{processors}");
        }
        for processors in [16, 20, 24, 32] {
            assert!(auto_applies(processors), "{processors}");
            assert_eq!(armed(Some(Priority::Auto), processors), Some(Priority::Auto), "{processors}");
        }
        // A fixed class is set on a small PC too.
        assert_eq!(armed(Some(Priority::High), 4), Some(Priority::High));
        assert_eq!(armed(None, 32), None);
    }

    #[test]
    fn the_decision_through_the_variable_the_pc_the_window_and_the_world() {
        let (normal, above) = (NORMAL_PRIORITY_CLASS, ABOVE_NORMAL_PRIORITY_CLASS);
        // (variable, processors, window in front, world drawn, class now) -> what a look does
        let of = |value: Option<&str>, processors: usize, in_front: bool, world: bool, now: u32| {
            let mode = armed(wanted(value.map(OsStr::new)), processors);
            decision(mode, in_front && world, false, now)
        };
        // Off: nothing, whatever the PC and the window.
        for in_front in [false, true] {
            for world in [false, true] {
                assert_eq!(of(Some("0"), 16, in_front, world, normal), Step::Leave);
                assert_eq!(of(Some("normal"), 16, in_front, world, normal), Step::Leave);
            }
        }
        // `auto` with 16 logical processors: raises only in front and once the world is drawn.
        assert_eq!(of(None, 16, false, false, normal), Step::Leave);
        assert_eq!(of(None, 16, false, true, normal), Step::Leave);
        assert_eq!(of(None, 16, true, false, normal), Step::Leave);
        assert_eq!(of(None, 16, true, true, normal), Step::Raise);
        // With fewer processors `auto` is off by itself.
        assert_eq!(of(None, 15, true, true, normal), Step::Leave);
        assert_eq!(of(Some("auto"), 8, true, true, normal), Step::Leave);
        // A fixed class is put back even before the world is there, and without the window in front.
        for value in ["above", "1", "high"] {
            assert_eq!(of(Some(value), 4, false, false, normal), Step::Raise, "{value}");
            assert_eq!(of(Some(value), 4, true, true, normal), Step::Raise, "{value}");
            // Kept, or chosen by somebody else: hands off.
            assert_eq!(of(Some(value), 16, true, true, above), Step::Leave, "{value}");
            assert_eq!(of(Some(value), 16, true, true, HIGH_PRIORITY_CLASS), Step::Leave, "{value}");
        }
    }

    #[test]
    fn auto_raises_in_front_and_takes_back_only_its_own() {
        let (above, normal) = (ABOVE_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS);
        let auto = Some(Priority::Auto);
        assert_eq!(decision(auto, true, false, normal), Step::Raise);
        assert_eq!(decision(auto, true, true, normal), Step::Raise, "given back while in play");
        assert_eq!(decision(auto, true, true, above), Step::Leave);
        assert_eq!(decision(auto, false, true, above), Step::Lower);
        assert_eq!(decision(auto, false, false, above), Step::Leave, "not ours");
        assert_eq!(decision(auto, false, false, normal), Step::Leave);
        // Chosen by somebody else, or not readable: hands off.
        for now in [0, IDLE_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS] {
            for (may_raise, held) in [(false, false), (false, true), (true, false), (true, true)] {
                assert_eq!(decision(auto, may_raise, held, now), Step::Leave, "{now:#x}");
            }
        }
    }

    #[test]
    fn only_a_class_back_at_normal_is_given_back() {
        for asked in [ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS] {
            assert!(class_lost(asked, NORMAL_PRIORITY_CLASS));
            // Kept, chosen by somebody else, or not readable: hands off.
            for now in [asked, IDLE_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, REALTIME_PRIORITY_CLASS, 0] {
                assert!(!class_lost(asked, now), "{asked:#x} against {now:#x}");
            }
        }
        assert!(!class_lost(NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS));
        let logged: Vec<u32> = (1..=30).filter(|&n| loss_is_logged(n)).collect();
        assert_eq!(logged, [1, 2, 3, 10, 20, 30]);
    }

    #[test]
    fn win32_class_constants_match_and_never_request_realtime() {
        assert_eq!(Priority::AboveNormal.class(), ABOVE_NORMAL_PRIORITY_CLASS);
        assert_eq!(Priority::Auto.class(), ABOVE_NORMAL_PRIORITY_CLASS);
        assert_eq!(Priority::High.class(), HIGH_PRIORITY_CLASS);
        assert_ne!(Priority::AboveNormal.class(), REALTIME_PRIORITY_CLASS);
        assert_ne!(Priority::High.class(), REALTIME_PRIORITY_CLASS);

        assert_eq!(class_label(0), "unknown (GetPriorityClass failed)");
        assert_eq!(class_label(IDLE_PRIORITY_CLASS), "IDLE_PRIORITY_CLASS");
        assert_eq!(class_label(BELOW_NORMAL_PRIORITY_CLASS), "BELOW_NORMAL_PRIORITY_CLASS");
        assert_eq!(class_label(NORMAL_PRIORITY_CLASS), "NORMAL_PRIORITY_CLASS");
        assert_eq!(class_label(ABOVE_NORMAL_PRIORITY_CLASS), "ABOVE_NORMAL_PRIORITY_CLASS");
        assert_eq!(class_label(HIGH_PRIORITY_CLASS), "HIGH_PRIORITY_CLASS");
        assert_eq!(class_label(REALTIME_PRIORITY_CLASS), "REALTIME_PRIORITY_CLASS");
        assert_eq!(class_label(0xDEAD), "other");
    }
}
