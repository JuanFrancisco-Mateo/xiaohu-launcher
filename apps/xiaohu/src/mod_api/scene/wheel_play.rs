//! The wheels of recorded vehicles turn and steer.
//!
//! A vehicle of a scene is held still and carried from sample to sample, so the title's physics
//! never turns its wheels. The title poses the joints of a wheel out of the wheel itself, in one
//! place (`[C]` = read in the code of retail 1.0.2.1):
//! - `[C]` `0x4e2a0d0(wheels)`, from the job over all vehicles (`0x3d8d390`, `0x3d8d720`): the
//!   vehicle is `[wheels + 8] & !15`, its wheels are `[wheels + 0x98][0..[wheels + 0x94]]`.
//! - `[C]` for each wheel `0x4e2a3f0` -> `0x4e2aff0(wheel, matrix, joint)`: `[wheel + 0x1280]` is
//!   how far it has turned (radians), `[wheel + 0x12bc]` how far it is steered (radians, to the
//!   left), for every joint of the wheel by its part in it. It reads nothing of the physics but
//!   the spring.
//! - `[C]` who writes the first: `0x51355d0`, `0x518d681`, `0x5190c90`: `angle -= rate * step`, the
//!   rate being `[[wheel + 0x1188] + 0x14]` (radians a second, forward positive), kept within one
//!   turn; `[wheel + 0x1290]` is the radius (`0x513558a`: speed of the tread = radius * rate).
//! - `[C]` who writes the second: `0x5136380`: `[wheel + 0x12bc] = steering * [wheel + 0x1300]` for a
//!   wheel that can be steered (`[wheel + 0x1198] & 8`).
//!
//! So both numbers are put into the wheels of our vehicles right before the title reads them there.
//! How far a wheel has turned comes out of the recording where the mod hands it over
//! (`PUPPET_POSE_WHEELS`), otherwise out of the way the vehicle went; steering likewise.
//!
//! The spring is of the physics, too: `[C]` (`0x4e2b553`, `0x5211ac0`, `0x2c3c0a`) the wheel stands
//! `[spring + 0x64] - [spring + 0x3c]` metres above where the model has it, the first being how far
//! it is pressed in, the second how far it can hang down. A car held in the air since it was made may
//! have it at 0: its wheels hang, and stand in the road. Those are put where the model has them.
//!
//! `XIAOHU_EDITOR_WHEELS=0`: nothing of this, the wheels stand. `2`: should the title's job pass one
//! of our vehicles over (it leaves out those of a list of its own, `[C]` `0x3d8d0c0`), its wheels
//! are posed at the script tick by `0x3d6cc60`, as the title does it for a vehicle it wakes.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use xiaohu_core::mod_api::SceneTransform;

use super::{anims, appearance, natives, pose};

pub const POSE_WHEELS_RVA: usize = 0x04E2_A0D0;
/// Seven pushes and `mov eax, 0x1fa0` (the size for the stack probe right behind it).
pub const POSE_WHEELS_PROLOGUE: [u8; 15] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0xB8, 0xA0, 0x1F, 0x00, 0x00,
];
/// The two reads of `0x4e2aff0` this is written for: `vbroadcastss xmm14, [r14 + 0x1280]` and
/// `vmulss xmm0, xmm0, [r14 + 0x12bc]`.
const READS_TURN: (usize, [u8; 9]) =
    (0x04E2_B2E5, [0xC4, 0x42, 0x79, 0x18, 0xB6, 0x80, 0x12, 0x00, 0x00]);
const READS_STEER: (usize, [u8; 9]) =
    (0x04E2_B1C7, [0xC4, 0xC1, 0x7A, 0x59, 0x86, 0xBC, 0x12, 0x00, 0x00]);

