//! The render scale in F1: a bar from 33 to 100 percent of the picture's width, with the upscaler's six modes as marks on it. It is the row
//! `upscaler_mode` and nothing beside it: a mode is a place on the bar, and every other percent is a choice of the row like the modes are. Moving it is
//! shown at once and given when the player lets go: each change stops the picture for a moment.
use std::time::{Duration, Instant};

use super::base::core::i18n;
use super::base::game::settings::{Setting, Target};
use super::base::gpu::overlay::dmenu::{Knob, MARKS};
use super::{Opt, Pick, State, menu};
use crate::render::upscaler;

pub(super) const LEAST: u32 = 33;
pub(super) const MOST: u32 = 100;
/// The percents of the modes, and the word each has in the settings' file.
pub(super) const MODES: [(u32, &str); MARKS] =
    [(33, "ultra performance"), (50, "performance"), (58, "balanced"), (67, "quality"), (77, "ultra quality"), (100, "native")];

/// How long a moved bar rests before its value is given. (The mouse gives it when it lets go.) Longer than a held key pauses.
const REST: Duration = Duration::from_millis(450);
/// How long a held key pauses at a mode.
const PAUSE: Duration = Duration::from_millis(300);

/// A bar that was moved, and whose value is not given yet.
#[derive(Clone, Copy, Debug)]
pub(super) struct Moved {
    pub(super) opt: usize,
    pub(super) to: u32,
    due: Instant,
    /// The mouse has it.
    pub(super) held: bool,
}

pub(super) fn is(def: &Setting) -> bool {
    def.target == Target::UpscalerScale
}

/// The percent nearest to a part.
pub(super) fn percent(part: f64) -> u32 {
    ((part * 100.0).round() as u32).clamp(LEAST, MOST)
}

/// The choice of a percent: each has one.
pub(super) fn pick(def: &Setting, n: u32) -> Pick {
    def.choices.iter().position(|c| percent(c.value) == n)
}

/// A choice that belongs in the list of the modes: the numbers between them are on the bar.
pub(super) fn is_mode(text: &str) -> bool {
    MODES.iter().any(|(_, mode)| *mode == text)
}

/// The part of the width a choice of the row draws; without one what Classic says, else ours.
pub(super) fn part(opt: &Opt, pick: Pick) -> f64 {
    let value = |text: &str| super::parse(opt.def, text).flatten().map(|i| opt.def.choices[i].value).or_else(|| text.parse().ok());
    pick.map(|i| opt.def.choices[i].value).or_else(|| value(opt.classic.as_deref()?)).unwrap_or_else(upscaler::part_unsaid)
}

/// The part that is shown: where the bar is moved to, what a variable says, or what is chosen.
pub(super) fn shown_part(s: &State, o: usize) -> f64 {
    let opt = &s.opts[o];
    match (s.menu.look.moved.filter(|moved| moved.opt == o), &opt.env) {
        (Some(moved), _) => part(opt, pick(opt.def, moved.to)),
        (None, Some((_, fixed))) => *fixed,
        (None, None) => part(opt, opt.wanted),
    }
}

/// A part in words: "Quality 67%", "Custom 71%". All of it is DLAA under DLSS, and anti-aliasing alone under the others.
pub(super) fn words(part: f64, dlss: bool) -> String {
    let n = percent(part);
    let name = match MODES.iter().find(|(of, _)| *of == n) {
        Some((MOST, _)) if dlss => "DLAA".to_owned(),
        Some((MOST, _)) => i18n::text("look.scale.native_aa").to_owned(),
        Some((_, mode)) => i18n::text(&format!("menu.choice.{}", mode.replace(' ', "_"))).to_owned(),
        None => i18n::text("look.scale.custom").to_owned(),
    };
    let mut letters = name.chars();
    let name: String = letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default();
    i18n::format("look.scale.value", &[&name, &n])
}

/// Whether DLSS is what upscales, as far as the choices go.
pub(super) fn by_dlss(s: &State) -> bool {
    let row = s.opts.iter().find(|o| o.def.target == Target::Upscaler);
    let says = row.and_then(|o| o.env.as_ref().map(|e| e.1).or_else(|| o.wanted.map(|i| o.def.choices[i].value)));
    says.map_or_else(crate::render::dlss::there, |which| which == 1.0)
}

