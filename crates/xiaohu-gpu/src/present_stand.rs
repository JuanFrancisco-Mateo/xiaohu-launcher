//! What a `Present` call that stands waits for, in every build: one line.
//!
//! 27 Dec 2026: ten times in two runs Windows' `Present` did not come back for
//! 0.2 to 2.5 s with nothing left for the card to do. With frame generation the
//! title's submitting thread makes that call between two of its lists, so the log
//! had it as "handing a submission to the driver", and nothing said that the card
//! had long finished. In 14,211 s of play of the days before, on the same PC and
//! the same display driver, there had been none.
//!
//! The call notes when it began. A thread of ours that wakes ten times a second
//! looks once at one that has stood for [`HELD`], and once more after [`AGAIN`]:
//! whether the card has anything left to do, what Windows says the calling thread
//! waits for, whether the game's window is in front, and who has the processors.
//! The line comes when the call is back. Where in the driver or in Windows it
//! stood, `XIAOHU_LATE_FRAMES=1` (`crate::late`) says, with the call stack.
//!
//! How much of the game's card memory Windows had moved out before and after it
//! `crate::moved_out` says.
//!
//! Cost: two stores and two reads of the clock a present, ten looks a second at
//! one number. No line has a name of a file, a person or another program (but
//! Windows' own) in it.
//!
//! Licensed under GPL-3.0-or-later.

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, Once};
use std::time::Duration;

/// As for a frame the card holds ([`crate::freeze::HELD`]).
const HELD_US: u64 = crate::freeze::HELD.as_micros() as u64;
/// The second look: whether it still stands at the same.
const AGAIN_US: u64 = 1_000_000;
const POLL: Duration = Duration::from_millis(100);
/// Between two lines.
const EVERY_US: u64 = 2_000_000;
/// Lines in a session.
const MOST_LINES: u32 = 200;

/// When the call under way began (`crate::host::now_us`), 0: none. One at a time:
/// presents are made one after another (the graphics turn, or a queue's lock).
static SINCE: AtomicU64 = AtomicU64::new(0);
/// The thread that made it.
static THREAD: AtomicU32 = AtomicU32::new(0);
/// The looks into it: when it began, and what was seen.
static LOOKS: Mutex<(u64, String)> = Mutex::new((0, String::new()));
static SAID: Mutex<Said> = Mutex::new(Said { last_us: None, lines: 0, more: 0 });

thread_local! {
    /// What this thread's presents took since [`begin_submission`].
    static HERE_US: Cell<u64> = const { Cell::new(0) };
}

struct Said {
    last_us: Option<u64>,
    lines: u32,
    /// Calls that stood and got no line since the last one.
    more: u32,
}

impl Said {
    /// Whether a line is due at `now_us`, and how many stood without one.
    fn due(&mut self, now_us: u64) -> Option<u32> {
        if self.lines >= MOST_LINES || self.last_us.is_some_and(|last| now_us.saturating_sub(last) < EVERY_US) {
            self.more = self.more.saturating_add(1);
            return None;
        }
        self.last_us = Some(now_us);
        self.lines += 1;
        Some(std::mem::take(&mut self.more))
    }
}

/// A `Present` under way; over when it is dropped. When it began, and what Windows had
/// moved out of the game's card memory then (`crate::moved_out`).
pub(crate) struct Standing(u64, Option<u64>);

/// Right before the call.
pub(crate) fn begin() -> Standing {
    static WATCH: Once = Once::new();
    WATCH.call_once(|| {
        if let Err(error) = std::thread::Builder::new().name("xiaohu-present-look".into()).spawn(watch) {
            tracing::warn!(%error, "presents that stand are not looked at: no thread for it");
        }
        crate::moved_out::start();
    });
    let now = crate::host::now_us().max(1);
    // SAFETY: a plain query.
    THREAD.store(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }, Relaxed);
    SINCE.store(now, Relaxed);
    Standing(now, crate::moved_out::last())
}

impl Drop for Standing {
    fn drop(&mut self) {
        SINCE.store(0, Relaxed);
        let now = crate::host::now_us();
        let took = now.saturating_sub(self.0);
        HERE_US.set(HERE_US.get().saturating_add(took));
        if took >= HELD_US {
            back(self.0, now, took, self.1);
        }
    }
}

/// A submission of this thread's goes to the driver: a picture shown among its
/// lists is counted by itself from here on.
pub(crate) fn begin_submission() {
    HERE_US.set(0);
}

/// What the presents among those lists took.
pub(crate) fn in_submission() -> u64 {
    HERE_US.get()
}

#[cold]
#[inline(never)]
fn back(since: u64, now: u64, took: u64, moved_out: Option<u64>) {
    let seen = {
        let mut looks = LOOKS.lock().unwrap_or_else(|e| e.into_inner());
        if looks.0 == since { std::mem::take(&mut looks.1) } else { String::new() }
    };
    let Some(more) = SAID.lock().unwrap_or_else(|e| e.into_inner()).due(now) else { return };
    tracing::warn!("{}{}", line(took, more, &seen), crate::moved_out::before_text(moved_out));
    crate::moved_out::stood(took, moved_out);
}

