//! Read-only entity appearance capture and host-puppet appearance application.
//!
//! Captures without mutating title state (zero Swiss-table allocations):
//! - Vehicle body paint/livery/mods via `paint.rs` (`comp30`, vehicle col `0x1e`,
//!   `0x4e68150`), packed into `EntityAppearance` for v4 backwards compatibility
//! - Vehicle dirt level `[0.0, 1.0]` from vehicle component col `0x16` (`+0xa4`,
//!   matching `0x4ec8c40` / `0x967b90`) with fallback to `[col01 + 0x294]`
//!   (written by `SET_VEHICLE_DIRT_LEVEL` `0x4a92aa0`)
//! - Vehicle door open ratios `[0.0, 1.0]` for doors `0..6` from vehicle component col `15`
//!   (matching `0x4f1bf10` / `0x51f88f0` / `vehicle_reader.cpp`)
//! - Vehicle `vehiclelights` (`0x9a9f9dd0`) per-instance byte from component slot `0x4d`
//!   (matching `0x4db7b80` / `0x252c30` / `vehicle_reader.cpp`)
//! - Vehicle tyre burst bitmask (`0..8`) from vehicle component col `0x32` + `0x66cea50`
//!   + `0x52eb880` / `0x959860` layout (matching `IS_VEHICLE_TYRE_BURST` `0x4a8aaf0`)
//! - Ped `PedClothes` effective outfit ID from ped component col `0x12`
//!
//! Applies appearance to host-owned puppets on the script thread using verified retail
//! setters (`paint::apply_vehicle_paint`, `0x4a92aa0`, `0x4a92e20`/`0x4a92e90`,
//! `0x4a93c10`, `0x4a94f50`/`0x4a94c70`/`0x4a94ce0`, `0x4bda380`).

use xiaohu_core::mod_api::{
    APPEAR_FLAG_HAS_DIRT, APPEAR_FLAG_HAS_DOORS, APPEAR_FLAG_HAS_LIGHTS, APPEAR_FLAG_HAS_PAINT,
    APPEAR_FLAG_HAS_PED_OUTFIT, APPEAR_FLAG_HAS_TYRES, EntityAppearance,
};

use super::{car_doors, car_lights, natives, paint};

/// Vehicle component table globals (shared by `0x4db7a10`, `0x4f1bf10`, `0x4ec8c40`, `0x515d910`, `0x4e68150`).
const VEH_COMP_COLUMNS_RVA: usize = 0x0ABB_DFE4;
const VEH_COMP_INDICES_RVA: usize = 0x0ABB_DFF0;
const VEH_COMP_LAYOUTS_RVA: usize = 0x0ABB_E000;

/// Component pool table base used by `0x4db7b80` (`vehiclelights`, slot `0x4d`).
const COMP_POOL_TABLE_RVA: usize = 0x0ABB_F3B0;
const COMP_POOL_STRIDE: usize = 0x0238;
const VEHICLE_LIGHTS_HASH: u32 = 0x9A9F_9DD0;

/// `CVehicle` component column indices verified in disassembly.
const VEH_COL_DAMAGE: u32 = 1;
const VEH_COL_DOORS: u32 = 15;
const VEH_COL_DIRT: u32 = 0x16;
pub(super) const VEH_COL_WHEELS: u32 = 0x32;

/// Dirt level float offset on `CVehicleDamage` (`col 1`, written by `SET_VEHICLE_DIRT_LEVEL` `0x4a92aa0`).
const DAMAGE_DIRT_LEVEL_OFF: usize = 0x0294;

/// Retail wheel-index-to-part-ID lookup table read by `IS_VEHICLE_TYRE_BURST` (`0x4aa6bdd`).
const WHEEL_PART_ID_TABLE_RVA: usize = 0x066C_EA50;
/// Retail intact tyre threshold (`*(f32*)(0x6159c28) == 1000.0f` in `0x4aa6c16`).
const TYRE_INTACT_THRESHOLD: f32 = 1000.0;

pub const MAX_DOORS: usize = 6;
pub const MAX_TYRES: usize = 8;

