//! Slow motion inside a freeze: single steps of the title's clock while it stands.
//!
//! The camera suite asks for each of them ([`ask`], `xiaohu_frozen_step_v1`), one for every new
//! picture of a frozen shot's film ("World speed"). The next tick takes it; without a word the
//! world stands. The player's hands stay off the game meanwhile: the editor has the pad, and the
//! title what was held at the freeze (`xiaohu_hle::modules::gameinput::held`).
//!
//! For films of the bench there is `XIAOHU_FREEZE_CREEP=<step>@<from>+<for>`.
//!
//! The film of a frozen shot is made picture by picture, each with a camera of its own and some of
//! the title's ticks to settle, now three and now five. With this switch the title's clock goes on
//! by `step` seconds in one tick for each new camera and stands in the others: from the `from`th
//! tick of a freeze on (until then the camera's path is laid), for `for` cameras. So the world goes
//! on by the same step with every picture, whatever the PC does.
//!
//! Only together with `XIAOHU_TEST_SCENE`; such a run gives the pad to the title, see
//! [`xiaohu_core::mod_api::BENCH_FILM`], else the player would lower the gun at the first step.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use xiaohu_core::mod_api::EDITOR_POSES;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Creep {
    step: f32,
    from: u32,
    pictures: u32,
}

static ASKED: LazyLock<Option<Creep>> = LazyLock::new(|| {
    let set = |name: &str| {
        std::env::var(name)
            .ok()
            .filter(|v: &String| !v.trim().is_empty())
    };
    let text = set("XIAOHU_FREEZE_CREEP")?;
    let creep = set("XIAOHU_TEST_SCENE").and_then(|_| parse(&text));
    if creep.is_none() {
        tracing::warn!(
            "creep: XIAOHU_FREEZE_CREEP={text} is not obeyed: <0.0005 to 0.03>@<ticks>+<pictures>, with XIAOHU_TEST_SCENE"
        );
    }
    creep
});

/// Ticks and steps of this freeze so far, and the camera last seen.
static TICKS: AtomicU32 = AtomicU32::new(0);
static STEPS: AtomicU32 = AtomicU32::new(0);
static POSE: AtomicU64 = AtomicU64::new(0);
static CREEPS: AtomicBool = AtomicBool::new(false);
/// The step a mod asked for and no tick has taken yet, in seconds; 0: none.
static WANTED: AtomicU32 = AtomicU32::new(0);
/// Steps taken on a mod's word in this freeze.
static TAKEN: AtomicU32 = AtomicU32::new(0);

/// The title never has a shorter step than this (`0x2226040`), and what divides by it was never
/// made for less.
const SHORTEST: f32 = 1.0 / 3000.0;
/// Its step at 30 pictures a second. More would no longer be slow.
const LONGEST: f32 = 1.0 / 30.0;

/// The holder of a frozen clock asks for one step; 0 asks whether one still waits. Returns 1:
/// noted, or none waits; 0: one still waits; -1: no such step.
pub(super) fn ask(seconds: f32) -> i32 {
    if ASKED.is_some() {
        // The bench steps by itself.
        return -1;
    }
    if seconds == 0.0 {
        return i32::from(WANTED.load(Ordering::Acquire) == 0);
    }
    // Some roundings below or above are still those.
    if !(SHORTEST * 0.999..=LONGEST * 1.001).contains(&seconds) {
        return -1;
    }
    let step = seconds.clamp(SHORTEST, LONGEST).to_bits();
    let noted = WANTED.compare_exchange(0, step, Ordering::AcqRel, Ordering::Acquire);
    i32::from(noted.is_ok())
}

/// The step asked for, once.
fn wanted() -> Option<f32> {
    if WANTED.load(Ordering::Acquire) == 0 {
        return None;
    }
    let bits = WANTED.swap(0, Ordering::AcqRel);
    if bits == 0 {
        return None;
    }
    let step = f32::from_bits(bits);
    if TAKEN.fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::info!(step, "creep: the frozen world goes on by single steps");
    }
    Some(step)
}