const COMP_ENTITY_OFF: usize = 0x08;
const COMP_COUNT_OFF: usize = 0x94;
const COMP_WHEELS_OFF: usize = 0x98;
const WHEEL_FLAGS_OFF: usize = 0x1198;
const WHEEL_STEERS: u32 = 8;
pub const WHEEL_TURN_OFF: usize = 0x1280;
const WHEEL_RADIUS_OFF: usize = 0x1290;
pub const WHEEL_STEER_OFF: usize = 0x12BC;
const WHEEL_STEER_SHARE_OFF: usize = 0x1300;
const WHEEL_SPRING_OFF: usize = 0x1180;
const SPRING_PRESSED_OFF: usize = 0x64;
const SPRING_HANGS_OFF: usize = 0x3C;
/// A wheel lower than this under its place in the model hangs.
const HANGING_M: f32 = 0.03;

pub const WHEELS: usize = 16;
const VEHICLES: usize = super::puppets::MAX_PUPPETS_PER_LEASE;

/// Farther than this in one go is a jump in the clip, not a drive.
const JUMP_M: f32 = 15.0;
/// From the middle of a vehicle to its front axle.
const FRONT_AXLE_M: f32 = 1.35;
/// The steering is worked out anew every so many metres, and follows within this many.
const STEER_EVERY_M: f32 = 0.2;
const STEER_FOLLOWS_M: f32 = 0.6;
const STEER_MOST: f32 = 0.65;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Off,
    On,
    /// And by our own call where the title passes a vehicle over.
    Pushed,
}

static MODE: LazyLock<Mode> = LazyLock::new(|| {
    match std::env::var("XIAOHU_EDITOR_WHEELS").as_deref().map(str::trim) {
        Ok("0" | "off" | "OFF" | "false" | "FALSE") => Mode::Off,
        Ok("2") => Mode::Pushed,
        _ => Mode::On,
    }
});
static INSTALLED: AtomicBool = AtomicBool::new(false);
static ORIG: AtomicUsize = AtomicUsize::new(0);

/// In place, so vehicles are worth following.
pub fn is_active() -> bool {
    INSTALLED.load(Ordering::Acquire)
}

/// Within plus and minus half a turn, as the title keeps it.
fn within_a_turn(angle: f64) -> f32 {
    use std::f64::consts::{PI, TAU};
    ((angle + PI).rem_euclid(TAU) - PI) as f32
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// How the wheels of one vehicle stand, carried on from sample to sample.
#[derive(Clone, Copy, Debug, Default)]
pub struct Motion {
    last: Option<SceneTransform>,
    /// Metres forward, less those backward.
    went_m: f64,
    /// To the left, radians.
    steer: f32,
    /// Since the steering was last worked out: metres forward, and metres the front axle went to
    /// the left.
    part: [f32; 2],
    moved: bool,
    /// It went on in this tick.
    rolls: bool,
    recorded: Option<Recorded>,
    /// Metres the vehicle went while the recording said its wheels stand.
    unturned_m: f32,
}

/// Brakes hold no wheel for so long: the recording did not know this vehicle's wheels.
const NEVER_HELD_M: f32 = 40.0;

/// What the recording says of the wheels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Recorded {
    steer: f32,
    /// How far each has turned so far (radians, forward positive), and whether that is known.
    turned: [f64; 4],
    turns_known: bool,
    /// Farther than this many radians has one of them turned since the vehicle was last put.
    since: f32,
}

/// `PUPPET_POSE_WHEELS`: the lowest 16 bits are the steering of the front wheels (signed, 1/10000
/// radian, to the left), then 12 bits for each of the first four wheels, how fast it turns (signed,
/// 1/10 radian a second, forward positive).
pub fn unpack(bits: u64) -> (f32, [f32; 4]) {
    let steer = f32::from(bits as u16 as i16) * 1e-4;
    let rates = std::array::from_fn(|i| {
        let twelve = ((bits >> (16 + 12 * i)) & 0xFFF) as u16;
        // The sign is the twelfth bit.
        f32::from((twelve << 4) as i16 >> 4) * 0.1
    });
    (steer, rates)
}