/// Validates an incoming `EntityAppearance` from a mod before staging.
pub fn validate_appearance(a: &EntityAppearance) -> bool {
    if (a.appear_flags & APPEAR_FLAG_HAS_DIRT) != 0
        && (!a.dirt_level.is_finite() || !(0.0..=1.0).contains(&a.dirt_level))
    {
        return false;
    }
    if (a.appear_flags & APPEAR_FLAG_HAS_DOORS) != 0 {
        for i in 0..MAX_DOORS {
            if (a.door_present_mask & (1u8 << i)) != 0 {
                let r = a.door_open_ratios[i];
                if !r.is_finite() || !(0.0..=1.0).contains(&r) {
                    return false;
                }
            }
        }
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorAction {
    Open(u32),
    Shut(u32),
}

/// Computes deterministic door open/shut commands from `appear`.
pub fn plan_door_actions(appear: &EntityAppearance) -> Vec<DoorAction> {
    let mut out = Vec::new();
    if (appear.appear_flags & APPEAR_FLAG_HAS_DOORS) == 0 {
        return out;
    }
    for i in 0..MAX_DOORS {
        if (appear.door_present_mask & (1u8 << i)) == 0 {
            continue;
        }
        let ratio = appear.door_open_ratios[i];
        if !ratio.is_finite() {
            continue;
        }
        if ratio >= 0.5 {
            out.push(DoorAction::Open(i as u32));
        } else {
            out.push(DoorAction::Shut(i as u32));
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TyreAction {
    Burst(u32),
    Fix(u32),
}

/// Computes minimal burst/fix transitions comparing `prev_flags` -> `next_flags`.
pub fn plan_tyre_actions(prev_flags: u32, next_flags: u32) -> Vec<TyreAction> {
    let mut out = Vec::new();
    for i in 0..MAX_TYRES {
        let bit = 1u32 << i;
        let was = (prev_flags & bit) != 0;
        let want = (next_flags & bit) != 0;
        if want && !was {
            out.push(TyreAction::Burst(i as u32));
        } else if !want && was {
            out.push(TyreAction::Fix(i as u32));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Read-only title memory lookups (zero mutation)
// ---------------------------------------------------------------------------

/// Resolves a vehicle component record in the `0xabbdfe4`/`0xabbdff0`/`0xabbe000`
/// table (shared formula of `0x4db7a10`, `0x4f1bf10`, `0x4ec8c40`, `0x515d910`, `0x4e68150`).
pub(super) unsafe fn lookup_veh_component(
    base: usize,
    veh_ent: usize,
    column: u32,
    min_stride: usize,
) -> Option<usize> {
    if !natives::plausible_ptr(veh_ent) {
        return None;
    }
    let id = unsafe { natives::read_u32(veh_ent + 0x9C) };
    if (id & 0x003E_0000) != 0x0004_0000 {
        return None;
    }
    let columns = unsafe { natives::read_u32(base + VEH_COMP_COLUMNS_RVA) };
    if columns <= column {
        return None;
    }
    let indices = unsafe { natives::read_u64(base + VEH_COMP_INDICES_RVA) as usize };
    let layouts = unsafe { natives::read_u64(base + VEH_COMP_LAYOUTS_RVA) as usize };
    if !natives::plausible_ptr(indices) || !natives::plausible_ptr(layouts) {
        return None;
    }
    let cell = u64::from(id & 0x1FFFF) * u64::from(columns) + u64::from(column);
    if cell > u64::from(u32::MAX) {
        return None;
    }
    let slot = unsafe { *((indices + (cell as usize) * 2) as *const u16) };
    if slot == 0xFFFF {
        return None;
    }
    let layout_off = (column as usize) * 16;
    let storage = unsafe { natives::read_u64(layouts + layout_off) as usize };
    let stride = unsafe { natives::read_u64(layouts + layout_off + 8) as usize };
    if !natives::plausible_ptr(storage) || stride < min_stride {
        return None;
    }
    storage.checked_add(usize::from(slot).checked_mul(stride)?)
}

/// Locates the per-instance `vehiclelights` (`0x9a9f9dd0`) record entry pointer
/// via `0xabbf3b0` slot `0x4d` (matching `0x4db7b80` / `0x252c30` / `vehicle_reader.cpp`).
unsafe fn locate_vehicle_lights_entry(base: usize, veh_ent: usize) -> Option<usize> {
    if !natives::plausible_ptr(veh_ent) {
        return None;
    }
    let kind = unsafe { natives::read_u8(veh_ent + 0x30) };
    if (kind & 0xFE) != 2 {
        return None;
    }
    let id = unsafe { natives::read_u32(veh_ent + 0x9C) };
    let pool_idx = ((id >> 17) & 31) as usize;
    let pool_off = COMP_POOL_TABLE_RVA + COMP_POOL_STRIDE * pool_idx;
    let columns = unsafe { natives::read_u32(base + pool_off + 0x14) };
    let column = unsafe { natives::read_u8(base + pool_off + 0x4D) };
    if columns == 0 || column == 0xFF || u32::from(column) >= columns {
        return None;
    }
    let indices = unsafe { natives::read_u64(base + pool_off + 0x20) as usize };
    let layouts = unsafe { natives::read_u64(base + pool_off + 0x30) as usize };
    if !natives::plausible_ptr(indices) || !natives::plausible_ptr(layouts) {
        return None;
    }
    let cell = u64::from(id & 0x1FFFF) * u64::from(columns) + u64::from(column);
    if cell > u64::from(u32::MAX) {
        return None;
    }
    let slot = unsafe { *((indices + (cell as usize) * 2) as *const u16) };
    if slot == 0xFFFF {
        return None;
    }
    let col_off = usize::from(column) * 16;
    let storage = unsafe { natives::read_u64(layouts + col_off) as usize };
    let stride = unsafe { natives::read_u64(layouts + col_off + 8) as usize };
    if !natives::plausible_ptr(storage) || stride < 0x168 {
        return None;
    }
    let owner = storage.checked_add(usize::from(slot).checked_mul(stride)?)?;
    let count = unsafe { natives::read_u32(owner + 0x15C) } as usize;
    if count == 0 || count > 4096 {
        return None;
    }
    let entries = unsafe { natives::read_u64(owner + 0x160) as usize };
    if !natives::plausible_ptr(entries) {
        return None;
    }
    for i in 0..count {
        let entry = unsafe { natives::read_u64(entries + i * 8) as usize };
        if !natives::plausible_ptr(entry) {
            continue;
        }
        let hash = unsafe { natives::read_u32(entry + 0x08) };
        if hash == VEHICLE_LIGHTS_HASH {
            return Some(entry);
        }
    }
    None
}

/// Strictly read-only ped appearance capture (populates `ped_outfit_id`).
pub fn build_ped_appearance(outfit: Option<u32>) -> EntityAppearance {
    let mut a = EntityAppearance::default();
    if let Some(id) = outfit
        && id != 0
    {
        a.appear_flags |= APPEAR_FLAG_HAS_PED_OUTFIT;
        a.ped_outfit_id = id;
    }
    a
}

/// Strictly read-only vehicle appearance capture from retail component tables.
/// Returns both legacy `EntityAppearance` (populated with real `comp30` paint bytes)
/// and the full `VehiclePaintExt`.
pub unsafe fn capture_vehicle_appearance_and_paint(
    base: usize,
    veh_ent: usize,
) -> (EntityAppearance, xiaohu_core::mod_api::VehiclePaintExt) {
    let mut out = EntityAppearance::default();
    let mut paint_ext = xiaohu_core::mod_api::VehiclePaintExt::default();
    if base == 0 || !natives::plausible_ptr(veh_ent) {
        return (out, paint_ext);
    }

    // 1. Real vehicle paint from `comp30` (`0x4e68150`, col `0x1e`), packed into
    //    `EntityAppearance` for v4 backwards compatibility AND returned losslessly.
    paint_ext = unsafe { paint::capture_vehicle_paint(base, veh_ent) };
    paint::pack_paint_into_legacy_appearance(&paint_ext, &mut out);

    // 2. Dirt level (`0x4ec8c40` col `0x16` -> `[+0xa4]`, fallback `[col01 + 0x294]`).
    if let Some(dirt_comp) = unsafe { lookup_veh_component(base, veh_ent, VEH_COL_DIRT, 0xB0) } {
        let dirt = f32::from_bits(unsafe { natives::read_u32(dirt_comp + 0xA4) });
        if dirt.is_finite() {
            out.dirt_level = dirt.clamp(0.0, 1.0);
            out.appear_flags |= APPEAR_FLAG_HAS_DIRT;
        }
    } else if let Some(dmg_comp) =
        unsafe { lookup_veh_component(base, veh_ent, VEH_COL_DAMAGE, DAMAGE_DIRT_LEVEL_OFF + 4) }
    {
        let dirt = f32::from_bits(unsafe { natives::read_u32(dmg_comp + DAMAGE_DIRT_LEVEL_OFF) });
        if dirt.is_finite() {
            out.dirt_level = dirt.clamp(0.0, 1.0);
            out.appear_flags |= APPEAR_FLAG_HAS_DIRT;
        }
    }

    // 3. Door open ratios (`0x4f1bf10` col 15 -> `[+0x30]` records of 0xc0 bytes,
    //    script key at `+0x60`, state ptr at `+0x08`, ratio float at `state + 0x08`).
    let subtype = unsafe { natives::read_u8(veh_ent + 0xFA) };
    if subtype <= 14
        && (0x707Fu32 & (1u32 << subtype)) != 0
        && let Some(door_comp) = unsafe { lookup_veh_component(base, veh_ent, VEH_COL_DOORS, 0x38) }
    {
        let count = unsafe { natives::read_u32(door_comp + 0x24) as i32 };
        let records = unsafe { natives::read_u64(door_comp + 0x30) as usize };
        if (1..=256).contains(&count) && natives::plausible_ptr(records) {
            for i in 0..(count as usize) {
                let rec = records + i * 0xC0;
                let door_id = unsafe { natives::read_u32(rec + 0x60) as i32 };
                if !(0..(MAX_DOORS as i32)).contains(&door_id) {
                    continue;
                }
                let state = unsafe { natives::read_u64(rec + 0x08) as usize };
                if !natives::plausible_ptr(state) {
                    continue;
                }
                let ratio = f32::from_bits(unsafe { natives::read_u32(state + 0x08) });
                if ratio.is_finite() {
                    let idx = door_id as usize;
                    out.door_open_ratios[idx] = ratio.clamp(0.0, 1.0);
                    out.door_present_mask |= 1u8 << idx;
                }
            }
            if out.door_present_mask != 0 {
                out.appear_flags |= APPEAR_FLAG_HAS_DOORS;
            }
        }
    }

    // 4. Per-instance `vehiclelights` byte (`0x9a9f9dd0`, `[entry + 0x18]`).
    if let Some(entry) = unsafe { locate_vehicle_lights_entry(base, veh_ent) } {
        out.lights_byte = unsafe { natives::read_u8(entry + 0x18) };
        out.appear_flags |= APPEAR_FLAG_HAS_LIGHTS;
    }

    // 4b. Which groups of lights burn, where a person has its outfit.
    out.ped_outfit_id = unsafe { car_lights::burning(base, veh_ent) };

    // 5. Tyre burst flags (`0x515d910` col `0x32` + `0x66cea50` + `0x52eb880` + `0x959860`).
    if subtype <= 8
        && let Some(wheel_comp) =
            unsafe { lookup_veh_component(base, veh_ent, VEH_COL_WHEELS, 0xE0) }
    {
        let wheels_arr = unsafe { natives::read_u64(wheel_comp + 0x98) as usize };
        let wheel_count = unsafe { natives::read_u32(wheel_comp + 0x94) as usize };
        if natives::plausible_ptr(wheels_arr) && wheel_count <= 32 {
            let mut burst_mask = 0u32;
            for wheel_idx in 0..MAX_TYRES {
                let part_id = unsafe { natives::read_u32(base + WHEEL_PART_ID_TABLE_RVA + wheel_idx * 4) };
                let Some(rel) = part_id.checked_sub(0x1E) else {
                    continue;
                };
                if rel > 0x15 {
                    continue;
                }
                let slot_b = unsafe { natives::read_u8(wheel_comp + 0xC8 + (rel as usize)) } as usize;
                if slot_b == 0xFF || slot_b >= wheel_count {
                    continue;
                }
                let wheel = unsafe { natives::read_u64(wheels_arr + slot_b * 8) as usize };
                if !natives::plausible_ptr(wheel) {
                    continue;
                }
                let health_obj = unsafe { natives::read_u64(wheel + 0x12E8) as usize };
                if !natives::plausible_ptr(health_obj) {
                    continue;
                }
                let mut max_ptr = unsafe { natives::read_u64(health_obj + 0x08) as usize };
                if max_ptr == 0 {
                    let base_obj = unsafe { natives::read_u64(health_obj) as usize };
                    if !natives::plausible_ptr(base_obj) {
                        continue;
                    }
                    let inner = unsafe { natives::read_u64(base_obj + 0x10) as usize };
                    if !natives::plausible_ptr(inner) {
                        continue;
                    }
                    max_ptr = inner + 0x08;
                }
                if !natives::plausible_ptr(max_ptr) {
                    continue;
                }
                let max_hp = f32::from_bits(unsafe { natives::read_u32(max_ptr) });
                let dmg = f32::from_bits(unsafe { natives::read_u32(health_obj + 0x10) });
                let hp = max_hp - dmg;
                if hp.is_finite() && hp < TYRE_INTACT_THRESHOLD {
                    burst_mask |= 1u32 << wheel_idx;
                }
            }
            out.tyre_burst_flags = burst_mask;
            out.appear_flags |= APPEAR_FLAG_HAS_TYRES;
        }
    }

    (out, paint_ext)
}

/// Convenience wrapper returning only `EntityAppearance` (still populated from real `comp30` paint).
pub unsafe fn capture_vehicle_appearance(base: usize, veh_ent: usize) -> EntityAppearance {
    unsafe { capture_vehicle_appearance_and_paint(base, veh_ent).0 }
}

// ---------------------------------------------------------------------------
// Host puppet appearance application (runs on locked script thread)
// ---------------------------------------------------------------------------

/// Applies `appear` to a host-owned ped puppet via `SET_PED_OUTFIT` (`0x4bda380`).
pub unsafe fn apply_ped_appearance(
    base: usize,
    handle: natives::EntityHandle,
    appear: &EntityAppearance,
) {
    if natives::is_null_handle(handle) {
        return;
    }
    if (appear.appear_flags & APPEAR_FLAG_HAS_PED_OUTFIT) != 0 && appear.ped_outfit_id != 0 {
        unsafe {
            natives::call_native(
                base,
                natives::NATIVE_SET_PED_OUTFIT,
                &[handle[0], handle[1], u64::from(appear.ped_outfit_id)],
                0,
            );
        }
    }
}

/// Applies `appear` (paint, dirt, doors, lights, tyres) to a host-owned vehicle puppet.
/// Returns `true` if one or more deferred `SET_VEHICLE_TYRE_BURST` jobs were queued
/// (in which case `SET_ENTITY_INVINCIBLE(handle, 0)` was cleared so `0x5419a0`'s
/// bit-4 invincibility guard does not drop the deferred `0x2e5b80 -> 0x24f73a0`
/// damage event, and the caller must re-arm invincibility after a few ticks).
pub unsafe fn apply_vehicle_appearance(
    base: usize,
    handle: natives::EntityHandle,
    veh_ent: usize,
    appear: &EntityAppearance,
    prev: Option<&EntityAppearance>,
) -> bool {
    if natives::is_null_handle(handle) {
        return false;
    }

    // 1. Dirt (`SET_VEHICLE_DIRT_LEVEL` `0x4a92aa0`) and real `comp30` paint
    //    (legacy `EntityAppearance` bridge when `APPEAR_FLAG_HAS_PAINT` is set;
    //    never writes `CVehicleDamage` col 1 `+0x278..+0x287`).
    // What is as it was last time is left alone: this is called whenever a light goes on.
    let same = |what: u32| prev.filter(|p| p.appear_flags & appear.appear_flags & what != 0);
    if (appear.appear_flags & APPEAR_FLAG_HAS_DIRT) != 0
        && appear.dirt_level.is_finite()
        && same(APPEAR_FLAG_HAS_DIRT).is_none_or(|p| (p.dirt_level - appear.dirt_level).abs() > 0.004)
    {
        let dirt = appear.dirt_level.clamp(0.0, 1.0);
        unsafe {
            natives::call_native(
                base,
                natives::NATIVE_SET_VEHICLE_DIRT_LEVEL,
                &[handle[0], handle[1], u64::from(dirt.to_bits())],
                0,
            );
        }
    }
    if (appear.appear_flags & APPEAR_FLAG_HAS_PAINT) != 0
        && same(APPEAR_FLAG_HAS_PAINT).is_none_or(|p| {
            (p.primary_color, p.secondary_color, p.custom_color_rgba)
                != (appear.primary_color, appear.secondary_color, appear.custom_color_rgba)
        })
        && let Some(legacy_paint) = paint::unpack_legacy_appearance_to_paint(appear)
    {
        unsafe {
            paint::apply_vehicle_paint(base, handle, veh_ent, &legacy_paint);
        }
    }

    // 2. Doors (`SET_VEHICLE_DOOR_OPEN` `0x4a92e20`, `SET_VEHICLE_DOOR_SHUT` `0x4a92e90`).
    let before = prev.map(plan_door_actions).unwrap_or_default();
    for action in plan_door_actions(appear) {
        if car_doors::is_on() || before.contains(&action) {
            continue;
        }
        match action {
            DoorAction::Open(door_id) => unsafe {
                natives::call_native(
                    base,
                    natives::NATIVE_SET_VEHICLE_DOOR_OPEN,
                    &[handle[0], handle[1], u64::from(door_id), 0, 1],
                    0,
                );
            },
            DoorAction::Shut(door_id) => unsafe {
                natives::call_native(
                    base,
                    natives::NATIVE_SET_VEHICLE_DOOR_SHUT,
                    &[handle[0], handle[1], u64::from(door_id), 1],
                    0,
                );
            },
        }
    }

    // 3. Lights (`SET_VEHICLE_LIGHTS` `0x4a93c10` + puppet per-instance `vehiclelights` byte).
    //    With `car_lights` its groups are asked for one by one; a 0 here says nothing of them.
    if (appear.appear_flags & APPEAR_FLAG_HAS_LIGHTS) != 0
        && (!car_lights::is_on() || appear.lights_byte != 0)
    {
        let mode = if appear.lights_byte != 0 { 2u64 } else { 1u64 };
        unsafe {
            natives::call_native(
                base,
                natives::NATIVE_SET_VEHICLE_LIGHTS,
                &[handle[0], handle[1], mode],
                0,
            );
        }
        if let Some(entry) = unsafe { locate_vehicle_lights_entry(base, veh_ent) } {
            unsafe { *((entry + 0x18) as *mut u8) = appear.lights_byte };
        }
    }

    // 4. Tyres (`SET_VEHICLE_TYRES_CAN_BURST` `0x4a94f50`, `BURST` `0x4a94c70`, `FIXED` `0x4a94ce0`).
    let mut burst_queued = false;
    if (appear.appear_flags & APPEAR_FLAG_HAS_TYRES) != 0 {
        let prev_flags = prev.map_or(0, |p| p.tyre_burst_flags);
        let actions = plan_tyre_actions(prev_flags, appear.tyre_burst_flags);
        if !actions.is_empty() {
            let needs_vuln = actions_require_vulnerability(&actions);
            unsafe {
                if needs_vuln {
                    // `[C]` `0x5419a0` checks bit 4 of `[comp + 0x10] | [comp + 0x14]`
                    // (written by `SET_ENTITY_INVINCIBLE` -> `0x3dd960(comp, 4, 1)`) and
                    // drops deferred `SET_VEHICLE_TYRE_BURST` jobs when invincible.
                    natives::call_native(
                        base,
                        natives::NATIVE_SET_ENTITY_INVINCIBLE,
                        &[handle[0], handle[1], 0],
                        0,
                    );
                }
                natives::call_native(
                    base,
                    natives::NATIVE_SET_VEHICLE_TYRES_CAN_BURST,
                    &[handle[0], handle[1], 1],
                    0,
                );
            }
            for action in actions {
                match action {
                    TyreAction::Burst(wheel_idx) => unsafe {
                        burst_queued = true;
                        natives::call_native(
                            base,
                            natives::NATIVE_SET_VEHICLE_TYRE_BURST,
                            &[
                                handle[0],
                                handle[1],
                                u64::from(wheel_idx),
                                1,
                                u64::from(TYRE_INTACT_THRESHOLD.to_bits()),
                            ],
                            0,
                        );
                    },
                    TyreAction::Fix(wheel_idx) => unsafe {
                        natives::call_native(
                            base,
                            natives::NATIVE_SET_VEHICLE_TYRE_FIXED,
                            &[handle[0], handle[1], u64::from(wheel_idx)],
                            0,
                        );
                    },
                }
            }
        }
    }
    burst_queued
}

/// Returns `true` if `actions` includes any deferred tyre-burst damage command that
/// requires temporarily clearing `SET_ENTITY_INVINCIBLE` (`0x5419a0` bit-4 check).
#[inline]
pub fn actions_require_vulnerability(actions: &[TyreAction]) -> bool {
    actions.iter().any(|a| matches!(a, TyreAction::Burst(_)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_appearance_paint_bridge_preserves_non_paint_fields() {
        let mut appear = EntityAppearance {
            appear_flags: APPEAR_FLAG_HAS_DIRT | APPEAR_FLAG_HAS_LIGHTS,
            lights_byte: 0x03,
            dirt_level: 0.42,
            ..EntityAppearance::default()
        };
        let ext = xiaohu_core::mod_api::VehiclePaintExt {
            paint_flags: xiaohu_core::mod_api::PAINT_EXT_FLAG_HAS_PALETTE
                | xiaohu_core::mod_api::PAINT_EXT_FLAG_HAS_SEED,
            color_combo_idx: 11,
            paint_byte0: 4,
            paint_byte2: 2,
            livery_index: 1,
            entity_seed: 0x2468,
            ..Default::default()
        };
        paint::pack_paint_into_legacy_appearance(&ext, &mut appear);
        assert_ne!(appear.appear_flags & APPEAR_FLAG_HAS_PAINT, 0);
        assert_eq!(appear.primary_color, 11);
        assert_eq!(appear.secondary_color, 4);
        assert_eq!(appear.lights_byte, 0x03);
        assert!((appear.dirt_level - 0.42).abs() < 1e-6);

        let decoded = paint::unpack_legacy_appearance_to_paint(&appear).unwrap();
        assert_eq!(decoded.color_combo_idx, 11);
        assert_eq!(decoded.paint_byte0, 4);
        assert_eq!(decoded.paint_byte2, 2);
        assert_eq!(decoded.livery_index, 1);
        assert_eq!(decoded.entity_seed, 0x2468);
    }

    #[test]
    fn appearance_validation_and_door_tyre_action_planners() {
        let mut a = EntityAppearance {
            appear_flags: APPEAR_FLAG_HAS_DIRT | APPEAR_FLAG_HAS_DOORS | APPEAR_FLAG_HAS_TYRES,
            dirt_level: 0.5,
            door_present_mask: 0b00_0101,
            door_open_ratios: [0.9, 0.0, 0.1, 0.0, 0.0, 0.0],
            tyre_burst_flags: 0b0001_0001,
            ..EntityAppearance::default()
        };
        assert!(validate_appearance(&a));
        assert_eq!(
            plan_door_actions(&a),
            vec![DoorAction::Open(0), DoorAction::Shut(2)]
        );
        assert_eq!(
            plan_tyre_actions(0b0000_0010, a.tyre_burst_flags),
            vec![TyreAction::Burst(0), TyreAction::Fix(1), TyreAction::Burst(4)]
        );
        assert!(actions_require_vulnerability(&[TyreAction::Burst(0)]));
        assert!(actions_require_vulnerability(&[
            TyreAction::Fix(1),
            TyreAction::Burst(4)
        ]));
        assert!(!actions_require_vulnerability(&[TyreAction::Fix(0)]));
        assert!(!actions_require_vulnerability(&[]));

        a.dirt_level = f32::NAN;
        assert!(!validate_appearance(&a));
        a.dirt_level = 1.5;
        assert!(!validate_appearance(&a));
        a.dirt_level = 0.25;
        a.door_open_ratios[0] = -0.1;
        assert!(!validate_appearance(&a));
    }

    #[test]
    fn ped_appearance_builder_sets_outfit_flag_only_when_nonzero() {
        let none = build_ped_appearance(None);
        assert_eq!(none.appear_flags, 0);
        let zero = build_ped_appearance(Some(0));
        assert_eq!(zero.appear_flags, 0);
        let valid = build_ped_appearance(Some(0x1234_5678));
        assert_eq!(valid.appear_flags, APPEAR_FLAG_HAS_PED_OUTFIT);
        assert_eq!(valid.ped_outfit_id, 0x1234_5678);
    }
}
