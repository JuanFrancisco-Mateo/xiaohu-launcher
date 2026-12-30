//! When a tick of the game may begin, so that what the player does is read as late as it can be and the card still never runs dry.
//!
//! NVIDIA's own sleep lets a frame's first lists arrive as the card gets through with the frame before. But this engine's lists come over some ten
//! milliseconds, and the card is faster with the first of them than the processor is with the last: it stood for a sixth of each frame in the city. Here
//! the frame begins sooner by a lead ([`Lead::lead`]) that is as long as it takes for the card to have its next lists always, but no longer than a frame may
//! take until the card is through with it ([`LIMIT`]).
//!
//! How early the lists were is known from the batches of lists on the graphics queue: when one was given to it, and when the one before was done.
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError, mpsc};
use std::time::{Duration, Instant};

use super::lead_depth;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D12::ID3D12Fence;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};

/// The lead goes to where a frame's lists are there this much before the card wants them (milliseconds), and so many times what that varies by; by this
/// part of what is missing with each frame, and never farther than so much. (While pictures of ours are made `XIAOHU_NATIVE_LEAD_EARLY` says another
/// [`EARLY`], 0 to 5: with more of it the card stands less, and what the player does is seen later.)
const EARLY: f64 = 0.3;
const SPREADS: f64 = 1.25;
const STEP: f64 = 0.15;
const FARTHEST: f64 = 100.0;
/// A frame may take so many times what lies between two of them, on average, from its tick's beginning until the card is through with it: the card stands
/// rather than that what the player does is seen later still. With the driver's sleep it was 1.6 to 1.8 times, more where the processor has more to do;
/// a fixed time was too short there, and too long elsewhere. With `XIAOHU_NATIVE_REFLEX_LEAD=1`, the ceiling also keeps at least [`FLOOR`] ms above one
/// frame's cadence so 45-100+ FPS cards are not choked below the engine's fixed tick + recording pipeline.
const LIMIT: f64 = 1.75;
const FLOOR: f64 = 28.0;
/// Under a frame-rate cap, keep up to this much cushion (ms) between tick completion (`built`) and batch 0 submission (`first`).
const CAP_CUSHION: f64 = 10.0;
/// The same while we make pictures between the engine's: they are made behind each frame, and one takes about twice what lies between two by itself. With
/// the limit above the lead only ever fell, stayed at nought, and the card stood for two to four milliseconds in every frame (RTX 4070, 2x).
/// `XIAOHU_NATIVE_LEAD_LIMIT`: another one, 1 to 4.
const LIMIT_GENERATED: f64 = 2.5;
/// The lead gives way to that slowly, by this part of what is too much on average: one long frame is no reason for the next ones to begin late.
const GIVES: f64 = 0.01;
// (It also grows by no more than this part of the room there is, but gives back up to [`STEP`] of what a frame had too much. So where lists come unevenly it
// is too short most of the time, and the card stands. `XIAOHU_NATIVE_LEAD_GROWS=1` has it grow by [`STEP`] too while pictures of ours are made: the card
// stands less, and what the player does is seen later. Off until a run has shown both.)
/// When the card will be through with a frame is reckoned from those before it, and put right by this part of what it was wrong by. Whole, one long frame
/// came back as a late tick and as another long frame three frames on, again and again.
const PUT_RIGHT: f64 = 0.25;
/// Ticks begin as far apart as the card works on a frame on average, and a tick is moved from there by this part of what it would have to be: without that
/// they came 24 to 32 milliseconds apart where the driver's sleep has them come 28, and every long gap between two was a long frame.
const PULL: f64 = 0.25;
/// So many frames' time too late is a pause. (One frame's was too little: a late tick alone makes that much, and it began anew.)
const PAUSE: f64 = 4.0;
/// The thread that draws was still at the frame before if one that is built waits longer for it, in milliseconds.
const AT_ONCE: f64 = 0.2;
/// No tick waits longer than this, whatever was expected.
const MOST: Duration = Duration::from_millis(60);
/// Slept in pieces of this, for what is known of the card changes meanwhile.
const PIECE: Duration = Duration::from_millis(2);
/// What is left of a wait that is not worth sleeping for.
const NEAR: Duration = Duration::from_micros(300);

struct Batch {
    n: u64,
    sent: Instant,
    /// The last one of a frame: its number.
    ends: Option<u64>,
}

/// Times in milliseconds.
struct Lead {
    batches: VecDeque<Batch>,
    /// When the last batch the card is through with was given to it.
    sent: Option<Instant>,
    /// When the card was through with the last batch, and what it worked and stood since the last frame's end.
    done: Option<Instant>,
    worked: f64,
    stood: f64,
    /// When the first lists of the frame the card works on were given to it, that of the frame before, whether a frame-rate cap held it, and how long after its tick's beginning that is on average.
    first: Option<Instant>,
    prev_first: Option<Instant>,
    capped: bool,
    ready: f64,
    /// How long a frame takes from its tick's beginning until the card is through with it, on average.
    took: f64,
    /// What lies between two frames on the card, on average.
    each: f64,
    /// The last frame the card is through with, and when it was, as reckoned ([`PUT_RIGHT`]).
    last: Option<(u64, Instant)>,
    /// How long the card works on a frame, on average.
    work: f64,
    /// How long before the card is through with one frame the next one's tick begins.
    lead: f64,
    /// By how much this frame's lists were there before the card wanted them, at the least (below nought: it stood); that on average, and how far it is
    /// from that on average.
    early: f64,
    usual: f64,
    spread: f64,
    /// How long a frame may take: [`LIMIT`], or [`LIMIT_GENERATED`]; and how early its lists are to be there ([`EARLY`]).
    limit: f64,
    wanted: f64,
    /// By what part of the room it grows ([`grows`]).
    grows: f64,
    /// The frames on their way.
    frames: VecDeque<Frame>,
    /// When the thread that draws was through with the last one.
    ended: Option<Instant>,
}

