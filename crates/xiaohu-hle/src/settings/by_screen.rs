//! The frame rate limit where nobody has chosen one goes by the screen
//! (`XIAOHU_FRAME_RATE_BY_SCREEN`, on; `0`: the title's own 30 everywhere;
//! `old`: the 4.1.0 rule of 30 below 75 Hz and at most 60 from 75 Hz on; `120`: up to 120).
//!
//! The title keeps to 30 frames a second by itself, on every card. From 60 Hz on the
//! limit is the screen's rate divided by the pictures shown for each frame, never
//! fewer than the title's 30 and at most 60: above that people turn on foot faster than
//! they should (the title takes 1/60 s for the least step there), and scripts that count
//! frames wait longer where fewer are drawn than the limit says. So 60 Hz has 60 without
//! frame generation and 30 with 2x, 144 Hz has 60 with either and 48 with 3x. Below 60 Hz,
//! and where Windows does not say the rate, it stays the title's own.
//!
//! The number is one like the player's own in every way: it goes into the title's
//! settings and to our frame clock by the same calls ([`Opt::written`],
//! [`super::apply_frame_rate_pacing`]), so all that goes by a limit does as with a chosen
//! limit. It counts the frames the title draws, as a chosen one does: that one is never
//! lowered for frame generation, whatever is then shown.
//!
//! A choice always goes before it: the row itself, wherever it was set (the menu, the
//! launcher, both files, the environment, a mode's `-Fps`, `--fps`), and the switches
//! that hold a rate ([`xiaohu_gpu::frame::limited_by_variable`]). A Steam Deck keeps the
//! title's 30: a steady 30 is what it can hold, and its own menu has a limit besides.
//!
//! While the game runs the limit follows the screen and frame generation, seconds later
//! ([`follow`]). A screen that says nothing for a while changes nothing.

use std::sync::atomic::{AtomicU32, Ordering};

use super::{Opt, QUEUED, State};

/// The row of the menu and the file.
pub(super) const ROW: &str = "frame_rate";
/// From this rate on the limit is ours.
const LEAST_HZ: u32 = 60;
/// The title's own limit, and the least that ours is.
const TITLES: u32 = 30;
const MOST: u32 = 60;
/// `XIAOHU_FRAME_RATE_BY_SCREEN=120`.
const HIGH_MOST: u32 = 120;
/// The 4.1.0 rule (`XIAOHU_FRAME_RATE_BY_SCREEN=old`).
const OLD_LEAST_HZ: u32 = 75;
const OLD_MOST: u32 = 60;
/// Every so many of the title's frames [`follow`] looks.
const EVERY: u32 = 128;

/// Which rule counts where nobody chose a frame rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    /// `0`: the title's own 30 everywhere.
    Off,
    /// `old`: the 4.1.0 rule (30 below 75 Hz, at most 60 from 75 Hz on).
    Old,
    /// `120`: as [`Rule::Screen`], but up to 120. For trying.
    High,
    /// Default: from 60 Hz on, screen rate divided by pictures per frame, 30 to 60.
    Screen,
}

/// What the limit goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Look {
    /// The screen's rate as Windows has it now, to whole Hz (59.94 is 60); `None`: not said.
    pub(super) hz: Option<u32>,
    /// The pictures shown for each of the title's frames; 1 without frame generation.
    pub(super) times: u32,
}

/// What "default" is on this screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Here {
    /// `None`: the title's own.
    limit: Option<u32>,
}

#[derive(Clone, Copy, Debug)]
struct Now {
    /// Which rule has a say in this run (`Rule::Off` when off, on a Steam Deck, or another
    /// switch holds a rate). (Not before the title's settings are hooked: by our clock alone
    /// its time would run fast.)
    rule: Rule,
    look: Option<Look>,
    here: Option<Here>,
}

const NOTHING: Now = Now { rule: Rule::Off, look: None, here: None };

