//! Another rule for when a tick may begin ([`super::lead`]): so much work lies in front of the card that it has some always, and no more.
//! `XIAOHU_NATIVE_LEAD=depth`; off until a run has shown what comes of it.
//!
//! The first rule adds up how early each frame's lists were, and moves by small parts of that. It gives back more quickly than it takes, reckons the end of
//! a frame from ends it reckoned before, and knows nothing of the pictures we make. This one keeps all the graphics queue was given in one row, ours too,
//! and goes by when the card really came to the end of each frame. A tick begins so long before its own frame's end as its way to the last list takes
//! ([`Depth::way`]) and as is to lie in front of the card then ([`Depth::depth`]): enough for the pause between two frames' lists and for the unevenness of
//! the way. Where the card stood all the same there is more at once ([`Depth::floor`]), and that goes slowly.
//!
//! In a model of the engine (recording as uneven as in the city) it loses less than a tenth of a millisecond against no wait at all, where
//! the first rule loses two thirds of one; what the player does is seen some 6 ms later than with that, and 25 sooner than without.
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError, mpsc};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D12::ID3D12Fence;
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateEventW, CreateWaitableTimerExW, GetCurrentThread, SetEvent, SetThreadPriority, SetWaitableTimer, THREAD_PRIORITY_HIGHEST,
    TIMER_ALL_ACCESS, WaitForMultipleObjects,
};

/// Of a frame's time so much is to lie in front of the card, but no less than this many milliseconds, and no more than so many times a frame's.
const SHARE: f64 = 0.6;
const LEAST: f64 = 6.0;
/// `XIAOHU_NATIVE_LEAD_DEPTH`: another one, 0.6 to 2. With more the card stands less and what the player does is seen later.
const CAP: f64 = 1.15;
/// More than the pause between two frames' lists by this (milliseconds).
const CUSHION: f64 = 1.5;
/// Lists that were there by less than this before the card wanted them were nearly late; it stood where it had nothing for so long; and a tick that waited less was
/// not held.
const NEARLY: f64 = 0.8;
const STOOD: f64 = 0.3;
const HELD: f64 = 0.3;
/// What is added where it stood goes by so much with each frame that is well, and is never more than this.
const GOES: f64 = 0.015;
const FLOOR: f64 = 8.0;
/// `XIAOHU_NATIVE_LEAD_LEAN=1`: for so long the card may stand in a frame, on average. What lies in front of it goes up by a part of what it stood
/// beyond that, of so much at the most (a hitch says little), and down by a part of what it stood less; as far below the pause between two frames'
/// lists as this, and never below the last.
const STANDS: f64 = 0.05;
const FOLLOWS: f64 = 0.5;
const STOOD_MOST: f64 = 3.0;
const BELOW: f64 = -6.0;
const LEAN_LEAST: f64 = 3.0;
/// The lead goes to where it is to be by no more than this in a frame.
const UP: f64 = 1.0;
const DOWN: f64 = 0.25;
/// Longer is a hitch, of which nothing is learned, and longer still a pause, after which all begins anew.
const HITCH: f64 = 60.0;
const PAUSE: f64 = 250.0;
/// So many frames are looked at before a tick waits; and no tick waits longer than this, or this part of a frame.
const FIRST: u32 = 16;
const MOST: f64 = 25.0;
const MOST_OF: f64 = 0.75;
const FARTHEST: f64 = 100.0;
/// The end of a wait is not slept: Windows wakes a thread somewhat late.
const AWAKE: Duration = Duration::from_micros(500);
const NEAR: Duration = Duration::from_micros(100);

/// What the graphics queue was given: a batch of the engine's lists, by its signal, or pictures of ours, by their number.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum What {
    Batch(u64),
    Pictures(u64),
}

struct Given {
    what: What,
    sent: Instant,
    /// The last of a frame: its number.
    ends: Option<u64>,
}

struct Frame {
    n: u64,
    began: Instant,
    built: Option<Instant>,
    /// How long it lay there built while the thread that draws was still at the one before, and how long its tick was held (milliseconds).
    waited: f64,
    held: f64,
    /// When the first and the last of it went to the card.
    given: Option<(Instant, Instant)>,
}

/// The last `N` of something.
struct Last<const N: usize> {
    all: [f64; N],
    n: usize,
    at: usize,
}

impl<const N: usize> Last<N> {
    const fn new() -> Last<N> {
        Last { all: [0.0; N], n: 0, at: 0 }
    }

    fn push(&mut self, x: f64) {
        self.all[self.at] = x;
        self.at = (self.at + 1) % N;
        self.n = (self.n + 1).min(N);
    }

    /// So many of a hundred are no greater.
    fn of_hundred(&self, part: usize) -> f64 {
        let mut all = self.all;
        let some = &mut all[..self.n];
        some.sort_by(f64::total_cmp);
        some.get(self.n.saturating_sub(1) * part / 100).copied().unwrap_or(0.0)
    }
}

/// Goes a part of the way to `to`; the first time all of it.
fn nears(is: &mut f64, to: f64, part: f64) {
    *is = if *is == 0.0 { to } else { *is + (to - *is) * part };
}

