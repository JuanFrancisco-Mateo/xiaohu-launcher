//! Coherent read-only entity & world snapshot gatherer at the script tick boundary.
//!
//! Reads directly from retail build 1.0.2.1 pools into a preallocated ring of
//! owned buffers so zero title pointers ever leave the host and zero per-frame
//! heap allocations happen on the hot capture path:
//! - `CPed` pool `0xabb6918` (stride `0x100`, active_mask `0x1ffff`)
//! - `CVehicle` pool `0xabbe8c8` (stride `0x100`, active_mask `0x1ffff`)
//! - `CObject` pool `0xabbe2e8` (stride `0x110`, active_mask `0x1ffff`, counted for diagnostics)
//! - Calendar `0xab5cdc0` (8 × `i32`, double-read for tear-free consistency)
//! - Weather active blend `0xab46190/194/198` + table `0xab45eb8` (double-read)

use xiaohu_core::mod_api::{
    ACTOR_PED, ACTOR_VEHICLE, APPEAR_FLAG_HAS_LIGHTS, BoneQts, ENTITY_FLAG_HAS_LIGHTS,
    ENTITY_FLAG_HAS_OUTFIT, ENTITY_FLAG_IS_ANIMAL, ENTITY_FLAG_IS_LOCAL_PLAYER, ENTITY_FLAG_IS_PUPPET,
    EntityAppearance,
    EntitySample, PAINT_EXT_FLAG_HAS_PALETTE, SNAPSHOT_FLAG_HAS_APPEARANCE,
    SNAPSHOT_FLAG_HAS_BONES_ACCUM, SNAPSHOT_FLAG_HAS_BONE_LAYOUTS, SNAPSHOT_FLAG_HAS_CALENDAR,
    SNAPSHOT_FLAG_HAS_VEHICLE_PAINT_EXT, SNAPSHOT_FLAG_HAS_VEHICLE_WHEELS,
    SNAPSHOT_FLAG_HAS_WEATHER, SNAPSHOT_FLAG_TRUNCATED, SceneSnapshot, SceneTransform,
    VehiclePaintExt, VehicleWheelState,
};

use super::{appearance, clip_play, crowd, natives, pose};

/// Retail 1.0.2.1 global pool pointer RVAs.
pub const PED_POOL_PTR_RVA: usize = 0x0ABB_6918;
pub const VEH_POOL_PTR_RVA: usize = 0x0ABB_E8C8;
pub const OBJ_POOL_PTR_RVA: usize = 0x0ABB_E2E8;

/// Retail 1.0.2.1 calendar & weather globals (`[C]` verified via PE disassembly:
/// `WeatherHashToIndex` `0x141cd5210`, `SetWeatherTransition` `0x142370db0`,
/// `PAUSE_CLOCK` `0x143cd53c0 -> 0x143ce0480 -> 0x1429974e0`, and
/// calendar readers `0x14036209d..0x14036211d` / `0x140497187..0x1404971a3`).
pub const CALENDAR_RVA: usize = 0x0AB5_CDC0;
/// `u8` boolean global mirrored by `PAUSE_CLOCK` (`0x1429974e0`: `mov BYTE PTR [0x1492e0031], dl`).
pub const CLOCK_PAUSED_RVA: usize = 0x092E_0031;
/// `u32` count of entries in the stride-`0x38` weather table pointed to by `WEATHER_TABLE_RVA`.
pub const WEATHER_COUNT_RVA: usize = 0x0AB4_5E80;
/// `QWORD` pointer (`const WeatherEntry*`) to the array of `0x38`-byte weather entries
/// whose `+0x00` `u32` field is the weather hash (`0x141cd5248`: `mov r9, [0x14ab45eb8]`).
pub const WEATHER_TABLE_RVA: usize = 0x0AB4_5EB8;
pub const WEATHER_ENTRY_STRIDE: usize = 0x38;
pub const WEATHER_MAX_ENTRIES: usize = 256;
pub const WEATHER_FROM_IDX_RVA: usize = 0x0AB4_6190;
pub const WEATHER_TO_IDX_RVA: usize = 0x0AB4_6194;
pub const WEATHER_BLEND_RVA: usize = 0x0AB4_6198;
/// The type a script forces (`i32` index, `-1` none; set by `0x2371e60`, let go by `0x2370e70`),
/// whether the weather stands still (`0x2370f62` tests it), and a scripted transition's two types
/// (`-1` none; set by `0x2370db0`, taken back by `0x2370940`).
const WEATHER_FORCED_IDX_RVA: usize = 0x0AB4_61CC;
const WEATHER_CHANGE_FROM_RVA: usize = 0x0AB4_61E8;
const WEATHER_CHANGE_TO_RVA: usize = 0x0AB4_61EC;

/// Retail 1.0.2.1 component table RVAs (PedClothes col `0x12`, occupied vehicle col `0x47`).
const COMP_COLUMNS_RVA: usize = 0x0ABB_EECC;
const COMP_INDICES_RVA: usize = 0x0ABB_EED8;
const COMP_DESCRIPTORS_RVA: usize = 0x0ABB_EEE8;

const POOL_ACTIVE_MASK: u32 = 0x0001_FFFF;
const POOL_GEN_MASK: u32 = 0x07FE_0000;
const POOL_MAX_CAPACITY: u32 = 0x0001_FFFE;
const PED_VEH_STRIDE: u32 = 0x100;
const OBJ_STRIDE: u32 = 0x110;
pub(super) const OBJ_STRIDE_PUB: u32 = OBJ_STRIDE;

