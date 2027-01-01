//! What Windows has moved out of the card's memory (`docs/PC_RENDER.md`, "What Windows moved out comes back").
//!
//! For a moment the programs of a PC want more of the card than it has: Windows puts some of it into ordinary memory, where the card reads it over the
//! bus, and leaves it there when there is room again. Its answer to a program that asks how much it has (DXGI's) counts that as if it still lay on the card.
//! The counters Task Manager reads know better: the PC's memory that this process has in use for the card grows by it.
//!
//! Which things went nobody says, but Windows counts what it moved out by how much it counted ([`by_rank`]), and what we make of the card's memory counts by its
//! kind: the log says that when it changes.
use std::sync::{Once, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use windows::Win32::Foundation::LUID;
use windows_sys::Wdk::Graphics::Direct3D::{
    D3DKMT_MEMORY_SEGMENT_GROUP_LOCAL, D3DKMT_QUERYSTATISTICS, D3DKMT_QUERYSTATISTICS_PROCESS_SEGMENT_GROUP,
};
use windows_sys::Win32::System::Performance::*;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use super::card;

/// How often the counters are read.
const EVERY: Duration = Duration::from_secs(3);

/// Less than this is not spoken of: the two answers it is the difference of are not from the same moment.
pub(crate) const WORTH_A_WORD: u64 = 64 << 20;

static BYTES: AtomicU64 = AtomicU64::new(0);
/// Active (above `MINIMUM` rank) card memory Windows confirmed demoted across two consecutive samples ([`by_rank`]).
static DEMOTED_ACTIVE: AtomicU64 = AtomicU64::new(0);

/// Bytes of ours that count as the card's and lie outside, when that was looked at last.
pub(crate) fn bytes() -> u64 {
    BYTES.load(Relaxed)
}

/// Bytes of active (above `MINIMUM` rank) card memory Windows has demoted out of the card, confirmed over two samples.
pub(crate) fn demoted_active() -> u64 {
    DEMOTED_ACTIVE.load(Relaxed)
}

/// The same for the steady form of the guard that makes far textures coarser (`pressure.rs`), which asks Windows by itself: kept apart, so that turning that
/// form on changes nothing for those who go by [`demoted_active`]. (Nought where Windows does not say, and under Wine.)
static DEMOTED_KNOWN: AtomicU64 = AtomicU64::new(0);

pub(super) fn demoted_known() -> u64 {
    DEMOTED_KNOWN.load(Relaxed)
}

/// Active (non-`MINIMUM`) demoted bytes from [`by_rank`], confirmed across two samples (`min(prev, now)`):
/// filters single-sample glitches on rise and drops immediately on recovery.
fn confirm_demoted(ranks: Option<[u64; 5]>, prev: &mut u64) -> u64 {
    let now = ranks.map_or(0, |r| r[1].saturating_add(r[2]).saturating_add(r[3]).saturating_add(r[4]));
    let confirmed = (*prev).min(now);
    *prev = now;
    confirmed
}

/// Looks at it from now on, on a thread of its own: Windows takes its time with its counters. (Wine has none of them.)
pub(super) fn begin(card: LUID) {
    static BEGUN: Once = Once::new();
    BEGUN.call_once(|| {
        if !crate::panels::on_wine() {
            let _ = std::thread::Builder::new().name("pc-strayed".into()).spawn(move || watch(card));
        }
    });
}

/// Whether so much outside is worth a line, when `said` was in the last one.
fn is_news(now: u64, said: u64) -> bool {
    now.abs_diff(said) >= WORTH_A_WORD || now < WORTH_A_WORD && said >= WORTH_A_WORD
}

type QueryStatistics = unsafe extern "system" fn(*mut D3DKMT_QUERYSTATISTICS) -> i32;

/// Looked for by name in `gdi32.dll`: where it is missing the game still starts and runs without it.
fn query_statistics() -> Option<QueryStatistics> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    static ASK: OnceLock<Option<QueryStatistics>> = OnceLock::new();
    *ASK.get_or_init(|| {
        // SAFETY: Windows' own library, never let go; its export has the signature above.
        unsafe {
            let gdi = LoadLibraryExW(windows_sys::w!("gdi32.dll"), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if gdi.is_null() {
                return None;
            }
            let found = GetProcAddress(gdi, c"D3DKMTQueryStatistics".as_ptr().cast())?;
            Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, QueryStatistics>(found))
        }
    })
}

