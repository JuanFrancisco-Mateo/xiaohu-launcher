//! How far cars keep their detail: the engine has a scale of its own for them, which its object detail distance does not touch, and this answers with that
//! scale times the player's share. Nearer than a car's distances it is drawn from more and finer parts, each a draw of its own; a wreck's loose parts
//! are such parts too, so this is where a street full of wrecks takes its time.
//!
//! **In a fight** (`XIAOHU_NATIVE_FIGHT_CARS=1`; off by itself, for nobody has run it). A shootout with the police has twice the draws of a street (5,000 to
//! 6,000 against 8,000 to 12,500 in a player's log), and each thousand of them takes 0.5 to 1 ms. While a frame has [`MANY`] draws or more, the distance goes
//! down to half of the engine's own, a sixteenth of the way with each such frame, and comes back over some two seconds once there are a quarter fewer.
//! Seen: loose parts of wrecks and the trim of cars further off go sooner. Who chose a distance keeps it, whatever it is
//! (so "Optimised", which chooses half, gains nothing here); cutscenes keep the full one.
use std::sync::atomic::{
    AtomicBool, AtomicU32, AtomicUsize,
    Ordering::{Relaxed, Release},
};
use std::sync::{Mutex, OnceLock, PoisonError};

use xiaohu_native_game::hooks::Hooks;

use super::parts::FIGHT_CARS;

/// The least and the most of the engine's own distance.
pub const LEAST: f32 = 0.1;
pub const MOST: f32 = 1.5;

/// Draws of a frame that is one of a fight. (`XIAOHU_NATIVE_FIGHT_CARS_DRAWS=<1000 to 50000>` for another number: to measure it in a street.)
const MANY: u64 = 8000;
/// The share there, at the end of so many steps, and how many calm frames take one of them back.
const IN_A_FIGHT: f32 = 0.5;
const STEPS: u32 = 16;
const CALM: u32 = 8;

/// Whether the player (or "Optimised") chose a share: then a fight takes nothing off it.
static CHOSEN: AtomicBool = AtomicBool::new(false);
/// The player's share, and the one that counts now.
static ASKED: AtomicU32 = AtomicU32::new(1f32.to_bits());
static SHARE: AtomicU32 = AtomicU32::new(1f32.to_bits());

/// The distance as a share of the engine's own (none: its own).
pub fn set(asked: Option<f32>) {
    let share = asked.filter(|s| s.is_finite()).map_or(1.0, |s| s.clamp(LEAST, MOST));
    CHOSEN.store(asked.is_some(), Release);
    ASKED.store(share.to_bits(), Release);
    // (Else the next frame's end puts it there, with what a fight takes off.)
    if !FIGHT_CARS.is_in_place() {
        SHARE.store(share.to_bits(), Release);
    }
}

/// How far into a fight it is: 0 to [`STEPS`].
struct Fight {
    level: u32,
    calm: u32,
}

impl Fight {
    const fn new() -> Fight {
        Fight { level: 0, calm: 0 }
    }

    /// A frame of `draws` is over, and `many` are a fight's. (What the shorter distance itself saves must not end it: hence the quarter.)
    fn frame(&mut self, draws: u64, many: u64) {
        if draws >= many {
            (self.level, self.calm) = ((self.level + 1).min(STEPS), 0);
        } else if draws < many - many / 4 {
            self.calm += 1;
            if self.calm >= CALM {
                (self.level, self.calm) = (self.level.saturating_sub(1), 0);
            }
        }
    }

    fn share(&self, asked: f32) -> f32 {
        asked - (asked - IN_A_FIGHT).max(0.0) * self.level as f32 / STEPS as f32
    }
}

fn many(said: Option<&str>) -> u64 {
    said.and_then(|s| s.trim().parse().ok()).filter(|n| (1000..=50_000).contains(n)).unwrap_or(MANY)
}

