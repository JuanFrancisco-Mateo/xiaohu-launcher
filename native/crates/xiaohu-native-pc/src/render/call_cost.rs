//! What the driver's calls cost the processor on this PC, kind by kind (`XIAOHU_NATIVE_PC_CALL_COST=1`; off by itself; `docs/PC_RENDER.md`, "What the
//! driver's calls cost").
//!
//! We have no Radeon. What AMD's driver takes for a pipeline, a root signature, a block of words, an address, a table or a draw of ours is known to nobody
//! here, and no log of a player says it: the card's time is in the records, the processor's time inside the driver is not. With the switch the recorder
//! reads the processor's counter before and behind each such call, and every thirty seconds the log has one line: how many calls of each kind a frame had,
//! what they took together and what one took. The same line from an NVIDIA card beside it says what is AMD's.
//!
//! It also counts the draws and dispatches whose root signature has more than thirteen words: AMD's guide asks for fewer ("Try to stay below 13 DWORDs"),
//! because what is behind them the driver copies to memory of the card's for every draw that changes any of it. (By the pack that is every draw with a
//! mesh program, 53 words on average; what the copy costs is what the line is to show.)
//!
//! Off, each place asks one flag. On, a call takes some twenty nanoseconds more; the clock's own part of that is measured at the start and taken off. Each
//! thread counts for itself and hands its numbers in now and then, so that no two write one line of the processor's cache. Where a second thread makes the
//! calls (`scribe.rs`) what is timed is the writing down, not the driver: the first line says so.
use std::cell::Cell;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const SWITCH: &str = "XIAOHU_NATIVE_PC_CALL_COST";
/// A line so often.
const EVERY: Duration = Duration::from_secs(30);
/// A thread hands its numbers in after so many calls.
const HANDS_IN: u64 = 2048;
/// The words of a root signature that AMD's guide says a Radeon has registers for.
pub(super) const REGISTERS: u32 = 13;

/// The kinds of calls that are timed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Call {
    Pipeline,
    Signature,
    Words,
    Address,
    Table,
    Buffers,
    Draw,
    DrawCounted,
    Dispatch,
    DispatchCounted,
}
const CALLS: usize = 10;
const NAMES: [&str; CALLS] = [
    "pipelines",
    "root signatures",
    "blocks of words",
    "addresses",
    "tables",
    "vertex and index buffers",
    "draws",
    "draws the card counts",
    "dispatches",
    "dispatches the card counts",
];

/// Calls and the ticks they took.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sum {
    calls: u64,
    ticks: u64,
}

/// Draws or dispatches, those of them with more than [`REGISTERS`] words in their root signature, and the words of all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Wide {
    all: u64,
    wide: u64,
    words: u64,
}

/// Everything counted up to some moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counted {
    sums: [Sum; CALLS],
    /// Draws, dispatches.
    wide: [Wide; 2],
    /// The number of the last frame somebody drew in.
    frame: u64,
}

impl Counted {
    /// What came since `before`.
    fn since(&self, before: &Counted) -> Counted {
        let mut out = *self;
        for (sum, old) in out.sums.iter_mut().zip(&before.sums) {
            (sum.calls, sum.ticks) = (sum.calls.saturating_sub(old.calls), sum.ticks.saturating_sub(old.ticks));
        }
        for (wide, old) in out.wide.iter_mut().zip(&before.wide) {
            (wide.all, wide.wide, wide.words) = (wide.all.saturating_sub(old.all), wide.wide.saturating_sub(old.wide), wide.words.saturating_sub(old.words));
        }
        out.frame = self.frame.saturating_sub(before.frame);
        out
    }
}

/// One thread's numbers that are not handed in yet.
struct Mine {
    sums: [Cell<u64>; 2 * CALLS],
    wide: [Cell<u64>; 6],
    frame: Cell<u64>,
    calls: Cell<u64>,
}

thread_local! {
    static MINE: Mine = const {
        Mine { sums: [const { Cell::new(0) }; 2 * CALLS], wide: [const { Cell::new(0) }; 6], frame: Cell::new(0), calls: Cell::new(0) }
    };
}

static SUMS: [AtomicU64; 2 * CALLS] = [const { AtomicU64::new(0) }; 2 * CALLS];
static WIDE: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
static FRAME: AtomicU64 = AtomicU64::new(0);

/// When the last line was written, the counter then, and what was counted by then.
struct Last {
    at: Instant,
    ticks: u64,
    counted: Counted,
}
static LAST: Mutex<Option<Last>> = Mutex::new(None);