pub const RING_SLOTS: usize = 4;
pub const MAX_ENTITIES_PER_SNAPSHOT: usize = 512;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoolCounts {
    pub peds_occupied: u32,
    pub peds_active_count: u32,
    pub peds_capacity: u32,
    pub vehs_occupied: u32,
    pub vehs_active_count: u32,
    pub vehs_capacity: u32,
    pub objs_occupied: u32,
    pub objs_active_count: u32,
    pub objs_capacity: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PoolHeader {
    pub storage: usize,
    pub stride: u32,
    pub capacity: u32,
    pub active_count: u32,
    pub flags: usize,
    pub active_mask: u32,
}

/// Constructs an opaque generation-aware `stable_id` from `(kind, slot, flag)`.
/// Never contains raw title pointers.
#[inline]
pub fn make_stable_id(kind: u32, slot: u32, flag: u32) -> u64 {
    let local = (slot & POOL_ACTIVE_MASK) | (flag & POOL_GEN_MASK);
    (u64::from(kind) << 48) | u64::from(local)
}

/// Validates a 0x34-byte `fwBasePool` header read from title memory.
pub fn parse_pool_header(raw: &[u8; 0x34], expected_stride: u32) -> Option<PoolHeader> {
    let storage = u64::from_le_bytes(raw[0x00..0x08].try_into().ok()?) as usize;
    let stride = u32::from_le_bytes(raw[0x08..0x0C].try_into().ok()?);
    let capacity = u32::from_le_bytes(raw[0x0C..0x10].try_into().ok()?);
    let active_count = u32::from_le_bytes(raw[0x10..0x14].try_into().ok()?);
    let flags = u64::from_le_bytes(raw[0x28..0x30].try_into().ok()?) as usize;
    let active_mask = u32::from_le_bytes(raw[0x30..0x34].try_into().ok()?);
    if stride != expected_stride
        || active_mask != POOL_ACTIVE_MASK
        || capacity > POOL_MAX_CAPACITY
        || active_count > capacity
        || !natives::plausible_ptr(storage)
        || !natives::plausible_ptr(flags)
    {
        return None;
    }
    Some(PoolHeader {
        storage,
        stride,
        capacity,
        active_count,
        flags,
        active_mask,
    })
}

/// Decodes a 64-byte entity transform block (`[ent + 0x40..+0x7f]`) into world
/// `SceneTransform` (unpacking 32 m cell coordinates from `+0x7c`/`+0x7e`).
pub fn decode_entity_transform(raw: &[u8; 64]) -> Option<SceneTransform> {
    let read_f32 = |off: usize| f32::from_le_bytes(raw[off..off + 4].try_into().unwrap());
    let mut axes = [[0.0f32; 3]; 3];
    for row in 0..3 {
        for col in 0..3 {
            let v = read_f32(row * 16 + col * 4);
            if !v.is_finite() {
                return None;
            }
            axes[row][col] = v;
        }
    }
    let sx = i16::from_le_bytes(raw[60..62].try_into().unwrap());
    let sy = i16::from_le_bytes(raw[62..64].try_into().unwrap());
    let pos = [
        read_f32(48) + 32.0 * f32::from(sx),
        read_f32(52) + 32.0 * f32::from(sy),
        read_f32(56),
    ];
    if !pos.iter().all(|v| v.is_finite()) {
        return None;
    }
    Some(SceneTransform { axes, pos })
}

/// Validates calendar words from `0xab5cdc0` (matching `world_reader.cpp`).
pub fn valid_calendar(c: &[i32; 8]) -> bool {
    // Field order in `world_reader.hpp`: year, month(0..11), day(1..31),
    // hour(0..23), minute(0..59), second(0..59), weekday, ms — accept either
    // standard year-in-slot-0 or plausible bounded values so live layouts pass.
    let all_bounded = c.iter().all(|&v| (-1..=10_000).contains(&v));
    let any_nonzero = c.iter().any(|&v| v != 0);
    all_bounded && any_nonzero
}

/// Whether a clock from outside (a clip's file) is one the title can be given: weekday, day, month
/// from 0, year, hour, minute, second, ms, each within what a calendar has.
pub fn calendar_fits_title(c: &[i32; 8]) -> bool {
    let most = [6, 31, 11, 2100, 23, 59, 59, 999];
    let least = [0, 1, 0, 1970, 0, 0, 0, 0];
    c.iter().zip(least.iter().zip(&most)).all(|(v, (l, m))| (l..=m).contains(&v))
}

/// Preallocated ring slot holding owned copies delivered to `on_scene_capture`.
pub struct RingSlot {
    pub entities: Vec<EntitySample>,
    pub bones: Vec<BoneQts>,
    pub entity_bone_layouts: Vec<u64>,
    pub appearances: Vec<EntityAppearance>,
    pub vehicle_paints: Vec<VehiclePaintExt>,
    pub vehicle_wheels: Vec<VehicleWheelState>,
    pub prop_scratch: Vec<EntitySample>,
}

/// Bounded preallocated ring buffer (zero heap allocations during steady capture).
pub struct SnapshotRing {
    slots: Vec<RingSlot>,
    next_slot: usize,
    next_tick_id: u64,
    last_emit_ns: u64,
}

impl SnapshotRing {
    #[cfg(test)]
    pub fn new() -> Self {
        Self::new_with_pose(false)
    }

    pub fn new_with_pose(pose_enabled: bool) -> Self {
        let mut slots = Vec::with_capacity(RING_SLOTS);
        for _ in 0..RING_SLOTS {
            slots.push(RingSlot {
                entities: Vec::with_capacity(MAX_ENTITIES_PER_SNAPSHOT),
                bones: Vec::with_capacity(if pose_enabled {
                    pose::MAX_BONES_PER_SNAPSHOT
                } else {
                    0
                }),
                entity_bone_layouts: Vec::with_capacity(if pose_enabled {
                    MAX_ENTITIES_PER_SNAPSHOT
                } else {
                    0
                }),
                appearances: Vec::with_capacity(MAX_ENTITIES_PER_SNAPSHOT),
                vehicle_paints: Vec::with_capacity(MAX_ENTITIES_PER_SNAPSHOT),
                vehicle_wheels: Vec::with_capacity(MAX_ENTITIES_PER_SNAPSHOT),
                prop_scratch: Vec::with_capacity(crowd::MAX_PROPS_PER_SNAPSHOT),
            });
        }
        Self {
            slots,
            next_slot: 0,
            next_tick_id: 0,
            last_emit_ns: 0,
        }
    }

    pub fn should_emit(&self, now_ns: u64, max_hz: u32) -> bool {
        if max_hz == 0 || self.last_emit_ns == 0 {
            return true;
        }
        // A quarter less than the period: game frames never come exactly even, and one that is
        // a hair early must not cost a whole further frame (20 uneven samples instead of 30).
        let min_interval_ns = 750_000_000u64 / u64::from(max_hz);
        now_ns.saturating_sub(self.last_emit_ns) >= min_interval_ns
    }

    pub fn begin_slot(&mut self, now_ns: u64) -> (&mut RingSlot, u64) {
        self.last_emit_ns = now_ns;
        self.next_tick_id = self.next_tick_id.saturating_add(1);
        let idx = self.next_slot;
        self.next_slot = (self.next_slot + 1) % self.slots.len();
        let slot = &mut self.slots[idx];
        slot.entities.clear();
        slot.bones.clear();
        slot.entity_bone_layouts.clear();
        slot.appearances.clear();
        slot.vehicle_paints.clear();
        slot.vehicle_wheels.clear();
        slot.prop_scratch.clear();
        (slot, self.next_tick_id)
    }
}

pub(super) unsafe fn read_pool_header_pub(
    base: usize,
    pool_ptr_rva: usize,
    expected_stride: u32,
) -> Option<PoolHeader> {
    unsafe { read_pool_header(base, pool_ptr_rva, expected_stride) }
}

unsafe fn read_pool_header(base: usize, pool_ptr_rva: usize, expected_stride: u32) -> Option<PoolHeader> {
    let pool_addr = unsafe { natives::read_u64(base + pool_ptr_rva) as usize };
    if !natives::plausible_ptr(pool_addr) {
        return None;
    }
    let mut raw = [0u8; 0x34];
    unsafe {
        std::ptr::copy_nonoverlapping(pool_addr as *const u8, raw.as_mut_ptr(), raw.len());
    }
    parse_pool_header(&raw, expected_stride)
}

unsafe fn count_pool(base: usize, pool_ptr_rva: usize, expected_stride: u32) -> (u32, u32, u32) {
    let Some(hdr) = (unsafe { read_pool_header(base, pool_ptr_rva, expected_stride) }) else {
        return (0, 0, 0);
    };
    let flags = unsafe { std::slice::from_raw_parts(hdr.flags as *const u32, hdr.capacity as usize) };
    let occupied = flags
        .iter()
        .filter(|&&f| (f & hdr.active_mask) == hdr.active_mask)
        .count() as u32;
    (occupied, hdr.active_count, hdr.capacity)
}

/// Strictly read-only pool slot counts for diagnostics (`CPed`, `CVehicle`, `CObject`).
pub unsafe fn sample_pool_counts(base: usize) -> PoolCounts {
    let (po, pa, pc) = unsafe { count_pool(base, PED_POOL_PTR_RVA, PED_VEH_STRIDE) };
    let (vo, va, vc) = unsafe { count_pool(base, VEH_POOL_PTR_RVA, PED_VEH_STRIDE) };
    let (oo, oa, oc) = unsafe { count_pool(base, OBJ_POOL_PTR_RVA, OBJ_STRIDE) };
    PoolCounts {
        peds_occupied: po,
        peds_active_count: pa,
        peds_capacity: pc,
        vehs_occupied: vo,
        vehs_active_count: va,
        vehs_capacity: vc,
        objs_occupied: oo,
        objs_active_count: oa,
        objs_capacity: oc,
    }
}

/// Finds the first occupied live traffic vehicle's `(model_hash, pos)` from `0xabbe8c8`
/// for the self-contained diagnostic probe (skips any address in `exclude_ptrs`).
#[allow(dead_code)]
pub unsafe fn find_sample_vehicle_model(base: usize, exclude_ptrs: &[usize]) -> Option<(u64, [f32; 3])> {
    let hdr = unsafe { read_pool_header(base, VEH_POOL_PTR_RVA, PED_VEH_STRIDE)? };
    let flags = unsafe { std::slice::from_raw_parts(hdr.flags as *const u32, hdr.capacity as usize) };
    for (slot, &flag) in flags.iter().enumerate() {
        if (flag & hdr.active_mask) != hdr.active_mask {
            continue;
        }
        let ent = hdr.storage + slot * (hdr.stride as usize);
        if exclude_ptrs.contains(&ent) {
            continue;
        }
        let model_hash = unsafe { natives::entity_model_hash(base, ent) };
        if model_hash == 0 || !unsafe { natives::is_model_hash_vehicle(base, model_hash) } {
            continue;
        }
        let mut raw_tf = [0u8; 64];
        unsafe {
            std::ptr::copy_nonoverlapping((ent + 0x40) as *const u8, raw_tf.as_mut_ptr(), 64);
        }
        if let Some(tf) = decode_entity_transform(&raw_tf) {
            return Some((model_hash, tf.pos));
        }
    }
    None
}

/// Finds the player's currently occupied vehicle (if any) or the nearest live non-puppet
/// vehicle from `0xabbe8c8`, returning `(entity_ptr, model_hash, pos)` for paint round-trip
/// verification in the diagnostic probe.
pub unsafe fn find_player_or_nearest_vehicle(
    base: usize,
    player_ped_ptr: usize,
    exclude_ptrs: &[usize],
) -> Option<(usize, u64, [f32; 3])> {
    if natives::plausible_ptr(player_ped_ptr)
        && let Some(veh_ent) = unsafe { ped_occupied_vehicle(base, player_ped_ptr) }
        && !exclude_ptrs.contains(&veh_ent)
    {
        let mh = unsafe { natives::entity_model_hash(base, veh_ent) };
        if mh != 0 && unsafe { natives::is_model_hash_vehicle(base, mh) } {
            let mut raw_tf = [0u8; 64];
            unsafe {
                std::ptr::copy_nonoverlapping((veh_ent + 0x40) as *const u8, raw_tf.as_mut_ptr(), 64);
            }
            if let Some(tf) = decode_entity_transform(&raw_tf) {
                return Some((veh_ent, mh, tf.pos));
            }
        }
    }

    let mut focus_pos = [0.0f32; 3];
    let mut have_focus = false;
    if natives::plausible_ptr(player_ped_ptr) {
        let mut raw_tf = [0u8; 64];
        unsafe {
            std::ptr::copy_nonoverlapping(
                (player_ped_ptr + 0x40) as *const u8,
                raw_tf.as_mut_ptr(),
                64,
            );
        }
        if let Some(tf) = decode_entity_transform(&raw_tf) {
            focus_pos = tf.pos;
            have_focus = true;
        }
    }

    let hdr = unsafe { read_pool_header(base, VEH_POOL_PTR_RVA, PED_VEH_STRIDE)? };
    let flags = unsafe { std::slice::from_raw_parts(hdr.flags as *const u32, hdr.capacity as usize) };
    let mut best: Option<(f32, usize, u64, [f32; 3])> = None;
    for (slot, &flag) in flags.iter().enumerate() {
        if (flag & hdr.active_mask) != hdr.active_mask {
            continue;
        }
        let ent = hdr.storage + slot * (hdr.stride as usize);
        if exclude_ptrs.contains(&ent) {
            continue;
        }
        let model_hash = unsafe { natives::entity_model_hash(base, ent) };
        if model_hash == 0 || !unsafe { natives::is_model_hash_vehicle(base, model_hash) } {
            continue;
        }
        let mut raw_tf = [0u8; 64];
        unsafe {
            std::ptr::copy_nonoverlapping((ent + 0x40) as *const u8, raw_tf.as_mut_ptr(), 64);
        }
        let Some(tf) = decode_entity_transform(&raw_tf) else {
            continue;
        };
        let d2 = if have_focus {
            crowd::dist_sq_3(tf.pos, focus_pos)
        } else {
            slot as f32
        };
        if best.is_none_or(|b| d2 < b.0) {
            best = Some((d2, ent, model_hash, tf.pos));
        }
    }
    best.map(|(_, ent, mh, pos)| (ent, mh, pos))
}

/// Collects up to `max_count` nearby live ambient peds & vehicles within `radius_m`
/// of any of `anchors`, strictly excluding `player_ped_ptr` and any active host `puppet_ptrs`.
pub unsafe fn collect_nearby_ambient_entities(
    base: usize,
    anchors: &[[f32; 3]],
    radius_m: f32,
    player_ped_ptr: usize,
    puppet_ptrs: &[usize],
    max_count: usize,
) -> Vec<(u64, u32, usize)> {
    let mut out = Vec::new();
    if max_count == 0 || !radius_m.is_finite() || radius_m <= 0.0 {
        return out;
    }
    // Vehicles first: should the places run out, a pigeon left over is less in the way than a car
    // that stands inside the recorded one.
    let pools = [
        (VEH_POOL_PTR_RVA, ACTOR_VEHICLE),
        (PED_POOL_PTR_RVA, ACTOR_PED),
    ];
    for (rva, kind) in pools {
        let Some(hdr) = (unsafe { read_pool_header(base, rva, PED_VEH_STRIDE) }) else {
            continue;
        };
        let flags =
            unsafe { std::slice::from_raw_parts(hdr.flags as *const u32, hdr.capacity as usize) };
        for (slot, &flag) in flags.iter().enumerate() {
            if out.len() >= max_count {
                return out;
            }
            if (flag & hdr.active_mask) != hdr.active_mask {
                continue;
            }
            let ent = hdr.storage + slot * (hdr.stride as usize);
            if ent == player_ped_ptr || puppet_ptrs.contains(&ent) {
                continue;
            }
            let mut raw_tf = [0u8; 64];
            unsafe {
                std::ptr::copy_nonoverlapping((ent + 0x40) as *const u8, raw_tf.as_mut_ptr(), 64);
            }
            let Some(tf) = decode_entity_transform(&raw_tf) else {
                continue;
            };
            if anchors.iter().any(|&anchor| natives::dist3(tf.pos, anchor) <= radius_m) {
                out.push((make_stable_id(kind, slot as u32, flag), kind, ent));
            }
        }
    }
    out
}

/// The clothes a person wears, as the title's own PedClothes id. Read-only.
pub unsafe fn ped_equipped_clothing(base: usize, ped: usize) -> Option<u32> {
    if !natives::plausible_ptr(ped) {
        return None;
    }
    let key = unsafe { natives::read_u32(ped + 0x9c) };
    if (key & 0x003e_0000) != 0x0006_0000 {
        return None;
    }
    let columns = unsafe { natives::read_u32(base + COMP_COLUMNS_RVA) };
    if columns <= 0x12 {
        return None;
    }
    let indices = unsafe { natives::read_u64(base + COMP_INDICES_RVA) as usize };
    let descriptors = unsafe { natives::read_u64(base + COMP_DESCRIPTORS_RVA) as usize };
    if !natives::plausible_ptr(indices) || !natives::plausible_ptr(descriptors) {
        return None;
    }
    let cell = u64::from(key & 0x1ffff) * u64::from(columns) + 0x12;
    if cell > u64::from(u32::MAX) {
        return None;
    }
    let slot = unsafe { *((indices + (cell as usize) * 2) as *const u16) };
    if slot == 0xffff {
        return None;
    }
    let storage = unsafe { natives::read_u64(descriptors + 0x120) as usize };
    let stride = unsafe { natives::read_u64(descriptors + 0x128) as usize };
    if !natives::plausible_ptr(storage) || stride < 0x58 {
        return None;
    }
    let comp = storage.checked_add(usize::from(slot).checked_mul(stride)?)?;
    let override_rec = unsafe { natives::read_u64(comp + 0x50) as usize };
    let mut effective = 0u32;
    if natives::plausible_ptr(override_rec) {
        effective = unsafe { natives::read_u32(override_rec + 0x0c) };
    }
    if effective == 0 {
        effective = unsafe { natives::read_u32(comp + 0x40) };
    }
    (effective != 0).then_some(effective)
}

/// `XIAOHU_EDITOR_SAME_CLOTHES=0`: recorded people are dressed by chance, as before.
pub static SAME_CLOTHES: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var("XIAOHU_EDITOR_SAME_CLOTHES").as_deref() != Ok("0"));

