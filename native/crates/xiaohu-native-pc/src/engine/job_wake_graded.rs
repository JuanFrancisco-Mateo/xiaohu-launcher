// SPDX-License-Identifier: GPL-3.0-or-later
//! Graded queue-0 worker spinning and zero-syscall wake elision
//! (`XIAOHU_NATIVE_PC_JOB_WAKE_GRADED=1`, off by default).
//!
//! Adapted from EngineHook 3.3 (`crates/enginehook-adapter/src/job_wake`,
//! `sites/job-wake.toml`, GPL-3.0-or-later; credited in `native/NOTICE.md`).
//!
//! The title wakes idle workers in index order (`0..7`). On hosts with at least
//! 16 fast processors, queue-0 workers spin on their awake flag for a graded
//! budget (`[200, 200, 100, 100, 50, 30, 20, 10]` us) while queues 1..3 sleep
//! immediately. A cache-line-aligned sleep mark per worker lets wakers skip
//! `SetEvent` whenever the worker is still spinning or not yet parked in the
//! kernel, turning hot wakes into a single store instead of two syscalls.
//!
//! No wake is lost: the worker sets its mark and then reads its flag, the waker sets the flag (the title's store) and then takes the mark, both with full
//! fences between. So either the waker finds the mark and signals the event, or the worker sees the flag and does not sleep. That holds only as long as a mark is
//! one worker's alone: it belongs to the first record that comes with its number ([`Mark::is_of`]), and any other sleeps and is woken as the title does it.
//! The worker loop then no longer looks for jobs before it sleeps ([`super::jobs`]): it waits at its flag instead.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const SWITCH: &str = "XIAOHU_NATIVE_PC_JOB_WAKE_GRADED";

/// Worker sleep site: `mov rcx, [rsi+18h]; call 0x1784d0`.
const SLEEP_RVA: usize = 0x0221_C3B9;
const SLEEP_SPAN: [u8; 9] = [0x48, 0x8B, 0x4E, 0x18, 0xE8, 0x0E, 0xC1, 0xF5, 0xFD];
/// `mov rcx, [rsi+18h]` -> `mov rcx, rsi; nop`.
const SLEEP_ARG_OLD: [u8; 4] = [0x48, 0x8B, 0x4E, 0x18];
const SLEEP_ARG_NEW: [u8; 4] = [0x48, 0x89, 0xF1, 0x90];
const SLEEP_CALL_RVA: usize = 0x0221_C3BD;
const SLEEP_CALL_OLD: [u8; 5] = [0xE8, 0x0E, 0xC1, 0xF5, 0xFD];
const WAIT_THUNK: usize = 0x0017_84D0;

/// Worker wake site: `mov rax, [rax+rbx+8]; mov ebp, edx; mov rcx, rax; call 0x5930`.
const WAKE_RVA: usize = 0x04DA_42A7;
const WAKE_SPAN: [u8; 15] = [
    0x48, 0x8B, 0x44, 0x18, 0x08, 0x89, 0xD5, 0x48, 0x89, 0xC1, 0xE8, 0x7A, 0x16, 0x26, 0xFB,
];
/// `mov rax, [rax+rbx+8]` -> `lea rax, [rax+rbx+0]`.
const WAKE_ARG_OLD: [u8; 5] = [0x48, 0x8B, 0x44, 0x18, 0x08];
const WAKE_ARG_NEW: [u8; 5] = [0x48, 0x8D, 0x44, 0x18, 0x00];
const WAKE_CALL_RVA: usize = 0x04DA_42B1;
const WAKE_CALL_OLD: [u8; 5] = [0xE8, 0x7A, 0x16, 0x26, 0xFB];
const SIGNAL_THUNK: usize = 0x0000_5930;

/// Per-worker spin durations on queue 0 (microseconds), indexed by worker id.
const LOOKS: [u32; WORKERS] = [200, 200, 100, 100, 50, 30, 20, 10];
/// Minimum fast processors required before queue-0 workers spin.
const SPIN_PROCESSORS: usize = 16;
/// The frame's job queue; queues 1..3 idle for long and sleep immediately.
const FRAME_QUEUE: u32 = 0;

const QUEUES: usize = 4;
const WORKERS: usize = 8;

mod off {
    pub const QUEUE: usize = 0x08;
    pub const FLAG: usize = 0x10;
    pub const EVENT: usize = 0x18;
    pub const INDEX: usize = 0x20;
    pub const QUEUE_ID: usize = 0x10;
    pub const QUEUE_RUNNING: usize = 0x20;
}

/// "Asleep in Windows", and whose it is.
#[repr(align(64))]
struct Mark {
    asleep: AtomicU32,
    record: AtomicUsize,
}