/// The ticks a timed call takes with nothing in it; `None`: the switch is off.
static CLOCK: OnceLock<Option<u64>> = OnceLock::new();

#[cfg(test)]
thread_local! {
    /// On for this thread of a test, whatever the switch says.
    static TEST_ON: Cell<bool> = const { Cell::new(false) };
}

/// The processor's counter. (It counts at one rate on every core of a processor that can run this game.)
#[cfg(target_arch = "x86_64")]
#[inline]
#[allow(unused_unsafe, reason = "newer compilers take the instruction for safe")]
fn now() -> u64 {
    // SAFETY: an instruction every x86-64 processor has, which reads a counter and nothing else.
    unsafe { core::arch::x86_64::_rdtsc() }
}

/// Where there is no such counter: nanoseconds.
#[cfg(not(target_arch = "x86_64"))]
fn now() -> u64 {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    BEGAN.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

/// What two readings of the counter right behind each other differ by: so much of every timed call is the clock's.
fn clock() -> u64 {
    const TIMES: u64 = 4096;
    let mut sum = 0;
    for _ in 0..TIMES {
        let began = std::hint::black_box(now() | 1);
        sum += now().wrapping_sub(began);
    }
    sum / TIMES
}

fn begun() -> Option<u64> {
    *CLOCK.get_or_init(|| {
        if !xiaohu_native_core::switch::on(SWITCH) {
            return None;
        }
        let clock = clock();
        *LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Last { at: Instant::now(), ticks: now(), counted: Counted::default() });
        let scribe = ["XIAOHU_NATIVE_PC_SCRIBE", "XIAOHU_NATIVE_PC_SCRIBE_LIGHT"].iter().any(|s| xiaohu_native_core::switch::on(s));
        tracing::info!(
            "PC renderer: the driver's calls are timed, a line every {} s ({SWITCH}=1; each call takes the clock {clock} ticks more, which are taken off){}",
            EVERY.as_secs(),
            if scribe { "; with a second thread for the driver's calls (XIAOHU_NATIVE_PC_SCRIBE) the long jobs' times are those of writing a call down, not the driver's" } else { "" }
        );
        Some(clock)
    })
}

/// Whether the calls are timed.
#[inline]
pub(super) fn on() -> bool {
    #[cfg(test)]
    if TEST_ON.get() {
        return true;
    }
    begun().is_some()
}

/// A call begins: the counter, or nought where nothing is timed.
#[inline]
pub(super) fn begins() -> u64 {
    if on() { now() | 1 } else { 0 }
}

/// The call that began at `began` is over.
#[inline]
pub(super) fn ends(call: Call, began: u64) {
    if began == 0 {
        return;
    }
    let took = now().wrapping_sub(began);
    MINE.with(|mine| {
        let (calls, ticks) = (&mine.sums[2 * call as usize], &mine.sums[2 * call as usize + 1]);
        calls.set(calls.get() + 1);
        ticks.set(ticks.get() + took);
        mine.calls.set(mine.calls.get() + 1);
        if mine.calls.get() >= HANDS_IN {
            hand_in(mine);
        }
    });
}

/// A draw (or with `compute` a dispatch) was recorded whose root signature has so many words, in the frame `frame` says.
#[inline]
pub(super) fn drawn(compute: bool, words: u32, frame: impl FnOnce() -> u64) {
    if !on() {
        return;
    }
    MINE.with(|mine| {
        let at = 3 * usize::from(compute);
        let add = |cell: &Cell<u64>, n: u64| cell.set(cell.get() + n);
        add(&mine.wide[at], 1);
        add(&mine.wide[at + 1], u64::from(words > REGISTERS));
        add(&mine.wide[at + 2], u64::from(words));
        mine.frame.set(frame());
    });
}

/// A thread's numbers go to everybody's, and a line is written if it is time.
#[cold]
fn hand_in(mine: &Mine) {
    for (all, cell) in SUMS.iter().zip(&mine.sums).chain(WIDE.iter().zip(&mine.wide)) {
        all.fetch_add(cell.replace(0), Relaxed);
    }
    FRAME.fetch_max(mine.frame.get(), Relaxed);
    mine.calls.set(0);
    // (Whoever finds it taken leaves the line to the one who has it.)
    let Ok(mut last) = LAST.try_lock() else { return };
    let Some(last) = last.as_mut().filter(|last| last.at.elapsed() >= EVERY) else { return };
    let (at, ticks, counted) = (Instant::now(), now(), counted());
    let per_ns = ticks.wrapping_sub(last.ticks) as f64 / (at - last.at).as_nanos().max(1) as f64;
    let clock = CLOCK.get().copied().flatten().unwrap_or(0);
    tracing::info!("PC renderer: {}", says(&counted.since(&last.counted), per_ns, clock));
    (last.at, last.ticks, last.counted) = (at, ticks, counted);
}

