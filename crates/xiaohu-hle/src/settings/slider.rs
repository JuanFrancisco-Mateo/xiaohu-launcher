//! The bar of a row whose choices are whole numbers side by side
//! ([`xiaohu_game::settings::Slider`]): where a choice lies on it, and which one
//! a key, a drag or a click gives. The menu ([`super::menu`]) moves it and
//! `xiaohu_gpu::overlay` draws it.
//!
//! From the left: a notch for the default (the title's own value), the
//! numbers, a notch for the last choice (no number: "Unlimited").
//!
//! A bar in percent (the render scale) has no notches: its default is one of
//! its numbers, and stands there.

use std::time::{Duration, Instant};

use xiaohu_game::settings::{Setting, Slider};

use super::Pick;

/// A place on the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum At {
    Default,
    Number(u32),
    /// The last choice, which is no number.
    End,
}

/// The part of the bar between a notch at its end and the first number.
const NOTCH: f32 = 0.05;
/// A press this near the knob takes the knob where it is, and the first so much
/// of a drag moves nothing: a click changes no number by one.
pub(super) const GRIP: f32 = 0.008;
/// How near a stop a drag catches on it, as a part of the numbers.
const CATCH: f32 = 0.012;

/// How long a moved bar rests before its value is given (it is given at once
/// where the mouse lets go, or with Enter / A). Longer than a held key pauses.
pub(super) const REST: Duration = Duration::from_millis(450);
/// How long a held key pauses at a stop.
pub(super) const PAUSE: Duration = Duration::from_millis(350);
/// The least time between two pictures of the menu while the mouse drags: each
/// is drawn on the thread that presents.
pub(super) const REDRAW: Duration = Duration::from_millis(40);

/// A bar that was moved and whose value is not given yet, or that the mouse holds.
#[derive(Debug, Clone, Copy)]
pub(super) struct Moved {
    /// The row (`State::opts`).
    pub(super) opt: usize,
    pub(super) to: Pick,
    /// When `to` is given; `None`: it was.
    pub(super) due: Option<Instant>,
    /// The mouse holds it.
    pub(super) dragged: bool,
    /// Where the mouse took it (the part of the bar), until it moved from there.
    pub(super) taken_at: Option<f32>,
}

/// The step of the `repeats`th repeat of a held key: one by one for most of a
/// second, then by five, then by ten.
pub(super) fn held_step(repeats: u32) -> u32 {
    match repeats {
        0..=6 => 1,
        7..=14 => 5,
        _ => 10,
    }
}

/// The bar of a row on a screen.
#[derive(Debug, Clone)]
pub(super) struct Bar {
    def: &'static Setting,
    spec: &'static Slider,
    least: u32,
    most: u32,
    big_step: u32,
    /// Rising, between `least` and `most`.
    stops: Vec<u32>,
}

impl Bar {
    /// The bar of `def` on a screen of `hz` (0: not known), if it is a row with one.
    pub(super) fn of(def: &'static Setting, hz: u32) -> Option<Bar> {
        let spec = def.slider()?;
        let &Slider { least, most, by_screen, stops, big_step, .. } = spec;
        let highest = def.choices.iter().filter_map(|c| spec.number(c.text)).max()?;
        let hz = if by_screen { hz } else { 0 };
        let most = most.max(hz).min(highest);
        let mut stops: Vec<u32> = stops
            .iter()
            .copied()
            .chain([hz, hz / 2])
            .filter(|n| (least..=most).contains(n))
            .collect();
        stops.sort_unstable();
        stops.dedup();
        Some(Bar { def, spec, least, most, big_step, stops })
    }

    /// The same bar, which ends at `most`. What is chosen past that stays chosen.
    pub(super) fn ending_at(mut self, most: u32) -> Bar {
        self.most = most.clamp(self.least, self.most);
        self.stops.retain(|&n| n <= most);
        self
    }

    /// Whether it is the render scale's, in percent.
    pub(super) fn in_percent(&self) -> bool {
        self.spec.usual.is_some()
    }

