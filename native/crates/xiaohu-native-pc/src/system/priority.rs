//! The process's priority class (docs/PC_SYSTEM.md, "Threads"). After pull request 30 by JuanFrancisco-Mateo, who carried Classic's
//! `XIAOHU_PROCESS_PRIORITY` over (`apps/xiaohu/src/process_priority.rs`).
//!
//! `XIAOHU_NATIVE_PROCESS_PRIORITY`, off by itself: nobody has measured it in this engine. `auto`: above normal on a PC with at least
//! [`AUTO_LEAST_PROCESSORS`] processors, while the game's window is in front and once the world is drawn; before that the threads that make pipelines fill
//! every processor, and raised they would stand before a voice chat or a recorder for minutes. `1` or `above`: above normal from the first frame shown,
//! whatever the PC. `high`: the high class the same way. `0`, `off`, `normal` and no word: the process is left alone, and a frame pays one load of a flag.
//! There is no word for the realtime class.
//!
//! Only a process at the normal class is raised: one that the launcher put behind everything (`system/textures_ahead.rs`, the step before play), or whose
//! class a player chose in Task Manager, stays as it is. The class is looked at once a second from the frame that is shown ([`look`]): Windows was seen in
//! Classic to give it back to normal while the game ran, and then it is put back; `auto` lowers it again when the window goes behind another.
//!
//! It is a part (`engine/parts.rs`, `process_priority`): `XIAOHU_NATIVE_PC_PARTS=process_priority,nothing:600` has it take turns in one run, `auto` without
//! the count of processors where no word says which class. While it is held off the class is normal.
//!
//! What Classic measured (24 Dec 2026, 16 logical processors, 14 busy programs beside the game): one frame in a hundred over 28 and 29 ms with the class
//! kept against 78 without, the longest 33 and 35 against 219. That was another engine, and a PC that was full.
use std::ffi::OsStr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetPriorityClass, HIGH_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, SetPriorityClass,
};

use super::tasks::lock;
use crate::engine::parts::PROCESS_PRIORITY;

const VAR: &str = "XIAOHU_NATIVE_PROCESS_PRIORITY";
/// The words it takes (read as `xiaohu_native_core::switch::word_in` reads them).
const ACCEPTED: [&str; 7] = ["0", "off", "normal", "1", "above", "high", "auto"];
/// Below so many processors `auto` changes nothing. The game keeps 9 to 12 of them busy, so on 6, 8 or 12 a raised game leaves next to nothing to the
/// programs of normal priority beside it.
const AUTO_LEAST_PROCESSORS: usize = 16;
/// How often the class is looked at.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// After it went back to normal so often it is left there: somebody else insists.
const MOST_GIVEN_BACK: u32 = 60;

/// What the variable asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Priority {
    AboveNormal,
    High,
    /// Above normal in play and in front.
    Auto,
}

impl Priority {
    /// What `SetPriorityClass` is given.
    const fn class(self) -> u32 {
        match self {
            Self::AboveNormal | Self::Auto => ABOVE_NORMAL_PRIORITY_CLASS,
            Self::High => HIGH_PRIORITY_CLASS,
        }
    }
}

/// What the variable's value says. None: the process is left alone. That is so without a word, with an off word, and with one that is none of
/// [`ACCEPTED`] (`word_in` warns).
fn wanted(value: Option<&OsStr>) -> Option<Priority> {
    match xiaohu_native_core::switch::word_in(VAR, value, &ACCEPTED) {
        Some("1" | "above") => Some(Priority::AboveNormal),
        Some("high") => Some(Priority::High),
        Some("auto") => Some(Priority::Auto),
        _ => None,
    }
}

/// What holds on a PC with `processors` of them. `turns`: the part takes turns in this run, which puts it in place where no word says how, and is a wish
/// for it on any PC.
fn armed(asked: Option<Priority>, processors: usize, turns: bool) -> Option<Priority> {
    match asked {
        Some(Priority::Auto) if !turns && processors < AUTO_LEAST_PROCESSORS => None,
        None if turns => Some(Priority::Auto),
        asked => asked,
    }
}

/// Whether the class is to be raised just now. `works`: the part is not held off.
fn raised_now(mode: Priority, in_front: bool, world: bool, works: bool) -> bool {
    works && (mode != Priority::Auto || in_front && world)
}

/// What one look does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Leave,
    Raise,
    Lower,
}

/// What one look does, without asking Windows anything. `raised`: [`raised_now`]; `held`: the class is `class` through us; `now`: what Windows says it
/// is (nought: it did not say). Only a normal class is raised, and only our own is taken back: any other was chosen by somebody.
fn decision(raised: bool, held: bool, class: u32, now: u32) -> Step {
    if raised && now == NORMAL_PRIORITY_CLASS {
        Step::Raise
    } else if !raised && held && now == class {
        Step::Lower
    } else {
        Step::Leave
    }
}

