//! The decision of [`super`], by times in microseconds and nothing else. From Classic's `reflex/hold.rs` (GPL-3.0-or-later), with the rule that is on
//! there, and without what this program has no use for: the driver's sleep before ours (it is off while we make pictures), a pacer that puts pictures
//! between the engine's lists (they have a queue of their own).
//!
//! What is steered by is the fence behind the list that generates a frame's
//! pictures, the end of the frame's own work ([`Hold::sent`]). From the last one the
//! card reached and the time between two of them follows when the frame of the
//! coming tick will be done; the tick starts that much before it as the way
//! from a tick to that fence's sending takes, and the target. So the time is
//! set from the card's own ends each time and no error adds up: there is no
//! loop that could swing. What is learned is learned slowly, and the time a
//! tick starts ahead of its frame's end moves by half a millisecond a frame.
//!
//! The target ([`Hold::target`]) is what lies in front of the card when a
//! frame has been sent whole: the share of a frame [`share`] says, or the time
//! until the title sends the first list of the next frame, or the card would
//! stand meanwhile. It is always a little less than what the queue held before
//! the hold ([`Hold::goal`]).
//!
//! In a frame that was held a card that stood moves the ticks forward; with a
//! title that is itself the limit it ends the hold, and one that always was never
//! gets one. With the neural forecast ([`super::forecast`]) a small network says when the
//! frame of the coming tick will be done, as long as it was nearer lately than the time
//! between two ends; nothing else of the hold goes by it. The hold also ends at a long frame, while no pictures are generated,
//! while the window cannot be seen, with a frame rate limit that binds and with
//! V-Sync once the shown pictures reach what the screen follows.
use std::collections::VecDeque;

use super::forecast::Forecast;

/// So many frames between the render thread and the submitting one at the most.
pub(super) const POSTED: usize = 4;

/// How deep the queue is to stay, with frames of `period` us.
pub(super) fn share(period: u64) -> u64 {
    (period * 3 / 5).clamp(LEAST_US, MOST_US)
}

/// So many pictures a second a screen of `hz` follows one by one, with a variable refresh rate: a little less than its own.
fn follows(hz: f64) -> f64 {
    hz - hz * hz / 3600.0
}

