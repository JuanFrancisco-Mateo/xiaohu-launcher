//! A loading screen goes at a screen's rate, not at the card's; and so does every other picture
//! without a world in it.
//!
//! **Menus and all else without a world** (`XIAOHU_NO_WORLD_FPS`, on: 125 a second). Where no world has
//! been drawn for [`WORLD_STAYS`], a present waits until the last one is 8 ms old: the menu before
//! the game, the start and the loading before it, a map over the whole picture. They ran at 400 to
//! 1,700 a second, a processor core's worth of presents beside the threads that load and make
//! pipelines. A scene with a world, the one with a tip while a save loads too, is never held.
//!
//! No load gets longer by it: 44 starts of 1,255 in the logs of December 2026 had a limit of 30 to 60
//! frames for the whole game. From the start to the game's phases they took 15.2 s at best against 15.1
//! without a limit, and from there to the world 11.0 s in the middle of 30 of them against 11.7 of
//! 1,202. Were a step of the load bound to a picture, a twentieth of the pictures had shown it.
//!
//! **The loading screen itself**, slower still:
//!
//! The title draws a still picture then, and without a limit of the player's it presents it 600 to
//! 1,700 times a second: the card gets hot and loud over nothing, and some coils whistle. With
//! `XIAOHU_LOADING_FPS` (off until its run) each present on a loading screen waits until the last
//! one is a 60th of a second old. A wait is a plain sleep: nothing spins.
//!
//! **What is a loading screen** is the title's own word for it, a byte it sets when the screen
//! comes and clears when it goes ([`watch`]). While that is set and yet a world is drawn, as at the
//! seam of the two, nothing waits. The last seconds before the world, a scene with a tip, come
//! after the title has cleared it: they are left at full speed.
//!
//! **Loading itself** has not been seen to hang on how often the picture is shown: nine starts
//! under a limit of 35 to 45 frames took no longer than those without one, and a player's own limit
//! acts there today. The run that proves this switch has to say it once more, which is why
//! it is off.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const USUAL_FPS: u32 = 60;
/// `XIAOHU_NO_WORLD_FPS` unasked.
const MENU_FPS: u32 = 125;
/// Lines about stretches without a world in a session.
const MOST_LINES: u64 = 40;
/// A world drawn so short a time ago is still there.
const WORLD_STAYS: Duration = Duration::from_millis(250);

/// The rate asked for: `None` where nothing is, for an off word and 0, [`USUAL_FPS`] for an on word
/// or what cannot be read, else the number between 30 and 240.
pub(crate) fn fps_of(value: Option<&str>) -> Option<u32> {
    let value = value.map(str::trim).filter(|v| !v.is_empty())?;
    let word = |words: &[&str]| xiaohu_core::switch::match_word(value, words).is_some();
    if word(&["0", "off", "false", "no"]) {
        return None;
    }
    match value.parse::<u32>() {
        Ok(fps) if fps > 1 => Some(fps.clamp(30, 240)),
        _ => Some(USUAL_FPS),
    }
}

/// `XIAOHU_LOADING_FPS` (alias `VICTORY_LOADING_FPS`, off): the time from one present of a loading
/// screen to the next; `None`: full speed, as before.
fn interval() -> Option<Duration> {
    static INTERVAL: OnceLock<Option<Duration>> = OnceLock::new();
    *INTERVAL.get_or_init(|| {
        let asked = ["XIAOHU_LOADING_FPS", "VICTORY_LOADING_FPS"]
            .iter()
            .filter_map(|name| std::env::var(name).ok())
            .find(|v| !v.trim().is_empty());
        fps_of(asked.as_deref()).map(|fps| Duration::from_secs(1) / fps)
    })
}

