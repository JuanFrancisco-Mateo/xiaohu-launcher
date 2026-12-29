//! The most frames a second where the player chose no number: by the screen (`XIAOHU_NATIVE_FRAME_RATE_BY_SCREEN=0`: the engine's own 30 everywhere;
//! `=old`: the 4.1.0 rule of 30 below 75 Hz and at most 60 from 75 Hz on; `=120`: up to 120, which `XIAOHU_NATIVE_OVER_60=1` asks for as well,
//! together with what the engine needs for it).
//! From Classic's `settings/by_screen.rs` (GPL-3.0-or-later), and the same rule.
//!
//! The engine keeps to 30 by itself, on every card. From 60 Hz on the limit is the screen's rate divided by the pictures there are to each frame,
//! never fewer than the engine's 30 and at most 60: above that people turn on foot faster than they should (the engine takes 1/60 s for the least step
//! there), and scripts that count frames wait longer where fewer are drawn than the limit says. So 60 Hz gets 60 without frame generation and 30 at 2x,
//! and 144 Hz gets 60 with either and 48 at 3x. Below 60 Hz, a screen Windows says nothing of, and a Steam Deck (a steady 30 is what that can hold) keep the engine's own.
//!
//! The number goes the way of a chosen one, into the engine's settings and to our clock. What the player chose in the menu, the file or
//! `XIAOHU_NATIVE_FRAME_RATE` goes before it and is never touched, and `stay_under_screen` holds further back than either where the player wants that.
//! While the game runs the number follows the screen and frame generation some seconds later ([`follow`]).
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use super::{Opt, State};

pub(super) const ROW: &str = "frame_rate";
/// From so many a second on the number is ours.
const LEAST_HERTZ: u32 = 60;
/// The engine's own, and the least that ours is.
const ENGINES: u32 = 30;
const MOST: u32 = 60;
/// `XIAOHU_NATIVE_FRAME_RATE_BY_SCREEN=120`.
const HIGH_MOST: u32 = 120;
/// The 4.1.0 rule (`XIAOHU_NATIVE_FRAME_RATE_BY_SCREEN=old`).
const OLD_LEAST_HERTZ: u32 = 75;
const OLD_MOST: u32 = 60;
/// Every so many frames of the engine's [`follow`] looks.
const EVERY: u32 = 128;

/// Which rule counts where nobody chose a frame rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    /// `0`: the engine's own 30 everywhere.
    Off,
    /// `old`: the 4.1.0 rule (30 below 75 Hz, at most 60 from 75 Hz on).
    Old,
    /// `120`: as [`Rule::Screen`], but up to 120. For trying.
    High,
    /// Default: from 60 Hz on, screen rate by pictures per frame, 30 to 60.
    Screen,
}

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
    /// The rule that counts in this run (`Rule::Off` when off or on a Steam Deck).
    rule: Rule,
    look: Option<Look>,
    /// What it comes to: none outside: nothing is known of the screen; none inside: the engine's own.
    here: Option<Option<u32>>,
}

const NOTHING: Now = Now { rule: Rule::Off, look: None, here: None };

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

fn limit_for_rule(hertz: u32, times: u32, rule: Rule) -> Option<u32> {
    let (least, most) = match rule {
        Rule::Off => return None,
        Rule::Old => (OLD_LEAST_HERTZ, OLD_MOST),
        Rule::Screen => (LEAST_HERTZ, MOST),
        Rule::High => (LEAST_HERTZ, HIGH_MOST),
    };
    (hertz >= least).then(|| (hertz / times.max(1)).clamp(ENGINES, most))
}

#[cfg(test)]
fn limit_for(hertz: u32, times: u32) -> Option<u32> {
    limit_for_rule(hertz, times, Rule::Screen)
}

fn here_for(look: Look, rule: Rule) -> Option<Option<u32>> {
    look.hertz.map(|hertz| limit_for_rule(hertz, look.times, rule))
}

fn parse_rule(raw: Option<&str>) -> Rule {
    match raw.map(|v| v.trim().trim_matches('"')).unwrap_or_default().to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" => Rule::Off,
        "old" | "legacy" => Rule::Old,
        "120" => Rule::High,
        _ => Rule::Screen,
    }
}

/// The switch's own word goes first.
fn rule_with(raw: Option<&str>, over_60: bool) -> Rule {
    if over_60 && raw.is_none_or(|v| v.trim().is_empty()) { Rule::High } else { parse_rule(raw) }
}

fn rule() -> Rule {
    rule_with(std::env::var("XIAOHU_NATIVE_FRAME_RATE_BY_SCREEN").ok().as_deref(), crate::engine::over_60())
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
    let (look, rule, deck) = (read(), rule(), crate::render::is_steam_deck());
    let active = if deck { Rule::Off } else { rule };
    with(|now| *now = Now { rule: active, look: Some(look), here: if active != Rule::Off { here_for(look, active) } else { None } });
    tracing::info!("{}", told(chosen, look, rule, deck));
}

