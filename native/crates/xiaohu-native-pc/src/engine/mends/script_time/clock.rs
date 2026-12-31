//! What a number that a script uses once an update stands for at the present frame rate.
//!
//! Up to [`UP_TO`] frames a second every number is the script's own, to the bit. Above that no update does more than the script meant, and no wait has
//! fewer updates than it meant.
//!
//! The rules and the ring of the last frames are after **EngineHook** 3.3 (`script_fixes/clock.rs`, GPL-3.0-or-later). When they begin, and that they only
//! ever go the one way, is ours.

/// A frame of the console, in seconds.
const CONSOLE: f64 = 1.0 / 30.0;
/// The rules begin above so many frames a second, and end below [`DOWN_TO`]. (A limit of 30 wavers by a little.)
const UP_TO: f64 = 33.0;
const DOWN_TO: f64 = 31.5;
/// The rate is that of so many frames.
const LOOK: usize = 32;
/// The frames that are remembered: the longest wait (500 updates, 16.7 s) at up to 490 a second.
const FRAMES: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Rule {
    /// A limit that a count of updates reaches or passes: as many of the last frames as take that long on the console.
    Count,
    /// Added or taken off with each update.
    Step,
    /// The share of the way to somewhere that each update goes.
    Share,
    /// What each update multiplies by.
    Power,
}

impl Rule {
    /// The 32 bits the script itself has.
    pub(super) fn own(self, number: f32) -> u32 {
        if self == Rule::Count { number as u32 } else { number.to_bits() }
    }

    /// Those for this frame.
    pub(super) fn now(self, number: f32, clock: &Clock) -> u32 {
        if !clock.fast {
            return self.own(number);
        }
        let own = f64::from(number);
        let part = (clock.step / CONSOLE).min(1.0);
        let value = match self {
            Rule::Count => return clock.frames(own * CONSOLE).max(number as u32),
            _ if part >= 1.0 => return self.own(number),
            Rule::Step => own * part,
            Rule::Share => 1.0 - (1.0 - own).powf(part),
            Rule::Power => own.powf(part),
        };
        (value as f32).to_bits()
    }
}

/// How long the last frames took in which scripts ran.
pub(super) struct Clock {
    /// When each ended, in seconds: a ring, the newest at `head`.
    ends: Vec<f64>,
    head: usize,
    step: f64,
    fast: bool,
}

impl Clock {
    /// As if there had been 30 frames a second until now.
    pub(super) fn new() -> Self {
        let ends = (0..FRAMES).map(|n| (n as f64 - (FRAMES - 1) as f64) * CONSOLE).collect();
        Self { ends, head: FRAMES - 1, step: CONSOLE, fast: false }
    }

    /// Another frame, of `step` seconds. (The title keeps that between 1/3000 and 1/15. Anything else is no frame.)
    pub(super) fn add(&mut self, step: f32) {
        if !(step > 0.0 && step < 1.0) {
            return;
        }
        self.step = f64::from(step);
        let end = self.ends[self.head] + self.step;
        self.head = (self.head + 1) % FRAMES;
        self.ends[self.head] = end;
        let rate = LOOK as f64 / self.took(LOOK);
        self.fast = rate > if self.fast { DOWN_TO } else { UP_TO };
    }

    /// Whether numbers are other than the scripts' own.
    pub(super) fn fast(&self) -> bool {
        self.fast
    }

    /// How long the last `count` frames took.
    fn took(&self, count: usize) -> f64 {
        self.ends[self.head] - self.ends[(self.head + FRAMES - count) % FRAMES]
    }

    /// How many of the last frames come nearest to `seconds`.
    fn frames(&self, seconds: f64) -> u32 {
        let enough = seconds - self.step / 2.0;
        let (mut low, mut high) = (1, FRAMES - 1);
        while low < high {
            let middle = (low + high) / 2;
            if self.took(middle) >= enough { high = middle } else { low = middle + 1 }
        }
        low as u32
    }
}
