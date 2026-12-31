//! "Quicker controls" (`quicker_controls`, `XIAOHU_NATIVE_QUICKER_CONTROLS=1`, off): while we make pictures between the engine's, its tick waits until the card's queue has
//! drained to a target, so what the player does is read as late as it can be. By our own account, which needs no driver: the same on every card and
//! for every generator of ours. From Classic's `reflex/hold.rs` and `reflex/start.rs` (GPL-3.0-or-later).
//!
//! * [`rule`]: when a tick may begin, from the card's own ends of frames.
//! * [`limit`]: where a limit of the frame rate binds, the tick is kept in step with the flip instead. With one generated picture to a frame and where the
//!   present goes past the screen's refresh, as in Classic; `XIAOHU_NATIVE_LIMIT_AT_TICK=0` leaves it out.
//! * [`guard`]: whose tick it is. In a cutscene, a menu, a load, under a fade and shortly behind them it is the title's own, and nothing holds it.
//! * [`forecast`]: "Neural forecast" (`neural_forecast`, `XIAOHU_NATIVE_NEURAL_FORECAST=1`, off): a small network ([`net`]) says when the card will be done
//!   with the frame of the coming tick. The rule asks it only while it was nearer lately than the rule's own sum; what it learns here ([`learns`]) is in
//!   memory only, and forgotten at every load, cutscene and menu. Nothing is saved and nothing sent.
//!
//! Both can be turned on and off while the game runs. Each time it begins anew, with nothing learned.
//!
//! **One holds a tick, never two.** With the switch on this stands in the place of [`super::lead`], which is asked for no wait then. Where the driver holds
//! the ticks ([`super::antilag`]), or Streamline or Intel's library makes the pictures, this holds none. (NVIDIA's own low latency mode is off while we
//! make pictures: [`super::reflex`].)
//!
//! It is told of a frame by the places Reflex's numbers go through, with numbers of its own, for on a card that is not NVIDIA's there are no others:
//! [`before_tick`], [`frame_built`], [`frame_posted`], [`submit_begin`], [`lists_sent`], [`sent`] and, from a thread of its own, the card's end of it.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock, PoisonError, mpsc};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D12::ID3D12Fence;
use windows::Win32::System::Threading::*;

#[path = "hold/forecast.rs"]
mod forecast;
#[path = "hold/guard.rs"]
mod guard;
#[path = "hold/learns.rs"]
mod learns;
#[path = "hold/limit.rs"]
mod limit;
#[path = "hold/net.rs"]
mod net;
#[path = "hold/rule.rs"]
mod rule;

use forecast::Forecast;
use guard::Guard;
use limit::{Flip, Posted, Start};
use rule::{Chain, Hold, STOOD_US, Step, Why};

/// The player wants it; and the network's say in it.
static ON: AtomicBool = AtomicBool::new(false);
static NEURAL: AtomicBool = AtomicBool::new(false);

#[inline]
pub(super) fn on() -> bool {
    ON.load(Relaxed)
}

/// The setting: at the start, and whenever it changes.
pub(crate) fn ask(on: bool) {
    if ON.load(Relaxed) == on {
        return;
    }
    if on {
        begins_anew();
    }
    ON.store(on, Release);
    tracing::info!("quicker controls: {}", if on { "on: while we make pictures between the engine's, its tick waits for the card" } else { "off" });
    // (A tick that waits is let go.)
    news();
}

/// What was learned before counts for nothing, and what the card was given meanwhile nobody saw.
fn begins_anew() {
    *held(&HOLD) = Hold::new();
    *held(&START) = Start::new();
    *held(&POSTED) = Posted::new();
    *held(&CARD) = Card::new();
    *held(&GUARD) = Guard::default();
    UNSTARTED.store(false, Relaxed);
}

/// The setting of the network, which works for the one above and does nothing without it.
pub(crate) fn ask_neural(on: bool) {
    if NEURAL.swap(on, Relaxed) != on {
        tracing::info!("neural forecast: {}", if on { "on: it has to be nearer than the rule before a tick goes by it" } else { "off" });
    }
}

fn limit_wanted() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| std::env::var("XIAOHU_NATIVE_LIMIT_AT_TICK").map_or(true, |v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")))
}

/// Microseconds since some moment before the first call. (Never nought.)
fn now_us() -> u64 {
    static BEGAN: LazyLock<Instant> = LazyLock::new(Instant::now);
    BEGAN.elapsed().as_micros() as u64 + 1_000_000
}

