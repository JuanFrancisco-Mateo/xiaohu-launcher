//! A worker of the engine's that is not asleep yet is woken without the system (`XIAOHU_NATIVE_PC_WAKES`; meant for few processors, and
//! not by itself until a run has shown it).
//!
//! Whoever has a job for the engine's workers wakes as many as it needs, each at an event of the system's ([`super::jobs`]). That is a call into the system
//! every time, for one that has just finished looking and is on its way to sleep too, and the frame often waits for the very thread that has to make it.
//!
//! Here each event has a word beside it that says how its worker is, and the two together do exactly what the event did: a wake that comes before the sleep
//! is kept, several that come before it are one, and nobody sleeps through one ([`Bed`]).
//!
//! * The waker leaves its wake in the word. Only if it finds there that the worker sleeps does it call the system.
//! * The worker looks whether a wake lies there, for a moment, then says that it sleeps, unless one came meanwhile, and sleeps at the word.
//!
//! The engine ends its workers by the events themselves, past our wake: so one that sleeps looks at its event now and then ([`LOOKS_AGAIN_MS`]).
//! The idea of a word in the event's place is NOTICE#05's, by way of NOTICE#11, whose form wakes by the engine's own counts anew; here those counts are the
//! engine's as they were, and so is who is woken.
//!
//! **One look more** comes with it: before a worker sleeps the engine has it look into its own pool once more, but not into the other one it helps. A job put
//! there in that moment, for which the other pool's own workers do not suffice, waits until one of them is through. It looks into both now ([`last_look`]).
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*, fence};

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{WaitForSingleObject, WaitOnAddress, WakeByAddressSingle};

use super::parts::WAKES;

// How a worker is, in its word.
/// Awake, and nobody has woken it.
const UP: u32 = 0;
/// Somebody has, by the word alone: the next sleep is none.
const WOKEN: u32 = 1;
/// Somebody has, and signals its event: the next sleep is over when that comes.
const SIGNALLED: u32 = 2;
/// It sleeps at the word, or at the event itself.
const ASLEEP: u32 = 3;
const AT_EVENT: u32 = 4;

/// How often it looks for a wake before it sleeps: about half a microsecond. (It has looked for work long enough, [`super::jobs`].)
const GLANCES: u32 = 16;
const LOOKS_AGAIN_MS: u32 = 100;

/// A word, in lines of the processor's cache of its own, and whose it is.
#[repr(align(128))]
struct Bed {
    event: AtomicUsize,
    word: AtomicU32,
}

/// The engine has fifteen workers; an event that finds no place is used as it was.
const BEDS: usize = 64;

struct Beds([Bed; BEDS]);

static ALL: Beds = Beds([const { Bed { event: AtomicUsize::new(0), word: AtomicU32::new(UP) } }; BEDS]);

impl Beds {
    /// The place of an event's. It stays its place for good.
    fn of(&self, event: usize) -> Option<&Bed> {
        (0..BEDS).map(|k| &self.0[(event / 4 + k) % BEDS]).find(|bed| {
            let there = bed.event.load(Relaxed);
            there == event || there == 0 && bed.event.compare_exchange(0, event, Relaxed, Relaxed).map_or_else(|other| other == event, |_| true)
        })
    }
}

impl Bed {
    /// `signals` is the event's own wake. `by_word`: as this module has it; else the system is called for one that is awake too, as the engine does.
    fn wake(&self, by_word: bool, signals: impl FnOnce()) {
        // What there is to do was written before this: either the worker sees it when it is up, or this sees how the worker is.
        fence(SeqCst);
        let mut how = self.word.load(SeqCst);
        loop {
            let to = match how {
                // One is on its way: the worker looks for work after that one.
                WOKEN | SIGNALLED => return,
                UP if !by_word => SIGNALLED,
                AT_EVENT => SIGNALLED,
                _ => WOKEN,
            };
            match self.word.compare_exchange(how, to, SeqCst, SeqCst) {
                Ok(_) => break,
                Err(now) => how = now,
            }
        }
        match how {
            // SAFETY: only an address.
            ASLEEP => unsafe { WakeByAddressSingle(self.word.as_ptr().cast()) },
            UP if by_word => {}
            _ => signals(),
        }
    }

    /// The worker sleeps until it is woken. `event`: its own; `sleeps`: the engine's sleep at it. What it looks at when this is over is no older than the
    /// wake it got up by.
    fn sleep(&self, event: HANDLE, by_word: bool, sleeps: impl FnOnce()) {
        if by_word {
            for _ in 0..GLANCES {
                if self.word.load(Relaxed) != UP {
                    break;
                }
                std::hint::spin_loop();
            }
        }
        match self.word.compare_exchange(UP, if by_word { ASLEEP } else { AT_EVENT }, SeqCst, SeqCst) {
            Ok(_) if by_word => {
                while self.word.load(SeqCst) == ASLEEP {
                    // SAFETY: the word, and what it was, for as long as the call takes; the worker's event.
                    unsafe {
                        let _ = WaitOnAddress(self.word.as_ptr().cast(), (&raw const ASLEEP_IS).cast(), 4, Some(LOOKS_AGAIN_MS));
                        // (The engine's own signal, which knows nothing of the word.)
                        if self.word.load(SeqCst) == ASLEEP && WaitForSingleObject(event, 0) == WAIT_OBJECT_0 {
                            break;
                        }
                    }
                }
            }
            // It sleeps at the event, or was woken before it slept by one who signals that.
            Ok(_) | Err(SIGNALLED) => sleeps(),
            Err(_) => {}
        }
        self.word.swap(UP, SeqCst);
    }
}

/// What the word is compared with.
static ASLEEP_IS: u32 = ASLEEP;

