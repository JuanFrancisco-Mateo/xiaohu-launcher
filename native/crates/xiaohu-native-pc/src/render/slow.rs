//! What held a long frame up (`docs/PC_RENDER.md`, "Long frames").
//!
//! A player feels the few long frames, not the many usual ones. Whatever of ours may hold one up notes how long it did, each kind in a sum of its own
//! ([`On`]). When the window shows a frame that took much longer than those before it, the log says how much of each kind there was since the last.
//! Together that can be more than the frame took, for many threads work on one; and what the engine itself was slow with is not in it: a long frame
//! with next to nothing noted is the engine's (or Windows').
use std::fmt::Write as _;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// What can hold a frame up.
#[derive(Clone, Copy)]
pub(crate) enum On {
    /// A draw waits for its graphics program.
    Programs,
    /// Work the engine does only once waits for a texture of the files.
    Textures,
    /// A texture of the files gets its memory on the card.
    Making,
    /// Memory is shown to the card.
    Mapping,
    /// Heaps that had not been made ahead. (Part of [`On::Mapping`].)
    Heaps,
    /// The engine's buffers are followed.
    Buffers,
    /// A context gets a page for the frame's data.
    Pages,
    /// Lists go to the card.
    Lists,
    /// A thread of the engine's sleeps until the card is so far.
    Card,
    /// The picture goes to the window.
    Screen,
    /// The engine gets memory from Windows, or gives it back.
    Memory,
    /// The driver takes its time with a draw or a dispatch (known only while its calls are timed).
    Driver,
    /// The driver compiles a pipeline that is not on disk. (A draw that waits for it is in [`On::Programs`] too.)
    Compiled,
    /// A pipeline from disk whose thread stood still most of the time: at the lock of Windows' file ([`super::driver`]).
    Stood,
    /// The renderer's many lines for the log are put together.
    Report,
    /// Somebody else has the books of the files' textures ([`super::files`]).
    Books,
    /// A target, depth or compute texture gets its memory on the card ([`super::textures`]).
    Targets,
}

/// How many kinds there are.
pub(crate) const KINDS: usize = 17;

const NAMES: [&str; KINDS] = [
    "waiting for graphics programs",
    "waiting for textures",
    "making textures",
    "mapping memory",
    "making memory for that",
    "buffers",
    "pages",
    "handing lists over",
    "asleep until the card was so far",
    "handing the picture over",
    "memory from Windows",
    "long calls of the driver",
    "compiling programs",
    "programs from disk that stood still",
    "lines for the log",
    "waiting for the textures' books",
    "making targets",
];
/// How many of the longest are told of at a time.
const TOLD: usize = 4;
/// Less than this of anything is not worth a word.
const LITTLE: Duration = Duration::from_micros(300);

/// How long (nanoseconds), and how often, of each kind since the start.
static SPENT: [[AtomicU64; 2]; NAMES.len()] = [const { [const { AtomicU64::new(0) }; 2] }; NAMES.len()];

/// The longest of each kind (nanoseconds) since the last frame.
static LONGEST: [AtomicU64; NAMES.len()] = [const { AtomicU64::new(0) }; NAMES.len()];
/// The longest one thread had the books of the files' textures since the last frame, as far as others stood for them: microseconds, how much of that it ran
/// (of a hundred, or [`UNTOLD`]), and the line of `files.rs` where it took them. (One number, so that the three belong together.)
static BOOKS_WITH: AtomicU64 = AtomicU64::new(0);
/// Nobody looked how much it ran.
const UNTOLD: u8 = 255;

/// Somebody had the books so long. `ran`: of a hundred.
pub(super) fn books_were_with(line: u32, time: Duration, ran: Option<u8>) {
    let line = u64::from(line.min(u32::from(u16::MAX)));
    BOOKS_WITH.fetch_max(((time.as_micros() as u64) << 24) | (u64::from(ran.unwrap_or(UNTOLD)) << 16) | line, Relaxed);
}

/// The same in words, if it is worth any.
fn says_with(all: u64) -> Option<String> {
    let (micros, ran, line) = (all >> 24, (all >> 16) as u8, all as u16);
    let ran = if ran == UNTOLD { String::new() } else { format!(", at work for {ran} % of it") };
    (micros >= 1000).then(|| format!("the books were with files.rs:{line} for {:.1} ms{ran}", micros as f64 / 1000.0))
}