fn us_of(at: Instant) -> u64 {
    let (now, us) = (Instant::now(), now_us());
    if at >= now { us + at.duration_since(now).as_micros() as u64 } else { us.saturating_sub(now.duration_since(at).as_micros() as u64) }
}

fn held<T>(lock: &'static Mutex<T>) -> MutexGuard<'static, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

// (None of these is held while anything else is locked or waited for.)
static CHAIN: Mutex<Chain> = Mutex::new(Chain::new());
static HOLD: LazyLock<Mutex<Hold>> = LazyLock::new(|| Mutex::new(Hold::new()));
static START: LazyLock<Mutex<Start>> = LazyLock::new(|| Mutex::new(Start::new()));
static POSTED: Mutex<Posted> = Mutex::new(Posted::new());
static CARD: Mutex<Card> = Mutex::new(Card::new());
static GUARD: LazyLock<Mutex<Guard>> = LazyLock::new(|| Mutex::new(Guard::default()));

// ---- What the card has in front of it ------------------------------------------------------------------------------------------------------

/// Something the graphics queue was given, whose end a signal says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Given {
    /// Lists of the engine's, up to that signal of the queue's.
    Lists(u64),
    /// The list that makes a frame's pictures, by the present's signal behind it.
    Pictures(u64),
}

/// The graphics queue: what it works on one after the other, and since when it has nothing.
#[derive(Debug)]
struct Card {
    works: std::collections::VecDeque<Given>,
    /// When it was through with the last of it; 0: never yet.
    done: u64,
    /// How long it stood since somebody asked.
    stood: u64,
}

impl Card {
    /// More than this is never on its way: what there is would be of something that went wrong.
    const MOST: usize = 256;

    const fn new() -> Card {
        Card { works: std::collections::VecDeque::new(), done: 0, stood: 0 }
    }

    fn given(&mut self, what: Given, now: u64) {
        // (What a batch waits for in the middle does not make it two.)
        if self.works.back() == Some(&what) {
            return;
        }
        if self.works.is_empty() && self.done != 0 {
            self.stood += now.saturating_sub(self.done);
        }
        self.works.push_back(what);
        if self.works.len() > Card::MOST {
            self.works.clear();
        }
    }

    fn through(&mut self, what: Given, now: u64) {
        // (All it was given before that is over too.)
        let Some(i) = self.works.iter().position(|w| *w == what) else { return };
        self.works.drain(..=i);
        if self.works.is_empty() {
            self.done = now;
        }
    }

    /// Since when it has nothing to do; none: it works.
    fn idle(&self) -> Option<u64> {
        (self.works.is_empty() && self.done != 0).then_some(self.done)
    }
}

/// The lists of the frame that goes out now, for the network.
static LISTS: AtomicU32 = AtomicU32::new(0);

/// `lists` lists of the engine's go to the graphics queue, whose end will be its signal `n`.
#[inline]
pub(super) fn lists_sent(n: u64, lists: usize) {
    if !on() {
        return;
    }
    LISTS.fetch_add(lists as u32, Relaxed);
    let now = now_us();
    held(&CARD).given(Given::Lists(n), now);
    if UNSTARTED.load(Relaxed) && UNSTARTED.swap(false, AcqRel) {
        let number = held(&CHAIN).submitting;
        held(&HOLD).started(number, now);
    }
}

/// The card is through with signal `n` of the graphics queue.
#[inline]
pub(super) fn lists_done(n: u64) {
    if on() {
        held(&CARD).through(Given::Lists(n), now_us());
    }
}

// ---- A frame's way -------------------------------------------------------------------------------------------------------------------------
// (The numbers are given with the switch off too: turned on in the middle, it would otherwise not know how many frames are on their way.)

/// The thread that feeds the card is in a frame whose first work has not gone out.
static UNSTARTED: AtomicBool = AtomicBool::new(false);
/// A tick runs.
static IN_TICK: AtomicBool = AtomicBool::new(false);

/// The tick's thread has built its frame. (Outside of a tick nothing: the loading screen's.)
pub(super) fn frame_built() {
    if IN_TICK.load(Relaxed) {
        held(&CHAIN).built();
    }
}

pub(super) fn tick_ends() {
    IN_TICK.store(false, Relaxed);
}

/// The engine's thread that draws begins a frame; `token`: 0 for a new one.
pub(super) fn frame_posted(token: u64) {
    let number = {
        let mut chain = held(&CHAIN);
        chain.posted(token);
        chain.posted.back().copied().unwrap_or(0)
    };
    if token == 0 && on() {
        held(&POSTED).post(number, now_us());
    }
}

