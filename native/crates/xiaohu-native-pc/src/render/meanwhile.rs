//! What the PC did while a frame took long, for the frame's line in the log (`docs/PC_RENDER.md`, "Long frames").
//!
//! Most long frames of players' go to nothing of ours. Then these tell apart what else there is: the engine's own thread at work or waiting
//! ([`super::tick`]), many of its threads at work, another program that has the processors, memory that Windows had taken away and brings back,
//! a lot of reading.
//!
//! A single frame says little of that: Windows counts in steps of 16 ms. So what is free is followed over some twenty frames ([`Lately`]), for the line and for
//! whoever asks whether the PC is full. That is one reading for all of them, and each asks with numbers of its own ([`full_with`]): [`is_full`] for the
//! recording jobs (`engine/order.rs`, the part `full_pc`), and the engine's workers for whether they look on for a job (`engine/jobs/look_free.rs`, the part
//! `look_free`).
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessIoCounters, GetProcessTimes, GetSystemTimes, IO_COUNTERS};

/// Counts since the start: time of all processors together (in 100 ns), and what this program had.
#[derive(Clone, Copy, Default)]
struct Counts {
    ours: u64,
    idle: u64,
    all: u64,
    /// Pages Windows had to put in place for it, from the disk or not.
    pages: u32,
    /// Bytes it read from files.
    read: u64,
    /// Bytes it wrote to files.
    written: u64,
}

impl Counts {
    /// (Some microseconds.)
    fn now() -> Option<Counts> {
        let time = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 7];
        let [born, gone, kernel, user, idle, all_kernel, all_user] = &mut t;
        // SAFETY: plain questions about this process and the system, with room for the answers; the memory's structure says how large it is.
        unsafe {
            let own = GetCurrentProcess();
            let mut memory: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            memory.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            let mut files: IO_COUNTERS = std::mem::zeroed();
            let known = GetProcessTimes(own, born, gone, kernel, user) != 0
                && GetSystemTimes(idle, all_kernel, all_user) != 0
                && K32GetProcessMemoryInfo(own, &mut memory, memory.cb) != 0
                && GetProcessIoCounters(own, &mut files) != 0;
            // (The kernel's time has the idle time in it.)
            known.then(|| Counts {
                ours: time(t[2]) + time(t[3]),
                idle: time(t[4]),
                all: time(t[5]) + time(t[6]),
                pages: memory.PageFaultCount,
                read: files.ReadTransferCount,
                written: files.WriteTransferCount,
            })
        }
    }
}

/// What there was between two frames.
#[derive(Debug, PartialEq)]
pub(super) struct Since {
    /// Processors this program kept at work, and all others together.
    ours: f64,
    others: f64,
    processors: usize,
    pages: u32,
    read: u64,
    written: u64,
}

impl Since {
    /// Processors nobody had.
    fn free(&self) -> f64 {
        (self.processors as f64 - self.ours - self.others).max(0.0)
    }

    /// Bytes written by this process between the two frames (catches shader cache WAL flushes on >100 ms hangs).
    pub(super) fn written_bytes(&self) -> u64 {
        self.written
    }
}

impl fmt::Display for Since {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Since { ours, others, processors, pages, read, written: _ } = self;
        write!(f, "this program had {ours:.1} of {processors} processors and others {others:.1}, {pages} pages were put in place for it, {} MiB read", read >> 20)
    }
}

/// Processors in the last frames: those nobody had, those other programs had, and this program's own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Lately {
    pub(crate) free: f64,
    pub(crate) others: f64,
    pub(crate) ours: f64,
}

impl Lately {
    /// By this part of the difference it follows: some twenty frames.
    const FOLLOWS: f64 = 1.0 / 16.0;

    fn first(since: &Since) -> Lately {
        Lately { free: since.free(), others: since.others, ours: since.ours }
    }