impl Motion {
    /// The mod stages a frame and says how the wheels were. `seconds`: how far the scene's time
    /// went since the frame before; `None`: not said, or not how fast the wheels turned.
    pub fn tell(&mut self, bits: u64, seconds: Option<f32>) {
        let (steer, rates) = unpack(bits);
        let mut now = self.recorded.unwrap_or_default();
        now.steer = steer.clamp(-1.2, 1.2);
        now.turns_known = seconds.is_some();
        let mut most = 0.0f32;
        for (turned, rate) in now.turned.iter_mut().zip(rates) {
            let by = rate * seconds.unwrap_or(0.0);
            *turned += f64::from(by);
            most = most.max(by.abs());
        }
        now.since += most;
        self.recorded = Some(now);
    }

    /// The recording says nothing of the wheels any more.
    pub fn tell_nothing(&mut self) {
        self.recorded = None;
    }

    /// The vehicle is put at `to` now.
    pub fn went_to(&mut self, to: &SceneTransform) {
        self.rolls = false;
        let turned = self.recorded.as_mut().map(|r| std::mem::take(&mut r.since));
        let Some(from) = self.last.replace(*to) else {
            return;
        };
        let by: [f32; 3] = std::array::from_fn(|k| to.pos[k] - from.pos[k]);
        if by == [0.0; 3] && from.axes == to.axes {
            return;
        }
        let [_, ahead_was, up] = from.axes;
        let ahead_now = to.axes[1];
        // A car that is somewhere else, or turned round, did not drive there.
        if dot(by, by) > JUMP_M * JUMP_M || dot(ahead_was, ahead_now) < 0.5 {
            self.part = [0.0; 2];
            return;
        }
        let ahead: [f32; 3] = std::array::from_fn(|k| 0.5 * (ahead_was[k] + ahead_now[k]));
        let long = dot(ahead, ahead).sqrt().max(1e-3);
        let forward = dot(by, ahead) / long;
        self.went_m += f64::from(forward);
        self.rolls = forward.abs() > 1e-3;
        self.moved |= self.rolls;
        // (No wheel has less than 0.15 m.)
        if turned.is_some_and(|turned| turned * 0.15 < 0.1 * forward.abs()) {
            self.unturned_m += forward.abs();
        } else {
            self.unturned_m = 0.0;
        }

        // The front wheels point where the front axle goes: that holds in a bend and in a slide.
        let across = [
            ahead_was[1] * ahead_now[2] - ahead_was[2] * ahead_now[1],
            ahead_was[2] * ahead_now[0] - ahead_was[0] * ahead_now[2],
            ahead_was[0] * ahead_now[1] - ahead_was[1] * ahead_now[0],
        ];
        let turn_left = dot(across, up).atan2(dot(ahead_was, ahead_now));
        let to_the_left = -0.5 * (dot(by, from.axes[0]) + dot(by, to.axes[0]));
        self.part[0] += forward;
        self.part[1] += to_the_left + turn_left * FRONT_AXLE_M;
        let part_m = self.part[0].abs();
        if part_m >= STEER_EVERY_M {
            let wants = (self.part[1] / self.part[0]).atan().clamp(-STEER_MOST, STEER_MOST);
            self.steer += (wants - self.steer) * (1.0 - (-part_m / STEER_FOLLOWS_M).exp());
            self.part = [0.0; 2];
        }
    }

    /// Whether the wheels stand otherwise than the title left them.
    fn is_known(&self) -> bool {
        self.moved || self.recorded.is_some()
    }

    fn steer(&self) -> f32 {
        self.recorded.map_or(self.steer, |r| r.steer)
    }

