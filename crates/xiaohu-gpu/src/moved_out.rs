//! How much of the game's memory on the card Windows has moved out to RAM, for
//! the log alone: nothing is ever done about it.
//!
//! What DXGI says the game uses stays the same when Windows moves a block of it
//! out, so no other figure of ours shows it. Windows' graphics kernel tells it
//! (`D3DKMTQueryStatistics`, as the Task Manager asks), and beside it what the
//! game really has on the card, with the page tables DXGI leaves out.
//!
//! Why it matters: a block that comes back may cost a stop of a second or more,
//! as others found on Radeon cards. In a few runs of ours Windows' `Present`
//! did not come back for 0.4 to 5.8 s with an idle card, its thread waiting for
//! a lock inside the system. Whether such a stop goes with a block coming back
//! is what the lines here are to show. Room made by the game is what Windows
//! brings blocks back into, so making room because of these figures could bring
//! on the very stops: they are told, not acted on.
//!
//! A thread of its own asks, at most four times a second and never from a frame:
//! the question goes through the same part of Windows and can stand there too.
//! Everybody else reads its last answer.
//!
//! `XIAOHU_MOVED_OUT` (alias `VICTORY_MOVED_OUT`, default on).
//!
//! Licensed under GPL-3.0-or-later.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_MEMORY_SEGMENT_GROUP_LOCAL, D3DKMT_QUERYSTATISTICS, D3DKMT_QUERYSTATISTICS_PROCESS_SEGMENT_GROUP,
};
use windows::Win32::Foundation::LUID;

/// Between an answer and the next question.
const EVERY: Duration = Duration::from_millis(250);
/// A change that is told.
const STEP: u64 = 16 << 20;
/// Lines about changes in a session.
const MOST_LINES: u32 = 40;
/// A question that took this long is told with the change it found.
const STOOD_US: u64 = 100_000;
/// Refusals one after another until it is given up.
const REFUSED: u32 = 8;

/// The last answer, moved out and really there, in bytes and one more; 0: none yet.
static MOVED: AtomicU64 = AtomicU64::new(0);
static THERE: AtomicU64 = AtomicU64::new(0);
/// The most moved out, and how many changes of [`STEP`] or more there were.
static MOST: AtomicU64 = AtomicU64::new(0);
static CHANGES: AtomicU32 = AtomicU32::new(0);
/// The last `Present` that stood and has no line of ours yet.
static STAND: Mutex<Option<Stand>> = Mutex::new(None);

#[derive(Clone, Copy, Debug)]
struct Stand {
    /// When it was over (`crate::host::now_us`), and how long it took.
    over_us: u64,
    took_us: u64,
    before: Option<u64>,
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_core::switch::asked_either("XIAOHU_MOVED_OUT", "VICTORY_MOVED_OUT").unwrap_or(true);
        tracing::info!(on, "card memory: what Windows moves out of it is told (XIAOHU_MOVED_OUT)");
        on
    })
}

/// Starts the thread that asks. Called once, from the first present.
pub(crate) fn start() {
    if !on() {
        return;
    }
    if let Err(error) = std::thread::Builder::new().name("xiaohu-moved-out".into()).spawn(watch) {
        tracing::warn!(%error, "card memory: what Windows moves out of it is not told: no thread for it");
    }
}

/// What was moved out at the last answer, in bytes. One relaxed load.
#[inline]
pub(crate) fn last() -> Option<u64> {
    MOVED.load(Relaxed).checked_sub(1)
}

/// A `Present` that took `took_us` is over; `before` is what [`last`] said when it began. The
/// next answer to a question asked from now on gets a line.
#[cold]
pub(crate) fn stood(took_us: u64, before: Option<u64>) {
    if last().is_some() {
        let over_us = crate::host::now_us();
        *STAND.lock().unwrap_or_else(|e| e.into_inner()) = Some(Stand { over_us, took_us, before });
    }
}

/// For the line of a `Present` that stood: what was moved out before it. Empty if not known.
pub(crate) fn before_text(before: Option<u64>) -> String {
    before.map_or(String::new(), |b| {
        format!("; before it Windows had {} MB of the game's card memory moved out (a line of its own says how much after it)", b >> 20)
    })
}

/// For the line of the long frames: before and after the longest. Empty if not known.
pub(crate) fn around_text(before: Option<u64>, after: Option<u64>) -> String {
    let Some((before, after)) = before.zip(after) else { return String::new() };
    format!(
        "; of the game's card memory Windows had moved out {} MB before the longest, {} MB after it",
        before >> 20,
        after >> 20
    )
}