/// A frame of the world that takes longer than this has a line of its own.
const FELT: Duration = Duration::from_millis(50);

/// Extra log-only timings shown on `long frame` when `XIAOHU_NATIVE_PC_LONG_FRAME_MORE=1` (off by default).
#[derive(Clone, Copy)]
pub(super) enum Extra {
    /// `CreateHeap` for file textures (`files_card`).
    TexHeap,
    /// Waiting for the window's lock in `Screen::show`.
    ScreenLock,
    /// Draining the window's queue (`Air::settle`: screenshots, resize, Streamline retire).
    ScreenSettle,
    /// Mapping and copying a screenshot readback buffer.
    ShotMap,
    /// Creating a frame generator feature (`screen_generated::Feature::new`).
    Generator,
}

const EXTRA_NAMES: [&str; 5] = [
    "creating texture heaps",
    "waiting for the screen",
    "draining the screen's queue",
    "reading a screenshot back",
    "making a frame generator",
];

static EXTRA_SPENT: [[AtomicU64; 2]; EXTRA_NAMES.len()] = [const { [const { AtomicU64::new(0) }; 2] }; EXTRA_NAMES.len()];
static EXTRA_LONGEST: [AtomicU64; EXTRA_NAMES.len()] = [const { AtomicU64::new(0) }; EXTRA_NAMES.len()];

/// `XIAOHU_NATIVE_PC_LONG_FRAME_MORE=1` (off by default): log extra hitch phases, per-kind sums, in-flight ticks, tick sleeps, and GPU list peaks on `long frame`.
pub(super) fn more() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_PC_LONG_FRAME_MORE"))
}

/// `XIAOHU_NATIVE_PC_LONG_FRAME_ALL=1` (off by default): also a frame that only sticks out ([`sticks_out`]) has a line. The slowest of 100 are nearly all of
/// that kind: 5 to 15 ms over their neighbours, too short for [`FELT`], and half of them too many for [`TOLD`].
fn all() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on("XIAOHU_NATIVE_PC_LONG_FRAME_ALL");
        if on {
            tracing::info!("PC renderer: each frame that sticks out has a line of its own, {ALL_MOST} at the most (XIAOHU_NATIVE_PC_LONG_FRAME_ALL=1)");
        }
        on
    })
}

/// So many lines more than usual a run may have for [`all`].
const ALL_MOST: u64 = 3000;

/// Whether a frame took a quarter longer than usual, and 4 ms at the least. (Nobody knows, if nobody knows what is usual.)
pub(super) fn sticks_out(took: Duration, usual: Duration) -> bool {
    !usual.is_zero() && took > (usual * 5 / 4).max(usual + Duration::from_millis(4))
}

/// Threshold below which untimed D3D12 hang-peak calls (`Close`, `Reset`, `CreateHeap`) do zero atomic writes.
const HANG_CALL_MIN_US: u64 = 500;
/// Per-frame peaks (max us, sum us, count) for untimed driver calls, drained every frame and logged only on >=100 ms hangs:
/// 0 = `list.Close()`, 1 = `allocator/list.Reset()`, 2 = `CreateHeap` (file textures).
static HANG_CALLS: [[AtomicU64; 3]; 3] = [const { [const { AtomicU64::new(0) }; 3] }; 3];
const HANG_CALL_NAMES: [&str; 3] = ["list.Close", "list.Reset", "CreateHeap"];

#[inline]
fn record_hang_call(kind: usize, time: Duration) {
    let us = time.as_micros() as u64;
    if us < HANG_CALL_MIN_US {
        return;
    }
    let [max, sum, count] = &HANG_CALLS[kind];
    max.fetch_max(us, Relaxed);
    sum.fetch_add(us, Relaxed);
    count.fetch_add(1, Relaxed);
}

/// Records a slow `ID3D12GraphicsCommandList::Close()` call for >100 ms hang diagnostics.
#[inline]
pub(crate) fn hang_close(time: Duration) {
    record_hang_call(0, time);
}

/// Records a slow `Reset()` call on a command allocator/list for >100 ms hang diagnostics.
#[inline]
pub(crate) fn hang_reset(time: Duration) {
    record_hang_call(1, time);
}

