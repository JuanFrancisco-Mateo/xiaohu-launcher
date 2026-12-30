//! Which of a frame's recording jobs the engine's threads take first.
//!
//! The render thread cuts a frame into some fifty jobs, a stretch of its draws and dispatches each, and puts them into a ring in the frame's order; the
//! recording threads take the oldest there is. On the console recording is cheap and no job stands out. On a PC one does: in the city (583 frames of a
//! drive on a Ryzen 7 7800X3D, 54 ms of recording a frame on eight threads) the lighting's took 9.6 ms. It stands so far back in the ring that it was
//! begun 3.9 ms after the first one, and in 572 of those frames it was the last one done, after 13.9 ms, while the other threads had nothing left.
//!
//! So a thread that comes for a job gets the longest one that waits, if the others would hardly be done with the rest before it ([`choice`]). All the
//! others keep the frame's order, in which the card runs their lists. For the jobs of those frames that comes to 10.0 ms, and 9.6 would be the least.
//!
//! Some jobs cannot begin at once: all are queued together, and the thread stands in such a one until the engine knows what is seen of it. Taken too
//! early it is done no sooner, and its thread is missing for the others. So none is taken ahead of its turn before it can begin ([`ready_at`]). That and
//! how long a job takes is measured whenever one is recorded, so the choice follows the place, the settings and the PC.
//!
//! The engine hands the memory for commands out in the jobs' order: the first one that is not done can always go on, one far behind it waits until those
//! before it are done. Were every thread in a job it took ahead of its turn, the first one could wait in the ring for them, and they for it. So half of
//! the threads keep the order.
//!
//! Whoever records a long job goes before the engine's other threads as long as it does ([`raise`]): the engine's workers stand above its recording
//! threads, and pushed the lighting's off its processor twelve times a frame.
//!
//! `XIAOHU_NATIVE_PC_SHORT_JOBS_FIRST=1` (off): so does whoever records a short one, for the card gets its list no sooner than those before it. (By another
//! project's word the slowest hundredth of the input's delay was 2 to 7 ms shorter so, in three pairs of flights through the city on 12 threads. Not measured
//! here.) It never stands as high as a long one: with 12 fast processors or fewer it goes no higher than the engine's workers do there.
//!
//! `XIAOHU_NATIVE_PC_FAST_CORES=1` (off): beside slow cores, whoever records a long job does so on a fast one as long as it does. Windows mostly puts it there
//! by itself. On such a processor the log says how often it did not for the lighting, and how long that took then: more than that the switch cannot win.
//!
//! `XIAOHU_NATIVE_PC_JOB_ORDER=0` leaves all of it as the engine has it. What was measured is in the log either way.
use std::cell::Cell;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use super::own_core;
use super::parts::{FAST_CORES, OWN_CORE};
use crate::system::cores;
use xiaohu_native_game::hooks::{Hooks, PhaseRing};
use windows::Win32::System::Threading::{
    GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_TIME_CRITICAL,
};

/// The engine numbers its kinds of jobs; there are fewer than so many. And no more than so many wait at once.
const KINDS: usize = 256;
const MOST: usize = 128;

/// The least a job has to take to go ahead of its turn (microseconds): a shorter one cannot hold the frame up by much, wherever it stands.
const LONG: u32 = 3_000;

/// What is known of a kind of job, in microseconds; moments are counted from when the frame's first job was queued.
#[derive(Default)]
struct Kind {
    /// How long it takes to record, on average (nought: none was recorded yet).
    takes: AtomicU32,
    /// When a thread took it last, and from when on it can begin.
    taken: AtomicU32,
    ready: AtomicU32,
    /// When it begins, on average: for the log.
    begins: AtomicU32,
    /// Of the last one: how long it took, what of that its thread ran, and how long one took on average before it. (Only for `render/stages.rs`.)
    latest: [AtomicU32; 3],
}

/// A job a thread took out of the ring.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Took {
    kind: usize,
    /// Others were before it.
    ahead: bool,
}

thread_local! {
    /// The job this thread is about to record.
    static TOOK: Cell<Option<Took>> = const { Cell::new(None) };
    /// How long the one it records usually takes (microseconds; nought: it records none that was in the ring).
    static TAKES: Cell<u32> = const { Cell::new(0) };
    /// The render phase this thread is recording right now.
    static PHASE: Cell<Option<u32>> = const { Cell::new(None) };
}

/// The frames since the last line in the log.
struct Tally {
    frames: u32,
    jobs: u64,
    /// How many were done within each tenth of a millisecond.
    done: [u32; 600],
    /// Until the next frame's first job was queued, all together (microseconds).
    rest: u64,
    /// How often each kind was the last one done.
    last: [u32; KINDS],
    /// Of the frames with lighting, how many there were; all together: what their jobs took, when the last of the others was done, and by how much sooner the
    /// frame could have been done had the lighting been two jobs ([`sooner`]). And in how many that is half a millisecond or more.
    lit: u32,
    work: u64,
    others: u64,
    sooner: u64,
    much: u32,
}

impl Tally {
    const NONE: Tally = Tally { frames: 0, jobs: 0, done: [0; 600], rest: 0, last: [0; KINDS], lit: 0, work: 0, others: 0, sooner: 0, much: 0 };

    /// So many of a hundred frames were done after so many milliseconds.
    fn within(&self, of_hundred: u32) -> f32 {
        let wanted = (self.frames * of_hundred).div_ceil(100);
        let mut seen = 0;
        let at = self.done.iter().position(|n| {
            seen += n;
            seen >= wanted
        });
        at.unwrap_or(self.done.len()) as f32 / 10.0
    }
}

