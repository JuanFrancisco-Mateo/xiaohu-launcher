//! How full everything is of which there is only so much: one line of the log a minute ("limits: "), and a warning for what is nearly full.
//!
//! A long game ends at the first of these that fills, and minutes before that nothing shows it. So the line has them all with how many there are: each as
//! `name now/there are (most)`, behind that the counts of what happens when one is full. They are for whoever compares the lines of a run: what climbs from
//! one to the next without end will fill.
use std::fmt::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// So often the line comes.
const OFTEN: Duration = Duration::from_secs(60);

/// One thing of which there are `of`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Limit {
    pub(super) name: &'static str,
    pub(super) now: u64,
    pub(super) most: u64,
    pub(super) of: u64,
    /// From so many on it is worth a warning.
    pub(super) near: u64,
}

impl Limit {
    /// `most`: the most there were at a time. Eight of ten are near the end.
    pub(super) fn new(name: &'static str, now: u64, most: u64, of: u64) -> Limit {
        Limit { name, now, most: most.max(now), of, near: (of / 10 * 8).max(1) }
    }

    /// One that is full as a rule, and does no harm so.
    pub(super) fn may_be_full(self) -> Limit {
        Limit { near: u64::MAX, ..self }
    }
}

/// Frames whose end waited until the card was through with older ones, for there was not room enough for another
/// ([`super::views::Blocks::makes_room`]).
#[derive(Default)]
pub(super) struct Short {
    pub(super) frames: AtomicU64,
    /// The longest of these waits, in microseconds.
    pub(super) longest: AtomicU64,
    /// What got no room at all: draws; and dispatches and structures, which come last.
    pub(super) left_out: [AtomicU64; 2],
    /// Views that were another draw's already.
    pub(super) shared: AtomicU64,
    lately: Mutex<Lately>,
}

#[derive(Default)]
struct Lately {
    since: Option<Instant>,
    frames: u32,
    held: u32,
    /// The log has it: once is enough.
    told: bool,
}

impl Lately {
    /// A frame ended, and waited so long. Whether it is time to say so: most frames of the last ten seconds were longer for it.
    fn frame(&mut self, now: Instant, held: Option<Duration>) -> bool {
        const LONG: Duration = Duration::from_secs(10);
        /// Less is none that anybody sees: the card was nearly through.
        const FELT: Duration = Duration::from_millis(2);
        /// Fewer are a pause, or a loading screen that stood.
        const FEWEST: u32 = 30;
        let since = *self.since.get_or_insert(now);
        self.frames += 1;
        self.held += u32::from(held.is_some_and(|took| took >= FELT));
        if now.saturating_duration_since(since) < LONG {
            return false;
        }
        let most = self.frames >= FEWEST && 2 * self.held > self.frames;
        (self.since, self.frames, self.held) = (Some(now), 0, 0);
        most && !std::mem::replace(&mut self.told, true)
    }
}

impl Short {
    /// A frame ended, and waited so long. `unnamed`: how often no short address was left so far. (The log alone says it. A heavy scene can come to this as
    /// well as a long drive, and only for the drive is a new start of any use: what a player is to be told needs runs that show how it comes about.)
    pub(super) fn frame(&self, now: Instant, held: Option<Duration>, unnamed: u64) {
        if let Some(took) = held {
            if self.frames.fetch_add(1, Relaxed) == 0 {
                tracing::warn!("PC renderer: views or tables are nearly full: frames wait until the card is through with older ones");
            }
            self.longest.fetch_max(took.as_micros() as u64, Relaxed);
        }
        if self.lately.lock().unwrap_or_else(|e| e.into_inner()).frame(now, held) {
            tracing::warn!("PC renderer: most frames of ten seconds waited for room for views or tables; without a short address so far: {unnamed}");
        }
    }
}