/// Drains per-frame untimed-call peaks. Formats a summary only when `emit` is true (frames >= 100 ms).
pub(super) fn take_hang_calls(emit: bool) -> Option<String> {
    let mut parts = Vec::new();
    for (slot, name) in HANG_CALLS.iter().zip(HANG_CALL_NAMES) {
        if slot[2].load(Relaxed) == 0 {
            continue;
        }
        let max = slot[0].swap(0, Relaxed);
        let sum = slot[1].swap(0, Relaxed);
        let count = slot[2].swap(0, Relaxed);
        if emit && count > 0 {
            parts.push(format!("{name} {:.1}/{:.1} ms ({count})", max as f64 / 1000.0, sum as f64 / 1000.0));
        }
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// Records an extra log-only timing when [`more`] is enabled.
pub(super) fn extra(kind: Extra, time: Duration) {
    if matches!(kind, Extra::TexHeap) {
        record_hang_call(2, time);
    }
    if !more() {
        return;
    }
    EXTRA_LONGEST[kind as usize].fetch_max(time.as_nanos() as u64, Relaxed);
    let [all, times] = &EXTRA_SPENT[kind as usize];
    all.fetch_add(time.as_nanos() as u64, Relaxed);
    times.fetch_add(1, Relaxed);
}

/// A frame may have been held up for so long.
pub(crate) fn spent(on: On, time: Duration) {
    LONGEST[on as usize].fetch_max(time.as_nanos() as u64, Relaxed);
    let [all, times] = &SPENT[on as usize];
    all.fetch_add(time.as_nanos() as u64, Relaxed);
    times.fetch_add(1, Relaxed);
}

/// How long since the start, of each kind (nanoseconds, all threads together).
pub(super) fn sums() -> [u64; KINDS] {
    SPENT.each_ref().map(|[all, _]| all.load(Relaxed))
}

/// Whether the calls into the driver are timed.
static TIMED: AtomicBool = AtomicBool::new(false);
/// A call of the driver's that takes this long is one to tell of. (Usually it is a microsecond.)
const HELD: Duration = Duration::from_millis(1);
/// So many are told of one by one.
const MOST: u64 = 500;

/// From now on the calls into the driver are timed.
pub(super) fn time_calls() {
    TIMED.store(true, Relaxed);
}

/// A call into the driver begins: when, if anybody wants to know.
#[inline]
pub(super) fn begins() -> Option<Instant> {
    TIMED.load(Relaxed).then(Instant::now)
}

/// It is over. `says`: what it was, if it took long.
#[inline]
pub(super) fn is_over(began: Option<Instant>, says: impl FnOnce() -> String) {
    let Some(took) = began.map(|b| b.elapsed()).filter(|&t| t >= HELD) else { return };
    spent(On::Driver, took);
    if SPENT[On::Driver as usize][1].load(Relaxed) <= MOST {
        tracing::info!("PC renderer: the driver took {:.1} ms {}", ms(took), says());
    }
}

type Sums = [[u64; 2]; NAMES.len()];
type ExtraSums = [[u64; 2]; EXTRA_NAMES.len()];

/// A frame that took long.
struct Long {
    number: u64,
    took: Duration,
    /// When it was over, by the clock the log goes by.
    over: SystemTime,
    of: Sums,
    /// [`BOOKS_WITH`].
    with: u64,
}

/// The long frames of some seconds.
#[derive(Default)]
pub(super) struct Slow {
    before: Sums,
    extra_before: ExtraSums,
    longest: Vec<Long>,
    /// How many lines there were for frames that only stick out.
    stuck_out: u64,
}

/// From when on a frame is one a player feels, when one usually takes `usual`.
pub(super) fn late(usual: Duration) -> Duration {
    (usual * 3 / 2).max(usual + Duration::from_millis(6))
}

/// Whether one that took so long is (nobody knows, if nobody knows what is usual: nought).
fn is_long(took: Duration, usual: Duration) -> bool {
    !usual.is_zero() && took > late(usual)
}

impl Slow {
    /// A frame is over. If a player felt it: what it went to, in a line.
    pub(super) fn frame(&mut self, number: u64, took: Duration, usual: Duration) -> Option<String> {
        let longest = LONGEST.each_ref().map(|n| Duration::from_nanos(n.swap(0, Relaxed)));
        let now = SPENT.each_ref().map(|s| s.each_ref().map(|n| n.load(Relaxed)));
        let mut of = now;
        for (new, old) in of.iter_mut().flatten().zip(self.before.iter().flatten()) {
            *new -= old;
        }
        self.before = now;
        let with = BOOKS_WITH.swap(0, Relaxed);
        let more = more();
        let (extra_longest, extra_of) = if more {
            let el = EXTRA_LONGEST.each_ref().map(|n| Duration::from_nanos(n.swap(0, Relaxed)));
            let en = EXTRA_SPENT.each_ref().map(|s| s.each_ref().map(|n| n.load(Relaxed)));
            let mut eo = en;
            for (new, old) in eo.iter_mut().flatten().zip(self.extra_before.iter().flatten()) {
                *new -= old;
            }
            self.extra_before = en;
            (el, eo)
        } else {
            ([Duration::ZERO; EXTRA_NAMES.len()], [[0; 2]; EXTRA_NAMES.len()])
        };
        // (Whoever does not ask for it has what there always was.)
        let small = took <= FELT && all() && self.stuck_out < ALL_MOST && sticks_out(took, usual);
        self.stuck_out += u64::from(small);
        let line = || {
            let mut line = went_to(number, took, usual, &longest, &of, &extra_longest, &extra_of, more);
            if let Some(with) = says_with(with) {
                let at = line.rfind(" unexplained").unwrap_or(line.len());
                line.insert_str(at, &format!(" {with},"));
            }
            line
        };
        if !is_long(took, usual) {
            return small.then(line);
        }
        let at = self.longest.partition_point(|l| l.took >= took);
        if at < TOLD {
            self.longest.insert(at, Long { number, took, over: SystemTime::now(), of, with });
            self.longest.truncate(TOLD);
        }
        (took > FELT || small).then(line)
    }

    /// The longest since the last call, one a line.
    pub(super) fn told(&mut self) -> Vec<String> {
        std::mem::take(&mut self.longest).iter().map(Long::to_string).collect()
    }
}

/// What a long frame's time went to: of each kind the longest one, for those side by side do not add up, and how many there were. What is left when
/// the usual time and the longest of all are taken away is the engine's own, the card's or Windows'.
#[allow(clippy::too_many_arguments)]
fn went_to(
    number: u64,
    took: Duration,
    usual: Duration,
    longest: &[Duration; NAMES.len()],
    of: &Sums,
    extra_longest: &[Duration; EXTRA_NAMES.len()],
    extra_of: &ExtraSums,
    more: bool,
) -> String {
    let mut held: Vec<(Duration, Duration, u64, &str)> = longest
        .iter()
        .zip(of)
        .zip(NAMES)
        .map(|((&time, &[sum, n]), name)| (time, Duration::from_nanos(sum), n, name))
        .filter(|h| h.0 >= LITTLE || (more && h.2 > 1 && h.1 >= LITTLE))
        .collect();
    if more {
        held.extend(
            extra_longest
                .iter()
                .zip(extra_of)
                .zip(EXTRA_NAMES)
                .map(|((&time, &[sum, n]), name)| (time, Duration::from_nanos(sum), n, name))
                .filter(|h| h.0 >= LITTLE || (h.2 > 1 && h.1 >= LITTLE)),
        );
    }
    held.sort_by_key(|h| std::cmp::Reverse(h.0));
    let left = took.saturating_sub(usual).saturating_sub(held.first().map_or(Duration::ZERO, |h| h.0));
    let mut line = format!("long frame {number}: {:.1} ms, usual {:.1}; the longest of each kind:", ms(took), ms(usual));
    for (time, sum, n, name) in &held {
        if more && *n > 1 && *sum > *time {
            let _ = write!(line, " {name} {:.1}/{:.1} ms ({n}),", ms(*time), ms(*sum));
        } else {
            let _ = write!(line, " {name} {:.1} ms ({n}),", ms(*time));
        }
    }
    let _ = write!(line, " unexplained {:.1} ms", ms(left));
    line
}

impl std::fmt::Display for Long {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let day = self.over.duration_since(UNIX_EPOCH).unwrap_or_default().as_micros() % 86_400_000_000;
        let (s, us) = (day / 1_000_000, day % 1_000_000);
        write!(f, "frame {} took {:.1} ms and was over at {:02}:{:02}:{:02}.{us:06}", self.number, ms(self.took), s / 3600, s / 60 % 60, s % 60)?;
        let mut held: Vec<_> = self.of.iter().zip(NAMES).map(|(&[ns, n], name)| (Duration::from_nanos(ns), n, name)).filter(|h| h.0 >= LITTLE).collect();
        held.sort_by_key(|h| std::cmp::Reverse(h.0));
        if held.is_empty() {
            return f.write_str("; nothing of ours held it up");
        }
        let mut all = String::new();
        for (time, n, name) in held {
            let _ = write!(all, ", {name} {:.1} ms ({n})", ms(time));
        }
        write!(f, "; meanwhile, all threads together: {}", &all[2..])?;
        says_with(self.with).map_or(Ok(()), |with| write!(f, "; {with}"))
    }
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_call_into_the_driver_is_told_of_once_somebody_asks() {
        let sum = || SPENT[On::Driver as usize].each_ref().map(|n| n.load(Relaxed));
        // How long, and how often.
        let after = |took: Duration| {
            let (before, began) = (sum(), begins());
            std::thread::sleep(took);
            is_over(began, || "for a test".to_owned());
            let now = sum();
            (began.is_some(), [now[0] - before[0], now[1] - before[1]])
        };
        // (Nobody else in here asks for it.)
        assert_eq!(after(2 * HELD), (false, [0, 0]));
        time_calls();
        let (timed, [time, times]) = after(2 * HELD);
        assert!(timed && times >= 1 && time >= 2 * HELD.as_nanos() as u64);
    }

    #[test]
    fn a_long_frame_is_told_of_with_what_held_it_up() {
        let ms = Duration::from_millis;
        // (The sums are everybody's: other tests may add to them, so only what is told of the kinds used here is looked at.)
        let mut slow = Slow::default();
        slow.frame(1, ms(500), Duration::ZERO);
        assert!(slow.told().is_empty(), "nobody knows yet what is usual");
        spent(On::Programs, ms(7));
        slow.frame(2, ms(17), ms(16));
        assert!(slow.told().is_empty(), "a usual frame");
        // What was spent in the usual one is not the next one's.
        spent(On::Programs, ms(20));
        spent(On::Programs, ms(5));
        spent(On::Pages, Duration::from_micros(40));
        slow.frame(3, ms(48), ms(16));
        slow.frame(4, ms(70), ms(16));
        // One that is felt has a line at once, with the longest of each kind and not the sum. (Others' tests may add to what is unexplained here.)
        spent(On::Compiled, ms(300));
        spent(On::Compiled, ms(290));
        let line = slow.frame(5, ms(340), ms(16)).expect("a line");
        assert!(line.starts_with("long frame 5: 340.0 ms, usual 16.0; the longest of each kind: compiling programs 300.0 ms (2),"), "{line}");
        assert!(line.ends_with(" unexplained 24.0 ms"), "{line}");
        assert!(slow.frame(6, ms(45), ms(16)).is_none(), "long, but not felt");
        slow.longest.retain(|l| l.number < 5);
        let told = slow.told();
        assert_eq!(told.len(), 2);
        assert!(told[0].starts_with("frame 4 took 70.0 ms and was over at "), "the longest comes first: {}", told[0]);
        assert!(!told[0].contains("graphics programs"), "{}", told[0]);
        assert!(told[1].contains("frame 3 took 48.0 ms") && told[1].contains("waiting for graphics programs 25.0 ms (2)"), "{}", told[1]);
        assert!(!told[1].contains("pages"), "too little for a word: {}", told[1]);
        assert!(slow.told().is_empty());
        // Only the longest few.
        (0..9).for_each(|i| drop(slow.frame(10 + i, ms(40 + i), ms(16))));
        let told = slow.told();
        assert_eq!(told.len(), TOLD);
        assert!(told[0].starts_with("frame 18 ") && told[TOLD - 1].starts_with("frame 15 "));
    }

    #[test]
    fn who_had_the_books_is_said_in_words() {
        let all = |line: u64, micros: u64, ran: u8| micros << 24 | u64::from(ran) << 16 | line;
        assert_eq!(says_with(0), None);
        assert_eq!(says_with(all(2077, 999, 10)), None, "too little for a word");
        assert_eq!(says_with(all(2077, 78_100, UNTOLD)).as_deref(), Some("the books were with files.rs:2077 for 78.1 ms"));
        assert_eq!(says_with(all(1538, 31_200, 3)).as_deref(), Some("the books were with files.rs:1538 for 31.2 ms, at work for 3 % of it"));
        // The longest stays, whatever else there is of it.
        assert!(all(1, 2_000, 0) > all(u64::from(u16::MAX), 1_999, UNTOLD));
    }

    #[test]
    fn a_frame_is_long_when_one_feels_it() {
        let ms = Duration::from_millis;
        assert!(!is_long(ms(30), ms(24)) && is_long(ms(40), ms(24)));
        // At many frames a second half as much again is still little.
        assert!(!is_long(ms(10), ms(5)) && is_long(ms(12), ms(5)));
        assert!(!is_long(ms(900), Duration::ZERO));
    }

    #[test]
    fn a_frame_that_only_sticks_out_has_no_line_unless_somebody_asks() {
        let ms = Duration::from_millis;
        assert!(!sticks_out(ms(25), ms(20)) && sticks_out(ms(26), ms(20)));
        // At many frames a second a quarter more is nothing.
        assert!(!sticks_out(ms(9), ms(5)) && sticks_out(ms(10), ms(5)));
        assert!(!sticks_out(ms(900), Duration::ZERO));
        if std::env::var_os("XIAOHU_NATIVE_PC_LONG_FRAME_ALL").is_none() {
            assert!(!all());
            let mut slow = Slow::default();
            assert!(slow.frame(1, ms(27), ms(20)).is_none() && slow.frame(2, ms(45), ms(20)).is_none());
            assert_eq!(slow.stuck_out, 0);
        }
    }

    #[test]
    fn long_frame_more_is_off_by_default_and_shows_sums_and_extra_kinds() {
        let ms = Duration::from_millis;
        if std::env::var_os("XIAOHU_NATIVE_PC_LONG_FRAME_MORE").is_none() {
            assert!(!more());
        }
        let mut longest = [Duration::ZERO; NAMES.len()];
        let mut of = [[0u64; 2]; NAMES.len()];
        longest[On::Programs as usize] = ms(20);
        of[On::Programs as usize] = [ms(120).as_nanos() as u64, 8];
        let mut extra_longest = [Duration::ZERO; EXTRA_NAMES.len()];
        let mut extra_of = [[0u64; 2]; EXTRA_NAMES.len()];
        extra_longest[Extra::TexHeap as usize] = ms(95);
        extra_of[Extra::TexHeap as usize] = [ms(95).as_nanos() as u64, 1];
        let stock = went_to(9, ms(140), ms(15), &longest, &of, &extra_longest, &extra_of, false);
        assert!(stock.contains("waiting for graphics programs 20.0 ms (8),") && !stock.contains("creating texture heaps"), "{stock}");
        let detailed = went_to(9, ms(140), ms(15), &longest, &of, &extra_longest, &extra_of, true);
        assert!(detailed.contains("creating texture heaps 95.0 ms (1),") && detailed.contains("waiting for graphics programs 20.0/120.0 ms (8),"), "{detailed}");
    }

    #[test]
    fn making_targets_is_timed_in_long_frames() {
        let ms = Duration::from_millis;
        let before = sums()[On::Targets as usize];
        spent(On::Targets, ms(45));
        assert!(sums()[On::Targets as usize] >= before + ms(45).as_nanos() as u64);
        let mut longest = [Duration::ZERO; NAMES.len()];
        let mut of = [[0u64; 2]; NAMES.len()];
        longest[On::Targets as usize] = ms(45);
        of[On::Targets as usize] = [ms(45).as_nanos() as u64, 20];
        let line = went_to(7, ms(70), ms(18), &longest, &of, &[Duration::ZERO; EXTRA_NAMES.len()], &[[0; 2]; EXTRA_NAMES.len()], false);
        assert!(line.contains("making targets 45.0 ms (20),"), "{line}");
    }

    #[test]
    fn hang_calls_ignore_fast_calls_and_emit_only_when_requested() {
        let _ = take_hang_calls(false);
        hang_close(Duration::from_micros(200));
        hang_reset(Duration::from_micros(100));
        assert_eq!(take_hang_calls(true), None, "sub-500us calls leave no trace");

        hang_close(Duration::from_millis(12));
        hang_close(Duration::from_millis(3));
        hang_reset(Duration::from_millis(5));
        // Normal frame (<100 ms): drains cleanly without allocating/emitting.
        assert_eq!(take_hang_calls(false), None);
        assert_eq!(take_hang_calls(true), None, "drained on previous frame");

        hang_close(Duration::from_millis(45));
        extra(Extra::TexHeap, Duration::from_millis(20));
        let line = take_hang_calls(true).expect("hang calls summary");
        assert!(line.contains("list.Close 45.0/45.0 ms (1)"), "{line}");
        assert!(line.contains("CreateHeap 20.0/20.0 ms (1)"), "{line}");
    }
}
