//! Whoever records the longest job of a frame, the lighting's, has a core of the processor for itself (`XIAOHU_NATIVE_PC_OWN_CORE=1`; off until it is
//! measured; takes turns in `XIAOHU_NATIVE_PC_PARTS`).
//!
//! A core that runs two threads slows both of them. With ray tracing on, the lighting's job is some hundred small programs one after the other, on one
//! thread, and on a full processor another thread of the game stands on the same core all the time: a player's Ryzen 7 5700X took 18 ms for it (30 Dec
//! 2026, 14 of 16 processors busy), a Ryzen 9 5950X with cores of the same kind and room to spare 12.5. In four of ten frames there it was the last job done.
//!
//! So while it is recorded, a thread of ours lies on the core's other processor ([`hold`]) and does nothing there, in the way the processor knows as rest
//! ([`Rest`]), at a rank that lets nobody else in. That is a processor less for all others. So it is only done where the lighting has been the last job by
//! a while in the frames before ([`Pays`]), for one job at a time, and never for longer than [`LONGEST`].
//!
//! Taken over from another project and changed; whose it is stands in `native/NOTICE.md`. New here: that it goes by who was last.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessorNumberEx, INFINITE, SetThreadAffinityMask, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL, WaitOnAddress, WakeByAddressSingle,
};

use crate::system::cores::{NOBODY, beside};

/// The core is given back after so long, done or not.
const LONGEST: Duration = Duration::from_millis(25);
/// A rest ends by itself after so many ticks of the processor's clock, some tenth of a millisecond, and begins again.
const REST_TICKS: u32 = 400_000;

/// How a thread waits for a word to change without taking anything from the other thread of its core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rest {
    /// AMD's `monitorx` and `mwaitx`.
    Amd,
    /// Intel's `umonitor` and `umwait`.
    Intel,
    /// `pause`, again and again: it takes a little.
    Pause,
}

impl Rest {
    pub(super) fn of_this_processor() -> Rest {
        use std::arch::x86_64::{__cpuid, __cpuid_count};
        if __cpuid(0x8000_0000).eax >= 0x8000_0001 && __cpuid(0x8000_0001).ecx & 1 << 29 != 0 {
            Rest::Amd
        } else if __cpuid(0).eax >= 7 && __cpuid_count(7, 0).ecx & 1 << 5 != 0 {
            Rest::Intel
        } else {
            Rest::Pause
        }
    }

    /// Rests for so many `ticks` of the processor's clock at the most, as long as `word` is `seen`. (It may end sooner; the caller looks again.)
    pub(super) fn while_it_is(self, word: &AtomicU32, seen: u32, ticks: u32) {
        let at = word.as_ptr();
        match self {
            // SAFETY: the processor has these (`of_this_processor`); they read the word and change what is named, and `rbx` is put back.
            Rest::Amd => unsafe {
                std::arch::asm!(".byte 0x0f, 0x01, 0xfa", in("rax") at, in("ecx") 0, in("edx") 0, options(nostack, preserves_flags));
                if word.load(Acquire) == seen {
                    std::arch::asm!(
                        "mov {kept}, rbx",
                        "mov ebx, {ticks:e}",
                        ".byte 0x0f, 0x01, 0xfb",
                        "mov rbx, {kept}",
                        kept = out(reg) _,
                        ticks = in(reg) ticks,
                        in("eax") 0,
                        in("ecx") 2,
                        options(nostack),
                    );
                }
            },
            // SAFETY: as above.
            Rest::Intel => unsafe {
                std::arch::asm!(".byte 0xf3, 0x0f, 0xae, 0xf0", in("rax") at, options(nostack, preserves_flags));
                if word.load(Acquire) == seen {
                    let until = std::arch::x86_64::_rdtsc() + u64::from(ticks);
                    std::arch::asm!(".byte 0xf2, 0x0f, 0xae, 0xf1", in("ecx") 0, in("eax") until as u32, in("edx") (until >> 32) as u32, options(nostack));
                }
            },
            Rest::Pause => (0..32).for_each(|_| std::hint::spin_loop()),
        }
    }
}

