//! How far cars keep their detail: the engine has a scale of its own for them, which its object detail distance does not touch, and this answers with that
//! scale times the player's share. Nearer than a car's distances it is drawn from more and finer parts, each a draw of its own; a wreck's loose parts
//! are such parts too, so this is where a street full of wrecks takes its time.
//!
//! **In a fight** (`XIAOHU_NATIVE_FIGHT_CARS=1`; off by itself, for nobody has run it). A shootout with the police has twice the draws of a street (5,000 to
//! 6,000 against 8,000 to 12,500 in a player's log), and each thousand of them takes 0.5 to 1 ms. While a frame has [`MANY`] draws or more, the distance goes
//! down to half of the engine's own, a sixteenth of the way with each such frame, and comes back over some two seconds once there are a quarter fewer.
//! Seen: loose parts of wrecks and the trim of cars further off go sooner. Who chose a distance keeps it, whatever it is
//! (so "Optimised", which chooses half, gains nothing here); cutscenes keep the full one.
//!
//! **By the lines that are drawn** (`XIAOHU_NATIVE_CARS_BY_DRAWN=1`; off by itself, for nobody has run it). The engine's car distances are fixed
//! metres for a Series X (which draws 1440 lines at two thirds of 2160: [`crate::scale`]). At 2560x1440 with DLSS Quality the card draws 960 lines,
//! so multiplying by `drawn_lines / 1440` (two thirds there, down to [`LEAST_BY_DRAWN`], never above 1) drops each car to its simpler model at the
//! same drawn-line height as on a console. The smaller console's setting (`XIAOHU_NATIVE_CONSOLE=series-s`) has 0.8 of those metres already, and only
//! what is still missing is taken off it. Who chose a distance keeps it, and cutscenes keep the full one.
//! Where the share changes (behind a cutscene, or with another size of the picture) it goes there by [`STEP`] a frame: else all cars between the old
//! distance and the new one would change in one frame, in plain view.
use std::sync::atomic::{
    AtomicBool, AtomicU32, AtomicUsize,
    Ordering::{Relaxed, Release},
};
use std::sync::{Mutex, OnceLock, PoisonError};

use xiaohu_native_game::hooks::Hooks;

use super::parts::{CARS_BY_DRAWN, FIGHT_CARS};

/// The least and the most of the engine's own distance.
pub const LEAST: f32 = 0.1;
pub const MOST: f32 = 1.5;

/// Draws of a frame that is one of a fight. (`XIAOHU_NATIVE_FIGHT_CARS_DRAWS=<1000 to 50000>` for another number: to measure it in a street.)
const MANY: u64 = 8000;
/// The share there, at the end of so many steps, and how many calm frames take one of them back.
const IN_A_FIGHT: f32 = 0.5;
const STEPS: u32 = 16;
const CALM: u32 = 8;