/// In place of the engine's wake at `event`.
pub(super) fn wake(event: usize, signals: impl FnOnce()) {
    match ALL.of(event).filter(|_| WAKES.is_in_place()) {
        Some(bed) => bed.wake(WAKES.works(), signals),
        None => signals(),
    }
}

/// In place of a worker's sleep at `event`, until somebody wakes it.
pub(super) fn sleep(event: usize, sleeps: impl FnOnce()) {
    match ALL.of(event).filter(|_| WAKES.is_in_place()) {
        Some(bed) => bed.sleep(HANDLE(event as *mut _), WAKES.works(), sleeps),
        None => sleeps(),
    }
}

/// The call by which a worker that has said that it sleeps looks into its own pool once more.
pub(super) const LOOKS_LAST: (usize, [u8; 5]) = (0x0221_C3A0, [0xE8, 0x4B, 0x16, 0xB8, 0x02]);

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64};
    use std::time::{Duration, Instant};

    use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent};

    use super::*;

    /// A bed with an event such as the engine's: it lets one through and is shut again.
    fn made() -> (&'static Bed, usize) {
        // SAFETY: a plain creation.
        let event = unsafe { CreateEventW(None, false, false, None) }.unwrap();
        (Box::leak(Box::new(Bed { event: AtomicUsize::new(event.0 as usize), word: AtomicU32::new(UP) })), event.0 as usize)
    }

    fn signals(event: usize) {
        // SAFETY: an event of the test's.
        unsafe { SetEvent(HANDLE(event as *mut _)) }.unwrap();
    }

    fn sleeps(bed: &Bed, event: usize, by_word: bool) {
        // SAFETY: as above.
        bed.sleep(HANDLE(event as *mut _), by_word, || _ = unsafe { WaitForSingleObject(HANDLE(event as *mut _), INFINITE) });
    }

    #[test]
    fn a_wake_before_the_sleep_is_kept_and_several_are_one() {
        let (bed, event) = made();
        let called = AtomicU32::new(0);
        for _ in 0..3 {
            bed.wake(true, || _ = called.fetch_add(1, Relaxed));
        }
        sleeps(bed, event, true);
        assert_eq!((called.load(Relaxed), bed.word.load(Relaxed)), (0, UP), "nobody called the system");
        // Now it sleeps until the next one.
        let up = Arc::new(AtomicBool::new(false));
        let sleeper = {
            let up = up.clone();
            std::thread::spawn(move || {
                sleeps(bed, event, true);
                up.store(true, Release);
            })
        };
        std::thread::sleep(Duration::from_millis(30));
        assert!(!up.load(Acquire));
        bed.wake(true, || panic!("it sleeps at the word"));
        sleeper.join().unwrap();
    }

    #[test]
    fn the_engines_own_signal_gets_it_up_too() {
        let (bed, event) = made();
        let since = Instant::now();
        std::thread::scope(|s| {
            s.spawn(|| sleeps(bed, event, true));
            std::thread::sleep(Duration::from_millis(20));
            signals(event);
        });
        assert!(since.elapsed() < Duration::from_secs(5));
        assert_eq!(bed.word.load(Relaxed), UP);
    }

    /// Two that wake each other by turns, a hundred thousand times, and which of them does it by the word changes all the time: were one wake lost, both would
    /// sleep for good. (The look at the event finds nothing: nobody signals it but the wakes.)
    #[test]
    fn no_wake_is_lost_whichever_way_it_goes() {
        let ways = |n: u64, by: u64| n / by % 3 != 0;
        let (a, b) = (made(), made());
        let done = Arc::new(AtomicU64::new(0));
        let plays = |mine: (&'static Bed, usize), other: (&'static Bed, usize), first: bool, done: Arc<AtomicU64>| {
            std::thread::spawn(move || {
                for n in 0..100_000u64 {
                    if n > 0 || !first {
                        sleeps(mine.0, mine.1, ways(n, 7));
                    }
                    other.0.wake(ways(n, 11), || signals(other.1));
                    done.fetch_add(1, Relaxed);
                }
            })
        };
        let both = [plays(a, b, true, done.clone()), plays(b, a, false, done.clone())];
        let (mut last, mut since) = (0, Instant::now());
        while both.iter().any(|t| !t.is_finished()) {
            std::thread::sleep(Duration::from_millis(20));
            let now = done.load(Relaxed);
            if now != last {
                (last, since) = (now, Instant::now());
            }
            assert!(since.elapsed() < Duration::from_secs(10), "both sleep after {now} wakes");
        }
        both.into_iter().for_each(|t| t.join().unwrap());
        assert_eq!(done.load(Relaxed), 200_000);
    }

    #[test]
    fn every_event_has_a_place_of_its_own() {
        let beds = Beds([const { Bed { event: AtomicUsize::new(0), word: AtomicU32::new(UP) } }; BEDS]);
        let places: Vec<_> = (1..=BEDS).map(|n| beds.of(n * 4 * 16).map(|bed| &raw const *bed)).collect();
        assert!(places.iter().all(Option::is_some));
        assert!(places.iter().enumerate().all(|(n, place)| !places[..n].contains(place)));
        assert_eq!(beds.of(4 * 16).map(|bed| &raw const *bed), places[0], "it stays");
        assert!(beds.of(4).is_none(), "there is none left");
    }

    #[test]
    fn the_last_look_is_a_call_of_the_same_function() {
        let away = i32::from_le_bytes(LOOKS_LAST.1[1..].try_into().unwrap());
        assert_eq!((LOOKS_LAST.0 + 5).wrapping_add_signed(away as isize), 0x04D9_D9F0);
    }
}