/// Times in milliseconds.
struct Depth {
    row: VecDeque<Given>,
    frames: VecDeque<Frame>,
    /// The last batch the card is through with.
    through: u64,
    /// Since when it works on what is first in the row, or stands.
    works: Option<Instant>,
    stands: Option<Instant>,
    /// The first and the last that were given since the last frame's end.
    given: Option<(Instant, Instant)>,
    /// Since the last frame's end on the card: what it worked and stood, and how long what came next had been there when it was wanted, at the least.
    worked: f64,
    stood: f64,
    margin: f64,
    /// The last frame the card is through with, and when it was.
    last: Option<(u64, Instant)>,
    /// When the thread that draws was through with the last one.
    ended: Option<Instant>,
    periods: Last<16>,
    ways: Last<32>,
    /// What lies between two frames; from a tick's beginning to its last list, without what it lay there; from its first list to its last; what pictures take.
    period: f64,
    way: f64,
    span: f64,
    pictures: f64,
    /// By how much a way is longer now and then than it is as a rule.
    uneven: f64,
    floor: f64,
    /// How much is to lie in front of the card, and how long before its frame's end a tick begins.
    depth: f64,
    lead: f64,
    cap: f64,
    /// When something was added last: frames that began before that say nothing new. And the last frame that stood.
    changed: Option<Instant>,
    stand: Option<u64>,
    seen: u32,
    unheld: u32,
    /// Hitches one after the other.
    hitches: u32,
    /// A limit of the frame rate has the card stand: no tick waits on top of that, and nothing is added for it.
    limited: bool,
    /// [`lean`], and no pictures of ours: the depth follows what the card was seen to stand.
    lean: bool,
}

static DEPTH: Mutex<Depth> = Mutex::new(Depth::new());
/// Frames, and in microseconds what the card worked and stood in them, how long ticks waited, how long before the end of the frame before they began and before
/// that of their own; how often something was added; and what pictures of ours took.
static COUNTS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];

/// Whether this rule holds the ticks now.
pub(super) fn on() -> bool {
    let (by_word, by_own) = chosen();
    holds(by_word, by_own, super::reflex::makes_pictures())
}

/// Chosen by its own name it always does; with [`super::reflex::own_lead`] not while we make pictures: their pace was measured with the first rule alone.
fn holds(by_word: bool, by_own: bool, pictures: bool) -> bool {
    by_word || (by_own && !pictures)
}

/// Whether it comes and goes with the pictures we make.
pub(super) fn rests_beside_pictures() -> bool {
    let (by_word, by_own) = chosen();
    by_own && !by_word
}

/// By its own name, and by [`super::reflex::own_lead`].
fn chosen() -> (bool, bool) {
    static CHOSEN: OnceLock<(bool, bool)> = OnceLock::new();
    *CHOSEN.get_or_init(|| {
        let by_word = xiaohu_native_core::switch::word("XIAOHU_NATIVE_LEAD", &["depth"]).is_some();
        let by_own = super::reflex::own_lead() && !super::card::maker().is_some_and(|m| m != super::driver_profile::NVIDIA);
        if by_word || by_own {
            tracing::info!(
                "lead: ticks go by how much lies in front of the card, up to {} times a frame's time{}",
                cap(),
                if by_word { "" } else { ", but not while we make pictures (XIAOHU_NATIVE_REFLEX_OWN_LEAD)" }
            );
        }
        (by_word, by_own)
    })
}

/// `XIAOHU_NATIVE_LEAD_LEAN=1` (off by itself): no more in front of the card than it is seen to need, for less input delay.
fn lean() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on("XIAOHU_NATIVE_LEAD_LEAN");
        if on {
            tracing::info!("lead: lean, the card may stand {STANDS} ms a frame for ticks that begin later (XIAOHU_NATIVE_LEAD_LEAN)");
        }
        on
    })
}

fn cap() -> f64 {
    static CAPPED: OnceLock<f64> = OnceLock::new();
    *CAPPED.get_or_init(|| cap_of(std::env::var("XIAOHU_NATIVE_LEAD_DEPTH").ok().as_deref()))
}

fn cap_of(said: Option<&str>) -> f64 {
    said.and_then(|text| text.trim().parse::<f64>().ok()).filter(|n| n.is_finite()).map_or(CAP, |n| n.clamp(0.6, 2.0))
}

fn depth() -> MutexGuard<'static, Depth> {
    let mut d = DEPTH.lock().unwrap_or_else(PoisonError::into_inner);
    d.cap = cap();
    d
}

