//! What each kind of the program's threads has of the processors in a frame (`XIAOHU_NATIVE_PC_THREAD_TIMES=1`, off).
//!
//! `the engine's thread:` in the log says how much all threads together work, and the lines of the recording and of the jobs how long some of it took by the
//! clock. By the clock a thread that waits, or stands ready beside busier ones, counts as well: on a PC with few processors that is much of it. Here the
//! processor's own count is asked for each thread ([`QueryThreadCycleTime`]), so the parts add up to the whole.
//!
//! It asks Windows for every thread of the process, so it is done every few seconds by the thread that looks after the pipelines, never by one of a frame's.
//! What a thread did that ended between two looks is missing.
use std::collections::HashMap;
use std::time::Instant;

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;

use super::frames;
use crate::system::{ThreadIsFor, thread_is_for};

/// So many kinds have a place of their own in the line.
const NAMED: usize = 24;

/// What the threads ran since they began, at one moment.
struct Look {
    when: Instant,
    /// The processor's clock: [`QueryThreadCycleTime`] counts at its speed.
    clock: u64,
    frame: u64,
    ran: HashMap<u32, (String, u64)>,
}

impl Look {
    fn now() -> Look {
        let threads = xiaohu_native_loader::Thread::others();
        let ran = threads.iter().filter_map(|t| Some((t.id(), (kind(&t.name(), thread_is_for(t.id())), ran(t.id())?)))).collect();
        // SAFETY: a counter every x64 processor has.
        Look { when: Instant::now(), clock: unsafe { std::arch::x86_64::_rdtsc() }, frame: frames::now(), ran }
    }
}

/// The processor's count for a thread of this process; none if it has ended.
fn ran(thread: u32) -> Option<u64> {
    let mut count = 0;
    // SAFETY: a handle for the one question, closed behind it.
    unsafe {
        let handle = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, thread);
        if handle.is_null() {
            return None;
        }
        let known = QueryThreadCycleTime(handle, &mut count) != 0;
        CloseHandle(handle);
        known.then_some(count)
    }
}

/// What to call it: the engine's by what they are for; ours, the driver's and Windows' by their names without a number at the end.
fn kind(name: &str, is_for: Option<ThreadIsFor>) -> String {
    match is_for {
        Some(ThreadIsFor::Jobs) => "the engine's jobs".to_owned(),
        Some(ThreadIsFor::Records) => "recording".to_owned(),
        Some(ThreadIsFor::Draws) => "the engine's drawing".to_owned(),
        Some(ThreadIsFor::Other(at)) => format!("the engine's +{at:#x}"),
        None => match name.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, ' ' | '-' | '#')) {
            "" => "without a name".to_owned(),
            name => name.to_owned(),
        },
    }
}

/// Of each kind: how many threads worked at all, and their milliseconds a frame, the most first. None without a frame between the two looks.
fn between(was: &Look, is: &Look) -> Option<(u64, Vec<(String, usize, f64)>)> {
    let frames = is.frame.checked_sub(was.frame).filter(|n| *n > 0)?;
    let millis = is.when.saturating_duration_since(was.when).as_secs_f64() * 1000.0;
    let each = millis / is.clock.saturating_sub(was.clock).max(1) as f64 / frames as f64;
    let mut kinds: HashMap<&str, (usize, u64)> = HashMap::new();
    for (id, (kind, ran)) in &is.ran {
        // (One that was not there has done all it did since then. So has another one with the number of one that ended.)
        let before = was.ran.get(id).filter(|(of, before)| of == kind && before <= ran).map_or(0, |(_, before)| *before);
        if *ran > before {
            let sum = kinds.entry(kind.as_str()).or_default();
            *sum = (sum.0 + 1, sum.1 + (ran - before));
        }
    }
    let mut all: Vec<_> = kinds.into_iter().map(|(kind, (n, ran))| (kind.to_owned(), n, ran as f64 * each)).collect();
    all.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    Some((frames, all))
}

