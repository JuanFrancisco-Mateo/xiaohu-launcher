//! People of a recording whose joints were not recorded walk by the title's own means.
//!
//! Only the nearest people have their joints in a recording. All others have a place and a turn
//! and slid along, standing. The title can walk them: how a person moves its legs hangs on one
//! number, the move blend ratio (`[C]` = read in the code of retail 1.0.2.1):
//! - `[C]` `CPedMotionData`, `[md + 0x14b0]`: what is wanted at `+0x10`, held between `+0x34` (least)
//!   and `+0x30` (most) by `0x908680` and written to `+0x20`: with both at the same number that
//!   number comes out, whatever the person's task wants, also nothing. `SET_PED_MIN_` and
//!   `SET_PED_MAX_MOVE_BLEND_RATIO` (`0x4bda030`, `0x4bd9930`) set the two.
//! - `[C]` `0x4e2d5a0(gait, person, gait out, kind, 0)`: turns a speed (kind 2, metres a second) into
//!   that number (kind 0) out of the speeds of THIS person's own way of walking (`0x51f7cd0`), as
//!   the title does where a speed is asked for. So the legs go as fast as the ground.
//! - `[C]` `SET_PED_MOVE_RATE_OVERRIDE` (`0x4bd6370` -> `0x4be35c0`): how fast the legs' clips run, 0 to
//!   1.15, for the next frame. The gait is chosen by the speed in the SCENE's time and runs as fast
//!   as the scene does: in slow motion a runner runs slowly instead of walking, in a pause a foot
//!   stays in the air, and in a film made picture by picture the steps still fit.
//!
//! `XIAOHU_EDITOR_FAR_WALK`: 0 (default until it has been seen) = they stand and slide, 1 = on.
//! A log line says after a while how fast the foot on the ground still slides.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use xiaohu_core::mod_api::{BoneQts, SceneTransform};

use super::{anims, natives, pose};

const SET_LEAST: usize = 0x04BD_A030;
const SET_MOST: usize = 0x04BD_9930;
const RESET_LEAST: usize = 0x04BC_8200;
const RESET_MOST: usize = 0x04BC_7EE0;
const SET_LEG_RATE: usize = 0x04BD_6370;
const LEG_RATE_WORKER: usize = 0x04BE_35C0;
const CONVERT_GAIT: usize = 0x04E2_D5A0;
#[rustfmt::skip]
const CODE: [(usize, [u8; 16]); 7] = [
    (SET_LEAST, [0x56, 0x48, 0x83, 0xEC, 0x40, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x30, 0x83, 0x79, 0x10, 0x00, 0x48]),
    (SET_MOST, [0x56, 0x48, 0x83, 0xEC, 0x40, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x30, 0x83, 0x79, 0x10, 0x00, 0x48]),
    (RESET_LEAST, [0x56, 0x48, 0x83, 0xEC, 0x30, 0x83, 0x79, 0x10, 0x00, 0x48, 0x89, 0xCE, 0x78, 0x4C, 0x48, 0x8D]),
    (RESET_MOST, [0x56, 0x48, 0x83, 0xEC, 0x30, 0x83, 0x79, 0x10, 0x00, 0x48, 0x89, 0xCE, 0x78, 0x4C, 0x48, 0x8D]),
    (SET_LEG_RATE, [0x56, 0x48, 0x83, 0xEC, 0x40, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x30, 0x83, 0x79, 0x10, 0x00, 0x48]),
    (LEG_RATE_WORKER, [0x48, 0x83, 0xEC, 0x48, 0xC5, 0xF8, 0x29, 0x7C, 0x24, 0x30, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x20]),
    (CONVERT_GAIT, [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x38, 0x44, 0x8B, 0x51, 0x08, 0x45, 0x39, 0xCA]),
];

/// Slower than this somebody shifts their weight, faster than that nobody runs.
const WALKS_FROM: f32 = 0.35;
const RUNS_TO: f32 = 9.0;
/// Farther than this between two frames is a jump in the clip.
const JUMP_M: f32 = 3.0;
/// The speed is taken over so long, and somebody who does not go on for so long stands or the
/// scene is paused.
const MEASURED_OVER_S: f32 = 0.12;
const STILL_AFTER_S: f32 = 0.6;
const LEG_RATE_MOST: f32 = 1.15;

