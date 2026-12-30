//! The game stops itself over a pool of streamed memory it takes for stuck (`+0x2279daa`, build b99f876b). On by default;
//! `XIAOHU_NATIVE_STREAM_STOP_GUARD=0` leaves the crash.
//!
//! What the game does once a frame about a full pool (`+0x2279a30`) ends in an `int3` when it found the pool full three times at its highest level
//! with nothing left to give back, while the player waits for what is loaded. Its own code goes on behind it: the next instruction jumps to the
//! function's end, and the next frame looks again. It is a developer's check, not a state the game cannot leave.
//!
//! So the pool is asked for more room, and the thread goes on behind the `int3`, for as long as the game comes by here: once a frame, so its frames are
//! made. Nothing is left half done by that: with the pool just as full and nobody waiting for a load the game takes the same way to the end by itself
//! (the test before the `int3`). What is on its way may still come back; if it never does, the player sees a load that does not end, and can leave by the
//! menu. The log has a line when it begins and one a minute ([`EVERY`]).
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

/// How often it is said, while it goes on.
const EVERY: Duration = Duration::from_secs(60);
/// A stop so long after the last one is another matter.
const APART: Duration = Duration::from_secs(2);

static GUARDED_BASE: AtomicUsize = AtomicUsize::new(0);
static GIVE_ROOM: OnceLock<fn() -> bool> = OnceLock::new();
static STOPS: Mutex<Option<Stops>> = Mutex::new(None);
static COUNT: AtomicU32 = AtomicU32::new(0);

/// Stops in a row: since when without more room, the last one and whether there was some then, and when it was last said.
#[derive(Clone, Copy)]
struct Stops {
    since: Instant,
    last: Instant,
    given: bool,
    said: Instant,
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

/// The game stopped at `now`; `given`: the pool has more room now. If that is to be said: for how long there has been none to give.
fn stopped(stops: &mut Option<Stops>, now: Instant, given: bool) -> Option<Duration> {
    let before = *stops;
    let since = match before {
        Some(stops) if !given && now.saturating_duration_since(stops.last) < APART => stops.since,
        _ => now,
    };
    let says = before.is_none_or(|stops| stops.given != given || now.saturating_duration_since(stops.said) >= EVERY);
    let said = before.filter(|_| !says).map_or(now, |stops| stops.said);
    *stops = Some(Stops { since, last: now, given, said });
    says.then(|| now.saturating_duration_since(since))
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
    let says = stopped(&mut STOPS.lock().unwrap_or_else(PoisonError::into_inner), Instant::now(), given);
    let times = COUNT.fetch_add(1, Relaxed).wrapping_add(1);
    if let Some(without) = says {
        if given {
            tracing::warn!("the game stopped over its full pool of streamed memory ({times} times): the pool got more room, it goes on");
        } else {
            tracing::warn!(
                "the game stopped over its full pool of streamed memory ({times} times): there has been no more room to give for {} s; it goes on, and what \
                 it loads waits until something comes back",
                without.as_secs()
            );
        }
    }
    ctx.Rip = (base + STOP + 1) as u64;
    // SAFETY: as above.
    unsafe { SetLastError(last) };
    true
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
    fn it_is_said_when_it_begins_and_once_a_minute() {
        let begin = Instant::now();
        let at = |s: u64| begin + Duration::from_secs(s);
        let some = |s: u64| Some(Duration::from_secs(s));
        let mut stops = None;
        assert_eq!(stopped(&mut stops, at(0), true), some(0));
        // No more room from here on: that is another word, and it counts from the last room given.
        assert_eq!(stopped(&mut stops, at(1), false), some(1));
        let said: Vec<u64> = (2..=300).filter(|&s| stopped(&mut stops, at(s), false).is_some()).collect();
        assert_eq!(said, [61, 121, 181, 241]);
        assert_eq!(stopped(&mut stops, at(301), false), some(301));
        // Room after all, and none again.
        assert_eq!(stopped(&mut stops, at(302), true), some(0));
        assert_eq!(stopped(&mut stops, at(303), false), some(1));
        // Much later: another matter, with a time of its own.
        assert_eq!(stopped(&mut stops, at(900), false), some(0));
        // One now and then does not fill the log.
        assert!((1..20).all(|n| stopped(&mut stops, at(900 + 3 * n), false).is_none()));
        assert_eq!(stopped(&mut stops, at(960), false), some(0));
    }

    #[test]
    fn the_game_goes_on_from_that_stop_however_often_it_comes() {
        const BASE: usize = 0x1_4000_0000;
        GUARDED_BASE.store(BASE, Relaxed);
        for _ in 0..1000 {
            // SAFETY: plain data.
            let (mut ctx, mut fault): (CONTEXT, EXCEPTION_RECORD) = unsafe { std::mem::zeroed() };
            fault.ExceptionCode = EXCEPTION_BREAKPOINT;
            fault.ExceptionAddress = (BASE + STOP) as *mut _;
            ctx.Rip = (BASE + STOP) as u64;
            assert!(recover(&fault, &mut ctx));
            assert_eq!(ctx.Rip, (BASE + STOP + 1) as u64);
        }
        GUARDED_BASE.store(0, Relaxed);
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