fn counted() -> Counted {
    let mut c = Counted { frame: FRAME.load(Relaxed), ..Default::default() };
    for (n, sum) in c.sums.iter_mut().enumerate() {
        (sum.calls, sum.ticks) = (SUMS[2 * n].load(Relaxed), SUMS[2 * n + 1].load(Relaxed));
    }
    for (n, wide) in c.wide.iter_mut().enumerate() {
        (wide.all, wide.wide, wide.words) = (WIDE[3 * n].load(Relaxed), WIDE[3 * n + 1].load(Relaxed), WIDE[3 * n + 2].load(Relaxed));
    }
    c
}

/// The nanoseconds `sum` took without the clock's part: `per_ns` ticks are a nanosecond, `clock` ticks of each call are the clock's.
fn nanoseconds(sum: Sum, per_ns: f64, clock: u64) -> f64 {
    if per_ns <= 0.0 {
        return 0.0;
    }
    sum.ticks.saturating_sub(sum.calls.saturating_mul(clock)) as f64 / per_ns
}

/// The line: what was counted over so many frames (`c.frame`), each kind by what a frame had of it.
fn says(c: &Counted, per_ns: f64, clock: u64) -> String {
    let frames = c.frame.max(1) as f64;
    let all = c.sums.iter().fold(Sum::default(), |a, s| Sum { calls: a.calls + s.calls, ticks: a.ticks + s.ticks });
    let mut text = format!(
        "the driver's calls, for a frame over {} frames ({SWITCH}=1): {:.3} ms in {:.0} calls",
        c.frame,
        nanoseconds(all, per_ns, clock) / frames / 1e6,
        all.calls as f64 / frames
    );
    for (sum, name) in c.sums.iter().zip(NAMES).filter(|(sum, _)| sum.calls != 0) {
        let ns = nanoseconds(*sum, per_ns, clock);
        let _ = write!(text, "; {:.0} {name} {:.3} ms ({:.0} ns each)", sum.calls as f64 / frames, ns / frames / 1e6, ns / sum.calls as f64);
    }
    for (wide, name) in c.wide.iter().zip(["draws", "dispatches"]).filter(|(wide, _)| wide.all != 0) {
        let _ = write!(
            text,
            "; of {:.0} {name} {:.0} with a root signature of more than {REGISTERS} words ({:.1} words on average)",
            wide.all as f64 / frames,
            wide.wide as f64 / frames,
            wide.words as f64 / wide.all as f64
        );
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sums(of: &[(Call, u64, u64)]) -> [Sum; CALLS] {
        let mut sums = [Sum::default(); CALLS];
        for &(call, calls, ticks) in of {
            sums[call as usize] = Sum { calls, ticks };
        }
        sums
    }

    #[test]
    fn the_line_says_each_kind_by_the_frame_and_by_the_call() {
        // Three ticks are a nanosecond, four ticks of a call are the clock's, a hundred frames.
        let c = Counted {
            sums: sums(&[(Call::Pipeline, 150_000, 150_000 * 604), (Call::Table, 400_000, 400_000 * 94), (Call::DrawCounted, 200_000, 200_000 * 304)]),
            wide: [Wide { all: 227_100, wide: 226_800, words: 227_100 * 53 }, Wide { all: 31_000, wide: 20_100, words: 31_000 * 21 }],
            frame: 100,
        };
        assert_eq!(
            says(&c, 3.0, 4),
            "the driver's calls, for a frame over 100 frames (XIAOHU_NATIVE_PC_CALL_COST=1): 0.620 ms in 7500 calls; 1500 pipelines 0.300 ms (200 ns each); \
             4000 tables 0.120 ms (30 ns each); 2000 draws the card counts 0.200 ms (100 ns each); of 2271 draws 2268 with a root signature of more than 13 \
             words (53.0 words on average); of 310 dispatches 201 with a root signature of more than 13 words (21.0 words on average)"
        );
    }

    #[test]
    fn a_kind_without_calls_and_a_time_without_frames_are_left_out() {
        let c = Counted { sums: sums(&[(Call::Words, 10, 10 * 200)]), ..Default::default() };
        let line = says(&c, 1.0, 0);
        assert!(line.ends_with("0.002 ms in 10 calls; 10 blocks of words 0.002 ms (200 ns each)"), "{line}");
        assert!(NAMES.iter().filter(|name| line.contains(*name)).count() == 1 && !line.contains("root signature of"), "{line}");
        // Nothing at all: a line with noughts, no division by nought.
        assert!(says(&Counted::default(), 0.0, 0).ends_with("0.000 ms in 0 calls"));
    }

    #[test]
    fn the_clocks_part_is_taken_off_and_no_time_is_less_than_nought() {
        assert_eq!(nanoseconds(Sum { calls: 10, ticks: 300 }, 2.0, 10), 100.0);
        // (A call that took fewer ticks than the clock was measured to take.)
        assert_eq!(nanoseconds(Sum { calls: 10, ticks: 90 }, 2.0, 10), 0.0);
        assert_eq!(nanoseconds(Sum { calls: u64::MAX, ticks: 90 }, 2.0, 10), 0.0);
    }

    #[test]
    fn what_came_since_the_last_line_is_the_difference() {
        let before = Counted { sums: sums(&[(Call::Draw, 5, 50), (Call::Address, 7, 70)]), wide: [Wide { all: 5, wide: 4, words: 200 }, Wide::default()], frame: 40 };
        let now = Counted { sums: sums(&[(Call::Draw, 8, 90), (Call::Address, 7, 70)]), wide: [Wide { all: 8, wide: 6, words: 300 }, Wide { all: 1, wide: 0, words: 9 }], frame: 70 };
        let since = now.since(&before);
        assert_eq!(since.sums, sums(&[(Call::Draw, 3, 40)]));
        assert_eq!(since.wide, [Wide { all: 3, wide: 2, words: 100 }, Wide { all: 1, wide: 0, words: 9 }]);
        assert_eq!(since.frame, 30);
        // (Numbers that went back, as after a test that began them anew, give nought and no wrap.)
        assert_eq!(before.since(&now).sums, [Sum::default(); CALLS]);
    }

    #[test]
    fn off_nothing_is_read_and_nothing_counted() {
        // (No test sets the switch: the process of the tests has it off.)
        if std::env::var_os(SWITCH).is_some() {
            return;
        }
        assert_eq!(begins(), 0);
        let before = MINE.with(|mine| mine.calls.get());
        ends(Call::Draw, 0);
        drawn(false, 60, || panic!("nobody asks for the frame"));
        assert_eq!(MINE.with(|mine| mine.calls.get()), before);
    }

    #[test]
    fn on_a_thread_counts_for_itself_and_hands_in_after_so_many() {
        TEST_ON.set(true);
        let began = begins();
        assert!(began != 0);
        ends(Call::Table, began);
        MINE.with(|mine| {
            assert_eq!((mine.sums[2 * Call::Table as usize].get(), mine.calls.get()), (1, 1));
        });
        drawn(false, 53, || 7);
        drawn(false, 13, || 8);
        drawn(true, 14, || 9);
        MINE.with(|mine| {
            assert_eq!(mine.wide.each_ref().map(Cell::get), [2, 1, 66, 1, 1, 14]);
            assert_eq!(mine.frame.get(), 9);
        });
        // Up to the number at which it hands in: then its own numbers are nought again, and everybody's have them.
        let before = SUMS[2 * Call::Table as usize].load(Relaxed);
        for _ in 1..HANDS_IN {
            ends(Call::Table, begins());
        }
        MINE.with(|mine| {
            assert_eq!((mine.sums[2 * Call::Table as usize].get(), mine.calls.get()), (0, 0));
            assert_eq!(mine.wide.each_ref().map(Cell::get), [0; 6]);
        });
        assert!(SUMS[2 * Call::Table as usize].load(Relaxed) >= before + HANDS_IN);
        assert!(FRAME.load(Relaxed) >= 9);
        TEST_ON.set(false);
    }

    #[test]
    fn the_counter_goes_on_and_the_clock_takes_little() {
        let (a, b) = (now(), now());
        assert!(b >= a);
        // (A reading takes some tens of ticks; thousands would say the counter is not the processor's.)
        assert!(clock() < 5_000);
    }
}