/// Odd while a core is kept. In lines of the processor's cache of its own, for a rest ends when anything in its line is written.
#[repr(align(128))]
struct Turn(AtomicU32);

static TURN: Turn = Turn(AtomicU32::new(0));
/// Since the last line in the log: how often a core was kept, for how long (microseconds), how often it was given back before the job was done, and how
/// often the job ended on another one.
static TIMES: AtomicU64 = AtomicU64::new(0);
static MICROS: AtomicU64 = AtomicU64::new(0);
static TOO_LONG: AtomicU64 = AtomicU64::new(0);
static MOVED: AtomicU64 = AtomicU64::new(0);

struct Keeper {
    thread: HANDLE,
    beside: [u8; 64],
}

// SAFETY: the handle of a thread that never ends; any thread may use it.
unsafe impl Send for Keeper {}
// SAFETY: as above.
unsafe impl Sync for Keeper {}

/// The calling thread's core is its own until this is let go.
pub(super) struct Alone {
    at: u32,
}

/// From now on nobody else works on the calling thread's core. None where it has no second processor, or another job has one.
pub(super) fn hold() -> Option<Alone> {
    let keeper = keeper()?;
    let at = here()?;
    let other = keeper.beside[at as usize];
    if other == NOBODY || !taken() {
        return None;
    }
    let alone = Alone { at };
    // SAFETY: our own thread, and a processor of this PC's. (Nought: the process may not use it. `alone` gives the turn back.)
    if unsafe { SetThreadAffinityMask(keeper.thread, 1 << other) } == 0 {
        return None;
    }
    // SAFETY: only an address.
    unsafe { WakeByAddressSingle(TURN.0.as_ptr().cast()) };
    Some(alone)
}

impl Drop for Alone {
    fn drop(&mut self) {
        TURN.0.fetch_add(1, Release);
        MOVED.fetch_add(u64::from(here() != Some(self.at)), Relaxed);
    }
}

/// The turn is the caller's, if it was nobody's.
fn taken() -> bool {
    let turn = TURN.0.load(Relaxed);
    turn & 1 == 0 && TURN.0.compare_exchange(turn, turn.wrapping_add(1), AcqRel, Relaxed).is_ok()
}

/// The processor the calling thread runs on, of the first 64.
fn here() -> Option<u32> {
    // SAFETY: a number Windows fills.
    let number = unsafe {
        let mut number = std::mem::zeroed();
        GetCurrentProcessorNumberEx(&mut number);
        number
    };
    (number.Group == 0 && number.Number < 64).then_some(u32::from(number.Number))
}

fn keeper() -> Option<&'static Keeper> {
    static KEEPER: OnceLock<Option<Keeper>> = OnceLock::new();
    KEEPER.get_or_init(begin).as_ref()
}

/// Whether this processor has cores with two threads each: the thread that rests is there from now on.
pub(super) fn is_possible() -> bool {
    keeper().is_some()
}

fn begin() -> Option<Keeper> {
    use std::os::windows::io::IntoRawHandle;
    let beside = beside();
    if beside.iter().all(|&at| at == NOBODY) {
        return None;
    }
    let rest = Rest::of_this_processor();
    let thread = std::thread::Builder::new().name("pc-core-kept".into()).stack_size(64 << 10).spawn(move || keep(rest)).ok()?;
    // (The handle is never closed: the thread never ends.)
    let thread: HANDLE = thread.into_raw_handle().cast();
    // SAFETY: our own thread.
    unsafe { SetThreadPriority(thread, THREAD_PRIORITY_TIME_CRITICAL) };
    tracing::info!("the engine: a thread that rests beside the lighting's: {rest:?}");
    Some(Keeper { thread, beside })
}

fn keep(rest: Rest) {
    loop {
        let seen = TURN.0.load(Acquire);
        if seen & 1 != 0 {
            let began = Instant::now();
            while TURN.0.load(Acquire) == seen && began.elapsed() < LONGEST {
                rest.while_it_is(&TURN.0, seen, REST_TICKS);
            }
            TIMES.fetch_add(1, Relaxed);
            MICROS.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
            TOO_LONG.fetch_add(u64::from(TURN.0.load(Acquire) == seen), Relaxed);
        }
        // SAFETY: the word is there for good, and so is ours for the call. (Who lets go of a core wakes nobody: only the next one that wants one does.)
        unsafe { WaitOnAddress(TURN.0.as_ptr().cast(), (&raw const seen).cast(), 4, INFINITE) };
    }
}