/// Whether so many frames a second at the most are what holds frames of `period` milliseconds back; `was`: whether it did. (As [`super::hold`] has it.)
fn binds(most: Option<u32>, period: f64, was: bool) -> bool {
    most.is_some_and(|most| most > 0 && period > 1.0 && 1000.0 / f64::from(most) * if was { 1.02 } else { 1.05 } >= period)
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn time(ms: f64) -> Duration {
    Duration::from_secs_f64(ms.max(0.0) / 1000.0)
}

impl Depth {
    const fn new() -> Depth {
        Depth {
            row: VecDeque::new(),
            frames: VecDeque::new(),
            through: 0,
            works: None,
            stands: None,
            given: None,
            worked: 0.0,
            stood: 0.0,
            margin: f64::MAX,
            last: None,
            ended: None,
            periods: Last::new(),
            ways: Last::new(),
            period: 0.0,
            way: 0.0,
            span: 0.0,
            pictures: 0.0,
            uneven: 0.0,
            floor: 0.0,
            depth: 12.0,
            lead: 24.0,
            cap: CAP,
            changed: None,
            stand: None,
            seen: 0,
            unheld: 0,
            hitches: 0,
            limited: false,
            lean: false,
        }
    }

    /// The graphics queue is given something.
    fn sent(&mut self, what: What, now: Instant) {
        // (What a batch waits for in the middle does not make it two.)
        if let What::Batch(n) = what {
            if n <= self.through {
                return;
            }
            if self.row.back().is_some_and(|g| g.what == what) {
                self.given = Some((self.given.map_or(now, |(first, _)| first), now));
                return;
            }
        }
        // (Nobody was told of an end for so long: the card is gone, or the tellers are.)
        if self.row.len() >= 256 {
            self.row.clear();
            (self.works, self.stands) = (None, None);
        }
        if self.row.is_empty() {
            if let Some(since) = self.stands.take() {
                let dry = ms(now.saturating_duration_since(since));
                if dry < PAUSE {
                    self.stood += dry;
                    self.margin = self.margin.min(-dry);
                } else {
                    (self.worked, self.stood, self.margin) = (0.0, 0.0, f64::MAX);
                }
            }
            self.works = Some(now);
        }
        self.given = Some((self.given.map_or(now, |(first, _)| first), now));
        self.row.push_back(Given { what, sent: now, ends: None });
    }

    /// The card is through with that, and with all before it. Whether a frame ended.
    fn done(&mut self, what: What, now: Instant) -> bool {
        let is_it = |g: &Given| match (g.what, what) {
            (What::Batch(a), What::Batch(b)) | (What::Pictures(a), What::Pictures(b)) => a <= b,
            _ => false,
        };
        let Some(last) = self.row.iter().rposition(is_it) else { return false };
        let mut ended = false;
        for i in 0..=last {
            let Some(g) = self.row.pop_front() else { break };
            if let What::Batch(n) = g.what {
                self.through = self.through.max(n);
            }
            // (Several that are heard of at once: nobody knows more than when the last was over.)
            if i == last || g.ends.is_some() {
                let worked = ms(now.saturating_duration_since(self.works.unwrap_or(g.sent)));
                self.works = Some(now);
                self.worked += worked;
                if last == 0 && matches!(g.what, What::Pictures(_)) && worked > 0.0 && worked < MOST {
                    nears(&mut self.pictures, worked, 0.1);
                    COUNTS[7].fetch_add((worked * 1000.0) as u64, Relaxed);
                }
            }
            if let Some(frame) = g.ends {
                self.frame(frame, now);
                ended = true;
            }
        }
        match self.row.front() {
            Some(next) => self.margin = self.margin.min(ms(now.saturating_duration_since(next.sent))),
            None => (self.works, self.stands) = (None, Some(now)),
        }
        ended
    }

    /// The last that was given was the last of `frame`. Whether the card is through with it already.
    fn whole(&mut self, frame: u64) -> bool {
        let given = self.given.take();
        if let Some(f) = self.frames.iter_mut().find(|f| f.n == frame) {
            f.given = given;
        }
        match (self.row.back_mut(), self.stands) {
            // (A frame that gave the card nothing has no end of its own there.)
            (Some(g), _) if given.is_some() && g.ends.is_none() => {
                g.ends = Some(frame);
                false
            }
            (None, Some(since)) if given.is_some() => {
                self.frame(frame, since);
                true
            }
            _ => false,
        }
    }

    /// The card was through with `frame` at `now`.
    fn frame(&mut self, frame: u64, now: Instant) {
        let (worked, stood) = (std::mem::take(&mut self.worked), std::mem::take(&mut self.stood));
        let margin = std::mem::replace(&mut self.margin, f64::MAX);
        let since = self.last.map(|(_, at)| ms(now.saturating_duration_since(at)));
        let pause = worked > PAUSE || since.is_some_and(|since| since > PAUSE);
        // (Frames that no tick made, as while the game loads, have numbers too, and later ones than some that are still to come. They say nothing here.)
        let place = self.frames.iter().position(|f| f.n == frame);
        if pause || place.is_none() {
            if pause {
                self.forgets();
            }
            return;
        }
        // (Those before it never came.)
        self.frames.drain(..place.unwrap_or(0));
        let Some(this) = self.frames.pop_front() else { return };
        self.last = Some((frame, now));
        if self.seen >= FIRST && since.is_some_and(|since| since > HITCH.max(2.0 * self.period)) {
            // (Several one after the other are no hitch: it is slow now.)
            self.hitches += 1;
            if self.hitches >= 4 {
                self.forgets();
            }
            return;
        }
        self.hitches = 0;
        if let Some(since) = since.filter(|&since| since > 1.0) {
            self.periods.push(since);
            let usual = self.periods.of_hundred(50);
            nears(&mut self.period, if self.periods.n >= 4 { since.clamp(0.8 * usual, 1.25 * usual) } else { since }, 0.125);
        } else if self.period == 0.0 && worked > 1.0 {
            self.period = worked;
        }
        COUNTS[5].fetch_add(now.saturating_duration_since(this.began).as_micros() as u64, Relaxed);
        self.learns(&this, now, stood, margin);
        self.seen = self.seen.saturating_add(1);
        for (count, ms) in COUNTS.iter().zip([0.001, worked, stood]) {
            count.fetch_add((ms * 1000.0) as u64, Relaxed);
        }
    }

    /// All that was learned is of another time.
    fn forgets(&mut self) {
        let new = Depth::new();
        (self.last, self.stands, self.periods, self.ways) = (None, None, new.periods, new.ways);
        (self.period, self.way, self.span, self.pictures, self.uneven, self.floor) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        (self.depth, self.lead, self.changed, self.stand) = (new.depth, new.lead, None, None);
        (self.seen, self.unheld, self.hitches) = (0, 0, 0);
    }

    fn learns(&mut self, f: &Frame, now: Instant, stood: f64, margin: f64) {
        if let Some((first, last)) = f.given {
            // (What it lay there is the thread's that draws: a tick that began later would have had it as soon.)
            let way = (ms(last.saturating_duration_since(f.began)) - f.waited).clamp(0.0, FARTHEST);
            // (Behind a hitch there are frames that lay there for as long.)
            let usual = self.ways.of_hundred(50);
            let way = if self.ways.n >= 4 && usual > 0.0 { way.clamp(0.5 * usual, 1.5 * usual) } else { way };
            self.ways.push(way);
            nears(&mut self.way, way, 0.1);
            nears(&mut self.span, ms(last.saturating_duration_since(first)).min(FARTHEST), 0.1);
        }
        self.uneven = if self.ways.n >= 8 { (self.ways.of_hundred(90) - self.ways.of_hundred(50)).clamp(0.0, 8.0) } else { 0.0 };
        if !self.lean {
            self.floor = self.floor.max(0.0);
        }
        let mut more = None;
        if f.held < HELD {
            // (A tick that nobody held began as soon as it could: the processor is what is slow.)
            self.unheld = self.unheld.saturating_add(1);
            if self.unheld >= 60 {
                self.floor = (self.floor - 0.1).max(self.floor.min(0.0));
            }
        } else if self.seen >= FIRST && !self.limited {
            self.unheld = 0;
            if self.lean {
                self.floor = (self.floor + FOLLOWS * (stood.min(STOOD_MOST) - STANDS)).clamp(BELOW, FLOOR);
                COUNTS[6].fetch_add((stood > STANDS).into(), Relaxed);
            }
            let new = !self.lean && self.changed.is_none_or(|at| f.began >= at);
            if new && stood >= STOOD {
                let again = self.stand.is_some_and(|before| f.n.saturating_sub(before) <= 16);
                let by = if again { stood.clamp(0.8, 4.0) } else { (0.5 * stood).clamp(0.4, 2.0) };
                (more, self.stand) = (Some(by), Some(f.n));
                self.adds(by, now);
            } else if new && margin < NEARLY {
                self.adds((0.25 * (NEARLY - margin)).clamp(0.05, 0.4), now);
            } else if !self.lean && stood < STOOD && margin >= NEARLY {
                self.floor = (self.floor - GOES).max(0.0);
            }
        }
        let pause = (self.period - self.span).max(0.0) + CUSHION + 0.5 * self.uneven;
        let tail = (SHARE * self.period + 0.6 * self.uneven + 0.5 * self.pictures).max(LEAST);
        let deep = if self.lean { (pause + self.floor).max(LEAN_LEAST) } else { pause.max(tail) + self.floor };
        self.depth = deep.min(self.cap * self.period);
        let to = (self.way + self.depth).min(FARTHEST);
        self.lead = match more {
            _ if self.seen < FIRST => to,
            Some(by) => self.lead.max((self.lead + by).min(to)),
            None => self.lead + (to - self.lead).clamp(-DOWN, UP),
        };
    }

    fn adds(&mut self, by: f64, now: Instant) {
        (self.floor, self.changed) = ((self.floor + by).min(FLOOR), Some(now));
        COUNTS[6].fetch_add(1, Relaxed);
    }

    /// The longest a tick may wait now.
    fn most(&self) -> Duration {
        if self.seen >= FIRST && self.period > 1.0 && !self.limited { time((MOST_OF * self.period).min(MOST)) } else { Duration::ZERO }
    }

    /// How long the tick of `frame` is still to wait.
    fn left(&self, frame: u64, now: Instant) -> Duration {
        let Some((_, at)) = self.last else { return Duration::ZERO };
        if self.seen < FIRST || self.period <= 1.0 || self.limited || ms(now.saturating_duration_since(at)) > PAUSE {
            return Duration::ZERO;
        }
        // (The card has those of the frames that began, and this one behind them.)
        let ahead = (self.frames.iter().filter(|f| f.n < frame).count() + 1).min(5);
        let from = ahead as f64 * self.period - self.lead;
        if from <= 0.0 { Duration::ZERO } else { (at + time(from)).saturating_duration_since(now) }
    }
}

// ---- The wait ------------------------------------------------------------------------------------------------------------------------------

/// What a waiting tick sleeps on: a time, or that the card came to the end of a frame.
struct Waker {
    timer: HANDLE,
    news: HANDLE,
}

// SAFETY: handles of the process, never closed.
unsafe impl Send for Waker {}
// SAFETY: as above.
unsafe impl Sync for Waker {}

static WAKER: OnceLock<Option<Waker>> = OnceLock::new();

impl Waker {
    fn new() -> Option<Waker> {
        // SAFETY: plain creations.
        unsafe {
            let timer = CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0).ok()?;
            Some(Waker { timer, news: CreateEventW(None, false, false, None).ok()? })
        }
    }

    /// Sleeps so long, or until there is news. Whether there was.
    fn sleeps(&self, long: Duration) -> Option<bool> {
        // (In steps of 100 nanoseconds, and below nought: from now on.)
        let due = -i64::try_from(long.as_nanos() / 100).ok()?;
        // SAFETY: handles of ours; the time is there for the call.
        unsafe {
            SetWaitableTimer(self.timer, &due, 0, None, None, false).ok()?;
            Some(WaitForMultipleObjects(&[self.news, self.timer], false, 1000) == WAIT_OBJECT_0)
        }
    }
}

