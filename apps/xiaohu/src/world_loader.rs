//! `XIAOHU_WORLD_ON_TIME` (alias `VICTORY_WORLD_ON_TIME`), off by default, title build 1.0.2.1 only: the thread
//! that brings the world in does not fall behind on a full processor.
//!
//! **What the title does.** One of its threads goes round and round (`+0x2592C50`): it takes what is asked for,
//! has files read, puts models and textures in their places and rests when there is nothing left
//! (`+0x25933D5`). It ranks below the threads of the frame. On a processor with few cores, while driving fast,
//! those leave it no turn for tens of milliseconds, and the world comes late: a sign is blurry as the car
//! passes it, things are missing.
//!
//! **What this does.** Once a round has lasted 33 ms the thread has normal priority, as the frame's threads have,
//! until it next rests. The render thread looks once a frame whether that is so, since a thread that gets no
//! turn cannot help itself. It costs the frame what the work takes. `look` changes nothing and only counts.
//! Every 30 seconds `play.log` has a line with how often it went round and how often it was late.
//!
//! The finding is in `CREDITS.md`. Read again in the title here; the code is our own.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, GetThreadPriority, SetThreadPriority,
};
use xiaohu_core::few_cores::live;

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const SWITCH: &str = "XIAOHU_WORLD_ON_TIME";
const SWITCH_ALIAS: &str = "VICTORY_WORLD_ON_TIME";

/// `fn()`: a piece of each round.
const PIECE: usize = 0x1B_2B00;
const PIECE_CALL: usize = 0x259_324F;
const PIECE_CALL_CODE: [u8; 5] = [0xE8, 0xAC, 0xF8, 0xC1, 0xFD];
/// `fn(event)`: waits for it without end.
const REST: usize = 0x221_9570;
const REST_CALL: usize = 0x259_33D5;
const REST_CALL_CODE: [u8; 5] = [0xE8, 0x96, 0x61, 0xC8, 0xFF];

#[rustfmt::skip]
const SITES: [(usize, &[u8]); 5] = [
    (PIECE_CALL, &PIECE_CALL_CODE),
    (0x259_33D1, &[0x49, 0x8B, 0x4D, 0x00]), // mov rcx, [r13]: the event
    (REST_CALL, &REST_CALL_CODE),
    (0x259_33DA, &[0x41, 0x8A, 0x45, 0x10, 0x84, 0xC0]), // is it to end
    (REST, &[0x48, 0x83, 0xEC, 0x28, 0xBA, 0xFF, 0xFF, 0xFF, 0xFF]),
];

const LATE: Duration = Duration::from_millis(33);
const TOLD_EVERY: Duration = Duration::from_secs(30);
const NORMAL: i32 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Off,
    On,
    Look,
}

fn ask(value: &str) -> Ask {
    let value = xiaohu_core::switch::unquoted(value.trim()).trim();
    match xiaohu_core::switch::on_off(value) {
        Some(true) => Ask::On,
        None if value.eq_ignore_ascii_case("look") => Ask::Look,
        _ => Ask::Off,
    }
}

/// The thread's rounds. A priority that is returned is to be given to it.
#[derive(Debug)]
struct Rounds {
    /// Whether anything is changed.
    helps: bool,
    own: i32,
    raised: bool,
    began: Instant,
    /// Since when it rests.
    rests: Option<Instant>,
    /// The time counted from, rounds, late ones, the longest, the time at rest, how often it was raised.
    since: Instant,
    rounds: u32,
    late: u32,
    longest: Duration,
    rested: Duration,
    helped: u32,
}

impl Rounds {
    fn new(helps: bool, own: i32, now: Instant) -> Rounds {
        Rounds {
            helps,
            own,
            raised: false,
            began: now,
            rests: None,
            since: now,
            rounds: 0,
            late: 0,
            longest: Duration::ZERO,
            rested: Duration::ZERO,
            helped: 0,
        }
    }

    fn raise(&mut self) -> Option<i32> {
        if !self.helps || self.raised || self.own >= NORMAL {
            return None;
        }
        self.raised = true;
        self.helped += 1;
        Some(NORMAL)
    }

    /// The same place in the round after: one round is over.
    fn round(&mut self, now: Instant) -> Option<i32> {
        let took = now.saturating_duration_since(self.began);
        self.began = now;
        self.rounds += 1;
        self.longest = self.longest.max(took);
        if took <= LATE {
            return None;
        }
        self.late += 1;
        self.raise()
    }

    /// The render thread, once a frame.
    fn frame(&mut self, now: Instant) -> Option<i32> {
        let late = self.rests.is_none() && now.saturating_duration_since(self.began) > LATE;
        if late { self.raise() } else { None }
    }

