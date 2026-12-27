//! Read-only retail vehicle paint/customization capture and host-puppet application.
//!
//! Disassembly of retail build 1.0.2.1 (`xiaohu-image-b99f876b74d4a77f.dll`) proved that
//! vehicle component column `1` (`0x4db7a10`, `[+0x278..+0x29b]`) is `CVehicleDamage`
//! (boolean damage flags + deformation scale + dirt at `+0x294`), NOT paint.
//!
//! Real vehicle body paint, material tint, livery, presets, and mods live on:
//! - Vehicle component column `0x1E` (`30`, accessor `0x4e68150`, `comp30`):
//!   - `[comp30 + 0x20]` -> `[+0x10]` -> `[+0x20]` (`u16`): valid colour-combo count (`0x3770870`)
//!   - `[comp30 + 0x2c]` (`u32`): variation RNG seed (`0x09ae870` / `0x4a4ea0`)
//!   - `[comp30 + 0x34..+0x4f]` (`f32`, `[f32; 3]`, `[f32; 3]`): material tint scalar & vecs (`0x082d160`, recomputed by `0x1095c70`)
//!   - `[comp30 + 0x60]` (`u8`): paint/tint layer byte 0 (`0x04a4f20` -> `0x13f50f0`)
//!   - `[comp30 + 0x61]` (`u8`): primary body colour-combo palette index (`0x04a4f30` / `0x1a1fe50` -> `0x13f50f0`)
//!   - `[comp30 + 0x62]` (`u8`): livery/tag colour byte 2 (`0x09ae7d0` -> `0x13f50f0`)
//!   - `[comp30 + 0x64]` (`u32`): **per-vehicle allocated GPU palette pool slot handle** in
//!     `QWORD [0x14908eff0]` (stride `0x30`, occupied byte `+0x18`, allocated round-robin by
//!     `0x0d1d020` when `-1`). Two live vehicles NEVER share a slot handle; `0x06764c0(comp30)`
//!     rebuilds the GPU colour data in place inside the vehicle's own slot (`0x51c39a0 -> 0x300240
//!     -> 0x082c960 -> 0x5516c80 -> 0x0bc0380 -> 0x3775b90 -> 0x082d160`).
//!   - `[comp30 + 0x68..+0x167]` (`[u8; 256]`): resolved material palette map copied from
//!     `temp_buf + 0xe00` by `0x3775b90` during GPU palette upload.
//!   - `[comp30 + 0x169]` (`u8`): palette-built flag written to `1` by `0x082d07a`.
//!   - `[comp30 + 0x2e0]` (`u32`): kit/variation hash (`0x4a829c0`)
//!   - `[comp30 + 0x2e4]` (`u32`): active preset hash (`0x4a7e950` -> `0x4abd8e0`)
//!   - `[comp30 + 0x304]` (`u32`), `[comp30 + 0x308]` (`Item**`, `[item + 0x20]` = `u32` mod hash)
//!   - `[comp30 + 0x4e9]` (`u8`): dirty bit `0x20` set by `0x06764c0(comp30)` + `vtable+0x20`,
//!     cleared by `0x300347` (`and BYTE PTR [comp30+0x4e9], 0x9f`) once rebuilt.
//!   - `[comp30 + 0x518]` (`i8`), `[comp30 + 0x51c]` (`f32`): livery index & blend (`0x4a93df0`)
//! - Vehicle component column `0x0D` (`13`, accessor `0x4db6340`, `comp13`):
//!   - `[comp13 + 0x140]` (`u32`): spawn preset hash fallback (`0x4a85680`)
//! - `[veh + 0xf8]` (`u16`): entity variation seed (`0x09ae870`)

use xiaohu_core::mod_api::{
    APPEAR_FLAG_HAS_PAINT, EntityAppearance, PAINT_EXT_FLAG_HAS_LIVERY, PAINT_EXT_FLAG_HAS_MODS,
    PAINT_EXT_FLAG_HAS_PALETTE, PAINT_EXT_FLAG_HAS_PRESET, PAINT_EXT_FLAG_HAS_SEED,
    PAINT_EXT_FLAG_HAS_TINT_VECS, VEHICLE_PAINT_MAX_MODS, VehiclePaintExt,
};

use super::{appearance, natives};

/// Vehicle component columns verified in retail 1.0.2.1 disassembly.
pub const VEH_COL_PRESET_STATE: u32 = 0x0D;
pub const VEH_COL_PAINT_MODS: u32 = 0x1E;

/// Entity-level offsets on `CVehicle` (`fwEntity`).
const VEH_MODEL_INFO_OFF: usize = 0x0020;
const VEH_ENTITY_SEED_OFF: usize = 0x00F8;
const MODEL_INFO_PALETTE_OWNER_OFF: usize = 0x0140;

/// Offsets on `comp13` (`0x4db6340`, col `0x0D`).
const COMP13_SPAWN_PRESET_OFF: usize = 0x0140;
const COMP13_MIN_STRIDE: usize = 0x0148;

/// Offsets on `comp30` (`0x4e68150`, col `0x1E`).
const COMP30_PALETTE_OWNER_OFF: usize = 0x0020;
const COMP30_VARIATION_SEED_OFF: usize = 0x002C;
const COMP30_TINT_SCALAR_OFF: usize = 0x0034;
const COMP30_TINT_VEC_A_OFF: usize = 0x0038;
const COMP30_TINT_VEC_B_OFF: usize = 0x0044;
const COMP30_PAINT_BYTE0_OFF: usize = 0x0060;
const COMP30_COLOR_COMBO_OFF: usize = 0x0061;
const COMP30_PAINT_BYTE2_OFF: usize = 0x0062;
const COMP30_PALETTE_ROW_OFF: usize = 0x0064;
const COMP30_MATERIAL_MAP_OFF: usize = 0x0068;
const COMP30_MATERIAL_MAP_LEN: usize = 0x0100;
const COMP30_PALETTE_BUILT_OFF: usize = 0x0169;
const COMP30_KIT_HASH_OFF: usize = 0x02E0;
const COMP30_PRESET_HASH_OFF: usize = 0x02E4;
const COMP30_MOD_COUNT_OFF: usize = 0x0304;
const COMP30_MOD_ITEMS_OFF: usize = 0x0308;
const COMP30_DIRTY_FLAGS_OFF: usize = 0x04E9;
const COMP30_DIRTY_REBUILD_BIT: u8 = 0x20;
const COMP30_LIVERY_INDEX_OFF: usize = 0x0518;
const COMP30_LIVERY_BLEND_OFF: usize = 0x051C;
pub const COMP30_MIN_STRIDE: usize = 0x0520;