#[cfg(not(test))]
fn with<T>(f: impl FnOnce(&mut Now) -> T) -> T {
    static NOW: std::sync::Mutex<Now> = std::sync::Mutex::new(NOTHING);
    f(&mut NOW.lock().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(not(test))]
fn read() -> Look {
    Look {
        hz: xiaohu_gpu::shown_screen_rate().map(|hz| hz.round() as u32),
        times: xiaohu_gpu::dlssfg::times_to_be(),
    }
}

#[cfg(test)]
thread_local! {
    static NOW: std::cell::Cell<Now> = const { std::cell::Cell::new(NOTHING) };
    static READ: std::cell::Cell<Look> = const { std::cell::Cell::new(Look { hz: None, times: 1 }) };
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

/// The rule in force on a screen of `hz` with `times` pictures shown for each frame.
#[cfg(test)]
pub(super) fn begin_for_test(hz: Option<u32>, times: u32) {
    read_for_test(hz, times);
    let look = read();
    NOW.set(Now { rule: Rule::Screen, look: Some(look), here: here_for(look, Rule::Screen) });
}

/// The screen and frame generation from now on.
#[cfg(test)]
pub(super) fn read_for_test(hz: Option<u32>, times: u32) {
    READ.set(Look { hz, times });
}

#[cfg(test)]
pub(super) fn end_for_test() {
    NOW.set(NOTHING);
}

/// Whether this is a Steam Deck. (The tests ask no graphics card.)
fn deck() -> bool {
    !cfg!(test) && xiaohu_gpu::dxgi::selected_is_steam_deck()
}

/// The limit on a screen of `hz` with `times` pictures shown for each of the title's
/// frames; `None`: the title's own. The launcher has the same rule
/// (`Get-ScreenFrameRate` in `scripts/launch-checks.ps1`), and its test the same table.
fn limit_for_rule(hz: u32, times: u32, rule: Rule) -> Option<u32> {
    let (least, most) = match rule {
        Rule::Off => return None,
        Rule::Old => (OLD_LEAST_HZ, OLD_MOST),
        Rule::Screen => (LEAST_HZ, MOST),
        Rule::High => (LEAST_HZ, HIGH_MOST),
    };
    (hz >= least).then(|| (hz / times.max(1)).clamp(TITLES, most))
}

#[cfg(test)]
fn limit_for(hz: u32, times: u32) -> Option<u32> {
    limit_for_rule(hz, times, Rule::Screen)
}

fn here_for(look: Look, rule: Rule) -> Option<Here> {
    look.hz.map(|hz| Here { limit: limit_for_rule(hz, look.times, rule) })
}

fn parse_rule(raw: Option<&str>) -> Rule {
    match raw.map(xiaohu_core::switch::unquoted).unwrap_or_default().to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" => Rule::Off,
        "old" | "legacy" => Rule::Old,
        "120" => Rule::High,
        _ => Rule::Screen,
    }
}

fn rule() -> Rule {
    let val = std::env::var("XIAOHU_FRAME_RATE_BY_SCREEN")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| std::env::var("VICTORY_FRAME_RATE_BY_SCREEN").ok().filter(|v| !v.trim().is_empty()));
    parse_rule(val.as_deref())
}

/// The limit of the rule in force now, for `o` where nobody has chosen.
pub(super) fn in_force(o: &Opt) -> Option<f64> {
    if o.def.key == ROW { limit() } else { None }
}

pub(super) fn limit() -> Option<f64> {
    with(|now| now.here).and_then(|here| here.limit).map(f64::from)
}

/// The number "default" stands for on this screen, for the row's text; `None`: the rule
/// has no say here, and the title's own value is shown as for every other row.
pub(super) fn number(o: &Opt) -> Option<u32> {
    if o.def.key != ROW {
        return None;
    }
    let here = with(|now| now.here)?;
    Some(here.limit.or(o.title.map(|v| v.round() as u32)).unwrap_or(TITLES))
}

/// The choice that stands in the way of the rule, and where it was made. `asked`:
/// `VICTORY_MENU_FPS` as this start has it: "no limit" stands there beside an interval of 0,
/// and by itself it reaches no row. `switch`: a switch that holds a rate.
fn chosen(o: &Opt, asked: Option<&str>, switch: Option<&str>) -> Option<(String, String)> {
    let row = match (&o.env, o.running) {
        (Some((_, v)), _) => Some(o.number(*v)),
        (None, Some(i)) => Some(o.def.choices[i].text.to_owned()),
        (None, None) => None,
    };
    if let Some(value) = row {
        return Some((value, o.source.label().to_owned()));
    }
    if let Some(name) = switch {
        return Some(("a limit of its own".to_owned(), name.to_owned()));
    }
    let asked = asked.map(xiaohu_core::switch::unquoted).unwrap_or_default();
    (asked == "1000" || asked == "0" || asked.eq_ignore_ascii_case("uncapped"))
        .then(|| ("uncapped".to_owned(), "VICTORY_MENU_FPS".to_owned()))
}