impl Mark {
    const fn new() -> Mark {
        Mark { asleep: AtomicU32::new(0), record: AtomicUsize::new(0) }
    }

    /// Whether this is the mark of the worker with this record: the first one that asks has it for good. (Two workers at one mark would take each other's
    /// wakes. Both sides ask here, so they always agree on who has none.)
    fn is_of(&self, record: usize) -> bool {
        let there = self.record.load(Ordering::Relaxed);
        there == record
            || there == 0 && self.record.compare_exchange(0, record, Ordering::Relaxed, Ordering::Relaxed).map_or_else(|other| other == record, |_| true)
    }
}

static MARKS: [Mark; QUEUES * WORKERS] = [const { Mark::new() }; QUEUES * WORKERS];
static WAIT: AtomicUsize = AtomicUsize::new(0);
static SIGNAL: AtomicUsize = AtomicUsize::new(0);
static LOOKING: AtomicBool = AtomicBool::new(false);

fn looks_on(fast_processors: usize) -> bool {
    fast_processors >= SPIN_PROCESSORS
}

#[derive(Clone, Copy)]
struct Worker<'a> {
    flag: &'a AtomicU32,
    running: &'a AtomicU32,
    mark: &'a AtomicU32,
    event: usize,
    queue: u32,
    index: u32,
}

impl Worker<'_> {
    /// # Safety
    /// `record` must point to a live worker record of the title.
    unsafe fn of(record: *const u8) -> Option<Self> {
        if record.is_null() {
            return None;
        }
        // SAFETY: caller guarantees `record` is a live title worker record.
        unsafe {
            let queue = record.add(off::QUEUE).cast::<*const u8>().read();
            if queue.is_null() {
                return None;
            }
            let id = queue.add(off::QUEUE_ID).cast::<u32>().read();
            let index = record.add(off::INDEX).cast::<u32>().read();
            if id as usize >= QUEUES || index as usize >= WORKERS {
                return None;
            }
            let mark = &MARKS[id as usize * WORKERS + index as usize];
            if !mark.is_of(record as usize) {
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| tracing::warn!("the engine: two job workers have number {index} of queue {id}; the second one sleeps as the title has it"));
                return None;
            }
            Some(Self {
                flag: &*record.add(off::FLAG).cast(),
                running: &*queue.add(off::QUEUE_RUNNING).cast(),
                mark: &mark.asleep,
                event: record.add(off::EVENT).cast::<usize>().read(),
                queue: id,
                index,
            })
        }
    }

    fn look(self) -> Duration {
        if self.queue != FRAME_QUEUE || !LOOKING.load(Ordering::Relaxed) {
            return Duration::ZERO;
        }
        LOOKS
            .get(self.index as usize)
            .map_or(Duration::ZERO, |&us| Duration::from_micros(u64::from(us)))
    }

    fn sleep(self, spin: Duration, mut wait: impl FnMut(usize)) {
        if self.seen_within(spin) {
            return;
        }
        loop {
            self.mark.store(1, Ordering::SeqCst);
            if self.flag.load(Ordering::SeqCst) != 0 {
                // If a waker already took the mark, consume its SetEvent so the
                // auto-reset event does not stay signalled into the next sleep.
                if self.mark.swap(0, Ordering::SeqCst) == 0 {
                    wait(self.event);
                }
                return;
            }
            wait(self.event);
            if self.flag.load(Ordering::SeqCst) != 0 || self.running.load(Ordering::SeqCst) == 0 {
                self.mark.store(0, Ordering::SeqCst);
                return;
            }
        }
    }

    fn seen_within(self, spin: Duration) -> bool {
        if self.flag.load(Ordering::Acquire) != 0 {
            return true;
        }
        if spin.is_zero() {
            return false;
        }
        let start = Instant::now();
        loop {
            for _ in 0..16 {
                std::hint::spin_loop();
                if self.flag.load(Ordering::Acquire) != 0 {
                    return true;
                }
            }
            if start.elapsed() >= spin {
                return false;
            }
        }
    }

    fn wake(self, signal: impl FnOnce(usize)) {
        if self.mark.swap(0, Ordering::SeqCst) != 0 {
            signal(self.event);
        }
    }
}

extern "system" fn sleep(record: *const u8) -> u32 {
    // SAFETY: stored before the call site was redirected.
    let wait = unsafe { std::mem::transmute::<usize, extern "system" fn(usize) -> u32>(WAIT.load(Ordering::Relaxed)) };
    // SAFETY: title worker loop passes its own worker record in `rcx`.
    let Some(worker) = (unsafe { Worker::of(record) }) else {
        if record.is_null() {
            return 0;
        }
        // SAFETY: fallback to original event field if queue/index is outside known bounds.
        let event = unsafe { record.add(off::EVENT).cast::<usize>().read() };
        return wait(event);
    };
    let mut answer = 0;
    worker.sleep(worker.look(), |event| {
        answer = wait(event);
        super::jobs::note_slept(event);
    });
    answer
}