struct State {
    ring: &'static PhaseRing,
    /// Offset of the phase number inside the engine's invoke record ([`xiaohu_native_game::hooks::RenderPhases::id`]).
    id: usize,
    names: &'static [(u32, &'static str)],
    /// The engine's function that locks the ring, and its count of recording threads.
    lock: usize,
    threads: usize,
    /// Whether anything is changed.
    on: bool,
    kinds: [Kind; KINDS],
    since: Instant,
    /// The frame under way: when its first job was queued (microseconds after `since`), how many there are, and which was done last, and when: that times
    /// 256, and its kind.
    began: AtomicU64,
    jobs: AtomicU32,
    last: AtomicU32,
    /// The lighting's kind, and of the frame under way: when it began and when it was done, when the last of the others was, and what all of them took
    /// (microseconds). Only for the log.
    lighting: Option<usize>,
    lit: [AtomicU32; 2],
    others: AtomicU32,
    work: AtomicU32,
    /// Where there are slow cores, of the lighting since the last line: how often it was on a fast one at both ends and what that took (microseconds), and the
    /// same of the other times.
    lit_on: [[AtomicU64; 2]; 2],
    /// Whether the lighting is to have a core for itself ([`own_core`]).
    pays: own_core::Pays,
    /// How many threads are in a job they took ahead of its turn.
    ahead: AtomicU32,
    tally: Mutex<Tally>,
}

static STATE: OnceLock<State> = OnceLock::new();
/// The engine's functions these stand in for.
static RECORD: AtomicUsize = AtomicUsize::new(0);
static MADE: AtomicUsize = AtomicUsize::new(0);

/// A job that waits.
#[derive(Clone, Copy, Debug, Default)]
struct Waits {
    takes: u32,
    ready: bool,
}

/// So many of `threads` recording threads may be in a job they took ahead of its turn at once: half of them, or with `XIAOHU_NATIVE_PC_JOBS_AHEAD=1` (off until it is
/// measured) all but three where that is more. The three keep the order, so that the first job of the ring always finds one.
/// (Whose idea it is: CREDITS.md.)
fn may_go_ahead(threads: u32, more: bool) -> u32 {
    if more { threads.saturating_sub(3).max(threads / 2) } else { threads / 2 }
}

fn more_go_ahead() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_PC_JOBS_AHEAD"))
}

/// Which of the jobs that wait (the oldest first) one of `threads` threads is to record now: the oldest, unless there is one that can begin and takes at
/// least [`LONG`], and at least half as long as the rest would keep the others busy. (How long a job takes has in it what its thread stood, so the rest
/// looks longer than it is, and what begins just in time ends the frame.) The longest of those, if there are several.
fn choice(waits: &[Waits], threads: u32) -> usize {
    let all: u64 = waits.iter().map(|w| u64::from(w.takes)).sum();
    let others = 2 * u64::from(threads.max(2) - 1);
    let mut chosen = (0, LONG - 1);
    for (k, w) in waits.iter().enumerate() {
        if w.ready && w.takes > chosen.1 && u64::from(w.takes) * others >= all - u64::from(w.takes) {
            chosen = (k, w.takes);
        }
    }
    chosen.0
}

/// By how much sooner a frame would be done at the most if its lighting, which `began` and was `done` then, were two halves side by side: no sooner than one
/// half, than the last of the others as they were (`others`), and than the threads could do all of the work were none ever idle (`share`).
fn sooner([began, done]: [u32; 2], others: u32, share: u32) -> u32 {
    let half = began + done.saturating_sub(began) / 2;
    done.saturating_sub(half.max(others).max(share))
}

/// From when on a job can begin, after one that was thought to at `before` was taken at `taken` and began at `began`. If its thread stood in between it could
/// not sooner. One that began at once may have been ready for longer: a little earlier is tried the next time.
fn ready_at(before: u32, taken: u32, began: u32) -> u32 {
    const STOOD: u32 = 300;
    if began > taken.saturating_add(STOOD) {
        if before == 0 { began } else { before - before / 4 + began / 4 }
    } else {
        let at = before.min(began);
        at - at.div_ceil(64)
    }
}

/// The average `before` (nought: there is none) with another reading: an eighth of it, and one far longer than usual counts as four times that.
fn average(before: u32, now: u32) -> u32 {
    if before == 0 {
        return now;
    }
    let now = now.min(before.saturating_mul(4).max(1_000));
    (before - before / 8).saturating_add(now / 8)
}

/// Puts one of the pointers a ring of `len` at `slots` holds behind `read`, the one last taken, in front of the others there, which keep their order.
///
/// # Safety
/// `slots` points to `len` pointers that nobody else touches now, and `read` and `chosen` are below `len`.
unsafe fn put_first(slots: *mut usize, len: usize, read: usize, chosen: usize) {
    // SAFETY (all of it): below `len`, by contract.
    let at = |k: usize| unsafe { slots.add((read + 1 + k) % len) };
    unsafe {
        let job = at(chosen).read();
        for k in (0..chosen).rev() {
            at(k + 1).write(at(k).read());
        }
        at(0).write(job);
    }
}

/// How long the job that this thread records usually takes (microseconds; nought: nobody knows, or it records none).
pub(crate) fn takes() -> u32 {
    TAKES.get()
}