    fn one(self, since: &Since) -> Lately {
        let to = |before: f64, now: f64| before + (now - before) * Self::FOLLOWS;
        Lately { free: to(self.free, since.free()), others: to(self.others, since.others), ours: to(self.ours, since.ours) }
    }

    /// Of the free ones, what a program can have that may use `usable` processors: no more than its own threads leave of those. (What it may not use is not
    /// free for it, however idle.)
    pub(crate) fn free_of(&self, usable: usize) -> f64 {
        self.free.min(usable as f64 - self.ours).max(0.0)
    }
}

/// Whether so few processors are free that the PC is full, for one for whom it was or was not before: fewer than `under`; and once it is, until `from` are
/// free again, so that it does not go on and off. Whoever asks has numbers of its own.
pub(crate) fn full_with(free: f64, was: bool, under: f64, from: f64) -> bool {
    free < if was { from } else { under }
}

/// The numbers of [`is_full`]: less than one is free, though others have at least one. It ends when two are free.
const OTHERS_FROM: f64 = 1.0;
const FULL_UNDER: f64 = 1.0;
const FREE_FROM: f64 = 2.0;

/// Whether other programs leave this one no processor free, where they did or did not before.
fn others_fill(lately: &Lately, was: bool) -> bool {
    lately.others >= OTHERS_FROM && full_with(lately.free, was, FULL_UNDER, FREE_FROM)
}

static FULL: AtomicBool = AtomicBool::new(false);
/// The last reading (none: nobody knows yet).
static LATELY: Mutex<Option<Lately>> = Mutex::new(None);

/// Other programs leave this one no processor free just now.
#[inline]
pub(crate) fn is_full() -> bool {
    FULL.load(Relaxed)
}