/// Which losses the log has: the first three, then every tenth.
fn loss_is_logged(count: u32) -> bool {
    count <= 3 || count.is_multiple_of(10)
}

fn class_now() -> u32 {
    // SAFETY: a plain question about this process.
    unsafe { GetPriorityClass(GetCurrentProcess()) }
}

/// Sets the class and says whether the process has it now. What `SetPriorityClass` answers is not enough: in a job object that holds the class it says
/// yes and changes nothing (seen in Classic, 24 Dec 2026).
fn set_and_read(class: u32) -> bool {
    // SAFETY: a plain class of this process's, and the question for it.
    unsafe { SetPriorityClass(GetCurrentProcess(), class) != 0 && GetPriorityClass(GetCurrentProcess()) == class }
}

struct State {
    /// None: nothing is looked at (any more).
    mode: Option<Priority>,
    /// The class is raised through us.
    held: bool,
    /// Whether the part worked at the last look: a turn that begins is followed at once.
    worked: bool,
    /// The first raise and the first lowering were said in the log.
    said: [bool; 2],
    losses: u32,
    last: Option<Instant>,
}

static STATE: Mutex<State> = Mutex::new(State { mode: None, held: false, worked: true, said: [false; 2], losses: 0, last: None });
/// Somebody asked for a class: what a frame looks at first, without a lock.
static LOOKING: AtomicBool = AtomicBool::new(false);

/// As the renderer comes up: reads the variable once. Nothing is set here; the first frame that is shown does that ([`look`]).
pub(crate) fn begin() {
    let asked = wanted(std::env::var_os(VAR).as_deref());
    let (processors, turns) = (xiaohu_native_core::processors::usable(), PROCESS_PRIORITY.turns());
    let Some(mode) = armed(asked, processors, turns) else {
        if asked.is_some() {
            tracing::info!("process priority: as it is: {processors} processors are fewer than the {AUTO_LEAST_PROCESSORS} that {VAR}=auto wants");
        }
        return;
    };
    let what = match mode {
        Priority::Auto => "the process is above normal while the game is in front and the world is drawn",
        Priority::AboveNormal => "the process is above normal",
        Priority::High => "the process has the high priority class",
    };
    PROCESS_PRIORITY.is_there(what);
    lock(&STATE).mode = Some(mode);
    LOOKING.store(true, Relaxed);
}