struct Frame {
    n: u64,
    began: Instant,
    built: Option<Instant>,
    /// How long it lay there built while the thread that draws was still at the one before.
    waited: f64,
}

impl Frame {
    /// How much later it could have begun and been as soon on the screen, if its lists were `early` before the card wanted them (milliseconds): what it
    /// waited for the thread that draws comes on top, and where that is the slowest of all the card stands whatever a tick does.
    /// `dry`: a card that stood counts even so. (That thread is seldom the slowest of all: one long frame has the next one wait, and with ticks that all began
    /// sooner it would have been through sooner. `XIAOHU_NATIVE_LEAD_GROWS=1`.)
    fn spare(&self, early: f64, dry: bool) -> f64 {
        if self.waited > AT_ONCE && !(dry && early < 0.0) { self.waited + early.max(0.0) } else { early }
    }
}

static LEAD: Mutex<Lead> = Mutex::new(Lead::new(8.0));

/// Since the last line: frames, and in microseconds what the card worked and stood in them, how long ticks waited, the leads, and how long a frame took
/// from its tick's beginning until the card was through with it; and the frames after which the lead would have grown but for the limit.
/// At last what of the card's work was on pictures of ours, where that is told ([`pictures`]).
static COUNTS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];

/// The limit under generation, as `said` has it.
fn generated(said: Option<&str>) -> f64 {
    said.and_then(|text| text.trim().parse::<f64>().ok()).filter(|n| n.is_finite()).map_or(LIMIT_GENERATED, |n| n.clamp(1.0, 4.0))
}

fn early(said: Option<&str>) -> f64 {
    said.and_then(|text| text.trim().parse::<f64>().ok()).filter(|n| n.is_finite()).map_or(EARLY, |n| n.clamp(0.0, 5.0))
}

/// How early lists are to be there now.
fn wanted() -> f64 {
    static GENERATED: OnceLock<f64> = OnceLock::new();
    if !super::reflex::ours_generates() {
        return EARLY;
    }
    *GENERATED.get_or_init(|| early(std::env::var("XIAOHU_NATIVE_LEAD_EARLY").ok().as_deref()))
}

/// The limit that counts now.
fn limit() -> f64 {
    static GENERATED: OnceLock<f64> = OnceLock::new();
    if !super::reflex::ours_generates() {
        return LIMIT;
    }
    *GENERATED.get_or_init(|| generated(std::env::var("XIAOHU_NATIVE_LEAD_LIMIT").ok().as_deref()))
}

fn lead() -> MutexGuard<'static, Lead> {
    LEAD.lock().unwrap_or_else(PoisonError::into_inner)
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// The lead would grow by `step` for the card to have its lists always. It does only as far as frames take less than they may (`room`, below nought: they
/// take longer), but is not made shorter than what the driver's own sleep has too: that the first lists are there as the card is through with the frame
/// before (`least` from the lead as it is). `grows`: by this part of the room at the most.
fn limited(step: f64, room: f64, least: f64, grows: f64) -> f64 {
    step.min(if room > 0.0 { grows * room } else { GIVES * room.max(least.min(0.0)) })
}

/// By what part of the room the lead grows now.
fn grows() -> f64 {
    static FAST: OnceLock<bool> = OnceLock::new();
    let fast = super::reflex::ours_generates() && *FAST.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_LEAD_GROWS"));
    if fast { STEP } else { GIVES }
}

/// When the card was through with a frame, that it was at `now` and with the one before at `before`; a pause ([`PAUSE`]) is not put right in steps.
fn reckoned(before: Instant, now: Instant, work: f64) -> Instant {
    let off = ms(now.saturating_duration_since(before)) - work;
    if off >= PAUSE * work { now } else { before + Duration::from_secs_f64((work + off * PUT_RIGHT) / 1000.0) }
}

/// A tick should wait `left` for the card and `even` for the ticks to be as far apart as the card needs for a frame (`each`; below nought: that is gone
/// by). What is a frame off is no matter of pace. (Not as far apart as frames are: a tick that is late once would make all after it late.)
fn evened(left: f64, even: f64, each: f64) -> f64 {
    if (left - even).abs() >= each { left } else { (even + (left - even) * PULL).max(0.0) }
}

impl Lead {
    const fn new(lead: f64) -> Lead {
        Lead {
            batches: VecDeque::new(),
            sent: None,
            done: None,
            worked: 0.0,
            stood: 0.0,
            first: None,
            prev_first: None,
            capped: false,
            ready: 0.0,
            took: 0.0,
            each: 0.0,
            last: None,
            work: 0.0,
            lead,
            early: f64::MAX,
            usual: 0.0,
            spread: 0.0,
            limit: LIMIT,
            wanted: EARLY,
            grows: GIVES,
            frames: VecDeque::new(),
            ended: None,
        }
    }

