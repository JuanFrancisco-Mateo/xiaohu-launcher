//! Scaled crowd, unoccupied/parked vehicle, prop, wheel-motion, and capture-cost
//! helpers for the host scene runtime (retail build 1.0.2.1).
//!
//! Retail title evidence (`[C]` verified in disassembly):
//! - `CVehicle` wheel component: vehicle component col `0x32` (`0x515d910`),
//!   `[wheel_comp + 0x94]` (`u32` count `<= 10`), `[wheel_comp + 0x98]` (`CWheel**`).
//! - Per-`CWheel` state:
//!   - `[wheel + 0x1210]`: `vec4` wheel world-space right axis (`0x24e9bf8`)
//!   - `[wheel + 0x1220]`: `vec4` wheel world-space forward axis (`0x24e9bca`, `0x518db0a`)
//!   - `[[wheel + 0x1188] + 0x14]`: `f32` how fast it turns, rad/s, forward positive, while the
//!     engine or the brakes have it or it is in the air; otherwise the title takes the speed over
//!     the ground (`0x518da30`). (`0x12f4` and `0x12fc` are the wobble of a loose wheel,
//!     `0x4e2b8c0`, `0x555fcb0`.)
//! - `CObject` pool: global pointer at `base + 0x0abb_e2e8`, stride `0x110`,
//!   `active_mask = 0x1ffff` (`0x5ad8ef8..0x5ad8f2c`), entity transform at `[+0x40..+0x7f]`.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use xiaohu_core::mod_api::{
    ACTOR_PROP, ENTITY_FLAG_IS_PUPPET, EntitySample, SceneTransform, VEHICLE_WHEEL_MAX, VehicleWheelState,
    WHEEL_FLAG_HAS_STEER, WHEEL_FLAG_SPIN_IS_RATE, WHEEL_RATE_SCALE,
};

use super::{appearance, natives, snapshot};

/// Per-`CWheel` field offsets verified in retail 1.0.2.1 disassembly (`[C]`).
const WHEEL_COUNT_OFF: usize = 0x0094;
const WHEEL_ARRAY_OFF: usize = 0x0098;
const WHEEL_WORLD_FWD_OFF: usize = 0x1220;
const WHEEL_ON_GROUND_OFF: usize = 0x00A0;
const WHEEL_SLIP_OFF: usize = 0x0B64;
const WHEEL_ROLL_OFF: usize = 0x1188;
const WHEEL_FLAGS_OFF: usize = 0x1198;
const WHEEL_DRIVEN: u32 = 0x10;
const WHEEL_RADIUS_OFF: usize = 0x1290;
const ROLL_HELD_OFF: usize = 0x08;
const ROLL_RATE_OFF: usize = 0x14;
const ROLL_SPEED_OFF: usize = 0x50;
/// No wheel turns faster (0.2 m and 700 km/h: 970; what is beyond this is no reading).
const WHEEL_RATE_MOST: f32 = 400.0;
const MAX_TITLE_WHEELS: usize = 16;

/// Default nearby prop capture radius (metres around player/camera focus) and cap.
pub const PROP_CAPTURE_RADIUS_M: f32 = 60.0;
pub const MAX_PROPS_PER_SNAPSHOT: usize = 64;