/// For the usual line of the card's memory. Empty if not known.
pub(crate) fn status_line() -> String {
    let Some((there, moved)) = THERE.load(Relaxed).checked_sub(1).zip(last()) else { return String::new() };
    format!(
        "; by Windows' own count: {} MB really on the card (page tables too), {} MB moved out to RAM (at most {} MB, \
         {} changes of {} MB or more)",
        there >> 20,
        moved >> 20,
        MOST.load(Relaxed) >> 20,
        CHANGES.load(Relaxed),
        STEP >> 20
    )
}

/// What has been told of the changes.
#[derive(Default)]
struct Told {
    /// What the last change that counted left moved out.
    last: u64,
    changes: u32,
}

impl Told {
    /// Whether `moved` is a change that counts, and what was moved out before.
    fn change(&mut self, moved: u64) -> Option<u64> {
        if moved.abs_diff(self.last) < STEP {
            return None;
        }
        self.changes = self.changes.saturating_add(1);
        Some(std::mem::replace(&mut self.last, moved))
    }
}

fn change_line(before: u64, moved: u64, there: u64, asked_us: u64, changes: u32) -> String {
    let mut out = format!(
        "card memory: Windows moved {} MB of the game's {}: {} MB are out now, {} MB before; {} MB really on the card",
        moved.abs_diff(before) >> 20,
        if moved > before { "out to RAM" } else { "back (or it was let go)" },
        moved >> 20,
        before >> 20,
        there >> 20
    );
    if asked_us >= STOOD_US {
        out += &format!("; the question itself stood for {:.0} ms", asked_us as f64 / 1e3);
    }
    if changes >= MOST_LINES {
        out += "; no more such lines, the usual one of the card's memory counts on";
    }
    out
}

/// The stand that is to be told with the answer to a question asked at `asked_us`, taken.
fn due(stand: &mut Option<Stand>, asked_us: u64) -> Option<Stand> {
    stand.take_if(|s| s.over_us <= asked_us)
}

fn stand_line(stand: Stand, moved: u64, there: u64) -> String {
    let before = stand.before.map_or("not known".into(), |b| format!("{} MB", b >> 20));
    format!(
        "card memory: after the Present that stood for {:.1} ms Windows has {} MB of the game's moved out (before it: \
         {before}); {} MB really on the card",
        stand.took_us as f64 / 1e3,
        moved >> 20,
        there >> 20
    )
}

/// Never ends while Windows answers; the process ends it.
fn watch() {
    let Some(ask) = question() else {
        tracing::info!("card memory: Windows does not tell what it moves out");
        return;
    };
    let (mut told, mut card, mut refused) = (Told::default(), None, 0);
    loop {
        std::thread::sleep(EVERY);
        // SAFETY: a plain query of a live device.
        let Some(luid) = card.or_else(|| crate::host::host_if_initialized().map(|h| unsafe { h.device.GetAdapterLuid() }))
        else {
            continue;
        };
        card = Some(luid);
        let asked = crate::host::now_us();
        let answer = answer(ask, luid);
        let took = crate::host::now_us().saturating_sub(asked);
        let (there, moved) = match answer {
            Ok(figures) => figures,
            Err(status) => {
                refused += 1;
                if refused >= REFUSED {
                    MOVED.store(0, Relaxed);
                    tracing::info!(
                        status = format_args!("{status:#010x}"),
                        "card memory: Windows does not tell what it moves out"
                    );
                    return;
                }
                continue;
            }
        };
        refused = 0;
        THERE.store(there.saturating_add(1), Relaxed);
        MOST.fetch_max(moved, Relaxed);
        MOVED.store(moved.saturating_add(1), Relaxed);
        if let Some(before) = told.change(moved) {
            CHANGES.store(told.changes, Relaxed);
            if told.changes <= MOST_LINES {
                tracing::info!("{}", change_line(before, moved, there, took, told.changes));
            }
        }
        let stand = due(&mut STAND.lock().unwrap_or_else(|e| e.into_inner()), asked);
        if let Some(stand) = stand {
            tracing::info!("{}", stand_line(stand, moved, there));
        }
    }
}

type Question = unsafe extern "system" fn(*mut D3DKMT_QUERYSTATISTICS) -> i32;

