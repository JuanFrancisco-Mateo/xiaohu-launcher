//! A report on its way to a pad while the thread that reads the pad goes on reading.
//!
//! The reader of a pad also sends it what the title asks for: motors, triggers, lights. It used to wait until such a report was out, up to
//! [`WRITE_MS`] where the pad did not take it, and asked for no input meanwhile: what the player did in that time came late. Now a report is
//! handed to Windows, and the reader looks once each turn whether it is out. One is on its way at a time; what is asked for meanwhile goes with the next.
//!
//! That a pad should be read on meanwhile, and a line a minute that shows it, is from **Engine Hook Enhanced** by codyrainy1
//! (`crates/enginehook-pads/src/playstation.rs`, commit e46544b, GPL-3.0-or-later). Written anew here.
//!
//! Not by itself: nobody has tried it on a pad yet. The reader waits for each report, as before; `XIAOHU_NATIVE_PAD_WRITES_WAIT=0`: it reads on.
use std::cell::UnsafeCell;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, GetLastError, HANDLE};
use windows_sys::Win32::Storage::FileSystem::WriteFile;
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED};

use super::{Output, Told};

/// The longest a report may be on its way before it is given up.
pub(super) const WRITE_MS: u32 = 100;

const SWITCH: &str = "XIAOHU_NATIVE_PAD_WRITES_WAIT";

/// Whether the reader waits for each report, as it always did: by itself.
pub(super) fn waits() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::default_on(SWITCH);
        if !on {
            tracing::info!("PlayStation pads: a pad is read on while a report goes out to it ({SWITCH}=0)");
        }
        on
    })
}

/// The report on its way, if there is one. Windows reads its bytes and writes into `overlapped` until it has ended: both stay where they are until then,
/// and whoever lets go of this waits for that ([`Letter::settle`], also as it is dropped).
pub(super) struct Letter {
    handle: HANDLE,
    event: HANDLE,
    overlapped: Box<UnsafeCell<OVERLAPPED>>,
    report: Vec<u8>,
    /// When it was handed over. Nothing: none is on its way.
    since: Option<Instant>,
    /// What it tells the pad. Nothing: it only reminds the pad of what it was told.
    says: Option<Output>,
}

impl Letter {
    /// For the pad open at `handle` (for overlapped work). `event`: a manual-reset event nobody else uses while one is on its way.
    /// Both stay open for as long as this is there, or until it was settled and sends no more.
    pub(super) fn new(handle: HANDLE, event: HANDLE) -> Letter {
        Letter { handle, event, overlapped: Box::new(UnsafeCell::new(OVERLAPPED::default())), report: Vec::new(), since: None, says: None }
    }

    pub(super) fn on_its_way(&self) -> bool {
        self.since.is_some()
    }

    /// Hands `report` to Windows. How it ended is for [`Self::ended`] to say, also where Windows did not take it: then this is `false`, and it is over.
    /// Only where none is on its way.
    fn send(&mut self, report: Vec<u8>) -> bool {
        debug_assert!(!self.on_its_way());
        self.report = report;
        *self.overlapped.get_mut() = OVERLAPPED { hEvent: self.event, ..Default::default() };
        // SAFETY: the bytes and `overlapped` are left alone until the write has ended.
        let started = unsafe { WriteFile(self.handle, self.report.as_ptr(), self.report.len() as u32, std::ptr::null_mut(), self.overlapped.get()) };
        // SAFETY: a plain query.
        let taken = started != 0 || unsafe { GetLastError() } == ERROR_IO_PENDING;
        self.since = taken.then(Instant::now);
        taken
    }

    /// Whether the one on its way went out whole, and how long it took; nothing while it is on its way, and where there is none. Waits for it for `wait_ms`
    /// at the most. One that took [`WRITE_MS`] is given up.
    fn ended(&mut self, wait_ms: u32) -> Option<(bool, Duration)> {
        let since = self.since?;
        let mut put = 0;
        // SAFETY: the write that was started with this `overlapped`.
        let done = unsafe {
            if wait_ms == 0 {
                GetOverlappedResult(self.handle, self.overlapped.get(), &mut put, 0)
            } else {
                GetOverlappedResultEx(self.handle, self.overlapped.get(), &mut put, wait_ms, 0)
            }
        } != 0;
        // SAFETY: a plain query.
        let under_way = !done && wait_ms == 0 && unsafe { GetLastError() } == ERROR_IO_INCOMPLETE;
        let took = since.elapsed();
        if under_way && took < Duration::from_millis(WRITE_MS.into()) {
            return None;
        }
        if done {
            self.since = None;
            return Some((put as usize >= self.report.len(), took));
        }
        // (Any other error says that it has ended. To ask once more costs nothing then, and nothing of it is in use behind that.)
        Some((self.give_up(), took))
    }