/// The thread that feeds the card begins a frame.
pub(super) fn submit_begin() {
    let number = {
        let mut chain = held(&CHAIN);
        chain.submit_begins();
        chain.submitting
    };
    if !on() {
        return;
    }
    LISTS.store(0, Relaxed);
    held(&POSTED).begin(number, now_us());
    UNSTARTED.store(true, Release);
}

/// The engine's wait for a flip is over: it came for it at `came`, the clock's time for that was `due`, and flips are `every` apart.
pub(super) fn flipped(came: Instant, due: Instant, every: Duration) {
    if !on() || !limit_acts() {
        return;
    }
    let number = held(&CHAIN).submitting;
    let ready = held(&POSTED).ready;
    let done = held(&CARD).idle();
    let flip = Flip { number, came: us_of(came), due: us_of(due), now: now_us(), done, ready };
    held(&START).flipped(flip, every.as_micros() as u64);
}

/// A frame's end that the card has not reached yet.
struct End {
    fence: ID3D12Fence,
    n: u64,
    number: u64,
}

/// The list that makes a frame's pictures has gone to the graphics queue, with signal `n` on `fence` behind it. Nothing of the frame but the showing comes
/// after it. `render`: the size the engine drew it in. (On the thread that feeds the card.)
pub(super) fn sent(fence: &ID3D12Fence, n: u64, render: [u32; 2]) {
    if !on() {
        return;
    }
    let now = now_us();
    let stood = {
        let mut card = held(&CARD);
        card.given(Given::Pictures(n), now);
        std::mem::take(&mut card.stood)
    };
    let number = std::mem::take(&mut held(&CHAIN).submitting);
    {
        let mut hold = held(&HOLD);
        hold.sent(number, now, stood);
        if let Some(forecast) = &mut hold.forecast {
            forecast.renders_at(u64::from(render[0]) << 32 | u64::from(render[1]));
            forecast.sent(number, now, LISTS.load(Relaxed));
        }
    }
    if stood >= STOOD_US {
        news();
    }
    static ENDS: OnceLock<Option<mpsc::Sender<End>>> = OnceLock::new();
    let ends = ENDS.get_or_init(|| {
        let (to, from) = mpsc::channel();
        let begun = std::thread::Builder::new().name("pc-hold".into()).spawn(move || watches(&from));
        begun.inspect_err(|e| tracing::warn!("quicker controls: no thread watches the card, and no tick waits: {e}")).ok().map(|_| to)
    });
    if let Some(ends) = ends {
        let _ = ends.send(End { fence: fence.clone(), n, number });
    }
}

/// Waits for the card, one end after the other.
fn watches(ends: &mpsc::Receiver<End>) {
    // SAFETY: this thread's own priority. (A tick of the game waits for what it says.)
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    while let Ok(End { fence, n, number }) = ends.recv() {
        // SAFETY: a live fence. (Without an event the call itself waits; a card that is gone lets it go.)
        let done = unsafe {
            if fence.GetCompletedValue() < n && fence.SetEventOnCompletion(n, HANDLE::default()).is_err() {
                continue;
            }
            fence.GetCompletedValue()
        };
        if done == u64::MAX {
            continue;
        }
        let now = now_us();
        held(&CARD).through(Given::Pictures(n), now);
        if number != 0 {
            held(&HOLD).landed(number, now);
            news();
        }
    }
}

// ---- Whether a tick may be held ------------------------------------------------------------------------------------------------------------

/// The last present went past the screen's refresh; and nobody saw the window.
static PAST_REFRESH: AtomicBool = AtomicBool::new(false);
static HIDDEN: AtomicBool = AtomicBool::new(false);

/// After a present.
#[inline]
pub(super) fn window_shown(past_refresh: bool, hidden: bool) {
    PAST_REFRESH.store(past_refresh, Relaxed);
    HIDDEN.store(hidden, Relaxed);
}

/// How many pictures we make to each of the engine's frames. (Not Streamline, and not Intel's library.)
fn made() -> u32 {
    if super::reflex::ours_generates() { super::generate::to_a_frame() } else { 0 }
}

/// The tick that begins is the title's own: a menu, a cutscene, a load. (Nobody looks while we make no pictures: then none is held anyway.)
fn titles_own() -> bool {
    if made() == 0 {
        return false;
    }
    let seen = guard::look();
    guard::note(seen.own);
    held(&GUARD).step(seen, now_us())
}

