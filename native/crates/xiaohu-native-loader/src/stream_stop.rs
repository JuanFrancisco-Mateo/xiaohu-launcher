//! The game stops itself over a pool of streamed memory it takes for stuck (`+0x2279daa`, build b99f876b). On by default;
//! `XIAOHU_NATIVE_STREAM_STOP_GUARD=0` leaves the crash.
//!
//! What the game does once a frame about a full pool (`+0x2279a30`) ends in an `int3` when it found the pool full three times at its highest level
//! with nothing left to give back, while the player waits for what is loaded. Its own code goes on behind it: the next instruction jumps to the
//! function's end, and the next frame looks again. It is a developer's check, not a state the game cannot leave.
//!
//! So the pool is asked for more room, and the thread goes on behind the `int3`. Where there is no more room it goes on all the same for ten
//! seconds, for what is on its way may still come back; then the stop is left to the crash report.
//!
//! Players met it on two 6 GB cards. From our own engine for the emulated console (`crates/xiaohu-loader/src/stream_stop.rs`), which goes on only
//! where it could give room.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{EXCEPTION_BREAKPOINT, GetLastError, SetLastError};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

use crate::script_null::read;

/// The last tests before it, the `int3`, and the jump behind it to the function's end: `mov bl,[a load holds the game]`, `vzeroupper`, the call that
/// says whether the game is paused, `cmp al,1`, `ja` to the `int3`, `test bl,1`, `je` to the end, `int3`, `jmp` to the end.
const TESTS: usize = 0x227_9d93;
const TESTS_CODE: [u8; 26] = [
    0x8a, 0x1d, 0x47, 0x94, 0x8f, 0x08, 0xc5, 0xf8, 0x77, 0xe8, 0x1f, 0x4e, 0x21, 0xfe, 0x3c, 0x01, 0x77, 0x05, 0xf6, 0xc3, 0x01, 0x74, 0x97, 0xcc,
    0xeb, 0x94,
];
const STOP: usize = 0x227_9daa;

/// So long it goes on with no more room to give, counted from the last time there was some.
const MOST: Duration = Duration::from_secs(10);
/// A stop so long after the last one is another matter.
const APART: Duration = Duration::from_secs(2);

static GUARDED_BASE: AtomicUsize = AtomicUsize::new(0);
static GIVE_ROOM: OnceLock<fn() -> bool> = OnceLock::new();
static STOPS: Mutex<Option<Stops>> = Mutex::new(None);
static COUNT: AtomicU32 = AtomicU32::new(0);

/// Stops in a row: since when without more room, and the last one.
#[derive(Clone, Copy)]
struct Stops {
    since: Instant,
    last: Instant,
}

/// Has it answered in the program mapped at `base`, if its code is the known one; whether it does. `give_room` lets the pool have more in use, and
/// says whether it could; it is called on the thread that stopped. Call before any of the program's code runs.
pub fn go_on_with_a_full_pool(base: usize, give_room: fn() -> bool) -> bool {
    let off = std::env::var("XIAOHU_NATIVE_STREAM_STOP_GUARD").is_ok_and(|v| v.trim() == "0");
    let on = !off && base != 0 && base.checked_add(TESTS).and_then(read) == Some(TESTS_CODE);
    let _ = GIVE_ROOM.set(give_room);
    GUARDED_BASE.store(if on { base } else { 0 }, Relaxed);
    on
}

/// Whether the game goes on from a stop at `now`; `given`: the pool has more room now.
fn goes_on(stops: &mut Option<Stops>, now: Instant, given: bool) -> bool {
    let since = match *stops {
        Some(stops) if !given && now.saturating_duration_since(stops.last) < APART => stops.since,
        _ => now,
    };
    *stops = Some(Stops { since, last: now });
    now.saturating_duration_since(since) < MOST
}

