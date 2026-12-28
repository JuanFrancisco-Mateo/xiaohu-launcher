//! `XIAOHU_TEXTURES_FOR_SCREEN` (alias `VICTORY_TEXTURES_FOR_SCREEN`, off): streamed textures are loaded for
//! the size of the screen, not for the smaller picture an upscaler starts from, and at any speed.
//!
//! The title decides how fine a texture has to be by how large the thing is in the picture it DRAWS. Under
//! DLSS, FSR or XeSS that is smaller than the screen, while the samplers are told to read finer levels for
//! it: those are not loaded then. The title has a factor for just this, but every quality of its texture
//! streaming leaves it at 1. `apps/xiaohu` (`screen_textures.rs`) has the title read that 1 from a number of
//! ours. It is squared where it is used, against squared distances, and the levels lie a factor of two in
//! distance apart: 2 is one level finer everywhere, and more is never asked for.
//!
//! From about 100 km/h on the title also holds back every texture that would become finer. The speed it
//! compares with is a number of ours too: the title's own, or one nobody reaches.
//!
//! **What keeps the card within its budget** is [`Climb`]. The factor goes up in four steps, two seconds
//! apart, and only while the card has [`TO_RISE`] of room under the layer's target (`crate::cardmem`). With
//! under [`TO_STAY`] it goes down a step a second. Once the title's pool turns loads away or the card is past
//! its target (`crate::cardmem::pressure_level`) it is the title's own again at once, and is not tried anew
//! for half a minute, longer each time. Where the player asks for coarser textures ("Texture detail"), or
//! the system tells nothing of the card's memory, it stays the title's.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// One level finer has twice the texels each way, so four times the memory: never more than that.
const MOST: f32 = 2.0;
/// A speed nobody reaches, in metres a second.
const NOBODY: f32 = 1.0e9;
const STEPS: u32 = 4;
/// The least time between two steps up: the textures of the last one are on the card by then.
const RISE_MS: u64 = 2_000;
const FALL_MS: u64 = 1_000;
/// Room under the card's target to go up a step, and to stay on it.
const TO_RISE: u64 = 768 << 20;
const TO_STAY: u64 = 256 << 20;
/// How long it rests after it had to give way, twice as long each time.
const REST_MS: u64 = 30_000;
const REST_MOST_MS: u64 = 300_000;
/// As long at the top, and the next rest is a short one again.
const SETTLED_MS: u64 = 120_000;

/// The numbers in the title's place: `[the factor, the speed of ours, the title's speed]`.
static PLACED: OnceLock<[&'static AtomicU32; 3]> = OnceLock::new();
/// `XIAOHU_AT`'s `screen_textures`: 0 leaves the title its own while the numbers are placed.
static WANTED: AtomicBool = AtomicBool::new(true);
/// The word was asked for: one step to the top, so that two pictures some seconds apart differ by all of it.
static AT_ONCE: AtomicBool = AtomicBool::new(false);
/// The drawn part of the output's width, as bits; 0 before the title has asked for a size.
static PART: AtomicU32 = AtomicU32::new(0);
/// The climb, and what the log said last: true at the top, false at the title's own.
static STATE: Mutex<(Climb, Option<bool>)> = Mutex::new((Climb::NEW, None));

/// The title reads `factor` and `speed` from here on; `its_speed` is where it keeps its own.
pub fn placed(factor: &'static AtomicU32, speed: &'static AtomicU32, its_speed: &'static AtomicU32) {
    let _ = PLACED.set([factor, speed, its_speed]);
}

/// The title draws `width` pixels of an output `of` pixels wide.
pub fn drawn(width: i32, of: i32) {
    if width > 0 && of > 0 {
        PART.store((width as f32 / of as f32).to_bits(), Relaxed);
    }
}

/// `screen_textures=1|0` of `XIAOHU_AT`; false without the switch.
pub(crate) fn ask_word(value: &str) -> bool {
    let on = match value {
        "1" | "on" => true,
        "0" | "off" => false,
        _ => return false,
    };
    if PLACED.get().is_none() {
        return false;
    }
    AT_ONCE.store(true, Relaxed);
    WANTED.store(on, Relaxed);
    true
}

/// The factor at `step` for a picture that is `part` of the screen's width.
fn factor(part: f32, step: u32) -> f32 {
    if step == 0 || !part.is_finite() || part <= 0.0 {
        return 1.0;
    }
    (1.0 / part).clamp(1.0, MOST).powf(step.min(STEPS) as f32 / STEPS as f32)
}

/// How much of the factor is given ([module comment](self)). Times in ms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Climb {
    step: u32,
    /// Not up a step before this time, nor down one.
    up_at: u64,
    down_at: u64,
    /// The rest under way ends here; what the next one lasts.
    rest_ends: u64,
    rest: u64,
    /// The last step up.
    rose: u64,
}