/// The share of a frame asked for stays between these. (What the
/// title's own pause needs can be more: [`Hold::target`].)
///
/// From the traces of 25 Dec, frames of 17 to 25 ms. The title sends 85 of its
/// 180 lists, nothing for some 12 ms, and the rest. With 6 to 10 ms in front of
/// the card a frame took 0.2 to 0.5 ms longer than those around it and 6 to 14 %
/// of them were uneven; with 12 to 14 ms 0.0 to 0.1 ms and 1 to 7 %; above that
/// little more was gained. And less was no shorter way: once the queue is under
/// what the pause needs the frames wait on the title's side instead (65 to 72 ms
/// from tick to picture with 9 ms in the queue, 55 to 62 with 14 to 16), and it
/// stays so for seconds.
pub(super) const LEAST_US: u64 = 12_000;
pub(super) const MOST_US: u64 = 16_000;
/// The longest a tick is held, beside three quarters of a frame. (Not 14 ms: a
/// tick of 8.6 ms in a frame of 22.9 is held for 14 in the steady state, and a full
/// queue only drains while the hold is longer than the steady one.)
pub(super) const HELD_MOST_US: u64 = 25_000;
/// Beyond this many frames the hold cannot use either prediction.
pub(super) const AHEAD: std::ops::RangeInclusive<u64> = 1..=5;
/// So long after the last tick the title or the PC stood still: this tick is not
/// held, and the hold begins anew.
const GAP_US: u64 = 250_000;
/// Frames looked at before the first hold, and after one was ended by a long
/// frame.
const LEARN: u32 = 24;
/// A tick starts at most this much later or earlier than the last one did,
/// against its frame's end. (But at once where the card stood.)
const SLEW_US: u64 = 500;
/// A tick held no more is held that much less than the one before, where the
/// game goes on: with none at all it came 13 ms after the last one, where the
/// frames around it were 22 apart, and the world moved by less than half a step.
const FADE_US: u64 = 3_000;
/// The card stood this long in a frame: more than the count's own error.
pub(super) const STOOD_US: u64 = 400;
/// The queue is to be this much shorter than it was without a hold, at least.
const UNDER_US: u64 = 1_000;
/// Shorter than this without a hold there is nothing to take away.
const SHORT_US: u64 = 6_000;
/// Frames in a row that would not have been held, until all is learned anew.
const UNHELD: u32 = 120;
/// As many, until a lead that is longer than the frames took ends.
const TOO_LONG: u32 = 16;
/// A longer time between two frames is a hitch or a loading screen.
const LONG_US: u64 = 60_000;
/// What the thread that sees the card's ends may need to say so.
const SEEN_US: u64 = 300;
/// How long a frame's end that is late is waited for.
const LATE_US: u64 = 4_000;
/// Kept in front of the card beyond the time the title sends nothing.
const SLACK_US: u64 = 1_000;
const RETRY_US: u64 = 2_000_000;
/// Frames held since the title was the limit, after which that no longer counts.
const SETTLED: u32 = 600;
/// The frames since the card stood are counted up to the first and then again from
/// this many less: behind that a queue that is short by itself may be held after all.
const QUIET: u32 = 120;
const QUIET_EVERY: u32 = 40;
/// The floor goes down by this in every frame in which the card did not stand.
const DOWN_US: u64 = 8;
/// A stand by itself moves the floor by a quarter of it, and by
/// no more than this; one with another in the 16 frames before it by all of it,
/// and by no more than that, with a minimum for consecutive stands below.
/// (A late frame says little of the next: at most 12 % of the lateness
/// could be foreseen from the last ones.)
const ALONE_MOST_US: u64 = 1_500;
const AGAIN_MOST_US: u64 = 4_000;
pub(super) const FRAMES: usize = 16;
const INTERVALS: usize = 16;
const LAST: usize = 16;
const DEPTHS: usize = 32;

/// Why the hold was let go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Why {
    /// The card stands although the ticks are not held: the title is the limit.
    Processor,
    LongFrame,
    /// No pictures are generated.
    NoFrames,
    Hidden,
    /// Somebody else places the ticks: the driver, or Intel's library.
    Another,
    /// A frame rate limit or V-Sync.
    Limit,
    /// The title's own way: a cutscene, a menu, a load.
    Titles,
}

const WHYS: usize = 7;

/// One of the last frames, by its number.
#[derive(Clone, Copy, Debug, Default)]
struct Frame {
    number: u64,
    ticked: u64,
    /// How long its tick was held.
    held: u64,
    /// Its first work went to the card; 0: not yet, or not seen.
    started: u64,
    /// All of its work had; 0: not yet.
    sent: u64,
}

/// A time of the last frames.
#[derive(Clone, Copy, Debug, Default)]
struct Last {
    us: [u64; LAST],
    len: usize,
    at: usize,
}

impl Last {
    fn push(&mut self, us: u64) {
        self.us[self.at] = us;
        self.at = (self.at + 1) % LAST;
        self.len = (self.len + 1).min(LAST);
    }

    /// The one in the middle; 0: none yet.
    fn middle(&self) -> u64 {
        self.above(1, 2)
    }

    /// The one with so many `parts` of the `of` under it; 0: none yet.
    fn above(&self, parts: usize, of: usize) -> u64 {
        let mut sorted = self.us;
        let sorted = &mut sorted[..self.len];
        sorted.sort_unstable();
        sorted.get(self.len * parts / of).copied().unwrap_or(0)
    }
}