/// What Windows counts of this process and nobody here does: its objects for windows and for drawing, of which there are 10,000 of each (then no window and no
/// font is to be had any more), its handles, and the MiB that are its own and those that lie in the PC's memory. What climbs here from one hour to the next is
/// lost somewhere, by us or by a driver or an overlay in the game. (Some microseconds.)
pub(super) fn of_windows(all: &mut Vec<Limit>, counts: &mut Vec<(&'static str, u64)>) {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::{GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources, GetProcessHandleCount};
    /// As Windows has it unless somebody changed it.
    const OBJECTS: u64 = 10_000;
    // SAFETY: plain questions about this process, with room for the answers; the memory's structure says how large it is.
    unsafe {
        let own = GetCurrentProcess();
        all.push(Limit::new("windows_objects", GetGuiResources(own, GR_USEROBJECTS).into(), 0, OBJECTS));
        all.push(Limit::new("drawing_objects", GetGuiResources(own, GR_GDIOBJECTS).into(), 0, OBJECTS));
        let mut handles = 0;
        if GetProcessHandleCount(own, &mut handles) != 0 {
            counts.push(("handles", handles.into()));
        }
        let mut memory: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        memory.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if K32GetProcessMemoryInfo(own, &mut memory, memory.cb) != 0 {
            counts.extend([("own_mib", memory.PagefileUsage as u64 >> 20), ("in_memory_mib", memory.WorkingSetSize as u64 >> 20)]);
        }
    }
}

/// Whether a minute has passed since it last said so (the first time: since it was first asked).
pub(super) fn due(now: Instant) -> bool {
    static SINCE: Mutex<Option<Instant>> = Mutex::new(None);
    passed(&mut SINCE.lock().unwrap_or_else(|e| e.into_inner()), now)
}

fn passed(since: &mut Option<Instant>, now: Instant) -> bool {
    let began = *since.get_or_insert(now);
    let over = now.saturating_duration_since(began) >= OFTEN;
    if over {
        *since = Some(now);
    }
    over
}

/// The line; and what is near its end now, for the warning (none: nothing is).
pub(super) fn lines(all: &[Limit], counts: &[(&'static str, u64)]) -> (String, Option<String>) {
    let mut line = String::from("limits:");
    let mut near = String::new();
    for l in all {
        let _ = write!(line, " {} {}/{} ({});", l.name, l.now, l.of, l.most);
        if l.now >= l.near {
            let _ = write!(near, "{}{} {} of {}", if near.is_empty() { "limits: nearly full: " } else { ", " }, l.name, l.now, l.of);
        }
    }
    line.push_str(" counts:");
    for (n, (name, count)) in counts.iter().enumerate() {
        let _ = write!(line, "{} {name} {count}", if n == 0 { "" } else { "," });
    }
    (line, (!near.is_empty()).then_some(near))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_has_each_with_its_limit_and_warns_of_the_nearly_full() {
        let all = [Limit::new("a", 5, 7, 100), Limit::new("b", 80, 3, 100), Limit::new("c", 100, 100, 100).may_be_full(), Limit::new("d", 79, 99, 100)];
        let (line, near) = lines(&all, &[("lost", 2), ("waited", 0)]);
        assert_eq!(line, "limits: a 5/100 (7); b 80/100 (80); c 100/100 (100); d 79/100 (99); counts: lost 2, waited 0");
        assert_eq!(near.as_deref(), Some("limits: nearly full: b 80 of 100"));
        let (_, near) = lines(&[all[1], Limit::new("d", 100, 0, 100)], &[]);
        assert_eq!(near.as_deref(), Some("limits: nearly full: b 80 of 100, d 100 of 100"));
        // What is not there yet is not full.
        assert_eq!(lines(&[Limit::new("none", 0, 0, 0)], &[]).1, None);
    }

    #[test]
    fn it_is_said_once_when_most_frames_wait_for_ten_seconds() {
        const FELT: Option<Duration> = Some(Duration::from_millis(5));
        let began = Instant::now();
        let at = |lately: &mut Lately, from: u64, held: fn(u64) -> bool| (from..from + 101).filter(|n| lately.frame(began + Duration::from_millis(100 * n), FELT.filter(|_| held(*n)))).count();
        // Every third one: slower, but not so that a new start is worth it. Every one of some seconds only: neither.
        assert_eq!((at(&mut Lately::default(), 0, |n| n % 3 == 0), at(&mut Lately::default(), 0, |n| n < 40)), (0, 0));
        let mut lately = Lately::default();
        assert_eq!((at(&mut lately, 0, |_| true), at(&mut lately, 101, |_| true), at(&mut lately, 202, |_| true)), (1, 0, 0));
        // One frame behind a pause, and waits nobody feels.
        let mut lately = Lately::default();
        assert!(!lately.frame(began, None) && !lately.frame(began + Duration::from_secs(11), FELT));
        assert!((0..300).all(|n| !lately.frame(began + Duration::from_millis(11_000 + 100 * n), Some(Duration::from_micros(200)))));
    }

    #[test]
    fn windows_says_what_this_process_has() {
        let said = || {
            let (mut all, mut counts) = (Vec::new(), Vec::new());
            of_windows(&mut all, &mut counts);
            assert_eq!(all.iter().map(|l| (l.name, l.of)).collect::<Vec<_>>(), [("windows_objects", 10_000), ("drawing_objects", 10_000)]);
            assert_eq!(counts.iter().map(|c| c.0).collect::<Vec<_>>(), ["handles", "own_mib", "in_memory_mib"]);
            assert!(counts.iter().all(|c| c.1 > 0), "{counts:?}");
            counts[0].1
        };
        // Many more than other tests open and close meanwhile.
        let before = said();
        let own = std::env::current_exe().unwrap();
        let held: Vec<_> = (0..2000).map(|_| std::fs::File::open(&own).unwrap()).collect();
        assert!(said() >= before + 1000);
        drop(held);
    }

    #[test]
    fn it_comes_once_a_minute() {
        let (began, mut since) = (Instant::now(), None);
        let at = [0, 59, 60, 61, 119, 120, 400, 401].map(|s| passed(&mut since, began + Duration::from_secs(s)));
        assert_eq!(at, [false, false, true, false, false, true, true, false]);
    }
}