    /// Nothing is left to do.
    fn rests(&mut self, now: Instant) -> Option<i32> {
        self.rests = Some(now);
        std::mem::take(&mut self.raised).then_some(self.own)
    }

    fn wakes(&mut self, now: Instant) {
        if let Some(since) = self.rests.take() {
            let rested = now.saturating_duration_since(since);
            self.rested += rested;
            // (The time at rest is no part of a round.)
            self.began += rested;
        }
    }

    fn line(&mut self, now: Instant) -> Option<String> {
        let passed = now.saturating_duration_since(self.since);
        if passed < TOLD_EVERY {
            return None;
        }
        let line = format!(
            "world on time: the thread that brings the world in went round {:.0} times a second, {} of {} rounds took over \
             {} ms, the longest {:.0}; it rested {:.0} % of the time and was raised from {} to {NORMAL} {} times",
            f64::from(self.rounds) / passed.as_secs_f64(),
            self.late,
            self.rounds,
            LATE.as_millis(),
            self.longest.as_secs_f64() * 1000.0,
            100.0 * self.rested.as_secs_f64() / passed.as_secs_f64(),
            self.own,
            self.helped,
        );
        (self.since, self.rounds, self.late, self.helped) = (now, 0, 0, 0);
        (self.longest, self.rested) = (Duration::ZERO, Duration::ZERO);
        Some(line)
    }
}

struct Loader {
    /// A handle of the thread that any other can use; it stays for the run.
    thread: usize,
    rounds: Rounds,
}

impl Loader {
    /// Of the calling thread.
    fn here(now: Instant) -> Loader {
        let mut thread: HANDLE = std::ptr::null_mut();
        // SAFETY: the calling thread's own handle, made one for every thread; a failure leaves it null.
        let own = unsafe {
            let process = GetCurrentProcess();
            DuplicateHandle(process, GetCurrentThread(), process, &mut thread, 0, 0, DUPLICATE_SAME_ACCESS);
            GetThreadPriority(GetCurrentThread())
        };
        Loader { thread: thread as usize, rounds: Rounds::new(HELPS.load(Ordering::Relaxed), own, now) }
    }

    fn give(&self, priority: Option<i32>) {
        if let Some(priority) = priority.filter(|_| self.thread != 0) {
            // SAFETY: a handle of ours that is never closed.
            unsafe { SetThreadPriority(self.thread as HANDLE, priority) };
        }
    }
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static PLACED: AtomicBool = AtomicBool::new(false);
static HELPS: AtomicBool = AtomicBool::new(false);
static LOADER: Mutex<Option<Loader>> = Mutex::new(None);

fn loader() -> MutexGuard<'static, Option<Loader>> {
    LOADER.lock().unwrap_or_else(|e| e.into_inner())
}

extern "system" fn piece() {
    let now = Instant::now();
    let line = {
        let mut loader = loader();
        let loader = loader.get_or_insert_with(|| Loader::here(now));
        // (`XIAOHU_AT` can hold it off; a thread that is raised stays so until it rests.)
        loader.rounds.helps = HELPS.load(Ordering::Relaxed) && live::WORLD_ON_TIME.works();
        let priority = loader.rounds.round(now);
        loader.give(priority);
        loader.rounds.line(now)
    };
    if let Some(line) = line {
        tracing::info!("{line}");
    }
    // SAFETY: the function this stands in for; it takes nothing.
    unsafe { std::mem::transmute::<usize, extern "system" fn()>(BASE.load(Ordering::Relaxed) + PIECE)() }
}

extern "system" fn rest(event: usize) {
    if let Some(loader) = loader().as_mut() {
        let priority = loader.rounds.rests(Instant::now());
        loader.give(priority);
    }
    // SAFETY: the function this stands in for, with its argument.
    unsafe { std::mem::transmute::<usize, extern "system" fn(usize)>(BASE.load(Ordering::Relaxed) + REST)(event) };
    if let Some(loader) = loader().as_mut() {
        loader.rounds.wakes(Instant::now());
    }
}

/// The render thread begins a frame.
pub fn frame() {
    if !PLACED.load(Ordering::Relaxed) || !HELPS.load(Ordering::Relaxed) {
        return;
    }
    // (Never waits: the thread is at work then.)
    if let Ok(mut loader) = LOADER.try_lock()
        && let Some(loader) = loader.as_mut()
    {
        let priority = loader.rounds.frame(Instant::now());
        loader.give(priority);
    }
}