/// Whether it is that `int3`. (Windows says the byte itself or the one behind it.)
fn is_the_stop(base: usize, fault: &EXCEPTION_RECORD, ctx: &CONTEXT) -> bool {
    let stops = |at: usize| matches!(at.checked_sub(base), Some(rva) if rva == STOP || rva == STOP + 1);
    fault.ExceptionCode == EXCEPTION_BREAKPOINT && fault.ExceptionFlags == 0 && stops(fault.ExceptionAddress as usize) && stops(ctx.Rip as usize)
}

/// For the exception handler: `true` if `ctx` now goes on behind the stop. `false` leaves everything as it was.
pub(crate) fn recover(fault: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    let base = GUARDED_BASE.load(Relaxed);
    if base == 0 || !is_the_stop(base, fault, ctx) {
        return false;
    }
    // SAFETY: this thread's last error, which the game's code may ask for next.
    let last = unsafe { GetLastError() };
    let given = GIVE_ROOM.get().is_some_and(|give| give());
    let on = goes_on(&mut STOPS.lock().unwrap_or_else(PoisonError::into_inner), Instant::now(), given);
    let times = COUNT.fetch_add(1, Relaxed) + 1;
    if times.is_power_of_two() || !on {
        tracing::warn!(
            "the game stopped over its full pool of streamed memory ({times} times): {}",
            match (on, given) {
                (true, true) => "the pool got more room, it goes on",
                (true, false) => "there is no more room to give, it goes on for a while",
                _ => "nothing came back for too long, left to crash",
            }
        );
    }
    if on {
        ctx.Rip = (base + STOP + 1) as u64;
    }
    // SAFETY: as above.
    unsafe { SetLastError(last) };
    on
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_games_code_goes_on_behind_its_stop() {
        let at = STOP - TESTS;
        assert_eq!(TESTS_CODE[at], 0xcc);
        // The jump over the last test comes to the stop; the other two go to one place, the function's end.
        assert_eq!(TESTS_CODE[16], 0x77);
        assert_eq!(18 + TESTS_CODE[17] as usize, at);
        let to = |end: usize| (TESTS + end).wrapping_add_signed(TESTS_CODE[end - 1] as i8 as isize);
        assert_eq!((TESTS_CODE[21], TESTS_CODE[24]), (0x74, 0xeb));
        assert_eq!(to(23), to(26));
    }

    #[test]
    fn it_goes_on_while_there_is_room_and_ten_seconds_without() {
        let begin = Instant::now();
        let at = |s: f32| begin + Duration::from_secs_f32(s);
        let mut stops = None;
        assert!(goes_on(&mut stops, at(0.0), true));
        assert!(goes_on(&mut stops, at(1.0), false));
        // (It counts from the last room given.)
        for n in 2..10 {
            assert!(goes_on(&mut stops, at(n as f32), false), "{n}");
        }
        assert!(!goes_on(&mut stops, at(10.5), false));
        assert!(goes_on(&mut stops, at(11.0), true), "room came after all");
        assert!(goes_on(&mut stops, at(12.0), false));
        // Much later: another matter, with a time of its own.
        assert!(goes_on(&mut stops, at(100.0), false));
        assert!(goes_on(&mut stops, at(101.0), false));
    }

    #[test]
    fn only_that_stop_is_answered() {
        const BASE: usize = 0x1_4000_0000;
        // SAFETY: plain data.
        let (mut ctx, mut fault): (CONTEXT, EXCEPTION_RECORD) = unsafe { std::mem::zeroed() };
        let mut is = |code: i32, at: usize| {
            fault.ExceptionCode = code;
            fault.ExceptionAddress = (BASE + at) as *mut _;
            ctx.Rip = (BASE + at) as u64;
            is_the_stop(BASE, &fault, &ctx)
        };
        assert!(is(EXCEPTION_BREAKPOINT, STOP) && is(EXCEPTION_BREAKPOINT, STOP + 1));
        assert!(!is(EXCEPTION_BREAKPOINT, STOP - 1) && !is(EXCEPTION_BREAKPOINT, STOP + 2));
        assert!(!is(windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION, STOP));
    }
}
