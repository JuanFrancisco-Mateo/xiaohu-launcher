//! The most frames a second where the player chose no number: by the screen (`XIAOHU_NATIVE_FRAME_RATE_BY_SCREEN=0`: the engine's own 30 everywhere).
//! From Classic's `settings/by_screen.rs` (GPL-3.0-or-later), and the same rule.
//!
//! The engine keeps to 30 by itself, on every card. On a screen of 75 a second or more it is 60, and with frame generation no more than fill the
//! screen: its rate by the pictures there are to each frame, but never fewer than the engine's 30. So 120 and more have 60 at 2x, 75 has 37, and 120
//! at 3x has 40. A slower screen, one Windows says nothing of, and a Steam Deck (a steady 30 is what that can hold) keep the engine's own.
//!
//! The number goes the way of a chosen one, into the engine's settings and to our clock. What the player chose in the menu, the file or
//! `XIAOHU_NATIVE_FRAME_RATE` goes before it and is never touched, and `stay_under_screen` holds further back than either where the player wants that.
//! While the game runs the number follows the screen and frame generation some seconds later ([`follow`]).
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use super::{Opt, State};

pub(super) const ROW: &str = "frame_rate";
/// From so many a second on the number is ours.
const LEAST_HERTZ: u32 = 75;
/// The engine's own, and the least that ours is.
const ENGINES: u32 = 30;
const MOST: u32 = 60;
/// Every so many frames of the engine's [`follow`] looks.
const EVERY: u32 = 128;

/// What the number goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    /// To whole ones (59.94 is 60); none: Windows does not say.
    hertz: Option<u32>,
    /// The pictures there are to each frame, the engine's own with them.
    times: u32,
}

#[derive(Clone, Copy)]
struct Now {
    /// The rule counts in this run.
    rules: bool,
    look: Option<Look>,
    /// What it comes to: none outside: nothing is known of the screen; none inside: the engine's own.
    here: Option<Option<u32>>,
}

const NOTHING: Now = Now { rules: false, look: None, here: None };