/// Whether a core for the lighting alone is worth what it takes from the others: by how much later it was done than the last of them, on average.
pub(super) struct Pays {
    behind: AtomicU32,
    on: AtomicBool,
}

impl Pays {
    /// It begins when the lighting is so far behind the others (microseconds), and ends when it is no more than so far: with a core of its own it is done sooner
    /// and they later, so what began it goes away in part.
    const BEGINS: u32 = 400;
    const ENDS: u32 = 100;
    /// A frame counts for no more than this, so that one long one does not begin it.
    const MOST: u32 = 5_000;

    pub(super) const fn new() -> Pays {
        Pays { behind: AtomicU32::new(0), on: AtomicBool::new(false) }
    }

    /// A frame's jobs are done: the lighting so many microseconds behind the last of the others (nought: before it).
    pub(super) fn frame(&self, behind: u32) {
        // (Sixteen times the average, so that small ones count. One thread at a time is here.)
        let sum = self.behind.load(Relaxed);
        let sum = sum - sum.div_ceil(16) + behind.min(Self::MOST);
        self.behind.store(sum, Relaxed);
        let line = if self.on.load(Relaxed) { Self::ENDS } else { Self::BEGINS };
        self.on.store(sum / 16 >= line, Relaxed);
    }

    pub(super) fn now(&self) -> bool {
        self.on.load(Relaxed)
    }
}

/// For the log: how often it was so since the last time; nothing where it never was.
pub(super) fn said() -> String {
    let [times, micros, too_long, moved] = [&TIMES, &MICROS, &TOO_LONG, &MOVED].map(|n| n.swap(0, Relaxed));
    if times == 0 {
        return String::new();
    }
    format!(
        "; the lighting had a core to itself {times} times, {:.1} ms each ({too_long} times not to its end, {moved} times it ended on another one)",
        micros as f64 / 1000.0 / times as f64
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_core_is_kept_where_the_lighting_is_last_and_not_where_others_are() {
        let pays = Pays::new();
        assert!(!pays.now());
        // Last by 1.5 ms in four frames of ten: 0.6 ms on average.
        (0..200).for_each(|n| pays.frame(if n % 10 < 4 { 1_500 } else { 0 }));
        assert!(pays.now());
        // It helps, and the lighting is last by little: it goes on.
        (0..200).for_each(|_| pays.frame(200));
        assert!(pays.now());
        // The dense city: others are last, always.
        (0..200).for_each(|_| pays.frame(0));
        assert!(!pays.now() && pays.behind.load(Relaxed) == 0);
        // One long frame does not begin it, and little does not either.
        pays.frame(80_000);
        assert!(!pays.now());
        (0..200).for_each(|_| pays.frame(200));
        assert!(!pays.now());
    }

    #[test]
    fn a_core_is_kept_for_one_thread_at_a_time_and_given_back() {
        if !is_possible() {
            return;
        }
        let until = Instant::now() + Duration::from_secs(5);
        while MICROS.load(Relaxed) < 1_000 && Instant::now() < until {
            // (None: this process may not use the other processor.)
            let Some(alone) = hold() else { return };
            assert!(hold().is_none(), "one at a time");
            std::thread::sleep(Duration::from_millis(3));
            drop(alone);
            assert_eq!(TURN.0.load(Relaxed) & 1, 0, "it is given back");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(TIMES.load(Relaxed) > 0);
    }

    #[test]
    fn a_rest_ends_when_the_word_is_another() {
        let word = AtomicU32::new(1);
        let rest = Rest::of_this_processor();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(5));
                word.store(2, Release);
            });
            let until = Instant::now() + Duration::from_secs(5);
            while word.load(Acquire) == 1 && Instant::now() < until {
                rest.while_it_is(&word, 1, REST_TICKS);
            }
        });
        assert_eq!(word.load(Relaxed), 2);
    }
}