static ON: LazyLock<bool> = LazyLock::new(|| {
    matches!(
        std::env::var("XIAOHU_EDITOR_FAR_WALK").as_deref().map(str::trim),
        Ok("1" | "on" | "ON" | "true" | "TRUE")
    )
});
static AVAILABLE: AtomicBool = AtomicBool::new(false);
/// Who is measured (`Feet`): one person, once.
static MEASURED: AtomicUsize = AtomicUsize::new(0);
static TOLD: AtomicU32 = AtomicU32::new(0);

pub fn is_active() -> bool {
    AVAILABLE.load(Ordering::Acquire)
}

/// # Safety
/// `base..base + size` is the mapped retail 1.0.2.1 image.
pub unsafe fn install(base: usize, size: usize) {
    if !*ON {
        return;
    }
    let known = CODE.iter().all(|&(at, code)| {
        at + code.len() <= size && unsafe { ((base + at) as *const [u8; 16]).read_unaligned() } == code
    });
    AVAILABLE.store(known && anims::is_available(), Ordering::Release);
    tracing::info!(known, "scene-far-walk: people without recorded joints walk by the game's own means");
}

/// How far and how fast somebody goes, out of the places they are put at.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pace {
    last: Option<([f32; 3], f64)>,
    /// Since the speed was last worked out: metres ahead, seconds of the scene, real seconds.
    part: [f32; 3],
    still_s: f32,
    /// Metres a second in the scene's time.
    mps: f32,
    /// How fast the scene's time goes: 1 = as the title's.
    rate: f32,
}

impl Pace {
    /// They are put at `to` in this tick, `real_s` after the one before. `scene_s` is the scene's
    /// clock, counted on; `None`: the mod does not tell it, the scene goes as time does.
    pub fn at(&mut self, to: &SceneTransform, scene_s: Option<f64>, real_s: f32) {
        let real_s = real_s.clamp(0.0, 0.5);
        let clock = scene_s.unwrap_or_else(|| self.last.map_or(0.0, |(_, was)| was) + f64::from(real_s));
        let Some((from, was)) = self.last.replace((to.pos, clock)) else {
            self.rate = 1.0;
            return;
        };
        let by: [f32; 3] = std::array::from_fn(|k| to.pos[k] - from[k]);
        let far = (by[0] * by[0] + by[1] * by[1] + by[2] * by[2]).sqrt();
        let scene = (clock - was) as f32;
        if !far.is_finite() || far > JUMP_M || !(0.0..=0.6).contains(&scene) {
            // Somewhere else, but most likely walking on as before.
            self.part = [0.0; 3];
            self.still_s = 0.0;
            return;
        }
        // Ahead only: whoever goes sideways or back is no walker for the title.
        let ahead = by[0] * to.axes[1][0] + by[1] * to.axes[1][1];
        let went = by[0].hypot(by[1]);
        let ahead = if ahead > 0.6 * went { went } else { 0.0 };
        self.part = [self.part[0] + ahead, self.part[1] + scene, self.part[2] + real_s];
        self.still_s = if scene > 0.0 { 0.0 } else { self.still_s + real_s };
        if self.still_s > STILL_AFTER_S {
            self.rate = 0.0; // Paused: the legs stay where they are.
            self.part = [0.0; 3];
        } else if self.part[2] >= MEASURED_OVER_S && self.part[1] > 0.0 && scene > 0.0 {
            let [way, scene, real] = self.part;
            let (mps, rate) = (way / scene, scene / real);
            // A change of step, not a wrong picture between two samples.
            let blend = if self.rate == 0.0 || self.mps == 0.0 { 1.0 } else { 0.5 };
            self.mps += (mps - self.mps) * blend;
            self.rate += (rate - self.rate) * blend;
            if self.mps < 0.05 {
                self.mps = 0.0;
            }
            self.part = [0.0; 3];
        }
    }

    /// Metres a second and how fast the legs go, or `None` for somebody who stands.
    fn walks(&self) -> Option<(f32, f32)> {
        (WALKS_FROM..RUNS_TO)
            .contains(&self.mps)
            .then_some((self.mps, self.rate.clamp(0.0, LEG_RATE_MOST)))
    }
}