/// For the log's line.
#[derive(Debug, Default)]
pub(super) struct Window {
    pub(super) ticks: u64,
    held: u64,
    held_us: u64,
    held_most: u64,
    frames: u64,
    depth_us: u64,
    depth_least: u64,
    depth_most: u64,
    stood_us: u64,
    /// Ticks started although the frame before them was overdue at the card.
    late: u64,
    let_go: [u64; WHYS],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Go,
    /// Wait until then and ask again.
    Until(u64),
}

/// The decision, by times in microseconds and nothing else.
#[derive(Debug)]
pub(super) struct Hold {
    /// The target asked for ([`share`]).
    asked_us: u64,
    frames: [Frame; FRAMES],
    /// The newest frame the card is done with, and when it was.
    landed: Option<(u64, u64)>,
    last_sent: u64,
    /// When the last tick came.
    came: u64,
    intervals: [u64; INTERVALS],
    intervals_len: usize,
    intervals_at: usize,
    /// Learned: from one frame's end at the card to the next; from a tick to
    /// its frame sent whole; from its first list to the last; what was left in
    /// front of the card then.
    pub(super) period: u64,
    way: u64,
    span: u64,
    depth: u64,
    /// The last three as the frames had them.
    ways: Last,
    spans: Last,
    lately: Last,
    /// A tick starts this long before its frame's end at the card; 0: when the
    /// title likes.
    pub(super) lead: u64,
    /// How long the last tick was held, and how long the next one is although
    /// the hold has ended ([`FADE_US`]).
    held: u64,
    pub(super) fading: u64,
    /// With less than this in front of the card it has stood, when a frame took
    /// `least_way` from its tick until it was sent; 0: it has not ([`Hold::floor`]).
    least: u64,
    least_way: u64,
    /// The last frames' depths, and what the queue holds by itself: nine of ten
    /// of them had more. With a hold as it was before.
    depths: [u64; DEPTHS],
    depths_len: usize,
    depths_at: usize,
    base: u64,
    unheld: u32,
    seen: u32,
    /// The last frames in which the card stood, a bit each.
    stood: u32,
    since_stood: u32,
    /// When `least` was raised: frames ticked before it say nothing new.
    changed: u64,
    blocked: bool,
    /// Until then no hold, as the title was the limit at `ended`, or somebody else
    /// held the ticks: `exits` times without [`SETTLED`] held frames between.
    retry: u64,
    ended: u64,
    exits: u32,
    active: u32,
    pub(super) window: Window,
    /// The network's say in when a frame will be done; none: turned off.
    pub(super) forecast: Option<Box<Forecast>>,
}

/// `have` moved an eighth of the way to `new`, a stray value counting as 4 ms off.
fn follow(have: u64, new: u64) -> u64 {
    if have == 0 {
        return new;
    }
    let new = new.clamp(have.saturating_sub(4_000), have + 4_000);
    (have * 7 + new) / 8
}

impl Hold {
    pub(super) fn new() -> Self {
        Self {
            asked_us: 0,
            frames: [Frame::default(); FRAMES],
            landed: None,
            last_sent: 0,
            came: 0,
            intervals: [0; INTERVALS],
            intervals_len: 0,
            intervals_at: 0,
            period: 0,
            way: 0,
            span: 0,
            depth: 0,
            ways: Last::default(),
            spans: Last::default(),
            lately: Last::default(),
            lead: 0,
            held: 0,
            fading: 0,
            least: 0,
            least_way: 0,
            depths: [0; DEPTHS],
            depths_len: 0,
            depths_at: 0,
            base: 0,
            unheld: 0,
            seen: 0,
            stood: 0,
            since_stood: 0,
            changed: 0,
            blocked: false,
            retry: 0,
            ended: 0,
            exits: 0,
            active: 0,
            window: Window::default(),
            forecast: None,
        }
    }

    /// When the card will be done with frame `number`, `ahead` after the one it was
    /// done with at `at`.
    fn ends(&mut self, number: u64, at: u64, ahead: u64) -> u64 {
        let usual = at + ahead * self.period;
        self.forecast.as_mut().and_then(|forecast| forecast.use_end(number)).unwrap_or(usual)
    }

