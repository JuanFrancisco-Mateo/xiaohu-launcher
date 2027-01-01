//! How a pad's sticks and triggers answer the player's hands: each stick's sensitivity, curve and dead zone, and a dead zone for both triggers. The
//! seven settings of Classic's Controller page, in its words and with its arithmetic (its `gameinput/feel.rs`, GPL-3.0-or-later).
//!
//! `XIAOHU_NATIVE_STICKS=1`, off by itself: without it the pad goes to the game as it is, whatever the file says, and the menu leaves the rows out. With
//! it and every row at its usual value a reading still passes bit for bit.
//!
//! Only what the game gets is shaped ([`crate::frame`]). Our own panels, and whoever asks whether a hand is on a pad, read it as it is. Keys and mouse
//! come after this and are left alone. Kept in Xiaohu Native's `controls.ini`; who changes one writes it down.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::pad::PadState;

pub const SWITCH: &str = "XIAOHU_NATIVE_STICKS";

/// A setting: its `controls.ini` key, its usual value, and the least and the most it can be (percent; a curve is 0 or 1).
struct Row {
    key: &'static str,
    usual: u32,
    least: u32,
    most: u32,
}

const fn row(key: &'static str, usual: u32, least: u32, most: u32) -> Row {
    Row { key, usual, least, most }
}

const LEFT: usize = 0;
const RIGHT: usize = 3;
const TRIGGERS: usize = 6;
/// Of a stick's three, from [`LEFT`] or [`RIGHT`] on.
const SENSITIVITY: usize = 0;
const CURVE: usize = 1;
const DEAD: usize = 2;

const ROWS: [Row; 7] = [
    row("pad_left_sens", 100, 50, 200),
    row("pad_left_curve", 0, 0, 1),
    row("pad_left_dead", 0, 0, 90),
    row("pad_right_sens", 100, 50, 200),
    row("pad_right_curve", 0, 0, 1),
    row("pad_right_dead", 0, 0, 90),
    row("pad_trigger_dead", 0, 0, 90),
];

const fn usual(at: usize) -> AtomicU32 {
    AtomicU32::new(ROWS[at].usual)
}

static NOW: [AtomicU32; ROWS.len()] = [usual(0), usual(1), usual(2), usual(3), usual(4), usual(5), usual(6)];

/// Whether the player's settings count in this run.
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on(SWITCH))
}

/// Whether the row is one of these.
pub fn is(key: &str) -> bool {
    ROWS.iter().any(|row| row.key == key)
}

/// What a word means for a row: a number (`15`, `15%`), `off`, or a curve's name. `None`: nothing it knows.
fn parse(row: &Row, word: &str) -> Option<u32> {
    let word = word.trim();
    let of = |words: &[&str]| words.iter().any(|w| word.eq_ignore_ascii_case(w));
    if row.most == 1 {
        return if of(&["linear", "0", "off"]) { Some(0) } else { of(&["quadratic", "1", "on"]).then_some(1) };
    }
    if row.least == 0 && of(&["off", "no", "false"]) {
        return Some(0);
    }
    let n = word.trim_end_matches('%').trim().parse::<f32>().ok().filter(|n| n.is_finite() && *n >= 0.0)?;
    Some((n.round() as u32).clamp(row.least, row.most))
}

/// As the file keeps it.
fn text(row: &Row, value: u32) -> String {
    match (row.most, value) {
        (1, 0) => "linear".into(),
        (1, _) => "quadratic".into(),
        _ => value.to_string(),
    }
}

/// A row's value now, as the file keeps it.
pub fn now(key: &str) -> Option<String> {
    let at = ROWS.iter().position(|row| row.key == key)?;
    Some(text(&ROWS[at], NOW[at].load(Relaxed)))
}

/// Sets a row from now on, and says it as the file keeps it. `None`: no such row, or no such value.
pub fn set(key: &str, word: &str) -> Option<String> {
    let at = ROWS.iter().position(|row| row.key == key)?;
    let value = parse(&ROWS[at], word)?;
    NOW[at].store(value, Relaxed);
    Some(text(&ROWS[at], value))
}