/// What the title says when its own answer is none.
fn usual_ratio(mps: f32) -> f32 {
    // Walking to 1.8, jogging to 3.2, running to 4.8 metres a second.
    match mps {
        v if v < 1.8 => 0.4 + (v / 1.8) * 0.6,
        v if v < 3.2 => 1.0 + (v - 1.8) / 1.4 * 0.5,
        v if v < 4.8 => 1.5 + (v - 3.2) / 1.6 * 0.5,
        v => (2.0 + (v - 4.8) / 2.2).min(3.0),
    }
}

/// A gait as the title hands it round: number, place inside the gait, what the number is
/// (0 = move blend ratio, 2 = metres a second), which gait (5 = not said).
#[repr(C, align(16))]
struct Gait(f32, f32, u32, u32);

/// The move blend ratio at which this person goes `mps`, and how much faster (over 1) or slower than
/// as made its legs have to go there: a gait has a least and a greatest speed.
unsafe fn ratio_for(base: usize, ent: usize, mps: f32) -> (f32, f32) {
    type Convert = unsafe extern "system" fn(*const Gait, usize, *mut u32, u32, usize) -> f32;
    let convert: Convert = unsafe { std::mem::transmute(base + CONVERT_GAIT) };
    let speed = Gait(mps, 0.5, 2, 5);
    let mut gait = 5u32;
    let ratio = unsafe { convert(&speed, ent, &mut gait, 0, 0) };
    // (0.101 is where the title's walking begins.)
    if !ratio.is_finite() || !(0.1..=3.0).contains(&ratio) {
        return (usual_ratio(mps), 1.0);
    }
    let goes = unsafe { convert(&Gait(ratio, 0.5, 0, 5), ent, &mut gait, 2, 0) };
    let fits = mps / goes;
    (ratio, if fits.is_finite() && goes > 0.2 { fits.clamp(0.5, 1.5) } else { 1.0 })
}

/// One person without recorded joints.
#[derive(Clone, Copy, Debug, Default)]
pub struct Walker {
    pace: Pace,
    held: bool,
    animal: Option<bool>,
    ent: usize,
}

impl Walker {
    /// The person is put at `to` in this tick.
    ///
    /// # Safety
    /// Script thread, GC mutator held, [`is_active`]; `handle` and `ent` are the person of now.
    pub unsafe fn step(
        &mut self,
        base: usize,
        handle: natives::EntityHandle,
        ent: usize,
        to: &SceneTransform,
        scene_s: Option<f64>,
        real_s: f32,
    ) {
        self.ent = ent;
        let animal = *self.animal.get_or_insert_with(|| unsafe { pose::is_animal(base, ent) });
        self.pace.at(to, scene_s, real_s);
        let Some((mps, legs)) = self.pace.walks().filter(|_| !animal) else {
            unsafe { self.let_go(base, handle) };
            return;
        };
        let (ratio, fits) = {
            let _title = unsafe { anims::LiveTitle::new(base) };
            unsafe { ratio_for(base, ent, mps) }
        };
        let legs = (legs * fits).min(LEG_RATE_MOST);
        // Told anew in every tick: the leg rate holds for one frame.
        for (native, number) in [(SET_LEAST, ratio), (SET_MOST, ratio), (SET_LEG_RATE, legs)] {
            unsafe {
                natives::call_native(base, native, &[handle[0], handle[1], u64::from(number.to_bits())], 0);
            }
        }
        if !self.held && TOLD.fetch_add(1, Ordering::Relaxed) < 6 {
            tracing::info!(mps, ratio, legs, fits, usual = usual_ratio(mps), "scene-far-walk: somebody walks");
        }
        self.held = true;
        let first = MEASURED.compare_exchange(0, ent, Ordering::Relaxed, Ordering::Relaxed);
        if first.is_ok() || first == Err(ent) {
            unsafe { measure(base, ent, to, mps, legs, real_s) };
        }
    }

    /// The person has joints, or an animation: its pace is only followed, for when they end.
    ///
    /// # Safety
    /// As [`Walker::step`].
    pub unsafe fn watch(
        &mut self,
        base: usize,
        handle: natives::EntityHandle,
        to: &SceneTransform,
        scene_s: Option<f64>,
        real_s: f32,
    ) {
        self.pace.at(to, scene_s, real_s);
        unsafe { self.let_go(base, handle) };
    }