/// Whether the job that this thread records is the lighting.
pub(crate) fn lights() -> bool {
    STATE.get().is_some_and(|s| is_this(s.lighting, PHASE.get()))
}

/// Whether a thread that records `phase` records the kind `lighting`. (Neither of the two is known: no.)
fn is_this(lighting: Option<usize>, phase: Option<u32>) -> bool {
    lighting.is_some() && phase.map(|id| id as usize) == lighting
}

/// The rank of a thread that goes before the engine's. (Where there are few processors the driver's own threads need one too, and the engine's stand lower.)
pub(crate) fn above_the_rest() -> THREAD_PRIORITY {
    static RANK: OnceLock<THREAD_PRIORITY> = OnceLock::new();
    *RANK.get_or_init(|| rank_with(xiaohu_native_core::processors::fast()))
}

/// The same with so many fast processors: it is for those that all of them ask, whatever slow ones there are beside them.
fn rank_with(fast: usize) -> THREAD_PRIORITY {
    if fast > 12 { THREAD_PRIORITY_TIME_CRITICAL } else { THREAD_PRIORITY_HIGHEST }
}

/// The rank of whoever records a short job, where that of a long one is `long`: below it.
fn rank_of_short(long: THREAD_PRIORITY) -> THREAD_PRIORITY {
    if long == THREAD_PRIORITY_TIME_CRITICAL { THREAD_PRIORITY_HIGHEST } else { THREAD_PRIORITY_ABOVE_NORMAL }
}

fn short_ones_too() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_PC_SHORT_JOBS_FIRST"))
}

/// The calling thread has this rank from now on, unless it stands higher. What it was before, if it has to be put back.
fn raise(rank: THREAD_PRIORITY) -> Option<i32> {
    // SAFETY: the calling thread's own.
    unsafe {
        let me = GetCurrentThread();
        let own = GetThreadPriority(me);
        ((-15..rank.0).contains(&own) && SetThreadPriority(me, rank).is_ok()).then_some(own)
    }
}