/// The last percent the bar goes to, and the text that says why that is not 100.
///
/// (Beside "60 fps" it ends there too: what that gives the row stands until the player moves the bar, and then his choice counts, `base/sixty_own.rs`.)
pub(super) fn end(output: (u32, u32)) -> (u32, Option<&'static str>) {
    let lit = upscaler::last_percent([output.0, output.1]);
    if lit < MOST {
        (lit.max(LEAST), Some("look.scale.wide"))
    } else {
        (MOST, None)
    }
}

/// `n`, `by` to the right or the left: to whole tens in steps of ten, and past no mode. What lies past the end stays until it is moved back.
pub(super) fn step(n: u32, right: bool, by: u32, end: u32) -> u32 {
    let by = by.max(1);
    if right {
        if n >= end {
            return n;
        }
        let next = (n / by + 1) * by;
        MODES.iter().map(|m| m.0).find(|&mode| mode > n).map_or(next, |mode| mode.min(next)).min(end)
    } else {
        let next = n.saturating_sub(1) / by * by;
        MODES.iter().rev().map(|m| m.0).find(|&mode| mode < n).map_or(next, |mode| mode.max(next)).clamp(LEAST, end)
    }
}

/// What lies under a place of the bar, from 0 to 1: a mode beside it catches the mouse.
pub(super) fn under(place: f32, end: u32) -> u32 {
    let n = LEAST + (place.clamp(0.0, 1.0) * (end - LEAST) as f32).round() as u32;
    MODES.iter().map(|m| m.0).find(|&mode| mode <= end && mode.abs_diff(n) <= 1).unwrap_or(n)
}

/// The bar as it is painted.
pub(super) fn knob(part: f64, end: u32) -> Knob {
    let place = |n: u32| (f32::from(u16::MAX) * (n.clamp(LEAST, end) - LEAST) as f32 / (end - LEAST).max(1) as f32).round() as u16;
    Knob { at: place(percent(part)), marks: MODES.map(|(n, _)| place(n)) }
}

/// The end of the bar as the settings stand.
pub(super) fn end_now(s: &State) -> (u32, Option<&'static str>) {
    end(super::look::output_size(s))
}

/// A key's step, or the arrow of a pad: bigger while it is held or with Shift.
pub(super) fn key(s: &mut State, o: usize, right: bool, now: Instant) {
    let shift = s.menu.last_vks.iter().any(|vk| matches!(vk, 0x10 | 0xA0 | 0xA1));
    let by = match s.menu.repeats {
        _ if shift => 10,
        0..=8 => 1,
        _ => 5,
    };
    let to = step(percent(shown_part(s, o)), right, by, end_now(s).0);
    if s.menu.repeats > 0
        && MODES.iter().any(|m| m.0 == to)
        && let Some((_, next)) = &mut s.menu.repeat
    {
        *next = now + PAUSE;
    }
    s.menu.look.moved = Some(Moved { opt: o, to, due: now + REST, held: false });
}

/// The mouse presses on the bar of row `o`, or drags it: `place` from 0 to 1. Whether that moves it.
pub(super) fn drag(s: &mut State, o: usize, place: f32, now: Instant) -> bool {
    let to = under(place, end_now(s).0);
    let was = s.menu.look.moved.replace(Moved { opt: o, to, due: now + REST, held: true });
    was.is_none_or(|was| was.to != to || was.opt != o)
}

/// Gives the value of a moved bar: kept, and in force. One that is back where it was gives nothing.
pub(super) fn give(s: &mut State) {
    let Some(moved) = s.menu.look.moved.take() else { return };
    // (Moved away and back: what nobody chose stays unchosen, and 0.6667 of a variable what it is.)
    if percent(shown_part(s, moved.opt)) != moved.to {
        let to = pick(s.opts[moved.opt].def, moved.to);
        // (Moved beside "60 fps": the row is the player's from here on. One that only was touched stays what it was.)
        super::base::sixty_own::by_hand(s, super::look::Item::Opt(moved.opt));
        menu::change(s, moved.opt, to);
    }
}

/// Gives it once it has rested, and no key that moves it is down. Whether it did.
pub(super) fn rested(s: &mut State, key_down: bool, now: Instant) -> bool {
    let due = s.menu.look.moved.is_some_and(|moved| !moved.held && !key_down && now >= moved.due);
    if due {
        give(s);
    }
    due
}