/// Puts it in place when asked for and the image (BLAKE3 `blake3_hex` at `base`) is the retail build.
///
/// # Safety
/// `base` is the mapped title image, never unmapped; no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    let Ok(value) = std::env::var(SWITCH).or_else(|_| std::env::var(SWITCH_ALIAS)) else { return };
    let asked = ask(&value);
    if asked == Ask::Off {
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        tracing::info!("world on time: not for this build (1.0.2.1 only), nothing changed");
        return;
    }
    let other = SITES.iter().find(|(at, code)| {
        // SAFETY: inside the retail image, by its hash.
        unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) != *code }
    });
    if let Some((at, _)) = other {
        tracing::warn!("world on time: title+{at:#x} is not the code expected, nothing changed");
        return;
    }
    BASE.store(base, Ordering::Relaxed);
    // SAFETY: two direct calls, just compared, of functions with the signatures of ours. The first placed alone
    // does what the title does.
    let placed = unsafe {
        xiaohu_loader::call_site(base + REST_CALL, &REST_CALL_CODE, rest as *const () as usize)
            .and_then(|()| xiaohu_loader::call_site(base + PIECE_CALL, &PIECE_CALL_CODE, piece as *const () as usize))
    };
    match placed {
        Ok(()) => {
            HELPS.store(asked == Ask::On, Ordering::Relaxed);
            PLACED.store(true, Ordering::Relaxed);
            if asked == Ask::On {
                live::WORLD_ON_TIME.set_up();
            }
            tracing::info!(
                "world on time: the thread that brings the world in is {}",
                if asked == Ask::On { "raised while a round of its takes over 33 ms" } else { "looked at" }
            );
        }
        Err(e) => tracing::warn!("world on time: left as the title has it: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calls_are_of_the_functions_named() {
        let to = |at: usize, call: [u8; 5]| {
            (at + 5).wrapping_add_signed(i32::from_le_bytes(call[1..].try_into().unwrap()) as isize)
        };
        assert_eq!(to(PIECE_CALL, PIECE_CALL_CODE), PIECE);
        assert_eq!(to(REST_CALL, REST_CALL_CODE), REST);
        for (value, want) in [("", Ask::Off), ("0", Ask::Off), ("late", Ask::Off), ("on", Ask::On), ("Look", Ask::Look)] {
            assert_eq!(ask(value), want, "{value:?}");
        }
    }

    #[test]
    fn it_is_raised_while_it_is_late_and_not_at_rest() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut rounds = Rounds::new(true, -1, start);
        assert_eq!(rounds.round(at(10)), None);
        assert_eq!(rounds.frame(at(40)), None, "33 ms are not over");
        assert_eq!(rounds.frame(at(44)), Some(0));
        assert_eq!(rounds.frame(at(60)), None, "once is enough");
        assert_eq!(rounds.round(at(70)), None, "there may be more to do");
        assert_eq!(rounds.rests(at(75)), Some(-1));
        assert_eq!(rounds.frame(at(500)), None, "at rest");
        rounds.wakes(at(500));
        assert_eq!(rounds.round(at(510)), None, "70 to 75 and 500 to 510 is one round of 15 ms");
        assert_eq!(rounds.rests(at(511)), None);
        rounds.wakes(at(512));
        assert_eq!(rounds.round(at(560)), Some(0), "late by itself, seen at the end of the round");
        assert_eq!((rounds.rounds, rounds.late, rounds.helped), (4, 2, 2));
        assert_eq!(rounds.longest, Duration::from_millis(60));
        assert_eq!(rounds.line(at(29_999)), None);
        let line = rounds.line(at(30_000)).unwrap();
        assert!(line.contains("2 of 4 rounds took over 33 ms, the longest 60;"), "{line}");
        assert_eq!((rounds.rounds, rounds.line(at(30_001))), (0, None));
    }

    #[test]
    fn a_look_and_a_thread_that_ranks_high_enough_change_nothing() {
        let start = Instant::now();
        for (helps, own) in [(false, -1), (true, 0), (true, 2)] {
            let mut rounds = Rounds::new(helps, own, start);
            assert_eq!(rounds.frame(start + LATE * 2), None);
            assert_eq!(rounds.round(start + LATE * 2), None);
            assert_eq!(rounds.rests(start + LATE * 3), None);
            assert_eq!(rounds.late, 1);
        }
    }

    #[test]
    fn another_thread_can_raise_it() {
        let (give, done) = (std::sync::mpsc::channel::<Loader>(), std::sync::mpsc::channel::<()>());
        let late = std::thread::spawn(move || {
            // SAFETY: the test's own thread.
            unsafe { SetThreadPriority(GetCurrentThread(), -1) };
            give.0.send(Loader::here(Instant::now())).unwrap();
            done.1.recv().unwrap();
            // SAFETY: as above.
            unsafe { GetThreadPriority(GetCurrentThread()) }
        });
        let loader = give.1.recv().unwrap();
        assert_eq!(loader.rounds.own, -1);
        loader.give(Some(NORMAL));
        done.0.send(()).unwrap();
        assert_eq!(late.join().unwrap(), NORMAL);
    }
}