fn news() {
    if let Some(Some(waker)) = WAKER.get() {
        // SAFETY: an event of ours. (With nobody waiting the next wait ends at once and asks again.)
        let _ = unsafe { SetEvent(waker.news) };
    }
}

fn waits_for(left: Duration) {
    let began = Instant::now();
    if let Some(long) = left.checked_sub(AWAKE) {
        match WAKER.get_or_init(Waker::new).as_ref().and_then(|waker| waker.sleeps(long)) {
            Some(true) => return,
            Some(false) => {}
            None => std::thread::sleep(long),
        }
    }
    while began.elapsed() < left {
        std::hint::spin_loop();
    }
}

// ---- What is told, as in [`super::lead`] ---------------------------------------------------------------------------------------------------

pub(super) fn sent(n: u64) {
    depth().sent(What::Batch(n), Instant::now());
}

pub(super) fn done(n: u64) {
    if depth().done(What::Batch(n), Instant::now()) {
        news();
    }
}

/// The list that makes pictures of ours went to the graphics queue, with signal `n` on `fence` behind it. (On the thread that gives it all else.)
pub(super) fn pictures(fence: &ID3D12Fence, n: u64) {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    static MADE: OnceLock<Option<mpsc::Sender<(ID3D12Fence, u64, u64)>>> = OnceLock::new();
    let number = NUMBER.fetch_add(1, Relaxed) + 1;
    depth().sent(What::Pictures(number), Instant::now());
    let made = MADE.get_or_init(|| {
        let (to, from) = mpsc::channel();
        let begun = std::thread::Builder::new().name("pc-lead".into()).spawn(move || watches(&from));
        // (Without it they are over with the next batch.)
        begun.inspect_err(|e| tracing::warn!("lead: nobody watches for the pictures we make: {e}")).ok().map(|_| to)
    });
    if let Some(made) = made {
        let _ = made.send((fence.clone(), n, number));
    }
}