/// Squared 3D Euclidean distance between two world positions.
#[inline]
pub fn dist_sq_3(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

/// Computes signed wheel steer angle in radians from a wheel's world forward axis
/// (`[wheel + 0x1220]`) projected onto the vehicle's right/forward basis (`axes[0]`, `axes[1]`).
/// Positive = steered left (`-right`), negative = steered right (`+right`), 0 = straight.
pub fn compute_wheel_steer_rad(
    wheel_fwd: [f32; 3],
    veh_right: [f32; 3],
    veh_fwd: [f32; 3],
) -> Option<f32> {
    if !wheel_fwd.iter().all(|v| v.is_finite())
        || !veh_right.iter().all(|v| v.is_finite())
        || !veh_fwd.iter().all(|v| v.is_finite())
    {
        return None;
    }
    let dot_r =
        wheel_fwd[0] * veh_right[0] + wheel_fwd[1] * veh_right[1] + wheel_fwd[2] * veh_right[2];
    let dot_f = wheel_fwd[0] * veh_fwd[0] + wheel_fwd[1] * veh_fwd[1] + wheel_fwd[2] * veh_fwd[2];
    let planar_sq = dot_r * dot_r + dot_f * dot_f;
    if !planar_sq.is_finite() || planar_sq < 1e-6 {
        return None;
    }
    let angle = (-dot_r).atan2(dot_f);
    angle.is_finite().then_some(angle)
}

/// Tells the log once how the wheels of living cars stand to their models, for `wheel_play`.
fn note_spring(wheel: usize) {
    const MANY: u32 = 4_000;
    static SEEN: AtomicU32 = AtomicU32::new(0);
    static SUM_UM: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    if SEEN.load(Ordering::Relaxed) >= MANY
        || unsafe { natives::read_u32(wheel + WHEEL_ON_GROUND_OFF) } == 0
    {
        return;
    }
    let Some((above, _)) = (unsafe { super::wheel_play::spring(wheel) }) else {
        return;
    };
    SUM_UM.fetch_add((above * 1e6) as i64, Ordering::Relaxed);
    let seen = SEEN.fetch_add(1, Ordering::Relaxed) + 1;
    if matches!(seen, 400 | MANY) {
        let mean_mm = SUM_UM.load(Ordering::Relaxed) as f32 / 1e3 / seen as f32;
        tracing::info!(seen, mean_mm, "scene-wheels: so far above their models' stand the wheels of living cars");
    }
}

/// A wheel's rate as `spin_rad` holds it with `WHEEL_FLAG_SPIN_IS_RATE`, in steps of 1/10 radian a
/// second, so a standing car stays the same from sample to sample.
pub fn pack_wheel_rate(rate: f32) -> f32 {
    let rate = (rate.clamp(-WHEEL_RATE_MOST, WHEEL_RATE_MOST) * 10.0).round() / 10.0;
    std::f32::consts::PI + rate * WHEEL_RATE_SCALE
}

/// How fast the wheel turns (rad/s, forward positive), worked out as the title does (`[C]`
/// `0x518da30`), but for the speed of what it stands on.
///
/// # Safety
/// `wheel` is a `CWheel` of a vehicle of now.
unsafe fn wheel_rate(wheel: usize) -> Option<f32> {
    let number = |at: usize| f32::from_bits(unsafe { natives::read_u32(at) });
    let roll = unsafe { natives::read_u64(wheel + WHEEL_ROLL_OFF) } as usize;
    if !natives::plausible_ptr(roll) {
        return None;
    }
    let held = unsafe { natives::read_u32(wheel + WHEEL_FLAGS_OFF) } & WHEEL_DRIVEN != 0
        && number(roll + ROLL_HELD_OFF) > 0.0;
    let in_the_air = unsafe { natives::read_u32(wheel + WHEEL_ON_GROUND_OFF) } == 0;
    let own = number(roll + ROLL_RATE_OFF);
    let rate = if held || in_the_air {
        own
    } else {
        let radius = number(wheel + WHEEL_RADIUS_OFF);
        let speed: f32 = (0..3)
            .map(|k| number(roll + ROLL_SPEED_OFF + k * 4) * number(wheel + WHEEL_WORLD_FWD_OFF + k * 4))
            .sum();
        let grips = 1.0 - number(wheel + WHEEL_SLIP_OFF).abs().min(1.0);
        let over_ground = speed * grips / radius;
        if radius > 0.05 && over_ground.is_finite() { over_ground } else { own }
    };
    (rate.abs() <= WHEEL_RATE_MOST).then_some(rate)
}

/// Deterministically selects up to `max_count` entries sorted by ascending `(dist_sq, key)`.
pub fn select_nearest_indices<T: Copy>(
    candidates: &mut [(f32, u32, T)],
    max_count: usize,
) -> &[(f32, u32, T)] {
    candidates.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let take = candidates.len().min(max_count);
    &candidates[..take]
}

/// Strictly read-only capture of per-vehicle wheel steer & spin angles (`CWheel`, col `0x32`).
pub unsafe fn capture_vehicle_wheels(
    base: usize,
    veh_ent: usize,
    veh_axes: &[[f32; 3]; 3],
) -> VehicleWheelState {
    let mut out = VehicleWheelState::default();
    if base == 0 || !natives::plausible_ptr(veh_ent) {
        return out;
    }
    let subtype = unsafe { natives::read_u8(veh_ent + 0xFA) };
    if subtype > 8 {
        return out;
    }
    let Some(wheel_comp) = (unsafe {
        appearance::lookup_veh_component(base, veh_ent, appearance::VEH_COL_WHEELS, 0xE0)
    }) else {
        return out;
    };

    let raw_count = unsafe { natives::read_u32(wheel_comp + WHEEL_COUNT_OFF) as usize };
    let wheels_arr = unsafe { natives::read_u64(wheel_comp + WHEEL_ARRAY_OFF) as usize };
    if raw_count == 0 || raw_count > MAX_TITLE_WHEELS || !natives::plausible_ptr(wheels_arr) {
        return out;
    }

    let count = raw_count.min(VEHICLE_WHEEL_MAX);
    let mut any_steer = false;
    let mut any_spin = false;
    let mut best_ang_vel = 0.0f32;

    for i in 0..count {
        let wheel = unsafe { natives::read_u64(wheels_arr + i * 8) as usize };
        if !natives::plausible_ptr(wheel) {
            continue;
        }
        let wf = [
            f32::from_bits(unsafe { natives::read_u32(wheel + WHEEL_WORLD_FWD_OFF) }),
            f32::from_bits(unsafe { natives::read_u32(wheel + WHEEL_WORLD_FWD_OFF + 4) }),
            f32::from_bits(unsafe { natives::read_u32(wheel + WHEEL_WORLD_FWD_OFF + 8) }),
        ];
        if let Some(steer) = compute_wheel_steer_rad(wf, veh_axes[0], veh_axes[1]) {
            out.steer_rad[i] = steer;
            any_steer = true;
        }
        note_spring(wheel);
        out.spin_rad[i] = pack_wheel_rate(0.0);
        if let Some(rate) = unsafe { wheel_rate(wheel) } {
            out.spin_rad[i] = pack_wheel_rate(rate);
            any_spin = true;
            if rate.abs() > best_ang_vel.abs() {
                best_ang_vel = rate;
            }
        }
    }

    if any_steer || any_spin {
        out.wheel_count = count as u8;
        if any_steer {
            out.wheel_flags |= WHEEL_FLAG_HAS_STEER;
        }
        if any_spin {
            out.wheel_flags |= WHEEL_FLAG_SPIN_IS_RATE;
        }
        out.angular_vel = best_ang_vel;
    }
    out
}

/// Strictly read-only scan of the `CObject` pool (`0xabbe2e8`, stride `0x110`) collecting
/// up to `max_props` nearest valid props within `radius_m` of `focus_pos`.
pub unsafe fn collect_nearby_props(
    base: usize,
    focus_pos: [f32; 3],
    radius_m: f32,
    max_props: usize,
    puppet_ptrs: &[usize],
    out: &mut Vec<EntitySample>,
) {
    out.clear();
    if base == 0 || max_props == 0 || !radius_m.is_finite() || radius_m <= 0.0 {
        return;
    }
    let Some(hdr) = (unsafe {
        snapshot::read_pool_header_pub(base, snapshot::OBJ_POOL_PTR_RVA, snapshot::OBJ_STRIDE_PUB)
    }) else {
        return;
    };
    let flags =
        unsafe { std::slice::from_raw_parts(hdr.flags as *const u32, hdr.capacity as usize) };
    let max_dist_sq = radius_m * radius_m;

    let mut candidates: Vec<(f32, u32, (u32, u64, SceneTransform))> = Vec::new();
    for (slot, &f) in flags.iter().enumerate() {
        if (f & hdr.active_mask) != hdr.active_mask {
            continue;
        }
        let ent = hdr.storage + slot * (hdr.stride as usize);
        let mut raw_tf = [0u8; 64];
        unsafe {
            std::ptr::copy_nonoverlapping((ent + 0x40) as *const u8, raw_tf.as_mut_ptr(), 64);
        }
        let Some(tf) = snapshot::decode_entity_transform(&raw_tf) else {
            continue;
        };
        let d2 = dist_sq_3(tf.pos, focus_pos);
        if !d2.is_finite() || d2 > max_dist_sq {
            continue;
        }
        let model_hash = unsafe { natives::entity_model_hash(base, ent) };
        if model_hash == 0 {
            continue;
        }
        candidates.push((d2, slot as u32, (f, model_hash, tf)));
    }

    let picked = select_nearest_indices(&mut candidates, max_props);
    out.reserve(picked.len());
    for &(_, slot, (flag, model_hash, transform)) in picked {
        out.push(EntitySample {
            stable_id: snapshot::make_stable_id(ACTOR_PROP, slot, flag),
            model_hash,
            kind: ACTOR_PROP,
            outfit_or_flags: 0,
            parent_id: 0,
            seat_or_slot: -3,
            bone_count: 0,
            bone_offset: 0,
            entity_flags: if puppet_ptrs.contains(&(hdr.storage + slot as usize * hdr.stride as usize))
            {
                ENTITY_FLAG_IS_PUPPET
            } else {
                0
            },
            transform,
        });
    }
}

/// Live objects that ride on one of `carriers` (kind and place): `(stable_id, entity)`.
/// Read-only.
pub unsafe fn live_loads_of(
    base: usize,
    carriers: &[(u32, SceneTransform)],
    skip_ents: &[usize],
) -> Vec<(u64, usize)> {
    let mut out = Vec::new();
    if base == 0 || carriers.is_empty() {
        return out;
    }
    let Some(hdr) = (unsafe {
        snapshot::read_pool_header_pub(base, snapshot::OBJ_POOL_PTR_RVA, snapshot::OBJ_STRIDE_PUB)
    }) else {
        return out;
    };
    let flags =
        unsafe { std::slice::from_raw_parts(hdr.flags as *const u32, hdr.capacity as usize) };
    for (slot, &f) in flags.iter().enumerate() {
        if (f & hdr.active_mask) != hdr.active_mask {
            continue;
        }
        let ent = hdr.storage + slot * (hdr.stride as usize);
        let Some(tf) = (unsafe { entity_transform(ent) }) else {
            continue;
        };
        if carriers
            .iter()
            .any(|(kind, carrier)| super::riders::is_load_of(*kind, carrier, tf.pos))
            && !skip_ents.contains(&ent)
        {
            out.push((snapshot::make_stable_id(ACTOR_PROP, slot as u32, f), ent));
        }
    }
    out
}

/// Where a living entity is now.
pub unsafe fn entity_transform(ent: usize) -> Option<SceneTransform> {
    if !natives::plausible_ptr(ent) {
        return None;
    }
    let mut raw_tf = [0u8; 64];
    unsafe {
        std::ptr::copy_nonoverlapping((ent + 0x40) as *const u8, raw_tf.as_mut_ptr(), 64);
    }
    snapshot::decode_entity_transform(&raw_tf)
}

/// Nearest live object of `model_hash` within `radius_m` of `near` that is none of
/// `skip_ents`: `(stable_id, entity)`. Read-only.
pub unsafe fn find_live_prop(
    base: usize,
    model_hash: u64,
    near: [f32; 3],
    radius_m: f32,
    skip_ents: &[usize],
) -> Option<(u64, usize)> {
    if base == 0 || model_hash == 0 {
        return None;
    }
    let hdr = unsafe {
        snapshot::read_pool_header_pub(base, snapshot::OBJ_POOL_PTR_RVA, snapshot::OBJ_STRIDE_PUB)
    }?;
    let flags =
        unsafe { std::slice::from_raw_parts(hdr.flags as *const u32, hdr.capacity as usize) };
    let mut best: Option<(f32, u64, usize)> = None;
    for (slot, &f) in flags.iter().enumerate() {
        if (f & hdr.active_mask) != hdr.active_mask {
            continue;
        }
        let ent = hdr.storage + slot * (hdr.stride as usize);
        let mut raw_tf = [0u8; 64];
        unsafe {
            std::ptr::copy_nonoverlapping((ent + 0x40) as *const u8, raw_tf.as_mut_ptr(), 64);
        }
        let Some(tf) = snapshot::decode_entity_transform(&raw_tf) else {
            continue;
        };
        let d2 = dist_sq_3(tf.pos, near);
        if !d2.is_finite()
            || d2 > radius_m * radius_m
            || best.is_some_and(|(b, _, _)| b <= d2)
            || skip_ents.contains(&ent)
            || unsafe { natives::entity_model_hash(base, ent) } != model_hash
        {
            continue;
        }
        best = Some((
            d2,
            snapshot::make_stable_id(ACTOR_PROP, slot as u32, f),
            ent,
        ));
    }
    best.map(|(_, id, ent)| (id, ent))
}

// ---------------------------------------------------------------------------
// Rolling per-tick capture-cost & entity-budget telemetry (lock-free atomics)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptureCostReport {
    pub samples: u64,
    pub last_us: u32,
    pub avg_us: u32,
    pub max_us: u32,
    pub last_entities: u32,
    pub last_peds: u32,
    pub last_vehicles: u32,
    pub last_parked_vehicles: u32,
    pub last_props: u32,
    pub last_veh_wheels_ok: u32,
    pub last_veh_bones_ok: u32,
}