    /// What belongs into `[wheel + 0x1280]` of wheel `i`.
    fn turn(&self, i: usize, radius: f32) -> f32 {
        let forward = match self.recorded {
            Some(r) if r.turns_known && i < r.turned.len() && self.unturned_m < NEVER_HELD_M => {
                r.turned[i]
            }
            _ => self.went_m / f64::from(radius),
        };
        within_a_turn(-forward)
    }
}

/// One vehicle as the title's workers find it. `ent` 0: nobody.
struct Slot {
    ent: AtomicUsize,
    /// How often the title has posed these wheels, and how often it had at the last tick.
    posed: AtomicU32,
    posed_before: AtomicU32,
    count: AtomicU32,
    turn: [AtomicU32; WHEELS],
    steer: [AtomicU32; WHEELS],
}

static SLOTS: [Slot; VEHICLES] = [const {
    Slot {
        ent: AtomicUsize::new(0),
        posed: AtomicU32::new(0),
        posed_before: AtomicU32::new(0),
        count: AtomicU32::new(0),
        turn: [const { AtomicU32::new(0) }; WHEELS],
        steer: [const { AtomicU32::new(0) }; WHEELS],
    }
}; VEHICLES];
/// The first so many slots may be taken.
static TAKEN: AtomicUsize = AtomicUsize::new(0);
static POSED_ALL: AtomicU64 = AtomicU64::new(0);
static PASSED_OVER_ALL: AtomicU64 = AtomicU64::new(0);
/// The same of vehicles that went on since the last tick: those are the ones that show it.
static ROLLING_ALL: AtomicU64 = AtomicU64::new(0);
static ROLLING_PASSED_OVER: AtomicU64 = AtomicU64::new(0);
static STEPS_ALL: AtomicU64 = AtomicU64::new(0);
static HUNG_ALL: AtomicU64 = AtomicU64::new(0);

/// `(wheels, vehicle)`: all its wheels are posed now and the skeleton follows (`[C]`; the title:
/// `0x3d6cd30` -> `0x3d6cc60`).
const POSE_NOW_RVA: usize = 0x03D6_CC60;
const POSE_NOW_CODE: [u8; 16] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0xB8, 0xA8, 0x1F, 0x00, 0x00, 0xE8, 0xD1, 0xA4, 0x8D, 0x01, 0x48,
];

/// # Safety
/// Script thread; `comp` is the wheel component of the vehicle `ent` of now.
unsafe fn pose_now(base: usize, comp: usize, ent: usize) -> bool {
    let there = (base + POSE_NOW_RVA) as *const [u8; 16];
    if !anims::is_available() || unsafe { there.read_unaligned() } != POSE_NOW_CODE {
        return false;
    }
    let _title = unsafe { anims::LiveTitle::new(base) };
    let pose: unsafe extern "system" fn(usize, usize) =
        unsafe { std::mem::transmute(base + POSE_NOW_RVA) };
    unsafe { put_into(comp) };
    pose::with_joints_of_the_title(|| unsafe { pose(comp, ent) });
    true
}

unsafe fn read_f32(at: usize) -> f32 {
    f32::from_bits(unsafe { natives::read_u32(at) })
}

/// The wheels in the component at `comp`: which one, and its address.
///
/// # Safety
/// `comp` is the wheel component of a vehicle of now.
unsafe fn wheels_of(comp: usize) -> impl Iterator<Item = (usize, usize)> {
    let count = unsafe { natives::read_u32(comp + COMP_COUNT_OFF) } as usize;
    let list = unsafe { natives::read_u64(comp + COMP_WHEELS_OFF) } as usize;
    let count = if count <= WHEELS && natives::plausible_ptr(list) { count } else { 0 };
    (0..count).filter_map(move |i| {
        let wheel = unsafe { natives::read_u64(list + i * 8) } as usize;
        natives::plausible_ptr(wheel).then_some((i, wheel))
    })
}