impl State {
    fn new(ring: &'static PhaseRing, id: usize, names: &'static [(u32, &'static str)], lock: usize, threads: usize, on: bool) -> State {
        State {
            ring,
            id,
            names,
            lock,
            threads,
            on,
            kinds: [const {
                Kind {
                    takes: AtomicU32::new(0),
                    taken: AtomicU32::new(0),
                    ready: AtomicU32::new(0),
                    begins: AtomicU32::new(0),
                    latest: [const { AtomicU32::new(0) }; 3],
                }
            }; KINDS],
            since: Instant::now(),
            began: AtomicU64::new(0),
            jobs: AtomicU32::new(0),
            last: AtomicU32::new(0),
            lighting: names.iter().find(|(_, name)| *name == "lighting").map(|(id, _)| *id as usize),
            lit: [const { AtomicU32::new(0) }; 2],
            others: AtomicU32::new(0),
            work: AtomicU32::new(0),
            lit_on: Default::default(),
            pays: own_core::Pays::new(),
            ahead: AtomicU32::new(0),
            tally: Mutex::new(Tally::NONE),
        }
    }

    fn clock(&self) -> u64 {
        self.since.elapsed().as_micros() as u64
    }

    /// Microseconds since the frame's first job was queued.
    fn now(&self) -> u32 {
        u32::try_from(self.clock().saturating_sub(self.began.load(Relaxed))).unwrap_or(u32::MAX)
    }

    /// The first job of another frame is queued: all of the one before are done.
    fn begins(&self) {
        let now = self.clock();
        let (before, last, jobs) = (self.began.swap(now, Relaxed), self.last.swap(0, Relaxed), self.jobs.swap(0, Relaxed));
        let (lit, others, work) = (self.lit.each_ref().map(|at| at.swap(0, Relaxed)), self.others.swap(0, Relaxed), self.work.swap(0, Relaxed));
        let done = last / 256;
        // (Not what lies between two worlds.)
        if done == 0 || now - before > 1_000_000 {
            return;
        }
        if lit[1] != 0 {
            self.pays.frame(lit[1].saturating_sub(others));
        }
        let mut t = self.tally.lock().unwrap_or_else(PoisonError::into_inner);
        t.frames += 1;
        t.jobs += u64::from(jobs);
        let slot = (done as usize / 100).min(t.done.len() - 1);
        t.done[slot] += 1;
        t.rest += (now - before).saturating_sub(u64::from(done));
        t.last[last as usize % 256] += 1;
        if lit[1] != 0 {
            // SAFETY: the engine's count of its recording threads, which is there as long as it is.
            let threads = unsafe { (self.threads as *const u32).read_volatile() }.max(1);
            let sooner = sooner(lit, others, work / threads);
            t.lit += 1;
            t.work += u64::from(work);
            t.others += u64::from(others);
            t.sooner += u64::from(sooner);
            t.much += u32::from(sooner >= 500);
        }
    }

    /// A thread has locked the ring at `ring` to take a job: puts the one it is to take in front. That one, unless there is none.
    ///
    /// # Safety
    /// The engine's ring, locked by the calling thread, and its jobs.
    unsafe fn take(&self, ring: usize) -> Option<Took> {
        let r = self.ring;
        let now = self.now();
        // SAFETY (all of it): by contract. A job is a record that stays, with its kind's number in it.
        unsafe {
            let count = ((ring + r.count_at) as *const u32).read_volatile() as usize;
            let read = ((ring + r.read_at) as *const u32).read_volatile() as usize;
            if !(1..=r.len).contains(&count) || read >= r.len {
                return None;
            }
            let slots = (ring - r.slots_before) as *mut usize;
            let job = |k: usize| slots.add((read + 1 + k) % r.len).read();
            let kind = |job: usize| ((job + r.task_id) as *const u32).read() as usize;
            // Up to the first that is none: behind a frame's jobs there is one for each thread, which sends it to sleep until the next frame.
            let mut waits = [Waits::default(); MOST];
            let mut n = 0;
            while n < count.min(MOST) && job(n) != 0 {
                if let Some(k) = self.kinds.get(kind(job(n))) {
                    waits[n] = Waits { takes: k.takes.load(Relaxed), ready: k.ready.load(Relaxed) <= now };
                }
                n += 1;
            }
            if n == 0 {
                return None;
            }
            let threads = (self.threads as *const u32).read_volatile();
            // (With the title's compute beside its draws none from far back: it would stand and wait for its turn.)
            let near = if super::threads_async::kept() { n.min(super::threads_async::NEAR) } else { n };
            let chosen = if self.on && self.ahead.load(Relaxed) < may_go_ahead(threads, more_go_ahead()) { choice(&waits[..near], threads) } else { 0 };
            if chosen > 0 {
                put_first(slots, r.len, read, chosen);
                self.ahead.fetch_add(1, Relaxed);
            }
            let kind = kind(job(0));
            self.kinds.get(kind)?.taken.store(now, Relaxed);
            Some(Took { kind, ahead: chosen > 0 })
        }
    }

    /// The job a thread took is recorded now, by `f`.
    fn record<T>(&self, took: Took, f: impl FnOnce() -> T) -> T {
        let kind = &self.kinds[took.kind];
        let began = self.now();
        kind.ready.store(ready_at(kind.ready.load(Relaxed), kind.taken.load(Relaxed), began), Relaxed);
        kind.begins.store(average(kind.begins.load(Relaxed), began.max(1)), Relaxed);
        let own = match kind.takes.load(Relaxed) >= LONG {
            _ if !self.on => None,
            true => raise(above_the_rest()),
            false if short_ones_too() => raise(rank_of_short(above_the_rest())),
            false => None,
        };
        // (Behind the rank: with it the thread need not stand in line there behind the engine's workers.)
        let long = self.on && kind.takes.load(Relaxed) >= LONG;
        let there = if long && FAST_CORES.is_in_place() && FAST_CORES.works() { cores::on_fast() } else { None };
        let lighting = self.lighting == Some(took.kind);
        let slow = if lighting { crate::render::on_slow_core() } else { None };
        let alone = if lighting && self.on && OWN_CORE.is_in_place() && OWN_CORE.works() && self.pays.now() { own_core::hold() } else { None };
        TAKES.set(kind.takes.load(Relaxed));
        let stretch = crate::render::stages::on().then(crate::render::Stretch::begins);
        if lighting {
            super::light_parts::begins();
        }
        let answer = f();
        if lighting {
            super::light_parts::is_over();
        }
        let ran = stretch.map(|s| s.ran());
        TAKES.set(0);
        let slow = slow.map(|began| began || crate::render::on_slow_core() == Some(true));
        drop(alone);
        drop(there);
        if let Some(own) = own {
            // SAFETY: the calling thread's own.
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY(own)) };
        }
        let ended = self.now();
        if let Some(ran) = ran {
            let now = [ended.saturating_sub(began), ran, kind.takes.load(Relaxed)];
            kind.latest.iter().zip(now).for_each(|(to, now)| to.store(now, Relaxed));
        }
        // (Two threads with jobs of the same kind may lose one of two readings: it is an average of many.)
        kind.takes.store(average(kind.takes.load(Relaxed), ended.saturating_sub(began).max(1)), Relaxed);
        self.last.fetch_max(ended.min(u32::MAX / 256) * 256 + took.kind as u32, Relaxed);
        super::gap::recorded();
        self.work.fetch_add(ended.saturating_sub(began), Relaxed);
        if let Some(slow) = slow {
            let [n, all] = &self.lit_on[usize::from(slow)];
            n.fetch_add(1, Relaxed);
            all.fetch_add(u64::from(ended.saturating_sub(began)), Relaxed);
        }
        if lighting {
            self.lit[0].store(began, Relaxed);
            self.lit[1].store(ended, Relaxed);
        } else {
            self.others.fetch_max(ended, Relaxed);
        }
        if took.ahead {
            self.ahead.fetch_sub(1, Relaxed);
        }
        answer
    }

    fn name(&self, kind: usize) -> String {
        self.names.iter().find(|(id, _)| *id as usize == kind).map_or_else(|| format!("job {kind}"), |(_, name)| name.to_string())
    }

    /// Where the lighting was since the last time, for the log; nothing where all cores are of one kind.
    fn lit_where(&self) -> String {
        let [fast, slow] = self.lit_on.each_ref().map(|on| on.each_ref().map(|n| n.swap(0, Relaxed)));
        if fast[0] + slow[0] == 0 {
            return String::new();
        }
        let each = |[n, all]: [u64; 2]| all as f64 / 1000.0 / n.max(1) as f64;
        format!(
            "; the lighting was on a fast core at both ends {} times, {:.1} ms each, and on a slow one at one of them {} times, {:.1} ms each",
            fast[0],
            each(fast),
            slow[0],
            each(slow)
        )
    }