    /// Ends the one on its way and waits until Windows is through with it. Whether it went out whole all the same.
    fn give_up(&mut self) -> bool {
        if self.since.take().is_none() {
            return false;
        }
        let mut put = 0;
        // SAFETY: the write that was started with this `overlapped`; behind the second call nobody writes there or reads the report.
        unsafe {
            CancelIoEx(self.handle, self.overlapped.get());
            GetOverlappedResult(self.handle, self.overlapped.get(), &mut put, 1) != 0 && put as usize >= self.report.len()
        }
    }

    /// Sends `report`, which tells the pad `says`, and waits for it where that is wanted ([`waits`]). Whether it is known already that it did not go out.
    pub(super) fn tell(&mut self, report: Vec<u8>, says: Option<Output>, wait: bool, told: &mut Told, minute: &mut Minute) -> bool {
        self.says = says;
        if !self.send(report) {
            return self.over(false, Duration::ZERO, told, minute);
        }
        wait && self.ended(WRITE_MS).is_some_and(|(went, took)| self.over(went, took, told, minute))
    }

    /// Looks for the end of the one on its way, and notes in `told` what the pad knows now. Whether something was to be told and did not go out.
    pub(super) fn look(&mut self, told: &mut Told, minute: &mut Minute) -> bool {
        self.ended(0).is_some_and(|(went, took)| self.over(went, took, told, minute))
    }

    /// None is on its way after this, and nothing of it in use: one that is, is given up. For whoever goes on to ask the pad something else, or
    /// closes it. `told` has what the pad may know.
    pub(super) fn settle(&mut self, told: &mut Told, minute: &mut Minute) {
        if let Some(since) = self.since {
            let went = self.give_up();
            self.over(went, since.elapsed(), told, minute);
        }
    }

    fn over(&mut self, went: bool, took: Duration, told: &mut Told, minute: &mut Minute) -> bool {
        minute.sent += 1;
        minute.slowest = minute.slowest.max(took);
        let Some(says) = self.says.take() else { return false };
        told.sent(says, went, Instant::now());
        !went
    }
}

impl Drop for Letter {
    fn drop(&mut self) {
        // (A reader settles it before it closes the pad. This is for a reader that panics: the memory goes, and Windows would still use it.)
        self.give_up();
    }
}

/// What a minute with a pad was like, for the log: input that comes late shows here.
pub(super) struct Minute {
    since: Instant,
    last: Option<Instant>,
    reports: u32,
    gap: Duration,
    sent: u32,
    slowest: Duration,
}

impl Minute {
    pub(super) fn new() -> Minute {
        Minute { since: Instant::now(), last: None, reports: 0, gap: Duration::ZERO, sent: 0, slowest: Duration::ZERO }
    }

    /// The pad is silent: the time until it speaks again is its own.
    pub(super) fn silent(&mut self) {
        self.last = None;
    }

    /// Input came. A line each minute in which the pad was sent something.
    pub(super) fn input(&mut self, pad: &str, bluetooth: bool) {
        let now = Instant::now();
        if let Some(last) = self.last.replace(now) {
            self.gap = self.gap.max(now - last);
        }
        self.reports += 1;
        if now - self.since < Duration::from_secs(60) {
            return;
        }
        if self.sent > 0 {
            tracing::info!(
                "PlayStation pad: {pad}{}, last {} s: {} input reports, {:.1} ms the longest between two; {} reports sent to it, {:.1} ms the slowest",
                if bluetooth { " over Bluetooth" } else { "" },
                (now - self.since).as_secs(),
                self.reports,
                self.gap.as_secs_f64() * 1000.0,
                self.sent,
                self.slowest.as_secs_f64() * 1000.0
            );
        }
        *self = Minute { last: self.last, ..Minute::new() };
    }
}