static STAT_SAMPLES: AtomicU64 = AtomicU64::new(0);
static STAT_SUM_US: AtomicU64 = AtomicU64::new(0);
static STAT_LAST_US: AtomicU32 = AtomicU32::new(0);
static STAT_MAX_US: AtomicU32 = AtomicU32::new(0);
static STAT_LAST_ENTITIES: AtomicU32 = AtomicU32::new(0);
static STAT_LAST_PEDS: AtomicU32 = AtomicU32::new(0);
static STAT_LAST_VEHS: AtomicU32 = AtomicU32::new(0);
static STAT_LAST_PARKED_VEHS: AtomicU32 = AtomicU32::new(0);
static STAT_LAST_PROPS: AtomicU32 = AtomicU32::new(0);
static STAT_LAST_VEH_WHEELS: AtomicU32 = AtomicU32::new(0);
static STAT_LAST_VEH_BONES: AtomicU32 = AtomicU32::new(0);

#[allow(clippy::too_many_arguments)]
pub fn record_capture_cost(
    cost_us: u32,
    entities: u32,
    peds: u32,
    vehicles: u32,
    parked_vehicles: u32,
    props: u32,
    veh_wheels_ok: u32,
    veh_bones_ok: u32,
) {
    STAT_SAMPLES.fetch_add(1, Ordering::Relaxed);
    STAT_SUM_US.fetch_add(u64::from(cost_us), Ordering::Relaxed);
    STAT_LAST_US.store(cost_us, Ordering::Relaxed);
    STAT_MAX_US.fetch_max(cost_us, Ordering::Relaxed);
    STAT_LAST_ENTITIES.store(entities, Ordering::Relaxed);
    STAT_LAST_PEDS.store(peds, Ordering::Relaxed);
    STAT_LAST_VEHS.store(vehicles, Ordering::Relaxed);
    STAT_LAST_PARKED_VEHS.store(parked_vehicles, Ordering::Relaxed);
    STAT_LAST_PROPS.store(props, Ordering::Relaxed);
    STAT_LAST_VEH_WHEELS.store(veh_wheels_ok, Ordering::Relaxed);
    STAT_LAST_VEH_BONES.store(veh_bones_ok, Ordering::Relaxed);
}