    fn sent(&mut self, n: u64, now: Instant) {
        // (What a batch waits for in the middle does not make it two.)
        if self.batches.back().is_none_or(|b| b.n < n) {
            self.batches.push_back(Batch { n, sent: now, ends: None });
        }
    }

    fn done(&mut self, n: u64, now: Instant, cap: Duration, floor: f64) {
        while let Some(b) = self.batches.pop_front_if(|b| b.n <= n) {
            let before = self.done.unwrap_or(b.sent);
            let is_first = self.first.is_none();
            if is_first {
                self.first = Some(b.sent);
                // Under a frame-rate cap (`Pace` holds the draw thread until `prev_first + cap`), starting ticks earlier cannot cure mid-frame
                // recording gaps after `Pace` releases; only whether batch 0 met `prev_first + cap` matters.
                let capped_due = (!cap.is_zero()).then_some(()).and_then(|()| self.prev_first.map(|p| p + cap)).filter(|&due| due > before);
                self.capped = capped_due.is_some();
                let batch_early = if let Some(due) = capped_due {
                    let target = self.wanted + SPREADS * self.spread;
                    target + ms(due.saturating_duration_since(b.sent)) - ms(b.sent.saturating_duration_since(due))
                } else {
                    ms(before.saturating_duration_since(b.sent)) - ms(b.sent.saturating_duration_since(before))
                };
                self.early = self.early.min(batch_early);
            } else if !self.capped {
                self.early = self.early.min(ms(before.saturating_duration_since(b.sent)) - ms(b.sent.saturating_duration_since(before)));
            }
            self.stood += ms(b.sent.saturating_duration_since(before));
            self.worked += ms(now.saturating_duration_since(before.max(b.sent)));
            (self.sent, self.done) = (Some(b.sent), Some(now));
            if let Some(frame) = b.ends {
                self.frame(frame, now, cap, floor);
            }
        }
    }

    /// The card is through at `now` with pictures of ours, given to it at `sent` behind a frame's last lists: it did not stand meanwhile, and lists that came
    /// before their end were there in time. (What it stood before they came is no matter of a lead: the next frame's lists come behind them in any case.)
    /// How long it worked on them.
    fn pictures(&mut self, sent: Instant, now: Instant) -> f64 {
        // (Another thread tells of the batches. Lists behind them were heard of first: then it is too late to tell. Lists before them were not yet: it is too
        // early, and the card worked on those as well.)
        if self.sent.is_some_and(|last| last > sent) || self.batches.front().is_some_and(|b| b.sent <= sent) {
            return 0.0;
        }
        let Some(before) = self.done.filter(|&before| before < now) else { return 0.0 };
        let worked = ms(now.saturating_duration_since(before.max(sent)));
        self.stood += ms(sent.saturating_duration_since(before));
        self.worked += worked;
        self.done = Some(now);
        worked
    }

    /// The last batch given was the last of `frame`.
    fn whole(&mut self, frame: u64, cap: Duration, floor: f64) {
        match (self.batches.back_mut(), self.done) {
            (Some(b), _) => b.ends = Some(frame),
            // (The card can be through with all of a frame before it is handed over: what makes the pictures between frames takes its time on the thread that
            // draws. Not counted, such a frame was one more to wait for: the next tick began a whole frame late, the card stood, and that made the next one.)
            (None, Some(done)) if self.first.is_some() => self.frame(frame, done, cap, floor),
            _ => {}
        }
    }

    fn frame(&mut self, frame: u64, now: Instant, cap: Duration, floor: f64) {
        let (worked, stood) = (std::mem::take(&mut self.worked), std::mem::take(&mut self.stood));
        let mut early = std::mem::replace(&mut self.early, f64::MAX);
        let first = self.first.take();
        let capped = std::mem::take(&mut self.capped);
        self.prev_first = first;
        // (Those of frames that never came.)
        while self.frames.pop_front_if(|f| f.n < frame).is_some() {}
        if let Some(f) = self.frames.pop_front_if(|f| f.n == frame) {
            if capped {
                // Under a frame-rate cap, `Pace` sits between `posting()` and batch 0 submission (`first`), so regulate `first - built` toward
                // `cushion` from both sides: ticks neither run far ahead of `Pace` nor ride zero headroom where tick jitter misses `Pace`'s deadline.
                if let (Some(built), Some(first)) = (f.built, first) {
                    let target = self.wanted + SPREADS * self.spread;
                    let sat = ms(first.saturating_duration_since(built));
                    let cushion = (0.30 * ms(cap)).clamp(5.0, CAP_CUSHION);
                    let cap_early = target + (sat - cushion);
                    early = if early >= target { cap_early } else { early.min(cap_early) };
                }
            } else {
                early = f.spare(early, self.grows > GIVES);
            }
            let took = now.saturating_duration_since(f.began);
            self.took = if self.took == 0.0 { ms(took).min(FARTHEST) } else { self.took + (ms(took).min(FARTHEST) - self.took) * 0.1 };
            if let Some(first) = first {
                self.ready += (ms(first.saturating_duration_since(f.began)).min(FARTHEST) - self.ready) * 0.1;
            }
            COUNTS[5].fetch_add(took.as_micros() as u64, Relaxed);
        }
        // (Not a picture of the loading screen, and not a pause.)
        if worked > 500.0 {
            return;
        }
        self.work = if self.work == 0.0 { worked } else { self.work + (worked - self.work) * 0.125 };
        self.each = if self.each == 0.0 { worked + stood } else { self.each + ((worked + stood).min(FARTHEST) - self.each) * 0.05 };
        self.spread += ((early - self.usual).abs().min(10.0) - self.spread) * 0.05;
        self.usual += (early - self.usual) * 0.1;
        let period = self.work.max(ms(cap));
        let ceiling = (self.limit * self.each).max(self.each + floor);
        let wrong = self.wanted + SPREADS * self.spread - early;
        let wished = STEP * wrong.clamp(-self.work, self.work);
        let step = limited(wished, ceiling - self.took, self.ready - self.lead, self.grows);
        if wished > 0.0 && step <= 0.0 {
            COUNTS[6].fetch_add(1, Relaxed);
        }
        self.lead = (self.lead + step).clamp(0.0, FARTHEST);
        self.last = Some((frame, self.last.map_or(now, |(_, before)| reckoned(before, now, period))));
        for (count, us) in COUNTS.iter().zip([0.001, worked, stood]) {
            count.fetch_add((us * 1000.0) as u64, Relaxed);
        }
    }