/// Bytes of this process' that Windows moved out of the card's own memory, by how much they counted: least, little, usual, much, most. (`Demoted` in Windows'
/// own answer about a process and a kind of memory, of which Microsoft's header for drivers says no more than its name.)
fn by_rank(card: LUID) -> Option<[u64; 5]> {
    let query = query_statistics()?;
    let mut ask = D3DKMT_QUERYSTATISTICS {
        Type: D3DKMT_QUERYSTATISTICS_PROCESS_SEGMENT_GROUP,
        AdapterLuid: windows_sys::Win32::Foundation::LUID { LowPart: card.LowPart, HighPart: card.HighPart },
        // SAFETY: a number that stands for this process.
        hProcess: unsafe { GetCurrentProcess() },
        ..Default::default()
    };
    ask.Anonymous.QueryProcessSegmentGroup = D3DKMT_MEMORY_SEGMENT_GROUP_LOCAL;
    // SAFETY: a question with room for its answer, which is written into it; the kind of answer is the one asked for.
    unsafe {
        if query(&raw mut ask) == 0 {
            Some(ask.QueryResult.ProcessSegmentGroupInformation.Demoted)
        } else {
            None
        }
    }
}

/// That in words. (What has which rank: `card.rs`, `stays`; `files_card.rs`, `rank`; `stale.rs`.)
fn in_words(ranks: Option<[u64; 5]>) -> String {
    match ranks.map(|all| all.map(|bytes| bytes >> 20)) {
        Some([0, 0, 0, 0, 0]) => "none of the process' card memory is demoted".to_owned(),
        Some([least, little, usual, much, most]) => format!(
            "{least} MiB of what nobody shows, {little} of low-priority memory, {usual} of textures in view, of DLSS and of the driver, {} of buffers, \
             tables, pictures and structures for rays",
            much + most
        ),
        None => "Windows does not say of what".to_owned(),
    }
}

fn watch(luid: LUID) {
    let mut said = 0;
    let (mut counter, mut usual) = (None, None);
    let mut prev_demoted = 0;
    loop {
        std::thread::sleep(EVERY);
        let (headroom, steady) = (super::guard::soft_headroom(), super::pressure::steady());
        let ranks = if headroom || steady {
            let ranks = by_rank(luid);
            let confirmed = confirm_demoted(ranks, &mut prev_demoted);
            if headroom {
                DEMOTED_ACTIVE.store(confirmed, Relaxed);
            }
            if steady {
                DEMOTED_KNOWN.store(confirmed, Relaxed);
            }
            Some(ranks)
        } else {
            None
        };
        // (There is no counter until the card has given this process something.)
        if counter.is_none() {
            counter = Counter::of(luid);
        }
        let before = card::memory();
        let Some((shared, [used, room, beside])) = counter.as_ref().and_then(Counter::read).zip(card::memory()) else { continue };
        // (Rows for textures come and go by some hundred MiB: an answer from the middle of that says nothing.)
        if before.is_none_or(|[_, _, was]| was.abs_diff(beside) >= 16 << 20) {
            continue;
        }
        let now = outside(shared, beside, &mut usual);
        BYTES.store(now, Relaxed);
        super::line::look(now, [used, room]);
        if is_news(now, said) {
            said = now;
            let [unseen, seen] = super::handles::files().map_or([0; 2], |files| files.by_rank()).map(|bytes| bytes >> 20);
            tracing::info!(
                "PC renderer: Windows has {} MiB of the card's memory outside: {}. (Heaps of the files' textures: {unseen} MiB with nothing in view, {seen} with something in view.)",
                now >> 20,
                in_words(ranks.unwrap_or_else(|| by_rank(luid)))
            );
        }
    }
}

