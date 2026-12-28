//! With a limit of the frame rate the game's tick waits, and not the finished frame: the decision, by times in microseconds and nothing else. From
//! Classic's `reflex/start.rs` (GPL-3.0-or-later), without the driver's sleep, which is off while we make pictures.
//!
//! The title keeps its limit at the end: its submitting thread waits for the
//! flip ([`crate::render`]'s `pace.rs`) before each present. Whatever is ready sooner
//! queues up behind that wait, one frame in the submitting thread, one in the
//! render thread, one in the tick, and what a player presses is read three
//! frames before it is seen. Measured with a limit of 40 and a card that stood
//! idle for a fifth of the time: 73 ms from a tick to its flip.
//!
//! A wait before the tick that only keeps the rate changes nothing: all stages
//! then run at the same rate, and what lies between them stays what it was. So the
//! tick is kept in step with the flip itself. The flips stand on a clock, and which
//! one a frame will take is known at its tick; the tick starts `lead` before that.
//!
//! The wait at the flip stays. It keeps the rate and the even distance of the
//! pictures, as before, only that little is left of it: a frame is whole, and
//! the card is done with it, about three milliseconds before its flip
//! ([`Start::goal`]). The lead comes down while more than that is left, or while
//! frames lie ready behind the one before them, and goes up at once by what was
//! missing when one comes too late. Where the card needs nearly the whole frame,
//! no more than a millisecond was left before; there a frame may lie ready for
//! [`READY_US`], which keeps the card in work.
//!
//! What it costs: three frames in a queue also hide a late one. A frame that
//! takes 30 ms longer than the others is seen as that; before it was not.
use std::collections::VecDeque;

use super::rule::POSTED;

/// A frame is to be whole, and the card done with it, so long before its flip.
const RESERVE_US: i64 = 3_000;
/// Or less, where less than that was left by itself: by this much, but never
/// under the second.
const UNDER_US: i64 = 500;
const FEW_US: i64 = 700;
/// A frame that lay ready for so long before the submitting thread took it would
/// have been no sooner with an earlier tick.
const READY_US: i64 = 5_000;
/// More than wanted by this is taken away in steps of an eighth.
const ROOM_US: i64 = 1_000;
/// The lead comes down by no more than this in a frame while frames lie ready,
/// by the second while too much is left before the flip, and else by the third.
const DRAIN_US: i64 = 500;
const DOWN_MOST_US: i64 = 1_000;
const DOWN_US: i64 = 10;
/// It goes up by so much at least and at most for one late frame.
const UP_LEAST_US: i64 = 500;
const UP_MOST_US: i64 = 4_000;
/// What a frame counts as that the card was not done with at its flip: nobody
/// says how long it still took.
const BUSY_US: i64 = -500;
/// A tick was held if it waited so long.
const HELD_US: u64 = 300;
/// So many ticks not held, and the lead is the one the title has by itself.
const UNHELD: u32 = 16;
/// As many late frames of the last 16, and the limit is not what the frames keep to.
const NOT_REACHED: u32 = 12;
/// A tick and the newest flip are at most so many frames apart.
const AHEAD: std::ops::RangeInclusive<u64> = 1..=5;
/// Limits a tick is held for: 10 to 1000 frames a second.
const INTERVALS_US: std::ops::RangeInclusive<u64> = 1_000..=100_000;
const TICKS: usize = 16;

/// The newest `N` of a row of times.
#[derive(Debug)]
struct Newest<const N: usize> {
    us: [i64; N],
    len: usize,
    at: usize,
}

impl<const N: usize> Newest<N> {
    const fn new() -> Self {
        Self { us: [0; N], len: 0, at: 0 }
    }

    fn push(&mut self, us: i64) {
        self.us[self.at] = us;
        self.at = (self.at + 1) % N;
        self.len = (self.len + 1).min(N);
    }

    fn all(&self) -> &[i64] {
        &self.us[..self.len]
    }

    fn least(&self) -> i64 {
        self.all().iter().copied().min().unwrap_or(0)
    }