    /// How long the tick of `frame` is still to wait, at a pace that is even ([`PULL`]).
    fn even(&self, frame: u64, now: Instant, cap: Duration) -> Duration {
        let left = self.left(frame, now, cap);
        let period = self.work.max(ms(cap));
        let Some(before) = self.frames.back().map(|f| ms(now.saturating_duration_since(f.began))) else { return left };
        Duration::from_secs_f64(evened(ms(left), period - before, period) / 1000.0)
    }

    /// How long the tick of `frame` would have to wait for the card alone (and any active frame-rate cap).
    fn left(&self, frame: u64, now: Instant, cap: Duration) -> Duration {
        let Some((last, at)) = self.last else { return Duration::ZERO };
        let period = self.work.max(ms(cap));
        let idle_gap = period - self.work;
        let before = frame.saturating_sub(last + 1).min(4) as f64;
        if before == 0.0 && idle_gap <= 0.0 {
            return Duration::ZERO;
        }
        let needed = at + Duration::from_secs_f64((before * period + idle_gap) / 1000.0);
        needed.saturating_duration_since(now).saturating_sub(Duration::from_secs_f64(self.lead / 1000.0))
    }
}

fn cap_now() -> Duration {
    if super::reflex::lead_always() { super::frames::cap_period() } else { Duration::ZERO }
}

fn floor_now() -> f64 {
    if super::reflex::lead_always() { FLOOR } else { 0.0 }
}

/// Lists go to the graphics queue whose end will be its signal `n`.
pub(super) fn sent(n: u64) {
    if lead_depth::on() {
        return lead_depth::sent(n);
    }
    lead().sent(n, Instant::now());
}

/// The card is through with signal `n` of the graphics queue.
pub(super) fn done(n: u64) {
    if lead_depth::on() {
        return lead_depth::done(n);
    }
    let mut l = lead();
    (l.limit, l.wanted, l.grows) = (limit(), wanted(), grows());
    l.done(n, Instant::now(), cap_now(), floor_now());
}

/// Whether [`Lead`] is told of the pictures we make behind a frame. They go to the same queue and are in none of its batches, so their time was one in which
/// the card stood, and lists that came meanwhile came late. (`XIAOHU_NATIVE_LEAD_PICTURES=1`; off until a run has shown what comes of it.)
fn counts_pictures() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_LEAD_PICTURES"))
}

/// The list that makes pictures of ours went to the graphics queue, with signal `n` on `fence` behind it.
pub(super) fn pictures(fence: &ID3D12Fence, n: u64) {
    if !super::reflex::ours() || super::hold::on() {
        return;
    }
    if lead_depth::on() {
        return lead_depth::pictures(fence, n);
    }
    if !counts_pictures() {
        return;
    }
    static MADE: OnceLock<Option<mpsc::Sender<(ID3D12Fence, u64, Instant)>>> = OnceLock::new();
    let made = MADE.get_or_init(|| {
        let (to, from) = mpsc::channel();
        let begun = std::thread::Builder::new().name("pc-lead".into()).spawn(move || watches(&from));
        begun.inspect_err(|e| tracing::warn!("lead: nobody watches for the pictures we make: {e}")).ok().map(|_| to)
    });
    if let Some(made) = made {
        let _ = made.send((fence.clone(), n, Instant::now()));
    }
}

/// Waits for the card, one list after the other.
fn watches(made: &mpsc::Receiver<(ID3D12Fence, u64, Instant)>) {
    // SAFETY: this thread's own priority: that of the one that tells of the batches.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    while let Ok((fence, n, sent)) = made.recv() {
        // SAFETY: a live fence. (Without an event the call itself waits; a card that is gone lets it go.)
        let done = unsafe {
            if fence.GetCompletedValue() < n && fence.SetEventOnCompletion(n, HANDLE::default()).is_err() {
                continue;
            }
            fence.GetCompletedValue()
        };
        if done != u64::MAX {
            let worked = lead().pictures(sent, Instant::now());
            COUNTS[7].fetch_add((worked * 1000.0) as u64, Relaxed);
        }
    }
}