/// The counter has `shared`, DXGI `beside`. A little more is always there, for what is none of ours to place: the least there ever was.
fn outside(shared: u64, beside: u64, usual: &mut Option<u64>) -> u64 {
    let more = shared.saturating_sub(beside);
    let least = usual.map_or(more, |u| u.min(more));
    *usual = Some(least);
    more - least
}

/// `\GPU Process Memory(..)\Shared Usage` of this process. Its query is closed with it.
struct Counter {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

impl Counter {
    fn of(card: LUID) -> Option<Counter> {
        let path = format!(
            "\\GPU Process Memory(pid_{}_luid_0x{:08X}_0x{:08X}_phys_0)\\Shared Usage\0",
            std::process::id(),
            card.HighPart,
            card.LowPart
        );
        let path: Vec<u16> = path.encode_utf16().collect();
        let mut it = Counter { query: std::ptr::null_mut(), counter: std::ptr::null_mut() };
        // SAFETY: room for both handles, and a text with an end.
        unsafe {
            if PdhOpenQueryW(std::ptr::null(), 0, &mut it.query) != 0 {
                return None;
            }
            (PdhAddEnglishCounterW(it.query, path.as_ptr(), 0, &mut it.counter) == 0).then_some(())?;
        }
        it.read().map(|_| it)
    }

    fn read(&self) -> Option<u64> {
        let mut value = PDH_FMT_COUNTERVALUE::default();
        // SAFETY: the query's own counter, and room for the value, asked for as a large integer.
        unsafe {
            let good = PdhCollectQueryData(self.query) == 0
                && PdhGetFormattedCounterValue(self.counter, PDH_FMT_LARGE, std::ptr::null_mut(), &mut value) == 0
                && value.CStatus <= 1;
            good.then(|| value.Anonymous.largeValue.max(0) as u64)
        }
    }
}

impl Drop for Counter {
    fn drop(&mut self) {
        if !self.query.is_null() {
            // SAFETY: opened above, and nobody has it any more.
            unsafe { PdhCloseQuery(self.query) };
        }
    }
}

/// Whether the files' textures move into new memory for what Windows took ([`super::files_card`], `fetch_back`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Back {
    /// Off by default: textures nobody shows give way instead (`super::unseen`), and moving gigabytes into new heaps
    /// caused startup false moves on roomy cards, long stalls, and no measured frame-time gain.
    No,
    /// Whenever there is room again: `XIAOHU_NATIVE_FETCH_BACK=always`.
    Always,
    /// Only after the card was really full, and five minutes apart: `XIAOHU_NATIVE_FETCH_BACK=1`.
    Seldom,
}

/// Off by default; `XIAOHU_NATIVE_FETCH_BACK=1` enables it only after the card was really full (and five minutes apart),
/// and `=always` restores the previous always-on behaviour for testing.
pub(super) fn comes_back() -> Back {
    static WANTED: std::sync::OnceLock<Back> = std::sync::OnceLock::new();
    *WANTED.get_or_init(|| {
        let said = std::env::var("XIAOHU_NATIVE_FETCH_BACK").ok();
        of_itself(said.as_deref(), super::line::on(), super::leave::on() || super::limit::mode())
    })
}

/// What keeps clear of the line (`line`) has what lies outside brought back, where nobody says otherwise. But not where they `stay`: with the mode for cards that run
/// full, for the move left more outside than before in the run it was seen in; and where textures leave by our own hand, for it would bring those back.
fn of_itself(said: Option<&str>, line: bool, stay: bool) -> Back {
    if said.is_none() && line && !stay { Back::Seldom } else { wanted(said) }
}

/// What the player's own word says of it (none: [`Back::No`]).
pub(super) fn asked() -> Back {
    wanted(std::env::var("XIAOHU_NATIVE_FETCH_BACK").ok().as_deref())
}