#[cfg(not(test))]
fn with<T>(f: impl FnOnce(&mut Now) -> T) -> T {
    static NOW: std::sync::Mutex<Now> = std::sync::Mutex::new(NOTHING);
    f(&mut NOW.lock().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(not(test))]
fn read() -> Look {
    Look { hertz: crate::render::outputrate::here().map(|hz| hz.round() as u32), times: crate::render::generate::times_to_be() }
}

#[cfg(test)]
thread_local! {
    static NOW: std::cell::Cell<Now> = const { std::cell::Cell::new(NOTHING) };
    static READ: std::cell::Cell<Look> = const { std::cell::Cell::new(Look { hertz: None, times: 1 }) };
}

#[cfg(test)]
fn with<T>(f: impl FnOnce(&mut Now) -> T) -> T {
    let mut now = NOW.get();
    let out = f(&mut now);
    NOW.set(now);
    out
}

#[cfg(test)]
fn read() -> Look {
    READ.get()
}

fn limit_for(hertz: u32, times: u32) -> Option<u32> {
    (hertz >= LEAST_HERTZ).then(|| (hertz / times.max(1)).clamp(ENGINES, MOST))
}

fn here(look: Look) -> Option<Option<u32>> {
    look.hertz.map(|hertz| limit_for(hertz, look.times))
}

fn on() -> bool {
    std::env::var("XIAOHU_NATIVE_FRAME_RATE_BY_SCREEN").map_or(true, |v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// What an option nobody chose anything for is to be by this rule.
pub(super) fn in_force(o: &Opt) -> Option<f64> {
    if o.def.key != ROW {
        return None;
    }
    with(|now| now.here).flatten().map(f64::from)
}

/// The number "default" stands for on this screen; none: the rule has no say.
pub(crate) fn number() -> Option<u32> {
    with(|now| now.here).map(|limit| limit.unwrap_or(ENGINES))
}

/// The engine's first settings are about to be current: from here on the rule counts. Says what holds the rate and why.
pub(super) fn begin(opts: &[Opt]) {
    let Some(chosen) = opts.iter().find(|o| o.def.key == ROW).map(|o| o.value().map(|v| o.text(v))) else { return };
    let (look, on, deck) = (read(), on(), crate::render::is_steam_deck());
    let rules = on && !deck;
    with(|now| *now = Now { rules, look: Some(look), here: if rules { here(look) } else { None } });
    tracing::info!("{}", told(chosen, look, on, deck));
}

fn told(chosen: Option<String>, look: Look, on: bool, deck: bool) -> String {
    let screen = look.hertz.map_or_else(|| "a rate Windows does not say".to_owned(), |hertz| format!("{hertz} Hz"));
    let made = if look.times > 1 { format!("{}x", look.times) } else { "off".to_owned() };
    let ours = look.hertz.filter(|_| on && !deck).and_then(|hertz| limit_for(hertz, look.times));
    let why = match () {
        () if chosen.is_some() => "chosen",
        () if !on => "nobody chose one, and XIAOHU_NATIVE_FRAME_RATE_BY_SCREEN=0 leaves it to the game",
        () if deck => "nobody chose one, and on a Steam Deck it stays the game's",
        () if look.hertz.is_none() => "nobody chose one, and without the screen's rate it stays the game's",
        () if ours.is_none() => "nobody chose one, and below 75 Hz it stays the game's",
        () => "nobody chose one, and it goes by the screen (XIAOHU_NATIVE_FRAME_RATE_BY_SCREEN)",
    };
    let limit = chosen.or(ours.map(|n| n.to_string())).unwrap_or_else(|| format!("the game's own {ENGINES}"));
    format!("frame rate limit at the start: {limit}; screen={screen}; frame generation={made}; why: {why}")
}

/// Whether [`follow`] is to look in this frame.
#[inline]
pub(super) fn due() -> bool {
    static FRAMES: AtomicU32 = AtomicU32::new(0);
    FRAMES.fetch_add(1, Relaxed) % EVERY == EVERY - 1
}

/// Another screen, another rate of it, or frame generation on or off counts once two looks in a row found the same. Whether the engine is to hear of
/// another number. (One the player chose stays, and only what "default" would be goes along.)
pub(super) fn follow(s: &State) -> bool {
    if !with(|now| now.rules) {
        return false;
    }
    let look = read();
    let changed = with(|now| {
        // (A screen that is off, or being switched over, says nothing.)
        if look.hertz.is_none() || now.look.replace(look) != Some(look) {
            return false;
        }
        let next = here(look);
        std::mem::replace(&mut now.here, next) != next
    });
    if !changed || s.output.is_none() || s.opts.iter().any(|o| o.def.key == ROW && o.value().is_some()) {
        return false;
    }
    tracing::info!("settings: the frame rate limit goes by the screen: {} now ({look:?})", number().unwrap_or(ENGINES));
    true
}

#[cfg(test)]
pub(super) fn begin_for_test(hertz: Option<u32>, times: u32) {
    read_for_test(hertz, times);
    NOW.set(Now { rules: true, look: Some(read()), here: here(read()) });
}

#[cfg(test)]
pub(super) fn read_for_test(hertz: Option<u32>, times: u32) {
    READ.set(Look { hertz, times });
}

#[cfg(test)]
pub(super) fn end_for_test() {
    NOW.set(NOTHING);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The launcher's table and Classic's are the same.
    #[test]
    fn the_number_goes_by_the_screen_and_the_pictures_to_a_frame() {
        for (hertz, by_times) in [
            (50, [None; 4]),
            (60, [None; 4]),
            (74, [None; 4]),
            (75, [Some(60), Some(37), Some(30), Some(30)]),
            (100, [Some(60), Some(50), Some(33), Some(30)]),
            (120, [Some(60), Some(60), Some(40), Some(30)]),
            (144, [Some(60), Some(60), Some(48), Some(36)]),
            (165, [Some(60), Some(60), Some(55), Some(41)]),
            (240, [Some(60); 4]),
        ] {
            for (times, want) in (1..).zip(by_times) {
                assert_eq!(limit_for(hertz, times), want, "{hertz} Hz, {times}x");
            }
        }
        assert_eq!(here(Look { hertz: None, times: 2 }), None);
    }

    #[test]
    fn the_start_says_what_holds_the_rate_and_why() {
        let line = |chosen: Option<&str>, hertz, times, on, deck| told(chosen.map(str::to_owned), Look { hertz, times }, on, deck);
        for (line, want) in [
            (line(None, Some(144), 2, true, false), "60; screen=144 Hz; frame generation=2x; why: nobody chose one, and it goes by the screen"),
            (line(Some("30"), Some(144), 2, true, false), "30; screen=144 Hz; frame generation=2x; why: chosen"),
            (line(None, Some(60), 1, true, false), "the game's own 30; screen=60 Hz; frame generation=off; why: nobody chose one, and below 75 Hz"),
            (line(None, None, 1, true, false), "the game's own 30; screen=a rate Windows does not say; frame generation=off; why: nobody chose one, and without"),
            (line(None, Some(144), 1, false, false), "the game's own 30; screen=144 Hz; frame generation=off; why: nobody chose one, and XIAOHU_NATIVE_FRAME_RATE_BY_SCREEN=0"),
            (line(None, Some(90), 1, true, true), "the game's own 30; screen=90 Hz; frame generation=off; why: nobody chose one, and on a Steam Deck"),
        ] {
            assert!(line.starts_with(&format!("frame rate limit at the start: {want}")), "{line}");
        }
    }
}