/// Drawn lines of a Series X (3840x2160 at two thirds), and the least share smaller drawn pictures come to (50%: normal cars keep their trim).
const CONSOLE_DRAWN_LINES: f32 = 1440.0;
const LEAST_BY_DRAWN: f32 = 0.5;
/// What the engine's own scale is with the smaller console's settings (the larger one's: 1).
const SMALL_CONSOLES: f32 = 0.8;
/// The size of the picture is asked for once in so many frames: that takes the lock of the settings.
const LOOKS: u32 = 16;
/// So much of the engine's distance the share by drawn lines moves in a frame at the most: a third takes 80 frames.
const STEP: f32 = 1.0 / 240.0;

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
    if !FIGHT_CARS.is_in_place() && !CARS_BY_DRAWN.is_in_place() {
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

/// Drawn lines of an output of `output` at `part` of each side (none: output unknown).
fn drawn_lines(output: Option<(u32, u32)>, part: f32) -> Option<u32> {
    let (w, h) = output.filter(|&(w, h)| w > 0 && h > 0)?;
    let part = if part.is_finite() && part > 0.0 { part.min(1.0) } else { 1.0 };
    Some(crate::render::upscaler::size_of_part([w, h], f64::from(part))[1])
}

/// Share of the engine's car detail distance at which a car is as many drawn lines high as on a Series X (1.0: unchanged). `own`: the engine's own scale.
fn by_drawn(lines: Option<u32>, own: f32) -> f32 {
    match lines.filter(|&n| n > 0) {
        Some(n) if (n as f32) < CONSOLE_DRAWN_LINES => ((n as f32 / CONSOLE_DRAWN_LINES).clamp(LEAST_BY_DRAWN, 1.0) / own).min(1.0),
        _ => 1.0,
    }
}

/// The engine's own scale: it has the settings of the console it is told it runs on (`start.rs`).
fn own_scale() -> f32 {
    static OWN: OnceLock<f32> = OnceLock::new();
    *OWN.get_or_init(|| {
        let small = std::env::var("XIAOHU_NATIVE_CONSOLE").is_ok_and(|which| which.trim().eq_ignore_ascii_case("series-s"));
        if small { SMALL_CONSOLES } else { 1.0 }
    })
}

/// The share by drawn lines a frame after `now`, on its way to `wanted`. In a cutscene the full one counts, and behind it the way begins there.
fn eased(now: f32, wanted: f32, cutscene: bool) -> f32 {
    if cutscene { 1.0 } else { now + (wanted - now).clamp(-STEP, STEP) }
}

/// Share that counts for this frame, combining player choice, cutscene, fight, and drawn-lines scaling.
fn effective_share(asked: f32, chosen: bool, cutscene: bool, fight_on: bool, fight_share: f32, drawn_on: bool, drawn_share: f32) -> f32 {
    if chosen || cutscene {
        return asked;
    }
    let mut share = asked;
    if fight_on {
        share = share.min(fight_share);
    }
    if drawn_on {
        share = share.min(drawn_share);
    }
    share
}

/// A frame of so many draws is over. (One thread says so.)
pub(crate) fn frame(draws: u64) {
    static FIGHT: Mutex<(Fight, u32)> = Mutex::new((Fight::new(), 0));
    static DRAWS: OnceLock<u64> = OnceLock::new();
    static LAST_LINES: AtomicU32 = AtomicU32::new(0);
    static LOOKED: AtomicU32 = AtomicU32::new(0);
    /// Where the share by drawn lines goes, and where it is.
    static WANTED: AtomicU32 = AtomicU32::new(1f32.to_bits());
    static BY_DRAWN: AtomicU32 = AtomicU32::new(1f32.to_bits());
    // (Held off for its turn it goes on counting, and the player's share counts.)
    let fight_on = FIGHT_CARS.on();
    let drawn_on = CARS_BY_DRAWN.on();
    if !FIGHT_CARS.is_in_place() && !CARS_BY_DRAWN.is_in_place() {
        return;
    }
    let cutscene = crate::script_watch::cutscene_plays();
    let asked = f32::from_bits(ASKED.load(Relaxed));
    let fight_share = if FIGHT_CARS.is_in_place() {
        let many = *DRAWS.get_or_init(|| {
            let many = many(std::env::var("XIAOHU_NATIVE_FIGHT_CARS_DRAWS").ok().as_deref());
            tracing::info!("cars: from {many} draws a frame on their full detail ends at half the distance, unless one was chosen (XIAOHU_NATIVE_FIGHT_CARS)");
            many
        });
        let mut fight = FIGHT.lock().unwrap_or_else(PoisonError::into_inner);
        let (fight, times) = &mut *fight;
        let was = fight.level;
        if cutscene {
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
        fight.share(asked)
    } else {
        asked
    };
    if CARS_BY_DRAWN.is_in_place() && LOOKED.fetch_add(1, Relaxed).is_multiple_of(LOOKS) {
        let lines = drawn_lines(crate::settings::output(), crate::render::upscaler::drawn_part());
        let share = by_drawn(lines, own_scale());
        WANTED.store(share.to_bits(), Relaxed);
        if let Some(n) = lines
            && LAST_LINES.swap(n, Relaxed) != n
        {
            tracing::info!(
                "cars: drawing {n} lines, car detail distance at {:.1} % of the engine's own unless one was chosen (XIAOHU_NATIVE_CARS_BY_DRAWN)",
                share * 100.0
            );
        }
    }
    let drawn_share = eased(f32::from_bits(BY_DRAWN.load(Relaxed)), f32::from_bits(WANTED.load(Relaxed)), cutscene);
    BY_DRAWN.store(drawn_share.to_bits(), Relaxed);
    let share = effective_share(asked, CHOSEN.load(Relaxed), cutscene, fight_on, fight_share, drawn_on, drawn_share);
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

    #[test]
    fn cars_scale_with_drawn_lines_down_to_half() {
        assert_eq!(drawn_lines(Some((2560, 1440)), 2.0 / 3.0), Some(960));
        assert_eq!(drawn_lines(Some((2560, 1440)), 0.5813), Some(840));
        assert_eq!(drawn_lines(Some((2560, 1440)), 0.5), Some(720));
        assert_eq!(drawn_lines(Some((1920, 1080)), 2.0 / 3.0), Some(720));
        assert_eq!(drawn_lines(Some((1920, 1080)), 0.5), Some(544));
        assert_eq!(drawn_lines(Some((3840, 2160)), 2.0 / 3.0), Some(1440));
        assert_eq!(drawn_lines(Some((2560, 1440)), 1.0), Some(1440));
        assert_eq!(drawn_lines(None, 2.0 / 3.0), None);
        assert_eq!(drawn_lines(Some((0, 0)), 0.5), None);

        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-4, "{a} is not {b}");
        near(by_drawn(Some(960), 1.0), 2.0 / 3.0);
        near(by_drawn(Some(840), 1.0), 840.0 / 1440.0);
        near(by_drawn(Some(720), 1.0), 0.5);
        near(by_drawn(Some(544), 1.0), LEAST_BY_DRAWN);
        assert_eq!([None, Some(0), Some(1440), Some(2160)].map(|n| by_drawn(n, 1.0)), [1.0; 4]);
        // The smaller console's 0.8 is part of it, not on top of it, and is never made longer.
        near(SMALL_CONSOLES * by_drawn(Some(960), SMALL_CONSOLES), 2.0 / 3.0);
        near(SMALL_CONSOLES * by_drawn(Some(544), SMALL_CONSOLES), LEAST_BY_DRAWN);
        assert_eq!(by_drawn(Some(1300), SMALL_CONSOLES), 1.0);
        // Same drawn-line height at the switch distance as on a Series X (1440 drawn lines).
        let drawn_px = |metres: f32, lines: f32| 1.45 / metres * lines;
        assert!((drawn_px(60.0 * by_drawn(Some(960), 1.0), 960.0) - drawn_px(60.0, 1440.0)).abs() < 1e-3);
    }

    #[test]
    fn the_share_by_drawn_lines_goes_there_slowly() {
        let wanted = by_drawn(Some(960), 1.0);
        let mut now = 1.0;
        let mut frames = 0;
        while now != wanted {
            let next = eased(now, wanted, false);
            assert!(next < now && now - next <= STEP + 1e-6, "{now} to {next}");
            (now, frames) = (next, frames + 1);
            assert!(frames <= 81, "it gets there");
        }
        assert!(frames >= 79, "{frames}");
        // There it stays; a cutscene has the full distance at once, and behind it the way is the same again.
        assert_eq!(eased(now, wanted, false), wanted);
        assert_eq!(eased(now, wanted, true), 1.0);
        assert!(eased(1.0, wanted, false) > 0.99);
        // Back up it goes as slowly.
        assert!(eased(wanted, 1.0, false) - wanted <= STEP + 1e-6);
    }

    #[test]
    fn drawn_lines_and_fight_respect_player_choice_and_cutscenes() {
        let q = by_drawn(Some(960), 1.0);
        assert_eq!(effective_share(1.0, false, false, false, 0.5, false, q), 1.0);
        assert_eq!(effective_share(1.0, false, false, false, 0.5, true, q), q);
        assert_eq!(effective_share(1.0, false, false, true, 0.5, false, q), 0.5);
        assert_eq!(effective_share(1.0, false, false, true, 0.8, true, q), q);
        assert_eq!(effective_share(1.0, false, false, true, 0.5, true, q), 0.5);
        assert_eq!(effective_share(1.25, true, false, true, 0.5, true, q), 1.25);
        assert_eq!(effective_share(0.75, true, false, false, 1.0, true, q), 0.75);
        assert_eq!(effective_share(1.0, false, true, true, 0.5, true, q), 1.0);
    }
}
