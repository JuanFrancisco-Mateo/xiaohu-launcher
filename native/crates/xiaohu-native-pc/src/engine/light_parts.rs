//! What the lighting's recording job spends its time on, for the log alone (`XIAOHU_NATIVE_PC_LIGHT_PARTS=1`, or `2`; off).
//!
//! The job is one function of the engine's (+0x15B4AA0 to +0x15B6D84): some 150 steps in a row, each a pass or a few. On the way it says nineteen times where it
//! is, with a number for the console's own tools, and it takes a target or the depth at some places more. We listen to these calls ([`PLACES`]) and add up, for
//! each stretch between two of them, how long it took, how much of that was spent in our recorder, and how many calls of the engine's came to it. So one run says
//! which stretch is long on a PC, and whether the engine or we are.
//!
//! With `2` it is also said how much of ours the driver's calls take. The recorder then has the stand-in of [`crate::render`]'s scribe for its list, but no scribe:
//! the calls are written down and made by the same thread behind each command, where they are timed. (That costs a little itself, so `1` is the truer time.)
//!
//! Once a run, when the city has been drawn for a while, the log also has the names of all passes of one such job, stretch by stretch in their order.
//!
//! The rest of the time the engine works itself, or stands: of the whole job the processor's own count of the thread is in the line as well.
//!
//! Where two threads record the lighting ([`super::light_halves`]), what both had is added up as if one had done it.
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use crate::render::Stretch;

const SWITCH: &str = "XIAOHU_NATIVE_PC_LIGHT_PARTS";

/// The engine's function that says where a list is: `(context, number)`.
const MARK: usize = 0x36_9A50;
/// Takes a target to draw into: `(context, number of the target)`.
const LOCK: usize = 0x52D_22E0;
/// Takes the depth to read: nothing.
const DEPTH: usize = 0x50C_CB70;

/// Calls in the job, in its order: where each is, which function it is to, and what the log calls the stretch behind it (the marks by their numbers).
const PLACES: [(usize, usize, &str); 26] = [
    (0x15B_4B21, MARK, "3e"),
    (0x15B_4B71, MARK, "3f"),
    (0x15B_4BAA, MARK, "40"),
    (0x15B_4C50, MARK, "41"),
    (0x15B_4C7F, MARK, "42"),
    (0x15B_4CB3, MARK, "43"),
    (0x15B_4D1B, MARK, "44"),
    (0x15B_4DBC, MARK, "45"),
    (0x15B_4EFD, MARK, "46"),
    (0x15B_5120, DEPTH, "46 depth"),
    (0x15B_5787, LOCK, "46 target 4"),
    (0x15B_58AE, MARK, "47"),
    (0x15B_5A3F, LOCK, "47 target 1"),
    (0x15B_5C14, MARK, "48"),
    (0x15B_5C66, MARK, "49"),
    (0x15B_5E08, LOCK, "49 target 4"),
    (0x15B_632E, MARK, "4a"),
    (0x15B_636C, MARK, "4b"),
    (0x15B_63B4, LOCK, "4b target 1"),
    (0x15B_644A, MARK, "4e"),
    (0x15B_64FA, MARK, "4f"),
    (0x15B_652E, MARK, "50"),
    (0x15B_658C, LOCK, "50 target 1"),
    (0x15B_6A9C, LOCK, "50 target 27"),
    (0x15B_6CA4, MARK, "52"),
    (0x15B_6CEE, MARK, "53"),
];
/// One before the first place, and one behind each.
const STRETCHES: usize = PLACES.len() + 1;

static BASE: AtomicUsize = AtomicUsize::new(0);
/// What was asked for: nothing, the times, the driver's too.
static LEVEL: AtomicU8 = AtomicU8::new(0);

/// The jobs with so many calls and more are those of a drawn world; behind so many of them the next one says its passes by name.
const BUSY: u64 = 500;
const SEEN: u32 = 300;
static SO_FAR: AtomicU32 = AtomicU32::new(0);
static NEXT: AtomicBool = AtomicBool::new(false);

/// What one stretch had: the processor's clock, that of it in our recorder, of that the driver's and what was for the hits of rays, and the calls that came there.
#[derive(Clone, Copy, Default)]
struct Spent {
    all: u64,
    ours: u64,
    driver: u64,
    hits: u64,
    calls: u64,
}

/// A job under way.
struct Job {
    when: Instant,
    began: u64,
    /// Since when the stretch `now` goes on.
    since: u64,
    now: usize,
    spent: [Spent; STRETCHES],
    ran: Option<Stretch>,
    /// It is the first of two halves: the other one is what counts as a job.
    first: bool,
}