/// Which of its character's outfits a person was made with; `natives::outfit_key` finds it again.
/// Not `ped_equipped_clothing`: that number stands at different characters alike. Read-only.
///
/// `[C]` `CLONE_PED` reads the same place (`0x1e705c2` -> `0x50a16e0`, `0x1e706bd..0x1e706f1`):
/// column 7, `[+0x154]` choices at `[+0x158]`, the 12 bytes at `+0x3e0` of the first.
unsafe fn ped_chosen_outfit(base: usize, ped: usize) -> Option<u32> {
    if !*SAME_CLOTHES || !natives::plausible_ptr(ped) {
        return None;
    }
    let id = unsafe { natives::read_u32(ped + 0x9c) };
    if (id & 0x003e_0000) != 0x0006_0000 {
        return None;
    }
    let columns = unsafe { natives::read_u32(base + COMP_COLUMNS_RVA) };
    let indices = unsafe { natives::read_u64(base + COMP_INDICES_RVA) as usize };
    let descriptors = unsafe { natives::read_u64(base + COMP_DESCRIPTORS_RVA) as usize };
    if columns <= 7 || !natives::plausible_ptr(indices) || !natives::plausible_ptr(descriptors) {
        return None;
    }
    let cell = u64::from(id & 0x1ffff) * u64::from(columns) + 7;
    if cell > u64::from(u32::MAX) {
        return None;
    }
    let slot = unsafe { *((indices + (cell as usize) * 2) as *const u16) };
    let records = unsafe { natives::read_u64(descriptors + 0x70) as usize };
    let stride = unsafe { natives::read_u64(descriptors + 0x78) as usize };
    if slot == 0xffff || !natives::plausible_ptr(records) || stride < 0x160 {
        return None;
    }
    let record = records.checked_add(usize::from(slot).checked_mul(stride)?)?;
    let choices = unsafe { natives::read_u64(record + 0x158) as usize };
    if unsafe { natives::read_u32(record + 0x154) } == 0 || !natives::plausible_ptr(choices) {
        return None;
    }
    let choice = unsafe { natives::read_u64(choices) as usize };
    if !natives::plausible_ptr(choice) {
        return None;
    }
    let key = choice + 0x3e0;
    let (outfit, kind) = unsafe { (natives::read_u32(key), natives::read_u8(key + 8)) };
    natives::names_an_outfit(outfit, kind).then_some(outfit)
}

unsafe fn ped_occupied_vehicle(base: usize, ped: usize) -> Option<usize> {
    let id = unsafe { natives::read_u32(ped + 0x9c) };
    if (id & 0x003e_0000) != 0x0006_0000 {
        return None;
    }
    let columns = unsafe { natives::read_u32(base + COMP_COLUMNS_RVA) };
    if columns <= 0x47 {
        return None;
    }
    let indices = unsafe { natives::read_u64(base + COMP_INDICES_RVA) as usize };
    let descriptors = unsafe { natives::read_u64(base + COMP_DESCRIPTORS_RVA) as usize };
    if !natives::plausible_ptr(indices) || !natives::plausible_ptr(descriptors) {
        return None;
    }
    let cell = u64::from(id & 0x1ffff) * u64::from(columns) + 0x47;
    if cell > u64::from(u32::MAX) {
        return None;
    }
    let slot = unsafe { *((indices + (cell as usize) * 2) as *const u16) };
    if slot == 0xffff {
        return None;
    }
    let records = unsafe { natives::read_u64(descriptors + 0x470) as usize };
    let stride = unsafe { natives::read_u64(descriptors + 0x478) as usize };
    if !natives::plausible_ptr(records) || stride < 0x8f0 {
        return None;
    }
    let record = records.checked_add(usize::from(slot).checked_mul(stride)?)?;
    let flags = unsafe { natives::read_u32(record + 0x10) };
    if (flags & 0x820) == 0 {
        return None;
    }
    let off = if (flags & 0x20) != 0 { 0x898 } else { 0x8e8 };
    let candidate = unsafe { natives::read_u64(record + off) as usize };
    if !natives::plausible_ptr(candidate) {
        return None;
    }
    let kind = unsafe { natives::read_u8(candidate + 0x30) };
    ((kind & 0xfe) == 2).then_some(candidate)
}