/// Waits for the card, one list after the other.
fn watches(made: &mpsc::Receiver<(ID3D12Fence, u64, u64)>) {
    // SAFETY: this thread's own priority: that of the one that tells of the batches.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    while let Ok((fence, n, number)) = made.recv() {
        // SAFETY: a live fence. (Without an event the call itself waits; a card that is gone lets it go.)
        let through = unsafe {
            if fence.GetCompletedValue() < n && fence.SetEventOnCompletion(n, HANDLE::default()).is_err() {
                continue;
            }
            fence.GetCompletedValue()
        };
        if through != u64::MAX && depth().done(What::Pictures(number), Instant::now()) {
            news();
        }
    }
}

pub(super) fn whole(frame: u64) {
    if frame != 0 && depth().whole(frame) {
        news();
    }
}

pub(super) fn anew() {
    *depth() = Depth::new();
    news();
}

/// How long the last tick was held: its frame, and milliseconds.
static HELD_LAST: Mutex<(u64, f64)> = Mutex::new((0, 0.0));

pub(super) fn begins(frame: u64) {
    let (of, long) = *HELD_LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let mut d = depth();
    d.frames.push_back(Frame { n: frame, began: Instant::now(), built: None, waited: 0.0, held: if of == frame { long } else { 0.0 }, given: None });
    while d.frames.len() > 16 {
        d.frames.pop_front();
    }
}

pub(super) fn built(frame: u64) {
    if let Some(f) = depth().frames.iter_mut().find(|f| f.n == frame) {
        f.built = Some(Instant::now());
    }
}

pub(super) fn drawn(frame: u64) {
    let mut d = depth();
    let ended = d.ended;
    if let Some(f) = d.frames.iter_mut().find(|f| f.n == frame) {
        f.waited = f.built.zip(ended).map_or(0.0, |(built, ended)| ms(ended.saturating_duration_since(built)));
    }
}

pub(super) fn ended() {
    depth().ended = Some(Instant::now());
}

pub(super) fn waits(frame: u64) {
    let began = Instant::now();
    // (Asked before the lock: those have locks of their own.)
    let generated = super::generate::to_a_frame() > 0;
    let (frames, refresh, lean) = (super::frames::most(), super::refresh::interval() > 0 && !generated, lean() && !generated);
    let most = {
        let mut d = depth();
        d.limited = refresh || binds(frames, d.period, d.limited);
        d.lean = lean;
        d.most()
    };
    if most.is_zero() {
        return;
    }
    let until = began + most;
    loop {
        let now = Instant::now();
        let left = depth().left(frame, now).min(until.saturating_duration_since(now));
        if left <= NEAR {
            break;
        }
        waits_for(left);
    }
    let waited = began.elapsed();
    *HELD_LAST.lock().unwrap_or_else(PoisonError::into_inner) = (frame, ms(waited));
    let before = {
        let d = depth();
        (d.lead - d.period).max(0.0)
    };
    COUNTS[3].fetch_add(waited.as_micros() as u64, Relaxed);
    COUNTS[4].fetch_add((before * 1000.0) as u64, Relaxed);
}