/// The numbers of the vehicle in place `at` of the scene's list are set for the next picture.
///
/// # Safety
/// Script thread; `ent` is the vehicle of now in the retail image at `base`.
pub unsafe fn publish(base: usize, at: usize, ent: usize, motion: &Motion) {
    if !is_active() || at >= VEHICLES {
        return;
    }
    let slot = &SLOTS[at];
    let has_wheels = motion.is_known()
        && natives::plausible_ptr(ent)
        && unsafe { natives::read_u8(ent + 0xFA) } <= 8;
    let comp = if has_wheels {
        unsafe { appearance::lookup_veh_component(base, ent, appearance::VEH_COL_WHEELS, 0x1A0) }
    } else {
        None
    };
    // (Its own first number has to name this vehicle, as `0x4e2a0d0` reads it.)
    let named = |comp: &usize| {
        (unsafe { natives::read_u64(*comp + COMP_ENTITY_OFF) }) as usize & !15 == ent
    };
    let Some(comp) = comp.filter(named) else {
        slot.ent.store(0, Ordering::Release);
        return;
    };
    let mut count = 0;
    let mut first = None;
    for (i, wheel) in unsafe { wheels_of(comp) } {
        let radius = unsafe { read_f32(wheel + WHEEL_RADIUS_OFF) };
        let radius = if (0.05..5.0).contains(&radius) { radius } else { 0.35 };
        let share = if unsafe { natives::read_u32(wheel + WHEEL_FLAGS_OFF) } & WHEEL_STEERS == 0 {
            0.0
        } else {
            let share = unsafe { read_f32(wheel + WHEEL_STEER_SHARE_OFF) };
            if share.is_finite() { share.clamp(-1.0, 1.0) } else { 0.0 }
        };
        let turn = motion.turn(i, radius);
        let steer = motion.steer() * share;
        slot.turn[i].store(turn.to_bits(), Ordering::Relaxed);
        slot.steer[i].store(steer.to_bits(), Ordering::Relaxed);
        count = i + 1;
        first = first.or(Some((radius, share, turn, steer)));
    }
    let posed = slot.posed.load(Ordering::Relaxed);
    let passed_over = slot.posed_before.swap(posed, Ordering::Relaxed) == posed;
    let new_here = slot.ent.load(Ordering::Acquire) != ent;
    slot.count.store(count as u32, Ordering::Release);
    slot.ent.store(if count == 0 { 0 } else { ent }, Ordering::Release);
    TAKEN.fetch_max(at + 1, Ordering::AcqRel);
    if motion.rolls && !new_here && count != 0 {
        let rolling = ROLLING_ALL.fetch_add(1, Ordering::Relaxed) + 1;
        let passed = ROLLING_PASSED_OVER.fetch_add(u64::from(passed_over), Ordering::Relaxed)
            + u64::from(passed_over);
        if matches!(rolling, 60 | 1_000 | 10_000)
            && let Some((radius, _, turn, steer)) = first
        {
            tracing::info!(
                rolling,
                passed_over = passed,
                went_m = motion.went_m,
                radius,
                turn,
                steer,
                recorded = motion.recorded.is_some(),
                "scene-wheels: vehicles that roll, and how often the title did not pose their wheels"
            );
        }
    }
    if passed_over && !new_here && count != 0 {
        let times = PASSED_OVER_ALL.fetch_add(1, Ordering::Relaxed);
        if *MODE == Mode::Pushed && unsafe { pose_now(base, comp, ent) } && times == 0 {
            tracing::info!("scene-wheels: posed at the script tick");
        }
    }

    let steps = STEPS_ALL.fetch_add(1, Ordering::Relaxed);
    // Once in a while, so a log shows whether they go on turning.
    if matches!(steps, 0 | 200 | 2_000 | 20_000)
        && let Some((radius, share, turn, steer)) = first
    {
        tracing::info!(
            wheels = count,
            radius,
            share,
            turn,
            steer,
            went_m = motion.went_m,
            recorded = motion.recorded.is_some(),
            posed = POSED_ALL.load(Ordering::Relaxed),
            passed_over = PASSED_OVER_ALL.load(Ordering::Relaxed),
            hung = HUNG_ALL.load(Ordering::Relaxed),
            "scene-wheels: the wheels of a recorded vehicle"
        );
    }
    if steps == 2_000 && POSED_ALL.load(Ordering::Relaxed) == 0 {
        tracing::warn!("scene-wheels: the title has not posed the wheels of any recorded vehicle");
    }
}