/// Takes the values of `controls.ini` (`get` reads a key): an absent or bad one is the usual.
pub(crate) fn sync(get: impl Fn(&str) -> Option<String>) {
    for (row, now) in ROWS.iter().zip(&NOW) {
        now.store(get(row.key).and_then(|word| parse(row, &word)).unwrap_or(row.usual), Relaxed);
    }
    if on() {
        let said: Vec<_> = ROWS.iter().zip(&NOW).map(|(row, now)| format!("{}={}", row.key, text(row, now.load(Relaxed)))).collect();
        tracing::info!("input: the sticks answer as the player set them ({SWITCH}): {}", said.join(" "));
    }
}

/// One stick's answer: how far it reaches for the game, by how far it is pushed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stick {
    /// Percent of the push.
    sensitivity: u32,
    /// Small moves smaller, a full push as far as ever.
    quadratic: bool,
    /// Percent of the way that counts as rest.
    dead: u32,
}

impl Stick {
    const PLAIN: Self = Self { sensitivity: 100, quadratic: false, dead: 0 };

    fn of(side: usize) -> Self {
        let value = |what: usize| NOW[side + what].load(Relaxed);
        Self { sensitivity: value(SENSITIVITY), quadratic: value(CURVE) != 0, dead: value(DEAD) }
    }

    /// The push as a whole is shaped, not each axis alone, so the direction stays. Past the dead zone it begins at nothing: there is no jump at its
    /// edge. A corner (both axes near their ends) keeps its reach.
    fn shape(self, x: f32, y: f32) -> (f32, f32) {
        if self == Self::PLAIN {
            return (x, y);
        }
        let push = x.hypot(y);
        if !push.is_finite() || push == 0.0 {
            return (x, y);
        }
        let dead = self.dead.min(90) as f32 / 100.0;
        if push <= dead {
            return (0.0, 0.0);
        }
        let reach = push.min(1.0);
        let live = (reach - dead) / (1.0 - dead);
        let curved = if self.quadratic { live * live } else { live };
        let gain = (curved * self.sensitivity as f32 / 100.0).min(1.0) / reach;
        ((x * gain).clamp(-1.0, 1.0), (y * gain).clamp(-1.0, 1.0))
    }
}

/// A trigger's pull with its first `dead` percent taken as rest.
fn pull(value: f32, dead: u32) -> f32 {
    if dead == 0 || !value.is_finite() {
        return value;
    }
    let dead = dead.min(90) as f32 / 100.0;
    ((value - dead) / (1.0 - dead)).clamp(0.0, 1.0)
}

fn shaped(mut pad: PadState, left: Stick, right: Stick, trigger_dead: u32) -> PadState {
    (pad.left_x, pad.left_y) = left.shape(pad.left_x, pad.left_y);
    (pad.right_x, pad.right_y) = right.shape(pad.right_x, pad.right_y);
    pad.left_trigger = pull(pad.left_trigger, trigger_dead);
    pad.right_trigger = pull(pad.right_trigger, trigger_dead);
    pad
}

