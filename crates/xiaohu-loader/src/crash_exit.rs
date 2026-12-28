//! After a crash the process ends, whatever else is stuck
//! (`XIAOHU_CRASH_EXIT_S`, 20 s; `0`: it may take for ever, as before).
//!
//! When our report is written the title's own handler for crashes runs. It
//! waits for things that may never come on a PC, a lock of a thread that is
//! stuck for one, and with no limit the game's window stays, "not responding",
//! until the player ends it. Now a thread of ours ends the process when that
//! handler has not come back in time.
//!
//! That thread is there from the start: one made in a crash could wait for good
//! for the loader's lock. At the end it asks for no memory, since the heap's
//! lock may be held by whoever is stuck.

use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS;

const SWITCH: &str = "XIAOHU_CRASH_EXIT_S";
const SWITCH_ALIAS: &str = "VICTORY_CRASH_EXIT_S";
const USUAL_S: u64 = 20;

/// The end that is due: when, and the code the process ends with.
struct Watch {
    due: Mutex<Option<(Instant, u32)>>,
    changed: Condvar,
}

static WATCH: Watch = Watch::new();
/// Set by [`start`]; none: off, or no thread.
static LIMIT: OnceLock<Option<Duration>> = OnceLock::new();

/// Whole seconds, at most ten minutes; `None`: off.
fn limit_of(value: Option<&str>) -> Option<Duration> {
    let value = xiaohu_core::switch::unquoted(value.unwrap_or_default().trim()).trim();
    if xiaohu_core::switch::on_off(value) == Some(false) {
        return None;
    }
    // (`1` would be an on word: nobody means one second by it.)
    let seconds = value.parse::<u64>().ok().filter(|&s| s > 1).unwrap_or(USUAL_S);
    Some(Duration::from_secs(seconds.min(600)))
}

impl Watch {
    const fn new() -> Watch {
        Watch { due: Mutex::new(None), changed: Condvar::new() }
    }

    /// The process ends `limit` from now, unless [`Self::over`] is said before.
    /// False: an end is due already, by another thread's crash.
    fn due(&self, limit: Duration, code: u32) -> bool {
        let mut due = self.due.lock().unwrap_or_else(|e| e.into_inner());
        if due.is_some() {
            return false;
        }
        *due = Some((Instant::now() + limit, code));
        self.changed.notify_all();
        true
    }

    fn over(&self) {
        *self.due.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.changed.notify_all();
    }

    /// Waits for an end that is due and comes; its code.
    fn wait(&self) -> u32 {
        let mut due = self.due.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            due = match *due {
                None => self.changed.wait(due).unwrap_or_else(|e| e.into_inner()),
                Some((at, code)) => {
                    let left = at.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return code;
                    }
                    self.changed.wait_timeout(due, left).unwrap_or_else(|e| e.into_inner()).0
                }
            };
        }
    }
}

/// Starts the thread; before any title code runs.
pub(crate) fn start() {
    LIMIT.get_or_init(|| {
        let limit = limit_of(std::env::var(SWITCH).or_else(|_| std::env::var(SWITCH_ALIAS)).ok().as_deref())?;
        let spawned = std::thread::Builder::new().name("xiaohu-crash-exit".into()).stack_size(128 << 10).spawn(|| {
            use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
            let code = WATCH.wait();
            // No exit functions and no detach code: they could wait for a lock of a stuck thread.
            // SAFETY: our own process.
            unsafe { TerminateProcess(GetCurrentProcess(), code) };
        });
        spawned.is_ok().then_some(limit)
    });
}

/// Runs `handler`, the title's own for the crash `info` tells of, for a limited
/// time. What it answers is given on.
///
/// # Safety
/// `info` is null or comes from the system, for an exception being dispatched.
pub unsafe fn limited(info: *const EXCEPTION_POINTERS, handler: impl FnOnce() -> i32) -> i32 {
    let Some(limit) = LIMIT.get().copied().flatten() else { return handler() };
    // SAFETY: by contract.
    let record = unsafe { info.as_ref().and_then(|i| i.ExceptionRecord.as_ref()) };
    let code = record.map_or(1, |record| record.ExceptionCode as u32);
    // (0 would be a good end.)
    if !WATCH.due(limit, code.max(1)) {
        return handler();
    }
    crate::log_crash(&format!("  the title's own crash handler runs; the process ends in {} s if it does not come back ({SWITCH})", limit.as_secs()));
    let answer = handler();
    WATCH.over();
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_is_whole_seconds_and_twenty_unless_it_says() {
        for (value, seconds) in
            [(None, 20), (Some(""), 20), (Some("soon"), 20), (Some("1"), 20), (Some(" 4 "), 4), (Some("9999"), 600)]
        {
            assert_eq!(limit_of(value), Some(Duration::from_secs(seconds)), "{value:?}");
        }
        assert_eq!([limit_of(Some("0")), limit_of(Some("off"))], [None, None]);
    }

    #[test]
    fn a_handler_that_hangs_brings_the_end_and_one_that_returns_does_not() {
        static OF_THE_TEST: Watch = Watch::new();
        let ms = Duration::from_millis;
        let end = std::thread::spawn(|| (OF_THE_TEST.wait(), Instant::now()));
        assert!(OF_THE_TEST.due(ms(200), 5));
        assert!(!OF_THE_TEST.due(ms(1), 6), "the first crash's end stays");
        OF_THE_TEST.over();
        std::thread::sleep(ms(300));
        assert!(!end.is_finished(), "that handler came back");
        let began = Instant::now();
        assert!(OF_THE_TEST.due(ms(100), 7));
        let (code, at) = end.join().unwrap();
        assert_eq!(code, 7);
        assert!(at.duration_since(began) >= ms(100));
    }
}