/// Looked for by name: where it is missing the game still starts.
fn question() -> Option<Question> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    // SAFETY: Windows' own library, never let go; its export has the signature above.
    unsafe {
        let gdi = LoadLibraryExW(windows_sys::w!("gdi32.dll"), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if gdi.is_null() {
            return None;
        }
        let found = GetProcAddress(gdi, c"D3DKMTQueryStatistics".as_ptr().cast())?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Question>(found))
    }
}

/// What the game really has on the card, and what of its is moved out, in bytes.
fn answer(ask: Question, card: LUID) -> Result<(u64, u64), i32> {
    let mut q = D3DKMT_QUERYSTATISTICS {
        Type: D3DKMT_QUERYSTATISTICS_PROCESS_SEGMENT_GROUP,
        AdapterLuid: card,
        // SAFETY: the pseudo-handle of this process.
        hProcess: unsafe { windows::Win32::System::Threading::GetCurrentProcess() },
        ..Default::default()
    };
    q.Anonymous.QueryProcessSegmentGroup = D3DKMT_MEMORY_SEGMENT_GROUP_LOCAL;
    // SAFETY: a question about this process, answered in `q`; the answer read is the one of the
    // kind asked for, and all its fields are numbers.
    unsafe {
        let status = ask(&raw mut q);
        if status < 0 {
            return Err(status);
        }
        let told = q.QueryResult.ProcessSegmentGroupInformation;
        Ok((told.Usage, told.Demoted.iter().fold(0u64, |sum, &b| sum.saturating_add(b))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    #[test]
    fn a_change_counts_from_16_mb_on_against_the_last_that_counted() {
        let mut told = Told::default();
        assert_eq!(told.change(0), None);
        assert_eq!(told.change(15 * MB), None);
        // Small steps add up.
        assert_eq!(told.change(16 * MB), Some(0));
        assert_eq!(told.change(31 * MB), None);
        assert_eq!(told.change(500 * MB), Some(16 * MB));
        assert_eq!(told.change(0), Some(500 * MB));
        assert_eq!(told.changes, 3);
    }

    #[test]
    fn the_lines_name_the_direction_and_both_figures() {
        let out = change_line(16 * MB, 144 * MB, 7_000 * MB, 90, 1);
        assert_eq!(
            out,
            "card memory: Windows moved 128 MB of the game's out to RAM: 144 MB are out now, 16 MB before; 7000 MB \
             really on the card"
        );
        let back = change_line(144 * MB, 0, 7_000 * MB, 1_300_000, MOST_LINES);
        assert!(back.contains("144 MB of the game's back (or it was let go): 0 MB are out now, 144 MB before"), "{back}");
        assert!(back.contains("the question itself stood for 1300 ms"), "{back}");
        assert!(back.ends_with("the usual one of the card's memory counts on"), "{back}");
    }

    #[test]
    fn a_stand_waits_for_a_question_asked_after_it() {
        let stand = Stand { over_us: 1_000, took_us: 474_400, before: Some(64 * MB) };
        let mut slot = Some(stand);
        assert!(due(&mut slot, 999).is_none(), "asked while it stood");
        let taken = due(&mut slot, 1_000).unwrap();
        assert!(slot.is_none(), "told once");
        assert_eq!(
            stand_line(taken, 0, 6_000 * MB),
            "card memory: after the Present that stood for 474.4 ms Windows has 0 MB of the game's moved out (before \
             it: 64 MB); 6000 MB really on the card"
        );
        assert!(stand_line(Stand { before: None, ..stand }, 0, 0).contains("(before it: not known)"));
    }

    #[test]
    fn nothing_is_said_where_nothing_is_known() {
        assert_eq!(before_text(None), "");
        assert_eq!(around_text(None, Some(1)), "");
        assert_eq!(around_text(Some(1), None), "");
        assert!(around_text(Some(32 * MB), Some(0)).ends_with("moved out 32 MB before the longest, 0 MB after it"));
        assert!(before_text(Some(32 * MB)).contains("Windows had 32 MB of the game's card memory moved out"));
    }

    /// Windows knows the question: a process without a card is refused, not misread.
    #[test]
    fn windows_answers_or_refuses() {
        let Some(ask) = question() else { return };
        match answer(ask, LUID::default()) {
            Ok((there, moved)) => assert!(there < 1 << 50 && moved < 1 << 50, "{there} {moved}"),
            Err(status) => assert!(status < 0),
        }
    }
}