/// `XIAOHU_NO_WORLD_FPS` (alias `VICTORY_NO_WORLD_FPS`, on): the time from one present to the next where
/// there is no world; `None`: full speed, as before.
fn menu_interval() -> Option<Duration> {
    static INTERVAL: OnceLock<Option<Duration>> = OnceLock::new();
    *INTERVAL.get_or_init(|| {
        let asked = ["XIAOHU_NO_WORLD_FPS", "VICTORY_NO_WORLD_FPS"]
            .iter()
            .filter_map(|name| std::env::var(name).ok())
            .find(|v| !v.trim().is_empty());
        let fps = menu_fps_of(asked.as_deref());
        tracing::info!(fps, "pictures without a world in them, menus and loading: at most so many a second (XIAOHU_NO_WORLD_FPS)");
        fps.map(|fps| Duration::from_secs(1) / fps)
    })
}

/// Unasked and for an on word [`MENU_FPS`], else as [`fps_of`].
fn menu_fps_of(value: Option<&str>) -> Option<u32> {
    let on = |v: &str| matches!(v.trim().to_ascii_lowercase().as_str(), "" | "1" | "on" | "true" | "yes");
    match value {
        Some(v) if !on(v) => fps_of(value),
        _ => Some(MENU_FPS),
    }
}

/// Whether a loading screen is held back at all in this run.
pub fn on() -> bool {
    interval().is_some()
}

/// Where the title says that a loading screen is up (a byte, not 0 while it is); 0: not known.
static SCREEN: AtomicUsize = AtomicUsize::new(0);

/// Tells where the title keeps its word for a loading screen.
///
/// # Safety
/// `at` is a byte that can be read for the rest of the run.
pub unsafe fn watch(at: usize) {
    SCREEN.store(at, Relaxed);
}

/// Whether the title's loading-screen byte is currently non-zero.
/// Returns `false` when no address has been registered via [`watch`].
pub(crate) fn is_loading_screen() -> bool {
    let screen = SCREEN.load(Relaxed);
    if screen == 0 {
        return false;
    }
    // SAFETY: readable for the run (`watch`); the title writes the byte in one piece.
    unsafe { (screen as *const u8).read_volatile() != 0 }
}

/// What the presents have shown so far.
struct Rest {
    /// The pass of the last world drawn, and when it was seen.
    pass: u64,
    drawn: Option<Instant>,
    /// The end of the last present's wait.
    last: Option<Instant>,
    /// The loading screen that is up.
    screen: Option<Screen>,
    /// The stretch without a world under way, with `XIAOHU_NO_WORLD_FPS`.
    empty: Option<Screen>,
}

/// The least time between two presents, `None`: any.
#[derive(Clone, Copy)]
struct Intervals {
    /// On the title's loading screen.
    loading: Option<Duration>,
    /// Wherever no world is drawn.
    menu: Option<Duration>,
}

/// What has ended with a present.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Gone {
    screen: Option<Screen>,
    empty: Option<Screen>,
}

/// One loading screen, or stretch without a world: its first present, how many there were, and how many waited for how long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Screen {
    since: Instant,
    presents: u64,
    held: u64,
    waited: Duration,
}

impl Rest {
    const fn new() -> Self {
        Self { pass: 0, drawn: None, last: None, screen: None, empty: None }
    }

    /// A present at `now`; `pass` is the last one over a world. Until when the title's thread is to
    /// wait, and what has gone with this present.
    fn present(
        &mut self,
        now: Instant,
        loading: bool,
        pass: u64,
        least: Intervals,
    ) -> (Option<Instant>, Gone) {
        if pass != self.pass {
            self.pass = pass;
            self.drawn = Some(now);
        }
        let last = self.last.replace(now);
        let world = self.drawn.is_some_and(|at| now.saturating_duration_since(at) < WORLD_STAYS);
        let count = |slot: &mut Option<Screen>, there: bool| {
            if !there {
                return slot.take();
            }
            slot.get_or_insert(Screen { since: now, presents: 0, held: 0, waited: Duration::ZERO }).presents += 1;
            None
        };
        let gone = Gone {
            screen: count(&mut self.screen, loading && least.loading.is_some()),
            empty: count(&mut self.empty, !world && least.menu.is_some()),
        };
        if world {
            return (None, gone);
        }
        let interval = least.loading.filter(|_| loading).max(least.menu);
        (last.zip(interval).map(|(last, interval)| last + interval).filter(|&until| until > now), gone)
    }