const MOD_ITEM_HASH_OFF: usize = 0x0020;
pub const MAX_MOD_SCAN_COUNT: usize = 128;

/// Retail paint dirty/rebuild trigger `void MarkVehiclePaintDirty(void* comp30)`:
/// `or BYTE PTR [rcx + 0x4e9], 0x20; jmp QWORD PTR [[rcx] + 0x20]`.
pub const FN_MARK_VEHICLE_PAINT_DIRTY: usize = 0x0067_64C0;

/// Validates an incoming `VehiclePaintExt` from a mod before staging.
pub fn validate_vehicle_paint(p: &VehiclePaintExt) -> bool {
    if usize::from(p.mod_count) > VEHICLE_PAINT_MAX_MODS {
        return false;
    }
    if (p.paint_flags & PAINT_EXT_FLAG_HAS_TINT_VECS) != 0 {
        if !p.tint_scalar.is_finite()
            || !p.tint_vec_a.iter().all(|v| v.is_finite())
            || !p.tint_vec_b.iter().all(|v| v.is_finite())
        {
            return false;
        }
    }
    if (p.paint_flags & PAINT_EXT_FLAG_HAS_LIVERY) != 0 && !p.livery_blend.is_finite() {
        return false;
    }
    true
}

/// Packs core `VehiclePaintExt` fields into the backwards-compatible `EntityAppearance`
/// fields so existing v4 mods calling only `puppet_set_appearance` still reproduce body
/// colour accurately.
pub fn pack_paint_into_legacy_appearance(paint: &VehiclePaintExt, appear: &mut EntityAppearance) {
    if (paint.paint_flags & PAINT_EXT_FLAG_HAS_PALETTE) == 0 {
        return;
    }
    appear.appear_flags |= APPEAR_FLAG_HAS_PAINT;
    appear.primary_color = paint.color_combo_idx;
    appear.secondary_color = paint.paint_byte0;
    let b2 = u32::from(paint.paint_byte2);
    let liv = u32::from(paint.livery_index as u8);
    let seed = u32::from(paint.entity_seed);
    appear.custom_color_rgba = b2 | (liv << 8) | (seed << 16);
}

/// Unpacks the backwards-compatible `EntityAppearance` paint fields into a
/// `VehiclePaintExt` when a mod only uses `puppet_set_appearance`.
pub fn unpack_legacy_appearance_to_paint(appear: &EntityAppearance) -> Option<VehiclePaintExt> {
    if (appear.appear_flags & APPEAR_FLAG_HAS_PAINT) == 0 {
        return None;
    }
    let b2 = (appear.custom_color_rgba & 0xFF) as u8;
    let liv = ((appear.custom_color_rgba >> 8) & 0xFF) as i8;
    let seed = ((appear.custom_color_rgba >> 16) & 0xFFFF) as u16;
    let mut flags = PAINT_EXT_FLAG_HAS_PALETTE;
    if seed != 0 {
        flags |= PAINT_EXT_FLAG_HAS_SEED;
    }
    if liv >= -1 {
        flags |= PAINT_EXT_FLAG_HAS_LIVERY;
    }
    Some(VehiclePaintExt {
        paint_flags: flags,
        color_combo_idx: appear.primary_color,
        paint_byte0: appear.secondary_color,
        paint_byte2: b2,
        livery_index: liv,
        entity_seed: seed,
        ..VehiclePaintExt::default()
    })
}

/// Deduplicates nonzero mod hashes and sorts them ascending so two vehicles with the
/// same active mod set always yield the same canonical prefix in `VehiclePaintExt.mod_hashes`,
/// even when total mods exceed `VEHICLE_PAINT_MAX_MODS` (24) or were inserted in different order.
pub fn canonicalize_mod_hashes(raw: &[u32]) -> ([u32; MAX_MOD_SCAN_COUNT], usize) {
    let mut out = [0u32; MAX_MOD_SCAN_COUNT];
    let mut n = 0usize;
    for &h in raw {
        if h == 0 || n >= MAX_MOD_SCAN_COUNT {
            continue;
        }
        if !out[..n].contains(&h) {
            out[n] = h;
            n += 1;
        }
    }
    out[..n].sort_unstable();
    (out, n)
}

/// Computes deterministic `(to_remove, to_add)` mod-hash transitions from `current`
/// to `desired`, ignoring zero hashes and duplicates.
pub fn diff_mod_hashes(current: &[u32], desired: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let mut to_remove = Vec::new();
    let mut to_add = Vec::new();
    for &h in current {
        if h != 0 && !desired.contains(&h) && !to_remove.contains(&h) {
            to_remove.push(h);
        }
    }
    for &h in desired {
        if h != 0 && !current.contains(&h) && !to_add.contains(&h) {
            to_add.push(h);
        }
    }
    (to_remove, to_add)
}

/// Computes `(to_remove, to_add)` when applying `desired` onto a puppet whose full active
/// mod list is `current_all` (up to `MAX_MOD_SCAN_COUNT`). When `desired_truncated` is
/// `true` (`desired.len() >= VEHICLE_PAINT_MAX_MODS`), removal is suppressed so valid stock
/// or preset mods truncated past slot 24 of the source vehicle are not deleted.
pub fn diff_mod_hashes_for_apply(
    current_all: &[u32],
    desired: &[u32],
    desired_truncated: bool,
) -> (Vec<u32>, Vec<u32>) {
    let (to_remove, to_add) = diff_mod_hashes(current_all, desired);
    if desired_truncated {
        (Vec::new(), to_add)
    } else {
        (to_remove, to_add)
    }
}

