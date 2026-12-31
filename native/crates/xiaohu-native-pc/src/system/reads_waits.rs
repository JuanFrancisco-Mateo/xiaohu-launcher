//! How long threads stand at the two locks of [`super::reads`], and which ones (`XIAOHU_NATIVE_PC_READS_WAITS=1`, off).
//!
//! Whoever of the game's threads asks for something of a file notes where all of it goes under one lock ([`At::Places`]) and puts it in line under another
//! ([`At::Lanes`]). Our threads need both for each read they take and finish. A frame can stand there without anybody knowing: the locks are held for
//! microseconds as a rule, but whoever holds one may be put aside by Windows.
//!
//! Each lock is tried first. Only who does not get it looks at the clock and asks what kind of thread it is. All of it is about play alone: what is waited for
//! while a world loads is not in it. A wait belongs to the frame that was shown next after it was over.
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock, TryLockError};
use std::time::{Duration, Instant};

use super::threads::{ThreadIsFor, thread_is_for};

/// The lock somebody wants.
#[derive(Clone, Copy)]
pub(super) enum At {
    /// Where what is being read goes to.
    Places,
    /// The reads that wait for their turn.
    Lanes,
}

const LOCKS: [&str; 2] = ["the list of places", "the line of reads"];

/// So many of the engine's functions that threads run have a place of their own; what comes after them goes together.
const OTHERS: usize = 8;
/// Kinds of threads: jobs, recording, drawing, those others, whoever else is none of ours, and ours.
const KINDS: usize = 3 + OTHERS + 2;
const REST: usize = KINDS - 2;
const OURS: usize = KINDS - 1;

/// A frame that takes longer. (Those of a steady 30 a second are not among them.)
const LONG: Duration = Duration::from_micros(33_400);

/// Waits of one kind: how many, how long together and the longest (nanoseconds).
struct Sum([AtomicU64; 3]);

struct Waits {
    /// The world was drawn in the last frame.
    plays: AtomicBool,
    /// How often each lock was taken.
    taken: [AtomicU64; 2],
    sums: [[Sum; KINDS]; 2],
    /// What the threads of a place among [`OTHERS`] run, from the beginning of the program.
    others: [AtomicUsize; OTHERS],
    /// What the game's threads waited since the last frame, all together (nanoseconds).
    now: AtomicU64,
    /// The most of that in one frame.
    most: AtomicU64,
    frames: AtomicU64,
    /// Frames over [`LONG`], and what was waited in them.
    long: [AtomicU64; 2],
}

static WAITS: Waits = Waits::new();

/// Whether anybody wants to know.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on("XIAOHU_NATIVE_PC_READS_WAITS");
        if on {
            tracing::info!("files: the regular report says who waits at the locks of the reads (XIAOHU_NATIVE_PC_READS_WAITS=1)");
        }
        on
    })
}

/// Takes a lock of the reads', whoever may have died with it.
pub(super) fn lock<T>(at: At, what: &Mutex<T>) -> MutexGuard<'_, T> {
    if on() { WAITS.lock(at, what, Waits::who) } else { what.lock().unwrap_or_else(|e| e.into_inner()) }
}

/// The window shows another frame, which took so long. `plays`: with the world in it.
pub(crate) fn frame(took: Duration, plays: bool) {
    if on() {
        WAITS.frame(took, plays);
    }
}

/// For the regular report: what there was since the last one. Nothing without the switch, or if there was no play.
pub(crate) fn line() -> Option<String> {
    if on() { WAITS.line() } else { None }
}

impl Waits {
    const fn new() -> Waits {
        Waits {
            plays: AtomicBool::new(false),
            taken: [const { AtomicU64::new(0) }; 2],
            sums: [const { [const { Sum([const { AtomicU64::new(0) }; 3]) }; KINDS] }; 2],
            others: [const { AtomicUsize::new(0) }; OTHERS],
            now: AtomicU64::new(0),
            most: AtomicU64::new(0),
            frames: AtomicU64::new(0),
            long: [const { AtomicU64::new(0) }; 2],
        }
    }