    /// What the network remembers says nothing of what comes.
    pub(super) fn forecast_rests(&mut self) {
        if let Some(forecast) = &mut self.forecast {
            forecast.rests();
        }
    }

    /// The card work to be left when a frame has been sent whole.
    fn target(&self) -> u64 {
        // The title's usual pause is needed whole: with 14 ms in front of it and 22
        // until the next frame's first list (30 frames a second) the card stands for 8.
        // (Never so much that nothing is left to hold back.)
        let quiet = if self.span == 0 {
            0
        } else {
            (self.period.saturating_sub(self.span) + SLACK_US).min(self.period)
        };
        self.asked_us.max(quiet)
    }

    /// The target, or less where the queue never held so much.
    fn goal(&self) -> u64 {
        self.target().min(self.base.saturating_sub(UNDER_US))
    }

    /// The least lead: with a shorter one the card has stood. It goes along when
    /// the title gets faster. When the title gets slower it does not: the frames
    /// then wait on its side, and a lead that grew with that would let them wait
    /// longer still.
    fn floor(&self) -> u64 {
        if self.least == 0 {
            0
        } else {
            self.least + self.way.min(self.least_way)
        }
    }

    /// The queue the floor keeps, to be read beside the goal; 0: there is none.
    fn floor_us(&self) -> u64 {
        self.floor().saturating_sub(self.way)
    }

    /// No hold, and nothing kept of what was learned with it: what comes behind a
    /// hitch, a load or a menu can be another scene, and the depths of the queue
    /// it had drained would pass for what the queue holds by itself, a little
    /// less after each time.
    fn forget(&mut self) {
        self.lead = 0;
        self.least = 0;
        self.base = 0;
        (self.depths_len, self.depths_at) = (0, 0);
    }

    pub(super) fn let_go(&mut self, why: Why, now: u64) {
        // (Not at a hitch: what the network has shown of itself outlives that.)
        if matches!(why, Why::Titles | Why::Hidden | Why::Limit) {
            self.forecast_rests();
        }
        self.unheld = 0;
        // (Behind a hitch or a load there is no even step to keep, and a cutscene
        // or a menu is the title's own at once.)
        let fades = matches!(why, Why::Processor | Why::Limit | Why::Another);
        if self.lead == 0 {
            if !fades {
                self.fading = 0;
            }
            return;
        }
        self.forget();
        self.fading = if fades {
            self.held.min(HELD_MOST_US).saturating_sub(FADE_US)
        } else {
            0
        };
        self.window.let_go[why as usize] += 1;
        if matches!(why, Why::Processor | Why::Another) {
            // Not back at once, and later each time. (A hitch, a menu or a
            // cutscene says nothing about that: the frames held go on counting.)
            self.active = 0;
            self.ended = now;
            self.retry = now + (RETRY_US << self.exits.min(4));
            self.exits += 1;
        }
    }

    fn frame(&mut self, number: u64) -> Option<&mut Frame> {
        let frame = &mut self.frames[(number % FRAMES as u64) as usize];
        (frame.number == number && number != 0).then_some(frame)
    }

    /// The title is about to tick; `asked`: the target, or why there is to be no hold.
    pub(super) fn arrive(&mut self, now: u64, asked: Result<u64, Why>) {
        let came = std::mem::replace(&mut self.came, now);
        if came != 0 && now.saturating_sub(came) > GAP_US {
            self.let_go(Why::LongFrame, now);
            self.fading = 0;
            self.seen = 0;
        }
        self.blocked = asked.is_err();
        match asked {
            Ok(us) => self.asked_us = us,
            Err(why) => {
                // (Frame generation is off, which no hitch says here.)
                if why == Why::NoFrames {
                    self.forecast_rests();
                }
                return self.let_go(why, now);
            }
        }
        if self.last_sent != 0 && self.quiet(self.last_sent, now) {
            self.let_go(Why::NoFrames, now);
            self.seen = 0;
        }
    }