/// FNV-1a 64-bit hash of the 256-byte resolved material palette map at `[comp30 + 0x68..+0x168]`
/// copied by `0x143775b90` alongside GPU palette upload.
pub fn hash_comp30_material_map(comp30: &[u8]) -> u64 {
    if comp30.len() < COMP30_MATERIAL_MAP_OFF + COMP30_MATERIAL_MAP_LEN {
        return 0;
    }
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in &comp30[COMP30_MATERIAL_MAP_OFF..COMP30_MATERIAL_MAP_OFF + COMP30_MATERIAL_MAP_LEN] {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Read-only diagnostic snapshot of a vehicle's `comp30` GPU palette build state and full
/// active mod list (for probe verification without altering ABI v4 structs).
#[derive(Clone, Copy, Debug)]
pub struct VehiclePaintDiag {
    pub raw_mod_count: usize,
    pub unique_mod_count: usize,
    pub all_mods: [u32; MAX_MOD_SCAN_COUNT],
    pub mat_map_hash: u64,
    pub palette_built: bool,
    pub dirty_pending: bool,
    pub palette_row_idx: u32,
}

impl Default for VehiclePaintDiag {
    fn default() -> Self {
        Self {
            raw_mod_count: 0,
            unique_mod_count: 0,
            all_mods: [0u32; MAX_MOD_SCAN_COUNT],
            mat_map_hash: 0,
            palette_built: false,
            dirty_pending: false,
            palette_row_idx: u32::MAX,
        }
    }
}

/// Per-field breakdown of a vehicle paint round-trip comparison.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaintMatchBreakdown {
    pub palette_ok: bool,
    pub tint_ok: bool,
    pub livery_ok: bool,
    pub preset_ok: bool,
    pub mods_ok: bool,
    pub mat_map_ok: bool,
    pub gpu_rebuilt_ok: bool,
}

impl PaintMatchBreakdown {
    pub fn semantic_ok(&self) -> bool {
        self.palette_ok && self.tint_ok && self.livery_ok && self.preset_ok && self.mods_ok
    }

    pub fn full_ok(&self) -> bool {
        self.semantic_ok() && self.mat_map_ok && self.gpu_rebuilt_ok
    }
}

#[inline]
fn read_le_u32(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

#[inline]
fn read_le_f32(buf: &[u8], off: usize) -> f32 {
    f32::from_bits(read_le_u32(buf, off))
}

#[inline]
fn write_le_u32(buf: &mut [u8], off: usize, v: u32) {
    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

#[inline]
fn write_le_f32(buf: &mut [u8], off: usize, v: f32) {
    write_le_u32(buf, off, v.to_bits());
}

/// Parses a `VehiclePaintExt` from an in-memory `comp30` byte slice (`len >= 0x520`)
/// plus companion vehicle metadata (`entity_seed`, `combo_count`, `comp13_preset`,
/// `mod_hashes`). Used by both live capture and synthetic round-trip unit tests.
pub fn read_comp30_paint_slice(
    comp30: &[u8],
    entity_seed: u16,
    combo_count: u16,
    comp13_preset: u32,
    mod_hashes: &[u32],
) -> VehiclePaintExt {
    let mut out = VehiclePaintExt::default();
    if comp30.len() < COMP30_MIN_STRIDE {
        return out;
    }

    out.paint_byte0 = comp30[COMP30_PAINT_BYTE0_OFF];
    out.color_combo_idx = comp30[COMP30_COLOR_COMBO_OFF];
    out.paint_byte2 = comp30[COMP30_PAINT_BYTE2_OFF];
    out.palette_row_idx = read_le_u32(comp30, COMP30_PALETTE_ROW_OFF);
    out.color_combo_count = combo_count.min(u16::from(u8::MAX)) as u8;
    out.paint_flags |= PAINT_EXT_FLAG_HAS_PALETTE;

    out.entity_seed = entity_seed;
    out.variation_seed = read_le_u32(comp30, COMP30_VARIATION_SEED_OFF);
    out.paint_flags |= PAINT_EXT_FLAG_HAS_SEED;

    let tint_scalar = read_le_f32(comp30, COMP30_TINT_SCALAR_OFF);
    let tint_vec_a = [
        read_le_f32(comp30, COMP30_TINT_VEC_A_OFF),
        read_le_f32(comp30, COMP30_TINT_VEC_A_OFF + 4),
        read_le_f32(comp30, COMP30_TINT_VEC_A_OFF + 8),
    ];
    let tint_vec_b = [
        read_le_f32(comp30, COMP30_TINT_VEC_B_OFF),
        read_le_f32(comp30, COMP30_TINT_VEC_B_OFF + 4),
        read_le_f32(comp30, COMP30_TINT_VEC_B_OFF + 8),
    ];
    if tint_scalar.is_finite()
        && tint_vec_a.iter().all(|v| v.is_finite())
        && tint_vec_b.iter().all(|v| v.is_finite())
    {
        out.tint_scalar = tint_scalar;
        out.tint_vec_a = tint_vec_a;
        out.tint_vec_b = tint_vec_b;
        out.paint_flags |= PAINT_EXT_FLAG_HAS_TINT_VECS;
    }

    out.kit_hash = read_le_u32(comp30, COMP30_KIT_HASH_OFF);
    let comp30_preset = read_le_u32(comp30, COMP30_PRESET_HASH_OFF);
    out.preset_hash = if comp30_preset != 0 {
        comp30_preset
    } else {
        comp13_preset
    };
    if out.preset_hash != 0 || out.kit_hash != 0 {
        out.paint_flags |= PAINT_EXT_FLAG_HAS_PRESET;
    }

    out.livery_index = comp30[COMP30_LIVERY_INDEX_OFF] as i8;
    let liv_blend = read_le_f32(comp30, COMP30_LIVERY_BLEND_OFF);
    out.livery_blend = if liv_blend.is_finite() { liv_blend } else { 0.0 };
    out.paint_flags |= PAINT_EXT_FLAG_HAS_LIVERY;

    let (canon_mods, unique_n) = canonicalize_mod_hashes(mod_hashes);
    let n = unique_n.min(VEHICLE_PAINT_MAX_MODS);
    out.mod_hashes[..n].copy_from_slice(&canon_mods[..n]);
    out.mod_count = n as u8;
    out.paint_flags |= PAINT_EXT_FLAG_HAS_MODS;
    out
}

/// Patches `comp30` byte storage in place with validated fields from `paint`.
/// Validates `color_combo_idx < max_combo_count` (matching `0x1a1fe50` / `0x3770870`)
/// when `max_combo_count` is known and non-zero. Returns `true` if any paint field
/// was written.
pub fn patch_comp30_paint_slice(
    comp30: &mut [u8],
    paint: &VehiclePaintExt,
    max_combo_count: Option<u16>,
) -> bool {
    if comp30.len() < COMP30_MIN_STRIDE {
        return false;
    }
    let mut touched = false;

    if (paint.paint_flags & PAINT_EXT_FLAG_HAS_SEED) != 0 && paint.variation_seed != 0 {
        write_le_u32(comp30, COMP30_VARIATION_SEED_OFF, paint.variation_seed);
        touched = true;
    }

    if (paint.paint_flags & PAINT_EXT_FLAG_HAS_TINT_VECS) != 0
        && paint.tint_scalar.is_finite()
        && paint.tint_vec_a.iter().all(|v| v.is_finite())
        && paint.tint_vec_b.iter().all(|v| v.is_finite())
    {
        write_le_f32(comp30, COMP30_TINT_SCALAR_OFF, paint.tint_scalar);
        for i in 0..3 {
            write_le_f32(comp30, COMP30_TINT_VEC_A_OFF + i * 4, paint.tint_vec_a[i]);
            write_le_f32(comp30, COMP30_TINT_VEC_B_OFF + i * 4, paint.tint_vec_b[i]);
        }
        touched = true;
    }

    if (paint.paint_flags & PAINT_EXT_FLAG_HAS_PALETTE) != 0 {
        comp30[COMP30_PAINT_BYTE0_OFF] = paint.paint_byte0;
        let allow_combo = paint.color_combo_idx != 0xFF
            && match max_combo_count {
                Some(cnt) if cnt > 0 => u16::from(paint.color_combo_idx) < cnt,
                _ => true,
            };
        if allow_combo {
            comp30[COMP30_COLOR_COMBO_OFF] = paint.color_combo_idx;
        }
        comp30[COMP30_PAINT_BYTE2_OFF] = paint.paint_byte2;
        // NOTE: NEVER overwrite `[comp30 + 0x64]` (`palette_row_idx`) — disassembly of
        // `0x14082ca21 -> 0x140d1d020` proved it is a per-vehicle owned slot handle in
        // `0x14908eff0`. `0x06764c0(comp30)` rebuilds the palette contents in place inside
        // the puppet's own slot.
        touched = true;
    }

    if (paint.paint_flags & PAINT_EXT_FLAG_HAS_LIVERY) != 0 && paint.livery_blend.is_finite() {
        write_le_f32(comp30, COMP30_LIVERY_BLEND_OFF, paint.livery_blend);
        touched = true;
    }

    if touched {
        comp30[COMP30_DIRTY_FLAGS_OFF] |= COMP30_DIRTY_REBUILD_BIT;
    }
    touched
}

/// Evaluates every semantic paint field and optional live GPU-rebuild diagnostics
/// (`puppet_all_mods`, `src_mat_map_hash`, `dst_diag`).
pub fn evaluate_paint_match(
    captured: &VehiclePaintExt,
    applied: &VehiclePaintExt,
    puppet_all_mods: Option<&[u32]>,
    src_mat_map_hash: Option<u64>,
    dst_diag: Option<&VehiclePaintDiag>,
) -> PaintMatchBreakdown {
    let palette_ok = if (captured.paint_flags & PAINT_EXT_FLAG_HAS_PALETTE) != 0 {
        (applied.paint_flags & PAINT_EXT_FLAG_HAS_PALETTE) != 0
            && captured.color_combo_idx == applied.color_combo_idx
            && captured.paint_byte0 == applied.paint_byte0
            && captured.paint_byte2 == applied.paint_byte2
    } else {
        true
    };

    let tint_ok = if (captured.paint_flags & PAINT_EXT_FLAG_HAS_TINT_VECS) != 0 {
        (applied.paint_flags & PAINT_EXT_FLAG_HAS_TINT_VECS) != 0
            && (captured.tint_scalar - applied.tint_scalar).abs() <= 1e-4
            && (0..3).all(|i| {
                (captured.tint_vec_a[i] - applied.tint_vec_a[i]).abs() <= 1e-4
                    && (captured.tint_vec_b[i] - applied.tint_vec_b[i]).abs() <= 1e-4
            })
    } else {
        true
    };

    let livery_ok = if (captured.paint_flags & PAINT_EXT_FLAG_HAS_LIVERY) != 0 {
        captured.livery_index == applied.livery_index
    } else {
        true
    };

    let preset_ok = if (captured.paint_flags & PAINT_EXT_FLAG_HAS_PRESET) != 0
        && captured.preset_hash != 0
    {
        captured.preset_hash == applied.preset_hash
    } else {
        true
    };

    let mods_ok = if (captured.paint_flags & PAINT_EXT_FLAG_HAS_MODS) != 0 {
        let cap_n = usize::from(captured.mod_count).min(VEHICLE_PAINT_MAX_MODS);
        let cap_slice = &captured.mod_hashes[..cap_n];
        let truncated = cap_n >= VEHICLE_PAINT_MAX_MODS;
        if let Some(full_mods) = puppet_all_mods {
            if truncated {
                // Capture hit the 24-mod ABI cap: verify every captured mod is present
                // somewhere in the puppet's full active mod list.
                cap_slice.iter().all(|&h| h == 0 || full_mods.contains(&h))
            } else {
                let (rem, add) = diff_mod_hashes(full_mods, cap_slice);
                rem.is_empty() && add.is_empty()
            }
        } else {
            let app_n = usize::from(applied.mod_count).min(VEHICLE_PAINT_MAX_MODS);
            let (rem, add) = diff_mod_hashes(&applied.mod_hashes[..app_n], cap_slice);
            rem.is_empty() && add.is_empty()
        }
    } else {
        true
    };

    let mat_map_ok = match (src_mat_map_hash, dst_diag) {
        (Some(src_h), Some(d)) if src_h != 0 && d.mat_map_hash != 0 => src_h == d.mat_map_hash,
        _ => true,
    };

    let gpu_rebuilt_ok = match dst_diag {
        Some(d) => d.palette_row_idx != u32::MAX && d.palette_built && !d.dirty_pending,
        None => true,
    };

    PaintMatchBreakdown {
        palette_ok,
        tint_ok,
        livery_ok,
        preset_ok,
        mods_ok,
        mat_map_ok,
        gpu_rebuilt_ok,
    }
}

/// Returns `true` when every semantic paint field captured from the source vehicle
/// matches the state read back from the puppet.
#[allow(dead_code)]
pub fn paint_matches(captured: &VehiclePaintExt, applied: &VehiclePaintExt) -> bool {
    evaluate_paint_match(captured, applied, None, None, None).semantic_ok()
}

// ---------------------------------------------------------------------------
// Read-only title memory helpers & script-thread apply
// ---------------------------------------------------------------------------

/// Reads `WORD [[owner + 0x10] + 0x20]` (`0x3770870` -> `0x04e8550`) without invoking
/// title code. Checks `[comp30 + 0x20]` first, then `[[veh + 0x20] + 0x140]`.
unsafe fn read_color_combo_count(veh_ent: usize, comp30: usize) -> u16 {
    let mut owner = unsafe { natives::read_u64(comp30 + COMP30_PALETTE_OWNER_OFF) as usize };
    if !natives::plausible_ptr(owner) && natives::plausible_ptr(veh_ent) {
        let mi = unsafe { natives::read_u64(veh_ent + VEH_MODEL_INFO_OFF) as usize };
        if natives::plausible_ptr(mi) {
            owner = unsafe { natives::read_u64(mi + MODEL_INFO_PALETTE_OWNER_OFF) as usize };
        }
    }
    if !natives::plausible_ptr(owner) {
        return 0;
    }
    let desc = unsafe { natives::read_u64(owner + 0x10) as usize };
    if !natives::plausible_ptr(desc) {
        return 0;
    }
    unsafe { *((desc + 0x20) as *const u16) }
}

/// Reads ALL active unique mod/extra/livery hashes from `[comp30 + 0x304]` / `[comp30 + 0x308]`
/// (up to `MAX_MOD_SCAN_COUNT = 128`), sorted ascending. Returns `(sorted_mods, unique_n, raw_count)`.
unsafe fn read_comp30_all_mod_hashes(comp30: usize) -> ([u32; MAX_MOD_SCAN_COUNT], usize, usize) {
    let mut raw = [0u32; MAX_MOD_SCAN_COUNT];
    let raw_count = unsafe { natives::read_u32(comp30 + COMP30_MOD_COUNT_OFF) as usize };
    if raw_count == 0 || raw_count > MAX_MOD_SCAN_COUNT {
        return (raw, 0, raw_count);
    }
    let items_ptr = unsafe { natives::read_u64(comp30 + COMP30_MOD_ITEMS_OFF) as usize };
    if !natives::plausible_ptr(items_ptr) {
        return (raw, 0, raw_count);
    }
    let mut k = 0usize;
    for i in 0..raw_count {
        let item = unsafe { natives::read_u64(items_ptr + i * 8) as usize };
        if !natives::plausible_ptr(item) {
            continue;
        }
        let hash = unsafe { natives::read_u32(item + MOD_ITEM_HASH_OFF) };
        if hash != 0 && k < MAX_MOD_SCAN_COUNT {
            raw[k] = hash;
            k += 1;
        }
    }
    let (canon, unique_n) = canonicalize_mod_hashes(&raw[..k]);
    (canon, unique_n, raw_count)
}

/// Strictly read-only diagnostic read of a vehicle's `comp30` GPU palette build state
/// (`[+0x64]` slot handle, `[+0x68..+0x167]` 256-byte resolved material palette map hash,
/// `[+0x169]` built flag, `[+0x4e9]&0x20` dirty pending) and full active mod list.
pub unsafe fn capture_vehicle_paint_diag(base: usize, veh_ent: usize) -> VehiclePaintDiag {
    if base == 0 || !natives::plausible_ptr(veh_ent) {
        return VehiclePaintDiag::default();
    }
    let Some(comp30) = (unsafe {
        appearance::lookup_veh_component(base, veh_ent, VEH_COL_PAINT_MODS, COMP30_MIN_STRIDE)
    }) else {
        return VehiclePaintDiag::default();
    };
    let (all_mods, unique_mod_count, raw_mod_count) = unsafe { read_comp30_all_mod_hashes(comp30) };
    let comp30_slice = unsafe { std::slice::from_raw_parts(comp30 as *const u8, COMP30_MIN_STRIDE) };
    VehiclePaintDiag {
        raw_mod_count,
        unique_mod_count,
        all_mods,
        mat_map_hash: hash_comp30_material_map(comp30_slice),
        palette_built: comp30_slice[COMP30_PALETTE_BUILT_OFF] != 0,
        dirty_pending: (comp30_slice[COMP30_DIRTY_FLAGS_OFF] & COMP30_DIRTY_REBUILD_BIT) != 0,
        palette_row_idx: read_le_u32(comp30_slice, COMP30_PALETTE_ROW_OFF),
    }
}

/// Strictly read-only vehicle paint, tint, livery, preset, and mod capture from
/// retail `comp30` (`0x4e68150`) and `comp13` (`0x4db6340`).
pub unsafe fn capture_vehicle_paint(base: usize, veh_ent: usize) -> VehiclePaintExt {
    if base == 0 || !natives::plausible_ptr(veh_ent) {
        return VehiclePaintExt::default();
    }
    let Some(comp30) =
        (unsafe { appearance::lookup_veh_component(base, veh_ent, VEH_COL_PAINT_MODS, COMP30_MIN_STRIDE) })
    else {
        return VehiclePaintExt::default();
    };

    let entity_seed = unsafe { *((veh_ent + VEH_ENTITY_SEED_OFF) as *const u16) };
    let combo_count = unsafe { read_color_combo_count(veh_ent, comp30) };
    let comp13_preset = unsafe {
        appearance::lookup_veh_component(base, veh_ent, VEH_COL_PRESET_STATE, COMP13_MIN_STRIDE)
            .map_or(0, |c13| natives::read_u32(c13 + COMP13_SPAWN_PRESET_OFF))
    };
    let (mods, mod_n, _) = unsafe { read_comp30_all_mod_hashes(comp30) };
    let comp30_slice = unsafe { std::slice::from_raw_parts(comp30 as *const u8, COMP30_MIN_STRIDE) };

    read_comp30_paint_slice(
        comp30_slice,
        entity_seed,
        combo_count,
        comp13_preset,
        &mods[..mod_n],
    )
}

/// Applies `paint` to a host-owned vehicle puppet on the locked script thread and
/// invokes `0x06764c0(comp30)` to rebuild its GPU material palette shader buffer.
/// Returns `true` if `comp30` was found and updated.
pub unsafe fn apply_vehicle_paint(
    base: usize,
    handle: natives::EntityHandle,
    veh_ent: usize,
    paint: &VehiclePaintExt,
) -> bool {
    if base == 0
        || natives::is_null_handle(handle)
        || !natives::plausible_ptr(veh_ent)
        || !validate_vehicle_paint(paint)
    {
        return false;
    }

    // 1. Apply preset hash if present and different from puppet's current preset.
    if (paint.paint_flags & PAINT_EXT_FLAG_HAS_PRESET) != 0 && paint.preset_hash != 0 {
        let cur_preset = unsafe {
            appearance::lookup_veh_component(base, veh_ent, VEH_COL_PAINT_MODS, COMP30_MIN_STRIDE)
                .map_or(0, |c30| natives::read_u32(c30 + COMP30_PRESET_HASH_OFF))
        };
        if cur_preset != paint.preset_hash {
            unsafe {
                natives::call_native(
                    base,
                    natives::NATIVE_SET_VEHICLE_PRESET_HASH,
                    &[handle[0], handle[1], u64::from(paint.preset_hash)],
                    0,
                );
            }
        }
    }

    // 2. Diff and sync active mod / extra / livery swatch hashes via retail natives.
    //    Scan ALL active mods on the puppet (not truncated at 24) and suppress removal
    //    when the captured `VehiclePaintExt` saturated its 24-mod ABI array.
    if (paint.paint_flags & PAINT_EXT_FLAG_HAS_MODS) != 0 {
        if let Some(comp30) = unsafe {
            appearance::lookup_veh_component(base, veh_ent, VEH_COL_PAINT_MODS, COMP30_MIN_STRIDE)
        } {
            let (cur_mods, cur_n, _) = unsafe { read_comp30_all_mod_hashes(comp30) };
            let want_n = usize::from(paint.mod_count).min(VEHICLE_PAINT_MAX_MODS);
            let truncated = want_n >= VEHICLE_PAINT_MAX_MODS;
            let (to_remove, to_add) =
                diff_mod_hashes_for_apply(&cur_mods[..cur_n], &paint.mod_hashes[..want_n], truncated);
            for h in to_remove {
                unsafe {
                    natives::call_native(
                        base,
                        natives::NATIVE_REMOVE_VEHICLE_MOD_HASH,
                        &[handle[0], handle[1], u64::from(h)],
                        0,
                    );
                }
            }
            for h in to_add {
                unsafe {
                    natives::call_native(
                        base,
                        natives::NATIVE_ADD_VEHICLE_MOD_HASH,
                        &[handle[0], handle[1], u64::from(h)],
                        0,
                    );
                }
            }
        }
    }

    // 3. Apply livery index via `0x4a93df0` when it differs from puppet's current livery.
    if (paint.paint_flags & PAINT_EXT_FLAG_HAS_LIVERY) != 0 {
        let cur_liv = unsafe {
            appearance::lookup_veh_component(base, veh_ent, VEH_COL_PAINT_MODS, COMP30_MIN_STRIDE)
                .map_or(-1i8, |c30| natives::read_u8(c30 + COMP30_LIVERY_INDEX_OFF) as i8)
        };
        if cur_liv != paint.livery_index {
            unsafe {
                natives::call_native(
                    base,
                    natives::NATIVE_SET_VEHICLE_LIVERY_INDEX,
                    &[handle[0], handle[1], u64::from(i32::from(paint.livery_index) as u32)],
                    0,
                );
            }
        }
    }

    // 4. Write exact `comp30` palette indices, variation seed, and tint vectors AFTER
    //    preset/mod/livery natives so nothing clobbers the captured body colour combo,
    //    then flush to GPU via `0x06764c0(comp30)`.
    let Some(comp30) = (unsafe {
        appearance::lookup_veh_component(base, veh_ent, VEH_COL_PAINT_MODS, COMP30_MIN_STRIDE)
    }) else {
        return false;
    };

    if (paint.paint_flags & PAINT_EXT_FLAG_HAS_SEED) != 0 && paint.entity_seed != 0 {
        unsafe { *((veh_ent + VEH_ENTITY_SEED_OFF) as *mut u16) = paint.entity_seed };
    }

    let combo_count = unsafe { read_color_combo_count(veh_ent, comp30) };
    let comp30_slice =
        unsafe { std::slice::from_raw_parts_mut(comp30 as *mut u8, COMP30_MIN_STRIDE) };
    let touched = patch_comp30_paint_slice(
        comp30_slice,
        paint,
        (combo_count > 0).then_some(combo_count),
    );

    if touched {
        let vtable = unsafe { natives::read_u64(comp30) as usize };
        if natives::plausible_ptr(vtable) {
            let slot20 = unsafe { natives::read_u64(vtable + 0x20) as usize };
            if natives::plausible_ptr(slot20) {
                let mark_dirty: unsafe extern "system" fn(usize) =
                    unsafe { std::mem::transmute(base + FN_MARK_VEHICLE_PAINT_DIRTY) };
                unsafe { mark_dirty(comp30) };
            }
        }
    }
    touched
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comp30_paint_capture_patch_roundtrip_exact() {
        let mut src_comp30 = vec![0u8; COMP30_MIN_STRIDE];
        src_comp30[COMP30_PAINT_BYTE0_OFF] = 0x04;
        src_comp30[COMP30_COLOR_COMBO_OFF] = 0x0B; // e.g., dark navy combo
        src_comp30[COMP30_PAINT_BYTE2_OFF] = 0x02;
        write_le_u32(&mut src_comp30, COMP30_VARIATION_SEED_OFF, 0xCAFE_BABE);
        write_le_u32(&mut src_comp30, COMP30_PALETTE_ROW_OFF, 17);
        write_le_u32(&mut src_comp30, COMP30_KIT_HASH_OFF, 0x1122_3344);
        write_le_u32(&mut src_comp30, COMP30_PRESET_HASH_OFF, 0x5566_7788);
        write_le_f32(&mut src_comp30, COMP30_TINT_SCALAR_OFF, 0.75);
        write_le_f32(&mut src_comp30, COMP30_TINT_VEC_A_OFF, 0.1);
        write_le_f32(&mut src_comp30, COMP30_TINT_VEC_A_OFF + 4, 0.2);
        write_le_f32(&mut src_comp30, COMP30_TINT_VEC_A_OFF + 8, 0.3);
        write_le_f32(&mut src_comp30, COMP30_TINT_VEC_B_OFF, 0.4);
        write_le_f32(&mut src_comp30, COMP30_TINT_VEC_B_OFF + 4, 0.5);
        write_le_f32(&mut src_comp30, COMP30_TINT_VEC_B_OFF + 8, 0.6);
        src_comp30[COMP30_LIVERY_INDEX_OFF] = 3u8;
        write_le_f32(&mut src_comp30, COMP30_LIVERY_BLEND_OFF, 1.0);

        let src_mods = [0xDEAD_BEEF, 0x1234_5678, 0xDEAD_BEEF, 0];
        let captured = read_comp30_paint_slice(&src_comp30, 0x4242, 16, 0x9999_0000, &src_mods);
        assert!(validate_vehicle_paint(&captured));
        assert_eq!(captured.color_combo_idx, 0x0B);
        assert_eq!(captured.paint_byte0, 0x04);
        assert_eq!(captured.paint_byte2, 0x02);
        assert_eq!(captured.color_combo_count, 16);
        assert_eq!(captured.entity_seed, 0x4242);
        assert_eq!(captured.variation_seed, 0xCAFE_BABE);
        assert_eq!(captured.preset_hash, 0x5566_7788);
        assert_eq!(captured.livery_index, 3);
        assert_eq!(captured.mod_count, 2);
        assert_eq!(&captured.mod_hashes[..2], &[0x1234_5678, 0xDEAD_BEEF]);

        // Apply onto a fresh puppet `comp30` initialized to a different random combo (e.g. teal = 0x05)
        // and its own distinct allocated GPU palette slot handle (70 != 17).
        let mut dst_comp30 = vec![0u8; COMP30_MIN_STRIDE];
        dst_comp30[COMP30_COLOR_COMBO_OFF] = 0x05;
        dst_comp30[COMP30_LIVERY_INDEX_OFF] = 3u8;
        write_le_u32(&mut dst_comp30, COMP30_PALETTE_ROW_OFF, 70);
        write_le_u32(&mut dst_comp30, COMP30_PRESET_HASH_OFF, 0x5566_7788);
        assert!(patch_comp30_paint_slice(&mut dst_comp30, &captured, Some(16)));
        assert_ne!(dst_comp30[COMP30_DIRTY_FLAGS_OFF] & COMP30_DIRTY_REBUILD_BIT, 0);
        // Per-entity GPU palette slot handle `[comp30 + 0x64]` must NEVER be clobbered.
        assert_eq!(read_le_u32(&dst_comp30, COMP30_PALETTE_ROW_OFF), 70);

        let readback = read_comp30_paint_slice(
            &dst_comp30,
            captured.entity_seed,
            16,
            0,
            &captured.mod_hashes[..usize::from(captured.mod_count)],
        );
        assert_eq!(readback.palette_row_idx, 70);
        assert!(paint_matches(&captured, &readback));
    }

    #[test]
    fn combo_index_bounds_check_rejects_out_of_range_and_0xff() {
        let mut dst = vec![0u8; COMP30_MIN_STRIDE];
        dst[COMP30_COLOR_COMBO_OFF] = 2;

        let bad_oob = VehiclePaintExt {
            paint_flags: PAINT_EXT_FLAG_HAS_PALETTE,
            color_combo_idx: 12,
            paint_byte0: 1,
            paint_byte2: 3,
            ..VehiclePaintExt::default()
        };
        assert!(patch_comp30_paint_slice(&mut dst, &bad_oob, Some(8)));
        // Out-of-range combo 12 rejected; existing combo 2 preserved.
        assert_eq!(dst[COMP30_COLOR_COMBO_OFF], 2);
        assert_eq!(dst[COMP30_PAINT_BYTE0_OFF], 1);
        assert_eq!(dst[COMP30_PAINT_BYTE2_OFF], 3);

        let bad_ff = VehiclePaintExt {
            paint_flags: PAINT_EXT_FLAG_HAS_PALETTE,
            color_combo_idx: 0xFF,
            ..VehiclePaintExt::default()
        };
        assert!(patch_comp30_paint_slice(&mut dst, &bad_ff, Some(255)));
        assert_eq!(dst[COMP30_COLOR_COMBO_OFF], 2);
    }

    #[test]
    fn legacy_appearance_bridge_and_mod_diff_roundtrip() {
        let paint = VehiclePaintExt {
            paint_flags: PAINT_EXT_FLAG_HAS_PALETTE | PAINT_EXT_FLAG_HAS_SEED | PAINT_EXT_FLAG_HAS_LIVERY,
            color_combo_idx: 9,
            paint_byte0: 3,
            paint_byte2: 7,
            livery_index: 2,
            entity_seed: 0x1357,
            ..VehiclePaintExt::default()
        };
        let mut appear = EntityAppearance::default();
        pack_paint_into_legacy_appearance(&paint, &mut appear);
        assert_ne!(appear.appear_flags & APPEAR_FLAG_HAS_PAINT, 0);
        let decoded = unpack_legacy_appearance_to_paint(&appear).unwrap();
        assert_eq!(decoded.color_combo_idx, 9);
        assert_eq!(decoded.paint_byte0, 3);
        assert_eq!(decoded.paint_byte2, 7);
        assert_eq!(decoded.livery_index, 2);
        assert_eq!(decoded.entity_seed, 0x1357);

        let (rem, add) = diff_mod_hashes(&[0xA, 0xB, 0xC, 0], &[0xB, 0xD, 0xD, 0]);
        assert_eq!(rem, vec![0xA, 0xC]);
        assert_eq!(add, vec![0xD]);

        let mut bad = VehiclePaintExt::default();
        bad.mod_count = (VEHICLE_PAINT_MAX_MODS + 1) as u8;
        assert!(!validate_vehicle_paint(&bad));
        bad.mod_count = 0;
        bad.paint_flags = PAINT_EXT_FLAG_HAS_TINT_VECS;
        bad.tint_scalar = f32::NAN;
        assert!(!validate_vehicle_paint(&bad));
    }

    #[test]
    fn canonical_mod_capture_and_truncated_apply_handle_over_24_mods_without_false_negatives() {
        // Simulate a retail vehicle (like the player's pickup) with 36 active mod items
        // where source and puppet have the same mod set in completely different order.
        let src_mods: Vec<u32> = (1..=36).map(|i| 0x1000_0000 + i * 17).collect();
        let mut puppet_mods = src_mods.clone();
        puppet_mods.reverse();

        let mut src_comp30 = vec![0u8; COMP30_MIN_STRIDE];
        src_comp30[COMP30_PAINT_BYTE0_OFF] = 4;
        src_comp30[COMP30_COLOR_COMBO_OFF] = 0;
        write_le_u32(&mut src_comp30, COMP30_PALETTE_ROW_OFF, 29);
        write_le_u32(&mut src_comp30, COMP30_PRESET_HASH_OFF, 0x33a3_6a69);
        for i in 0..COMP30_MATERIAL_MAP_LEN {
            src_comp30[COMP30_MATERIAL_MAP_OFF + i] = (i as u8).wrapping_mul(3);
        }
        src_comp30[COMP30_PALETTE_BUILT_OFF] = 1;

        let captured = read_comp30_paint_slice(&src_comp30, 0x63a1, 1, 0, &src_mods);
        assert_eq!(captured.mod_count as usize, VEHICLE_PAINT_MAX_MODS);

        // Full-list diff when truncated must NOT request removals of mods past index 24,
        // and must request 0 adds when all 24 captured mods already exist in puppet's 36 mods.
        let (rem, add) = diff_mod_hashes_for_apply(
            &puppet_mods,
            &captured.mod_hashes[..VEHICLE_PAINT_MAX_MODS],
            true,
        );
        assert!(rem.is_empty());
        assert!(add.is_empty());

        // Puppet with a different GPU slot (70 != 29) and reversed mod order produces
        // identical canonical first-24 mods and matching material palette map hash.
        let mut dst_comp30 = src_comp30.clone();
        write_le_u32(&mut dst_comp30, COMP30_PALETTE_ROW_OFF, 70);
        dst_comp30[COMP30_DIRTY_FLAGS_OFF] = 0;
        let applied = read_comp30_paint_slice(&dst_comp30, 0x63a1, 1, 0, &puppet_mods);
        assert_eq!(applied.palette_row_idx, 70);
        assert!(paint_matches(&captured, &applied));

        let src_hash = hash_comp30_material_map(&src_comp30);
        let dst_hash = hash_comp30_material_map(&dst_comp30);
        assert_ne!(src_hash, 0);
        assert_eq!(src_hash, dst_hash);

        let (all_mods, unique_n) = canonicalize_mod_hashes(&puppet_mods);
        let dst_diag = VehiclePaintDiag {
            raw_mod_count: puppet_mods.len(),
            unique_mod_count: unique_n,
            all_mods,
            mat_map_hash: dst_hash,
            palette_built: true,
            dirty_pending: false,
            palette_row_idx: 70,
        };
        let bd = evaluate_paint_match(
            &captured,
            &applied,
            Some(&dst_diag.all_mods[..dst_diag.unique_mod_count]),
            Some(src_hash),
            Some(&dst_diag),
        );
        assert!(bd.full_ok());

        // If GPU rebuild is still dirty or material map differs, breakdown flags it clearly.
        let mut stale_diag = dst_diag;
        stale_diag.dirty_pending = true;
        let bd_dirty = evaluate_paint_match(
            &captured,
            &applied,
            Some(&stale_diag.all_mods[..stale_diag.unique_mod_count]),
            Some(src_hash),
            Some(&stale_diag),
        );
        assert!(bd_dirty.semantic_ok());
        assert!(!bd_dirty.gpu_rebuilt_ok);
        assert!(!bd_dirty.full_ok());

        let mut mismatch_diag = dst_diag;
        mismatch_diag.mat_map_hash ^= 1;
        let bd_mat = evaluate_paint_match(
            &captured,
            &applied,
            Some(&mismatch_diag.all_mods[..mismatch_diag.unique_mod_count]),
            Some(src_hash),
            Some(&mismatch_diag),
        );
        assert!(!bd_mat.mat_map_ok);
        assert!(!bd_mat.full_ok());
    }
}