pub(super) fn line() -> Option<String> {
    let [frames, worked, stood, waited, before, own, more, ours] = COUNTS.each_ref().map(|c| c.swap(0, Relaxed));
    let each = |us: u64| us as f64 / 1000.0 / frames.max(1) as f64;
    let d = depth();
    (frames > 0).then(|| {
        format!(
            "lead: {frames} frames; in each the card worked {:.1} ms and stood {:.2}, its tick waited {:.1} ms and began {:.1} ms before the card was through with the one before, and {:.1} ms before it was through with its own; by depth: {:.1} ms are to lie in front of the card ({:.1} for having stood, the way uneven by {:.1}), more was added {more} times; {:.1} ms of the work was on pictures of ours",
            each(worked),
            each(stood),
            each(waited),
            each(before),
            each(own),
            d.depth,
            d.floor,
            d.uneven,
            each(ours)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn begun(n: u64, began: Instant, held: f64) -> Frame {
        Frame { n, began, built: None, waited: 0.0, held, given: None }
    }

    #[test]
    fn our_own_lead_lets_go_while_pictures_are_made_and_the_rule_by_name_does_not() {
        // By name, by our own lead, with pictures of ours: whether this rule holds.
        for (by_word, by_own, pictures, is) in [
            (false, false, false, false),
            (false, true, false, true),
            (false, true, true, false),
            (true, false, true, true),
            (true, true, true, true),
        ] {
            assert_eq!(holds(by_word, by_own, pictures), is, "{by_word} {by_own} {pictures}");
        }
        // It is switched off and on again in play, and is as before each time.
        assert_eq!([false, true, false, true].map(|pictures| holds(false, true, pictures)), [true, false, true, false]);
    }

    /// Frames of 14.4 ms and pictures of 1.6 behind them, whose lists come 4 ms late in every tenth and 8 in every twenty-fifth: the card hardly ever stands,
    /// and a tick does not begin earlier than it needs for that.
    #[test]
    fn a_card_whose_lists_come_unevenly_hardly_stands() {
        let start = Instant::now();
        let at = |ms: f64| start + time(ms);
        let mut d = Depth::new();
        let (mut tick, mut card, mut batch, mut from, mut stood) = (0.0f64, 0.0f64, 0u64, 0.0, 0.0);
        // What happens when: 0 a batch is sent, 1 done, 2 pictures are sent, 3 done, 4 the frame is whole.
        let mut coming: Vec<(f64, u8, u64)> = Vec::new();
        for f in 1..=300u64 {
            let came = tick;
            let most = ms(d.most());
            loop {
                coming.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                let past = coming.partition_point(|e| e.0 <= tick);
                for (t, what, n) in coming.drain(..past) {
                    match what {
                        0 => d.sent(What::Batch(n), at(t)),
                        1 => _ = d.done(What::Batch(n), at(t)),
                        2 => d.sent(What::Pictures(n), at(t)),
                        3 => _ = d.done(What::Pictures(n), at(t)),
                        _ => _ = d.whole(n),
                    }
                }
                let left = ms(d.left(f, at(tick))).min((came + most - tick).max(0.0));
                if left <= 0.1 {
                    break;
                }
                tick += left.min(0.5);
            }
            d.frames.push_back(begun(f, at(tick), tick - came));
            let late = if f % 25 == 0 { 8.0 } else if f % 10 == 0 { 4.0 } else { 0.0 };
            for (after, takes) in [(13.0, 5.0), (17.0 + late * 0.5, 5.0), (21.0 + late, 4.4)] {
                batch += 1;
                let sent = tick + after;
                stood += if f > 100 { f64::max(sent - card, 0.0) } else { 0.0 };
                card = card.max(sent) + takes;
                coming.extend([(sent, 0, batch), (card, 1, batch)]);
            }
            let sent = tick + 22.0 + late;
            stood += if f > 100 { f64::max(sent - card, 0.0) } else { 0.0 };
            card = card.max(sent) + 1.6;
            coming.extend([(sent, 2, f), (sent + 0.01, 4, f), (card, 3, f)]);
            if f == 100 {
                from = card;
            }
            tick += 12.8;
        }
        let each = (card - from) / 200.0;
        assert!(each < 16.3 && stood / 200.0 < 0.15 && d.lead < 40.0, "{each} ms a frame, it stood {} in each, a lead of {}", stood / 200.0, d.lead);
    }

    /// Two threads tell of one queue: pictures that are heard of behind the next batch are over with that, and once.
    #[test]
    fn pictures_that_are_heard_of_late_are_no_time_the_card_stood() {
        let start = Instant::now();
        let at = |ms: f64| start + time(ms);
        let mut d = Depth::new();
        d.frames.push_back(begun(1, at(0.0), 2.0));
        d.sent(What::Batch(1), at(10.0));
        d.sent(What::Pictures(1), at(15.0));
        assert!(!d.whole(1));
        d.sent(What::Batch(2), at(20.0));
        assert!(d.done(What::Batch(2), at(28.0)));
        assert_eq!((d.last.map(|l| l.0), d.stood), (Some(1), 0.0));
        assert!(!d.done(What::Pictures(1), at(29.0)));
    }

    #[test]
    fn nothing_is_learned_of_a_hitch_and_all_begins_anew_behind_a_pause() {
        let start = Instant::now();
        let at = |ms: f64| start + time(ms);
        let mut d = Depth::new();
        let one = |d: &mut Depth, n: u64, sent: f64, done: f64| {
            d.frames.push_back(begun(n, at(sent - 10.0), 2.0));
            d.sent(What::Batch(n), at(sent));
            d.whole(n);
            d.done(What::Batch(n), at(done));
        };
        (1..=25u64).for_each(|n| one(&mut d, n, n as f64 * 16.0 - 10.0, n as f64 * 16.0));
        let before = (d.period, d.floor);
        one(&mut d, 26, 410.0, 470.0);
        assert_eq!((d.period, d.floor, d.last.map(|l| l.0)), (before.0, before.1, Some(26)));
        assert!(d.seen >= FIRST);
        one(&mut d, 27, 760.0, 775.0);
        assert_eq!((d.seen, d.left(28, at(780.0)), d.most()), (0, Duration::ZERO, Duration::ZERO));
        assert_eq!((d.period, d.floor, d.periods.n, d.ways.n), (0.0, 0.0, 0, 0));
        // Slow for good is no hitch.
        (0..25u64).for_each(|n| one(&mut d, 30 + n, 1000.0 + n as f64 * 16.0, 1010.0 + n as f64 * 16.0));
        assert!((d.period - 16.0).abs() < 0.5, "{}", d.period);
        (0..25u64).for_each(|n| one(&mut d, 60 + n, 1500.0 + n as f64 * 100.0, 1590.0 + n as f64 * 100.0));
        assert!((d.period - 100.0).abs() < 1.0, "{}", d.period);
    }

    /// A present that no tick made has a later number than two frames that are still to come: those count all the same.
    #[test]
    fn a_frame_no_tick_made_takes_nothing_from_those_that_come() {
        let start = Instant::now();
        let at = |ms: f64| start + time(ms);
        let mut d = Depth::new();
        d.frames.extend([begun(100, at(0.0), 2.0), begun(101, at(16.0), 2.0)]);
        for (batch, frame) in [(1, 102), (2, 100), (3, 101)] {
            d.sent(What::Batch(batch), at(10.0 + batch as f64 * 16.0));
            d.whole(frame);
            assert!(d.done(What::Batch(batch), at(20.0 + batch as f64 * 16.0)));
        }
        assert_eq!((d.seen, d.last.map(|l| l.0), d.frames.len()), (2, Some(101), 0));
    }

    /// What the card is given in several calls under one signal goes to the last of them, a frame without work leaves the end of the one before alone, and
    /// pictures that are heard of first count for all that ran before them.
    #[test]
    fn what_one_frame_gave_is_told_from_the_next() {
        let start = Instant::now();
        let at = |ms: f64| start + time(ms);
        let mut d = Depth::new();
        d.frames.push_back(begun(1, at(-0.0), 2.0));
        d.sent(What::Batch(1), at(0.0));
        d.sent(What::Batch(1), at(8.0));
        d.whole(1);
        assert_eq!(d.frames[0].given, Some((at(0.0), at(8.0))));
        d.whole(2);
        d.sent(What::Pictures(1), at(9.0));
        assert!(d.done(What::Pictures(1), at(17.0)));
        assert_eq!((d.last.map(|l| l.0), d.period.round()), (Some(1), 17.0));
    }

    #[test]
    fn a_limit_of_the_frame_rate_is_no_reason_for_more() {
        assert_eq!([(Some(40), 25.0, false), (Some(40), 26.0, false), (Some(40), 26.0, true), (Some(60), 25.0, false), (None, 25.0, true)].map(|(most, period, was)| binds(most, period, was)), [true, true, false, false, false]);
        let start = Instant::now();
        let at = |ms: f64| start + time(ms);
        let mut d = Depth { limited: true, ..Depth::new() };
        for n in 1..=40u64 {
            d.frames.push_back(begun(n, at(n as f64 * 25.0 - 12.0), 2.0));
            d.sent(What::Batch(n), at(n as f64 * 25.0));
            d.whole(n);
            d.done(What::Batch(n), at(n as f64 * 25.0 + 10.0));
        }
        assert_eq!((d.floor, d.most(), d.left(41, at(1011.0))), (0.0, Duration::ZERO, Duration::ZERO));
    }

    /// The card stands because the processor is slow: beginning sooner is not to be had.
    #[test]
    fn where_no_tick_was_held_nothing_is_added() {
        let start = Instant::now();
        let at = |ms: f64| start + time(ms);
        for (held, more) in [(0.0, false), (3.0, true)] {
            let mut d = Depth { seen: FIRST, ..Depth::new() };
            for (n, [began, sent, done]) in [(1, [0.0, 10.0, 20.0]), (2, [15.0, 25.0, 35.0])] {
                d.frames.push_back(begun(n, at(began), held));
                d.sent(What::Batch(n), at(sent));
                d.whole(n);
                assert!(d.done(What::Batch(n), at(done)));
            }
            assert_eq!(d.floor > 0.0, more, "{held}: {}", d.floor);
        }
    }

    #[test]
    fn how_deep_it_may_be_can_be_said_and_has_bounds() {
        assert_eq!([None, Some(""), Some("x"), Some("NaN")].map(cap_of), [CAP; 4]);
        assert_eq!([Some("0.9"), Some(" 9 "), Some("0")].map(cap_of), [0.9, 2.0, 0.6]);
    }

    /// Without generated pictures (19 ms GPU frame, 10 ms spread-out lists and uneven spikes): the card stays fed and `pictures` stays 0.
    #[test]
    fn without_generated_pictures_a_card_stays_fed() {
        let start = Instant::now();
        let at = |ms: f64| start + time(ms);
        let mut d = Depth::new();
        let (mut tick, mut card, mut batch, mut from, mut stood) = (0.0f64, 0.0f64, 0u64, 0.0, 0.0);
        let mut coming: Vec<(f64, u8, u64)> = Vec::new();
        for f in 1..=300u64 {
            let came = tick;
            let most = ms(d.most());
            loop {
                coming.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                let past = coming.partition_point(|e| e.0 <= tick);
                for (t, what, n) in coming.drain(..past) {
                    match what {
                        0 => d.sent(What::Batch(n), at(t)),
                        1 => _ = d.done(What::Batch(n), at(t)),
                        _ => _ = d.whole(n),
                    }
                }
                let left = ms(d.left(f, at(tick))).min((came + most - tick).max(0.0));
                if left <= 0.1 {
                    break;
                }
                tick += left.min(0.5);
            }
            d.frames.push_back(begun(f, at(tick), tick - came));
            let late = if f % 25 == 0 { 6.0 } else if f % 10 == 0 { 3.0 } else { 0.0 };
            for (after, takes) in [(5.0, 6.0), (9.0 + late * 0.5, 6.5), (13.0 + late, 6.5)] {
                batch += 1;
                let sent = tick + after;
                stood += if f > 100 { f64::max(sent - card, 0.0) } else { 0.0 };
                card = card.max(sent) + takes;
                coming.extend([(sent, 0, batch), (card, 1, batch)]);
            }
            coming.push((tick + 13.0 + late + 0.01, 2, f));
            if f == 100 {
                from = card;
            }
            tick += 12.0;
        }
        let each = (card - from) / 200.0;
        assert!(each < 19.3 && stood / 200.0 < 0.15 && d.pictures == 0.0 && d.lead < 45.0, "{each} ms a frame, stood {}, lead {}", stood / 200.0, d.lead);
    }

    /// 900 frames of 19 ms whose lists come late now and then: how long one takes, and from its tick to its end on the card.
    fn uneven_frames(lean: bool) -> (f64, f64) {
        let start = Instant::now();
        let at = |ms: f64| start + time(ms);
        let mut d = Depth { lean, ..Depth::new() };
        let (mut tick, mut card, mut batch, mut from, mut age) = (0.0f64, 0.0f64, 0u64, 0.0, 0.0);
        let mut coming: Vec<(f64, u8, u64)> = Vec::new();
        for f in 1..=900u64 {
            let came = tick;
            let most = ms(d.most());
            loop {
                coming.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                let past = coming.partition_point(|e| e.0 <= tick);
                for (t, what, n) in coming.drain(..past) {
                    match what {
                        0 => d.sent(What::Batch(n), at(t)),
                        1 => _ = d.done(What::Batch(n), at(t)),
                        _ => _ = d.whole(n),
                    }
                }
                let left = ms(d.left(f, at(tick))).min((came + most - tick).max(0.0));
                if left <= 0.1 {
                    break;
                }
                tick += left.min(0.5);
            }
            d.frames.push_back(begun(f, at(tick), tick - came));
            let late = if f % 25 == 0 { 6.0 } else if f % 10 == 0 { 3.0 } else { 0.0 };
            for (after, takes) in [(5.0, 6.0), (9.0 + late * 0.5, 6.5), (13.0 + late, 6.5)] {
                batch += 1;
                let sent = tick + after;
                card = card.max(sent) + takes;
                coming.extend([(sent, 0, batch), (card, 1, batch)]);
            }
            coming.push((tick + 13.0 + late + 0.01, 2, f));
            if f == 300 {
                from = card;
            } else if f > 300 {
                age += card - tick;
            }
            tick += 12.0;
        }
        ((card - from) / 600.0, age / 600.0)
    }

    #[test]
    fn a_lean_lead_sees_the_player_sooner_and_costs_hardly_anything() {
        let ((frame, age), (lean_frame, lean_age)) = (uneven_frames(false), uneven_frames(true));
        assert!(lean_frame < frame + 0.15 && lean_age < age - 0.5, "{frame} ms a frame and {age} from tick to end; lean {lean_frame} and {lean_age}");
    }

    /// What the lean rule took away below the pause is not kept by the other one, and a slow processor does not bring it back.
    #[test]
    fn a_floor_below_nought_is_the_lean_rules_alone() {
        let now = Instant::now();
        let f = begun(1, now, 0.0);
        let mut d = Depth { lean: true, floor: -2.0, unheld: 100, seen: FIRST, period: 16.0, ..Depth::new() };
        d.learns(&f, now, 0.0, 5.0);
        assert_eq!(d.floor, -2.0);
        d.lean = false;
        d.learns(&f, now, 0.0, 5.0);
        assert_eq!(d.floor, 0.0);
    }

    #[test]
    fn so_many_of_a_hundred() {
        let mut last = Last::<4>::new();
        assert_eq!(last.of_hundred(50), 0.0);
        [5.0, 1.0, 9.0, 3.0, 7.0].iter().for_each(|&x| last.push(x));
        assert_eq!([0, 50, 100].map(|part| last.of_hundred(part)), [1.0, 3.0, 9.0]);
    }
}
