//! What mods of others cost, as far as we call them: loading them, and the calls into them that a frame makes.
//!
//! Most of what a mod does it does by itself, from its own hooks in the game's code. Nobody here sees that time, and nothing here may be read as if it
//! were all: only the frame rate with and without mods tells it (F1 > Mods > Compare). Without mods nobody calls anything here.
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::crash::loaded_mods;

/// The average and the longest are of so long.
const WINDOW: Duration = Duration::from_secs(10);
/// The log hears of it as often as this,
const SAID: Duration = Duration::from_secs(60);
/// and after every ten seconds in which one frame's calls took this long.
const LONG: Duration = Duration::from_millis(2);

/// What the calls of a frame took in the last whole ten seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Calls {
    pub average: Duration,
    pub longest: Duration,
}

struct Meter {
    began: Option<Instant>,
    sum: Duration,
    longest: Duration,
    frames: u32,
    last: Option<Calls>,
    said: Option<Instant>,
}

impl Meter {
    const NEW: Meter = Meter { began: None, sum: Duration::ZERO, longest: Duration::ZERO, frames: 0, last: None, said: None };

    /// A frame's calls took so long and ended `now`. Whether the log is to hear of it.
    fn adds(&mut self, took: Duration, now: Instant) -> bool {
        let began = *self.began.get_or_insert(now);
        self.sum += took;
        self.longest = self.longest.max(took);
        self.frames += 1;
        if now.saturating_duration_since(began) < WINDOW {
            return false;
        }
        let calls = Calls { average: self.sum / self.frames, longest: self.longest };
        let says = calls.longest >= LONG || self.said.is_none_or(|said| now.saturating_duration_since(said) >= SAID);
        *self = Meter { began: Some(now), last: Some(calls), said: if says { Some(now) } else { self.said }, ..Meter::NEW };
        says
    }
}

struct Known {
    meter: Meter,
    /// Of all of them together.
    loading: Duration,
    /// What the last comparison with and without mods found.
    compared: Option<String>,
}

static KNOWN: Mutex<Known> = Mutex::new(Known { meter: Meter::NEW, loading: Duration::ZERO, compared: None });

fn known() -> MutexGuard<'static, Known> {
    KNOWN.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Known {
    fn line(&self, names: &str) -> String {
        let ms = |time: Duration| time.as_secs_f64() * 1000.0;
        let calls = match self.meter.last {
            Some(calls) => format!("our calls into them {:.3} ms a frame, the longest {:.3} ms in ten seconds", ms(calls.average), ms(calls.longest)),
            None => "no calls of ours into them counted yet".into(),
        };
        let compared = self.compared.as_deref().unwrap_or("not compared with and without them");
        format!("mods: cost: {names}; loading took {:.0} ms; {calls}; {compared}", ms(self.loading))
    }
}

/// The calls into mods that this frame made began then and are over.
pub fn called(began: Instant) {
    let now = Instant::now();
    let says = known().meter.adds(now.saturating_duration_since(began), now);
    if says {
        say();
    }
}

/// Loading a mod took so long.
pub fn loading(took: Duration) {
    known().loading += took;
}

/// What a comparison has found, for the log.
pub fn compared(found: String) {
    known().compared = Some(found);
}

/// How long loading took, and what the calls of a frame take, once that is known.
pub fn now() -> (Duration, Option<Calls>) {
    let known = known();
    (known.loading, known.meter.last)
}

/// The one line for the log, which a player's report shows (`scripts/launcher-native.ps1`). Nothing without mods.
pub fn say() {
    if let Some(names) = loaded_mods() {
        let line = known().line(names);
        tracing::info!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const US: Duration = Duration::from_micros(1);

    #[test]
    fn ten_seconds_have_an_average_and_a_longest() {
        let (mut meter, began) = (Meter::NEW, Instant::now());
        assert!(!meter.adds(US * 10, began));
        assert!(!meter.adds(US * 40, began + WINDOW / 2));
        assert_eq!(meter.last, None, "not before the ten seconds are over");
        assert!(meter.adds(US * 10, began + WINDOW), "the log hears of the first");
        assert_eq!(meter.last, Some(Calls { average: US * 20, longest: US * 40 }));
        // What was long does not stay for the next.
        assert!(!meter.adds(US * 6, began + WINDOW * 2));
        assert_eq!(meter.last, Some(Calls { average: US * 6, longest: US * 6 }));
    }

    #[test]
    fn the_log_hears_once_a_minute_and_of_what_is_long() {
        let (mut meter, began) = (Meter::NEW, Instant::now());
        let said: Vec<u32> = (0..=20).filter(|&n| meter.adds(US, began + WINDOW * n)).collect();
        assert_eq!(said, [1, 7, 13, 19]);
        assert!(meter.adds(LONG, began + WINDOW * 21), "long");
    }

    #[test]
    fn the_line_says_what_is_known_and_what_is_not() {
        let mut known = Known { meter: Meter::NEW, loading: Duration::from_millis(812), compared: None };
        assert_eq!(known.line("VISE, a.asi"), "mods: cost: VISE, a.asi; loading took 812 ms; no calls of ours into them counted yet; not compared with and without them");
        known.meter.last = Some(Calls { average: US * 4, longest: US * 210 });
        known.compared = Some("compared: x".into());
        assert_eq!(known.line("VISE"), "mods: cost: VISE; loading took 812 ms; our calls into them 0.004 ms a frame, the longest 0.210 ms in ten seconds; compared: x");
    }
}