/// With every frame shown: once a second, and when a turn of the part begins or ends, the class is raised, lowered or put back ([`decision`]).
pub(crate) fn look(now: Instant) {
    if !LOOKING.load(Relaxed) {
        return;
    }
    let mut state = lock(&STATE);
    let Some(mode) = state.mode else {
        LOOKING.store(false, Relaxed);
        return;
    };
    let works = PROCESS_PRIORITY.works();
    if works == state.worked && state.last.is_some_and(|last| now.saturating_duration_since(last) < LOOK_EVERY) {
        return;
    }
    (state.last, state.worked) = (Some(now), works);
    let class = mode.class();
    let raised = raised_now(mode, !super::window::is_behind(), crate::render::frames::world_drawn(), works);
    match decision(raised, state.held, class, class_now()) {
        Step::Leave => {}
        Step::Raise => {
            let has_it = set_and_read(class);
            if state.held {
                state.losses += 1;
                if loss_is_logged(state.losses) {
                    tracing::info!("process priority: the class went back to normal while the game ran, {} times so far; put back: {has_it} ({VAR})", state.losses);
                }
            } else if !std::mem::replace(&mut state.said[0], true) {
                tracing::info!("process priority: raised from here on where {VAR} says so; the process has the class: {has_it}");
            }
            state.held = has_it;
            if !has_it || state.losses >= MOST_GIVEN_BACK {
                // (What was raised a moment ago is not left so where nobody looks any more.)
                if has_it {
                    // SAFETY: a plain class of this process's.
                    unsafe { SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS) };
                }
                (state.mode, state.held) = (None, false);
                LOOKING.store(false, Relaxed);
                tracing::info!("process priority: left at normal from here on: Windows or another program does not let the process keep the class ({VAR})");
            }
        }
        Step::Lower => {
            // SAFETY: a plain class of this process's.
            let lowered = unsafe { SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS) != 0 };
            state.held = false;
            if !std::mem::replace(&mut state.said[1], true) {
                tracing::info!("process priority: normal again while the game is not in front or the part is held off: {lowered} ({VAR})");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, REALTIME_PRIORITY_CLASS};

    use super::*;

    fn says(value: Option<&str>) -> Option<Priority> {
        wanted(value.map(OsStr::new))
    }

    #[test]
    fn without_a_word_the_process_is_left_alone() {
        // Off by itself, and with every off word, whatever the case and the blanks cmd leaves.
        for off in [None, Some(""), Some("   "), Some(" \t\r\n "), Some("0"), Some(" 0 "), Some("off"), Some("OFF"), Some("normal"), Some(" Normal\r")] {
            assert_eq!(says(off), None, "{off:?}");
        }
        for (word, mode) in [("1", Priority::AboveNormal), (" 1 ", Priority::AboveNormal), ("above", Priority::AboveNormal), (" Above\r", Priority::AboveNormal)] {
            assert_eq!(says(Some(word)), Some(mode), "{word}");
        }
        assert_eq!([says(Some("high")), says(Some(" High ")), says(Some("auto")), says(Some("AUTO"))], [Some(Priority::High), Some(Priority::High), Some(Priority::Auto), Some(Priority::Auto)]);
        // What is no word of its own changes nothing, and there is none for the realtime class.
        for unknown in ["realtime", "REALTIME", "2", "on", "true", "above_normal", "below", "idle", "bogus"] {
            assert_eq!(says(Some(unknown)), None, "{unknown}");
        }
        assert!([Priority::AboveNormal, Priority::High, Priority::Auto].iter().all(|mode| mode.class() != REALTIME_PRIORITY_CLASS));
        assert_eq!([Priority::AboveNormal.class(), Priority::Auto.class(), Priority::High.class()], [ABOVE_NORMAL_PRIORITY_CLASS, ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS]);
    }

    #[test]
    fn auto_leaves_a_pc_with_few_processors_alone() {
        // (0: they could not be counted.)
        for processors in [0, 4, 6, 8, 12, 15] {
            assert_eq!(armed(Some(Priority::Auto), processors, false), None, "{processors}");
        }
        for processors in [16, 20, 24, 32] {
            assert_eq!(armed(Some(Priority::Auto), processors, false), Some(Priority::Auto), "{processors}");
        }
        // A class somebody named holds on a small PC too, and no word is nothing on a big one.
        assert_eq!([armed(Some(Priority::High), 4, false), armed(Some(Priority::AboveNormal), 4, false), armed(None, 32, false)], [Some(Priority::High), Some(Priority::AboveNormal), None]);
        // A run in which the part takes turns has it in place: `auto` where no word says how, on any PC; a named class stays that.
        assert_eq!([armed(None, 8, true), armed(Some(Priority::Auto), 8, true), armed(Some(Priority::High), 8, true)], [Some(Priority::Auto), Some(Priority::Auto), Some(Priority::High)]);
    }

    #[test]
    fn auto_wants_the_window_in_front_and_the_world_and_a_named_class_neither() {
        for in_front in [false, true] {
            for world in [false, true] {
                assert_eq!(raised_now(Priority::Auto, in_front, world, true), in_front && world);
                assert!(raised_now(Priority::AboveNormal, in_front, world, true) && raised_now(Priority::High, in_front, world, true));
                // Held off in a turn, nothing is raised.
                assert!([Priority::Auto, Priority::AboveNormal, Priority::High].iter().all(|&mode| !raised_now(mode, in_front, world, false)));
            }
        }
    }

    #[test]
    fn only_a_normal_class_is_raised_and_only_our_own_is_taken_back() {
        let (normal, above, high) = (NORMAL_PRIORITY_CLASS, ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS);
        for class in [above, high] {
            assert_eq!(decision(true, false, class, normal), Step::Raise);
            assert_eq!(decision(true, true, class, normal), Step::Raise, "it went back while the game ran: put back");
            assert_eq!(decision(true, true, class, class), Step::Leave);
            assert_eq!(decision(false, true, class, class), Step::Lower, "behind another window, or held off in a turn");
            assert_eq!(decision(false, false, class, class), Step::Leave, "not ours");
            assert_eq!(decision(false, false, class, normal), Step::Leave);
            assert_eq!(decision(false, true, class, normal), Step::Leave, "gone already");
            // Behind everything (the step before play), chosen by somebody else, or not readable: hands off.
            for now in [0, IDLE_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, REALTIME_PRIORITY_CLASS] {
                for (raised, held) in [(false, false), (false, true), (true, false), (true, true)] {
                    assert_eq!(decision(raised, held, class, now), Step::Leave, "{now:#x}");
                }
            }
        }
        // Another raised class than ours is somebody's choice as well.
        assert_eq!([decision(false, true, above, high), decision(true, true, above, high), decision(false, true, high, above)], [Step::Leave; 3]);
        let logged: Vec<u32> = (1..=30).filter(|&n| loss_is_logged(n)).collect();
        assert_eq!(logged, [1, 2, 3, 10, 20, 30]);
    }

    #[test]
    fn nothing_is_looked_at_before_somebody_asks() {
        // (Off is no cost: `look` returns at the flag. Only where no word is set for this test run.)
        if std::env::var_os(VAR).is_none() && std::env::var_os("XIAOHU_NATIVE_PC_PARTS").is_none() {
            let before = class_now();
            look(Instant::now());
            assert!(!LOOKING.load(Relaxed));
            assert_eq!(class_now(), before);
        }
    }
}