    /// From `last` to `now` is too long for two frames of play.
    fn quiet(&self, last: u64, now: u64) -> bool {
        now.saturating_sub(last) > LONG_US.max(self.period * 5 / 2)
    }

    /// What the tick of frame `number` does at `now`, having come at `arrived`.
    pub(super) fn step(&mut self, now: u64, number: u64, arrived: u64) -> Step {
        if !self.blocked
            && let Some(forecast) = &mut self.forecast
        {
            forecast.look(number, now, self.period);
        }
        if self.lead == 0 {
            // A late wake can make the preceding tick look held longer
            // than requested. Never ask for that much on the next tick.
            let most = if self.period == 0 { HELD_MOST_US } else { HELD_MOST_US.min(self.period * 3 / 4) };
            let until = arrived + self.fading.min(most);
            return if now < until {
                Step::Until(until)
            } else {
                Step::Go
            };
        }
        let Some((landed, at)) = self.landed else {
            return Step::Go;
        };
        let ahead = number.saturating_sub(landed);
        if !AHEAD.contains(&ahead) {
            return Step::Go;
        }
        let due = self.ends(number, at, ahead).saturating_sub(self.lead);
        let next = at + self.period;
        let mut until = due;
        if due > next {
            // Another frame ends before that, and the time is taken from its end.
            if now < next + SEEN_US {
                until = next + SEEN_US;
            } else if now < next + LATE_US {
                until = (now + 1_000).min(next + LATE_US);
            } else {
                self.window.late += 1;
                return Step::Go;
            }
        }
        // Never longer than that, whatever the sums say.
        let until = until.min(arrived + (self.period * 3 / 4).min(HELD_MOST_US));
        if now < until {
            Step::Until(until)
        } else {
            Step::Go
        }
    }

    /// The tick of frame `number` starts now.
    pub(super) fn ticked(&mut self, number: u64, now: u64, arrived: u64) {
        let under = self.lead != 0;
        let held = if under || self.fading != 0 {
            now.saturating_sub(arrived)
        } else {
            0
        };
        // (The PC can have slept meanwhile, or the thread been left out: what the
        // next ticks fade from is a hold of ours, not that.)
        self.held = held.min(HELD_MOST_US);
        self.fading = if under {
            0
        } else {
            self.fading.saturating_sub(FADE_US)
        };
        self.frames[(number % FRAMES as u64) as usize] = Frame {
            number,
            ticked: now,
            held,
            started: 0,
            sent: 0,
        };
        if let Some(forecast) = &mut self.forecast {
            let (landed, at) = self.landed.unwrap_or_default();
            let ahead = number.saturating_sub(landed);
            forecast.ticked(number, now, landed, at.saturating_add(ahead.saturating_mul(self.period)));
        }
        self.active = self.active.saturating_add(u32::from(under));
        self.window.ticks += 1;
        self.window.held += u64::from(under);
        self.window.held_us += held;
        self.window.held_most = self.window.held_most.max(held);
    }

    /// The first work of frame `number` goes to the card.
    pub(super) fn started(&mut self, number: u64, now: u64) {
        if let Some(frame) = self.frame(number)
            && frame.started == 0
        {
            frame.started = now;
        }
    }