    fn line(&self) -> Option<String> {
        let t = std::mem::replace(&mut *self.tally.lock().unwrap_or_else(PoisonError::into_inner), Tally::NONE);
        if t.frames == 0 {
            return None;
        }
        let mut last: Vec<_> = t.last.iter().enumerate().filter(|(_, n)| **n > 0).collect();
        last.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        let last: Vec<_> = last.iter().take(4).map(|(k, n)| format!("{} {:.0} %", self.name(*k), f64::from(**n) * 100.0 / f64::from(t.frames))).collect();
        let ms = |us: &AtomicU32| f64::from(us.load(Relaxed)) / 1000.0;
        let mut long: Vec<_> = self.kinds.iter().enumerate().collect();
        long.sort_by_key(|(_, k)| std::cmp::Reverse(k.takes.load(Relaxed)));
        let long: Vec<_> = long.iter().take(6).map(|(n, k)| format!("{} {:.1} ms from {:.1}", self.name(*n), ms(&k.takes), ms(&k.begins))).collect();
        Some(format!(
            "recording{}: {} frames of {:.0} jobs; all done {:.1} ms after the first was queued (half of the frames; 9 of 10 {:.1}, 99 of 100 {:.1}), and {:.1} ms until the \
             next frame's; last done: {}; the longest: {}",
            if self.on { "" } else { " in the engine's order" },
            t.frames,
            t.jobs as f64 / f64::from(t.frames),
            t.within(50),
            t.within(90),
            t.within(99),
            t.rest as f64 / 1000.0 / f64::from(t.frames),
            last.join(", "),
            long.join(", "),
        ) + &if t.lit == 0 {
            String::new()
        } else {
            let each = |all: u64| all as f64 / 1000.0 / f64::from(t.lit);
            format!(
                "; the jobs took {:.1} ms a frame together, all but the lighting were done after {:.1}; with the lighting in two halves a frame would be done {:.2} ms sooner at \
                 the most, half a millisecond and more in {:.0} %",
                each(t.work),
                each(t.others),
                each(t.sooner),
                f64::from(t.much) * 100.0 / f64::from(t.lit)
            )
        } + &self.lit_where() + &own_core::said())
    }
}

/// How the recording of the frames since the last time went, for the log.
pub(crate) fn line() -> Option<String> {
    let parts = super::light_parts::line();
    STATE.get()?.line().map(|line| parts.map_or_else(|| line.clone(), |parts| format!("{line}; {parts}")))
}

/// The recording of the frame whose first job was queued last, as far as it is done (none: nothing is).
pub(crate) fn recorded() -> Option<crate::render::stages::Recorded> {
    let s = STATE.get()?;
    let (began, last) = (s.began.load(Relaxed), s.last.load(Relaxed));
    let kind = last as usize % 256;
    let [took, ran, usual] = s.kinds.get(kind)?.latest.each_ref().map(|n| n.load(Relaxed));
    (last / 256 > 0).then(|| crate::render::stages::Recorded {
        began: s.since + Duration::from_micros(began),
        done: Duration::from_micros(u64::from(last / 256)),
        last: kind,
        took,
        ran,
        usual,
    })
}

/// The render phase this thread is recording right now (`None`: outside `RenderPhases::invoke`).
#[inline]
pub(crate) fn phase() -> Option<u32> {
    PHASE.get()
}

/// The engine's name for render phase `id`, or `"phase <id>"` if it has none in the table.
pub(crate) fn phase_name(id: u32) -> String {
    STATE
        .get()
        .and_then(|s| s.names.iter().find(|(n, _)| *n == id).map(|(_, name)| (*name).to_owned()))
        .unwrap_or_else(|| format!("phase {id}"))
}

struct PhaseGuard(Option<u32>);

impl Drop for PhaseGuard {
    fn drop(&mut self) {
        PHASE.set(self.0);
    }
}

/// In place of the engine's `(job, record, number, index, count)`: a job is about to be queued, as the frame's `index`th.
extern "system" fn made(job: usize, record: usize, number: u32, index: u32, count: u32) {
    // SAFETY: the function this stands in for, with its arguments.
    unsafe { std::mem::transmute::<usize, extern "system" fn(usize, usize, u32, u32, u32)>(MADE.load(Acquire))(job, record, number, index, count) };
    if let Some(s) = STATE.get() {
        if index == 0 {
            super::object_room::look();
            super::gap::first_job();
            s.begins();
        }
        s.jobs.fetch_add(1, Relaxed);
    }
}

/// In place of the call a recording thread locks the ring with to take a job.
extern "system" fn lock_to_take(ring: usize) -> usize {
    let s = STATE.get().expect("there before the engine runs");
    // SAFETY: the function the call was to, with its argument.
    let answer = unsafe { std::mem::transmute::<usize, extern "system" fn(usize) -> usize>(s.lock)(ring) };
    // SAFETY: the engine's ring, locked now.
    TOOK.set(unsafe { s.take(ring) });
    answer
}

