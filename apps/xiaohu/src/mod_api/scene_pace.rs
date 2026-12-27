//! The living world goes as fast as the scene of recorded people in it.
//!
//! A film of a 3D Replay is made picture by picture: the recording goes on by one step of the film
//! (1/60 s), then the title draws some pictures until all of it has arrived, about 0.12 s in all.
//! The title's clock ran on in real time meanwhile, so what the recording does not hold went 7 to
//! 9 times too fast in the film, as wires in the wind. A wire is thinner than a point of the far
//! sun shadow maps; its shadow is a row of soft patches that run along a wall as the wire swings by
//! centimetres. In the game they wander within two seconds, in the film they came and went from
//! picture to picture (run opus-clip-103738).
//!
//! So where a scene goes slower than time does, the title's clock goes as slowly. How far the scene
//! went comes with each of its frames (`hair_time::said`). Nothing is asked of the mod, and a clip
//! that plays at its own speed, stands, or is wound on leaves the clock alone.
//!
//! `XIAOHU_EDITOR_SCENE_PACE=0`: the title's clock runs on in real time, to compare.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex};

use xiaohu_core::mod_api::timestamp_ns;

/// A scene slower than this against real time is a film or slow motion.
const SLOW: f32 = 0.7;
/// So many frames in a row have to say so: one alone is a late picture.
const IN_A_ROW: u32 = 2;
/// Two frames farther apart than this belong to no film.
const LONGEST_GAP_S: f32 = 1.5;
/// The title never has a shorter step (`0x2226040`), nor, by itself, a longer one.
const SHORTEST_S: f32 = 1.0 / 3000.0;
const LONGEST_S: f32 = 1.0 / 15.0;

static ON: LazyLock<bool> =
    LazyLock::new(|| std::env::var("XIAOHU_EDITOR_SCENE_PACE").as_deref().map(str::trim) != Ok("0"));
/// Whether a scene is slow now: all a tick looks at otherwise.
static SLOWED: AtomicBool = AtomicBool::new(false);
/// What the last tick got of the title's time (seconds as bits).
static GIVEN: AtomicU32 = AtomicU32::new(0);
static PACE: Mutex<Pace> = Mutex::new(Pace::new());

struct Pace {
    /// When the scene's last frame came.
    told_ns: Option<u64>,
    /// Frames in a row that say the other thing than `slow`.
    other: u32,
    slow: bool,
    /// Real seconds between two frames, evened out.
    apart_s: f32,
    /// The world's seconds for a real one, until the next frame.
    speed: f32,
    /// What the scene went on by and the world not yet; below 0: the world is ahead.
    owed_s: f32,
    ticked_ns: Option<u64>,
    frames: u32,
    asked_s: f64,
    given_s: f64,
    real_s: f64,
}

impl Pace {
    const fn new() -> Self {
        Self {
            told_ns: None,
            other: 0,
            slow: false,
            apart_s: 0.0,
            speed: 1.0,
            owed_s: 0.0,
            ticked_ns: None,
            frames: 0,
            asked_s: 0.0,
            given_s: 0.0,
            real_s: 0.0,
        }
    }

    /// A frame of the scene came that is `went` seconds on from the one before.
    fn told(&mut self, now_ns: u64, went: f32) {
        if went <= 0.0 {
            // It stands, begins, or the same frame is given once more.
            if !self.slow {
                self.told_ns = Some(now_ns);
                self.other = 0;
            }
            return;
        }
        let Some(before) = self.told_ns.replace(now_ns) else {
            return;
        };
        let real = now_ns.saturating_sub(before) as f32 * 1e-9;
        if real <= 0.0 {
            return;
        }
        if real > LONGEST_GAP_S {
            self.ends(now_ns);
            return;
        }
        if (went / real < SLOW) == self.slow {
            self.other = 0;
        } else {
            self.other += 1;
            if self.other >= IN_A_ROW {
                if self.slow {
                    self.ends(now_ns);
                    return;
                }
                *self = Self { told_ns: Some(now_ns), slow: true, apart_s: real, ..Self::new() };
            }
        }
        if !self.slow {
            return;
        }
        self.apart_s += (real - self.apart_s) * 0.25;
        // What was left over or given too much is made up for, evenly.
        let left = self.owed_s.clamp(-went, went);
        self.owed_s = left + went;
        self.speed = ((went + 0.5 * left) / self.apart_s).clamp(0.0, 1.0);
        self.frames += 1;
        self.asked_s += f64::from(went);
        self.real_s += f64::from(real);
    }

    /// The step the title's clock takes in this tick; `None`: its own.
    fn step(&mut self, now_ns: u64) -> Option<f32> {
        if !self.slow {
            return None;
        }
        let seconds = |from: u64| now_ns.saturating_sub(from) as f32 * 1e-9;
        if self.told_ns.map_or(f32::MAX, seconds) > (3.0 * self.apart_s).clamp(0.25, LONGEST_GAP_S) {
            self.ends(now_ns);
            return None;
        }
        let real = self.ticked_ns.replace(now_ns).map_or(SHORTEST_S, seconds);
        let step = (real * self.speed).min(self.owed_s).clamp(SHORTEST_S, LONGEST_S);
        self.owed_s -= step;
        self.given_s += f64::from(step);
        Some(step)
    }

    fn ends(&mut self, now_ns: u64) {
        if self.slow {
            tracing::info!(
                frames = self.frames,
                scene_s = self.asked_s as f32,
                world_s = self.given_s as f32,
                real_s = self.real_s as f32,
                "scene pace: the title's clock runs in real time again"
            );
        }
        *self = Self { told_ns: Some(now_ns), ..Self::new() };
    }
}