pub fn capture_cost_report() -> CaptureCostReport {
    let samples = STAT_SAMPLES.load(Ordering::Relaxed);
    let sum_us = STAT_SUM_US.load(Ordering::Relaxed);
    let avg_us = if samples > 0 {
        (sum_us / samples).min(u64::from(u32::MAX)) as u32
    } else {
        0
    };
    CaptureCostReport {
        samples,
        last_us: STAT_LAST_US.load(Ordering::Relaxed),
        avg_us,
        max_us: STAT_MAX_US.load(Ordering::Relaxed),
        last_entities: STAT_LAST_ENTITIES.load(Ordering::Relaxed),
        last_peds: STAT_LAST_PEDS.load(Ordering::Relaxed),
        last_vehicles: STAT_LAST_VEHS.load(Ordering::Relaxed),
        last_parked_vehicles: STAT_LAST_PARKED_VEHS.load(Ordering::Relaxed),
        last_props: STAT_LAST_PROPS.load(Ordering::Relaxed),
        last_veh_wheels_ok: STAT_LAST_VEH_WHEELS.load(Ordering::Relaxed),
        last_veh_bones_ok: STAT_LAST_VEH_BONES.load(Ordering::Relaxed),
    }
}

pub fn reset_capture_cost_stats() {
    STAT_SAMPLES.store(0, Ordering::Relaxed);
    STAT_SUM_US.store(0, Ordering::Relaxed);
    STAT_LAST_US.store(0, Ordering::Relaxed);
    STAT_MAX_US.store(0, Ordering::Relaxed);
    STAT_LAST_ENTITIES.store(0, Ordering::Relaxed);
    STAT_LAST_PEDS.store(0, Ordering::Relaxed);
    STAT_LAST_VEHS.store(0, Ordering::Relaxed);
    STAT_LAST_PARKED_VEHS.store(0, Ordering::Relaxed);
    STAT_LAST_PROPS.store(0, Ordering::Relaxed);
    STAT_LAST_VEH_WHEELS.store(0, Ordering::Relaxed);
    STAT_LAST_VEH_BONES.store(0, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_steer_angle_handles_straight_left_right_and_degenerate() {
        let veh_right = [1.0, 0.0, 0.0];
        let veh_fwd = [0.0, 1.0, 0.0];

        // Straight ahead => 0 rad.
        let s0 = compute_wheel_steer_rad([0.0, 1.0, 0.0], veh_right, veh_fwd).unwrap();
        assert!(s0.abs() < 1e-6);

        // Steered 30 deg left (-right, +fwd) => +pi/6 rad.
        let a = std::f32::consts::FRAC_PI_6;
        let left_fwd = [-a.sin(), a.cos(), 0.0];
        let sl = compute_wheel_steer_rad(left_fwd, veh_right, veh_fwd).unwrap();
        assert!((sl - a).abs() < 1e-5);

        // Steered 30 deg right (+right, +fwd) => -pi/6 rad.
        let right_fwd = [a.sin(), a.cos(), 0.0];
        let sr = compute_wheel_steer_rad(right_fwd, veh_right, veh_fwd).unwrap();
        assert!((sr + a).abs() < 1e-5);

        // Degenerate or NaN rejected.
        assert!(compute_wheel_steer_rad([0.0, 0.0, 1.0], veh_right, veh_fwd).is_none());
        assert!(compute_wheel_steer_rad([f32::NAN, 1.0, 0.0], veh_right, veh_fwd).is_none());
    }

    #[test]
    fn wheel_rates_are_told_forth_and_back_and_blend() {
        let back = |v: f32| (v - std::f32::consts::PI) / WHEEL_RATE_SCALE;
        for rate in [0.0f32, 33.3, -12.0, 250.0, -400.0] {
            let told = pack_wheel_rate(rate);
            assert!((0.0..std::f32::consts::TAU).contains(&told));
            assert!((back(told) - rate).abs() < 0.06, "{rate}");
        }
        // Half way between two samples is half way between the rates.
        let mid = 0.5 * (pack_wheel_rate(-100.0) + pack_wheel_rate(300.0));
        assert!((back(mid) - 100.0).abs() < 0.1);
        assert_eq!(pack_wheel_rate(0.01), pack_wheel_rate(0.0));
    }

    #[test]
    fn a_wheel_on_the_ground_goes_by_the_ground_a_held_one_by_itself() {
        let mut roll = vec![0u64; 0x80 / 8];
        let mut wheel = vec![0u64; 0x1400 / 8];
        let (r, w) = (roll.as_mut_ptr() as usize, wheel.as_mut_ptr() as usize);
        let put = |at: usize, v: f32| unsafe { *(at as *mut f32) = v };
        assert!(unsafe { wheel_rate(w) }.is_none());
        wheel[WHEEL_ROLL_OFF / 8] = r as u64;
        put(r + ROLL_RATE_OFF, 7.0);
        put(r + ROLL_SPEED_OFF + 4, 12.0);
        put(w + WHEEL_WORLD_FWD_OFF + 4, 1.0);
        put(w + WHEEL_RADIUS_OFF, 0.4);
        assert_eq!(unsafe { wheel_rate(w) }, Some(7.0), "in the air");
        unsafe { *((w + WHEEL_ON_GROUND_OFF) as *mut u32) = 1 };
        assert!((unsafe { wheel_rate(w) }.unwrap() - 30.0).abs() < 1e-3);
        put(w + WHEEL_SLIP_OFF, -1.5);
        assert_eq!(unsafe { wheel_rate(w) }, Some(0.0), "it slides");
        unsafe { *((w + WHEEL_FLAGS_OFF) as *mut u32) = WHEEL_DRIVEN };
        put(r + ROLL_HELD_OFF, 1.0);
        assert_eq!(unsafe { wheel_rate(w) }, Some(7.0));
        put(r + ROLL_RATE_OFF, f32::NAN);
        assert!(unsafe { wheel_rate(w) }.is_none());
    }

    #[test]
    fn nearest_selection_orders_by_distance_with_deterministic_tiebreak() {
        let mut items = vec![
            (25.0, 7, "far"),
            (4.0, 5, "tie_hi"),
            (4.0, 2, "tie_lo"),
            (1.0, 9, "closest"),
        ];
        let picked = select_nearest_indices(&mut items, 3);
        assert_eq!(picked.len(), 3);
        assert_eq!(picked[0].2, "closest");
        assert_eq!(picked[1].2, "tie_lo");
        assert_eq!(picked[2].2, "tie_hi");
    }

    #[test]
    fn capture_cost_report_tracks_rolling_avg_and_max() {
        reset_capture_cost_stats();
        record_capture_cost(100, 40, 15, 12, 8, 13, 10, 4);
        record_capture_cost(300, 52, 20, 16, 10, 16, 14, 6);
        let r = capture_cost_report();
        assert_eq!(r.samples, 2);
        assert_eq!(r.last_us, 300);
        assert_eq!(r.avg_us, 200);
        assert_eq!(r.max_us, 300);
        assert_eq!(r.last_entities, 52);
        assert_eq!(r.last_peds, 20);
        assert_eq!(r.last_vehicles, 16);
        assert_eq!(r.last_parked_vehicles, 10);
        assert_eq!(r.last_props, 16);
        assert_eq!(r.last_veh_wheels_ok, 14);
        assert_eq!(r.last_veh_bones_ok, 6);
    }
}