/// A pipe stands for the pad. It keeps nothing: what is sent to the other end is on its way until somebody reads it there, as with a pad that is slow.
#[cfg(test)]
mod tests {
    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, ReadFile};
    use windows_sys::Win32::System::Pipes::CreateNamedPipeW;
    use windows_sys::Win32::System::Threading::CreateEventW;

    use crate::speaker::Audio;
    use super::super::{PadAudio, Triggers};
    use super::*;

    const PIPE_ACCESS_DUPLEX: u32 = 3;

    struct Slow {
        /// Our end: what the reader has open.
        pad: HANDLE,
        /// The pad's own.
        end: HANDLE,
        wrote: HANDLE,
        read: HANDLE,
    }

    impl Slow {
        fn new(name: &str) -> Slow {
            let name: Vec<u16> = format!(r"\\.\pipe\xiaohu-pad-{}-{name}", std::process::id()).encode_utf16().chain([0]).collect();
            // SAFETY: a name with an end; what is made belongs to this.
            let slow = unsafe {
                let pad = CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED, 0, 1, 0, 0, 0, std::ptr::null());
                let end = CreateFileW(name.as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut());
                let event = || CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
                Slow { pad, end, wrote: event(), read: event() }
            };
            assert!(slow.pad != INVALID_HANDLE_VALUE && slow.end != INVALID_HANDLE_VALUE && !slow.wrote.is_null() && !slow.read.is_null());
            slow
        }

        /// The pad takes one report.
        fn takes(&self) -> Vec<u8> {
            let (mut bytes, mut got) = ([0u8; 78], 0);
            // SAFETY: room for what is read.
            assert!(unsafe { ReadFile(self.end, bytes.as_mut_ptr(), 78, &mut got, std::ptr::null_mut()) } != 0);
            bytes[..got as usize].to_vec()
        }

        /// The reader asks for input, the pad gives it, and the reader has it: as in its loop.
        fn input(&self, value: u8) {
            let (mut bytes, mut got) = ([0u8; 64], 0);
            let mut overlapped = OVERLAPPED { hEvent: self.read, ..Default::default() };
            // SAFETY: the buffers outlive both calls: the read has ended behind the last.
            unsafe {
                let started = ReadFile(self.pad, bytes.as_mut_ptr(), 64, std::ptr::null_mut(), &mut overlapped);
                assert!(started != 0 || GetLastError() == ERROR_IO_PENDING);
                let mut put = 0;
                assert!(WriteFile(self.end, [value; 64].as_ptr(), 64, &mut put, std::ptr::null_mut()) != 0);
                assert!(GetOverlappedResultEx(self.pad, &overlapped, &mut got, 5000, 0) != 0);
            }
            assert_eq!((got, bytes), (64, [value; 64]));
        }

        /// The pad is pulled out.
        fn gone(&mut self) {
            // SAFETY: ours, once.
            unsafe { CloseHandle(self.end) };
            self.end = std::ptr::null_mut();
        }
    }

    impl Drop for Slow {
        fn drop(&mut self) {
            for handle in [self.pad, self.end, self.wrote, self.read] {
                if !handle.is_null() {
                    // SAFETY: ours, once.
                    unsafe { CloseHandle(handle) };
                }
            }
        }
    }

    fn motors(strong: u16) -> Output {
        Output {
            motors: (strong, 0),
            triggers: Triggers { left: [0; 11], right: [0; 11] },
            lightbar: None,
            audio: PadAudio::new(Audio::Untouched, false, None),
            player: None,
        }
    }

    /// Looks until it has ended. The longest look, and what the last one said.
    fn until_over(letter: &mut Letter, told: &mut Told, minute: &mut Minute) -> (Duration, bool) {
        let (begun, mut longest) = (Instant::now(), Duration::ZERO);
        loop {
            let look = Instant::now();
            let failed = letter.look(told, minute);
            longest = longest.max(look.elapsed());
            if !letter.on_its_way() {
                return (longest, failed);
            }
            assert!(begun.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn the_pad_is_read_while_a_report_is_on_its_way_to_it() {
        let slow = Slow::new("read-on");
        let (mut told, mut minute) = (Told::new(motors(0)), Minute::new());
        let mut letter = Letter::new(slow.pad, slow.wrote);
        assert!(!letter.look(&mut told, &mut minute) && !letter.on_its_way(), "nothing was sent");

        let begun = Instant::now();
        assert!(!letter.tell(vec![7; 78], Some(motors(9)), false, &mut told, &mut minute));
        for value in 1..=5 {
            slow.input(value);
            minute.input("test", false);
        }
        assert_eq!(minute.reports, 5);
        // (Where the PC was too busy for that within the time a report has, there is nothing to see here.)
        if begun.elapsed() < Duration::from_millis(u64::from(WRITE_MS) / 2) {
            assert!(!letter.look(&mut told, &mut minute) && letter.on_its_way(), "the pad has not taken it yet");
            assert!(told.pad.motors == (0, 0), "nobody knows yet whether the pad was told");
            assert_eq!(slow.takes(), [7; 78]);
            let (_, failed) = until_over(&mut letter, &mut told, &mut minute);
            assert!(!failed && told.pad.motors == (9, 0) && told.failed.is_none());
            assert_eq!(minute.sent, 1);
        }
    }

    #[test]
    fn one_the_pad_does_not_take_is_given_up_and_nobody_waited() {
        let slow = Slow::new("given-up");
        let (mut told, mut minute) = (Told::new(motors(0)), Minute::new());
        let mut letter = Letter::new(slow.pad, slow.wrote);
        let begun = Instant::now();
        assert!(!letter.tell(vec![1; 78], Some(motors(9)), false, &mut told, &mut minute));
        let (longest, failed) = until_over(&mut letter, &mut told, &mut minute);
        assert!(failed && begun.elapsed() >= Duration::from_millis(WRITE_MS.into()));
        assert!(longest < Duration::from_millis(u64::from(WRITE_MS) / 2), "a look took {longest:?}");
        // It is told again, but not at once; something else is.
        let now = Instant::now();
        assert!(told.fails == 1 && !told.due(&motors(9), now) && told.due(&motors(8), now));
        // The next goes out as if nothing had been.
        assert!(!letter.tell(vec![2; 78], Some(motors(8)), false, &mut told, &mut minute));
        assert_eq!(slow.takes(), [2; 78]);
        let (_, failed) = until_over(&mut letter, &mut told, &mut minute);
        assert!(!failed && told.fails == 0 && told.pad.motors == (8, 0));
    }

    /// The ways out of the reader: the pad is pulled out, the game ends, the pad goes over to its other connection. Each settles the letter first.
    #[test]
    fn whoever_leaves_has_nothing_on_its_way() {
        // The game ends, or the cable takes over: all of the handle's work is cancelled by another thread.
        let slow = Slow::new("cancelled");
        let (mut told, mut minute) = (Told::new(motors(0)), Minute::new());
        let mut letter = Letter::new(slow.pad, slow.wrote);
        assert!(!letter.tell(vec![1; 78], Some(motors(9)), false, &mut told, &mut minute));
        let pad = slow.pad as usize;
        // SAFETY: the pipe is open until the end of the test.
        std::thread::spawn(move || unsafe { CancelIoEx(pad as HANDLE, std::ptr::null()) }).join().unwrap();
        let begun = Instant::now();
        letter.settle(&mut told, &mut minute);
        assert!(!letter.on_its_way() && begun.elapsed() < Duration::from_secs(1));
        assert!(told.fails == 1 && told.pad.motors == (9, 0), "it may have arrived: the motors are to be stopped");
        // And the report that lets go of everything goes out behind it, with the same event.
        assert!(!letter.tell(vec![3; 78], None, false, &mut told, &mut minute));
        assert_eq!(slow.takes(), [3; 78]);

        // Nobody cancelled it: the reader does, and does not wait for the pad.
        let slow = Slow::new("settled");
        let mut letter = Letter::new(slow.pad, slow.wrote);
        assert!(!letter.tell(vec![1; 78], Some(motors(9)), false, &mut told, &mut minute));
        let begun = Instant::now();
        letter.settle(&mut told, &mut minute);
        letter.settle(&mut told, &mut minute);
        assert!(!letter.on_its_way() && begun.elapsed() < Duration::from_secs(1));

        // The pad is gone, with one on its way and before the next.
        let mut slow = Slow::new("gone");
        let mut told = Told::new(motors(0));
        let mut letter = Letter::new(slow.pad, slow.wrote);
        assert!(!letter.tell(vec![1; 78], Some(motors(9)), false, &mut told, &mut minute));
        slow.gone();
        letter.settle(&mut told, &mut minute);
        assert!(!letter.on_its_way() && told.fails == 1);
        assert!(letter.tell(vec![2; 78], Some(motors(8)), false, &mut told, &mut minute), "known at once");
        assert!(!letter.on_its_way() && told.fails == 2);
        // (And one that is dropped on its way, as by a panic, is ended.)
        let slow = Slow::new("dropped");
        let mut letter = Letter::new(slow.pad, slow.wrote);
        assert!(!letter.tell(vec![1; 78], None, false, &mut told, &mut minute));
        drop(letter);
    }

    #[test]
    fn the_old_way_is_there_by_itself() {
        if std::env::var_os(SWITCH).is_none() {
            assert!(waits());
        }
    }

    #[test]
    fn the_old_way_waits_for_each() {
        let slow = Slow::new("old-way");
        let (mut told, mut minute) = (Told::new(motors(0)), Minute::new());
        let mut letter = Letter::new(slow.pad, slow.wrote);
        let begun = Instant::now();
        assert!(letter.tell(vec![1; 78], Some(motors(9)), true, &mut told, &mut minute));
        assert!(!letter.on_its_way() && begun.elapsed() >= Duration::from_millis(u64::from(WRITE_MS) - 20));
        std::thread::scope(|threads| {
            let end = slow.end as usize;
            threads.spawn(move || {
                let (mut bytes, mut got) = ([0u8; 78], 0);
                // SAFETY: room for what is read; the pipe is open for longer.
                unsafe { ReadFile(end as HANDLE, bytes.as_mut_ptr(), 78, &mut got, std::ptr::null_mut()) };
            });
            // (The thread may be late once: then it takes the next.)
            let went = (0..20).any(|_| !letter.tell(vec![2; 78], Some(motors(8)), true, &mut told, &mut minute));
            assert!(went && !letter.on_its_way() && told.pad.motors == (8, 0));
        });
    }
}