    /// All of frame `number` has gone to the card, which stood for `stood`
    /// since the frame before.
    pub(super) fn sent(&mut self, number: u64, now: u64, stood: u64) {
        // (Behind a menu, a load or with no pictures generated that is the sum of
        // all of it, and says nothing of this frame.)
        let last = std::mem::replace(&mut self.last_sent, now);
        let stood = if last == 0 || self.quiet(last, now) {
            0
        } else {
            stood
        };
        self.window.stood_us += stood;
        let Some(frame) = self.frame(number) else {
            return;
        };
        frame.sent = now;
        let (ticked, held) = (frame.ticked, frame.held);
        let before = self.stood & 0xFFFF;
        self.stood = (self.stood << 1) | u32::from(stood >= STOOD_US);
        if stood < STOOD_US {
            self.since_stood += 1;
            if self.since_stood >= QUIET {
                self.since_stood -= QUIET_EVERY;
            }
            self.least = self.least.saturating_sub(DOWN_US);
            return;
        }
        self.since_stood = 0;
        if self.lead == 0 {
            return;
        }
        if held >= 300 && ticked >= self.changed {
            self.raise(stood, before);
            self.changed = now;
        }
        // Three in a row, or half of the last sixteen.
        if (self.stood & 0b111 == 0b111 && stood >= 2_000) || (self.stood & 0xFFFF).count_ones() >= 8 {
            self.let_go(Why::Processor, now);
        }
    }

    /// The answer to a card that stood for `stood` in a frame that was
    /// held; `before`: a bit for each of the previous 16 frames, newest first.
    ///
    /// The floor goes up from the goal or from where it is, never from the lead of
    /// the moment: that can still be on its way down from a full queue. The lead
    /// goes up at once by as much, but not beyond the floor.
    fn raise(&mut self, stood: u64, before: u32) {
        let up = if before == 0 {
            (stood / 4).min(ALONE_MOST_US)
        } else if before & 1 != 0 && self.least != 0 && self.way < self.least_way {
            // The card stood again as the tick-to-send time fell, taking
            // the floor with it. Cover one more step down and leave the
            // usual slack, or eight short stands can end the hold.
            stood.clamp(SLEW_US + SLACK_US, AGAIN_MOST_US)
        } else {
            stood.min(AGAIN_MOST_US)
        };
        self.least = self.goal().max(self.floor_us()) + up;
        self.least_way = self.way;
        self.lead = self.lead.max((self.lead + up).min(self.way + self.least));
    }

    /// The card is done with frame `number`.
    pub(super) fn landed(&mut self, number: u64, at: u64) {
        let before = self.landed;
        if before.is_some_and(|(newest, _)| number <= newest) {
            return;
        }
        self.landed = Some((number, at));
        if let Some(forecast) = &mut self.forecast {
            forecast.landed(number, at);
        }
        let Some(frame) = self
            .frame(number)
            .map(|frame| *frame)
            .filter(|frame| frame.sent != 0)
        else {
            return;
        };
        let depth = at.saturating_sub(frame.sent);
        let first = self.window.frames == 0;
        self.window.frames += 1;
        self.window.depth_us += depth;
        self.window.depth_least = if first {
            depth
        } else {
            self.window.depth_least.min(depth)
        };
        self.window.depth_most = self.window.depth_most.max(depth);
        let Some((_, last_at)) = before.filter(|&(last, _)| last + 1 == number) else {
            self.seen = 0;
            return;
        };
        let interval = at.saturating_sub(last_at);
        if interval > LONG_US.max(self.period * 2) {
            self.let_go(Why::LongFrame, at);
            self.seen = 0;
            return;
        }
        self.learn_period(interval);
        let way = frame.sent.saturating_sub(frame.ticked);
        self.ways.push(way);
        self.lately.push(depth);
        self.way = follow(self.way, way);
        self.depth = follow(self.depth, depth);
        self.learn_base(depth);
        if frame.started != 0 {
            let span = frame.sent.saturating_sub(frame.started);
            self.spans.push(span);
            self.span = follow(self.span, span);
        }
        if self.lead == 0 {
            // Behind a load the way is at 300 ms, from the frames that waited
            // for the world, and would come down by half a millisecond a frame.
            // With such a lead every tick is late: no hold for 5 to 12 s.
            self.way = self.way.min(self.ways.middle());
            self.depth = self.depth.min(self.lately.middle());
            self.span = self.span.min(self.spans.middle());
        }
        self.seen = self.seen.saturating_add(1);
        let want = (self.way + self.goal()).max(self.floor());
        if self.lead != 0 {
            self.lead = want.clamp(self.lead.saturating_sub(SLEW_US), self.lead + SLEW_US);
            if self.active >= SETTLED {
                self.exits = 0;
            }
            self.unheld = if frame.held < 300 { self.unheld + 1 } else { 0 };
            let took = self.ways.middle() + self.lately.middle();
            if self.unheld >= TOO_LONG && self.lead > took + self.period / 2 {
                // The same where frames that waited were still under way when it began.
                self.way = self.ways.middle();
                self.depth = self.lately.middle();
                self.lead = took;
                self.unheld = 0;
            } else if self.unheld >= UNHELD {
                // What was learned holds no more (another scene, another setting).
                self.forget();
                self.seen = 0;
                self.unheld = 0;
            }
            return;
        }
        if self.stood == 0 && self.depth * 10 >= self.period * 8 {
            // A whole frame's work in front of a card that has not stood for 32
            // frames: the card is the limit now, whatever it was before. (In a
            // heavy place the queue was 1.0 of a frame deep, in a light one 0.5.)
            self.retry = self.retry.min(self.ended + RETRY_US);
        }
        if self.seen >= LEARN
            && self.depths_len >= LEARN as usize
            && !self.blocked
            && at >= self.retry
            && self.stood.count_ones() <= 1
            && self.depth >= SHORT_US + UNDER_US
            // A queue that is short by itself is left alone unless the card has not
            // stood for some seconds: the title is at its limit there, and a hold
            // would end again after a few stands.
            && (self.depth >= self.target() || self.since_stood >= QUIET - QUIET_EVERY)
        {
            // From how it is without a hold.
            self.lead = want.max(self.way + self.depth);
        }
    }

