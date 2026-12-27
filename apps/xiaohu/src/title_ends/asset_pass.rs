//! `assets`: one thread at a time goes over the assets that were asked for and given back.
//!
//! **What goes wrong.** Threads of the title note in a list which assets they want and which they are through
//! with, and a pass over that list loads the ones and frees the others (`+0x9DCAC0`). It takes an entry out by
//! reading the list's first place, reading the next one and writing that back (`+0x9DCB40` to `+0x9DCC5B`),
//! without a lock. Two places call it, an update of the assets (`+0x9D9212`) and a job (`+0x22A2A94`). When
//! they meet, both take the same entry, free the same asset, and the game ends a little later, as while a
//! world loads.
//!
//! **What this does.** Whoever comes while another thread is in the pass waits until that one is out, five seconds
//! at most; then it goes on as the title does, and nobody waits any more in this run.
//!
//! The finding is in `CREDITS.md`. Read again in the title here; the code is our own.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use xiaohu_loader::DetourError;

use super::{Guard, Site, said};

pub(super) const GUARD: Guard = Guard {
    name: "assets",
    ends: "two threads can free the same asset while much is loaded",
    sites: &SITES,
    place,
};

/// `fn()`: the pass.
const PASS: usize = 0x9D_CAC0;
const UPDATE: usize = 0x9D_9212;
const UPDATE_CODE: [u8; 5] = [0xE8, 0xA9, 0x38, 0x00, 0x00];
const JOB: usize = 0x22A_2A94;
const JOB_CODE: [u8; 5] = [0xE8, 0x27, 0xA0, 0x73, 0xFE];
const PATIENCE: Duration = Duration::from_secs(5);

#[rustfmt::skip]
static SITES: [Site; 5] = [
    Site { at: UPDATE, code: &UPDATE_CODE },
    Site { at: JOB, code: &JOB_CODE },
    Site { at: PASS, code: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53] },
    // xor eax, eax; xchg [wanted], al; xor edx, edx; xchg [given back], dl
    Site { at: 0x9D_CAEB, code: &[
        0x31, 0xC0, 0x86, 0x05, 0xDD, 0x01, 0xDD, 0x06, 0x31, 0xD2, 0x86, 0x15, 0xD6, 0x01, 0xDD, 0x06,
    ] },
    // movzx eax, [the first]; cmp eax, 0FFFFh
    Site { at: 0x9D_CB40, code: &[0x0F, 0xB7, 0x05, 0xCB, 0x01, 0xDD, 0x06, 0x3D, 0xFF, 0xFF, 0x00, 0x00] },
];

struct Turn {
    inside: Mutex<Option<ThreadId>>,
    out: Condvar,
    given_up: AtomicBool,
}

impl Turn {
    const fn new() -> Turn {
        Turn { inside: Mutex::new(None), out: Condvar::new(), given_up: AtomicBool::new(false) }
    }

    /// Runs `pass` when nobody else is in one. How long it waited for that; none, if it gave up.
    fn take(&self, patience: Duration, pass: impl FnOnce()) -> Option<Duration> {
        let me = std::thread::current().id();
        let mut inside = self.inside.lock().unwrap_or_else(|e| e.into_inner());
        // (A pass inside its own would wait for itself.)
        if self.given_up.load(Relaxed) || *inside == Some(me) {
            drop(inside);
            pass();
            return Some(Duration::ZERO);
        }
        let mut waited = Duration::ZERO;
        if inside.is_some() {
            let began = Instant::now();
            let (now, _) = self
                .out
                .wait_timeout_while(inside, patience, |inside| inside.is_some())
                .unwrap_or_else(|e| e.into_inner());
            inside = now;
            if inside.is_some() {
                self.given_up.store(true, Relaxed);
                drop(inside);
                pass();
                return None;
            }
            waited = began.elapsed();
        }
        *inside = Some(me);
        drop(inside);
        pass();
        *self.inside.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.out.notify_one();
        Some(waited)
    }
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static TURN: Turn = Turn::new();
static WAITS: AtomicU64 = AtomicU64::new(0);

extern "system" fn pass() {
    // SAFETY: the function this stands in for; it takes nothing and gives nothing.
    let title = || unsafe { std::mem::transmute::<usize, extern "system" fn()>(BASE.load(Relaxed) + PASS)() };
    match TURN.take(PATIENCE, title) {
        Some(Duration::ZERO) => {}
        Some(waited) => {
            let times = WAITS.fetch_add(1, Relaxed) + 1;
            if said(times) {
                tracing::info!(
                    "title ends: assets: two threads met in the pass, one waited {:.1} ms ({times} times)",
                    waited.as_secs_f64() * 1000.0
                );
            }
        }
        None => tracing::warn!("title ends: assets: a pass took longer than {PATIENCE:?}, nobody waits any more"),
    }
}

/// # Safety
/// [`Guard::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    BASE.store(base, Relaxed);
    let ours = pass as *const () as usize;
    // SAFETY: the two direct calls of the pass, just compared. With the first alone nothing is any different.
    unsafe {
        xiaohu_loader::call_site(base + UPDATE, &UPDATE_CODE, ours)?;
        xiaohu_loader::call_site(base + JOB, &JOB_CODE, ours)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU32;

    use super::*;

    #[test]
    fn both_calls_are_of_the_pass() {
        for (at, call) in [(UPDATE, UPDATE_CODE), (JOB, JOB_CODE)] {
            let to = i32::from_le_bytes(call[1..].try_into().unwrap());
            assert_eq!((at + 5).wrapping_add_signed(to as isize), PASS, "{at:#x}");
        }
    }

    #[test]
    fn only_one_is_in_the_pass() {
        let (turn, inside, done) = (Turn::new(), AtomicU32::new(0), AtomicU32::new(0));
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    for _ in 0..25 {
                        let waited = turn.take(PATIENCE, || {
                            assert_eq!(inside.fetch_add(1, Relaxed), 0);
                            std::thread::yield_now();
                            // One inside its own does not wait.
                            assert_eq!(turn.take(PATIENCE, || {}), Some(Duration::ZERO));
                            inside.fetch_sub(1, Relaxed);
                            done.fetch_add(1, Relaxed);
                        });
                        assert!(waited.is_some());
                    }
                });
            }
        });
        assert_eq!(done.load(Relaxed), 100);
        assert!(turn.inside.lock().unwrap().is_none());
    }

    #[test]
    fn a_pass_that_does_not_end_is_not_waited_for_twice() {
        let turn = Turn::new();
        *turn.inside.lock().unwrap() = Some(std::thread::spawn(|| std::thread::current().id()).join().unwrap());
        let mut ran = 0;
        assert_eq!(turn.take(Duration::from_millis(5), || ran += 1), None);
        assert_eq!(turn.take(PATIENCE, || ran += 1), Some(Duration::ZERO));
        assert_eq!(ran, 2);
    }
}