impl Climb {
    const NEW: Self = Self { step: 0, up_at: 0, down_at: 0, rest_ends: 0, rest: REST_MS, rose: 0 };

    /// `room`: what is free under the card's target, `None` where nobody knows. `short`: the title's pool
    /// refuses loads, or the card is past its target.
    fn go(&mut self, now: u64, room: Option<u64>, short: bool, at_once: bool) -> u32 {
        let room = room.unwrap_or(0);
        if short || room < TO_STAY {
            if self.step > 0 && (short || now >= self.down_at) {
                self.step = if short { 0 } else { self.step - 1 };
                self.down_at = now + FALL_MS;
                if now >= self.rest_ends {
                    self.rest_ends = now + self.rest;
                    self.rest = (self.rest * 2).min(REST_MOST_MS);
                }
                self.up_at = self.up_at.max(self.rest_ends);
            }
        } else if self.step == STEPS {
            if now.saturating_sub(self.rose) >= SETTLED_MS {
                self.rest = REST_MS;
            }
        } else if now >= self.up_at && room >= TO_RISE {
            self.step = if at_once { STEPS } else { self.step + 1 };
            self.up_at = now + RISE_MS;
            self.rose = now;
        }
        self.step
    }
}

/// Once a frame, as the title begins one. One load where nothing is placed.
pub(crate) fn tick() {
    let Some([ours, speed, its_speed]) = PLACED.get() else { return };
    let Ok(mut state) = STATE.try_lock() else { return };
    let (climb, said) = &mut *state;
    let room = crate::cardmem::room().1;
    let pressure = crate::cardmem::pressure_level();
    let part = f32::from_bits(PART.load(Relaxed));
    let step = if WANTED.load(Relaxed) && crate::cardmem::texture_drop() == 0 && part > 0.0 {
        climb.go(crate::host::now_ms(), room, pressure > 0, AT_ONCE.load(Relaxed))
    } else {
        climb.step = 0;
        0
    };
    let new = factor(part, step);
    ours.store(new.to_bits(), Relaxed);
    speed.store(if step > 0 { NOBODY.to_bits() } else { its_speed.load(Relaxed) }, Relaxed);
    // Said at the top, and when it is the title's own again; not on the way.
    let top = match step {
        0 => false,
        STEPS => true,
        _ => return,
    };
    if said.replace(top) == Some(top) {
        return;
    }
    let room_mb = room.map_or(-1, |room| (room >> 20) as i64);
    if top {
        tracing::info!(
            room_mb,
            "textures for the screen: loaded for a picture {new:.2} times as wide as the one drawn ({part:.3} of the \
             output), at any speed"
        );
    } else {
        tracing::info!(room_mb, pressure, "textures for the screen: the title's own choice");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    #[test]
    fn as_much_finer_as_the_screen_is_wider_and_never_more_than_a_level() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-4, "{a} {b}");
        near(factor(2.0 / 3.0, STEPS), 1.5);
        near(factor(0.5, STEPS), 2.0);
        near(factor(1.0 / 3.0, STEPS), MOST);
        near(factor(0.5, 2), 2.0f32.sqrt());
        near(factor(0.5, STEPS + 1), 2.0);
        // Native, or more than that, or nothing known: the title's.
        for part in [1.0, 1.5, 0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(factor(part, STEPS), 1.0, "{part}");
        }
        for part in [0.3, 0.5, 0.9] {
            assert_eq!(factor(part, 0), 1.0, "step 0 is the title's own");
            assert!((1..=STEPS).all(|s| factor(part, s) > factor(part, s - 1)), "{part}");
        }
    }

    #[test]
    fn it_climbs_a_step_at_a_time_while_there_is_room() {
        let mut c = Climb::NEW;
        assert_eq!(c.go(0, Some(4 * GB), false, false), 1);
        assert_eq!(c.go(RISE_MS - 1, Some(4 * GB), false, false), 1);
        for step in 2..=STEPS {
            assert_eq!(c.go(u64::from(step - 1) * RISE_MS, Some(4 * GB), false, false), step);
        }
        assert_eq!(c.go(60_000, Some(4 * GB), false, false), STEPS);
        // The bench's word: all at once, but not without room.
        let mut c = Climb::NEW;
        assert_eq!(c.go(0, Some(TO_RISE - 1), false, true), 0);
        assert_eq!(c.go(0, Some(4 * GB), false, true), STEPS);
    }

    #[test]
    fn no_figures_or_too_little_room_leave_it_the_titles() {
        for room in [None, Some(0), Some(TO_STAY), Some(TO_RISE - 1)] {
            let mut c = Climb::NEW;
            assert!((0..100).all(|s| c.go(s * 1_000, room, false, false) == 0), "{room:?}");
        }
    }

    #[test]
    fn a_card_that_runs_full_gets_its_memory_back() {
        let mut c = Climb::NEW;
        c.go(0, Some(4 * GB), false, true);
        // Between the two marks it stays where it is: no up and down round one of them.
        assert_eq!(c.go(10_000, Some(TO_STAY), false, false), STEPS);
        // Little room: a step a second.
        assert_eq!(c.go(11_000, Some(TO_STAY - 1), false, false), STEPS - 1);
        assert_eq!(c.go(11_500, Some(TO_STAY - 1), false, false), STEPS - 1);
        assert_eq!(c.go(12_000, Some(TO_STAY - 1), false, false), STEPS - 2);
        // Refused loads, or past the target: all of it, at once.
        assert_eq!(c.go(12_001, Some(4 * GB), true, false), 0);
        // And no new try until the rest is over, however much room there is. All of it was one shortage.
        assert_eq!(c.up_at, 11_000 + REST_MS);
        assert_eq!(c.go(12_002, Some(4 * GB), false, false), 0);
        assert_eq!(c.go(c.up_at - 1, Some(4 * GB), false, false), 0);
        assert_eq!(c.go(c.up_at, Some(4 * GB), false, false), 1);
    }

    #[test]
    fn each_rest_is_longer_up_to_the_most_and_short_again_once_it_held() {
        let mut c = Climb::NEW;
        let (mut now, mut rests) = (0, Vec::new());
        for _ in 0..6 {
            assert_eq!(c.go(now, Some(4 * GB), false, true), STEPS);
            c.go(now + 1, Some(4 * GB), true, false);
            rests.push(c.up_at - (now + 1));
            now = c.up_at;
        }
        assert_eq!(rests, [30_000, 60_000, 120_000, 240_000, REST_MOST_MS, REST_MOST_MS]);
        assert_eq!(c.go(now, Some(4 * GB), false, true), STEPS);
        c.go(now + SETTLED_MS - 1, Some(4 * GB), false, false);
        assert_eq!(c.rest, REST_MOST_MS);
        c.go(now + SETTLED_MS, Some(4 * GB), false, false);
        assert_eq!(c.rest, REST_MS);
    }

    #[test]
    fn a_shortage_that_lasts_costs_one_rest_only() {
        let mut c = Climb::NEW;
        c.go(0, Some(4 * GB), false, true);
        for ms in 1..1_000 {
            c.go(ms, Some(0), true, false);
        }
        assert_eq!((c.step, c.up_at, c.rest), (0, 1 + REST_MS, 2 * REST_MS));
    }

    #[test]
    fn the_word_is_not_known_without_the_switch() {
        // (No test places the numbers: they are one set for the process.)
        assert!(!ask_word("1") && !ask_word("0") && !ask_word("x"));
        tick();
    }
}