/// The target now, or why there is none. `own`: the tick is the title's; `held`: a hold is under way.
fn asked(period: u64, own: bool, held: bool) -> Result<u64, Why> {
    let made = made();
    if made == 0 {
        return Err(Why::NoFrames);
    }
    if own {
        return Err(Why::Titles);
    }
    if HIDDEN.load(Relaxed) {
        return Err(Why::Hidden);
    }
    if super::antilag::is_active() {
        return Err(Why::Another);
    }
    let cap = super::frames::most().filter(|&n| n > 0).map(|n| 1_000_000 / u64::from(n));
    let waits_for_screen = !PAST_REFRESH.load(Relaxed);
    let binds = rule::cap_binds(cap, period, held) || waits_for_screen && rule::screen_binds(super::outputrate::here().unwrap_or(0.0), made + 1, period, held);
    if binds { Err(Why::Limit) } else { Ok(rule::share(period)) }
}

/// Whether the tick is kept in step with a limit's flips now.
fn limit_acts() -> bool {
    limit_wanted() && made() == 1 && PAST_REFRESH.load(Relaxed) && !super::antilag::is_active()
}

// ---- The wait ------------------------------------------------------------------------------------------------------------------------------

/// What a waiting tick sleeps on: a time, or [`news`].
struct Waker {
    timer: HANDLE,
    news: HANDLE,
}

// SAFETY: handles of the process, never closed.
unsafe impl Send for Waker {}
// SAFETY: as above.
unsafe impl Sync for Waker {}

static WAKER: OnceLock<Option<Waker>> = OnceLock::new();
/// The end of a wait is not slept: Windows wakes a thread somewhat late.
const AWAKE: Duration = Duration::from_micros(600);

impl Waker {
    fn new() -> Option<Waker> {
        // SAFETY: plain creations.
        unsafe {
            let timer = CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0).ok()?;
            Some(Waker { timer, news: CreateEventW(None, false, false, None).ok()? })
        }
    }

    /// Sleeps so long, or until there is news. Whether there was.
    fn sleeps(&self, time: Duration) -> Option<bool> {
        // (In steps of 100 nanoseconds, and below nought: from now on.)
        let due = -i64::try_from(time.as_nanos() / 100).ok()?;
        // SAFETY: handles of ours; the time is there for the call.
        unsafe {
            SetWaitableTimer(self.timer, &due, 0, None, None, false).ok()?;
            Some(WaitForMultipleObjects(&[self.news, self.timer], false, 1000) == WAIT_OBJECT_0)
        }
    }
}

/// What a waiting tick goes by has changed: it asks the rule again. (With none waiting the next wait ends at once and is asked for again.)
fn news() {
    if let Some(Some(waker)) = WAKER.get() {
        // SAFETY: an event of ours.
        let _ = unsafe { SetEvent(waker.news) };
    }
}

/// Waits until `at` or, if `wakes`, until there is [`news`].
fn wait(at: u64, wakes: bool) {
    let left = || Duration::from_micros(at.saturating_sub(now_us()));
    if let Some(sleeps) = left().checked_sub(AWAKE) {
        let waker = if wakes { WAKER.get_or_init(Waker::new).as_ref() } else { None };
        match waker.and_then(|waker| waker.sleeps(sleeps)) {
            Some(true) => return,
            Some(false) => {}
            None => std::thread::sleep(sleeps),
        }
    }
    while !left().is_zero() {
        std::hint::spin_loop();
    }
}

/// The game's thread, right before a tick: returns when it is to begin. To be called for every tick, whoever holds it: the frames' numbers begin here.
pub(super) fn before_tick() {
    let number = held(&CHAIN).tick();
    IN_TICK.store(true, Relaxed);
    if !on() {
        return;
    }
    let own = titles_own();
    keeps_step(number, own);
    waits_for_card(number, own);
}

/// For a limit of the frame rate.
fn keeps_step(number: u64, own: bool) {
    if !limit_acts() {
        held(&START).rest();
        return;
    }
    let came = now_us();
    let until = held(&START).until(number, came, own);
    if until > came {
        wait(until, false);
    }
    held(&START).ticked(number, now_us(), came);
}

/// For the card's queue.
fn waits_for_card(number: u64, own: bool) {
    let arrived = now_us();
    let (period, under, has_network) = {
        let hold = held(&HOLD);
        (hold.period, hold.lead != 0, hold.forecast.is_some())
    };
    // (Asked without our lock: it takes others. And the network is read without it, which is a millisecond's work, once.)
    let asked = asked(period, own, under);
    let neural = NEURAL.load(Relaxed);
    let network = if neural && !has_network && asked.is_ok() { network() } else { None };
    {
        let mut hold = held(&HOLD);
        if !neural {
            hold.forecast = None;
        } else if network.is_some() {
            hold.forecast = network;
        }
        hold.arrive(arrived, asked);
    }
    loop {
        let now = now_us();
        let Some(latest) = rule::latest(arrived, now) else { break };
        // (Since it began to wait.)
        let why = if made() == 0 {
            Some(Why::NoFrames)
        } else if !own && guard::began() || !on() {
            Some(Why::Titles)
        } else {
            None
        };
        if let Some(why) = why {
            held(&HOLD).let_go(why, now);
            break;
        }
        let step = held(&HOLD).step(now, number, arrived);
        match step {
            Step::Go => break,
            Step::Until(at) => wait(at.min(latest), true),
        }
    }
    held(&HOLD).ticked(number, now_us(), arrived);
}