    fn learn_base(&mut self, depth: u64) {
        self.depths[self.depths_at] = depth;
        self.depths_at = (self.depths_at + 1) % DEPTHS;
        self.depths_len = (self.depths_len + 1).min(DEPTHS);
        let mut sorted = self.depths;
        let sorted = &mut sorted[..self.depths_len];
        sorted.sort_unstable();
        // (Not with a hold: while it has not drained the queue yet, a few deeper
        // frames would put the goal above what the queue holds on average.)
        if self.lead == 0 {
            self.base = sorted[self.depths_len / 10];
        }
    }

    fn learn_period(&mut self, interval: u64) {
        self.intervals[self.intervals_at] = interval;
        self.intervals_at = (self.intervals_at + 1) % INTERVALS;
        self.intervals_len = (self.intervals_len + 1).min(INTERVALS);
        let mut sorted = self.intervals;
        let sorted = &mut sorted[..self.intervals_len];
        sorted.sort_unstable();
        let middle = sorted[self.intervals_len / 2];
        self.period = if self.period == 0 {
            middle
        } else {
            (self.period * 7 + interval.clamp(middle * 4 / 5, middle * 5 / 4)) / 8
        };
    }
}

/// The frames' numbers from the tick to the present, by the places Reflex's
/// numbers go through ([`super::super::reflex`]), whether or not Reflex runs.
///
/// They are counted with the hold off too, and never from the start again. A
/// hold turned on while the title runs would otherwise not know how many
/// frames are under way: each would carry the number of a later one as long
/// as the render thread is ahead of the submitting one, which behind a full
/// queue is always.
#[derive(Debug)]
pub(super) struct Chain {
    /// The frame the tick under way builds, and whether it has.
    tick: u64,
    flipped: bool,
    built: u64,
    pub(super) posted: VecDeque<u64>,
    pub(super) submitting: u64,
}

impl Chain {
    pub(super) const fn new() -> Self {
        Self {
            tick: 1,
            flipped: false,
            built: 0,
            posted: VecDeque::new(),
            submitting: 0,
        }
    }