fn told(chosen: Option<String>, look: Look, rule: Rule, deck: bool) -> String {
    let screen = look.hertz.map_or_else(|| "a rate Windows does not say".to_owned(), |hertz| format!("{hertz} Hz"));
    let made = if look.times > 1 { format!("{}x", look.times) } else { "off".to_owned() };
    let active = if deck { Rule::Off } else { rule };
    let ours = look.hertz.and_then(|hertz| limit_for_rule(hertz, look.times, active));
    let why = match () {
        () if chosen.is_some() => "chosen",
        () if rule == Rule::Off => "nobody chose one, and XIAOHU_NATIVE_FRAME_RATE_BY_SCREEN=0 leaves it to the game",
        () if deck => "nobody chose one, and on a Steam Deck it stays the game's",
        () if look.hertz.is_none() => "nobody chose one, and without the screen's rate it stays the game's",
        () if ours.is_none() && rule == Rule::Old => "nobody chose one, and below 75 Hz it stays the game's (XIAOHU_NATIVE_FRAME_RATE_BY_SCREEN=old)",
        () if ours.is_none() => "nobody chose one, and below 60 Hz it stays the game's",
        () if rule == Rule::Old => "nobody chose one, and it goes by the screen's old 60 limit (XIAOHU_NATIVE_FRAME_RATE_BY_SCREEN=old)",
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
    if with(|now| now.rule == Rule::Off) {
        return false;
    }
    let look = read();
    let changed = with(|now| {
        // (A screen that is off, or being switched over, says nothing.)
        if look.hertz.is_none() || now.look.replace(look) != Some(look) {
            return false;
        }
        let next = here_for(look, now.rule);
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
    NOW.set(Now { rule: Rule::Screen, look: Some(read()), here: here_for(read(), Rule::Screen) });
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
            (59, [None; 4]),
            (60, [Some(60), Some(30), Some(30), Some(30)]),
            (74, [Some(60), Some(37), Some(30), Some(30)]),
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
        assert_eq!(here_for(Look { hertz: None, times: 2 }, Rule::Screen), None);
        // With the higher end as a switch.
        assert_eq!([(60, 1), (100, 1), (144, 1), (144, 2), (165, 2), (240, 3), (240, 4)].map(|(hertz, times)| limit_for_rule(hertz, times, Rule::High)), [60, 100, 120, 72, 82, 80, 60].map(Some));
        // The old-rule switch restores the 4.1.0 table (30 below 75 Hz, cap 60 from 75 Hz on).
        for (hertz, by_times) in [
            (60, [None; 4]),
            (75, [Some(60), Some(37), Some(30), Some(30)]),
            (144, [Some(60), Some(60), Some(48), Some(36)]),
            (240, [Some(60); 4]),
        ] {
            for (times, want) in (1..).zip(by_times) {
                assert_eq!(limit_for_rule(hertz, times, Rule::Old), want, "old {hertz} Hz, {times}x");
            }
        }
        assert_eq!(
            [None, Some(""), Some("1"), Some("0"), Some("off"), Some("old"), Some("legacy"), Some("\"old\""), Some("120"), Some("60")]
                .map(parse_rule),
            [Rule::Screen, Rule::Screen, Rule::Screen, Rule::Off, Rule::Off, Rule::Old, Rule::Old, Rule::Old, Rule::High, Rule::Screen]
        );
        assert_eq!([None, Some(" "), Some("0"), Some("1")].map(|raw| rule_with(raw, true)), [Rule::High, Rule::High, Rule::Off, Rule::Screen]);
        assert_eq!([None, Some("120")].map(|raw| rule_with(raw, false)), [Rule::Screen, Rule::High]);
    }

    #[test]
    fn the_start_says_what_holds_the_rate_and_why() {
        let line = |chosen: Option<&str>, hertz, times, rule, deck| told(chosen.map(str::to_owned), Look { hertz, times }, rule, deck);
        for (line, want) in [
            (line(None, Some(144), 2, Rule::Screen, false), "60; screen=144 Hz; frame generation=2x; why: nobody chose one, and it goes by the screen"),
            (line(None, Some(60), 1, Rule::Screen, false), "60; screen=60 Hz; frame generation=off; why: nobody chose one, and it goes by the screen"),
            (line(None, Some(60), 2, Rule::Screen, false), "30; screen=60 Hz; frame generation=2x; why: nobody chose one, and it goes by the screen"),
            (line(Some("30"), Some(144), 2, Rule::Screen, false), "30; screen=144 Hz; frame generation=2x; why: chosen"),
            (line(None, Some(50), 1, Rule::Screen, false), "the game's own 30; screen=50 Hz; frame generation=off; why: nobody chose one, and below 60 Hz"),
            (line(None, Some(60), 1, Rule::Old, false), "the game's own 30; screen=60 Hz; frame generation=off; why: nobody chose one, and below 75 Hz"),
            (line(None, Some(144), 2, Rule::Old, false), "60; screen=144 Hz; frame generation=2x; why: nobody chose one, and it goes by the screen's old 60 limit"),
            (line(None, None, 1, Rule::Screen, false), "the game's own 30; screen=a rate Windows does not say; frame generation=off; why: nobody chose one, and without"),
            (line(None, Some(144), 1, Rule::Off, false), "the game's own 30; screen=144 Hz; frame generation=off; why: nobody chose one, and XIAOHU_NATIVE_FRAME_RATE_BY_SCREEN=0"),
            (line(None, Some(90), 1, Rule::Screen, true), "the game's own 30; screen=90 Hz; frame generation=off; why: nobody chose one, and on a Steam Deck"),
        ] {
            assert!(line.starts_with(&format!("frame rate limit at the start: {want}")), "{line}");
        }
    }
}