/// The processors in the last frames, for whoever asks with numbers of its own whether they are full (none: nobody knows yet). Asked once a frame at most.
pub(crate) fn processors_lately() -> Option<Lately> {
    *LATELY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How many processors were free lately, for the line of a long frame.
pub(super) fn lately() -> Option<String> {
    processors_lately().map(|lately| format!("{:.1} processors were free in the frames before it", lately.free))
}

/// Asked once a frame.
#[derive(Default)]
pub(super) struct Meanwhile(Option<Counts>, Option<(Lately, bool)>);

impl Meanwhile {
    /// A frame is over: what there was since the one before it.
    pub(super) fn frame(&mut self) -> Option<Since> {
        let now = Counts::now()?;
        let before = self.0.replace(now)?;
        // (Of the whole PC, as the times are.)
        let since = between(&before, &now, std::thread::available_parallelism().map_or(1, usize::from))?;
        // (The one reading, and what [`is_full`] makes of it.)
        let (lately, full) = match self.1 {
            None => (Lately::first(&since), false),
            Some((lately, full)) => {
                let lately = lately.one(&since);
                (lately, others_fill(&lately, full))
            }
        };
        self.1 = Some((lately, full));
        FULL.store(full, Relaxed);
        *LATELY.lock().unwrap_or_else(PoisonError::into_inner) = Some(lately);
        Some(since)
    }
}

/// None if Windows counted nothing meanwhile (it does so every few milliseconds).
fn between(before: &Counts, now: &Counts, processors: usize) -> Option<Since> {
    let all = now.all.checked_sub(before.all).filter(|&all| all > 0)? as f64;
    let part = |n: u64| (n as f64 / all).min(1.0) * processors as f64;
    let ours = part(now.ours.saturating_sub(before.ours));
    let idle = part(now.idle.saturating_sub(before.idle));
    Some(Since {
        ours,
        others: (processors as f64 - idle - ours).max(0.0),
        processors,
        pages: now.pages.wrapping_sub(before.pages),
        read: now.read.saturating_sub(before.read),
        written: now.written.saturating_sub(before.written),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_processors_time_is_ours_others_and_nobodys() {
        let before = Counts { ours: 1_000, idle: 50_000, all: 100_000, pages: u32::MAX - 1, read: 5 << 20, written: 2 << 20 };
        // Of sixteen processors four were ours, two others'.
        let now = Counts { ours: 1_000 + 4_000, idle: 50_000 + 10_000, all: 100_000 + 16_000, pages: 8, read: 12 << 20, written: 6 << 20 };
        let since = between(&before, &now, 16).unwrap();
        assert_eq!(since, Since { ours: 4.0, others: 2.0, processors: 16, pages: 10, read: 7 << 20, written: 4 << 20 });
        assert_eq!(since.written_bytes(), 4 << 20);
        assert_eq!(since.to_string(), "this program had 4.0 of 16 processors and others 2.0, 10 pages were put in place for it, 7 MiB read");
        assert_eq!(between(&now, &now, 16), None, "nothing was counted");
    }

    #[test]
    fn a_pc_is_full_when_others_leave_nothing_for_some_frames() {
        let since = |ours, others| Since { ours, others, processors: 20, pages: 0, read: 0, written: 0 };
        // (As [`Meanwhile::frame`] has it: the reading, and whether that is full for the recording jobs.)
        let after = |before: (Lately, bool), n: u32, s: &Since| {
            (0..n).fold(before, |(lately, full), _| {
                let lately = lately.one(s);
                (lately, others_fill(&lately, full))
            })
        };
        let calm = (Lately::first(&since(8.0, 1.0)), false);
        assert_eq!(calm.0, Lately { free: 11.0, others: 1.0, ours: 8.0 });
        let busy = since(10.0, 10.0);
        assert!(!after(calm, 10, &busy).1, "a few frames say nothing");
        let full = after(calm, 60, &busy);
        assert!(full.1 && full.0.free < 1.0 && full.0.ours > 9.9);
        // It stays until there is clearly room again.
        assert!(after(full, 100, &since(10.0, 8.5)).1 && !after(full, 100, &since(10.0, 7.5)).1);
        // This program alone is not meant.
        assert!(!after(calm, 200, &since(19.8, 0.2)).1);
    }

    #[test]
    fn one_reading_and_each_who_asks_has_numbers_of_its_own() {
        // Three free: full for one that asks from four on while it was, not for one that was not; and for nobody under one.
        assert!(full_with(3.0, true, 1.5, 4.0) && !full_with(3.0, false, 1.5, 4.0) && !full_with(3.0, true, 1.0, 2.0));
        assert!(full_with(0.9, false, 1.0, 2.0) && !full_with(1.0, false, 1.0, 2.0) && full_with(1.9, true, 1.0, 2.0) && !full_with(2.0, true, 1.0, 2.0));
        // Twenty processors, 6.5 idle, this program had 9: 6.5 are free for it.
        assert_eq!(Lately { free: 6.5, others: 4.5, ours: 9.0 }.free_of(20), 6.5);
        // Held to sixteen of thirty-two, and its threads have 15.5 of them: half a processor, however many of the others are idle.
        assert_eq!(Lately { free: 16.0, others: 0.5, ours: 15.5 }.free_of(16), 0.5);
        // More of its own than it may use (counts that lag): nothing free, and nothing below it.
        assert_eq!(Lately { free: 3.0, others: 0.0, ours: 40.0 }.free_of(16), 0.0);
    }

    #[test]
    fn pages_somebody_touches_and_time_somebody_works_are_seen() {
        let mut m = Meanwhile::default();
        assert_eq!(m.frame(), None, "the first has none before it");
        let began = std::time::Instant::now();
        let mut pages = vec![0u8; 64 << 20];
        while began.elapsed() < std::time::Duration::from_millis(150) {
            pages.iter_mut().step_by(4096).for_each(|b| *b = b.wrapping_add(1));
        }
        let since = m.frame().unwrap();
        assert!(since.pages >= 1000 && since.ours > 0.3, "{since}");
        assert!(since.ours + since.others <= since.processors as f64 + 0.01, "{since}");
        assert!(pages[4096] > 0);
    }
}