fn line(took_us: u64, more: u32, seen: &str) -> String {
    let mut out = format!("Windows' Present call stood for {:.1} ms", took_us as f64 / 1e3);
    if more != 0 {
        out += &format!(" ({more} more such since the last line)");
    }
    if seen.is_empty() { out + "; nobody looked while it stood" } else { out + seen }
}

/// Never ends; the process ends it.
fn watch() {
    let mut buffer = Vec::new();
    // The call looked at last, and how often.
    let mut at = (0u64, 0u32);
    loop {
        std::thread::sleep(POLL);
        let since = SINCE.load(Relaxed);
        if since == 0 {
            continue;
        }
        if at.0 != since {
            at = (since, 0);
        }
        let stood = crate::host::now_us().saturating_sub(since);
        if stood < [HELD_US, AGAIN_US, u64::MAX][at.1.min(2) as usize] {
            continue;
        }
        at.1 += 1;
        let text = format!("; after {:.0} ms: {}", stood as f64 / 1e3, look(&mut buffer));
        // (Back meanwhile: what was seen is not of it.)
        if SINCE.load(Relaxed) != since {
            continue;
        }
        let mut looks = LOOKS.lock().unwrap_or_else(|e| e.into_inner());
        if looks.0 != since {
            *looks = (since, String::new());
        }
        looks.1 += &text;
    }
}

/// Waits for no lock of the submission's.
fn look(buffer: &mut Vec<u64>) -> String {
    let card = match crate::host::stand_look() {
        Some(look) => format!("the card: {}", look.verdict()),
        None => "no host queues".into(),
    };
    let thread = match crate::threads_look::waits_for(buffer, THREAD.load(Relaxed)) {
        Some((state, reason)) => waits(state, reason),
        None => "its thread not found".into(),
    };
    let front = if crate::overlay::perf::in_front() { "the game's window in front" } else { "another window in front" };
    let mut out = format!("{card}; {thread}; {front}");
    if let Some(others) = crate::threads_look::others(buffer) {
        out += &format!("; {others}");
    }
    out
}

/// `KTHREAD_STATE` and `KWAIT_REASON` in words.
fn waits(state: u32, reason: u32) -> String {
    match state {
        2 => return "its thread runs".into(),
        1 | 3 | 7 => return "its thread has work and no processor".into(),
        _ => {}
    }
    let what = match reason {
        0 | 7 => "the system or a driver",
        1..=3 | 8..=10 | 18 | 19 | 23 => "memory or the page file",
        4 | 11 => "a time",
        6 | 13 | 21 | 37 => "another thread of the game, or an event",
        15 => "work in a queue",
        16 | 17 => "the answer of another program",
        27 | 28 | 29 | 34 | 35 | 36 => "a lock inside the system",
        _ => "something else",
    };
    format!("its thread waits for {what} (reason {reason})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_says_how_long_and_what_was_seen() {
        assert_eq!(line(2_499_700, 0, ""), "Windows' Present call stood for 2499.7 ms; nobody looked while it stood");
        assert_eq!(
            line(474_400, 3, "; after 160 ms: x; after 1010 ms: y"),
            "Windows' Present call stood for 474.4 ms (3 more such since the last line); after 160 ms: x; after 1010 ms: y"
        );
    }

    #[test]
    fn one_line_in_two_seconds_and_the_others_are_counted() {
        let mut said = Said { last_us: None, lines: 0, more: 0 };
        assert_eq!(said.due(5_000_000), Some(0));
        assert_eq!(said.due(6_000_000), None);
        assert_eq!(said.due(6_999_999), None);
        assert_eq!(said.due(7_000_000), Some(2));
        said.lines = MOST_LINES;
        assert_eq!(said.due(70_000_000), None);
    }

    #[test]
    fn a_wait_is_told_in_words_with_its_number() {
        assert_eq!(waits(2, 0), "its thread runs");
        assert_eq!(waits(1, 0), "its thread has work and no processor");
        assert_eq!(waits(5, 0), "its thread waits for the system or a driver (reason 0)");
        assert_eq!(waits(5, 17), "its thread waits for the answer of another program (reason 17)");
        assert!(waits(5, 99).ends_with("something else (reason 99)"));
    }

    #[test]
    fn presents_among_a_submissions_lists_add_up() {
        begin_submission();
        drop(Standing(crate::host::now_us().saturating_sub(7_000), None));
        drop(Standing(crate::host::now_us().saturating_sub(5_000), None));
        assert!((12_000..60_000).contains(&in_submission()));
        begin_submission();
        assert_eq!(in_submission(), 0);
    }
}