extern "system" fn wake(flag: *const u8) -> i32 {
    // SAFETY: stored before the call site was redirected.
    let signal = unsafe { std::mem::transmute::<usize, extern "system" fn(usize) -> i32>(SIGNAL.load(Ordering::Relaxed)) };
    if flag.is_null() {
        return 0;
    }
    // SAFETY: title waker passes `&record.flag` in `rcx`.
    let Some(worker) = (unsafe { Worker::of(flag.sub(off::FLAG)) }) else {
        // SAFETY: fallback to original event field (`flag + 8`).
        let event = unsafe { flag.add(off::EVENT - off::FLAG).cast::<usize>().read() };
        return signal(event);
    };
    let mut answer = 1;
    let mut signalled = false;
    worker.wake(|event| {
        signalled = true;
        super::jobs::note_wake(event, || {
            answer = signal(event);
        });
    });
    super::gap::did(super::gap::Did::Wakes, u64::from(!signalled), 1);
    answer
}

/// Installs graded queue-0 worker spinning and mark-based wake elision when
/// `XIAOHU_NATIVE_PC_JOB_WAKE_GRADED=1` (off by default).
///
/// # Safety
/// `base` must be the mapped retail title image while no title threads run.
pub(super) unsafe fn install(base: usize) -> Result<bool, String> {
    if !xiaohu_native_core::switch::on(SWITCH) {
        return Ok(false);
    }
    // SAFETY: read-only verification against the mapped retail image.
    let (sleep_ok, wake_ok) = unsafe {
        let s = std::slice::from_raw_parts((base + SLEEP_RVA) as *const u8, SLEEP_SPAN.len());
        let w = std::slice::from_raw_parts((base + WAKE_RVA) as *const u8, WAKE_SPAN.len());
        (s == SLEEP_SPAN, w == WAKE_SPAN)
    };
    if !sleep_ok || !wake_ok {
        tracing::warn!("the engine: graded job wakes skipped ({SWITCH}=1: retail site bytes differ)");
        return Ok(false);
    }
    WAIT.store(base + WAIT_THUNK, Ordering::Relaxed);
    SIGNAL.store(base + SIGNAL_THUNK, Ordering::Relaxed);
    let fast = xiaohu_native_core::processors::fast();
    let looking = looks_on(fast);
    LOOKING.store(looking, Ordering::Relaxed);
    // SAFETY: both spans verified above; title threads have not started yet.
    unsafe {
        xiaohu_native_loader::call_site(base + SLEEP_CALL_RVA, &SLEEP_CALL_OLD, sleep as *const () as usize)
            .and_then(|()| xiaohu_native_loader::patch(base + SLEEP_RVA, &SLEEP_ARG_OLD, &SLEEP_ARG_NEW))
            .map_err(|e| format!("the engine: graded job sleep at +{SLEEP_RVA:#x}: {e}"))?;
        xiaohu_native_loader::call_site(base + WAKE_CALL_RVA, &WAKE_CALL_OLD, wake as *const () as usize)
            .and_then(|()| xiaohu_native_loader::patch(base + WAKE_RVA, &WAKE_ARG_OLD, &WAKE_ARG_NEW))
            .map_err(|e| format!("the engine: graded job wake at +{WAKE_RVA:#x}: {e}"))?;
    }
    tracing::info!(
        fast,
        looking,
        looks_us = ?LOOKS,
        "the engine: graded queue-0 job worker wake active ({SWITCH}=1)"
    );
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_displacements_match_thunks() {
        for (call_rva, bytes, target) in [
            (SLEEP_CALL_RVA, SLEEP_CALL_OLD, WAIT_THUNK),
            (WAKE_CALL_RVA, WAKE_CALL_OLD, SIGNAL_THUNK),
        ] {
            let disp = i32::from_le_bytes(bytes[1..].try_into().unwrap());
            assert_eq!((bytes[0], (call_rva + 5).wrapping_add_signed(disp as isize)), (0xE8, target));
        }
        assert_eq!(&SLEEP_SPAN[..4], &SLEEP_ARG_OLD);
        assert_eq!(&SLEEP_SPAN[4..], &SLEEP_CALL_OLD);
        assert_eq!(&WAKE_SPAN[..5], &WAKE_ARG_OLD);
        assert_eq!(&WAKE_SPAN[10..], &WAKE_CALL_OLD);
    }

    #[test]
    fn spin_only_on_sixteen_or_more_fast_processors_and_queue_zero() {
        assert!(!looks_on(8));
        assert!(!looks_on(12));
        assert!(looks_on(16));
        assert!(looks_on(24));
    }

    #[test]
    fn wake_skips_signal_while_worker_is_not_parked() {
        let flag = AtomicU32::new(1);
        let running = AtomicU32::new(1);
        let mark = AtomicU32::new(0);
        let worker = Worker { flag: &flag, running: &running, mark: &mark, event: 0x42, queue: 0, index: 0 };
        let mut signalled = 0u32;
        worker.wake(|_| signalled += 1);
        assert_eq!(signalled, 0);
        let mut waited = 0u32;
        worker.sleep(Duration::from_micros(50), |_| waited += 1);
        assert_eq!(waited, 0);
        mark.store(1, Ordering::SeqCst);
        worker.wake(|_| signalled += 1);
        assert_eq!((signalled, mark.load(Ordering::SeqCst)), (1, 0));
    }

    #[test]
    fn a_mark_is_one_records_alone() {
        let mark = Mark::new();
        assert!(mark.is_of(0x40) && mark.is_of(0x40));
        assert!(!mark.is_of(0x80), "the second one has none");
        assert!(mark.is_of(0x40), "and the first one keeps it");
    }

    /// The title's stop: no flag, only the events.
    #[test]
    fn a_stopped_queue_ends_the_sleep_and_a_stray_signal_does_not() {
        let (flag, running, mark) = (AtomicU32::new(0), AtomicU32::new(1), AtomicU32::new(0));
        let worker = Worker { flag: &flag, running: &running, mark: &mark, event: 0x42, queue: 1, index: 0 };
        let mut waited = 0;
        worker.sleep(Duration::ZERO, |_| {
            waited += 1;
            // (The first signal is left over from an earlier wake.)
            if waited == 2 {
                running.store(0, Ordering::SeqCst);
            }
        });
        assert_eq!((waited, mark.load(Ordering::SeqCst)), (2, 0));
    }

    /// Two that wake each other by turns, as the title does it: the flag first, then the call. Were one wake lost, both would sleep for good. How long each looks
    /// before it sleeps changes all the time, so that wakes meet it looking, on its way to sleep, and asleep.
    #[test]
    fn no_wake_is_lost_whenever_it_comes() {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
        const ROUNDS: u32 = 60_000;
        #[derive(Default)]
        struct Record {
            flag: AtomicU32,
            running: AtomicU32,
            mark: AtomicU32,
            event: usize,
        }
        let made = || -> &'static Record {
            // SAFETY: a plain creation.
            let event = unsafe { CreateEventW(None, false, false, None) }.unwrap().0 as usize;
            Box::leak(Box::new(Record { running: AtomicU32::new(1), event, ..Default::default() }))
        };
        fn of(r: &'static Record) -> Worker<'static> {
            Worker { flag: &r.flag, running: &r.running, mark: &r.mark, event: r.event, queue: 0, index: 0 }
        }
        let done: &'static [AtomicU32; 2] = Box::leak(Box::default());
        let (a, b) = (made(), made());
        let plays = |me: usize, mine: &'static Record, other: &'static Record| {
            std::thread::spawn(move || {
                for n in 0..ROUNDS {
                    if n > 0 || me == 1 {
                        // SAFETY: an event of the test's.
                        of(mine).sleep(Duration::from_micros(u64::from(n % 7)), |event| _ = unsafe { WaitForSingleObject(HANDLE(event as *mut _), INFINITE) });
                        assert_eq!(mine.flag.swap(0, Ordering::SeqCst), 1, "nobody gets up without a wake");
                    }
                    assert_eq!(other.flag.swap(1, Ordering::SeqCst), 0);
                    // SAFETY: as above.
                    of(other).wake(|event| unsafe { SetEvent(HANDLE(event as *mut _)) }.unwrap());
                    done[me].store(n + 1, Ordering::Relaxed);
                }
            })
        };
        let both = [plays(0, a, b), plays(1, b, a)];
        let (mut last, mut since) = (0, Instant::now());
        while both.iter().any(|t| !t.is_finished()) {
            std::thread::sleep(Duration::from_millis(20));
            let now = done.iter().map(|n| n.load(Ordering::Relaxed)).sum();
            if now != last {
                (last, since) = (now, Instant::now());
            }
            assert!(since.elapsed() < Duration::from_secs(10), "both sleep after {now} wakes");
        }
        both.into_iter().for_each(|t| t.join().unwrap());
        assert_eq!(done.iter().map(|n| n.load(Ordering::Relaxed)).sum::<u32>(), 2 * ROUNDS);
    }
}