/// A frame of the scene was taken; `went`: how far the scene went on with it, where the mod says so.
pub(super) fn told(went: Option<f32>) {
    let (true, Some(went)) = (*ON, went) else {
        return;
    };
    let mut pace = PACE.lock().unwrap_or_else(|e| e.into_inner());
    let was = pace.slow;
    pace.told(timestamp_ns(), went);
    if pace.slow && !was {
        tracing::info!(speed = pace.speed, "scene pace: the living world goes as slowly as the scene");
    }
    SLOWED.store(pace.slow, Ordering::Release);
}

/// The scene is over.
pub(super) fn forget() {
    if SLOWED.load(Ordering::Acquire) {
        let mut pace = PACE.lock().unwrap_or_else(|e| e.into_inner());
        pace.ends(timestamp_ns());
        SLOWED.store(false, Ordering::Release);
    }
}

/// One tick of the title's clock that no mod holds: the step it takes; `None`: its own.
pub(super) fn step() -> Option<f32> {
    if !SLOWED.load(Ordering::Acquire) {
        return None;
    }
    let mut pace = PACE.lock().unwrap_or_else(|e| e.into_inner());
    let step = pace.step(timestamp_ns());
    GIVEN.store(step.unwrap_or(0.0).to_bits(), Ordering::Release);
    SLOWED.store(pace.slow, Ordering::Release);
    step
}

/// The title's own time in this tick, for what sets the scene's against it: `real_s`, or less
/// where the clock is slowed.
pub(super) fn titles_seconds(real_s: f32) -> f32 {
    if SLOWED.load(Ordering::Acquire) {
        f32::from_bits(GIVEN.load(Ordering::Acquire))
    } else {
        real_s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    /// `frames` of a film, each `went` seconds on, with `ticks` ticks of `tick_ms` for each. The
    /// world's seconds in each of them; a tick with the title's own step counts in full.
    fn film(
        p: &mut Pace,
        now: &mut u64,
        frames: usize,
        went: f32,
        ticks: impl Fn(usize) -> u64,
        tick_ms: u64,
    ) -> Vec<f32> {
        (0..frames)
            .map(|i| {
                p.told(*now, went);
                (0..ticks(i))
                    .map(|_| {
                        *now += tick_ms * MS;
                        p.step(*now).unwrap_or(tick_ms as f32 / 1e3)
                    })
                    .sum()
            })
            .collect()
    }

    #[test]
    fn in_a_film_the_world_goes_on_by_the_films_own_step() {
        // As in the run: 1/60 s a picture, four to seven pictures of the title of 24 ms for each.
        let (mut p, mut now) = (Pace::new(), 5 * MS);
        let world = film(&mut p, &mut now, 300, 1.0 / 60.0, |i| [5, 4, 6, 5, 7, 4][i % 6], 24);
        assert!(world[0] > 0.09, "real time before: {}", world[0]);
        let film_s = 290.0 / 60.0;
        let sum: f32 = world[10..].iter().sum();
        assert!((sum / film_s - 1.0).abs() < 0.03, "{sum} against {film_s}");
        for (i, w) in world[10..].iter().enumerate() {
            assert!((0.5..1.6).contains(&(w * 60.0)), "picture {i}: {w}");
        }
    }

    #[test]
    fn a_clip_that_plays_stands_or_is_wound_on_leaves_the_clock_alone() {
        let (mut p, mut now) = (Pace::new(), 5 * MS);
        for i in 0..200u64 {
            // At its own speed; every tenth picture is late, and the scene as much farther.
            let ms = if i % 10 == 0 { 60 } else { 16 };
            now += ms * MS;
            p.told(now, ms as f32 / 1e3);
            assert_eq!(p.step(now), None);
        }
        // One frame handed in late, the next early.
        for ms in [36, 6, 16, 40, 2, 16] {
            now += ms * MS;
            p.told(now, 0.016);
            assert_eq!(p.step(now), None);
        }
        for went in [0.0, 0.2] {
            for _ in 0..200 {
                now += 16 * MS;
                p.told(now, went);
                assert_eq!(p.step(now), None);
            }
        }
    }

    #[test]
    fn slow_motion_slows_the_world_and_the_end_gives_the_clock_back() {
        let (mut p, mut now) = (Pace::new(), 5 * MS);
        film(&mut p, &mut now, 20, 0.004, |_| 1, 16);
        assert!((p.speed - 0.25).abs() < 0.1, "{}", p.speed);
        // Nothing comes any more: a quarter of a second, then the title's own steps.
        let mut slow = 0;
        while p.step(now).is_some() {
            now += 16 * MS;
            slow += 1;
            assert!(slow < 20);
        }
        assert!(!p.slow);
        // And at once where the scene goes at its own speed again.
        film(&mut p, &mut now, 20, 0.004, |_| 1, 16);
        assert!(p.slow);
        film(&mut p, &mut now, 3, 0.016, |_| 1, 16);
        assert_eq!(p.step(now), None);
    }

    #[test]
    fn a_step_is_never_shorter_or_longer_than_the_title_knows() {
        let (mut p, mut now) = (Pace::new(), 5 * MS);
        for w in film(&mut p, &mut now, 200, 1.0 / 960.0, |_| 5, 24).iter().skip(5) {
            // Five of the shortest are more than the film asks for: not shorter all the same.
            assert!((5.0 * SHORTEST_S - 1e-6..5.1 * SHORTEST_S).contains(w), "{w}");
        }
        let (mut p, mut now) = (Pace::new(), 5 * MS);
        for w in film(&mut p, &mut now, 10, 0.5, |_| 1, 1000).iter().skip(4) {
            assert_eq!(*w, LONGEST_S);
        }
    }
}