/// The game's pad of this frame as the player set it. (All pads are one by now, each stick the one pushed furthest: shaping them before would choose the
/// same one, as more push is never less reach.)
pub(crate) fn for_the_game(pad: PadState) -> PadState {
    if !on() {
        return pad;
    }
    shaped(pad, Stick::of(LEFT), Stick::of(RIGHT), NOW[TRIGGERS].load(Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(got: (f32, f32), want: (f32, f32)) {
        assert!((got.0 - want.0).abs() < 1e-5 && (got.1 - want.1).abs() < 1e-5, "{got:?}, not {want:?}");
    }

    const CURVED: Stick = Stick { quadratic: true, ..Stick::PLAIN };

    #[test]
    fn plain_sticks_pass_bit_for_bit() {
        for (x, y) in [(0.0, -0.0), (0.0123, -0.4), (1.0, 1.0), (-0.7, 0.7001), (f32::NAN, 0.5)] {
            let (a, b) = Stick::PLAIN.shape(x, y);
            assert_eq!((a.to_bits(), b.to_bits(), pull(x, 0).to_bits()), (x.to_bits(), y.to_bits(), x.to_bits()));
        }
    }

    #[test]
    fn a_worn_stick_rests_and_has_no_step_at_the_edge() {
        let stick = Stick { dead: 20, ..Stick::PLAIN };
        assert_eq!(stick.shape(0.1, -0.1), (0.0, 0.0));
        assert_eq!(stick.shape(0.2, 0.0), (0.0, 0.0));
        let (just, _) = stick.shape(0.201, 0.0);
        assert!(just > 0.0 && just < 0.01, "{just}");
        near(stick.shape(0.6, 0.0), (0.5, 0.0));
        near(stick.shape(0.0, -1.0), (0.0, -1.0));
        assert_eq!((pull(0.1, 10), pull(1.0, 10)), (0.0, 1.0));
    }

    #[test]
    fn a_curve_softens_small_moves_and_sensitivity_ends_at_a_full_push() {
        near(CURVED.shape(0.5, 0.0), (0.25, 0.0));
        near(CURVED.shape(-1.0, 0.0), (-1.0, 0.0));
        let of = |sensitivity| Stick { sensitivity, ..Stick::PLAIN };
        near(of(50).shape(1.0, 0.0), (0.5, 0.0));
        near(of(150).shape(0.4, -0.2), (0.6, -0.3));
        near(of(200).shape(0.8, 0.0), (1.0, 0.0));
    }

    /// (What [`for_the_game`] says of several pads rests on this.)
    #[test]
    fn more_push_is_never_less_reach_and_the_direction_stays() {
        for sensitivity in [50, 100, 200] {
            for quadratic in [false, true] {
                for dead in [0, 5, 30] {
                    let stick = Stick { sensitivity, quadratic, dead };
                    for degrees in (0..360).step_by(15) {
                        let (sin, cos) = (degrees as f32).to_radians().sin_cos();
                        // To the edge of the square a stick may report.
                        let edge = 1.0 / sin.abs().max(cos.abs());
                        let mut last = 0.0;
                        for step in 0..=50 {
                            let push = edge * step as f32 / 50.0;
                            let (x, y) = stick.shape(cos * push, sin * push);
                            assert!(x.abs() <= 1.0 && y.abs() <= 1.0 && (x * sin - y * cos).abs() < 1e-4, "{stick:?} {degrees} {push}: {x} {y}");
                            let out = x * cos + y * sin;
                            assert!(out + 1e-5 >= last, "{stick:?} fell back at {degrees} {push}");
                            last = out;
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn each_part_of_a_pad_has_its_own() {
        let pad = PadState { buttons: 0x2A, left_trigger: 0.05, right_trigger: 1.0, left_x: 0.5, left_y: 0.0, right_x: 0.0, right_y: 0.5 };
        let out = shaped(pad, CURVED, Stick { sensitivity: 150, ..Stick::PLAIN }, 10);
        assert_eq!((out.buttons, out.left_trigger, out.right_trigger), (0x2A, 0.0, 1.0));
        near((out.left_x, out.left_y), (0.25, 0.0));
        near((out.right_x, out.right_y), (0.0, 0.75));
    }

    #[test]
    fn classics_words_and_the_files_are_read_and_kept() {
        let of = |key: &str, word: &str| parse(ROWS.iter().find(|row| row.key == key).unwrap(), word);
        assert_eq!(["120", "120 %", "1000", "0", "fast"].map(|w| of("pad_left_sens", w)), [Some(120), Some(120), Some(200), Some(50), None]);
        assert_eq!(["off", "0", "15%", "-3"].map(|w| of("pad_right_dead", w)), [Some(0), Some(0), Some(15), None]);
        assert_eq!(["Quadratic", "linear", "7"].map(|w| of("pad_right_curve", w)), [Some(1), Some(0), None]);
        for row in &ROWS {
            for value in [row.usual, row.least, row.most] {
                assert_eq!(parse(row, &text(row, value)), Some(value), "{}", row.key);
            }
        }
        assert!(is("pad_trigger_dead") && !is("pad_buttons"));
    }

    /// (The one test that changes what is set; nothing else here reads it, as the switch is off in tests.)
    #[test]
    fn without_the_switch_the_pad_is_the_games_as_it_is() {
        assert_eq!(set("pad_left_dead", "30").as_deref(), Some("30"));
        assert_eq!((now("pad_left_dead").as_deref(), set("pad_left_dead", "much"), set("nothing", "1")), (Some("30"), None, None));
        assert_eq!(Stick::of(LEFT), Stick { dead: 30, ..Stick::PLAIN });
        assert_eq!(Stick::of(RIGHT), Stick::PLAIN);
        let pad = PadState { left_x: 0.2, ..PadState::REST };
        assert_eq!(for_the_game(pad), if on() { PadState::REST } else { pad });
        set("pad_left_dead", "off");
    }
}