/// The start: the settings are read, and the title's are hooked. Says once what holds the
/// frame rate and why.
pub(super) fn begin(s: &State) {
    let Some(o) = s.opts.iter().find(|o| o.def.key == ROW) else {
        return;
    };
    let look = read();
    let asked = std::env::var("VICTORY_MENU_FPS").ok();
    let own = chosen(o, asked.as_deref(), xiaohu_gpu::frame::limited_by_variable());
    let (rule, deck) = (rule(), deck());
    // Beside a choice of the row's the rule only says what "default" would be.
    let row = o.env.is_some() || o.running.is_some();
    let active = if !deck && (row || own.is_none()) { rule } else { Rule::Off };
    with(|now| *now = Now { rule: active, look: Some(look), here: if active != Rule::Off { here_for(look, active) } else { None } });
    if own.is_none() && let Some(limit) = limit() {
        super::apply_frame_rate_pacing(Some(limit), false);
    }
    tracing::info!("{}", told(own.as_ref(), look, rule, deck));
}

/// The line of [`begin`].
fn told(own: Option<&(String, String)>, look: Look, rule: Rule, deck: bool) -> String {
    let screen = look.hz.map_or_else(|| "a rate Windows does not say".to_owned(), |hz| format!("{hz} Hz"));
    let made = if look.times > 1 { format!("{}x", look.times) } else { "off".to_owned() };
    let (limit, why) = match own {
        Some((value, by)) => (value.clone(), format!("chosen ({by})")),
        None => {
            let active = if deck { Rule::Off } else { rule };
            let ours = look.hz.and_then(|hz| limit_for_rule(hz, look.times, active));
            let why = if rule == Rule::Off {
                "nobody chose one, and XIAOHU_FRAME_RATE_BY_SCREEN=0 leaves it to the game"
            } else if deck {
                "nobody chose one, and on a Steam Deck it stays the game's"
            } else if look.hz.is_none() {
                "nobody chose one, and without the screen's rate it stays the game's"
            } else if ours.is_none() && rule == Rule::Old {
                "nobody chose one, and below 75 Hz it stays the game's (XIAOHU_FRAME_RATE_BY_SCREEN=old)"
            } else if ours.is_none() {
                "nobody chose one, and below 60 Hz it stays the game's"
            } else if rule == Rule::Old {
                "nobody chose one, and it goes by the screen's old 60 limit (XIAOHU_FRAME_RATE_BY_SCREEN=old)"
            } else {
                "nobody chose one, and it goes by the screen (XIAOHU_FRAME_RATE_BY_SCREEN)"
            };
            (ours.map_or_else(|| format!("the game's own {TITLES}"), |n| n.to_string()), why.to_owned())
        }
    };
    format!("frame rate limit at the start: {limit}; screen={screen}; frame generation={made}; why: {why}")
}

/// The row was set in the menu while the game runs, to a number or back to its default.
/// The switches it took the place of ([`xiaohu_gpu::frame::set_menu_frame_rate`]) hold
/// nothing any more. `hooked`: the title's settings can be reached.
pub(super) fn row_given(hooked: bool) {
    if !hooked {
        return;
    }
    let active = if xiaohu_gpu::frame::limited_by_variable().is_none() && !deck() { rule() } else { Rule::Off };
    let look = read();
    with(|now| *now = Now { rule: active, look: Some(look), here: if active != Rule::Off { here_for(look, active) } else { None } });
}

/// Whether [`follow`] is to look in this frame of the title's.
#[inline]
pub(super) fn due() -> bool {
    static FRAMES: AtomicU32 = AtomicU32::new(0);
    FRAMES.fetch_add(1, Ordering::Relaxed) % EVERY == EVERY - 1
}