/// Frame `frame` was given to the card whole.
pub(super) fn whole(frame: u64) {
    if lead_depth::on() {
        return lead_depth::whole(frame);
    }
    if frame == 0 {
        return;
    }
    let mut l = lead();
    (l.limit, l.wanted, l.grows) = (limit(), wanted(), grows());
    l.whole(frame, cap_now(), floor_now());
}

/// The mode was switched on or off: what is known is of another time.
pub(super) fn anew() {
    if lead_depth::on() {
        return lead_depth::anew();
    }
    *lead() = Lead::new(8.0);
}

/// The tick of `frame` begins now.
pub(super) fn begins(frame: u64) {
    if lead_depth::on() {
        return lead_depth::begins(frame);
    }
    let mut l = lead();
    l.frames.push_back(Frame { n: frame, began: Instant::now(), built: None, waited: 0.0 });
    while l.frames.len() > 16 {
        l.frames.pop_front();
    }
}

/// `frame` is built.
pub(super) fn built(frame: u64) {
    if lead_depth::on() {
        return lead_depth::built(frame);
    }
    if let Some(f) = lead().frames.iter_mut().find(|f| f.n == frame) {
        f.built = Some(Instant::now());
    }
}

/// The thread that draws begins with `frame`. (From when it was built until now is no measure of its wait: some of that time goes by for every frame.)
pub(super) fn drawn(frame: u64) {
    if lead_depth::on() {
        return lead_depth::drawn(frame);
    }
    let mut l = lead();
    let ended = l.ended;
    if let Some(f) = l.frames.iter_mut().find(|f| f.n == frame) {
        f.waited = f.built.zip(ended).map_or(0.0, |(built, ended)| ms(ended.saturating_duration_since(built)));
    }
}

/// The thread that draws is through with a frame.
pub(super) fn ended() {
    if lead_depth::on() {
        return lead_depth::ended();
    }
    lead().ended = Some(Instant::now());
}

/// Before the tick of `frame`: sleeps until it may begin.
pub(super) fn waits(frame: u64) {
    if lead_depth::on() {
        return lead_depth::waits(frame);
    }
    let began = Instant::now();
    let cap = cap_now();
    loop {
        let now = Instant::now();
        let left = lead().even(frame, now, cap);
        if left < NEAR || now.duration_since(began) > MOST {
            break;
        }
        std::thread::sleep(left.min(PIECE));
    }
    COUNTS[3].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
    COUNTS[4].fetch_add((lead().lead * 1000.0) as u64, Relaxed);
}