/// Only the vehicles in these places of the scene's list are still there.
pub fn keep(there: impl Fn(usize) -> bool) {
    let taken = TAKEN.load(Ordering::Acquire);
    for (at, slot) in SLOTS.iter().enumerate().take(taken) {
        if !there(at) {
            slot.ent.store(0, Ordering::Release);
        }
    }
}

/// The scene is over, or its vehicles go.
pub fn clear_all() {
    keep(|_| false);
    TAKEN.store(0, Ordering::Release);
}

/// How far wheel `wheel` stands above its place in the model, and where the number for it is.
///
/// # Safety
/// `wheel` is a wheel of a vehicle of now.
pub unsafe fn spring(wheel: usize) -> Option<(f32, usize)> {
    let spring = unsafe { natives::read_u64(wheel + WHEEL_SPRING_OFF) } as usize;
    if !natives::plausible_ptr(spring) {
        return None;
    }
    let above =
        unsafe { read_f32(spring + SPRING_PRESSED_OFF) - read_f32(spring + SPRING_HANGS_OFF) };
    (above.abs() < 2.0).then_some((above, spring))
}

/// Puts the numbers into the wheels of `comp` if it is a vehicle of ours.
///
/// # Safety
/// `comp` is what the title gives `0x4e2a0d0`.
unsafe fn put_into(comp: usize) -> Option<&'static Slot> {
    let taken = TAKEN.load(Ordering::Acquire);
    if taken == 0 || !natives::plausible_ptr(comp) {
        return None;
    }
    let ent = unsafe { natives::read_u64(comp + COMP_ENTITY_OFF) } as usize & !15;
    let slot = SLOTS[..taken.min(VEHICLES)]
        .iter()
        .find(|s| ent != 0 && s.ent.load(Ordering::Acquire) == ent)?;
    let count = slot.count.load(Ordering::Acquire) as usize;
    for (i, wheel) in unsafe { wheels_of(comp) } {
        if i >= count {
            break;
        }
        unsafe {
            *((wheel + WHEEL_TURN_OFF) as *mut u32) = slot.turn[i].load(Ordering::Relaxed);
            *((wheel + WHEEL_STEER_OFF) as *mut u32) = slot.steer[i].load(Ordering::Relaxed);
        }
        if let Some((above, spring)) = unsafe { spring(wheel) }
            && above < -HANGING_M
        {
            unsafe {
                *((spring + SPRING_PRESSED_OFF) as *mut f32) = read_f32(spring + SPRING_HANGS_OFF);
            }
            if HUNG_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
                tracing::info!(above, "scene-wheels: a wheel hung down and is put up");
            }
        }
    }
    Some(slot)
}

unsafe extern "system" fn pose_wheels_detour(comp: usize) {
    let orig: unsafe extern "system" fn(usize) =
        unsafe { std::mem::transmute(ORIG.load(Ordering::Acquire)) };
    let Some(slot) = (unsafe { put_into(comp) }) else {
        unsafe { orig(comp) };
        return;
    };
    slot.posed.fetch_add(1, Ordering::Relaxed);
    // A recorded pose of the whole vehicle holds the wheels as they were at one sample, and only
    // while it was near: what the title makes here goes on top of it.
    pose::with_joints_of_the_title(|| unsafe { orig(comp) });
    if POSED_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::info!("scene-wheels: the title poses the wheels of a recorded vehicle");
    }
}