    /// The name of a number that has one.
    pub(super) fn name(&self, n: u32) -> Option<&'static str> {
        self.spec.name(n)
    }

    /// The text of the choice at `i`.
    pub(super) fn choice(&self, i: usize) -> &'static str {
        self.def.choices[i].text
    }

    /// The number at `at`; the default's own on a bar in percent.
    pub(super) fn number(&self, at: At) -> Option<u32> {
        match at {
            At::Number(n) => Some(n),
            At::Default => self.spec.usual,
            At::End => None,
        }
    }

    /// How wide the notch at each end is.
    fn notch(&self) -> f32 {
        if self.in_percent() { 0.0 } else { NOTCH }
    }

    pub(super) fn big_step(&self) -> u32 {
        self.big_step
    }

    pub(super) fn is_stop(&self, at: At) -> bool {
        matches!(at, At::Number(n) if self.stops.contains(&n))
    }

    /// Where the choice `pick` lies.
    pub(super) fn at(&self, pick: Pick) -> At {
        match pick.and_then(|i| self.def.choices.get(i)) {
            None => At::Default,
            Some(choice) => self.spec.number(choice.text).map_or(At::End, At::Number),
        }
    }

    /// The choice at `at`.
    pub(super) fn pick(&self, at: At) -> Pick {
        match at {
            At::Default => None,
            At::Number(n) => self.def.choices.iter().position(|c| self.spec.number(c.text) == Some(n)),
            At::End => self.def.choices.len().checked_sub(1),
        }
    }

    /// The place `by` to the left or the right of `at`. It does not go round,
    /// goes to whole fives and tens in steps of them, and passes no stop.
    pub(super) fn step(&self, at: At, right: bool, by: u32) -> At {
        let by = by.max(1);
        // (In percent there is nothing beside the numbers to go to.)
        let at = self.number(at).filter(|_| self.in_percent()).map_or(at, At::Number);
        if let At::Number(n) = at
            && self.in_percent()
            && (if right { n >= self.most } else { n <= self.least })
        {
            return at;
        }
        match (at, right) {
            (At::Default, true) => At::Number(self.least),
            (At::Default, false) => At::Default,
            (At::End, true) => At::End,
            (At::End, false) => At::Number(self.most),
            (At::Number(n), true) if n >= self.most => At::End,
            (At::Number(n), true) => {
                let next = (n / by + 1) * by;
                let stop = self.stops.iter().copied().find(|&s| s > n);
                At::Number(stop.map_or(next, |s| s.min(next)).clamp(self.least, self.most))
            }
            (At::Number(n), false) if n <= self.least => At::Default,
            (At::Number(n), false) => {
                let next = (n - 1) / by * by;
                let stop = self.stops.iter().copied().rfind(|&s| s < n);
                At::Number(stop.map_or(next, |s| s.max(next)).clamp(self.least, self.most))
            }
        }
    }

    /// `at` as a part of the bar, from 0 at its left end to 1. A number past an
    /// end of the numbers stands at that end.
    pub(super) fn part(&self, at: At) -> f32 {
        match at {
            At::Default if let Some(usual) = self.spec.usual => self.part(At::Number(usual)),
            At::Default => 0.0,
            At::End => 1.0,
            At::Number(n) => {
                let along = (n.clamp(self.least, self.most) - self.least) as f32;
                self.notch() + along / self.span() * (1.0 - 2.0 * self.notch())
            }
        }
    }

    /// The parts at which the bar has a mark.
    pub(super) fn marks(&self) -> Vec<f32> {
        self.stops.iter().map(|&n| self.part(At::Number(n))).collect()
    }

    /// What lies under the part `part` of the bar, caught by a stop close by.
    pub(super) fn under(&self, part: f32) -> At {
        let notch = self.notch();
        if notch > 0.0 && part < notch * 0.5 {
            return At::Default;
        }
        if notch > 0.0 && part > 1.0 - notch * 0.5 {
            return At::End;
        }
        let along = ((part - notch) / (1.0 - 2.0 * notch)).clamp(0.0, 1.0) * self.span();
        let n = self.least + along.round() as u32;
        let near = ((self.span() * CATCH).round() as u32).max(1);
        let caught = self
            .stops
            .iter()
            .copied()
            .filter(|s| s.abs_diff(n) <= near)
            .min_by_key(|s| s.abs_diff(n));
        At::Number(caught.unwrap_or(n))
    }

    fn span(&self) -> f32 {
        (self.most - self.least).max(1) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xiaohu_game::settings::SETTINGS;

    fn bar(hz: u32) -> Bar {
        Bar::of(SETTINGS.iter().find(|s| s.key == "frame_rate").unwrap(), hz).unwrap()
    }

    #[test]
    fn only_a_row_of_numbers_has_a_bar() {
        let keys: Vec<_> = SETTINGS.iter().filter(|s| Bar::of(s, 60).is_some()).map(|s| s.key).collect();
        assert_eq!(keys.len(), 2);
        assert!(keys.contains(&"frame_rate") && keys.contains(&"upscaler_mode"));
    }

    fn scale() -> Bar {
        Bar::of(SETTINGS.iter().find(|s| s.key == "upscaler_mode").unwrap(), 144).unwrap()
    }

    #[test]
    fn every_percent_is_a_choice_and_comes_back() {
        let bar = scale();
        assert!(bar.in_percent() && !self::bar(60).in_percent());
        assert_eq!((bar.least, bar.most), (33, 100));
        assert_eq!(bar.stops, [33, 50, 58, 67, 77, 100]);
        for n in 33..=100 {
            let pick = bar.pick(At::Number(n));
            assert!(pick.is_some(), "{n}");
            assert_eq!(bar.at(pick), At::Number(n));
        }
        let text = |n| bar.def.choices[bar.pick(At::Number(n)).unwrap()].text;
        assert_eq!(
            [100, 77, 71, 67, 58, 50, 34, 33].map(text),
            [
                "native",
                "ultra quality",
                "0.71",
                "quality",
                "balanced",
                "performance",
                "0.34",
                "ultra performance",
            ]
        );
        // The default is no place beside the numbers: it stands at what it draws.
        assert_eq!((bar.pick(At::Default), bar.number(At::Default)), (None, Some(50)));
        assert_eq!(bar.part(At::Default), bar.part(At::Number(50)));
        assert_eq!((bar.part(At::Number(33)), bar.part(At::Number(100))), (0.0, 1.0));
    }

    #[test]
    fn keys_reach_every_percent_and_stop_at_both_ends() {
        let bar = scale();
        assert_eq!(bar.step(At::Default, true, 1), At::Number(51));
        assert_eq!(bar.step(At::Default, false, 1), At::Number(49));
        let mut at = At::Number(33);
        assert_eq!(bar.step(at, false, 10), at);
        for n in 34..=100 {
            at = bar.step(at, true, 1);
            assert_eq!(at, At::Number(n));
        }
        assert_eq!(bar.step(at, true, 1), at);
        for n in (33..100).rev() {
            at = bar.step(at, false, 1);
            assert_eq!(at, At::Number(n));
        }
    }

    #[test]
    fn a_drag_is_caught_by_a_name_and_ends_at_the_numbers() {
        let bar = scale();
        for n in 33..=100u32 {
            let near = [33u32, 50, 58, 67, 77, 100].into_iter().find(|s| s.abs_diff(n) <= 1);
            assert_eq!(bar.under(bar.part(At::Number(n))), At::Number(near.unwrap_or(n)), "{n}");
        }
        assert_eq!((bar.under(-2.0), bar.under(3.0)), (At::Number(33), At::Number(100)));
    }

    /// Series S ends at Ultra Quality, a wide picture at 4096 pixels.
    #[test]
    fn a_shorter_bar_keeps_what_was_chosen_past_its_end() {
        let bar = scale().ending_at(77);
        assert_eq!((bar.most, bar.stops.last()), (77, Some(&77)));
        assert_eq!(bar.under(1.0), At::Number(77));
        let native = bar.pick(At::Number(100));
        assert_eq!(bar.at(native), At::Number(100));
        assert_eq!(bar.part(bar.at(native)), 1.0);
        assert_eq!(bar.step(At::Number(100), true, 1), At::Number(100));
        assert_eq!(bar.step(At::Number(100), false, 1), At::Number(77));
        assert_eq!(bar.step(At::Number(77), true, 1), At::Number(77));
        assert_eq!(scale().ending_at(5).most, 33);
    }

    #[test]
    fn the_bar_goes_to_240_or_up_to_the_screens_rate() {
        for (hz, most) in [(0, 240), (60, 240), (165, 240), (240, 240), (360, 360), (5000, 999)] {
            assert_eq!(bar(hz).most, most, "{hz} Hz");
        }
        assert_eq!(bar(0).stops, [30, 60, 120]);
        assert_eq!(bar(60).stops, [30, 60, 120]);
        assert_eq!(bar(144).stops, [30, 60, 72, 120, 144]);
        assert_eq!(bar(165).stops, [30, 60, 82, 120, 165]);
        assert_eq!(bar(360).stops, [30, 60, 120, 180, 360]);
        // Half of a screen of 50 Hz is under the bar's left end.
        assert_eq!(bar(50).stops, [30, 50, 60, 120]);
    }

    #[test]
    fn every_place_is_a_choice_and_comes_back() {
        let bar = bar(144);
        for at in [At::Default, At::End].into_iter().chain((10..=999).map(At::Number)) {
            assert_eq!(bar.at(bar.pick(at)), at);
        }
        assert_eq!(bar.pick(At::Default), None);
        assert_eq!(bar.def.choices[bar.pick(At::End).unwrap()].text, "uncapped");
        assert_eq!(bar.def.choices[bar.pick(At::Number(47)).unwrap()].text, "47");
        assert_eq!(bar.pick(At::Number(9)), None);
    }

    #[test]
    fn keys_go_one_by_one_and_end_at_both_ends() {
        let bar = bar(60);
        assert_eq!(bar.step(At::Default, false, 1), At::Default);
        assert_eq!(bar.step(At::Default, true, 1), At::Number(30));
        assert_eq!(bar.step(At::Number(30), false, 1), At::Default);
        assert_eq!(bar.step(At::End, true, 10), At::End);
        assert_eq!(bar.step(At::End, false, 1), At::Number(240));
        assert_eq!(bar.step(At::Number(240), true, 1), At::End);
        let mut at = At::Number(30);
        for n in 31..=240 {
            at = bar.step(at, true, 1);
            assert_eq!(at, At::Number(n));
        }
        for n in (30..240).rev() {
            at = bar.step(at, false, 1);
            assert_eq!(at, At::Number(n));
        }
    }

    #[test]
    fn a_number_past_an_end_steps_back_onto_the_bar() {
        let bar = bar(60);
        // 15, 20 and 25 of the older versions, and 500 written by hand.
        assert_eq!(bar.step(At::Number(25), true, 1), At::Number(30));
        assert_eq!(bar.step(At::Number(25), false, 1), At::Default);
        assert_eq!(bar.step(At::Number(500), false, 1), At::Number(240));
        assert_eq!(bar.step(At::Number(500), true, 1), At::End);
        assert_eq!(bar.part(At::Number(15)), bar.part(At::Number(30)));
        assert_eq!(bar.part(At::Number(500)), bar.part(At::Number(240)));
    }

    #[test]
    fn big_steps_go_to_whole_tens_and_pass_no_stop() {
        let bar = bar(144);
        assert_eq!(bar.step(At::Number(41), true, 10), At::Number(50));
        assert_eq!(bar.step(At::Number(50), true, 10), At::Number(60));
        assert_eq!(bar.step(At::Number(70), true, 10), At::Number(72));
        assert_eq!(bar.step(At::Number(72), true, 10), At::Number(80));
        assert_eq!(bar.step(At::Number(63), false, 10), At::Number(60));
        assert_eq!(bar.step(At::Number(60), false, 10), At::Number(50));
        assert_eq!(bar.step(At::Number(148), false, 10), At::Number(144));
        assert_eq!(bar.step(At::Number(47), false, 5), At::Number(45));
        assert_eq!(bar.step(At::Number(34), false, 10), At::Number(30));
        assert_eq!((held_step(0), held_step(6), held_step(7), held_step(40)), (1, 1, 5, 10));
    }

    #[test]
    fn a_drag_reaches_every_place_but_the_ones_beside_a_stop() {
        let bar = bar(144);
        assert_eq!(bar.under(-3.0), At::Default);
        assert_eq!(bar.under(0.0), At::Default);
        assert_eq!(bar.under(1.0), At::End);
        assert_eq!(bar.under(9.0), At::End);
        for n in 30..=240u32 {
            let got = bar.under(bar.part(At::Number(n)));
            let near = [30u32, 60, 72, 120, 144].into_iter().find(|s| s.abs_diff(n) <= 3);
            assert_eq!(got, At::Number(near.unwrap_or(n)), "{n}");
        }
        assert_eq!(bar.marks().len(), 5);
        assert!(bar.marks().windows(2).all(|w| w[0] < w[1]));
    }
}