    fn lock<'a, T>(&self, at: At, what: &'a Mutex<T>, who: impl FnOnce(&Waits) -> usize) -> MutexGuard<'a, T> {
        let tried = what.try_lock();
        if self.plays.load(Relaxed) {
            self.taken[at as usize].fetch_add(1, Relaxed);
        }
        match tried {
            Ok(has) => has,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => {
                let who = who(self);
                let began = Instant::now();
                let has = what.lock().unwrap_or_else(|e| e.into_inner());
                self.waited(at, who, began.elapsed());
                has
            }
        }
    }

    fn waited(&self, at: At, who: usize, time: Duration) {
        if !self.plays.load(Relaxed) {
            return;
        }
        let time = time.as_nanos() as u64;
        let Sum([times, all, longest]) = &self.sums[at as usize][who];
        times.fetch_add(1, Relaxed);
        all.fetch_add(time, Relaxed);
        longest.fetch_max(time, Relaxed);
        if who != OURS {
            self.now.fetch_add(time, Relaxed);
        }
    }

    /// What kind of thread asks. (Looked up once: a thread stays what it is.)
    fn who(&self) -> usize {
        thread_local! {
            static WHO: Cell<usize> = const { Cell::new(KINDS) };
        }
        let known = WHO.get();
        if known < KINDS {
            return known;
        }
        // SAFETY: this thread's own number.
        let is_for = thread_is_for(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() });
        // (Threads of ours were begun here, with a name. One of the engine's has none that is known here.)
        let ours = std::thread::current().name().is_some_and(|name| name != "main");
        let who = self.kind(is_for, ours);
        if who != REST {
            WHO.set(who);
        }
        who
    }

    fn kind(&self, is_for: Option<ThreadIsFor>, ours: bool) -> usize {
        match is_for {
            // (First: Windows may have given one of ours the number of one of the engine's that ended.)
            _ if ours => OURS,
            Some(ThreadIsFor::Jobs) => 0,
            Some(ThreadIsFor::Records) => 1,
            Some(ThreadIsFor::Draws) => 2,
            Some(ThreadIsFor::Other(at)) => {
                let is_its = |place: &AtomicUsize| place.compare_exchange(0, at, Relaxed, Relaxed).map_or_else(|there| there == at, |_| true);
                self.others.iter().position(is_its).map_or(REST, |i| 3 + i)
            }
            None => REST,
        }
    }

    fn name(&self, who: usize) -> String {
        match who {
            0 => "the engine's jobs".into(),
            1 => "recording".into(),
            2 => "the engine's drawing".into(),
            OURS => "ours".into(),
            REST => "others".into(),
            _ => format!("the engine's +{:#x}", self.others[who - 3].load(Relaxed)),
        }
    }

    fn frame(&self, took: Duration, plays: bool) {
        let waited = self.now.swap(0, Relaxed);
        // (The first one of the world's began when nobody counted.)
        if !(self.plays.swap(plays, Relaxed) && plays) {
            return;
        }
        self.frames.fetch_add(1, Relaxed);
        self.most.fetch_max(waited, Relaxed);
        if took > LONG {
            self.long[0].fetch_add(1, Relaxed);
            self.long[1].fetch_add(waited, Relaxed);
        }
    }

    fn line(&self) -> Option<String> {
        let take = |n: &AtomicU64| n.swap(0, Relaxed);
        let ms = |nanos: u64| nanos as f64 / 1e6;
        let frames = take(&self.frames);
        if frames == 0 {
            return None;
        }
        let mut games = 0;
        let locks: Vec<String> = (0..2)
            .map(|at| {
                let mut all: Vec<(usize, [u64; 3])> = self.sums[at].iter().map(|Sum(sum)| sum.each_ref().map(take)).enumerate().filter(|(_, [times, ..])| *times > 0).collect();
                all.sort_by_key(|&(_, [_, time, _])| std::cmp::Reverse(time));
                games += all.iter().filter(|(who, _)| *who != OURS).map(|(_, [_, time, _])| time).sum::<u64>();
                let who = |&(who, [times, time, longest]): &(usize, [u64; 3])| format!("{} {times} times, {:.3} ms, the longest {:.3}", self.name(who), ms(time), ms(longest));
                let who = if all.is_empty() { "nobody".into() } else { all.iter().map(who).collect::<Vec<_>>().join("; ") };
                format!("{}: taken {} times, waited for by {who}", LOCKS[at], take(&self.taken[at]))
            })
            .collect();
        let [long, in_long] = self.long.each_ref().map(take);
        Some(format!(
            "waits at the reads, {frames} frames: the game's threads together {:.4} ms a frame, at the most {:.3} in one; in the {long} frames over 33 ms {:.4} each, {:.0} % of all that | {}",
            ms(games) / frames as f64,
            ms(take(&self.most)),
            ms(in_long) / long.max(1) as f64,
            100.0 * in_long as f64 / games.max(1) as f64,
            locks.join(" | ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn micros(n: u64) -> Duration {
        Duration::from_micros(n)
    }

    /// The line has every wait in play, by lock and kind of thread, and those of the long frames once more.
    #[test]
    fn the_line_says_who_waited_and_in_which_frames() {
        let waits = Waits::new();
        // Nobody plays yet: that is not counted.
        waits.waited(At::Places, 0, micros(5000));
        waits.frame(micros(40_000), false);
        assert_eq!(waits.line(), None);
        waits.frame(micros(16_000), true);
        assert_eq!(waits.line(), None, "the first one began before");
        let other = waits.kind(Some(ThreadIsFor::Other(0x1234)), false);
        waits.waited(At::Places, 0, micros(100));
        waits.waited(At::Lanes, other, micros(200));
        waits.waited(At::Lanes, other, micros(100));
        waits.waited(At::Lanes, OURS, micros(2000));
        waits.frame(micros(40_000), true);
        waits.waited(At::Places, 0, micros(400));
        waits.frame(micros(16_000), true);
        assert_eq!(
            waits.line().as_deref(),
            Some(
                "waits at the reads, 2 frames: the game's threads together 0.4000 ms a frame, at the most 0.400 in one; in the 1 frames over 33 ms 0.4000 each, 50 % of all that \
                 | the list of places: taken 0 times, waited for by the engine's jobs 2 times, 0.500 ms, the longest 0.400 \
                 | the line of reads: taken 0 times, waited for by ours 1 times, 2.000 ms, the longest 2.000; the engine's +0x1234 2 times, 0.300 ms, the longest 0.200"
            )
        );
        // All of it was told. What comes now begins anew.
        waits.frame(micros(16_000), true);
        let line = waits.line().unwrap();
        assert!(line.contains(" 1 frames: the game's threads together 0.0000 ms") && line.matches("waited for by nobody").count() == 2, "{line}");
    }

    #[test]
    fn each_kind_of_thread_has_its_place() {
        let waits = Waits::new();
        let other = |at| waits.kind(Some(ThreadIsFor::Other(at)), false);
        assert_eq!([ThreadIsFor::Jobs, ThreadIsFor::Records, ThreadIsFor::Draws].map(|of| waits.kind(Some(of), false)), [0, 1, 2]);
        assert_eq!([waits.kind(None, true), waits.kind(Some(ThreadIsFor::Jobs), true), waits.kind(None, false)], [OURS, OURS, REST]);
        let first: Vec<usize> = (1..=OTHERS).map(other).collect();
        assert!(first == (3..REST).collect::<Vec<_>>() && first == (1..=OTHERS).map(other).collect::<Vec<_>>());
        assert_eq!([other(77), other(78), other(2)], [REST, REST, 4], "there is no place left");
        assert_eq!([waits.name(4), waits.name(REST), waits.name(OURS)], ["the engine's +0x2", "others", "ours"]);
        // A thread that was begun here with a name is one of ours.
        assert_eq!(std::thread::Builder::new().name("pc-reads-1".into()).spawn(|| WAITS.who()).unwrap().join().unwrap(), OURS);
    }

    /// Who gets the lock at once has not waited. Who does not is counted for as long as it stood.
    #[test]
    fn a_wait_is_as_long_as_somebody_else_has_the_lock() {
        let (waits, what) = (Waits::new(), Mutex::new(5));
        waits.frame(micros(16_000), true);
        assert_eq!(*waits.lock(At::Lanes, &what, |_| panic!("nobody has it")), 5);
        let has = what.lock().unwrap();
        std::thread::scope(|s| {
            let stands = s.spawn(|| {
                let began = Instant::now();
                *waits.lock(At::Lanes, &what, |_| 2) += 1;
                began.elapsed()
            });
            // (It is counted as taken before it stands there.)
            let began = Instant::now();
            while waits.taken[At::Lanes as usize].load(Relaxed) < 2 && began.elapsed() < Duration::from_secs(20) {
                std::thread::yield_now();
            }
            std::thread::sleep(Duration::from_millis(30));
            drop(has);
            let stood = stands.join().unwrap();
            let [times, all, longest] = waits.sums[At::Lanes as usize][2].0.each_ref().map(|n| n.load(Relaxed));
            assert!(times == 1 && all == longest && (15_000_000..=stood.as_nanos() as u64).contains(&all), "{all} of {stood:?}");
        });
        assert_eq!(*what.lock().unwrap(), 6);
    }
}