    /// The person stands, sits, is animated or has joints: the title's own numbers again.
    ///
    /// # Safety
    /// As [`Walker::step`].
    pub unsafe fn let_go(&mut self, base: usize, handle: natives::EntityHandle) {
        if !std::mem::take(&mut self.held) {
            return;
        }
        // Another one is measured, if this one was not for long enough.
        let mut feet = FEET.lock().unwrap_or_else(|e| e.into_inner());
        if feet.as_ref().is_none_or(|f| f.ticks < 60)
            && MEASURED.compare_exchange(self.ent, 0, Ordering::Relaxed, Ordering::Relaxed).is_ok()
        {
            *feet = None;
        }
        drop(feet);
        // The two resets leave the numbers as they are (`[C]` `0x4bee4d0`, `0x4bee6f0`).
        for (native, number) in [(SET_LEAST, 0.0f32), (SET_MOST, 3.0)] {
            unsafe {
                natives::call_native(base, native, &[handle[0], handle[1], u64::from(number.to_bits())], 0);
            }
        }
        for native in [RESET_LEAST, RESET_MOST] {
            unsafe { natives::call_native(base, native, &[handle[0], handle[1]], 0) };
        }
    }

    /// Nothing is known of the way before, as after a seat or a new body.
    pub fn forget(&mut self) {
        self.pace = Pace::default();
    }
}

/// How fast the foot on the ground slides while somebody walks.
#[derive(Default)]
struct Feet {
    joints: Vec<BoneQts>,
    before: Option<SceneTransform>,
    slides: f32,
    goes: f32,
    lift: [f32; 2],
    ticks: u32,
}

static FEET: std::sync::Mutex<Option<Feet>> = std::sync::Mutex::new(None);
const FEET_TICKS: u32 = 300;

fn place(at: &SceneTransform, joint: &BoneQts) -> [f32; 2] {
    std::array::from_fn(|k| at.pos[k] + (0..3).map(|r| joint.trans[r] * at.axes[r][k]).sum::<f32>())
}

impl Feet {
    /// The joints of now belong to the place of the tick before (`was`), those kept to `self.before`.
    fn see(&mut self, joints: Vec<BoneQts>, was: SceneTransform, real_s: f32) {
        if let Some(before) = self.before
            && self.joints.len() == joints.len()
            && real_s > 0.0
        {
            let low = joints.iter().map(|j| j.trans[2]).fold(f32::MAX, f32::min);
            let slides = joints
                .iter()
                .zip(&self.joints)
                .filter(|(j, _)| j.trans[2] < low + 0.05)
                .map(|(j, k)| {
                    let (a, b) = (place(&was, j), place(&before, k));
                    (a[0] - b[0]).hypot(a[1] - b[1]) / real_s
                })
                .fold(f32::MAX, f32::min);
            let goes = (was.pos[0] - before.pos[0]).hypot(was.pos[1] - before.pos[1]) / real_s;
            if slides < 20.0 && goes < 20.0 {
                self.slides += slides;
                self.goes += goes;
                self.lift = [self.lift[0].min(low), self.lift[1].max(low)];
                self.ticks += 1;
            }
        }
        self.joints = joints;
        self.before = Some(was);
    }
}