    /// A tick that built nothing leaves its number to the next.
    pub(super) fn tick(&mut self) -> u64 {
        self.tick += u64::from(std::mem::take(&mut self.flipped));
        self.tick
    }

    pub(super) fn built(&mut self) {
        if !std::mem::replace(&mut self.flipped, true) {
            self.built = self.tick;
        }
    }

    pub(super) fn posted(&mut self, token: u64) {
        let built = std::mem::take(&mut self.built);
        if token == 0 {
            self.posted.push_back(built);
            if self.posted.len() > POSTED {
                self.posted.pop_front();
            }
        }
    }

    pub(super) fn submit_begins(&mut self) {
        self.submitting = self.posted.pop_front().unwrap_or(0);
    }
}

/// When a tick that came at `arrived` starts at the latest, whatever the sums
/// say; `None`: that is now. By the clock, so a wait the PC slept through is over.
pub(super) fn latest(arrived: u64, now: u64) -> Option<u64> {
    let end = arrived.saturating_add(HELD_MOST_US);
    (arrived..end).contains(&now).then_some(end)
}

/// Whether frames of `period` us with `pictures` shown for each reach what a
/// screen of `hz` (0: not known) follows one by one: less than its own rate,
/// where the driver holds them with a variable refresh rate. Under that V-Sync
/// holds nobody up. With a hold under way a little less counts, as in
/// [`cap_binds`].
pub(super) fn screen_binds(hz: f64, pictures: u32, period: u64, held: bool) -> bool {
    if hz <= 0.0 || period == 0 {
        return true;
    }
    let least_us = f64::from(pictures) * 1e6 / follows(hz);
    least_us * if held { 1.02 } else { 1.05 } >= period as f64
}

/// Whether a limit of `cap` us a frame is what the frames keep to. With a hold
/// under way a little less counts, so that it does not come and go.
pub(super) fn cap_binds(cap: Option<u64>, period: u64, held: bool) -> bool {
    let part = if held { 102 } else { 110 };
    cap.is_some_and(|cap| cap != 0 && (period == 0 || cap * part / 100 >= period))
}

/// None where nothing was generated and nothing let go.
pub(super) fn text(hold: &Hold, window: &Window) -> Option<String> {
    let let_go: u64 = window.let_go.iter().sum();
    if window.frames == 0 && let_go == 0 {
        return None;
    }
    let ms = |us: u64| us as f64 / 1000.0;
    let mean = |sum: u64, of: u64| ms(sum) / of.max(1) as f64;
    let [processor, long, none, hidden, another, limit, titles] = window.let_go;
    Some(format!(
        "tick hold: a tick held {:.1} ms on average ({:.1} the longest), {} of {} under the \
         hold; the card's queue behind a frame {:.1} ms ({:.1} to {:.1}), goal {:.1}, without a \
         hold {:.1} or more; the card stood {:.2} ms a frame; frame {:.1} ms, tick to sent {:.1} ms; let \
         go {let_go} times (processor {processor}, long frame {long}, nothing generated {none}, \
         window hidden {hidden}, another holds them {another}, limit {limit}, the game's own way {titles}), not \
         waited for a late card {} times; floor {:.1} ms, now steered by {}",
        mean(window.held_us, window.ticks),
        ms(window.held_most),
        window.held,
        window.ticks,
        mean(window.depth_us, window.frames),
        ms(window.depth_least),
        ms(window.depth_most),
        ms(hold.goal()),
        ms(hold.base),
        mean(window.stood_us, window.frames),
        ms(hold.period),
        ms(hold.way),
        window.late,
        ms(hold.floor_us()),
        // (The queue is kept at the larger of the two.)
        match (hold.lead, hold.floor_us() > hold.goal()) {
            (0, _) => "nothing",
            (_, true) => "the floor",
            (_, false) => "the goal",
        },
    ))
}

#[cfg(test)]
#[path = "rule_tests.rs"]
mod tests;