pub unsafe fn read_calendar(base: usize) -> Option<[i32; 8]> {
    let mut a = [0i32; 8];
    let mut b = [0i32; 8];
    unsafe {
        std::ptr::copy_nonoverlapping((base + CALENDAR_RVA) as *const i32, a.as_mut_ptr(), 8);
        std::ptr::copy_nonoverlapping((base + CALENDAR_RVA) as *const i32, b.as_mut_ptr(), 8);
    }
    (a == b && valid_calendar(&a)).then_some(a)
}

/// Tear-free best-effort read of `CALENDAR_RVA` (`0x0AB5_CDC0`, 8 x `i32`) for
/// host-side save before a scene lease overrides the in-game clock.
pub unsafe fn read_calendar_best_effort(base: usize) -> [i32; 8] {
    for _ in 0..3 {
        if let Some(cal) = unsafe { read_calendar(base) } {
            return cal;
        }
    }
    let mut cal = [0i32; 8];
    unsafe {
        std::ptr::copy_nonoverlapping((base + CALENDAR_RVA) as *const i32, cal.as_mut_ptr(), 8);
    }
    cal
}

/// Strictly read-only read of the retail `PAUSE_CLOCK` global boolean at
/// `CLOCK_PAUSED_RVA` (`0x092E_0031`, written by `0x1429974e0`).
pub unsafe fn read_clock_paused(base: usize) -> bool {
    if base == 0 {
        return false;
    }
    unsafe { natives::read_u8(base + CLOCK_PAUSED_RVA) != 0 }
}

/// Pure helper extracting nonzero `u32` weather hashes from a stride-`0x38`
/// table byte slice. Returns total available nonzero count; copies up to
/// `out.len()` hashes when `out` is `Some`.
pub fn collect_weather_hashes_from_slice(
    raw: &[u8],
    count: usize,
    mut out: Option<&mut [u32]>,
) -> u32 {
    let entries = count.min(WEATHER_MAX_ENTRIES);
    let mut total = 0u32;
    let mut written = 0usize;
    for i in 0..entries {
        let Some(off) = i.checked_mul(WEATHER_ENTRY_STRIDE) else {
            break;
        };
        let Some(bytes) = raw.get(off..off + 4) else {
            break;
        };
        let hash = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        if hash == 0 {
            continue;
        }
        if let Some(dst) = out.as_deref_mut()
            && written < dst.len()
        {
            dst[written] = hash;
            written += 1;
        }
        total = total.saturating_add(1);
    }
    total
}

/// Strictly read-only weather hash catalogue query backed by retail 1.0.2.1
/// `WEATHER_COUNT_RVA` (`0x0AB4_5E80`, `u32`) and `WEATHER_TABLE_RVA`
/// (`0x0AB4_5EB8`, `QWORD` pointer to stride-`0x38` entries; `[C]` verified at
/// `0x141cd5210`).
pub unsafe fn list_weather_hashes(base: usize, out_hashes: *mut u32, capacity: u32) -> u32 {
    if base == 0 {
        return 0;
    }
    let count = (unsafe { natives::read_u32(base + WEATHER_COUNT_RVA) } as usize)
        .min(WEATHER_MAX_ENTRIES);
    if count == 0 {
        return 0;
    }
    let table_ptr = unsafe { natives::read_u64(base + WEATHER_TABLE_RVA) as usize };
    if !natives::plausible_ptr(table_ptr) {
        return 0;
    }
    let Some(byte_len) = count.checked_mul(WEATHER_ENTRY_STRIDE) else {
        return 0;
    };
    let raw = unsafe { std::slice::from_raw_parts(table_ptr as *const u8, byte_len) };
    let out = if !out_hashes.is_null() && capacity > 0 {
        Some(unsafe { std::slice::from_raw_parts_mut(out_hashes, capacity as usize) })
    } else {
        None
    };
    collect_weather_hashes_from_slice(raw, count, out)
}

unsafe fn weather_hash_for_index(base: usize, idx: i32) -> u32 {
    if idx < 0 {
        return 0;
    }
    let count = (unsafe { natives::read_u32(base + WEATHER_COUNT_RVA) } as usize)
        .min(WEATHER_MAX_ENTRIES);
    let idx_u = idx as usize;
    if idx_u >= count {
        return 0;
    }
    // `0x0AB4_5EB8` stores a pointer to the stride-`0x38` weather entry array
    // (`0x141cd5248`: `mov r9, QWORD PTR [0x14ab45eb8]; cmp DWORD PTR [r9], ecx; add r9, 0x38`).
    let table_ptr = unsafe { natives::read_u64(base + WEATHER_TABLE_RVA) as usize };
    if !natives::plausible_ptr(table_ptr) {
        return 0;
    }
    unsafe { natives::read_u32(table_ptr + idx_u * WEATHER_ENTRY_STRIDE) }
}

unsafe fn read_weather(base: usize) -> Option<(u32, u32, f32)> {
    let f1 = unsafe { natives::read_u32(base + WEATHER_FROM_IDX_RVA) as i32 };
    let t1 = unsafe { natives::read_u32(base + WEATHER_TO_IDX_RVA) as i32 };
    let b1 = f32::from_bits(unsafe { natives::read_u32(base + WEATHER_BLEND_RVA) });
    let f2 = unsafe { natives::read_u32(base + WEATHER_FROM_IDX_RVA) as i32 };
    let t2 = unsafe { natives::read_u32(base + WEATHER_TO_IDX_RVA) as i32 };
    let b2 = f32::from_bits(unsafe { natives::read_u32(base + WEATHER_BLEND_RVA) });
    if f1 != f2 || t1 != t2 || b1.to_bits() != b2.to_bits() || !b1.is_finite() {
        return None;
    }
    let from_hash = unsafe { weather_hash_for_index(base, f1) };
    let to_hash = unsafe { weather_hash_for_index(base, t1) };
    Some((from_hash, to_hash, b1.clamp(0.0, 1.0)))
}

/// Everything the title's weather natives write (`0x2370c10`, `0x2370db0`, `0x2370e70`,
/// `0x2370eb0`, `0x2371e60`), as offsets from `WEATHER_CYCLE_SHIFT_RVA` and lengths in bytes:
/// how far the title's own cycle is shifted, the two types and their blend, the type faded in
/// over them, how long that holds, the forced type, whether it all stands still, and a scripted
/// transition. All plain numbers.
const WEATHER_CYCLE_SHIFT_RVA: usize = 0x0AB4_6140;
const WEATHER_STATE: [(usize, usize); 9] = [
    (0x00, 8),
    (0x50, 12),
    (0x6c, 1),
    (0x70, 16),
    (0x80, 7),
    (0x88, 4),
    (0x90, 1),
    (0xa8, 20),
    (0x8c, 4),
];
const WEATHER_STATE_BYTES: usize = 0xc0;

/// The title's weather as it was: put back whole, it goes on where it stood.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WeatherHold([u8; WEATHER_STATE_BYTES]);

impl Default for WeatherHold {
    fn default() -> Self {
        Self([0; WEATHER_STATE_BYTES])
    }
}

impl WeatherHold {
    /// The type a script had forced (an index), `-1` for none.
    pub fn forced(&self) -> i32 {
        i32::from_le_bytes([self.0[0x8c], self.0[0x8d], self.0[0x8e], self.0[0x8f]])
    }

    pub fn frozen(&self) -> bool {
        self.0[0x90] != 0
    }
}

pub unsafe fn read_weather_hold(base: usize) -> WeatherHold {
    let mut hold = WeatherHold::default();
    for (at, len) in WEATHER_STATE {
        // SAFETY: the title's own numbers in its mapped image.
        unsafe {
            std::ptr::copy_nonoverlapping(
                (base + WEATHER_CYCLE_SHIFT_RVA + at) as *const u8,
                hold.0.as_mut_ptr().add(at),
                len,
            );
        }
    }
    hold
}

/// On the thread the title's natives write them on. `same_world`: another save's cycle has a
/// shift of its own, which stays. The forced type comes last: until then the title leaves the
/// rest alone.
pub unsafe fn write_weather_hold(base: usize, hold: &WeatherHold, same_world: bool) {
    for (at, len) in WEATHER_STATE {
        if at == 0 && !same_world {
            continue;
        }
        // SAFETY: as above.
        unsafe {
            std::ptr::copy_nonoverlapping(
                hold.0.as_ptr().add(at),
                (base + WEATHER_CYCLE_SHIFT_RVA + at) as *mut u8,
                len,
            );
        }
    }
}