/// In place of the engine's call of a job.
extern "system" fn record(what: usize) -> u64 {
    let _phase = STATE.get().filter(|_| what != 0).map(|s| {
        let prev = PHASE.get();
        // SAFETY: the engine's render-phase invoke record, valid for this call; `s.id` is `RenderPhases::id`.
        let id = unsafe { ((what + s.id) as *const u32).read_unaligned() };
        PHASE.set(Some(id));
        PhaseGuard(prev)
    });
    // SAFETY: the function this stands in for, with its argument.
    let engines = || unsafe { std::mem::transmute::<usize, extern "system" fn(usize) -> u64>(RECORD.load(Acquire))(what) };
    // (The render thread has some of its own, which never were in the ring.)
    match (STATE.get(), TOOK.take()) {
        (Some(s), Some(took)) => s.record(took, engines),
        _ => super::gap::phase(PHASE.get(), engines),
    }
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize, hooks: &'static Hooks) -> Result<(), String> {
    const WHAT: &str = "the recording jobs' order";
    let phases = super::known(hooks.render_phases.as_ref(), WHAT)?;
    let ring = &phases.ring;
    let on = std::env::var("XIAOHU_NATIVE_PC_JOB_ORDER").map_or(true, |v| v.trim() != "0");
    let to = i32::from_le_bytes(ring.take.bytes[1..].try_into().expect("four bytes"));
    let lock = (base + ring.take.rva + 5).wrapping_add_signed(to as isize);
    let _ = STATE.set(State::new(ring, phases.id, phases.names, lock, base + ring.threads, on));
    // SAFETY (all of it): by contract; ours take and give what the engine's do.
    unsafe {
        super::before(base, &phases.invoke, record as *const () as usize, &RECORD, WHAT)?;
        super::before(base, &ring.task_init, made as *const () as usize, &MADE, WHAT)?;
        xiaohu_native_loader::call_site(base + ring.take.rva, &ring.take.bytes, lock_to_take as *const () as usize)
            .map_err(|e| format!("the engine: {WHAT} at +{:#x}: {e}", ring.take.rva))?;
    }
    if on && FAST_CORES.wanted() {
        if cores::fast().is_empty() {
            FAST_CORES.is_not("this processor has no slow cores beside six fast ones or more");
        } else {
            FAST_CORES.is_there("the longest recording jobs are done on fast cores");
        }
    }
    if on && OWN_CORE.wanted() {
        if own_core::is_possible() {
            OWN_CORE.is_there("the lighting is recorded on a core of its own where it is the last job of a frame");
        } else {
            OWN_CORE.is_not("this processor's cores have one thread each");
        }
    }
    tracing::info!("the engine: {}", if on { "the longest recording jobs go first" } else { "its recording jobs keep their order" });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_few_fast_processors_nobody_stands_above_the_drivers_threads() {
        assert_eq!([8, 12, 13, 16].map(rank_with), [THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_TIME_CRITICAL, THREAD_PRIORITY_TIME_CRITICAL]);
    }

    #[test]
    fn only_the_lighting_is_the_lighting() {
        assert!(is_this(Some(1), Some(1)));
        assert_eq!([(Some(1), Some(11)), (Some(1), None), (None, Some(1)), (None, None)].map(|(kind, phase)| is_this(kind, phase)), [false; 4]);
    }

    #[test]
    fn some_threads_always_keep_the_order() {
        assert_eq!([1, 2, 5, 6, 8, 11].map(|n| may_go_ahead(n, false)), [0, 1, 2, 3, 4, 5]);
        assert_eq!([1, 2, 5, 6, 8, 11].map(|n| may_go_ahead(n, true)), [0, 1, 2, 3, 5, 8]);
        assert!((1..=16).all(|n| may_go_ahead(n, true) < n));
    }

    fn ready(takes: &[u32]) -> Vec<Waits> {
        takes.iter().map(|&takes| Waits { takes, ready: true }).collect()
    }

    /// Eight threads that each take their next job when they are done with one: when the last is done, and when the first dozen of the ring are. Each job:
    /// how long it takes, and from when on it can begin.
    fn frame(jobs: &[(u32, u32)], order: bool) -> (u32, u32) {
        let mut waits: Vec<_> = jobs.iter().copied().enumerate().collect();
        // Until when each is busy, and whether with a job taken ahead of its turn.
        let mut threads = [(0u32, false); 8];
        let mut first = 0;
        while !waits.is_empty() {
            let free = (0..8).min_by_key(|&i| threads[i].0).unwrap();
            let now = threads[free].0;
            threads[free].1 = false;
            let asked: Vec<_> = waits.iter().map(|&(_, (takes, from))| Waits { takes, ready: from <= now }).collect();
            let k = if order && threads.iter().filter(|t| t.1).count() < 4 { choice(&asked, 8) } else { 0 };
            let (place, (takes, from)) = waits.remove(k);
            threads[free] = (now.max(from) + takes, k > 0);
            if place < 12 {
                first = first.max(threads[free].0);
            }
        }
        (threads.iter().map(|t| t.0).max().unwrap(), first)
    }

    #[test]
    fn the_lighting_no_longer_ends_the_frame() {
        // The city as measured (tenths of a millisecond), in the ring's order: the lighting (98) and the water (65), which can begin after 2.7 ms.
        let city = [
            20, 7, 2, 7, 8, 16, 31, 5, 10, 36, 19, 14, 11, 7, 5, 29, 23, 3, 2, 5, 5, 5, 5, 27, 11, 4, 23, 16, 98, 11, 65, 22, 21, 14, 17, 5,
        ];
        let jobs: Vec<_> = city.iter().map(|&t| (t * 100, if t == 65 { 2_700 } else { 0 })).collect();
        let ((before, first_before), (after, first_after)) = (frame(&jobs, false), frame(&jobs, true));
        assert!(before >= 12_000, "{before}");
        assert!(after <= 10_300, "{after}: no longer than its longest job, or hardly");
        assert!(first_after <= first_before + 1_500, "what the card runs first is not much later: {first_after} and {first_before}");
    }

    #[test]
    fn the_longest_goes_first_and_the_rest_keep_their_order() {
        let mut waits = ready(&[1_600, 500, 5_200, 900, 11_000, 1_200, 8_300, 2_700, 3_300]);
        for next in [11_000, 8_300, 5_200, 3_300] {
            let k = choice(&waits, 8);
            assert_eq!(waits.remove(k).takes, next);
        }
        assert_eq!(choice(&waits, 8), 0, "then the engine's own");
        // One that cannot begin yet is not taken for it.
        let mut waits = ready(&[1_600, 9_000, 4_000]);
        waits[1].ready = false;
        assert_eq!(choice(&waits, 8), 2);
    }

    #[test]
    fn nothing_is_moved_without_need() {
        let choice = |takes: &[u32], threads: u32| choice(&ready(takes), threads);
        assert_eq!(choice(&[], 8), 0);
        assert_eq!(choice(&[500], 8), 0);
        assert_eq!(choice(&[0, 0, 0], 8), 0, "nothing is known yet");
        assert_eq!(choice(&[200, 2_900], 8), 0, "short ones, however few there are");
        assert_eq!(choice(&[4_000; 16], 8), 0, "the others are busy for longer still");
        assert_eq!(choice(&[4_000, 4_000], 8), 0, "the oldest of equally long ones");
        assert_eq!(choice(&[100, 4_000, 4_000], 8), 1);
        assert_eq!(choice(&[100, 4_000], 0), 1, "a count of threads that cannot be");
    }

    #[test]
    fn two_halves_of_the_lighting_win_no_more_than_the_rest_leaves() {
        // The others are done long before, and the threads are half idle: it is the half that counts.
        assert_eq!(sooner([200, 8_200], 3_000, 3_500), 4_000);
        // The last of the others, or all of the work on six threads, leave less.
        assert_eq!((sooner([200, 8_200], 6_900, 3_500), sooner([200, 8_200], 6_900, 7_800)), (1_300, 400));
        // It was not the last one done, or did not begin at once.
        assert_eq!((sooner([200, 8_200], 9_000, 5_000), sooner([5_000, 8_000], 1_000, 1_000)), (0, 1_500));
    }

    #[test]
    fn when_a_job_can_begin_is_learnt() {
        assert_eq!(ready_at(0, 100, 150), 0, "it began when it was taken: no reason to think it has to wait");
        assert_eq!(ready_at(0, 100, 4_100), 4_100, "its thread stood for 4 ms");
        assert_eq!(ready_at(4_000, 100, 4_400), 4_100);
        let at = ready_at(4_000, 4_050, 4_100);
        assert!((3_900..4_000).contains(&at), "{at}: taken when it could begin: a little earlier next time");
        assert_eq!(ready_at(4_000, 9_000, 9_010), at);
        for start in [0, 9_000] {
            let mut ready = start;
            for _ in 0..200 {
                ready = ready_at(ready, ready, ready.max(4_000));
            }
            assert!((3_500..=4_000).contains(&ready), "{ready} from {start}: it settles near the moment it can");
        }
    }

    #[test]
    fn the_average_follows_and_one_hitch_does_not_throw_it() {
        assert_eq!((average(0, 5_000), average(8_000, 8_000), average(8_000, 1_000_000)), (5_000, 8_000, 11_000));
        let after = |from: u32, to: u32, n: u32| (0..n).fold(from, |a, _| average(a, to));
        assert!((9_500..=10_000).contains(&after(2_000, 10_000, 40)));
        assert!(after(1, 6_000, 60) > 5_000, "from next to nothing it still grows");
    }

    /// A ring as the engine has it, and jobs that say no more than their kind.
    struct Ring {
        words: Vec<usize>,
        jobs: Vec<Box<[u32; 4]>>,
        state: State,
    }

    impl Ring {
        fn new(read: u32, on: bool) -> Ring {
            let phases = super::super::places().unwrap().render_phases.as_ref().unwrap();
            let threads = Box::leak(Box::new(8u32));
            let state = State::new(&phases.ring, phases.id, phases.names, 0, std::ptr::from_ref(threads) as usize, on);
            let mut ring = Ring { words: vec![0; phases.ring.len + 8], jobs: Vec::new(), state };
            ring.set(phases.ring.read_at, read);
            ring
        }

        fn lock(&self) -> usize {
            self.words.as_ptr() as usize + self.state.ring.slots_before
        }

        fn at(&self, offset: usize) -> u32 {
            // SAFETY: words of ours.
            unsafe { ((self.lock() + offset) as *const u32).read() }
        }

        fn set(&mut self, offset: usize, value: u32) {
            let at = (self.words.as_mut_ptr() as usize + self.state.ring.slots_before + offset) as *mut u32;
            // SAFETY: as above.
            unsafe { at.write(value) };
        }

        /// As the render thread queues them; `None`: a thread that takes it is to sleep.
        fn queue(&mut self, kinds: &[Option<u32>]) {
            let r = self.state.ring;
            for kind in kinds {
                let (read, count) = (self.at(r.read_at) as usize, self.at(r.count_at));
                self.words[(read + 1 + count as usize) % r.len] = kind.map_or(0, |kind| {
                    let mut job = Box::new([0u32; 4]);
                    job[r.task_id / 4] = kind;
                    let at = job.as_ptr() as usize;
                    self.jobs.push(job);
                    at
                });
                self.set(r.count_at, count + 1);
            }
        }

        /// What a thread of the engine's does once it has the lock: the kind of job it has then, and what we think it has.
        fn take(&mut self) -> (Option<u32>, Option<Took>) {
            let r = self.state.ring;
            // SAFETY: a ring of ours.
            let took = unsafe { self.state.take(self.lock()) };
            let read = (self.at(r.read_at) + 1) % r.len as u32;
            self.set(r.read_at, read);
            self.set(r.count_at, self.at(r.count_at) - 1);
            let job = self.words[read as usize];
            // SAFETY: a job of ours.
            ((job != 0).then(|| unsafe { ((job + r.task_id) as *const u32).read() }), took)
        }

        fn takes(&self, kinds: &[(usize, u32)]) {
            kinds.iter().for_each(|&(kind, us)| self.state.kinds[kind].takes.store(us, Relaxed));
        }
    }

    #[test]
    fn threads_get_the_longest_across_the_rings_end_and_never_one_of_the_next_frame() {
        for read in [0, 60, 124, 127] {
            let mut ring = Ring::new(read, true);
            ring.takes(&[(1, 10_000), (11, 7_000), (90, 400), (68, 700), (4, 3_100)]);
            ring.queue(&[Some(90), Some(68), Some(68), Some(11), Some(90), Some(1), Some(4), None, None, Some(1)]);
            let kinds: Vec<_> = (0..10).map(|_| ring.take()).collect();
            let took = |kind: usize, ahead| (Some(kind as u32), Some(Took { kind, ahead }));
            assert_eq!(
                kinds,
                [took(1, true), took(11, true), took(4, true), took(90, false), took(68, false), took(68, false), took(90, false), (None, None), (None, None), took(1, false)],
                "from {read}"
            );
            assert_eq!(ring.state.ahead.load(Relaxed), 3);
        }
        // Switched off, nothing moves.
        let mut ring = Ring::new(3, false);
        ring.takes(&[(1, 10_000)]);
        ring.queue(&[Some(90), Some(1)]);
        assert_eq!([ring.take().0, ring.take().0], [Some(90), Some(1)]);
    }

    #[test]
    fn half_of_the_threads_keep_the_order() {
        let mut ring = Ring::new(9, true);
        ring.takes(&[(1, 9_000), (2, 8_000), (3, 7_000), (4, 6_000), (5, 5_000), (90, 10)]);
        ring.queue(&[Some(90), Some(90), Some(5), Some(4), Some(3), Some(2), Some(1)]);
        let took: Vec<_> = (0..4).map(|_| ring.take().1.unwrap()).collect();
        assert_eq!(took.iter().map(|t| t.kind).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!(ring.take().1, Some(Took { kind: 90, ahead: false }), "four of eight are ahead");
        // One of them is done.
        ring.state.record(took[2], || ());
        assert_eq!(ring.take().1, Some(Took { kind: 5, ahead: true }));
        assert_eq!(ring.take().1, Some(Took { kind: 90, ahead: false }));
    }

    #[test]
    fn a_long_job_goes_before_others_only_while_it_is_recorded() {
        // SAFETY: the thread's own.
        let rank = || unsafe { GetThreadPriority(GetCurrentThread()) };
        let ring = Ring::new(0, true);
        ring.takes(&[(1, LONG), (2, LONG - 1)]);
        let own = rank();
        assert!(ring.state.record(Took { kind: 1, ahead: false }, rank) > own);
        assert_eq!(rank(), own);
        assert_eq!(ring.state.record(Took { kind: 2, ahead: false }, rank), own);
        // A short one, where it is to go first too, never stands as high as a long one.
        assert!([8, 12, 13, 16].map(rank_with).iter().all(|&long| rank_of_short(long).0 < long.0 && rank_of_short(long).0 > 0));
        let off = Ring::new(0, false);
        off.takes(&[(1, LONG)]);
        assert_eq!(off.state.record(Took { kind: 1, ahead: false }, rank), own);
    }

    #[test]
    fn the_log_says_where_the_lighting_was() {
        let ring = Ring::new(0, true);
        assert_eq!(ring.state.lit_where(), "");
        for (on, n, us) in [(0, 3, 30_000), (1, 1, 13_500)] {
            ring.state.lit_on[on][0].store(n, Relaxed);
            ring.state.lit_on[on][1].store(us, Relaxed);
        }
        assert_eq!(
            ring.state.lit_where(),
            "; the lighting was on a fast core at both ends 3 times, 10.0 ms each, and on a slow one at one of them 1 times, 13.5 ms each"
        );
        assert_eq!(ring.state.lit_where(), "", "it begins anew");
    }

    #[test]
    fn the_log_says_what_ended_the_frames() {
        let ring = Ring::new(0, true);
        let s = &ring.state;
        assert_eq!(s.line(), None);
        for _ in 0..4 {
            s.begins();
            s.jobs.store(2, Relaxed);
            s.record(Took { kind: 200, ahead: false }, || ());
            s.record(Took { kind: 1, ahead: false }, || std::thread::sleep(std::time::Duration::from_millis(3)));
        }
        s.begins();
        let line = s.line().unwrap();
        assert!(line.starts_with("recording: 4 frames of 2 jobs; all done "), "{line}");
        assert!(line.contains("last done: lighting 100 %; the longest: lighting "), "{line}");
        assert_eq!(s.line(), None);
    }
}