/// Takes up another screen, another rate of it, or frame generation turned on or off, once
/// two looks in a row found the same. A player's own number stays, and only what
/// "default" would be goes along.
pub(super) fn follow(s: &mut State) {
    if with(|now| now.rule == Rule::Off) {
        return;
    }
    let look = read();
    let Some(o) = s.opts.iter_mut().find(|o| o.def.key == ROW) else {
        return;
    };
    let was = o.text(None);
    let changed = with(|now| {
        // (A screen that is off, or being switched over, says nothing.)
        if look.hz.is_none() || now.look.replace(look) != Some(look) {
            return false;
        }
        let next = here_for(look, now.rule);
        std::mem::replace(&mut now.here, next) != next
    });
    if !changed || o.wanted.is_some() || o.env.is_some() {
        return;
    }
    o.queued = Some(None);
    super::apply_frame_rate_pacing(limit(), false);
    QUEUED.store(true, Ordering::Release);
    tracing::info!("in effect: changed: key={ROW}; was={was}; now={}; source=the screen; when=now", o.text(None));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Source;
    use xiaohu_game::settings::SETTINGS;

    fn row() -> Opt {
        Opt {
            def: SETTINGS.iter().find(|s| s.key == ROW).unwrap(),
            wanted: None,
            running: None,
            running_env: None,
            queued: None,
            title: Some(30.0),
            env: None,
            source: Source::Default,
        }
    }

    /// The launcher's checks have the same rows (`$rateRows` in `scripts/launcher-gui.ps1`).
    #[test]
    fn the_limit_goes_by_the_screen_and_the_pictures_shown() {
        for (hz, by_times) in [
            (50.0_f64, [None; 4]),
            (59.94, [Some(60), Some(30), Some(30), Some(30)]),
            (60.0, [Some(60), Some(30), Some(30), Some(30)]),
            (74.97, [Some(60), Some(37), Some(30), Some(30)]),
            (75.0, [Some(60), Some(37), Some(30), Some(30)]),
            (100.0, [Some(60), Some(50), Some(33), Some(30)]),
            (119.88, [Some(60), Some(60), Some(40), Some(30)]),
            (120.0, [Some(60), Some(60), Some(40), Some(30)]),
            (144.0, [Some(60), Some(60), Some(48), Some(36)]),
            (165.0, [Some(60), Some(60), Some(55), Some(41)]),
            (240.0, [Some(60); 4]),
        ] {
            for (i, want) in by_times.into_iter().enumerate() {
                let times = i as u32 + 1;
                assert_eq!(limit_for(hz.round() as u32, times), want, "{hz} Hz, {times}x");
            }
        }
        for times in 1..=4 {
            assert_eq!(here_for(Look { hz: None, times }, Rule::Screen), None, "a rate that cannot be read, {times}x");
        }
        // With the higher end as a switch.
        assert_eq!([(60, 1), (100, 1), (144, 1), (144, 2), (165, 2), (240, 3), (240, 4)].map(|(hz, times)| limit_for_rule(hz, times, Rule::High)), [60, 100, 120, 72, 82, 80, 60].map(Some));
        // The old-rule switch restores the 4.1.0 table (30 below 75 Hz, cap 60 from 75 Hz on).
        for (hz, by_times) in [
            (60u32, [None; 4]),
            (75, [Some(60), Some(37), Some(30), Some(30)]),
            (144, [Some(60), Some(60), Some(48), Some(36)]),
            (240, [Some(60); 4]),
        ] {
            for (i, want) in by_times.into_iter().enumerate() {
                let times = i as u32 + 1;
                assert_eq!(limit_for_rule(hz, times, Rule::Old), want, "old {hz} Hz, {times}x");
            }
        }
        assert_eq!(
            [None, Some(""), Some("1"), Some("0"), Some("off"), Some("old"), Some("legacy"), Some("\"old\""), Some("120"), Some("60")]
                .map(parse_rule),
            [Rule::Screen, Rule::Screen, Rule::Screen, Rule::Off, Rule::Off, Rule::Old, Rule::Old, Rule::Old, Rule::High, Rule::Screen]
        );
    }

    #[test]
    fn every_kind_of_own_choice_stays() {
        begin_for_test(Some(144), 2);
        let mut free = row();
        assert_eq!((chosen(&free, None, None), free.written()), (None, Some(60.0)));
        // Lines that say nothing.
        for blank in ["", " ", "default", "3", "\"\""] {
            assert_eq!(chosen(&free, Some(blank), None), None, "{blank:?}");
        }
        // The row, wherever it was set, 30 and "uncapped" too.
        for source in [Source::SettingsIni, Source::VictorySettings, Source::EnvOrLauncher, Source::Profile, Source::F1Menu] {
            for text in ["30", "47", "60", "uncapped"] {
                let mut o = row();
                o.running = o.def.choices.iter().position(|c| c.text == text);
                (o.wanted, o.source) = (o.running, source);
                let value = o.def.choices[o.running.unwrap()].value;
                assert_eq!(chosen(&o, None, None), Some((text.to_owned(), source.label().to_owned())));
                assert_eq!(o.written(), Some(value), "{text}, {source:?}");
            }
        }
        free.env = Some(("30".to_owned(), 30.0));
        assert_eq!((chosen(&free, None, None).unwrap().0, free.written()), ("30".to_owned(), Some(30.0)));
        free.env = None;
        // The switches that hold a rate, and "no limit" in a file that nobody else reads.
        for name in ["XIAOHU_FPS_CAP", "XIAOHU_FRAME_INTERVAL_MS", "XIAOHU_FRAME_INTERVAL_US", "XIAOHU_REFLEX_FPS"] {
            assert_eq!(chosen(&free, None, Some(name)).unwrap().1, name);
        }
        for none in ["1000", "uncapped", "0"] {
            assert_eq!(chosen(&free, Some(none), None).unwrap().0, "uncapped", "{none}");
        }
        end_for_test();
    }

    #[test]
    fn the_start_says_what_holds_the_rate_and_why() {
        let look = |hz, times| Look { hz, times };
        let own = ("30".to_owned(), "F1 menu / settings.ini".to_owned());
        for (line, want) in [
            (told(None, look(Some(144), 2), Rule::Screen, false), "60; screen=144 Hz; frame generation=2x; why: nobody chose one, and it goes by the screen"),
            (told(None, look(Some(60), 1), Rule::Screen, false), "60; screen=60 Hz; frame generation=off; why: nobody chose one, and it goes by the screen"),
            (told(None, look(Some(60), 2), Rule::Screen, false), "30; screen=60 Hz; frame generation=2x; why: nobody chose one, and it goes by the screen"),
            (told(Some(&own), look(Some(144), 2), Rule::Screen, false), "30; screen=144 Hz; frame generation=2x; why: chosen (F1 menu / settings.ini)"),
            (told(None, look(Some(50), 1), Rule::Screen, false), "the game's own 30; screen=50 Hz; frame generation=off; why: nobody chose one, and below 60 Hz"),
            (told(None, look(Some(60), 1), Rule::Old, false), "the game's own 30; screen=60 Hz; frame generation=off; why: nobody chose one, and below 75 Hz"),
            (told(None, look(Some(144), 2), Rule::Old, false), "60; screen=144 Hz; frame generation=2x; why: nobody chose one, and it goes by the screen's old 60 limit"),
            (told(None, look(None, 1), Rule::Screen, false), "the game's own 30; screen=a rate Windows does not say; frame generation=off; why: nobody chose one, and without"),
            (told(None, look(Some(144), 1), Rule::Off, false), "the game's own 30; screen=144 Hz; frame generation=off; why: nobody chose one, and XIAOHU_FRAME_RATE_BY_SCREEN=0"),
            (told(None, look(Some(90), 1), Rule::Screen, true), "the game's own 30; screen=90 Hz; frame generation=off; why: nobody chose one, and on a Steam Deck"),
        ] {
            assert!(line.starts_with(&format!("frame rate limit at the start: {want}")), "{line}");
        }
    }

    #[test]
    fn the_row_names_the_number() {
        let _lang_guard = crate::settings::I18N_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        xiaohu_core::i18n::set_language(Some("en"));
        let o = row();
        assert_eq!(o.display_text(None), "Title (30)", "without the rule as before");
        begin_for_test(Some(144), 2);
        assert_eq!((o.display_text(None).as_str(), o.text(None).as_str()), ("Default (60 on this screen)", "default (60 on this screen)"));
        begin_for_test(Some(75), 2);
        assert_eq!(o.display_text(None), "Default (37 on this screen)");
        begin_for_test(Some(60), 1);
        assert_eq!((o.display_text(None).as_str(), o.written()), ("Default (60 on this screen)", Some(60.0)));
        begin_for_test(Some(60), 2);
        assert_eq!((o.display_text(None).as_str(), o.written()), ("Default (30 on this screen)", Some(30.0)));
        begin_for_test(Some(50), 1);
        assert_eq!((o.display_text(None).as_str(), o.written()), ("Default (30 on this screen)", None));
        end_for_test();
    }
}