fn wanted(said: Option<&str>) -> Back {
    match said.map(str::trim) {
        Some("1") => Back::Seldom,
        Some(s) if s.eq_ignore_ascii_case("always") => Back::Always,
        _ => Back::No,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn textures_do_not_move_back_unless_asked() {
        let all = [None, Some(""), Some("0"), Some("bad"), Some(" 1 "), Some("always"), Some(" ALWAYS ")];
        assert_eq!(
            all.map(super::wanted),
            [super::Back::No, super::Back::No, super::Back::No, super::Back::No, super::Back::Seldom, super::Back::Always, super::Back::Always]
        );
    }

    use super::super::testgpu::Gpu;
    use super::*;

    #[test]
    fn with_the_mode_for_full_cards_textures_do_not_move_back_unless_asked() {
        assert_eq!([(true, false), (true, true), (false, false), (false, true)].map(|(line, stay)| of_itself(None, line, stay)), [Back::Seldom, Back::No, Back::No, Back::No]);
        // A word of its own goes first, either way.
        assert_eq!([of_itself(Some("1"), true, true), of_itself(Some("always"), false, true), of_itself(Some("0"), true, false)], [Back::Seldom, Back::Always, Back::No]);
    }

    #[test]
    fn what_is_always_there_does_not_count() {
        let mut usual = None;
        let seen = [(1748, 1720), (1717, 1689), (2607, 1745), (1773, 1745)].map(|(shared, beside)| outside(shared, beside, &mut usual));
        assert_eq!(seen, [0, 0, 834, 0]);
    }

    #[test]
    fn a_line_is_for_what_changed() {
        let mib = |n: u64| n << 20;
        assert!(is_news(mib(64), 0) && !is_news(mib(63), 0) && !is_news(mib(100), mib(64)) && is_news(mib(128), mib(64)) && is_news(mib(20), mib(80)) && !is_news(0, mib(20)));
        assert_eq!(in_words(None), "Windows does not say of what");
        assert_eq!(in_words(Some([0; 5])), "none of the process' card memory is demoted");
        assert!(in_words(Some([mib(32), 0, 0, mib(1), mib(2)])).starts_with("32 MiB of what nobody shows, 0 of low-priority"));
        assert!(in_words(Some([0, 0, 0, mib(1), mib(2)])).contains(" 3 of buffers"));
    }

    #[test]
    fn windows_answers_what_it_moved_out() {
        let Some(gpu) = Gpu::get() else { return };
        // SAFETY: a plain question.
        let luid = unsafe { gpu.device.GetAdapterLuid() };
        match by_rank(luid) {
            Some(all) => println!("moved out, by rank: {:?} MiB", all.map(|bytes| bytes >> 20)),
            None => println!("Windows did not answer what it moved out (skipped)"),
        }
    }

    #[test]
    fn windows_knows_what_this_process_has() {
        let Some(gpu) = Gpu::get() else { return };
        // SAFETY: a plain question.
        let luid = unsafe { gpu.device.GetAdapterLuid() };
        let counter = Counter::of(luid).expect("the counter of this process");
        println!("{} MiB of the PC's memory for the card", counter.read().expect("its value") >> 20);
    }

    #[test]
    fn confirm_demoted_ignores_minimum_and_single_sample_glitches() {
        let mib = |n: u64| n << 20;
        let mut prev = 0;
        // Cold `MINIMUM` demotions never count as active eviction.
        assert_eq!(confirm_demoted(Some([mib(500), 0, 0, 0, 0]), &mut prev), 0);
        assert_eq!(confirm_demoted(Some([mib(500), 0, 0, 0, 0]), &mut prev), 0);
        // Single-sample spike does not fire; two consecutive active samples confirm; recovery clears immediately.
        assert_eq!(confirm_demoted(Some([0, 0, mib(384), 0, 0]), &mut prev), 0);
        assert_eq!(confirm_demoted(Some([0, 0, mib(256), 0, 0]), &mut prev), mib(256));
        assert_eq!(confirm_demoted(Some([0, 0, 0, 0, 0]), &mut prev), 0);
        // Missing `D3DKMTQueryStatistics` clears immediately.
        assert_eq!(confirm_demoted(None, &mut prev), 0);
    }
}