fn parse(text: &str) -> Option<Creep> {
    let (step, more) = text.trim().split_once('@')?;
    let (from, pictures) = more.split_once('+')?;
    let step = step
        .parse::<f32>()
        .ok()
        .filter(|s| (0.0005..=0.03).contains(s))?;
    Some(Creep {
        step,
        from: from.parse().ok()?,
        pictures: pictures.parse().ok()?,
    })
}

impl Creep {
    fn at(&self, tick: u32, another_camera: bool, steps: u32) -> Option<f32> {
        (another_camera && tick >= self.from && steps < self.pictures).then_some(self.step)
    }
}

pub fn asked() -> bool {
    ASKED.is_some()
}

/// A mod stops the title's clock.
pub(super) fn freeze_begins() {
    TICKS.store(0, Ordering::Relaxed);
    STEPS.store(0, Ordering::Relaxed);
    CREEPS.store(false, Ordering::Release);
    WANTED.store(0, Ordering::Release);
    TAKEN.store(0, Ordering::Relaxed);
}

/// The clock is given back: a step asked for last is not taken any more.
pub(super) fn freeze_ends() {
    WANTED.store(0, Ordering::Release);
    CREEPS.store(false, Ordering::Release);
    let taken = TAKEN.swap(0, Ordering::Relaxed);
    if taken != 0 {
        tracing::info!(taken, "creep: the freeze is over; the world went on by so many single steps");
    }
}

/// One tick of a frozen world: the step it gets all the same.
pub(super) fn step() -> Option<f32> {
    let Some(creep) = *ASKED else {
        let step = wanted();
        CREEPS.store(step.is_some(), Ordering::Release);
        return step;
    };
    let tick = TICKS.fetch_add(1, Ordering::Relaxed);
    let pose = EDITOR_POSES.load(Ordering::Acquire);
    let steps = STEPS.load(Ordering::Relaxed);
    let step = creep.at(tick, POSE.swap(pose, Ordering::Relaxed) != pose, steps);
    CREEPS.store(step.is_some(), Ordering::Release);
    if step.is_some() {
        STEPS.store(steps + 1, Ordering::Relaxed);
        if steps % 60 == 0 {
            tracing::warn!(
                tick,
                steps = steps + 1,
                creep.step,
                "creep: the frozen world goes on by a step"
            );
        }
    }
    step
}

/// Whether the frozen world goes on in this tick: then what swings goes by the title's clock, too.
pub(super) fn creeps() -> bool {
    CREEPS.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_asked_for_is_taken_once_and_not_after_the_freeze() {
        freeze_begins();
        assert_eq!((ask(0.0), step()), (1, None));
        for step in [f32::NAN, -0.001, 0.0003, 0.034, f32::INFINITY] {
            assert_eq!(ask(step), -1, "{step}");
        }
        assert_eq!(ask(0.002), 1);
        // One at a time, and it says so while it waits.
        assert_eq!((ask(0.002), ask(0.0)), (0, 0));
        assert_eq!(step(), Some(0.002));
        assert!(creeps());
        assert_eq!((ask(0.0), step()), (1, None));
        assert!(!creeps());
        // The shortest the title has.
        assert_eq!(ask(1.0 / 3000.0 - 1e-9), 1);
        assert_eq!(step(), Some(SHORTEST));
        // The end of a freeze takes back what still waits; so does the next beginning.
        assert_eq!(ask(0.002), 1);
        freeze_ends();
        assert_eq!((ask(0.0), step()), (1, None));
        assert_eq!(ask(0.002), 1);
        freeze_begins();
        assert_eq!(step(), None);
    }

    #[test]
    fn a_step_for_some_ticks_and_nothing_else_is_understood() {
        let creep = parse(" 0.001@70+500 ").unwrap();
        assert_eq!(
            creep,
            Creep {
                step: 0.001,
                from: 70,
                pictures: 500
            }
        );
        for (tick, camera, steps, step) in [
            (69, true, 0, None),
            (70, false, 0, None),
            (70, true, 0, Some(0.001)),
            (9000, true, 499, Some(0.001)),
            (9000, true, 500, None),
        ] {
            assert_eq!(creep.at(tick, camera, steps), step);
        }
        for text in [
            "",
            "1",
            "0.001",
            "0.001@5",
            "0@1+1",
            "0.1@1+1",
            "NaN@1+1",
            "0.001@-1+1",
            "0.001@1+x",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