thread_local! {
    static JOB: RefCell<Option<Job>> = const { RefCell::new(None) };
    /// The same thread is in the job (asked at every call of the engine's).
    static IN: Cell<bool> = const { Cell::new(false) };
    /// The call under way shades what rays hit.
    static HIT: Cell<bool> = const { Cell::new(false) };
    /// Of the one job that says them: its passes, each with its stretch and how many calls in a row it had.
    static NAMES: RefCell<Option<Vec<Named>>> = const { RefCell::new(None) };
}

type Named = (usize, &'static str, u32);

/// The names by stretches, a line for each.
fn by_name(all: &[Named]) -> Vec<String> {
    let name = |stretch: usize| stretch.checked_sub(1).map_or("before", |n| PLACES[n].2);
    all.chunk_by(|a, b| a.0 == b.0)
        .map(|some| {
            let passes: Vec<_> = some.iter().map(|&(_, pass, n)| if n == 1 { pass.to_owned() } else { format!("{pass} x{n}") }).collect();
            format!("the lighting's passes, {}: {}", name(some[0].0), passes.join(", "))
        })
        .collect()
}

/// The jobs since the last line: how many, their microseconds and those of them the thread ran, and by stretches all, ours, the driver's, the hits' and the calls.
struct Sums {
    jobs: u64,
    all: f64,
    ran: f64,
    spent: [[f64; 5]; STRETCHES],
}
static SUMS: Mutex<Sums> = Mutex::new(Sums::NONE);

impl Sums {
    const NONE: Sums = Sums { jobs: 0, all: 0.0, ran: 0.0, spent: [[0.0; 5]; STRETCHES] };

    /// `micros`: how long the job took by Windows' clock, which says how fast the processor's goes.
    fn add(&mut self, job: &Job, ended: u64, micros: f64, ran: f64) {
        let each = micros / ended.saturating_sub(job.began).max(1) as f64;
        (self.jobs, self.all, self.ran) = (self.jobs + u64::from(!job.first), self.all + micros, self.ran + ran);
        for (sums, one) in self.spent.iter_mut().zip(&job.spent) {
            let times = [one.all, one.ours, one.driver, one.hits].map(|clock| clock as f64 * each);
            sums.iter_mut().zip(times.into_iter().chain([one.calls as f64])).for_each(|(sum, more)| *sum += more);
        }
    }

    fn line(&self) -> Option<String> {
        if self.jobs == 0 {
            return None;
        }
        let ms = |us: f64| us / 1000.0 / self.jobs as f64;
        let sum = |of: usize| self.spent.iter().map(|s| s[of]).sum::<f64>();
        let names = std::iter::once("before").chain(PLACES.iter().map(|p| p.2));
        // (Stretches of a hundredth of a millisecond and less are not worth a word.)
        let each = names.zip(&self.spent).filter(|(_, s)| ms(s[0]) > 0.01);
        let each: Vec<_> = each.map(|(name, s)| format!("{name} {:.2} ({:.2}, {:.2}, {:.0})", ms(s[0]), ms(s[1]), ms(s[2]), s[4] / self.jobs as f64)).collect();
        Some(format!(
            "the lighting's job: {:.1} ms, its thread ran {:.1} of them; {:.1} in our recorder, for {:.0} calls, {:.1} of them the driver's (0.0: not asked for, {SWITCH}=2), \
             {:.1} for what rays hit; by stretches, each with ours, the driver's and the calls: {}",
            ms(self.all),
            ms(self.ran),
            ms(sum(1)),
            sum(4) / self.jobs as f64,
            ms(sum(2)),
            ms(sum(3)),
            each.join(", ")
        ))
    }
}

impl Job {
    fn begins(at: u64, ran: Option<Stretch>) -> Job {
        Job { when: Instant::now(), began: at, since: at, now: 0, spent: [Spent::default(); STRETCHES], ran, first: false }
    }

    /// The stretch `next` begins, or the job is over.
    fn passes(&mut self, next: Option<usize>, at: u64) {
        self.spent[self.now].all += at.saturating_sub(self.since);
        self.since = at;
        if let Some(next) = next {
            self.now = next;
        }
    }
}

fn clock() -> u64 {
    // SAFETY: a counter every x64 processor has.
    unsafe { std::arch::x86_64::_rdtsc() }
}

/// Does something with the stretch under way on this thread, if there is one.
fn now(f: impl FnOnce(&mut Spent)) {
    JOB.with_borrow_mut(|job| {
        if let Some(job) = job {
            f(&mut job.spent[job.now]);
        }
    });
}

/// The lighting's job, or the `first` half of it or the other one, begins on this thread; [`is_over`] says that it ended. (Without the switch neither does
/// anything.)
pub(super) fn begins(first: bool) {
    if LEVEL.load(Relaxed) != 0 {
        if NEXT.swap(false, Relaxed) {
            NAMES.set(Some(Vec::new()));
        }
        JOB.with_borrow_mut(|job| *job = Some(Job { first, ..Job::begins(clock(), Some(Stretch::begins())) }));
        IN.set(true);
    }
}

pub(super) fn is_over() {
    if IN.replace(false)
        && let Some(mut job) = JOB.with_borrow_mut(Option::take)
    {
        let ended = clock();
        job.passes(None, ended);
        let micros = job.when.elapsed().as_nanos() as f64 / 1000.0;
        let ran = job.ran.as_ref().map_or(0.0, |ran| f64::from(ran.ran()));
        SUMS.lock().unwrap_or_else(PoisonError::into_inner).add(&job, ended, micros, ran);
        if job.spent.iter().map(|s| s.calls).sum::<u64>() >= BUSY && SO_FAR.fetch_add(1, Relaxed) + 1 == SEEN {
            NEXT.store(true, Relaxed);
        }
        by_name(&NAMES.take().unwrap_or_default()).iter().for_each(|line| tracing::info!("the engine: {line}"));
    }
}

/// Whether what this thread does now is counted.
#[inline]
pub(crate) fn counts() -> bool {
    LEVEL.load(Relaxed) != 0 && IN.get()
}

/// Whether the driver's calls are timed too.
#[inline]
pub(crate) fn by_driver() -> bool {
    LEVEL.load(Relaxed) == 2 && IN.get()
}

/// A call of the engine's comes to our recorder: when, if that is counted. [`leaves`] is given it back.
#[inline]
pub(crate) fn comes() -> Option<u64> {
    counts().then(clock)
}

#[inline]
pub(crate) fn leaves(came: Option<u64>) {
    if let Some(came) = came {
        let took = clock().saturating_sub(came);
        let hit = HIT.replace(false);
        now(|of| {
            of.ours += took;
            of.calls += 1;
            of.hits += if hit { took } else { 0 };
        });
    }
}

/// The call under way is a pass of this name, and `hit`: it shades what rays hit.
pub(crate) fn passes(name: &'static str, hit: bool) {
    HIT.set(hit);
    NAMES.with_borrow_mut(|names| {
        let Some(names) = names else { return };
        let stretch = JOB.with_borrow(|job| job.as_ref().map_or(0, |job| job.now));
        match names.last_mut() {
            Some(last) if (last.0, last.1) == (stretch, name) => last.2 += 1,
            _ => names.push((stretch, name, 1)),
        }
    });
}

/// The calls that were written down for the driver are made now, by the thread that records: when that began, if it is counted.
#[inline]
pub(crate) fn driver_begins() -> Option<u64> {
    by_driver().then(clock)
}

#[inline]
pub(crate) fn driver_is_over(began: Option<u64>) {
    if let Some(began) = began {
        let took = clock().saturating_sub(began);
        now(|of| of.driver += took);
    }
}

/// In place of the engine's call at place `N`. (None of the three functions takes more than two arguments.)
extern "system" fn at<const N: usize>(first: usize, second: usize) -> u64 {
    if IN.get() {
        JOB.with_borrow_mut(|job| {
            if let Some(job) = job {
                job.passes(Some(N + 1), clock());
            }
        });
    }
    // SAFETY: the function the call was to, with what it was given.
    unsafe { std::mem::transmute::<usize, extern "system" fn(usize, usize) -> u64>(BASE.load(Relaxed) + PLACES[N].1)(first, second) }
}

macro_rules! ours {
    ($($n:literal)*) => { [$(at::<$n> as *const () as usize),*] };
}

/// The bytes of a call at `from` to `to`.
fn call(from: usize, to: usize) -> Option<[u8; 5]> {
    let far = i32::try_from(to as i64 - from as i64 - 5).ok()?.to_le_bytes();
    Some([0xE8, far[0], far[1], far[2], far[3]])
}

/// What the switch asks for.
fn level(said: Option<&str>) -> u8 {
    match said.map(str::trim) {
        None | Some("" | "0") => 0,
        Some("2") => 2,
        Some(_) => 1,
    }
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    let level = level(std::env::var("XIAOHU_NATIVE_PC_LIGHT_PARTS").ok().as_deref());
    if level == 0 {
        return;
    }
    BASE.store(base, Relaxed);
    #[rustfmt::skip]
    let ours: [usize; PLACES.len()] = ours!(0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25);
    for (&(from, to, name), ours) in PLACES.iter().zip(ours) {
        let done = call(from, to).ok_or_else(|| "too far".to_owned()).and_then(|old| {
            // SAFETY: by contract; the bytes are compared, and ours passes the call on with its arguments.
            unsafe { xiaohu_native_loader::call_site(base + from, &old, ours) }.map_err(|e| e.to_string())
        });
        if let Err(why) = done {
            // (Its stretch counts with the one before.)
            tracing::warn!("the engine: the lighting's job says nothing at {name}, +{from:#x}: {why}");
        }
    }
    LEVEL.store(level, Relaxed);
    tracing::info!("the engine: the log says what the lighting's recording job spends its time on ({SWITCH}={level})");
}

/// What it was since the last time, for the log.
pub(super) fn line() -> Option<String> {
    std::mem::replace(&mut *SUMS.lock().unwrap_or_else(PoisonError::into_inner), Sums::NONE).line()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_places_are_in_the_jobs_order_and_are_these_calls() {
        assert!(PLACES.windows(2).all(|two| two[0].0 + 5 <= two[1].0));
        assert!(PLACES.iter().all(|p| (0x15B_4AA0..0x15B_6D84).contains(&p.0)));
        // As they stand in the program.
        let far = |at: usize| PLACES.iter().find(|p| p.0 == at).and_then(|p| call(p.0, p.1)).map(|b| u32::from_le_bytes([b[1], b[2], b[3], b[4]]));
        for (at, wanted) in [
            (0x15B_4B71, 0xFEDB_4EDA),
            (0x15B_5120, 0x03B1_7A4B),
            (0x15B_5787, 0x03D1_CB54),
            (0x15B_58AE, 0xFEDB_419D),
            (0x15B_5C66, 0xFEDB_3DE5),
            (0x15B_63B4, 0x03D1_BF27),
        ] {
            assert_eq!(far(at), Some(wanted), "{at:#x}");
        }
        assert_eq!(call(0, usize::MAX >> 1), None);
    }

    #[test]
    fn every_moment_of_a_job_belongs_to_one_stretch() {
        let mut job = Job::begins(1_000, None);
        job.passes(Some(1), 1_100);
        job.spent[1] = Spent { ours: 150, driver: 60, hits: 100, calls: 2, ..job.spent[1] };
        // Some places are not come by in every frame: what lies there counts with the one before.
        job.passes(Some(4), 1_400);
        job.passes(Some(5), 1_450);
        job.passes(None, 2_000);
        let all: Vec<_> = job.spent.iter().map(|s| s.all).collect();
        assert_eq!(all[..7], [100, 300, 0, 0, 50, 550, 0]);
        assert_eq!(all.iter().sum::<u64>(), 1_000);
        // Two such jobs of ten milliseconds each.
        let mut sums = Sums::NONE;
        assert_eq!(sums.line(), None);
        sums.add(&job, 2_000, 10_000.0, 8_000.0);
        sums.add(&job, 2_000, 10_000.0, 6_000.0);
        let line = sums.line().unwrap();
        assert!(line.starts_with("the lighting's job: 10.0 ms, its thread ran 7.0 of them; 1.5 in our recorder, for 2 calls, 0.6 of them the driver's "), "{line}");
        assert!(line.contains(" 1.0 for what rays hit; "), "{line}");
        // With the first half of a third one: that is no job by itself.
        let first = Job { first: true, ..Job::begins(1_000, None) };
        sums.add(&first, 2_000, 4_000.0, 4_000.0);
        assert!(sums.line().unwrap().starts_with("the lighting's job: 12.0 ms, its thread ran 9.0 of them; "));
        assert!(line.ends_with(": before 1.00 (0.00, 0.00, 0), 3e 3.00 (1.50, 0.60, 2), 41 0.50 (0.00, 0.00, 0), 42 5.50 (0.00, 0.00, 0)"), "{line}");
    }

    #[test]
    fn the_passes_are_said_stretch_by_stretch() {
        let all = [(0, "CS_A", 1), (1, "CS_B", 170), (1, "CS_A", 1), (26, "PS_C", 2)];
        assert_eq!(by_name(&all), ["the lighting's passes, before: CS_A", "the lighting's passes, 3e: CS_B x170, CS_A", "the lighting's passes, 53: PS_C x2"]);
        assert!(by_name(&[]).is_empty());
    }

    #[test]
    fn nothing_is_counted_outside_the_job() {
        assert_eq!((comes(), driver_begins()), (None, None));
        assert!(!counts() && !by_driver());
        leaves(None);
        driver_is_over(None);
        is_over();
        assert!(!IN.get());
    }

    #[test]
    fn the_switch_asks_for_the_times_or_for_the_drivers_too() {
        assert_eq!([None, Some("0"), Some(" "), Some("1"), Some("on"), Some("2")].map(level), [0, 0, 0, 1, 1, 2]);
    }
}