    /// A quarter of them are under this.
    fn quarter(&self) -> i64 {
        let mut sorted = self.us;
        let sorted = &mut sorted[..self.len];
        sorted.sort_unstable();
        sorted.get(self.len / 4).copied().unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Tick {
    number: u64,
    at: u64,
    held: u64,
}

/// A frame at its flip.
#[derive(Clone, Copy, Debug)]
pub(super) struct Flip {
    pub(super) number: u64,
    /// The title came to wait for it.
    pub(super) came: u64,
    /// The clock's time for it, and when it was let go.
    pub(super) due: u64,
    pub(super) now: u64,
    /// Since when the card has nothing to do; `None`: it works.
    pub(super) done: Option<u64>,
    /// How long the frame lay ready before the submitting thread took it.
    pub(super) ready: u64,
}

/// For the log's line.
#[derive(Debug, Default)]
pub(super) struct Window {
    ticks: u64,
    held: u64,
    held_us: u64,
    flips: u64,
    late: u64,
    left_us: i64,
    lead_us: i64,
    ready_us: u64,
}

/// The decision, by times in microseconds and nothing else.
#[derive(Debug)]
pub(super) struct Start {
    interval: u64,
    /// The newest frame at its flip, and that flip's time on the clock.
    flip: Option<(u64, u64)>,
    /// A tick starts this long before its frame's flip; 0: not known yet.
    lead: i64,
    /// What is left before a flip by itself, from frames that lay ready.
    base: i64,
    ticks: [Tick; TICKS],
    left: Newest<64>,
    ready: Newest<16>,
    free: Newest<32>,
    /// The last frames that came too late, a bit each.
    late: u16,
    unheld: u32,
    /// When the lead went up: frames ticked before it say nothing new.
    changed: u64,
    /// Cutscenes and the like: nothing is held and nothing learned.
    own: bool,
    pub(super) window: Window,
}

impl Start {
    pub(super) fn new() -> Self {
        Self {
            interval: 0,
            flip: None,
            lead: 0,
            base: RESERVE_US + UNDER_US,
            ticks: [Tick { number: 0, at: 0, held: 0 }; TICKS],
            left: Newest::new(),
            ready: Newest::new(),
            free: Newest::new(),
            late: 0,
            unheld: 0,
            changed: 0,
            own: false,
            window: Window::default(),
        }
    }

    /// What is to be left before a flip.
    fn goal(&self) -> i64 {
        (self.base - UNDER_US).clamp(FEW_US, RESERVE_US)
    }

    /// The limit is what the frames keep to.
    fn binds(&self) -> bool {
        self.late.count_ones() < NOT_REACHED
    }

    /// The longest lead there is any use for: with it nothing waits.
    fn most(&self) -> i64 {
        self.interval as i64 * 4
    }

    /// No tick is held, at once; the next flips say where the ticks are then.
    pub(super) fn rest(&mut self) {
        self.lead = 0;
        self.unheld = UNHELD;
        self.late = 0;
        self.left = Newest::new();
        self.ready = Newest::new();
    }

    /// When the tick of frame `number`, which came at `now`, is to start; `own`:
    /// it is the title's own.
    pub(super) fn until(&mut self, number: u64, now: u64, own: bool) -> u64 {
        self.own = own;
        if own {
            self.rest();
            return now;
        }
        let Some((flipped, due)) = self.flip.filter(|_| self.lead != 0) else {
            return now;
        };
        let ahead = number.saturating_sub(flipped);
        if !AHEAD.contains(&ahead) {
            return now;
        }
        let until = (due + ahead * self.interval).saturating_sub(self.lead as u64);
        if !self.binds() {
            return now;
        }
        // Never longer than that, whatever the sums say.
        until.clamp(now, now + self.interval)
    }

    /// The tick of frame `number`, which came at `came`, starts now.
    pub(super) fn ticked(&mut self, number: u64, now: u64, came: u64) {
        let held = now.saturating_sub(came);
        self.ticks[(number % TICKS as u64) as usize] = Tick { number, at: now, held };
        self.window.ticks += 1;
        self.window.held += u64::from(held >= HELD_US);
        self.window.held_us += held;
    }

    /// A frame at its flip; the flips are `interval` us apart.
    pub(super) fn flipped(&mut self, frame: Flip, interval: u64) {
        if interval != self.interval {
            let window = std::mem::take(&mut self.window);
            *self = Self { interval, window, ..Self::new() };
        }
        if frame.number == 0 || !INTERVALS_US.contains(&interval) {
            self.flip = None;
            return;
        }
        self.flip = Some((frame.number, frame.due));
        let tick = &mut self.ticks[(frame.number % TICKS as u64) as usize];
        if tick.number != frame.number {
            return;
        }
        let Tick { at, held, .. } = std::mem::take(tick);
        let (due, ready) = (frame.due as i64, frame.ready as i64);
        let lead = due - at as i64;
        // How long before its time the frame was whole and the card was done with it.
        let whole = due - frame.came as i64;
        let left = if whole < 0 {
            whole
        } else {
            frame.done.map_or(BUSY_US, |done| whole.min(due - done as i64))
        };
        self.late = (self.late << 1) | u16::from(left < 0);
        self.window.flips += 1;
        self.window.late += u64::from(left < 0);
        self.window.left_us += left;
        self.window.lead_us += lead;
        self.window.ready_us += frame.ready;
        if self.own {
            return;
        }
        self.left.push(left);
        self.ready.push(ready);
        self.unheld = if held >= HELD_US { 0 } else { self.unheld.saturating_add(1) };
        if ready >= READY_US && left > 0 {
            self.free.push(left);
            self.base = self.free.quarter();
        }
        if self.unheld >= UNHELD {
            self.lead = if self.lead == 0 { lead } else { self.lead.min(lead) }.max(1);
        }
        if self.lead == 0 {
            return;
        }
        let goal = self.goal();
        let short = left < goal;
        if ready < READY_US && short {
            if at >= self.changed {
                // One late frame says little of the next.
                let again = self.left.all().iter().filter(|&&left| left < goal).count() > 1;
                let up = if again { goal - left } else { (goal - left) / 2 }.clamp(UP_LEAST_US, UP_MOST_US);
                self.lead = (self.lead + up).min(self.most());
                self.changed = frame.now;
            }
            return;
        }
        let (least, readiest) = (self.left.least(), self.ready.least());
        let down = if readiest > READY_US + ROOM_US {
            ((readiest - READY_US) / 8).min(DRAIN_US)
        } else if least > goal + ROOM_US {
            ((least - goal) / 8).min(DOWN_MOST_US)
        } else {
            DOWN_US
        };
        self.lead = (self.lead - down).max(1);
    }

    /// None where no frame waited for a flip.
    pub(super) fn text(&self, window: &Window) -> Option<String> {
        if window.flips == 0 {
            return None;
        }
        let ms = |us: i64| us as f64 / 1000.0;
        let flips = window.flips as f64;
        Some(format!(
            "limit at the tick: {} of {} ticks held, {:.1} ms on average; from a tick to its flip {:.1} ms (aim {:.1}), \
             the frame done {:.1} ms before it (aim {:.1}); too late {} of {}; a frame lay ready for {:.1} ms; {}",
            window.held,
            window.ticks,
            ms(window.held_us as i64) / window.ticks.max(1) as f64,
            ms(window.lead_us) / flips,
            ms(self.lead),
            ms(window.left_us) / flips,
            ms(self.goal()),
            window.late,
            window.flips,
            ms(window.ready_us as i64) / flips,
            match (self.own, self.binds()) {
                (true, _) => "resting: a cutscene, a menu or a load",
                (_, false) => "resting: the frames do not reach the limit",
                _ => "at work",
            },
        ))
    }
}

/// When the render thread posted the frames the submitting thread has not begun,
/// and how long the one that thread is in had lain there.
pub(super) struct Posted {
    /// The frame's number, and when it was posted.
    at: VecDeque<(u64, u64)>,
    pub(super) ready: u64,
}

impl Posted {
    pub(super) const fn new() -> Posted {
        Posted { at: VecDeque::new(), ready: 0 }
    }

    pub(super) fn post(&mut self, number: u64, now: u64) {
        self.at.push_back((number, now));
        if self.at.len() > POSTED {
            self.at.pop_front();
        }
    }

    /// The submitting thread begins frame `number`. (By its number and not by its place:
    /// nothing is noted while no limit is kept here, as in a menu without generated
    /// pictures, and behind that each frame would take the time of a later one.)
    pub(super) fn begin(&mut self, number: u64, now: u64) {
        let at = self.at.iter().find(|&&(posted, _)| posted == number && number != 0);
        self.ready = at.map_or(0, |&(_, at)| now.saturating_sub(at));
        self.at.retain(|&(posted, _)| posted > number);
    }
}

#[cfg(test)]
#[path = "limit_tests.rs"]
mod tests;