fn line(frames: u64, all: &[(String, usize, f64)]) -> String {
    let sum = |of: &[(String, usize, f64)]| of.iter().map(|(_, _, ms)| ms).sum::<f64>();
    let (named, rest) = all.split_at(all.len().min(NAMED));
    let named = named.iter().map(|(kind, n, ms)| format!("{kind} {ms:.2} ({n})")).collect::<Vec<_>>().join(", ");
    let rest = if rest.is_empty() { String::new() } else { format!(", {} kinds more {:.2}", rest.len(), sum(rest)) };
    format!("threads: {:.1} ms of the processors for each of {frames} frames: {named}{rest}", sum(all))
}

/// The looks, for whoever has the time for them.
pub(super) struct Times(Option<Look>);

/// None without the switch. (What the engine's threads are for is kept from the first one on: `system/threads.rs`.)
pub(super) fn asked() -> Option<Times> {
    xiaohu_native_core::switch::on("XIAOHU_NATIVE_PC_THREAD_TIMES").then(|| {
        tracing::info!("PC renderer: every few seconds the log says what each kind of thread worked for a frame (XIAOHU_NATIVE_PC_THREAD_TIMES=1)");
        Times(None)
    })
}

impl Times {
    /// Looks, and says what there was since the last time, if the world was drawn at both ends of it.
    pub(super) fn look(&mut self) {
        if !frames::of_the_world() {
            self.0 = None;
            return;
        }
        let began = Instant::now();
        let now = Look::now();
        // (What the look itself takes, on this thread alone.)
        let took = began.elapsed().as_secs_f64() * 1000.0;
        if let Some((frames, all)) = self.0.as_ref().and_then(|was| between(was, &now)) {
            tracing::info!("{}; this look took {took:.1} ms", line(frames, &all));
        }
        self.0 = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::time::Duration;

    #[test]
    fn a_thread_goes_by_what_it_is_for() {
        assert_eq!(kind("whatever", Some(ThreadIsFor::Jobs)), "the engine's jobs");
        assert_eq!(kind("", Some(ThreadIsFor::Other(0x1234))), "the engine's +0x1234");
        let names = ["xiaohu-native sound 2", "pc-landed", "D3D Background Thread 11", "", "7"].map(|name| kind(name, None));
        assert_eq!(names, ["xiaohu-native sound", "pc-landed", "D3D Background Thread", "without a name", "without a name"]);
    }

    #[test]
    fn each_kind_has_its_share_of_a_frame() {
        let began = Instant::now();
        // A clock of a thousand ticks in a millisecond; ten frames in 200 ms.
        let look = |ms: u64, frame: u64, ran: &[(u32, &str, u64)]| Look {
            when: began + Duration::from_millis(ms),
            clock: 5_000 + ms * 1000,
            frame,
            ran: ran.iter().map(|&(id, kind, ran)| (id, (kind.to_owned(), ran))).collect(),
        };
        let was = look(0, 100, &[(1, "a", 1_000), (2, "a", 0), (3, "b", 50_000), (4, "gone", 9_000), (5, "idle", 7)]);
        // (Number 4 is another thread now, and 6 began meanwhile.)
        let is = look(200, 110, &[(1, "a", 101_000), (2, "a", 60_000), (3, "b", 80_000), (4, "c", 10_000), (5, "idle", 7), (6, "b", 10_000)]);
        let (frames, all) = between(&was, &is).unwrap();
        assert_eq!(line(frames, &all), "threads: 21.0 ms of the processors for each of 10 frames: a 16.00 (2), b 4.00 (2), c 1.00 (1)");
        assert!(between(&was, &look(200, 100, &[])).is_none(), "no frame, nothing to say");
    }

    #[test]
    fn a_thread_that_works_is_seen_to() {
        static ENDS: AtomicBool = AtomicBool::new(false);
        let work = || {
            while !ENDS.load(Relaxed) {
                std::hint::spin_loop();
            }
        };
        let works = std::thread::Builder::new().name("works 1".into()).spawn(work).unwrap();
        let mut was = Look::now();
        std::thread::sleep(Duration::from_millis(200));
        let mut is = Look::now();
        ENDS.store(true, Relaxed);
        works.join().unwrap();
        (was.frame, is.frame) = (1, 2);
        let (_, all) = between(&was, &is).unwrap();
        // (On a busy PC it does not have a processor all the time.)
        assert!(all.iter().any(|(kind, n, ms)| kind == "works" && *n == 1 && *ms > 10.0), "{all:?}");
    }
}