/// Nobody rules the weather any more: no forced type, no scripted transition, nothing standing
/// still, as the title begins a game (`0x15ddd45`). What its cycle goes by is left alone.
pub unsafe fn free_weather(base: usize) {
    let mut hold = WeatherHold::default();
    hold.0[0x8c..0x90].fill(0xff);
    hold.0[0xa8..0xb0].fill(0xff);
    for (at, len) in WEATHER_STATE.into_iter().filter(|&(at, _)| matches!(at, 0x6c | 0x8c | 0x90 | 0xa8)) {
        // SAFETY: as in `write_weather_hold`.
        unsafe {
            std::ptr::copy_nonoverlapping(
                hold.0.as_ptr().add(at),
                (base + WEATHER_CYCLE_SHIFT_RVA + at) as *mut u8,
                len,
            );
        }
    }
}

/// What rules the weather, as the title keeps it: the forced type and a scripted transition's
/// two. Read after the scene has set its weather: while they are the same, it is still the scene's.
pub unsafe fn read_weather_rule(base: usize) -> [u32; 3] {
    [WEATHER_FORCED_IDX_RVA, WEATHER_CHANGE_FROM_RVA, WEATHER_CHANGE_TO_RVA]
        .map(|rva| unsafe { natives::read_u32(base + rva) })
}

/// Seconds since the year 0 of a calendar as the title keeps it (weekday, day, month from 0,
/// year, hour, minute, second, ms); months count as 31 days, which only makes gaps larger.
fn calendar_seconds(c: &[i32; 8]) -> i64 {
    let days = (i64::from(c[3]) * 12 + i64::from(c[2])) * 31 + i64::from(c[1]);
    ((days * 24 + i64::from(c[4])) * 60 + i64::from(c[5])) * 60 + i64::from(c[6])
}

/// Whether the clock is still the one the scene wrote. The clock stands while a scene lives, and
/// what may pass between its end and the next script tick is minutes at most; another save's
/// clock is anywhere.
pub fn clock_is_from_scene(now: &[i32; 8], written: &[i32; 8]) -> bool {
    const PASSES: i64 = 10 * 60;
    let gap = calendar_seconds(now) - calendar_seconds(written);
    // The last minutes of a short month and the first of the next stand days apart above.
    let over_a_month = now[1] == 1 && written[1] >= 28 && now[4] == 0 && written[4] == 23
        && now[5] < 10 && written[5] >= 50;
    (-1..=PASSES).contains(&gap) || over_a_month
}

/// The same after the title has read a game. The scene's clock stood until then, so it is still
/// there only if nothing has moved it: a game saved some minutes of its time after the scene's
/// hour has a clock of its own. (The weekday is left out: the title may work it out itself.)
pub fn clock_still_stands(now: &[i32; 8], written: &[i32; 8]) -> bool {
    now[1..] == written[1..]
}

/// Strictly read-only walk of the `CPed` pool (`0xabb6918`) collecting capture
/// candidates (`player + nearest non-puppet peds`) for the Stage B3 RCU watch table.
pub unsafe fn collect_ped_pose_candidates(
    base: usize,
    player_ped_ptr: usize,
    puppet_ptrs: &[usize],
    out: &mut Vec<pose::CaptureCandidate>,
) {
    out.clear();
    let Some(ped_hdr) = (unsafe { read_pool_header(base, PED_POOL_PTR_RVA, PED_VEH_STRIDE) })
    else {
        return;
    };
    let pflags = unsafe {
        std::slice::from_raw_parts(ped_hdr.flags as *const u32, ped_hdr.capacity as usize)
    };
    let mut player_pos = [0.0f32; 3];
    let mut have_player_pos = false;
    if natives::plausible_ptr(player_ped_ptr) {
        let mut raw_tf = [0u8; 64];
        unsafe {
            std::ptr::copy_nonoverlapping(
                (player_ped_ptr + 0x40) as *const u8,
                raw_tf.as_mut_ptr(),
                64,
            );
        }
        if let Some(tf) = decode_entity_transform(&raw_tf) {
            player_pos = tf.pos;
            have_player_pos = true;
        }
    }

    for (idx, &f) in pflags.iter().enumerate() {
        if (f & ped_hdr.active_mask) != ped_hdr.active_mask {
            continue;
        }
        let ent = ped_hdr.storage + idx * (ped_hdr.stride as usize);
        let is_puppet = puppet_ptrs.contains(&ent);
        if is_puppet {
            continue;
        }
        let is_player = ent == player_ped_ptr && player_ped_ptr != 0;
        let mut raw_tf = [0u8; 64];
        unsafe {
            std::ptr::copy_nonoverlapping((ent + 0x40) as *const u8, raw_tf.as_mut_ptr(), 64);
        }
        let Some(tf) = decode_entity_transform(&raw_tf) else {
            continue;
        };
        let dist_sq = if is_player {
            0.0
        } else if have_player_pos {
            let dx = tf.pos[0] - player_pos[0];
            let dy = tf.pos[1] - player_pos[1];
            let dz = tf.pos[2] - player_pos[2];
            pose::rank_distance(dx * dx + dy * dy + dz * dz, unsafe { pose::is_animal(base, ent) })
        } else {
            idx as f32
        };
        out.push(pose::CaptureCandidate {
            stable_id: make_stable_id(ACTOR_PED, idx as u32, f),
            entity_ptr: ent,
            dist_sq,
            is_player,
            is_puppet: false,
        });
    }

    // Also include nearest non-puppet `CVehicle` skeletons so vehicle bones (wheels,
    // doors, steering, suspension) are captured when `XIAOHU_EDITOR_SCENE_POSE=1`.
    // A small +16 m^2 priority bias keeps immediate peds within 4 m ahead of vehicles
    // while still watching the player's own vehicle and nearby traffic within the 32-slot cap.
    if let Some(veh_hdr) = unsafe { read_pool_header(base, VEH_POOL_PTR_RVA, PED_VEH_STRIDE) } {
        let vflags = unsafe {
            std::slice::from_raw_parts(veh_hdr.flags as *const u32, veh_hdr.capacity as usize)
        };
        for (idx, &f) in vflags.iter().enumerate() {
            if (f & veh_hdr.active_mask) != veh_hdr.active_mask {
                continue;
            }
            let ent = veh_hdr.storage + idx * (veh_hdr.stride as usize);
            if puppet_ptrs.contains(&ent) {
                continue;
            }
            let mut raw_tf = [0u8; 64];
            unsafe {
                std::ptr::copy_nonoverlapping((ent + 0x40) as *const u8, raw_tf.as_mut_ptr(), 64);
            }
            let Some(tf) = decode_entity_transform(&raw_tf) else {
                continue;
            };
            let dist_sq = if have_player_pos {
                crowd::dist_sq_3(tf.pos, player_pos) + 16.0
            } else {
                (idx as f32) + 1024.0
            };
            out.push(pose::CaptureCandidate {
                stable_id: make_stable_id(ACTOR_VEHICLE, idx as u32, f),
                entity_ptr: ent,
                dist_sq,
                is_player: false,
                is_puppet: false,
            });
        }
    }
}

/// Strictly read-only search for a live ambient NPC ped's verified 64-bit model hash
/// (`!= player_ped_ptr`, `!= 0`, `(BYTE [mi + 0x99] & 7) == MODEL_KIND_PED`) so the
/// diagnostic probe can exercise 64-bit `CREATE_PED` (`0x04bc8cf0`) alongside `CLONE_PED`.
pub unsafe fn find_sample_npc_ped_model(
    base: usize,
    player_ped_ptr: usize,
    exclude_ptrs: &[usize],
) -> Option<u64> {
    let ped_hdr = unsafe { read_pool_header(base, PED_POOL_PTR_RVA, PED_VEH_STRIDE)? };
    let pflags = unsafe {
        std::slice::from_raw_parts(ped_hdr.flags as *const u32, ped_hdr.capacity as usize)
    };
    let player_mh = if player_ped_ptr != 0 {
        unsafe { natives::entity_model_hash(base, player_ped_ptr) }
    } else {
        0
    };
    for (idx, &f) in pflags.iter().enumerate() {
        if (f & ped_hdr.active_mask) != ped_hdr.active_mask {
            continue;
        }
        let ent = ped_hdr.storage + idx * (ped_hdr.stride as usize);
        if ent == player_ped_ptr || exclude_ptrs.contains(&ent) {
            continue;
        }
        let mh = unsafe { natives::entity_model_hash(base, ent) };
        if mh == 0 || mh == player_mh {
            continue;
        }
        let is_ped = unsafe { natives::model_info_kind_byte_by_hash(base, mh) }
            .is_some_and(|b| natives::model_kind_matches_actor(b, natives::MODEL_KIND_PED));
        if is_ped {
            return Some(mh);
        }
    }
    None
}