#[cfg(test)]
mod tests {
    use super::super::base::game::settings::SETTINGS;
    use super::*;

    fn row() -> &'static Setting {
        SETTINGS.iter().find(|s| s.key == "upscaler_mode").unwrap()
    }

    fn opt(wanted: Pick, classic: Option<&str>) -> Opt {
        Opt { def: row(), wanted, running: wanted, title: None, classic: classic.map(str::to_owned), env: None, ready: true }
    }

    #[test]
    fn every_percent_is_a_choice_and_the_modes_are_places_on_the_bar() {
        assert_eq!(row().choices.len(), 68);
        for n in LEAST..=MOST {
            assert_eq!(row().choices.iter().filter(|c| percent(c.value) == n).count(), 1, "{n}");
            let at = pick(row(), n).unwrap();
            assert_eq!(percent(part(&opt(Some(at), None), Some(at))), n);
            assert_eq!(MODES.iter().find(|m| m.0 == n).map(|m| m.1), is_mode(row().choices[at].text).then_some(row().choices[at].text));
        }
        // The exact parts the modes always had.
        for (n, part) in [(100, 1.0), (77, 0.77), (67, 2.0 / 3.0), (58, 0.58), (50, 0.5), (33, 1.0 / 3.0)] {
            assert_eq!(row().choices[pick(row(), n).unwrap()].value, part, "{n}");
        }
    }

    #[test]
    fn nobody_s_choice_is_ours_or_classics() {
        assert_eq!(percent(part(&opt(None, None), None)), 67);
        assert_eq!(part(&opt(None, Some("balanced")), None), 0.58);
        assert_eq!(part(&opt(None, Some("0.71")), None), 0.71);
        assert_eq!(part(&opt(None, Some("0.712")), None), 0.712);
    }

    #[test]
    fn keys_reach_every_percent_and_stop_at_both_ends() {
        let mut n = LEAST;
        assert_eq!(step(n, false, 10, MOST), LEAST);
        while n < MOST {
            assert_eq!(step(n, true, 1, MOST), n + 1);
            assert_eq!(step(n + 1, false, 1, MOST), n);
            n += 1;
        }
        assert_eq!(step(MOST, true, 1, MOST), MOST);
        // In tens, and past no mode.
        assert_eq!([(34, true), (40, true), (61, true), (90, true), (58, false), (45, false)].map(|(n, right)| step(n, right, 10, MOST)), [40, 50, 67, 100, 50, 40]);
    }

    #[test]
    fn the_mouse_is_caught_by_a_mode_beside_it() {
        for n in LEAST..=MOST {
            let place = (n - LEAST) as f32 / (MOST - LEAST) as f32;
            let near = MODES.iter().map(|m| m.0).find(|m| m.abs_diff(n) <= 1);
            assert_eq!(under(place, MOST), near.unwrap_or(n), "{n}");
        }
        assert_eq!((under(-1.0, MOST), under(2.0, MOST), under(2.0, 80)), (LEAST, MOST, 80));
        let knob = knob(1.0, MOST);
        assert_eq!((knob.at, knob.marks[0], knob.marks[MARKS - 1]), (u16::MAX, 0, u16::MAX));
        assert!(knob.marks.is_sorted());
    }

    /// On a very wide picture it ends at 4096 pixels; what was chosen past that stays until it is moved. ("60 fps" does not end it: who moves it has chosen.)
    #[test]
    fn it_ends_where_more_cannot_be_drawn() {
        assert_eq!(end((2560, 1440)), (100, None));
        assert_eq!(end((3840, 2160)), (100, None));
        assert_eq!(end((5120, 1440)), (80, Some("look.scale.wide")));
        assert_eq!((step(100, true, 1, 80), step(100, false, 1, 80), step(80, true, 1, 80)), (100, 80, 80));
    }

    #[test]
    fn it_has_a_name_a_number_and_dlaa_at_its_end() {
        // (In whatever language another test has just chosen.)
        assert!([(0.71, "71"), (2.0 / 3.0, "67"), (0.58, "58"), (0.7123, "71")].iter().all(|&(part, n)| words(part, true).contains(n)));
        assert!(words(1.0, true).contains("DLAA") && words(1.0, true).contains("100") && !words(1.0, false).contains("DLAA"));
    }
}