/// The network, with nothing remembered.
fn network() -> Option<Box<Forecast>> {
    match Forecast::new() {
        Ok(forecast) => Some(Box::new(forecast)),
        Err(why) => {
            NEURAL.store(false, Relaxed);
            tracing::warn!("neural forecast: off, its file is no use: {why}");
            None
        }
    }
}

/// For the log's figures: none while it is off or nothing was generated.
pub(super) fn line() -> Option<String> {
    if !on() {
        return None;
    }
    let rule = {
        let mut hold = held(&HOLD);
        let window = std::mem::take(&mut hold.window);
        rule::text(&hold, &window).map(|text| match &mut hold.forecast {
            Some(forecast) => format!("{text}; neural forecast: {}", forecast.says()),
            None => text,
        })
    };
    let own = guard::why().map(|why| format!("a tick was the game's own lately for {why}"));
    let limit = {
        let mut start = held(&START);
        let window = std::mem::take(&mut start.window);
        start.text(&window)
    };
    let said: Vec<_> = rule.into_iter().chain(limit).chain(own).collect();
    (!said.is_empty()).then(|| said.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_stands_between_the_end_of_all_it_had_and_what_it_is_given_next() {
        use Given::*;
        let mut card = Card::new();
        assert_eq!(card.idle(), None, "nothing is known of it");
        card.given(Lists(1), 1_000);
        // The same batch goes on behind a wait in its middle.
        card.given(Lists(1), 1_500);
        card.given(Lists(2), 2_000);
        card.given(Pictures(1), 2_500);
        card.through(Lists(1), 3_000);
        assert_eq!((card.works.len(), card.idle(), card.stood), (2, None, 0));
        // An end that nobody saw goes along with the next.
        card.through(Pictures(1), 5_000);
        assert_eq!((card.works.len(), card.idle()), (0, Some(5_000)));
        card.through(Lists(2), 5_100);
        assert_eq!(card.idle(), Some(5_000));
        card.given(Lists(3), 7_000);
        assert_eq!((std::mem::take(&mut card.stood), card.idle()), (2_000, None));
        card.given(Lists(4), 9_000);
        assert_eq!(card.stood, 0);
    }

    #[test]
    fn a_wait_ends_at_its_time_or_with_news() {
        let took = |us: u64, wakes| {
            let began = Instant::now();
            wait(now_us() + us, wakes);
            began.elapsed()
        };
        // (Our clock has whole microseconds: the one it began in has gone by in part.)
        assert!(took(4_000, false) >= Duration::from_micros(3_999));
        assert!(took(4_000, true) >= Duration::from_micros(3_900));
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(5));
            news();
        });
        assert!(took(2_000_000, true) < Duration::from_secs(1));
        // A time that is gone is no wait.
        assert!(took(0, true) < Duration::from_millis(1));
    }

    #[test]
    fn a_moment_is_the_same_in_both_clocks() {
        let now = Instant::now();
        let [before, after] = [now.checked_sub(Duration::from_millis(3)).unwrap_or(now), now + Duration::from_millis(5)].map(us_of);
        assert!((7_900..8_300).contains(&(after - before)), "{}", after - before);
    }

    /// The frames' numbers go on whether or not the switch is on, and turned on it begins with nothing learned. (Other tests may use the same counts.)
    #[test]
    fn the_numbers_go_on_and_what_was_learned_does_not() {
        let ticks = || {
            before_tick();
            frame_built();
            tick_ends();
            held(&CHAIN).tick()
        };
        let first = ticks();
        assert!(ticks() > first);
        held(&HOLD).period = 20_000;
        held(&CARD).given(Given::Pictures(u64::MAX), 1);
        begins_anew();
        assert_eq!(held(&HOLD).period, 0);
        assert!(!held(&CARD).works.contains(&Given::Pictures(u64::MAX)));
    }

    #[test]
    fn the_networks_file_is_read() {
        assert!(network().is_some());
    }
}