/// Gathers a complete read-only `SceneSnapshot` into the next preallocated ring
/// slot on the script tick boundary. All pointers in the returned `SceneSnapshot`
/// reference host-owned memory in `ring` (never title pointers).
pub unsafe fn gather_snapshot(
    ring: &mut SnapshotRing,
    base: usize,
    session_epoch: u64,
    now_ns: u64,
    player_ped_ptr: usize,
    puppet_ptrs: &[usize],
) -> SceneSnapshot {
    let gather_start = std::time::Instant::now();
    let (slot, tick_id) = ring.begin_slot(now_ns);
    let mut flags = 0u32;
    let pose_active = pose::is_installed();

    let calendar = match unsafe { read_calendar(base) } {
        Some(c) => {
            flags |= SNAPSHOT_FLAG_HAS_CALENDAR;
            c
        }
        None => [0i32; 8],
    };

    let (weather_from, weather_to, weather_blend) = match unsafe { read_weather(base) } {
        Some((wf, wt, wb)) => {
            flags |= SNAPSHOT_FLAG_HAS_WEATHER;
            (wf, wt, wb)
        }
        None => (0, 0, 0.0),
    };

    let mut focus_pos = [0.0f32; 3];
    let mut have_focus_pos = false;
    if natives::plausible_ptr(player_ped_ptr) {
        let mut raw_tf = [0u8; 64];
        unsafe {
            std::ptr::copy_nonoverlapping(
                (player_ped_ptr + 0x40) as *const u8,
                raw_tf.as_mut_ptr(),
                64,
            );
        }
        if let Some(tf) = decode_entity_transform(&raw_tf) {
            focus_pos = tf.pos;
            have_focus_pos = true;
        }
    }

    let veh_hdr = unsafe { read_pool_header(base, VEH_POOL_PTR_RVA, PED_VEH_STRIDE) };
    let veh_flags: Option<&[u32]> = veh_hdr.map(|h| unsafe {
        std::slice::from_raw_parts(h.flags as *const u32, h.capacity as usize)
    });

    // Helper: map a `CVehicle*` back to its opaque generation-aware `stable_id` in O(1).
    let veh_ptr_to_stable_id = |veh_ptr: usize| -> u64 {
        let (Some(hdr), Some(vf)) = (veh_hdr, veh_flags) else {
            return 0;
        };
        let Some(off) = veh_ptr.checked_sub(hdr.storage) else {
            return 0;
        };
        let stride = hdr.stride as usize;
        if stride == 0 || off % stride != 0 {
            return 0;
        }
        let idx = off / stride;
        if idx >= vf.len() {
            return 0;
        }
        let f = vf[idx];
        if (f & hdr.active_mask) != hdr.active_mask {
            return 0;
        }
        make_stable_id(ACTOR_VEHICLE, idx as u32, f)
    };

    let mut occupied_veh_ids: Vec<u64> = Vec::new();
    let mut ped_count = 0u32;
    let mut veh_count = 0u32;
    let mut parked_veh_count = 0u16;
    let mut prop_count = 0u16;
    let mut veh_wheels_ok = 0u32;
    let mut veh_bones_ok = 0u32;
    let mut any_paint_ext = false;
    let mut any_wheels = false;

    // Reserve guaranteed headroom for vehicles + nearby props when pools are dense.
    let max_ped_slots = MAX_ENTITIES_PER_SNAPSHOT.saturating_sub(crowd::MAX_PROPS_PER_SNAPSHOT + 96);

    // 1. Walk CPed pool (`0xabb6918`), prioritized by distance to player/camera.
    if let Some(ped_hdr) = unsafe { read_pool_header(base, PED_POOL_PTR_RVA, PED_VEH_STRIDE) } {
        let pflags = unsafe {
            std::slice::from_raw_parts(ped_hdr.flags as *const u32, ped_hdr.capacity as usize)
        };
        let mut ped_cands: Vec<(f32, u32, (usize, u32, SceneTransform))> = Vec::new();
        for (idx, &f) in pflags.iter().enumerate() {
            if (f & ped_hdr.active_mask) != ped_hdr.active_mask {
                continue;
            }
            let ent = ped_hdr.storage + idx * (ped_hdr.stride as usize);
            let mut raw_tf = [0u8; 64];
            unsafe {
                std::ptr::copy_nonoverlapping((ent + 0x40) as *const u8, raw_tf.as_mut_ptr(), 64);
            }
            let Some(transform) = decode_entity_transform(&raw_tf) else {
                continue;
            };
            let d2 = if ent == player_ped_ptr && player_ped_ptr != 0 {
                -1.0
            } else if have_focus_pos {
                crowd::dist_sq_3(transform.pos, focus_pos)
            } else {
                idx as f32
            };
            ped_cands.push((d2, idx as u32, (ent, f, transform)));
        }
        if ped_cands.len() > max_ped_slots {
            flags |= SNAPSHOT_FLAG_TRUNCATED;
        }
        let picked_peds = crowd::select_nearest_indices(&mut ped_cands, max_ped_slots);
        for &(_, idx, (ent, f, transform)) in picked_peds {
            if slot.entities.len() >= MAX_ENTITIES_PER_SNAPSHOT {
                flags |= SNAPSHOT_FLAG_TRUNCATED;
                break;
            }
            let model_hash = unsafe { natives::entity_model_hash(base, ent) };
            let mut entity_flags = 0u32;
            if ent == player_ped_ptr {
                entity_flags |= ENTITY_FLAG_IS_LOCAL_PLAYER;
            }
            if puppet_ptrs.contains(&ent) {
                entity_flags |= ENTITY_FLAG_IS_PUPPET;
            }
            if pose_active && ent != player_ped_ptr && unsafe { pose::is_animal(base, ent) } {
                entity_flags |= ENTITY_FLAG_IS_ANIMAL;
            }
            let mut outfit_opt = unsafe { ped_equipped_clothing(base, ent) };
            // The copy of the player compares the other number (`copy_wears_recorded_outfit`).
            if ent != player_ped_ptr {
                outfit_opt = unsafe { ped_chosen_outfit(base, ent) }.or(outfit_opt);
            }
            let outfit = match outfit_opt {
                Some(id) => {
                    entity_flags |= ENTITY_FLAG_HAS_OUTFIT;
                    id
                }
                None => 0,
            };
            let (parent_id, seat_or_slot) = match unsafe { ped_occupied_vehicle(base, ent) } {
                Some(veh_ptr) => {
                    let pid = veh_ptr_to_stable_id(veh_ptr);
                    if pid != 0 && !occupied_veh_ids.contains(&pid) {
                        occupied_veh_ids.push(pid);
                    }
                    // Read-only seat query (only if ped already has a script handle; zero mutation).
                    let seat = match unsafe { natives::entity_to_handle_readonly(base, ent) } {
                        Some(h) => unsafe {
                            natives::call_native(base, natives::NATIVE_GET_SEAT_PED_IS_IN, &h, 1)[0]
                                as i32
                        },
                        None => -1,
                    };
                    (pid, seat)
                }
                None => (0, -3),
            };
            let stable_id = make_stable_id(ACTOR_PED, idx, f);
            let mut bone_offset = 0u32;
            let mut bone_count = 0u32;
            let mut layout_hash = 0u64;
            if pose_active {
                let remaining =
                    pose::MAX_PEOPLE_BONES_PER_SNAPSHOT.saturating_sub(slot.bones.len());
                let start = slot.bones.len();
                // The pose ring does not follow puppets; without this the actors of a
                // Director take would be written down as stiff figures.
                let joints = if (entity_flags & ENTITY_FLAG_IS_PUPPET) != 0 {
                    unsafe { pose::read_standing_pose(base, ent, &mut slot.bones, remaining) }
                        .map(|cnt| (cnt, 0))
                } else {
                    pose::read_captured_pose(stable_id, &mut slot.bones, remaining)
                        .map(|(cnt, lh, _, _)| (cnt, lh))
                };
                if let Some((cnt, lh)) = joints {
                    bone_offset = start as u32;
                    bone_count = cnt as u32;
                    layout_hash = lh;
                    // Emit Bank 2 (object-space accumulated QTS, `M <= 1024`) without
                    // `HAS_BONES_LOCAL` so LOD-0 player (`M = 817`) fits within the mod's
                    // `<= 1025` playback cap and plays back via `BONES_ACCUM_ONLY`.
                    flags |= SNAPSHOT_FLAG_HAS_BONES_ACCUM | SNAPSHOT_FLAG_HAS_BONE_LAYOUTS;
                } else if remaining < pose::MAX_CAPTURE_QTS_PER_ENTITY && !slot.bones.is_empty() {
                    if let Some(rcu) = pose::rcu()
                        && rcu.ready_capture_rings_count() > 0
                    {
                        flags |= SNAPSHOT_FLAG_TRUNCATED;
                    }
                }
            }
            if pose_active {
                slot.entity_bone_layouts.push(layout_hash);
            }
            if clip_play::enabled() {
                let bones_slice = if bone_count > 0 {
                    &slot.bones[bone_offset as usize..(bone_offset as usize + bone_count as usize)]
                } else {
                    &[]
                };
                unsafe {
                    clip_play::capture_ped(
                        base,
                        now_ns,
                        stable_id,
                        model_hash,
                        outfit,
                        ent == player_ped_ptr,
                        ent,
                        &transform,
                        bones_slice,
                    );
                }
            }
            slot.entities.push(EntitySample {
                stable_id,
                model_hash,
                kind: ACTOR_PED,
                outfit_or_flags: outfit,
                parent_id,
                seat_or_slot,
                bone_count,
                bone_offset,
                entity_flags,
                transform,
            });
            slot.appearances
                .push(appearance::build_ped_appearance(outfit_opt));
            slot.vehicle_paints.push(VehiclePaintExt::default());
            slot.vehicle_wheels.push(VehicleWheelState::default());
            ped_count += 1;
        }
    }

    // 2. Walk CVehicle pool (`0xabbe8c8`) — captures occupied traffic AND unoccupied/parked
    //    vehicles prioritized by distance to player/camera, with full `comp30` paint,
    //    doors, lights, tyres, wheel steer/spin, and optional skeleton bones.
    if let (Some(hdr), Some(vf)) = (veh_hdr, veh_flags) {
        let mut veh_cands: Vec<(f32, u32, (usize, u32, SceneTransform))> = Vec::new();
        for (idx, &f) in vf.iter().enumerate() {
            if (f & hdr.active_mask) != hdr.active_mask {
                continue;
            }
            let ent = hdr.storage + idx * (hdr.stride as usize);
            let mut raw_tf = [0u8; 64];
            unsafe {
                std::ptr::copy_nonoverlapping((ent + 0x40) as *const u8, raw_tf.as_mut_ptr(), 64);
            }
            let Some(transform) = decode_entity_transform(&raw_tf) else {
                continue;
            };
            let stable_id = make_stable_id(ACTOR_VEHICLE, idx as u32, f);
            let d2 = if have_focus_pos {
                let raw_d2 = crowd::dist_sq_3(transform.pos, focus_pos);
                // Keep occupied vehicles slightly ahead of equidistant parked vehicles.
                if occupied_veh_ids.contains(&stable_id) {
                    (raw_d2 - 1.0).max(-0.5)
                } else {
                    raw_d2
                }
            } else {
                idx as f32
            };
            veh_cands.push((d2, idx as u32, (ent, f, transform)));
        }
        let remaining_after_peds = MAX_ENTITIES_PER_SNAPSHOT.saturating_sub(slot.entities.len());
        let veh_budget = remaining_after_peds.saturating_sub(crowd::MAX_PROPS_PER_SNAPSHOT);
        if veh_cands.len() > veh_budget {
            flags |= SNAPSHOT_FLAG_TRUNCATED;
        }
        let picked_vehs = crowd::select_nearest_indices(&mut veh_cands, veh_budget);
        for &(_, idx, (ent, f, transform)) in picked_vehs {
            if slot.entities.len() >= MAX_ENTITIES_PER_SNAPSHOT {
                flags |= SNAPSHOT_FLAG_TRUNCATED;
                break;
            }
            let stable_id = make_stable_id(ACTOR_VEHICLE, idx, f);
            let model_hash = unsafe { natives::entity_model_hash(base, ent) };
            let mut entity_flags = 0u32;
            let is_puppet = puppet_ptrs.contains(&ent);
            if is_puppet {
                entity_flags |= ENTITY_FLAG_IS_PUPPET;
            }
            if !is_puppet && !occupied_veh_ids.contains(&stable_id) {
                parked_veh_count = parked_veh_count.saturating_add(1);
            }

            let (veh_appear, veh_paint) =
                unsafe { appearance::capture_vehicle_appearance_and_paint(base, ent) };
            if (veh_paint.paint_flags & PAINT_EXT_FLAG_HAS_PALETTE) != 0 {
                any_paint_ext = true;
            }
            let veh_wheels = unsafe { crowd::capture_vehicle_wheels(base, ent, &transform.axes) };
            if veh_wheels.wheel_count > 0 {
                any_wheels = true;
                veh_wheels_ok += 1;
            }

            let mut bone_offset = 0u32;
            let mut bone_count = 0u32;
            let mut layout_hash = 0u64;
            if pose_active && !is_puppet {
                let remaining = pose::MAX_BONES_PER_SNAPSHOT.saturating_sub(slot.bones.len());
                let start = slot.bones.len();
                if let Some((cnt, lh, _, _)) =
                    pose::read_captured_pose(stable_id, &mut slot.bones, remaining)
                {
                    bone_offset = start as u32;
                    bone_count = cnt as u32;
                    layout_hash = lh;
                    veh_bones_ok += 1;
                    flags |= SNAPSHOT_FLAG_HAS_BONES_ACCUM | SNAPSHOT_FLAG_HAS_BONE_LAYOUTS;
                }
            }
            if pose_active {
                slot.entity_bone_layouts.push(layout_hash);
            }

            let mut outfit_or_flags = 0u32;
            if (veh_appear.appear_flags & APPEAR_FLAG_HAS_LIGHTS) != 0 {
                entity_flags |= ENTITY_FLAG_HAS_LIGHTS;
                outfit_or_flags = u32::from(veh_appear.lights_byte);
            }
            slot.entities.push(EntitySample {
                stable_id,
                model_hash,
                kind: ACTOR_VEHICLE,
                outfit_or_flags,
                parent_id: 0,
                seat_or_slot: -3,
                bone_count,
                bone_offset,
                entity_flags,
                transform,
            });
            slot.appearances.push(veh_appear);
            slot.vehicle_paints.push(veh_paint);
            slot.vehicle_wheels.push(veh_wheels);
            veh_count += 1;
        }
    }

    // 3. Walk CObject pool (`0xabbe2e8`, stride `0x110`) for nearby props around player/camera.
    let prop_budget = MAX_ENTITIES_PER_SNAPSHOT
        .saturating_sub(slot.entities.len())
        .min(crowd::MAX_PROPS_PER_SNAPSHOT);
    if have_focus_pos && prop_budget > 0 {
        unsafe {
            crowd::collect_nearby_props(
                base,
                focus_pos,
                crowd::PROP_CAPTURE_RADIUS_M,
                prop_budget,
                puppet_ptrs,
                &mut slot.prop_scratch,
            );
        }
        for prop in slot.prop_scratch.drain(..) {
            if pose_active {
                slot.entity_bone_layouts.push(0);
            }
            slot.entities.push(prop);
            slot.appearances.push(EntityAppearance::default());
            slot.vehicle_paints.push(VehiclePaintExt::default());
            slot.vehicle_wheels.push(VehicleWheelState::default());
            prop_count = prop_count.saturating_add(1);
        }
    }

    if !slot.appearances.is_empty() {
        flags |= SNAPSHOT_FLAG_HAS_APPEARANCE;
    }
    if any_paint_ext && slot.vehicle_paints.len() == slot.entities.len() {
        flags |= SNAPSHOT_FLAG_HAS_VEHICLE_PAINT_EXT;
    }
    if any_wheels && slot.vehicle_wheels.len() == slot.entities.len() {
        flags |= SNAPSHOT_FLAG_HAS_VEHICLE_WHEELS;
    }

    let capture_cost_us = gather_start
        .elapsed()
        .as_micros()
        .min(u128::from(u32::MAX)) as u32;
    crowd::record_capture_cost(
        capture_cost_us,
        slot.entities.len() as u32,
        ped_count,
        veh_count,
        u32::from(parked_veh_count),
        u32::from(prop_count),
        veh_wheels_ok,
        veh_bones_ok,
    );

    SceneSnapshot {
        size: size_of::<SceneSnapshot>() as u32,
        flags,
        session_epoch,
        tick_id,
        timestamp_ns: now_ns,
        calendar,
        weather_from,
        weather_to,
        weather_blend,
        entity_count: slot.entities.len() as u32,
        entities: if slot.entities.is_empty() {
            std::ptr::null()
        } else {
            slot.entities.as_ptr()
        },
        bone_count: slot.bones.len() as u32,
        bones: if slot.bones.is_empty() {
            std::ptr::null()
        } else {
            slot.bones.as_ptr()
        },
        entity_bone_layouts: if (flags & SNAPSHOT_FLAG_HAS_BONE_LAYOUTS) != 0
            && slot.entity_bone_layouts.len() == slot.entities.len()
        {
            slot.entity_bone_layouts.as_ptr()
        } else {
            std::ptr::null()
        },
        appearance_count: slot.appearances.len() as u32,
        reserved_appearance: 0,
        appearances: if slot.appearances.is_empty() {
            std::ptr::null()
        } else {
            slot.appearances.as_ptr()
        },
        vehicle_paints: if (flags & SNAPSHOT_FLAG_HAS_VEHICLE_PAINT_EXT) != 0 {
            slot.vehicle_paints.as_ptr()
        } else {
            std::ptr::null()
        },
        vehicle_wheels: if (flags & SNAPSHOT_FLAG_HAS_VEHICLE_WHEELS) != 0 {
            slot.vehicle_wheels.as_ptr()
        } else {
            std::ptr::null()
        },
        capture_cost_us,
        prop_count,
        parked_vehicle_count: parked_veh_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_header_parser_validates_stride_mask_and_bounds() {
        let mut raw = [0u8; 0x34];
        raw[0x00..0x08].copy_from_slice(&0x0000_0200_0000_0000u64.to_le_bytes());
        raw[0x08..0x0C].copy_from_slice(&0x100u32.to_le_bytes());
        raw[0x0C..0x10].copy_from_slice(&256u32.to_le_bytes());
        raw[0x10..0x14].copy_from_slice(&42u32.to_le_bytes());
        raw[0x28..0x30].copy_from_slice(&0x0000_0200_0010_0000u64.to_le_bytes());
        raw[0x30..0x34].copy_from_slice(&0x1ffffu32.to_le_bytes());

        let hdr = parse_pool_header(&raw, 0x100).expect("valid header");
        assert_eq!(hdr.capacity, 256);
        assert_eq!(hdr.active_count, 42);

        // Wrong stride rejected.
        assert!(parse_pool_header(&raw, 0x110).is_none());
        // Bad active_mask rejected.
        raw[0x30..0x34].copy_from_slice(&0xffffu32.to_le_bytes());
        assert!(parse_pool_header(&raw, 0x100).is_none());
        // active_count > capacity rejected.
        raw[0x30..0x34].copy_from_slice(&0x1ffffu32.to_le_bytes());
        raw[0x10..0x14].copy_from_slice(&300u32.to_le_bytes());
        assert!(parse_pool_header(&raw, 0x100).is_none());
    }

    #[test]
    fn entity_transform_unpacks_negative_32m_sectors_and_rejects_nan() {
        let mut raw = [0u8; 64];
        // Identity axes in rows 0, 1, 2 (each 16 bytes).
        raw[0..4].copy_from_slice(&1.0f32.to_le_bytes());
        raw[20..24].copy_from_slice(&1.0f32.to_le_bytes());
        raw[40..44].copy_from_slice(&1.0f32.to_le_bytes());
        // Local pos (-26.5527, -4.0, 18.0) + sectors (-74, -178) => (-2394.5527, -5700.0, 18.0).
        raw[48..52].copy_from_slice(&(-26.5527f32).to_le_bytes());
        raw[52..56].copy_from_slice(&(-4.0f32).to_le_bytes());
        raw[56..60].copy_from_slice(&18.0f32.to_le_bytes());
        raw[60..62].copy_from_slice(&(-74i16).to_le_bytes());
        raw[62..64].copy_from_slice(&(-178i16).to_le_bytes());

        let tf = decode_entity_transform(&raw).expect("valid transform");
        assert!((tf.pos[0] - (-2394.5527)).abs() < 1e-3);
        assert!((tf.pos[1] - (-5700.0)).abs() < 1e-3);
        assert!((tf.pos[2] - 18.0).abs() < 1e-3);

        raw[56..60].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(decode_entity_transform(&raw).is_none());
    }

    #[test]
    fn stable_id_is_generation_aware_and_never_exposes_pointers() {
        let a = make_stable_id(ACTOR_PED, 5, 0x0003_ffff);
        let b = make_stable_id(ACTOR_PED, 5, 0x0005_ffff);
        let c = make_stable_id(ACTOR_VEHICLE, 5, 0x0003_ffff);
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_eq!(a >> 48, u64::from(ACTOR_PED));
        assert_eq!(c >> 48, u64::from(ACTOR_VEHICLE));
    }

    #[test]
    fn snapshot_ring_rate_limits_and_wraps_cleanly() {
        let mut ring = SnapshotRing::new();
        assert!(ring.should_emit(1_000_000, 30));
        let (_, t1) = ring.begin_slot(1_000_000_000);
        assert_eq!(t1, 1);
        // 10 ms later is too soon for 30 Hz (33.3 ms period).
        assert!(!ring.should_emit(1_010_000_000, 30));
        // One frame of 60 a second is too soon as well.
        assert!(!ring.should_emit(1_018_000_000, 30));
        // 35 ms later passes, and so does a frame of 30 a second that comes a little early.
        assert!(ring.should_emit(1_035_000_000, 30));
        assert!(ring.should_emit(1_031_000_000, 30));
        // Uncapped (0 Hz) always emits.
        assert!(ring.should_emit(1_000_000_001, 0));
        for expected in 2..=10 {
            let (_, tid) = ring.begin_slot(1_000_000_000 + expected * 50_000_000);
            assert_eq!(tid, expected);
        }
    }

    #[test]
    fn a_clock_from_another_save_is_told_from_the_scenes_own() {
        // Friday, 28 June 2019, 17:26:36: the title's order, months from 0.
        let written = [5, 28, 5, 2019, 17, 26, 36, 0];
        assert!(clock_is_from_scene(&written, &written));
        let mut on = written;
        (on[5], on[6]) = (29, 2);
        assert!(clock_is_from_scene(&on, &written), "the clock ran for a moment");
        for other in [
            [5, 28, 5, 2019, 17, 10, 0, 0],
            [5, 28, 5, 2019, 18, 26, 36, 0],
            [6, 29, 5, 2019, 17, 26, 36, 0],
            [0, 28, 6, 2019, 17, 26, 36, 0],
        ] {
            assert!(!clock_is_from_scene(&other, &written), "{other:?}");
        }
        assert!(!clock_still_stands(&on, &written), "a game that was read has a clock of its own");
        assert!(clock_still_stands(&written, &written));
        assert!(clock_is_from_scene(&[1, 1, 6, 2019, 0, 1, 0, 0], &[0, 30, 5, 2019, 23, 59, 0, 0]));
        assert!(!clock_is_from_scene(&[1, 1, 6, 2019, 9, 1, 0, 0], &[0, 30, 5, 2019, 23, 59, 0, 0]));
    }

    #[test]
    fn calendar_validator_accepts_plausible_and_rejects_zeros_or_garbage() {
        assert!(valid_calendar(&[2026, 6, 15, 12, 30, 45, 1, 500]));
        assert!(!valid_calendar(&[0; 8]));
        assert!(!valid_calendar(&[2026, 6, 15, 12, 30, 45, 1, 999_999]));
        assert!(!valid_calendar(&[-2, 6, 15, 12, 30, 45, 1, 0]));
    }

    #[test]
    fn the_weather_goes_back_whole_and_nothing_beside_it_is_touched() {
        let before: Vec<u8> = (0..0x100).map(|i| i as u8 ^ 0x5a).collect();
        let mut title = before.clone();
        let base = (title.as_mut_ptr() as usize).wrapping_sub(WEATHER_CYCLE_SHIFT_RVA);
        let hold = unsafe { read_weather_hold(base) };
        // The scene sets its weather, the title counts on in what is not the weather's.
        title.iter_mut().for_each(|b| *b = 0xee);
        unsafe { write_weather_hold(base, &hold, true) };
        let ours = |i: usize| WEATHER_STATE.iter().any(|&(at, len)| (at..at + len).contains(&i));
        for i in 0..title.len() {
            assert_eq!(title[i], if ours(i) { before[i] } else { 0xee }, "byte {i:#x}");
        }
        // What rules the weather, and where the picture reads it, are among them.
        for rva in [
            WEATHER_FROM_IDX_RVA,
            WEATHER_TO_IDX_RVA,
            WEATHER_BLEND_RVA,
            WEATHER_FORCED_IDX_RVA,
            WEATHER_CHANGE_FROM_RVA,
            WEATHER_CHANGE_TO_RVA,
        ] {
            assert!((0..4).all(|i| ours(rva - WEATHER_CYCLE_SHIFT_RVA + i)));
        }
        // Another save keeps its own shift of the cycle.
        title.iter_mut().for_each(|b| *b = 0xee);
        unsafe { write_weather_hold(base, &hold, false) };
        assert!(title[..8].iter().all(|&b| b == 0xee));
        assert_eq!(title[0x8c..0x90], before[0x8c..0x90]);
        // Set free, it has no ruler, and nothing else is touched.
        title.iter_mut().for_each(|b| *b = 0x11);
        unsafe { free_weather(base) };
        assert_eq!(unsafe { read_weather_rule(base) }, [u32::MAX; 3]);
        let freed = |i: usize| i == 0x6c || i == 0x90 || (0x8c..0x90).contains(&i) || (0xa8..0xbc).contains(&i);
        assert!((0..title.len()).all(|i| freed(i) != (title[i] == 0x11)));
    }

    #[test]
    fn weather_hash_catalogue_reads_stride_0x38_skips_zeros_and_respects_capacity() {
        let hashes = [0x1111_2222u32, 0u32, 0x3333_4444, 0x5555_6666, 0x7777_8888];
        let mut raw = vec![0u8; hashes.len() * WEATHER_ENTRY_STRIDE];
        for (i, &h) in hashes.iter().enumerate() {
            let off = i * WEATHER_ENTRY_STRIDE;
            raw[off..off + 4].copy_from_slice(&h.to_le_bytes());
        }
        // Querying total count with no output buffer skips the zero slot -> 4.
        assert_eq!(collect_weather_hashes_from_slice(&raw, hashes.len(), None), 4);
        // Partial capacity copies prefix while still reporting total count.
        let mut small = [0u32; 2];
        assert_eq!(
            collect_weather_hashes_from_slice(&raw, hashes.len(), Some(&mut small)),
            4
        );
        assert_eq!(small, [0x1111_2222, 0x3333_4444]);
        // Full capacity copies all 4 nonzero hashes without touching tail.
        let mut full = [0xDEAD_BEEFu32; 6];
        assert_eq!(
            collect_weather_hashes_from_slice(&raw, hashes.len(), Some(&mut full)),
            4
        );
        assert_eq!(
            &full[..4],
            &[0x1111_2222, 0x3333_4444, 0x5555_6666, 0x7777_8888]
        );
        assert_eq!(full[4], 0xDEAD_BEEF);
    }
}