/// A frame of so many draws is over. (One thread says so.)
pub(crate) fn frame(draws: u64) {
    static FIGHT: Mutex<(Fight, u32)> = Mutex::new((Fight::new(), 0));
    static DRAWS: OnceLock<u64> = OnceLock::new();
    // (Held off for its turn it goes on counting, and the player's share counts.)
    let on = FIGHT_CARS.on();
    if !FIGHT_CARS.is_in_place() {
        return;
    }
    let many = *DRAWS.get_or_init(|| {
        let many = many(std::env::var("XIAOHU_NATIVE_FIGHT_CARS_DRAWS").ok().as_deref());
        tracing::info!("cars: from {many} draws a frame on their full detail ends at half the distance, unless one was chosen (XIAOHU_NATIVE_FIGHT_CARS)");
        many
    });
    let mut fight = FIGHT.lock().unwrap_or_else(PoisonError::into_inner);
    let (fight, times) = &mut *fight;
    let was = fight.level;
    if crate::script_watch::cutscene_plays() {
        *fight = Fight::new();
    } else {
        fight.frame(draws, many);
    }
    if fight.level == STEPS && was < STEPS {
        *times += 1;
        if times.is_power_of_two() {
            tracing::info!("cars: {draws} draws a frame are a fight (from {many} on): their full detail ends at half the distance; {times} times so far");
        }
    }
    let asked = f32::from_bits(ASKED.load(Relaxed));
    let share = if on && !CHOSEN.load(Relaxed) { fight.share(asked) } else { asked };
    SHARE.store(share.to_bits(), Release);
}

super::crowds::times! {
    distance, DISTANCE, SHARE;
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize, hooks: &'static Hooks) -> Result<(), String> {
    const WHAT: &str = "how far cars keep their detail";
    let f = super::known(hooks.car_detail_distance.as_ref(), WHAT)?;
    // SAFETY: by contract.
    unsafe { super::before(base, f, distance as *const () as usize, &DISTANCE, WHAT) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engines_distance_is_multiplied_by_the_share() {
        extern "C" fn engines() -> f32 {
            0.8
        }
        DISTANCE.store(engines as *const () as usize, Release);
        // SAFETY: it calls the function above and answers with a float.
        let now = || unsafe { std::mem::transmute::<extern "C" fn(), extern "C" fn() -> f32>(distance)() };
        let is = |want: f32| assert!((now() - want).abs() < 1e-6, "{} is not {want}", now());
        is(0.8);
        set(Some(0.5));
        is(0.4);
        set(Some(0.0));
        is(0.8 * LEAST);
        set(Some(9.0));
        is(0.8 * MOST);
        set(Some(f32::NAN));
        is(0.8);
        set(Some(0.25));
        set(None);
        is(0.8);
    }

    #[test]
    fn in_a_fight_cars_keep_half_the_distance_and_get_it_back() {
        let mut f = Fight::new();
        let run = |f: &mut Fight, draws, frames| (0..frames).for_each(|_| f.frame(draws, MANY));
        run(&mut f, 7999, 1000);
        assert_eq!(f.share(1.0), 1.0, "a full street is no fight");
        run(&mut f, 9000, 1);
        assert!(f.share(1.0) > 0.96, "one heavy frame takes next to nothing");
        run(&mut f, 9000, STEPS);
        assert_eq!([f.share(1.0), f.share(1.5), f.share(0.5), f.share(0.25)], [0.5, 0.5, 0.5, 0.25]);
        run(&mut f, 6500, 1000);
        assert_eq!(f.share(1.0), 0.5, "what it saves itself does not end it");
        run(&mut f, 5000, STEPS * CALM - 1);
        assert!(f.share(1.0) < 1.0);
        run(&mut f, 5000, 1);
        assert_eq!(f.share(1.0), 1.0);
    }

    #[test]
    fn how_many_draws_a_fight_has() {
        assert_eq!([None, Some("3000"), Some(" 12000 "), Some("12"), Some("many")].map(many), [MANY, 3000, 12_000, MANY, MANY]);
    }
}