unsafe fn measure(base: usize, ent: usize, to: &SceneTransform, mps: f32, legs: f32, real_s: f32) {
    static WAS: std::sync::Mutex<Option<SceneTransform>> = std::sync::Mutex::new(None);
    let Some(was) = WAS.lock().unwrap_or_else(|e| e.into_inner()).replace(*to) else {
        return;
    };
    let mut feet = FEET.lock().unwrap_or_else(|e| e.into_inner());
    let feet = feet.get_or_insert_with(Feet::default);
    if feet.ticks >= FEET_TICKS {
        return;
    }
    let mut joints = Vec::new();
    if unsafe { pose::read_standing_pose(base, ent, &mut joints, 1024) }.is_none() {
        return;
    }
    feet.see(joints, was, real_s);
    if matches!(feet.ticks, 60 | FEET_TICKS) {
        let n = feet.ticks as f32;
        tracing::info!(
            ticks = feet.ticks,
            goes_mps = feet.goes / n,
            foot_slides_mps = feet.slides / n,
            wanted_mps = mps,
            legs,
            "scene-far-walk: the foot on the ground of one who walks (as fast as they go: no legs move)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: f32) -> SceneTransform {
        SceneTransform {
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            pos: [5.0, y, 1.0],
        }
    }

    /// Ticks of 1/60 s; the scene goes on by `step` in every `every`th of them.
    fn play(pace: &mut Pace, mps: f32, step: f64, every: u32, ticks: u32, clock: &mut f64) {
        for i in 0..ticks {
            if i % every == 0 {
                *clock += step;
            }
            pace.at(&at((*clock * f64::from(mps)) as f32), Some(*clock), 1.0 / 60.0);
        }
    }

    #[test]
    fn the_gait_goes_by_the_scene_and_the_legs_by_its_time() {
        let mut clock = 10.0;
        let mut pace = Pace::default();
        play(&mut pace, 1.4, 1.0 / 60.0, 1, 60, &mut clock);
        let (mps, legs) = pace.walks().unwrap();
        assert!((mps - 1.4).abs() < 0.02 && (legs - 1.0).abs() < 0.03, "{mps} {legs}");
        // A quarter of the speed: the same walk, a quarter as fast.
        play(&mut pace, 1.4, 0.25 / 60.0, 1, 120, &mut clock);
        let (mps, legs) = pace.walks().unwrap();
        assert!((mps - 1.4).abs() < 0.05 && (legs - 0.25).abs() < 0.03, "{mps} {legs}");
        // A film, one picture in three ticks.
        play(&mut pace, 1.4, 1.0 / 60.0, 3, 180, &mut clock);
        let (mps, legs) = pace.walks().unwrap();
        assert!((mps - 1.4).abs() < 0.05 && (legs - 0.33).abs() < 0.08, "{mps} {legs}");
        // Paused: still a walker, on legs that stand.
        play(&mut pace, 1.4, 0.0, 1, 60, &mut clock);
        assert_eq!(pace.walks().unwrap().1, 0.0);
        play(&mut pace, 1.4, 1.0 / 60.0, 1, 30, &mut clock);
        assert!((pace.walks().unwrap().1 - 1.0).abs() < 0.05);
    }

    #[test]
    fn who_stands_goes_back_or_jumps_does_not_walk() {
        let mut clock = 0.0;
        let mut pace = Pace::default();
        play(&mut pace, 0.0, 1.0 / 60.0, 1, 60, &mut clock);
        assert!(pace.walks().is_none());
        play(&mut pace, -1.2, 1.0 / 60.0, 1, 60, &mut clock);
        assert!(pace.walks().is_none(), "back");
        let mut pace = Pace::default();
        clock = 0.0;
        play(&mut pace, 1.5, 1.0 / 60.0, 1, 60, &mut clock);
        pace.at(&at(800.0), Some(clock + 0.02), 1.0 / 60.0);
        assert!((pace.walks().unwrap().0 - 1.5).abs() < 0.05, "a jump changes no gait");
        // Without the scene's clock the title's time counts.
        let mut pace = Pace::default();
        for i in 0..60 {
            pace.at(&at(i as f32 * 0.05), None, 1.0 / 60.0);
        }
        assert!((pace.walks().unwrap().0 - 3.0).abs() < 0.05);
    }

    #[test]
    fn usual_ratios_rise_with_the_speed() {
        let mut last = 0.0;
        for i in 1..90 {
            let now = usual_ratio(i as f32 * 0.1);
            assert!(now >= last && now <= 3.0);
            last = now;
        }
    }

    #[test]
    fn a_foot_that_stands_is_told_from_one_that_slides() {
        let joint = |y: f32, z: f32| BoneQts { trans: [0.0, y, z], ..Default::default() };
        for (slides, stands) in [(true, false), (false, true)] {
            let mut feet = Feet::default();
            for i in 0..20 {
                let y = i as f32 * 0.02;
                // The foot goes back under the body as fast as that goes on.
                let foot = if stands { joint(0.3 - y, 0.02) } else { joint(0.0, 0.02) };
                feet.see(vec![joint(0.0, 0.9), foot], at(y), 1.0 / 60.0);
            }
            let per = feet.slides / feet.ticks as f32;
            assert_eq!(per > 1.0, slides, "{per}");
        }
    }
}