/// # Safety
/// `base` is the mapped verified retail 1.0.2.1 title image and no title thread is running yet.
pub unsafe fn install(base: usize, size: usize) -> bool {
    if *MODE == Mode::Off {
        return false;
    }
    let reads_as_known = |(at, code): (usize, [u8; 9])| {
        size > at + code.len()
            && unsafe { ((base + at) as *const [u8; 9]).read_unaligned() } == code
    };
    if !reads_as_known(READS_TURN) || !reads_as_known(READS_STEER) {
        tracing::warn!("scene-wheels: the title's code is another; the wheels of recorded vehicles stand");
        return false;
    }
    let done = unsafe {
        xiaohu_loader::detour(
            base + POSE_WHEELS_RVA,
            &POSE_WHEELS_PROLOGUE,
            &[],
            pose_wheels_detour as *const () as usize,
            &ORIG,
        )
    };
    match done {
        Ok(()) => {
            INSTALLED.store(true, Ordering::Release);
            tracing::info!("scene-wheels: installed (0x4e2a0d0)");
            true
        }
        Err(err) => {
            tracing::warn!("scene-wheels: 0x4e2a0d0 detour unavailable: {err}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At `pos`, turned `yaw` to the left.
    fn at(pos: [f32; 2], yaw: f32) -> SceneTransform {
        let (s, c) = yaw.sin_cos();
        SceneTransform {
            axes: [[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0]],
            pos: [pos[0], pos[1], 0.0],
        }
    }

    #[test]
    fn wheels_turn_with_the_way_and_back() {
        let mut m = Motion::default();
        m.went_to(&at([0.0, 0.0], 0.0));
        assert!(!m.is_known(), "a car that never moved is left as the title made it");
        for i in 1..=100 {
            m.went_to(&at([0.0, i as f32 * 0.1], 0.0));
        }
        assert!((m.went_m - 10.0).abs() < 1e-3);
        // The title takes from the angle when a car drives forward.
        let turn = m.turn(0, 0.5);
        assert!((turn - within_a_turn(-20.0)).abs() < 1e-2, "{turn}");
        assert!(m.steer().abs() < 1e-3);
        for i in (0..100).rev() {
            m.went_to(&at([0.0, i as f32 * 0.1], 0.0));
        }
        assert!(m.turn(0, 0.5).abs() < 1e-2);
        // A jump in the clip is no drive.
        m.went_to(&at([500.0, 0.0], 0.0));
        assert!(m.went_m.abs() < 1e-3);
    }

    #[test]
    fn a_bend_steers_the_front_wheels_to_its_side() {
        for (side, back) in [(1.0f32, 1.0f32), (-1.0, 1.0), (1.0, -1.0)] {
            // A circle of 10 m, the middle of the car on it, its rear axle not slipping.
            let mut m = Motion::default();
            let slip = (FRONT_AXLE_M / 10.0f32).asin();
            for i in 0..200 {
                let a = i as f32 * 0.02 * back;
                let pos = [side * 10.0 * (a.cos() - 1.0), 10.0 * a.sin()];
                m.went_to(&at(pos, side * (a - slip)));
            }
            let due = (2.0 * FRONT_AXLE_M / 10.0).atan();
            assert!((m.steer() - side * due).abs() < 0.03, "side {side} back {back}: {}", m.steer());
        }
    }

    #[test]
    fn what_the_recording_says_goes_first() {
        // -0.25 radian; 30, -1.5, 0 and 204.7 radians a second.
        let rate = |r: f32| ((r * 10.0).round() as i16 as u16 & 0xFFF) as u64;
        let bits = u64::from(-2500i16 as u16)
            | rate(30.0) << 16
            | rate(-1.5) << 28
            | rate(0.0) << 40
            | rate(204.7) << 52;
        let (steer, rates) = unpack(bits);
        assert!((steer + 0.25).abs() < 1e-5);
        for (got, want) in rates.into_iter().zip([30.0, -1.5, 0.0, 204.7]) {
            assert!((got - want).abs() < 1e-3, "{got} {want}");
        }
        // Wheels that spin while the car stands.
        let mut m = Motion::default();
        m.went_to(&at([0.0, 0.0], 0.0));
        for _ in 0..10 {
            m.tell(bits, Some(0.01));
            m.went_to(&at([0.0, 0.0], 0.0));
        }
        assert!(m.is_known());
        assert!((m.turn(0, 0.3) - within_a_turn(-3.0)).abs() < 1e-3);
        assert!((m.turn(1, 0.3) - 0.15).abs() < 1e-3);
        assert!((m.steer() + 0.25).abs() < 1e-5);
        // Without the time that went by, the way counts.
        m.tell(bits, None);
        m.went_to(&at([0.0, 0.3], 0.0));
        assert!((m.turn(0, 0.3) + 1.0).abs() < 1e-3);
        m.tell_nothing();
        assert!(m.steer().abs() < 1e-3);
        // A recording that never saw the wheels turn is not believed for long.
        for i in 0..400 {
            m.tell(0, Some(0.016));
            m.went_to(&at([0.0, 0.3 + i as f32 * 0.2], 0.0));
            if i == 50 {
                assert_eq!(m.turn(0, 0.3), within_a_turn(-m.recorded.unwrap().turned[0]));
            }
        }
        assert_eq!(m.turn(0, 0.3), within_a_turn(-m.went_m / f64::from(0.3f32)));
    }

    #[test]
    fn the_numbers_reach_the_wheels_of_our_vehicle_only() {
        let mut wheels = vec![vec![0u64; 0x1400 / 8]; 4];
        // The spring of the first is let out, that of the second pressed in a little.
        let mut springs = vec![vec![0u64; 0x80 / 8]; 2];
        for (i, pressed) in [0.0f32, 0.1].into_iter().enumerate() {
            let at = springs[i].as_mut_ptr() as usize;
            unsafe {
                *((at + SPRING_PRESSED_OFF) as *mut f32) = pressed;
                *((at + SPRING_HANGS_OFF) as *mut f32) = 0.08;
            }
            wheels[i][WHEEL_SPRING_OFF / 8] = at as u64;
        }
        let list: Vec<u64> = wheels.iter_mut().map(|w| w.as_mut_ptr() as u64).collect();
        let mut comp = vec![0u64; 0x200 / 8];
        let ent = 0x1234_5670u64;
        comp[1] = ent | 1;
        comp[COMP_WHEELS_OFF / 8] = list.as_ptr() as u64;
        let comp_at = comp.as_mut_ptr() as usize;
        unsafe { *((comp_at + COMP_COUNT_OFF) as *mut u32) = 4 };
        assert!(unsafe { put_into(comp_at) }.is_none());
        let slot = &SLOTS[3];
        for i in 0..4 {
            slot.turn[i].store((i as f32).to_bits(), Ordering::Relaxed);
            slot.steer[i].store(0.5f32.to_bits(), Ordering::Relaxed);
        }
        slot.count.store(4, Ordering::Release);
        slot.ent.store(ent as usize, Ordering::Release);
        TAKEN.store(4, Ordering::Release);
        assert!(unsafe { put_into(comp_at) }.is_some());
        for (i, w) in list.iter().enumerate() {
            assert_eq!(unsafe { read_f32(*w as usize + WHEEL_TURN_OFF) }, i as f32);
            assert_eq!(unsafe { read_f32(*w as usize + WHEEL_STEER_OFF) }, 0.5);
        }
        assert_eq!(unsafe { spring(list[0] as usize) }.unwrap().0, 0.0);
        assert!((unsafe { spring(list[1] as usize) }.unwrap().0 - 0.02).abs() < 1e-6);
        assert!(unsafe { spring(list[2] as usize) }.is_none());
        clear_all();
        assert!(unsafe { put_into(comp_at) }.is_none());
    }
}