/// What was counted since the last line; none if there was nothing, or the wait is not ours.
pub(super) fn line() -> Option<String> {
    let active = super::reflex::ours() && super::reflex::lead_waits(super::hold::on(), super::reflex::ours_generates());
    if lead_depth::on() {
        return lead_depth::line().filter(|_| active);
    }
    let [frames, worked, stood, waited, leads, late, held, ours] = COUNTS.each_ref().map(|c| c.swap(0, Relaxed));
    let each = |us: u64| us as f64 / 1000.0 / frames.max(1) as f64;
    (frames > 0 && active).then(|| {
        format!(
            "lead: {frames} frames; in each the card worked {:.1} ms and stood {:.2}, its tick waited {:.1} ms and began {:.1} ms before the card was through with the one before, and {:.1} ms before it was through with its own; that may be {} times what lies between two frames, which kept the lead from growing after {held}",
            each(worked),
            each(stood),
            each(waited),
            each(leads),
            each(late),
            limit()
        ) + &if counts_pictures() { format!("; {:.1} ms of the work was on pictures of ours", each(ours)) } else { String::new() }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_long_frame_moves_what_is_reckoned_by_a_part_and_a_pause_by_all() {
        let start = Instant::now();
        let at = |ms: f64| start + Duration::from_secs_f64(ms / 1000.0);
        let is = |t: Instant, want: f64| assert!((ms(t.duration_since(start)) - want).abs() < 0.01, "{:?} for {want}", t.duration_since(start));
        is(reckoned(start, at(20.0), 20.0), 20.0);
        is(reckoned(start, at(28.0), 20.0), 22.0);
        is(reckoned(start, at(12.0), 20.0), 18.0);
        is(reckoned(start, at(48.0), 20.0), 27.0);
        is(reckoned(start, at(110.0), 20.0), 110.0);
    }

    #[test]
    fn frames_that_take_too_long_shorten_the_lead_down_to_what_the_driver_has() {
        // Room enough, and less than the card would like.
        assert_eq!(limited(0.5, 60.0, -20.0, GIVES), 0.5);
        assert_eq!(limited(0.5, 10.0, -20.0, GIVES), GIVES * 10.0);
        assert_eq!(limited(-0.5, 10.0, -20.0, GIVES), -0.5);
        // Too long: shorter, but no shorter than the driver's.
        assert_eq!(limited(0.5, -10.0, -20.0, GIVES), GIVES * -10.0);
        assert_eq!(limited(0.5, -40.0, -5.0, GIVES), GIVES * -5.0);
        assert_eq!(limited(0.5, -40.0, 5.0, GIVES), 0.0);
    }

    /// Lists that come 4 ms before the card wants them, and in every fourth frame 6 after: the card stands less where the lead grows as fast as it falls.
    #[test]
    fn a_lead_that_grows_as_fast_as_it_falls_leaves_the_card_standing_less() {
        let stands = |grows: f64| {
            let start = Instant::now();
            let at = |ms: f64| start + Duration::from_secs_f64(ms / 1000.0);
            let mut l = Lead { limit: LIMIT_GENERATED, grows, ..Lead::new(4.0) };
            let (mut free, mut stood) = (100.0, 0.0);
            for frame in 1..=600u64 {
                let sent = free - l.lead + if frame % 4 == 0 { 6.0 } else { -4.0 };
                l.frames.push_back(Frame { n: frame, began: at(free - l.lead - 20.0), built: None, waited: 0.0 });
                l.sent(frame, at(sent));
                stood += f64::max(sent - free, 0.0);
                free = f64::max(free, sent) + 15.0;
                l.done(frame, at(free), Duration::ZERO, 0.0);
                l.whole(frame, Duration::ZERO, 0.0);
            }
            (stood / 600.0, l.lead)
        };
        let ((before, short), (now, long)) = (stands(GIVES), stands(STEP));
        assert!(now < before && long > short, "{now} for {before}, a lead of {long} for {short}");
    }

    /// Frames as in a run with pictures of ours between them: the card works 15 ms on each and stands 2.4 before, and one takes 36 from its tick on.
    #[test]
    fn a_lead_that_fell_to_nought_grows_again_only_while_pictures_are_generated() {
        let start = Instant::now();
        let at = |ms: f64| start + Duration::from_secs_f64(ms / 1000.0);
        let goes = |l: &mut Lead, frames: std::ops::Range<u64>, took: f64| {
            for frame in frames {
                let sent = frame as f64 * 17.4 + 100.0;
                l.frames.push_back(Frame { n: frame, began: at(sent + 15.0 - took), built: None, waited: 0.0 });
                l.sent(frame, at(sent));
                l.done(frame, at(sent + 15.0), Duration::ZERO, 0.0);
                l.whole(frame, Duration::ZERO, 0.0);
            }
            l.lead
        };
        // As ever: it is over the limit, and there it stays.
        let mut l = Lead::new(0.0);
        assert_eq!(l.limit, LIMIT);
        assert_eq!(goes(&mut l, 1..400, 36.0), 0.0);
        assert!(l.took > LIMIT * l.each && l.took < LIMIT_GENERATED * l.each, "{} {}", l.took, l.each);
        // The same frames with pictures between.
        let mut l = Lead { limit: LIMIT_GENERATED, ..Lead::new(0.0) };
        let grown = goes(&mut l, 1..100, 36.0);
        assert!((2.0..12.0).contains(&grown), "{grown}");
        // It has an end there, too: frames that take longer than that let it grow no further.
        let most = goes(&mut l, 100..200, 50.0);
        assert!(goes(&mut l, 200..400, 50.0) <= most, "{most}");
    }

    /// Lists of 14 ms, behind them pictures of ours for 2, and the next frame's lists half a millisecond before those are done: the card never stands.
    #[test]
    fn the_card_does_not_stand_while_it_makes_pictures_of_ours() {
        let start = Instant::now();
        let at = |ms: f64| start + Duration::from_secs_f64(ms / 1000.0);
        let goes = |told: bool| {
            let mut l = Lead { limit: LIMIT_GENERATED, ..Lead::new(4.0) };
            let (mut worked, mut stood) = (0.0, 0.0);
            for frame in 1..=200u64 {
                let from = frame as f64 * 16.0;
                l.frames.push_back(Frame { n: frame, began: at(from - 10.0), built: None, waited: 0.0 });
                l.sent(frame, at(from - 0.5));
                l.done(frame, at(from + 14.0), Duration::ZERO, 0.0);
                (worked, stood) = (l.worked, l.stood);
                l.whole(frame, Duration::ZERO, 0.0);
                if told {
                    assert_eq!(l.pictures(at(from + 13.0), at(from + 16.0)).round(), 2.0);
                }
            }
            (worked, stood, l.usual, l.lead)
        };
        let near = |a: f64, b: f64| assert!((a - b).abs() < 0.01, "{a} for {b}");
        let (worked, stood, usual, lead) = goes(false);
        [(worked, 14.5), (stood, 1.5), (usual, -1.5)].iter().for_each(|&(a, b)| near(a, b));
        let (worked_told, stood_told, usual_told, lead_told) = goes(true);
        [(worked_told, 16.0), (stood_told, 0.0), (usual_told, 0.5)].iter().for_each(|&(a, b)| near(a, b));
        assert!(lead_told < lead, "no longer than it takes: {lead_told} {lead}");
    }

    /// They come late, as they do where making them takes the thread that draws its time: that the card stood for. And what is heard of too late changes nothing.
    #[test]
    fn what_the_card_stood_for_pictures_of_ours_is_counted_and_nothing_twice() {
        let start = Instant::now();
        let at = |ms: f64| start + Duration::from_secs_f64(ms / 1000.0);
        let mut l = Lead::new(4.0);
        assert_eq!(l.pictures(at(1.0), at(2.0)), 0.0, "nothing is known yet");
        l.sent(1, at(10.0));
        l.done(1, at(20.0), Duration::ZERO, 0.0);
        assert_eq!(l.pictures(at(23.0), at(25.0)).round(), 2.0);
        assert_eq!((l.worked.round(), l.stood.round()), (12.0, 3.0));
        assert_eq!(l.pictures(at(23.0), at(25.0)), 0.0);
        assert_eq!((l.worked.round(), l.stood.round()), (12.0, 3.0));
    }

    #[test]
    fn the_limit_under_generation_can_be_said_and_has_bounds() {
        assert_eq!([None, Some(""), Some("x"), Some("NaN")].map(generated), [LIMIT_GENERATED; 4]);
        assert_eq!([Some("1.75"), Some(" 2.25 "), Some("2.75"), Some("0.2"), Some("9")].map(generated), [1.75, 2.25, 2.75, 1.0, 4.0]);
        assert_eq!([None, Some("x"), Some("1.5"), Some("-1"), Some("9")].map(early), [EARLY, EARLY, 1.5, 0.0, 5.0]);
    }

    #[test]
    fn a_tick_is_moved_to_its_time_by_a_part_and_a_frame_off_by_all() {
        // In step; and the card wants it four sooner, or later.
        assert_eq!(evened(10.0, 10.0, 25.0), 10.0);
        assert_eq!(evened(6.0, 10.0, 25.0), 9.0);
        assert_eq!(evened(14.0, 10.0, 25.0), 11.0);
        // Its time in step is gone by.
        assert_eq!(evened(0.0, -8.0, 25.0), 0.0);
        // A pause.
        assert_eq!(evened(0.0, -30.0, 25.0), 0.0);
        assert_eq!(evened(40.0, 10.0, 25.0), 40.0);
    }

    /// Frames of three batches whose processor's part takes `ready` milliseconds from the tick on, on a card that works `work` on each.
    fn runs(ready: [f64; 3], work: [f64; 3], frames: u64) -> (f64, f64) {
        let start = Instant::now();
        let at = |ms: f64| start + Duration::from_secs_f64(ms / 1000.0);
        let mut l = Lead::new(0.0);
        let (mut tick, mut card, mut n, mut ends) = (0.0f64, 0.0f64, 0, Vec::new());
        for frame in 1..=frames {
            // What the card got through with until this tick is known to it; the wait is worked out anew as more is.
            loop {
                for &(n, t) in ends.iter().filter(|&&(_, t)| t <= tick) {
                    l.done(n, at(t), Duration::ZERO, 0.0);
                }
                ends.retain(|&(_, t)| t > tick);
                let left = ms(l.even(frame, at(tick), Duration::ZERO));
                if left < 0.3 {
                    break;
                }
                tick += left.min(2.0);
            }
            l.frames.push_back(Frame { n: frame, began: at(tick), built: None, waited: 0.0 });
            for k in 0..3 {
                n += 1;
                let sent = tick + ready[k];
                l.sent(n, at(sent));
                card = card.max(sent) + work[k];
                ends.push((n, card));
            }
            l.batches.back_mut().unwrap().ends = Some(frame);
            // (The next tick cannot begin before this one is over.)
            tick += ready[0];
        }
        (card / frames as f64, l.lead)
    }

    #[test]
    fn the_card_does_not_run_dry() {
        // The last lists are ready late: beginning as the card is through with the frame before would leave it standing for 8 ms.
        let (each, lead) = runs([4.0, 9.0, 16.0], [6.0, 6.0, 8.0], 400);
        assert!((20.0..21.0).contains(&each) && (3.0..9.0).contains(&lead), "{each} {lead}");
        // A card that is the slower one by far: the tick begins late.
        let (each, lead) = runs([2.0, 3.0, 4.0], [10.0, 20.0, 10.0], 400);
        assert!((40.0..41.5).contains(&each) && lead < 5.0, "{each} {lead}");
    }

    #[test]
    fn a_frame_the_card_is_through_with_before_it_is_handed_over_counts() {
        let start = Instant::now();
        let mut l = Lead::new(8.0);
        for frame in 1..=3 {
            let sent = start + frame as u32 * Duration::from_millis(33);
            l.frames.push_back(Frame { n: frame, began: sent - Duration::from_millis(10), built: None, waited: 0.0 });
            l.sent(frame, sent);
            l.done(frame, sent + Duration::from_millis(20), Duration::ZERO, 0.0);
            l.whole(frame, Duration::ZERO, 0.0);
            assert_eq!((l.last.unwrap().0, l.frames.len(), l.work.round(), l.took.round()), (frame, 0, 20.0, 30.0));
        }
        // Nothing was given to the card since: nothing is counted.
        l.whole(4, Duration::ZERO, 0.0);
        assert_eq!(l.last.unwrap().0, 3);
    }

    /// Frames built in 14 ms and drawn in 17, whose lists the card has 24 ms with; 11 ms after the last ones the frame is handed over with pictures of ours,
    /// which take the card 6 more. The tick of one frame stands for `stop` milliseconds. How far apart frames are a while after it, and the longest wait.
    fn after_a_stop(stop: f64) -> (f64, f64) {
        let start = Instant::now();
        let at = |ms: f64| start + Duration::from_secs_f64(ms / 1000.0);
        let mut l = Lead::new(8.0);
        // What happens when: lists are given (0), the card is through with them (1), a frame is handed over (2).
        let mut to_come: Vec<(f64, u8, u64)> = Vec::new();
        let (mut tick, mut card, mut n, mut handed, mut before, mut from, mut longest) = (0.0f64, 0.0f64, 0, 0.0f64, 0.0f64, 0.0, 0.0f64);
        for frame in 1..=400u64 {
            let began = tick;
            loop {
                to_come.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                let gone = to_come.partition_point(|e| e.0 <= tick);
                for (t, what, n) in to_come.drain(..gone) {
                    match what {
                        0 => l.sent(n, at(t)),
                        1 => l.done(n, at(t), Duration::ZERO, 0.0),
                        _ => l.whole(n, Duration::ZERO, 0.0),
                    }
                }
                let left = ms(l.even(frame, at(tick), Duration::ZERO));
                if left < 0.3 || tick - began > ms(MOST) {
                    break;
                }
                tick += left.min(2.0);
            }
            // (Frames are never as long as one another.)
            let uneven = |by: u64| [0.0, 2.6, 0.9, 1.7, 3.0, 0.4, 2.1][(frame * by % 7) as usize];
            let built = tick + 14.0 + uneven(1) + if frame == 100 { stop } else { 0.0 };
            l.frames.push_back(Frame { n: frame, began: at(tick), built: None, waited: (handed - built).max(0.0) });
            let draws = built.max(handed);
            let mut last = draws;
            for (after, work) in [(0.0, 7.0), (4.5, 7.0), (9.0, 6.0), (17.0, 4.0)] {
                n += 1;
                last = draws + after;
                card = card.max(last) + work;
                to_come.extend([(last, 0, n), (card, 1, n)]);
            }
            if frame > 200 {
                longest = longest.max(tick - began);
            }
            (before, handed) = (handed, last + 11.0 + uneven(3));
            to_come.push((handed, 2, frame));
            card = card.max(handed) + 6.0;
            // (No more than one built frame waits for the thread that draws.)
            tick = built.max(before);
            if frame == 200 {
                from = handed;
            }
        }
        ((handed - from) / 200.0, longest)
    }

    #[test]
    fn ticks_do_not_come_a_frame_late_again_and_again() {
        let (even, stopped) = (after_a_stop(0.0), after_a_stop(350.0));
        // (30 ms of the card's each. With frames left uncounted they were 59 and 65 ms apart, and a tick waited for up to 51.)
        assert!([even, stopped].iter().all(|&(each, wait)| each < 32.0 && wait < 25.0), "{even:?} {stopped:?}");
    }

    #[test]
    fn capped_frame_rate_keeps_lead_latency_and_pacing_even() {
        for initial_lead in [40.0, 1.0] {
            let start = Instant::now();
            let at = |ms: f64| start + Duration::from_secs_f64(ms / 1000.0);
            let cap = Duration::from_micros(33_333);
            let mut l = Lead::new(initial_lead);
            let (mut tick, mut card, mut next_pace, mut prev_draw, mut n, mut ends) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0u64, Vec::<(u64, f64)>::new());
            let (mut waits_sum, mut waits_n, mut max_interval) = (0.0, 0usize, 0.0f64);
            for frame in 1..=350u64 {
                let began = tick;
                loop {
                    for &(id, t) in ends.iter().filter(|&&(_, t)| t <= tick) {
                        l.done(id, at(t), cap, 0.0);
                    }
                    ends.retain(|&(_, t)| t > tick);
                    let left = ms(l.even(frame, at(tick), cap));
                    if left < 0.3 || tick - began > ms(MOST) {
                        break;
                    }
                    tick += left.min(2.0);
                }
                let jitter = [0.0, 3.2, 0.8, 4.8, 1.5, 2.4, 0.4][(frame % 7) as usize];
                let built = tick + 10.0 + jitter;
                let first_sent = (built + 3.0).max(next_pace);
                if frame > 200 {
                    waits_sum += tick - began;
                    waits_n += 1;
                    max_interval = max_interval.max(first_sent - prev_draw);
                }
                prev_draw = first_sent;
                next_pace = first_sent + 33.333;
                l.frames.push_back(Frame { n: frame, began: at(tick), built: Some(at(built)), waited: 0.0 });
                for (off, work) in [(0.0, 6.0), (4.0, 6.0), (15.0, 6.0)] {
                    n += 1;
                    let sent = first_sent + off;
                    l.sent(n, at(sent));
                    card = card.max(sent) + work;
                    ends.push((n, card));
                }
                l.batches.back_mut().unwrap().ends = Some(frame);
                tick = built;
            }
            let avg_wait = waits_sum / waits_n as f64;
            assert!(l.lead < 28.0, "init={initial_lead}: lead too high: {:.2} ms", l.lead);
            assert!(l.took < 46.0, "init={initial_lead}: latency too high: {:.2} ms", l.took);
            assert!(avg_wait > 15.0, "init={initial_lead}: ticks should sleep under 30 FPS cap, avg_wait={avg_wait:.2} ms");
            assert!(max_interval <= 33.4, "init={initial_lead}: missed cap pace, max_interval={max_interval:.2} ms");
        }
    }
}