    fn waited(&mut self, from: Instant, to: Instant) {
        self.last = Some(to);
        for screen in [&mut self.screen, &mut self.empty].into_iter().flatten() {
            screen.held += 1;
            screen.waited += to.saturating_duration_since(from);
        }
    }
}

static REST: Mutex<Rest> = Mutex::new(Rest::new());

/// At the end of each present of the title's, on its thread, with no lock of ours held.
pub(crate) fn presented() {
    let least = Intervals { loading: interval(), menu: menu_interval() };
    if least.menu.is_none() && (least.loading.is_none() || SCREEN.load(Relaxed) == 0) {
        return;
    }
    let loading = least.loading.is_some() && is_loading_screen();
    let now = Instant::now();
    let (until, gone) =
        REST.lock().unwrap_or_else(|e| e.into_inner()).present(now, loading, crate::draw::last_heap_pass(), least);
    if let Some(gone) = gone.empty.filter(|gone| gone.held > 0) {
        static LINES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        if LINES.fetch_add(1, Relaxed) < MOST_LINES {
            tracing::info!(
                seconds = format_args!("{:.1}", now.saturating_duration_since(gone.since).as_secs_f32()),
                pictures = gone.presents,
                held = gone.held,
                waited_s = format_args!("{:.1}", gone.waited.as_secs_f32()),
                "a world is there again; the pictures without one were held back (XIAOHU_NO_WORLD_FPS=0: at full speed)"
            );
        }
    }
    if let Some(gone) = gone.screen {
        tracing::info!(
            seconds = format_args!("{:.1}", now.saturating_duration_since(gone.since).as_secs_f32()),
            pictures = gone.presents,
            held = gone.held,
            waited_s = format_args!("{:.1}", gone.waited.as_secs_f32()),
            "loading screen: gone; its pictures were held back (XIAOHU_LOADING_FPS=0: at full speed)"
        );
    }
    if let Some(until) = until {
        std::thread::sleep(until.saturating_duration_since(now));
        let end = Instant::now();
        // A card at rest behind our wait is no processor at its limit.
        crate::reflex::note_paced_us(end.saturating_duration_since(now).as_micros() as u64);
        REST.lock().unwrap_or_else(|e| e.into_inner()).waited(now, end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_micros(16_667);
    const MS: Duration = Duration::from_millis(1);
    /// The loading screen alone is held.
    const LOADING: Intervals = Intervals { loading: Some(FRAME), menu: None };
    /// As it comes: 125 a second.
    const MENU: Intervals = Intervals { loading: None, menu: Some(Duration::from_millis(8)) };

    /// Presents a millisecond of work apart for `secs`; `world`: each draws one.
    fn play(rest: &mut Rest, at: &mut Instant, secs: u64, loading: bool, world: bool) -> (u64, Option<Screen>) {
        let (presents, gone) = play_by(rest, at, secs, loading, world, LOADING);
        assert_eq!(gone.empty, None);
        (presents, gone.screen)
    }

    fn play_by(
        rest: &mut Rest,
        at: &mut Instant,
        secs: u64,
        loading: bool,
        world: bool,
        least: Intervals,
    ) -> (u64, Gone) {
        let (mut presents, mut gone) = (0, Gone::default());
        let end = *at + Duration::from_secs(secs);
        while *at < end {
            *at += MS;
            presents += 1;
            let pass = rest.pass + u64::from(world);
            let (until, g) = rest.present(*at, loading, pass, least);
            gone = Gone { screen: gone.screen.or(g.screen), empty: gone.empty.or(g.empty) };
            if let Some(until) = until {
                let from = std::mem::replace(at, until);
                rest.waited(from, until);
            }
        }
        (presents, gone)
    }

    #[test]
    fn a_loading_screen_goes_at_60_and_play_is_left_alone() {
        let (mut rest, mut at) = (Rest::new(), Instant::now());
        assert_eq!(play(&mut rest, &mut at, 5, false, false), (5_000, None), "a menu");
        let (shown, gone) = play(&mut rest, &mut at, 10, true, false);
        assert!((595..=605).contains(&shown), "ten seconds at 60: {shown}");
        assert_eq!(gone, None);
        let (shown, gone) = play(&mut rest, &mut at, 5, false, true);
        assert_eq!(shown, 5_000, "the world");
        let gone = gone.expect("said once it is gone");
        assert!((595..=605).contains(&gone.presents) && gone.held + 1 >= gone.presents);
        assert!(gone.waited > Duration::from_secs(9) && gone.waited < Duration::from_secs(10));
        assert_eq!(play(&mut rest, &mut at, 1, false, true).1, None, "not again");
    }

    #[test]
    fn a_world_drawn_under_a_loading_screen_is_not_held() {
        let (mut rest, mut at) = (Rest::new(), Instant::now());
        assert_eq!(play(&mut rest, &mut at, 2, true, true).0, 2_000);
        let (shown, _) = play(&mut rest, &mut at, 2, true, false);
        assert!((350..=360).contains(&shown), "a quarter of a second, then at 60: {shown}");
    }

    #[test]
    fn what_has_no_world_goes_at_125_and_a_world_is_left_alone() {
        let (mut rest, mut at) = (Rest::new(), Instant::now());
        let (shown, gone) = play_by(&mut rest, &mut at, 10, false, false, MENU);
        assert!((1_100..=1_255).contains(&shown), "a menu: {shown}");
        assert_eq!(gone, Gone::default());
        // The loading screen is no exception, with or without its own switch.
        let (shown, _) = play_by(&mut rest, &mut at, 4, true, false, MENU);
        assert!((440..=502).contains(&shown), "a loading screen: {shown}");
        let both = Intervals { loading: Some(FRAME), ..MENU };
        let (shown, _) = play_by(&mut rest, &mut at, 4, true, false, both);
        assert!((225..=242).contains(&shown), "the slower of the two: {shown}");
        let (shown, gone) = play_by(&mut rest, &mut at, 5, false, true, both);
        assert_eq!(shown, 5_000, "the world");
        let empty = gone.empty.expect("said once there is a world");
        assert!(empty.held + 1 >= empty.presents && empty.waited > Duration::from_secs(14));
        // A menu over the world: from a quarter of a second behind the last one on.
        let (shown, _) = play_by(&mut rest, &mut at, 1, false, false, both);
        assert!((325..=346).contains(&shown), "{shown}");
        let off = Intervals { loading: None, menu: None };
        assert_eq!(play_by(&mut rest, &mut at, 2, false, false, off).0, 2_000);
    }

    #[test]
    fn a_menu_goes_at_125_unless_asked_otherwise() {
        for on in [None, Some(""), Some("1"), Some("on"), Some(" Yes ")] {
            assert_eq!(menu_fps_of(on), Some(125), "{on:?}");
        }
        for off in [Some("0"), Some("off"), Some("False"), Some("no")] {
            assert_eq!(menu_fps_of(off), None, "{off:?}");
        }
        assert_eq!((menu_fps_of(Some("60")), menu_fps_of(Some("999"))), (Some(60), Some(240)));
    }

    #[test]
    fn a_picture_that_took_longer_anyway_does_not_wait() {
        let (mut rest, start) = (Rest::new(), Instant::now());
        for n in 0..5 {
            assert_eq!(rest.present(start + FRAME * n, true, 0, LOADING).0, None);
        }
        assert_eq!(rest.present(start + FRAME * 4 + MS, true, 0, LOADING).0, Some(start + FRAME * 5));
    }

    #[test]
    fn the_rate_is_asked_for_and_60_unless_a_number_is_named() {
        for off in [None, Some(" "), Some("0"), Some("off"), Some(" No "), Some("FALSE")] {
            assert_eq!(fps_of(off), None, "{off:?}");
        }
        for on in ["1", "on", "yes", "slow"] {
            assert_eq!(fps_of(Some(on)), Some(60), "{on}");
        }
        assert_eq!(fps_of(Some("120")), Some(120));
        assert_eq!(fps_of(Some("5")), Some(30));
        assert_eq!(fps_of(Some("1000")), Some(240));
    }
}
