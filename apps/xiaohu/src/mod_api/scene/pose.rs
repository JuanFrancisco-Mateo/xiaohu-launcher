//! Stage B3 host-side per-skeleton pose capture and pre-skinning puppet override.
//!
//! Strictly opt-in behind `XIAOHU_MOD_HOST_API=1`, `XIAOHU_EDITOR_SCENE=1`, and
//! `XIAOHU_EDITOR_SCENE_POSE=1` (default OFF: zero hooks placed, zero rings
//! allocated, zero bytes touched).
//!
//! Retail 1.0.2.1 title evidence (`[C]` = verified in disassembly / PE bytes):
//! - `0x4da4db0` (`crSkeleton::Update(crSkeleton* rcx)`): 14-byte clean prologue
//!   (`56 57 48 83 ec 28 8b 81 d4 01 00 00 85 c0`), invoked on simple motion-tree
//!   paths (`0x48b4530`), LOD rebuilds (`0x6f6b06`), and initial spawn (`0x3294df`).
//! - `0x48ab040` (`bool(Job* rcx)`): 19-byte clean prologue, fused Bank-1+Bank-2
//!   motion-tree composer worker queued by `0x48aa630` when `[comp + 0x71] != 0`,
//!   with `crSkeleton*` at `[job + 0x30]`. Active characters (player, cloned puppets,
//!   NPCs) bypass `0x4da4db0` via `0x48b4960` (`PoseFlags[0] = 1`) and run here.
//! - `0x48ab3f0` (`bool(Job* rcx)`): 15-byte clean prologue, fused Bank-1+Bank-2
//!   motion-tree composer worker queued by `0x48aa630` when `[comp + 0x71] == 0`,
//!   calling `0x4da5740` with `crSkeleton*` at `[job + 0x30]`.
//! - `0x4da4e20` (`crSkeleton::UpdateBone(crSkeleton* rcx, u32 boneIdx edx)`):
//!   16-byte clean prologue (`41 57 41 56 41 54 56 57 53 48 81 ec d8 00 00 00`),
//!   guarded only for actively overridden puppet skeletons so partial-bone post
//!   passes (IK / look-at) cannot fight a puppet pose override.
//! - Authoritative main-body skeleton resolution (`[C]`): `crCreature` (`[ent + 0xd8]`)
//!   -> `crCreatureComponentSkeleton` (`vtable 0x667aad0`, type index `*(u8*)(base + 0xab7f600)`)
//!   -> `[comp + 0x60]`, with fallbacks to `0x4e258a0` (`fwEntity::GetSkeleton`)
//!   and `[[ent + 0xf0] + 0x10]`.
//! - `crSkeleton` layout:
//!   `+0x00` `u8* data`, `+0x14` `u32 desc_count` (`<= 55`), `+0x18` `desc*[]`,
//!   `+0x1d4` `i32 N` (total bones), `+0x1d8` `i32 M` (active mapped bones),
//!   `+0x1de` `u8 flags`, `+0x1df` `u8 lod_level`.
//! - `data` buffer layout (48-byte QTS stride = `size_of::<BoneQts>()`):
//!   - Bank 1 (local QTS, `M` entries): `data + 48 * j` (`0 <= j < M`)
//!   - Special Root QTS (1 entry): `data + 48 * M`
//!   - Bank 2 (accumulated object-space QTS, `M` entries): `data + 48 * (M + 1 + j)`
//!   - Remap table (`i16[N]`): `data + 96 * M + 48 + 2 * i`
//!   - Parent table (`i16[N]`): `data + 96 * M + 48 + 2 * N + 2 * i`

use std::cell::UnsafeCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering, fence};

use xiaohu_core::mod_api::{
    BoneQts, PUPPET_POSE_BONES_ACCUM_ONLY, PUPPET_POSE_BONES_DUAL_BANK,
};

use super::{natives, pose_dump};

/// `crSkeleton::Update(crSkeleton* rcx)` RVA and verified 14-byte clean prologue (`[C]`).
pub const POSE_FINALIZER_RVA: usize = 0x04DA_4DB0;
pub const POSE_FINALIZER_PROLOGUE: [u8; 14] = [
    0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x8B, 0x81, 0xD4, 0x01, 0x00, 0x00, 0x85, 0xC0,
];

/// Fused Bank-1+Bank-2 motion-tree composer job (`[comp + 0x71] != 0`) RVA & 19-byte clean prologue (`[C]`).
pub const POSE_COMPOSER_FAST_RVA: usize = 0x048A_B040;
pub const POSE_COMPOSER_FAST_PROLOGUE: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC,
    0x28, 0x01, 0x00, 0x00,
];

/// Fused Bank-1+Bank-2 motion-tree composer job (`[comp + 0x71] == 0` -> `0x4da5740`) RVA & 15-byte clean prologue (`[C]`).
pub const POSE_COMPOSER_GEN_RVA: usize = 0x048A_B3F0;
pub const POSE_COMPOSER_GEN_PROLOGUE: [u8; 15] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x8B, 0x41, 0x40,
];

/// Offset of `crSkeleton*` inside the `0x48aa630`-queued job structs passed to `0x48ab040` / `0x48ab3f0` (`[C]`).
pub const POSE_JOB_SKEL_OFF: usize = 0x30;

/// `crSkeleton::UpdateBone(crSkeleton* rcx, u32 boneIdx edx)` RVA & 16-byte clean prologue (`[C]`).
pub const POSE_PARTIAL_BONE_RVA: usize = 0x04DA_4E20;
pub const POSE_PARTIAL_BONE_PROLOGUE: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0xD8, 0x00, 0x00,
    0x00,
];

// Verified `crSkeleton` and descriptor offsets (`[C]`).
const SKEL_DATA_OFF: usize = 0x00;
const SKEL_DESC_COUNT_OFF: usize = 0x14;
const SKEL_DESCS_OFF: usize = 0x18;
const SKEL_MAX_DESCS: usize = (0x1D4 - 0x18) / 8; // 55
const SKEL_TOTAL_BONES_OFF: usize = 0x1D4;
const SKEL_MAPPED_BONES_OFF: usize = 0x1D8;
const SKEL_FLAGS_OFF: usize = 0x1DE;
const SKEL_LOD_OFF: usize = 0x1DF;

const DESC_RECORDS_OFF: usize = 0x28;
const DESC_BONE_COUNT_OFF: usize = 0x6C;
const BONE_RECORD_STRIDE: usize = 0x50;
const BONE_RECORD_ID_OFF: usize = 0x1C;
const BONE_RECORD_NAME_OFF: usize = 0x30;

/// Exact 48-byte QTS stride matching retail `crSkeleton::data` and `XiaohuBoneQts`.
pub const QTS_STRIDE_BYTES: usize = 48;
/// Bounded per-bank bone capacity (`<= 1024` mapped bones per skeleton, covering LOD-0 player `M = 817`).
pub const MAX_BONES_PER_BANK: usize = 1024;
/// Dual-bank + root QTS count: `Bank 1 (M) + Root (1) + Bank 2 (M) = 2*M + 1` (for full overrides / twist).
pub const MAX_QTS_PER_ENTITY: usize = 2 * MAX_BONES_PER_BANK + 1;
/// Captured QTS count per entity: Bank 2 object-space accumulated QTS (`M <= 1024`, fits mod `<= 1025` cap).
pub const MAX_CAPTURE_QTS_PER_ENTITY: usize = MAX_BONES_PER_BANK;
/// Max watched capture skeletons (player + nearest peds & vehicles). On a busy pavement 57 people
/// stand and walk within 45 m; with 32 the movement of those beyond 18 m was not kept. The farther
/// ones have about 200 joints each, so `MAX_PEOPLE_BONES_PER_SNAPSHOT` still holds them.
pub const MAX_CAPTURE_ENTITIES: usize = 48;
/// Max simultaneous host-owned puppet skeletons with active bone overrides.
pub const MAX_OVERRIDE_PUPPETS: usize = 48;
/// Total QTS entries capped per emitted `SceneSnapshot`.
pub const MAX_BONES_PER_SNAPSHOT: usize = MAX_PEOPLE_BONES_PER_SNAPSHOT + CAR_BONES_KEPT;
/// The people are written first and take no more than this. On a busy pavement 38 of them had
/// 16,341 joints, and a car 3 m from the player got none until they had walked off.
pub const MAX_PEOPLE_BONES_PER_SNAPSHOT: usize = 16384;
/// Kept for the cars; nine had 3,150.
const CAR_BONES_KEPT: usize = 4096;
/// Triple-buffered seqlock ring per watched entity (zero blocking between workers & main thread).
pub const ENTITY_RING_SLOTS: usize = 3;
/// Number of RCU generations for lock-free worker lookup.
pub const RCU_GENS: usize = 4;
/// The longest wait for a worker of the title that is writing a pose when its person is deleted.
const WAIT_FOR_WORKERS: std::time::Duration = std::time::Duration::from_millis(250);
/// Power-of-2 open-addressed lookup table capacity (`load factor <= 64/256 = 0.25`).
pub const RCU_TABLE_CAP: usize = 256;

const _: () = {
    assert!(size_of::<BoneQts>() == QTS_STRIDE_BYTES);
    assert!(RCU_TABLE_CAP.is_power_of_two());
    assert!(MAX_CAPTURE_ENTITIES + MAX_OVERRIDE_PUPPETS < RCU_TABLE_CAP / 2);
};

// ---------------------------------------------------------------------------
// Pure QTS layout, validation, hashing, selection, and twist math
// ---------------------------------------------------------------------------

/// Returns `2 * M + 1` if `1 <= M <= MAX_BONES_PER_BANK`, else `None`.
#[inline]
pub fn qts_entry_count(mapped_bones: usize) -> Option<usize> {
    if mapped_bones == 0 || mapped_bones > MAX_BONES_PER_BANK {
        return None;
    }
    Some(2 * mapped_bones + 1)
}

#[inline]
pub const fn qts_bank1_offset(mapped_idx: usize) -> usize {
    mapped_idx * QTS_STRIDE_BYTES
}

#[inline]
pub const fn qts_root_offset(mapped_m: usize) -> usize {
    mapped_m * QTS_STRIDE_BYTES
}

#[inline]
pub const fn qts_bank2_offset(mapped_m: usize, mapped_idx: usize) -> usize {
    (mapped_m + 1 + mapped_idx) * QTS_STRIDE_BYTES
}

#[inline]
pub const fn qts_remap_offset(mapped_m: usize, bone_idx: usize) -> usize {
    96 * mapped_m + QTS_STRIDE_BYTES + 2 * bone_idx
}

#[inline]
pub const fn qts_parent_offset(mapped_m: usize, total_n: usize, bone_idx: usize) -> usize {
    96 * mapped_m + QTS_STRIDE_BYTES + 2 * total_n + 2 * bone_idx
}

#[cfg(test)]
#[inline]
pub fn bone_qts_is_valid(q: &BoneQts) -> bool {
    if !q.quat.iter().all(|v| v.is_finite())
        || !q.trans.iter().all(|v| v.is_finite() && v.abs() < 1024.0)
        || !q.scale.iter().all(|v| v.is_finite() && v.abs() < 100.0)
    {
        return false;
    }
    let qn2 = q.quat[0] * q.quat[0]
        + q.quat[1] * q.quat[1]
        + q.quat[2] * q.quat[2]
        + q.quat[3] * q.quat[3];
    (0.25..=4.0).contains(&qn2)
}

#[inline]
pub fn sanitize_bone_qts(q: &BoneQts) -> BoneQts {
    let qn2 = q.quat[0] * q.quat[0]
        + q.quat[1] * q.quat[1]
        + q.quat[2] * q.quat[2]
        + q.quat[3] * q.quat[3];
    let quat = if (0.25..=4.0).contains(&qn2) {
        q.quat
    } else if qn2.is_finite() && qn2 >= 1e-12 {
        let inv = qn2.sqrt().recip();
        [q.quat[0] * inv, q.quat[1] * inv, q.quat[2] * inv, q.quat[3] * inv]
    } else {
        [0.0, 0.0, 0.0, 1.0]
    };
    BoneQts {
        quat,
        trans: q.trans,
        pad0: if q.pad0.is_finite() { q.pad0 } else { 0.0 },
        scale: q.scale,
        pad1: if q.pad1.is_finite() { q.pad1 } else { 0.0 },
    }
}

/// Validates and sanitizes a QTS bone slice in-place.
/// Rejects slices containing non-finite floats, out-of-range translations (`>= 1024 m`)
/// or scales (`>= 100`), or where fewer than half of the entries have unit-ish
/// quaternions (indicating uninitialized/corrupt memory). Isolated helper/dummy bones
/// with degenerate quaternions (common in 817-bone LOD-0 skeletons) are normalized or
/// clamped to identity `[0, 0, 0, 1]` rather than dropping the entire skeleton pose.
pub fn sanitize_qts_slice(bones: &mut [BoneQts]) -> bool {
    if bones.is_empty() {
        return false;
    }
    let mut valid_quats = 0usize;
    for q in bones.iter() {
        if !q.quat.iter().all(|v| v.is_finite())
            || !q.trans.iter().all(|v| v.is_finite() && v.abs() < 1024.0)
            || !q.scale.iter().all(|v| v.is_finite() && v.abs() < 100.0)
        {
            return false;
        }
        let qn2 = q.quat[0] * q.quat[0]
            + q.quat[1] * q.quat[1]
            + q.quat[2] * q.quat[2]
            + q.quat[3] * q.quat[3];
        if (0.25..=4.0).contains(&qn2) {
            valid_quats += 1;
        }
    }
    if valid_quats * 2 < bones.len() {
        return false;
    }
    for q in bones.iter_mut() {
        *q = sanitize_bone_qts(q);
    }
    true
}

/// Deterministic non-zero 64-bit FNV-1a layout hash over skeleton topology
/// (`N`, `M`, descriptor bone IDs, `remap[0..N]`, `parent[0..N]`). Zero raw
/// pointers are ever hashed so layouts match across sessions and clips.
pub fn compute_bone_layout_hash(
    total_n: u32,
    mapped_m: u32,
    bone_ids: &[u32],
    remap: &[i16],
    parent: &[i16],
) -> u64 {
    const FNV_OFFSET: u64 = 0xCBF2_9CE4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01B3;
    let mut h = FNV_OFFSET;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(FNV_PRIME);
        }
    };
    feed(&total_n.to_le_bytes());
    feed(&mapped_m.to_le_bytes());
    feed(&(bone_ids.len() as u32).to_le_bytes());
    for &id in bone_ids {
        feed(&id.to_le_bytes());
    }
    for &r in remap {
        feed(&r.to_le_bytes());
    }
    for &p in parent {
        feed(&p.to_le_bytes());
    }
    if h == 0 { 1 } else { h }
}

fn fnv1a_32_str(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for &b in bytes {
        h ^= u32::from(b.to_ascii_lowercase());
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Writes `src_bones` into a raw retail `crSkeleton::data` byte slice (`(2*live_m+1)*48` B)
/// according to `pose_flags`, clamping safely to `live_m` on LOD differences.
/// Returns the number of QTS entries written (0 if invalid).
pub fn apply_override_to_raw_qts_buffer(
    dst_data: &mut [u8],
    live_m: usize,
    src_bones: &[BoneQts],
    pose_flags: u32,
) -> usize {
    if live_m == 0 || live_m > MAX_BONES_PER_BANK || src_bones.is_empty() {
        return 0;
    }
    let Some(live_entries) = qts_entry_count(live_m) else {
        return 0;
    };
    let req_bytes = live_entries * QTS_STRIDE_BYTES;
    if dst_data.len() < req_bytes {
        return 0;
    }

    let is_dual_bank = if (pose_flags & PUPPET_POSE_BONES_DUAL_BANK) != 0 {
        src_bones.len() >= 3 && src_bones.len() % 2 == 1
    } else if (pose_flags & PUPPET_POSE_BONES_ACCUM_ONLY) != 0 {
        false
    } else {
        // AUTO: dual-bank if exact `2*live_m + 1`, or odd count > live_m.
        src_bones.len() == live_entries
            || (src_bones.len() > live_m && src_bones.len() >= 3 && src_bones.len() % 2 == 1)
    };

    let write_qts = |buf: &mut [u8], byte_off: usize, q: &BoneQts| {
        let s = sanitize_bone_qts(q);
        // SAFETY: `BoneQts` is `#[repr(C)]`, 48 bytes of plain `f32`, aligned 4.
        let src_bytes = unsafe {
            std::slice::from_raw_parts((&s as *const BoneQts) as *const u8, QTS_STRIDE_BYTES)
        };
        buf[byte_off..byte_off + QTS_STRIDE_BYTES].copy_from_slice(src_bytes);
    };

    if is_dual_bank {
        let src_m = (src_bones.len() - 1) / 2;
        let k = src_m.min(live_m);
        // Bank 1 (local QTS): `0..k`
        for j in 0..k {
            write_qts(dst_data, qts_bank1_offset(j), &src_bones[j]);
        }
        // Special Root QTS: `src[src_m]` -> `dst[live_m]`
        write_qts(dst_data, qts_root_offset(live_m), &src_bones[src_m]);
        // Bank 2 (object-space accumulated QTS): `src[src_m + 1 .. src_m + 1 + k]` -> `dst[live_m + 1 ..]`
        for j in 0..k {
            write_qts(
                dst_data,
                qts_bank2_offset(live_m, j),
                &src_bones[src_m + 1 + j],
            );
        }
        2 * k + 1
    } else {
        let k = src_bones.len().min(live_m);
        for j in 0..k {
            write_qts(dst_data, qts_bank2_offset(live_m, j), &src_bones[j]);
        }
        k
    }
}

#[inline]
pub fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

#[inline]
pub fn quat_conj(q: [f32; 4]) -> [f32; 4] {
    [-q[0], -q[1], -q[2], q[3]]
}

#[inline]
pub fn quat_norm(q: [f32; 4]) -> [f32; 4] {
    let n2 = q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
    if !n2.is_finite() || n2 < 1e-12 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let inv = n2.sqrt().recip();
    [q[0] * inv, q[1] * inv, q[2] * inv, q[3] * inv]
}

#[inline]
pub fn quat_rotate_vec3(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let qx = q[0];
    let qy = q[1];
    let qz = q[2];
    let qw = q[3];
    let tx = 2.0 * (qy * v[2] - qz * v[1]);
    let ty = 2.0 * (qz * v[0] - qx * v[2]);
    let tz = 2.0 * (qx * v[1] - qy * v[0]);
    [
        v[0] + qw * tx + (qy * tz - qz * ty),
        v[1] + qw * ty + (qz * tx - qx * tz),
        v[2] + qw * tz + (qx * ty - qy * tx),
    ]
}

/// Angular difference in degrees between two XYZW quaternions (`[0, 180]`).
pub fn quat_angle_deg(a: [f32; 4], b: [f32; 4]) -> f32 {
    let na = quat_norm(a);
    let nb = quat_norm(b);
    let dot = (na[0] * nb[0] + na[1] * nb[1] + na[2] * nb[2] + na[3] * nb[3])
        .abs()
        .clamp(0.0, 1.0);
    (2.0 * dot.acos()).to_degrees()
}

/// Applies a rigid local rotation `delta_quat` (XYZW) at logical bone `target_bone_idx`
/// and propagates it rigidly across all descendants in Bank 2 (object space) while
/// updating Bank 1 for `target_bone_idx`. This preserves every `0x4da50b0` extra offset
/// and keeps child joints (forearm/hand/fingers) attached to the twisted upper arm.
/// Returns the count of mapped bones rotated.
pub fn apply_bone_subtree_twist(
    qts: &mut [BoneQts],
    mapped_m: usize,
    remap: &[i16],
    parent: &[i16],
    target_bone_idx: usize,
    delta_quat: [f32; 4],
) -> usize {
    let n = remap.len().min(parent.len());
    if mapped_m == 0 || qts.len() < 2 * mapped_m + 1 || target_bone_idx >= n {
        return 0;
    }
    let root_mapped = remap[target_bone_idx];
    if root_mapped < 0 || (root_mapped as usize) >= mapped_m {
        return 0;
    }
    let u = root_mapped as usize;
    let dq = quat_norm(delta_quat);

    // Update Bank 1 local orientation for target bone.
    qts[u].quat = quat_norm(quat_mul(qts[u].quat, dq));

    // Compute exact object-space rotation `R = q_u * dq * conj(q_u)` around shoulder pivot `P`.
    let bank2_base = mapped_m + 1;
    let q_u = quat_norm(qts[bank2_base + u].quat);
    let pivot = qts[bank2_base + u].trans;
    let r_obj = quat_norm(quat_mul(quat_mul(q_u, dq), quat_conj(q_u)));

    // Mark `target_bone_idx` and all its descendants by walking `parent[]`.
    let mut in_subtree = vec![false; n];
    in_subtree[target_bone_idx] = true;
    for i in 0..n {
        if in_subtree[i] {
            continue;
        }
        let mut cur = i;
        for _ in 0..n {
            let p = parent[cur];
            if p < 0 || (p as usize) >= n || (p as usize) == cur {
                break;
            }
            let pu = p as usize;
            if in_subtree[pu] {
                in_subtree[i] = true;
                break;
            }
            cur = pu;
        }
    }

    let mut rotated = 0usize;
    let mut touched_mapped = vec![false; mapped_m];
    for i in 0..n {
        if !in_subtree[i] {
            continue;
        }
        let m = remap[i];
        if m < 0 || (m as usize) >= mapped_m {
            continue;
        }
        let j = m as usize;
        if touched_mapped[j] {
            continue;
        }
        touched_mapped[j] = true;
        let b2 = &mut qts[bank2_base + j];
        let rel = [
            b2.trans[0] - pivot[0],
            b2.trans[1] - pivot[1],
            b2.trans[2] - pivot[2],
        ];
        let rot_rel = quat_rotate_vec3(r_obj, rel);
        b2.trans = [
            pivot[0] + rot_rel[0],
            pivot[1] + rot_rel[1],
            pivot[2] + rot_rel[2],
        ];
        b2.quat = quat_norm(quat_mul(r_obj, b2.quat));
        rotated += 1;
    }
    rotated
}

/// Candidate entity considered for per-skeleton capture watch set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptureCandidate {
    pub stable_id: u64,
    pub entity_ptr: usize,
    pub dist_sq: f32,
    pub is_player: bool,
    pub is_puppet: bool,
}

/// Pure selector for the capture watch set: player first + nearest non-puppet peds,
/// capped by `min(max_pose_entities, MAX_CAPTURE_ENTITIES)`.
#[cfg(test)]
pub fn select_capture_entities(
    candidates: &[CaptureCandidate],
    max_pose_entities: u32,
) -> Vec<CaptureCandidate> {
    let limit = (max_pose_entities as usize).min(MAX_CAPTURE_ENTITIES);
    if limit == 0 {
        return Vec::new();
    }
    let mut ordered = order_capture_candidates(candidates);
    ordered.truncate(limit);
    ordered
}

/// The title keeps birds, fish and dogs among its people, and on a busy pavement the pigeons are
/// the nearest: of the 32 whose movement is recorded 11 were pigeons there, and up to 21 were fish
/// and gulls on the road bridge (recordings of 26 Dec 2026). The body of a person alone has 560
/// joints, the largest animal seen had 104.
const PERSON_JOINTS_LEAST: u32 = 400;
/// An animal counts as so many times as far away as it is.
const ANIMAL_FARTHER: f32 = 3.0;

/// Whether this one of the title's people is an animal; one without a skeleton is none.
///
/// # Safety
/// Script thread; `ent` is a live entity of the title's ped pool.
pub unsafe fn is_animal(image_base: usize, ent: usize) -> bool {
    unsafe { resolve_entity_skeleton(image_base, ent) }.is_some_and(|h| h.total_n < PERSON_JOINTS_LEAST)
}

/// The squared distance by which those are chosen whose movement is recorded.
pub fn rank_distance(dist_sq: f32, animal: bool) -> f32 {
    if animal {
        dist_sq * ANIMAL_FARTHER * ANIMAL_FARTHER
    } else {
        dist_sq
    }
}

/// Orders all eligible non-puppet capture candidates (player first, then nearest peds
/// by `dist_sq` + deterministic `stable_id` tie-break) without truncating before
/// skeleton resolution, so entities without an active skeleton don't shrink the watch set.
pub fn order_capture_candidates(candidates: &[CaptureCandidate]) -> Vec<CaptureCandidate> {
    let mut out = Vec::with_capacity(candidates.len());
    if let Some(&player) = candidates
        .iter()
        .find(|c| c.is_player && !c.is_puppet && c.entity_ptr != 0)
    {
        out.push(player);
    }
    let mut others: Vec<CaptureCandidate> = candidates
        .iter()
        .copied()
        .filter(|c| !c.is_player && !c.is_puppet && c.entity_ptr != 0 && c.dist_sq.is_finite())
        .collect();
    others.sort_by(|a, b| {
        a.dist_sq
            .total_cmp(&b.dist_sq)
            .then_with(|| a.stable_id.cmp(&b.stable_id))
    });
    out.extend(others);
    out
}

// ---------------------------------------------------------------------------
// Lock-free RCU lookup table & preallocated per-entity capture rings
// ---------------------------------------------------------------------------

pub const WATCH_EMPTY: u8 = 0;
pub const WATCH_CAPTURE: u8 = 1;
pub const WATCH_OVERRIDE: u8 = 2;

pub const WATCH_FLAG_IS_PLAYER: u8 = 1 << 0;
pub const WATCH_FLAG_IS_PROBE_PUPPET: u8 = 1 << 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WatchEntry {
    pub skel_ptr: usize,
    pub kind: u8,
    pub slot_idx: u16,
    pub flags: u8,
}

/// Fixed-size power-of-2 open-addressed pointer lookup table (zero heap alloc).
#[derive(Clone)]
pub struct WatchHashTable {
    count: usize,
    entries: [WatchEntry; RCU_TABLE_CAP],
}

impl WatchHashTable {
    pub const fn new() -> Self {
        Self {
            count: 0,
            entries: [WatchEntry {
                skel_ptr: 0,
                kind: WATCH_EMPTY,
                slot_idx: 0,
                flags: 0,
            }; RCU_TABLE_CAP],
        }
    }

    pub fn clear(&mut self) {
        self.count = 0;
        for e in &mut self.entries {
            e.skel_ptr = 0;
            e.kind = WATCH_EMPTY;
            e.slot_idx = 0;
            e.flags = 0;
        }
    }

    #[cfg(test)]
    #[inline]
    pub fn len(&self) -> usize {
        self.count
    }

    #[inline]
    fn hash_ptr(ptr: usize) -> usize {
        // Fibonacci hash of aligned 64-bit pointer into `0..RCU_TABLE_CAP`.
        let shift = (usize::BITS as usize) - (RCU_TABLE_CAP.trailing_zeros() as usize);
        ptr.wrapping_mul(0x9E37_79B9_7F4A_7C15usize) >> shift
    }

    /// Inserts or replaces an entry for `entry.skel_ptr`. Returns `false` if full or zero ptr.
    pub fn insert(&mut self, entry: WatchEntry) -> bool {
        if entry.skel_ptr == 0 || entry.kind == WATCH_EMPTY {
            return false;
        }
        let mask = RCU_TABLE_CAP - 1;
        let mut idx = Self::hash_ptr(entry.skel_ptr) & mask;
        for _ in 0..RCU_TABLE_CAP {
            let slot = &mut self.entries[idx];
            if slot.skel_ptr == 0 {
                *slot = entry;
                self.count += 1;
                return true;
            }
            if slot.skel_ptr == entry.skel_ptr {
                *slot = entry;
                return true;
            }
            idx = (idx + 1) & mask;
        }
        false
    }

    #[inline]
    pub fn lookup(&self, skel_ptr: usize) -> Option<WatchEntry> {
        if self.count == 0 || skel_ptr == 0 {
            return None;
        }
        let mask = RCU_TABLE_CAP - 1;
        let mut idx = Self::hash_ptr(skel_ptr) & mask;
        for _ in 0..RCU_TABLE_CAP {
            let slot = self.entries[idx];
            if slot.skel_ptr == 0 {
                return None;
            }
            if slot.skel_ptr == skel_ptr {
                return Some(slot);
            }
            idx = (idx + 1) & mask;
        }
        None
    }
}

/// Preallocated immutable override payload for one host-owned puppet skeleton.
#[derive(Clone)]
pub struct OverrideSlot {
    pub puppet_id: u64,
    pub pose_flags: u32,
    pub qts_len: u32,
    pairing_slot: u16,
    pub qts: [BoneQts; MAX_QTS_PER_ENTITY],
}

impl Default for OverrideSlot {
    fn default() -> Self {
        Self {
            puppet_id: 0,
            pose_flags: 0,
            qts_len: 0,
            pairing_slot: 0,
            qts: [BoneQts::default(); MAX_QTS_PER_ENTITY],
        }
    }
}

/// One slot in a per-entity triple-buffered capture ring (seqlock-guarded).
/// Stores Bank 2 (object-space accumulated QTS, `M <= MAX_CAPTURE_QTS_PER_ENTITY` entries).
pub struct CapturedPoseSlot {
    seq: AtomicU64,
    skel_ptr: usize,
    data_ptr: usize,
    total_n: u32,
    mapped_m: u32,
    lod_level: u8,
    flags: u8,
    qts_len: u32,
    qts: [BoneQts; MAX_CAPTURE_QTS_PER_ENTITY],
}

impl CapturedPoseSlot {
    fn new_boxed_array() -> Box<[UnsafeCell<Self>; ENTITY_RING_SLOTS]> {
        let mut v: Vec<UnsafeCell<Self>> = Vec::with_capacity(ENTITY_RING_SLOTS);
        for _ in 0..ENTITY_RING_SLOTS {
            v.push(UnsafeCell::new(Self {
                seq: AtomicU64::new(0),
                skel_ptr: 0,
                data_ptr: 0,
                total_n: 0,
                mapped_m: 0,
                lod_level: 0,
                flags: 0,
                qts_len: 0,
                qts: [BoneQts::default(); MAX_CAPTURE_QTS_PER_ENTITY],
            }));
        }
        v.into_boxed_slice()
            .try_into()
            .unwrap_or_else(|_| unreachable!())
    }
}

/// Per-entity capture hit rate snapshot reported by `scene-pose-probe`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EntityHitStat {
    pub stable_id: u64,
    pub skel_ptr: usize,
    pub is_player: bool,
    pub hits_1s: u64,
    pub hits_total: u64,
    pub total_n: u32,
    pub mapped_m: u32,
    pub lod_level: u8,
    pub has_sample: bool,
}

/// Preallocated, zero-allocation triple-buffered seqlock capture ring for one entity.
pub struct EntityCaptureRing {
    stable_id: AtomicU64,
    skel_ptr: AtomicUsize,
    layout_hash: AtomicU64,
    is_player: AtomicBool,
    hits_1s: AtomicU64,
    hits_total: AtomicU64,
    last_total_n: AtomicU32,
    last_mapped_m: AtomicU32,
    last_lod: AtomicU8,
    latest: AtomicUsize,
    has_sample: AtomicBool,
    write_lock: AtomicBool,
    slots: Box<[UnsafeCell<CapturedPoseSlot>; ENTITY_RING_SLOTS]>,
}

// SAFETY: Concurrent access is synchronized by `write_lock` (writers) and per-slot
// even/odd `seq` counters + `Acquire`/`Release` fences (readers).
unsafe impl Sync for EntityCaptureRing {}

impl EntityCaptureRing {
    pub fn new() -> Self {
        Self {
            stable_id: AtomicU64::new(0),
            skel_ptr: AtomicUsize::new(0),
            layout_hash: AtomicU64::new(0),
            is_player: AtomicBool::new(false),
            hits_1s: AtomicU64::new(0),
            hits_total: AtomicU64::new(0),
            last_total_n: AtomicU32::new(0),
            last_mapped_m: AtomicU32::new(0),
            last_lod: AtomicU8::new(0),
            latest: AtomicUsize::new(0),
            has_sample: AtomicBool::new(false),
            write_lock: AtomicBool::new(false),
            slots: CapturedPoseSlot::new_boxed_array(),
        }
    }

    /// Runs `change` while no worker writes a pose: one that is still busy with the last owner's
    /// joints must not hand them to the next owner. The copy it may hold takes microseconds; a
    /// thread that never comes back (the game ends) is not waited for.
    fn without_writer(&self, change: impl FnOnce()) {
        let mut held = false;
        for round in 0..2_000u32 {
            held = self
                .write_lock
                .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
                .is_ok();
            if held {
                break;
            }
            if round < 200 {
                std::hint::spin_loop();
            } else {
                std::thread::yield_now();
            }
        }
        change();
        if held {
            self.write_lock.store(false, Ordering::Release);
        }
    }

    pub fn bind(&self, stable_id: u64, skel_ptr: usize, layout_hash: u64, is_player: bool) {
        let prev_id = self.stable_id.load(Ordering::Acquire);
        let prev_skel = self.skel_ptr.load(Ordering::Acquire);
        if prev_id != stable_id || prev_skel != skel_ptr {
            self.without_writer(|| {
                self.forget_sample();
                self.stable_id.store(stable_id, Ordering::Release);
                self.skel_ptr.store(skel_ptr, Ordering::Release);
            });
        }
        self.is_player.store(is_player, Ordering::Relaxed);
        self.layout_hash.store(layout_hash, Ordering::Release);
    }

    pub fn clear(&self) {
        self.without_writer(|| {
            self.forget_sample();
            self.stable_id.store(0, Ordering::Release);
            self.skel_ptr.store(0, Ordering::Release);
        });
        self.layout_hash.store(0, Ordering::Release);
        self.is_player.store(false, Ordering::Relaxed);
    }

    fn forget_sample(&self) {
        self.has_sample.store(false, Ordering::Release);
        self.hits_1s.store(0, Ordering::Relaxed);
        self.hits_total.store(0, Ordering::Relaxed);
        self.last_total_n.store(0, Ordering::Relaxed);
        self.last_mapped_m.store(0, Ordering::Relaxed);
        self.last_lod.store(0, Ordering::Relaxed);
    }

    pub fn take_hit_stat(&self) -> Option<EntityHitStat> {
        let stable_id = self.stable_id.load(Ordering::Acquire);
        let skel_ptr = self.skel_ptr.load(Ordering::Acquire);
        if stable_id == 0 || skel_ptr == 0 {
            return None;
        }
        Some(EntityHitStat {
            stable_id,
            skel_ptr,
            is_player: self.is_player.load(Ordering::Relaxed),
            hits_1s: self.hits_1s.swap(0, Ordering::Relaxed),
            hits_total: self.hits_total.load(Ordering::Relaxed),
            total_n: self.last_total_n.load(Ordering::Relaxed),
            mapped_m: self.last_mapped_m.load(Ordering::Relaxed),
            lod_level: self.last_lod.load(Ordering::Relaxed),
            has_sample: self.has_sample.load(Ordering::Acquire),
        })
    }

    /// Writes raw contiguous retail Bank-2 QTS bytes (`M * 48` B) from a worker or main thread.
    /// Zero allocation; non-blocking (skips if already contended on the exact same ring).
    /// Returns bytes written on success, `0` on bounds rejection or contention.
    pub fn write_raw(
        &self,
        skel_ptr: usize,
        data_ptr: usize,
        total_n: u32,
        mapped_m: u32,
        lod_level: u8,
        flags: u8,
        raw_bank2_bytes: &[u8],
    ) -> usize {
        let m = mapped_m as usize;
        if m == 0 || m > MAX_CAPTURE_QTS_PER_ENTITY {
            return 0;
        }
        let byte_len = m * QTS_STRIDE_BYTES;
        if raw_bank2_bytes.len() < byte_len {
            return 0;
        }
        if self
            .write_lock
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return 0;
        }
        // The ring went to somebody else while the title put this pose together.
        if self.skel_ptr.load(Ordering::Acquire) != skel_ptr {
            self.write_lock.store(false, Ordering::Release);
            return 0;
        }

        let next_idx = (self.latest.load(Ordering::Relaxed) + 1) % ENTITY_RING_SLOTS;
        // SAFETY: `write_lock` serializes all writers to this ring; readers check `seq`.
        let slot = unsafe { &mut *self.slots[next_idx].get() };
        let s = slot.seq.load(Ordering::Relaxed);
        let odd = (s & !1).wrapping_add(1);
        slot.seq.store(odd, Ordering::Release);
        fence(Ordering::Release);

        slot.skel_ptr = skel_ptr;
        slot.data_ptr = data_ptr;
        slot.total_n = total_n;
        slot.mapped_m = mapped_m;
        slot.lod_level = lod_level;
        slot.flags = flags;
        slot.qts_len = m as u32;
        // SAFETY: `BoneQts` is 48 bytes `#[repr(C)]` plain floats; `byte_len <= MAX_CAPTURE_QTS_PER_ENTITY * 48`.
        unsafe {
            std::ptr::copy_nonoverlapping(
                raw_bank2_bytes.as_ptr(),
                slot.qts.as_mut_ptr() as *mut u8,
                byte_len,
            );
        }

        fence(Ordering::Release);
        slot.seq.store(odd.wrapping_add(1), Ordering::Release);
        self.latest.store(next_idx, Ordering::Release);
        self.last_total_n.store(total_n, Ordering::Relaxed);
        self.last_mapped_m.store(mapped_m, Ordering::Relaxed);
        self.last_lod.store(lod_level, Ordering::Relaxed);
        self.hits_1s.fetch_add(1, Ordering::Relaxed);
        self.hits_total.fetch_add(1, Ordering::Relaxed);
        self.has_sample.store(true, Ordering::Release);
        self.write_lock.store(false, Ordering::Release);
        byte_len
    }

    /// Tear-free seqlock read of the latest committed Bank-2 QTS bank into `out_qts`.
    /// Returns `Some((entries_appended, layout_hash, total_n, mapped_m))` if a valid
    /// sample exists for `expected_stable_id` and fits within `max_append`.
    pub fn read_latest_into(
        &self,
        expected_stable_id: u64,
        out_qts: &mut Vec<BoneQts>,
        max_append: usize,
    ) -> Option<(usize, u64, u32, u32)> {
        if expected_stable_id == 0
            || !self.has_sample.load(Ordering::Acquire)
            || self.stable_id.load(Ordering::Acquire) != expected_stable_id
        {
            return None;
        }
        let layout_hash = self.layout_hash.load(Ordering::Acquire);
        let base_len = out_qts.len();

        for _attempt in 0..3 {
            let idx = self.latest.load(Ordering::Acquire) % ENTITY_RING_SLOTS;
            // SAFETY: We validate tear-freedom via the even/odd `seq` check below.
            let slot = unsafe { &*self.slots[idx].get() };
            let s1 = slot.seq.load(Ordering::Acquire);
            if (s1 & 1) != 0 || s1 == 0 {
                continue;
            }
            let count = slot.qts_len as usize;
            let total_n = slot.total_n;
            let mapped_m = slot.mapped_m;
            if count == 0 || count > MAX_CAPTURE_QTS_PER_ENTITY || count > max_append {
                return None;
            }
            out_qts.truncate(base_len);
            out_qts.extend_from_slice(&slot.qts[..count]);
            fence(Ordering::Acquire);
            let s2 = slot.seq.load(Ordering::Acquire);
            if s1 == s2 {
                if sanitize_qts_slice(&mut out_qts[base_len..]) {
                    return Some((count, layout_hash, total_n, mapped_m));
                }
                out_qts.truncate(base_len);
                return None;
            }
        }
        out_qts.truncate(base_len);
        None
    }

    #[cfg(test)]
    pub fn latest_meta(&self) -> Option<(u64, usize, u64, u32, u32)> {
        if !self.has_sample.load(Ordering::Acquire) {
            return None;
        }
        let idx = self.latest.load(Ordering::Acquire) % ENTITY_RING_SLOTS;
        let slot = unsafe { &*self.slots[idx].get() };
        let s1 = slot.seq.load(Ordering::Acquire);
        if (s1 & 1) != 0 || s1 == 0 {
            return None;
        }
        let tn = slot.total_n;
        let mm = slot.mapped_m;
        fence(Ordering::Acquire);
        if slot.seq.load(Ordering::Acquire) != s1 {
            return None;
        }
        Some((
            self.stable_id.load(Ordering::Acquire),
            self.skel_ptr.load(Ordering::Acquire),
            self.layout_hash.load(Ordering::Acquire),
            tn,
            mm,
        ))
    }
}

/// One generation of the immutable RCU watch table + puppet override QTS buffers.
pub struct PoseRcuGenData {
    pub table: WatchHashTable,
    pub overrides: Box<[OverrideSlot; MAX_OVERRIDE_PUPPETS]>,
    pub capture_count: usize,
    pub override_count: usize,
}

impl PoseRcuGenData {
    fn new() -> Self {
        let mut ov = Vec::with_capacity(MAX_OVERRIDE_PUPPETS);
        for _ in 0..MAX_OVERRIDE_PUPPETS {
            ov.push(OverrideSlot::default());
        }
        Self {
            table: WatchHashTable::new(),
            overrides: ov.into_boxed_slice().try_into().unwrap_or_else(|_| unreachable!()),
            capture_count: 0,
            override_count: 0,
        }
    }
}

struct PoseRcuGen {
    readers: AtomicU32,
    data: UnsafeCell<PoseRcuGenData>,
}

// SAFETY: Writers only mutate a generation while it is NOT `active_gen` AND `readers == 0`.
// Readers increment `readers` with `SeqCst` and re-verify `active_gen` before reading.
unsafe impl Sync for PoseRcuGen {}

/// Capture target descriptor published by main thread into the RCU watch table.
#[derive(Clone, Copy, Debug)]
pub struct CaptureTarget {
    pub stable_id: u64,
    pub skel_ptr: usize,
    pub layout_hash: u64,
    pub is_player: bool,
}

/// Puppet override target published by main thread into the RCU watch table.
/// ONLY constructed from host-owned `SceneLeaseManager` puppets.
pub struct OverrideTarget<'a> {
    pub puppet_id: u64,
    pub skel_ptr: usize,
    /// The skeleton its pieces are drawn with, if that is another one; else 0.
    pub pieces_skel_ptr: usize,
    pub pose_flags: u32,
    pub bones: &'a [BoneQts],
    pub is_probe_puppet: bool,
}

/// Lock-free 4-generation RCU table + preallocated capture rings & per-puppet pairings.
pub struct PoseRcu {
    active_gen: AtomicUsize,
    override_active_count: AtomicU32,
    gens: [PoseRcuGen; RCU_GENS],
    capture_rings: Box<[EntityCaptureRing; MAX_CAPTURE_ENTITIES]>,
    override_pairings: Box<[PersonPairing; MAX_OVERRIDE_PUPPETS]>,
}

pub struct RcuReadGuard<'a> {
    rcu: &'a PoseRcu,
    gen_idx: usize,
}

impl<'a> RcuReadGuard<'a> {
    #[inline]
    pub fn data(&self) -> &PoseRcuGenData {
        // SAFETY: `readers[gen_idx] >= 1` prevents any writer from mutating `gens[gen_idx]`.
        unsafe { &*self.rcu.gens[self.gen_idx].data.get() }
    }
}

impl Drop for RcuReadGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        self.rcu.gens[self.gen_idx]
            .readers
            .fetch_sub(1, Ordering::Release);
    }
}

impl PoseRcu {
    pub fn new() -> Box<Self> {
        let mut rings = Vec::with_capacity(MAX_CAPTURE_ENTITIES);
        for _ in 0..MAX_CAPTURE_ENTITIES {
            rings.push(EntityCaptureRing::new());
        }
        let capture_rings: Box<[EntityCaptureRing; MAX_CAPTURE_ENTITIES]> = rings
            .into_boxed_slice()
            .try_into()
            .unwrap_or_else(|_| unreachable!());

        let mut pairings = Vec::with_capacity(MAX_OVERRIDE_PUPPETS);
        for _ in 0..MAX_OVERRIDE_PUPPETS {
            pairings.push(PersonPairing::new());
        }
        let override_pairings: Box<[PersonPairing; MAX_OVERRIDE_PUPPETS]> = pairings
            .into_boxed_slice()
            .try_into()
            .unwrap_or_else(|_| unreachable!());

        Box::new(Self {
            active_gen: AtomicUsize::new(0),
            override_active_count: AtomicU32::new(0),
            gens: std::array::from_fn(|_| PoseRcuGen {
                readers: AtomicU32::new(0),
                data: UnsafeCell::new(PoseRcuGenData::new()),
            }),
            capture_rings,
            override_pairings,
        })
    }

    /// Lock-free reader acquisition (safe on main + arbitrary animation worker threads).
    #[inline]
    pub fn acquire_read(&self) -> RcuReadGuard<'_> {
        loop {
            let g = self.active_gen.load(Ordering::SeqCst);
            self.gens[g].readers.fetch_add(1, Ordering::SeqCst);
            if self.active_gen.load(Ordering::SeqCst) == g {
                return RcuReadGuard { rcu: self, gen_idx: g };
            }
            self.gens[g].readers.fetch_sub(1, Ordering::Release);
        }
    }

    #[inline]
    pub fn override_active_count(&self) -> u32 {
        self.override_active_count.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn capture_ring(&self, slot_idx: usize) -> Option<&EntityCaptureRing> {
        self.capture_rings.get(slot_idx)
    }

    #[inline]
    fn override_pairing(&self, slot_idx: usize) -> Option<&PersonPairing> {
        self.override_pairings.get(slot_idx)
    }

    /// Finds an inactive generation with zero active readers.
    fn pick_spare_gen(&self) -> Option<usize> {
        let cur = self.active_gen.load(Ordering::SeqCst);
        for step in 1..RCU_GENS {
            let cand = (cur + step) % RCU_GENS;
            if self.gens[cand].readers.load(Ordering::SeqCst) == 0 {
                return Some(cand);
            }
        }
        None
    }

    /// Publishes a new immutable watch table + override buffers on the main script thread.
    /// Zero allocations. Returns `false` only if all spare generations are momentarily
    /// pinned by straggling workers (caller keeps previous table for this frame).
    pub fn publish(
        &self,
        captures: &[CaptureTarget],
        overrides: &[OverrideTarget<'_>],
    ) -> bool {
        let Some(next_g) = self.pick_spare_gen() else {
            return false;
        };

        // Bind capture rings (preserving existing ring contents when `stable_id` + `skel_ptr`
        // match so we don't drop samples across frames).
        let cap_n = captures.len().min(MAX_CAPTURE_ENTITIES);
        // SAFETY: `next_g != active_gen` and `readers[next_g] == 0`.
        let dst = unsafe { &mut *self.gens[next_g].data.get() };
        dst.table.clear();
        dst.capture_count = 0;
        dst.override_count = 0;

        // Track which capture ring slots are still bound to active capture targets.
        let mut ring_used = [false; MAX_CAPTURE_ENTITIES];
        let mut target_ring = [usize::MAX; MAX_CAPTURE_ENTITIES];

        // First pass: reuse existing ring slots whose `(stable_id, skel_ptr)` already match.
        for (ti, ct) in captures.iter().take(cap_n).enumerate() {
            if ct.skel_ptr == 0 || ct.stable_id == 0 {
                continue;
            }
            for ri in 0..MAX_CAPTURE_ENTITIES {
                if !ring_used[ri]
                    && self.capture_rings[ri].stable_id.load(Ordering::Acquire) == ct.stable_id
                    && self.capture_rings[ri].skel_ptr.load(Ordering::Acquire) == ct.skel_ptr
                {
                    ring_used[ri] = true;
                    target_ring[ti] = ri;
                    break;
                }
            }
        }
        // Second pass: assign free ring slots to new capture targets.
        for (ti, ct) in captures.iter().take(cap_n).enumerate() {
            if ct.skel_ptr == 0 || ct.stable_id == 0 || target_ring[ti] != usize::MAX {
                continue;
            }
            if let Some(ri) = (0..MAX_CAPTURE_ENTITIES).find(|&i| !ring_used[i]) {
                ring_used[ri] = true;
                target_ring[ti] = ri;
            }
        }
        // Clear unused rings so stale data is never read back.
        for (ri, &used) in ring_used.iter().enumerate() {
            if !used {
                self.capture_rings[ri].clear();
            }
        }
        for (ti, ct) in captures.iter().take(cap_n).enumerate() {
            let ri = target_ring[ti];
            if ri == usize::MAX {
                continue;
            }
            self.capture_rings[ri].bind(ct.stable_id, ct.skel_ptr, ct.layout_hash, ct.is_player);
            let flags = if ct.is_player { WATCH_FLAG_IS_PLAYER } else { 0 };
            if dst.table.insert(WatchEntry {
                skel_ptr: ct.skel_ptr,
                kind: WATCH_CAPTURE,
                slot_idx: ri as u16,
                flags,
            }) {
                dst.capture_count += 1;
            }
        }

        // Populate host-owned puppet overrides (overrides take precedence if ever identical).
        // Keep each puppet bound to the same per-person pairing slot across frames so its
        // worn-to-body map is built once until its skeleton descriptions or lengths change.
        let ov_n = overrides.len().min(MAX_OVERRIDE_PUPPETS);
        let mut pairing_used = [false; MAX_OVERRIDE_PUPPETS];
        let mut target_pairing = [usize::MAX; MAX_OVERRIDE_PUPPETS];
        let valid_ov = |ot: &OverrideTarget<'_>| {
            ot.skel_ptr != 0
                && ot.puppet_id != 0
                && !ot.bones.is_empty()
                && ot.bones.len() <= MAX_QTS_PER_ENTITY
        };
        for (oi, ot) in overrides.iter().take(ov_n).enumerate() {
            if !valid_ov(ot) {
                continue;
            }
            for pi in 0..MAX_OVERRIDE_PUPPETS {
                if !pairing_used[pi]
                    && self.override_pairings[pi].puppet_id.load(Ordering::Acquire) == ot.puppet_id
                {
                    pairing_used[pi] = true;
                    target_pairing[oi] = pi;
                    break;
                }
            }
        }
        for (oi, ot) in overrides.iter().take(ov_n).enumerate() {
            if !valid_ov(ot) || target_pairing[oi] != usize::MAX {
                continue;
            }
            if let Some(pi) = (0..MAX_OVERRIDE_PUPPETS).find(|&i| !pairing_used[i]) {
                pairing_used[pi] = true;
                target_pairing[oi] = pi;
            }
        }
        for (pi, &used) in pairing_used.iter().enumerate() {
            if !used {
                self.override_pairings[pi].clear();
            }
        }
        let mut ov_written = 0usize;
        for (oi, ot) in overrides.iter().take(ov_n).enumerate() {
            let pi = target_pairing[oi];
            if pi == usize::MAX {
                continue;
            }
            self.override_pairings[pi].bind(ot.puppet_id);
            let slot = &mut dst.overrides[ov_written];
            slot.puppet_id = ot.puppet_id;
            slot.pose_flags = ot.pose_flags;
            slot.qts_len = ot.bones.len() as u32;
            slot.pairing_slot = pi as u16;
            slot.qts[..ot.bones.len()].copy_from_slice(ot.bones);
            let flags = if ot.is_probe_puppet {
                WATCH_FLAG_IS_PROBE_PUPPET
            } else {
                0
            };
            if dst.table.insert(WatchEntry {
                skel_ptr: ot.skel_ptr,
                kind: WATCH_OVERRIDE,
                slot_idx: ov_written as u16,
                flags,
            }) {
                if ot.pieces_skel_ptr != 0 && ot.pieces_skel_ptr != ot.skel_ptr {
                    dst.table.insert(WatchEntry {
                        skel_ptr: ot.pieces_skel_ptr,
                        kind: WATCH_OVERRIDE,
                        slot_idx: ov_written as u16,
                        flags,
                    });
                }
                ov_written += 1;
            }
        }
        dst.override_count = ov_written;

        self.override_active_count
            .store(ov_written as u32, Ordering::Release);
        self.active_gen.store(next_g, Ordering::SeqCst);
        PUBLISHED.fetch_add(1, Ordering::AcqRel);
        true
    }

    /// Publishes an empty generation (0 captures, 0 overrides) and waits for a bounded
    /// RCU grace period so no worker thread is touching any old skeleton pointers.
    pub fn clear_all_and_sync(&self) {
        self.override_active_count.store(0, Ordering::Release);
        for _ in 0..64 {
            if self.publish(&[], &[]) {
                break;
            }
            std::hint::spin_loop();
        }
        self.synchronize_rcu();
        for p in self.override_pairings.iter() {
            p.release_memory();
        }
    }

    /// Clears all puppet overrides while preserving capture rings if needed, and waits
    /// for an RCU grace period before dying puppets are deleted via `DELETE_PED`/`DELETE_VEHICLE`.
    pub fn clear_overrides_and_sync(&self) {
        if self.override_active_count.load(Ordering::Acquire) == 0 {
            return;
        }
        self.override_active_count.store(0, Ordering::Release);
        // Publish an empty table briefly (capture targets will re-bind on the very next tick)
        // so zero override entries remain visible to worker threads.
        for _ in 0..64 {
            if self.publish(&[], &[]) {
                break;
            }
            std::hint::spin_loop();
        }
        self.synchronize_rcu();
        for p in self.override_pairings.iter() {
            p.release_memory();
        }
    }

    /// Takes the people `gone` out of the table and waits until no worker writes them any more,
    /// before they are deleted. All others keep their pose, and who is filmed their ring: when a
    /// film goes from one clip to the next, the people of the old one are deleted while those of
    /// the new one are on the screen already.
    pub fn drop_overrides_and_sync(&self, gone: impl Fn(u64) -> bool) {
        let mut next = None;
        for _ in 0..64 {
            next = self.pick_spare_gen();
            if next.is_some() {
                break;
            }
            std::hint::spin_loop();
        }
        let Some(next_g) = next else {
            return self.clear_overrides_and_sync();
        };
        let cur = self.active_gen.load(Ordering::SeqCst);
        // SAFETY: only the one publishing thread writes a table, and that is this one: the active
        // table stays as it is. `next_g` is another, with no reader (as in `publish`).
        let (src, dst) = unsafe { (&*self.gens[cur].data.get(), &mut *self.gens[next_g].data.get()) };
        dst.table.clear();
        dst.capture_count = src.capture_count;
        let mut now_at = [usize::MAX; MAX_OVERRIDE_PUPPETS];
        let mut kept = 0usize;
        for (i, slot) in src.overrides.iter().enumerate().take(src.override_count) {
            if gone(slot.puppet_id) {
                continue;
            }
            let to = &mut dst.overrides[kept];
            (to.puppet_id, to.pose_flags) = (slot.puppet_id, slot.pose_flags);
            (to.qts_len, to.pairing_slot) = (slot.qts_len, slot.pairing_slot);
            let len = slot.qts_len as usize;
            to.qts[..len].copy_from_slice(&slot.qts[..len]);
            now_at[i] = kept;
            kept += 1;
        }
        dst.override_count = kept;
        for entry in src.table.entries.iter().filter(|e| e.skel_ptr != 0) {
            let mut entry = *entry;
            if entry.kind == WATCH_OVERRIDE {
                match now_at.get(entry.slot_idx as usize) {
                    Some(&at) if at != usize::MAX => entry.slot_idx = at as u16,
                    _ => continue,
                }
            }
            dst.table.insert(entry);
        }
        self.override_active_count.store(kept as u32, Ordering::Release);
        self.active_gen.store(next_g, Ordering::SeqCst);
        self.synchronize_rcu();
        for p in self.override_pairings.iter() {
            let id = p.puppet_id.load(Ordering::Acquire);
            if id != 0 && gone(id) {
                p.release_memory();
            }
        }
    }

    /// Bounded grace-period barrier waiting for all inactive generations to drain to 0 readers.
    /// A worker needs some microseconds, but on a busy computer Windows may have put it aside in the
    /// middle for a while: then it is let run, for the skeleton it writes is deleted after this. One
    /// that never comes back (the game ends) is not waited for longer than [`WAIT_FOR_WORKERS`].
    pub fn synchronize_rcu(&self) {
        let cur = self.active_gen.load(Ordering::SeqCst);
        let any_busy = || {
            (0..RCU_GENS)
                .filter(|&g| g != cur)
                .any(|g| self.gens[g].readers.load(Ordering::SeqCst) != 0)
        };
        for _ in 0..10_000 {
            if !any_busy() {
                return;
            }
            std::hint::spin_loop();
        }
        let since = std::time::Instant::now();
        while any_busy() {
            if since.elapsed() > WAIT_FOR_WORKERS {
                tracing::warn!("scene-pose: a worker of the game holds a pose for too long; gone on without it");
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// Reads the latest captured pose for `stable_id` into `out_qts` (tear-free).
    pub fn read_captured_pose(
        &self,
        stable_id: u64,
        out_qts: &mut Vec<BoneQts>,
        max_append: usize,
    ) -> Option<(usize, u64, u32, u32)> {
        for ring in self.capture_rings.iter() {
            if ring.stable_id.load(Ordering::Acquire) == stable_id {
                return ring.read_latest_into(stable_id, out_qts, max_append);
            }
        }
        None
    }

    pub fn active_counts(&self) -> (usize, usize) {
        let g = self.acquire_read();
        (g.data().capture_count, g.data().override_count)
    }

    pub fn ready_capture_rings_count(&self) -> usize {
        self.capture_rings
            .iter()
            .filter(|r| r.has_sample.load(Ordering::Acquire))
            .count()
    }

    /// Collects and resets per-entity 1-second hit counters for all bound capture rings
    /// (player first, then remaining watched skeletons in stable order).
    pub fn take_entity_hit_stats(&self) -> Vec<EntityHitStat> {
        let mut out = Vec::with_capacity(MAX_CAPTURE_ENTITIES);
        for ring in self.capture_rings.iter() {
            if let Some(st) = ring.take_hit_stat() {
                out.push(st);
            }
        }
        out.sort_by(|a, b| {
            b.is_player
                .cmp(&a.is_player)
                .then_with(|| a.stable_id.cmp(&b.stable_id))
        });
        out
    }
}

// ---------------------------------------------------------------------------
// Global Stage B3 pose runtime state & detours
// (`0x4da4db0` + `0x48ab040` + `0x48ab3f0` + `0x4da4e20`)
// ---------------------------------------------------------------------------

static POSE_RCU: OnceLock<Box<PoseRcu>> = OnceLock::new();
static POSE_ORIG: AtomicUsize = AtomicUsize::new(0);
static POSE_COMPOSER_FAST_ORIG: AtomicUsize = AtomicUsize::new(0);
static POSE_COMPOSER_GEN_ORIG: AtomicUsize = AtomicUsize::new(0);
static PARTIAL_ORIG: AtomicUsize = AtomicUsize::new(0);
static POSE_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);
static POSE_COMPOSER_FAST_INSTALLED: AtomicBool = AtomicBool::new(false);
static POSE_COMPOSER_GEN_INSTALLED: AtomicBool = AtomicBool::new(false);
static PARTIAL_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);

// Lock-free telemetry counters (safe across main + worker threads).
static MAIN_TID: AtomicU32 = AtomicU32::new(0);
static TRACKED_PLAYER_SKEL: AtomicUsize = AtomicUsize::new(0);
static TRACKED_PROBE_PUPPET_SKEL: AtomicUsize = AtomicUsize::new(0);

static CALLS_TOTAL_1S: AtomicU64 = AtomicU64::new(0);
static CALLS_DB0_1S: AtomicU64 = AtomicU64::new(0);
static CALLS_FAST_1S: AtomicU64 = AtomicU64::new(0);
static CALLS_GEN_1S: AtomicU64 = AtomicU64::new(0);
static CALLS_WORKER_1S: AtomicU64 = AtomicU64::new(0);
static CALLS_PLAYER_1S: AtomicU64 = AtomicU64::new(0);
static CALLS_PUPPET_1S: AtomicU64 = AtomicU64::new(0);
static CALLS_TOTAL_ALL: AtomicU64 = AtomicU64::new(0);
static CALLS_DB0_ALL: AtomicU64 = AtomicU64::new(0);
static CALLS_FAST_ALL: AtomicU64 = AtomicU64::new(0);
static CALLS_GEN_ALL: AtomicU64 = AtomicU64::new(0);
static CALLS_PLAYER_ALL: AtomicU64 = AtomicU64::new(0);
static CALLS_PUPPET_ALL: AtomicU64 = AtomicU64::new(0);

static CAPTURE_HITS_1S: AtomicU64 = AtomicU64::new(0);
static CAPTURE_HITS_ALL: AtomicU64 = AtomicU64::new(0);
static CAPTURE_BYTES_1S: AtomicU64 = AtomicU64::new(0);
static CAPTURE_BYTES_ALL: AtomicU64 = AtomicU64::new(0);
static CAPTURE_SKIPPED_CAP: AtomicU64 = AtomicU64::new(0);

static OVERRIDE_HITS_1S: AtomicU64 = AtomicU64::new(0);
static OVERRIDE_HITS_ALL: AtomicU64 = AtomicU64::new(0);
/// Poses written into another detail level than they were recorded with.
static OVERRIDE_ACROSS_LEVELS_ALL: AtomicU64 = AtomicU64::new(0);
/// Poses whose joints were also written as seen from their parents.
static LOCAL_BANK_ALL: AtomicU64 = AtomicU64::new(0);
static PARTIAL_SUPPRESSED_1S: AtomicU64 = AtomicU64::new(0);
static PARTIAL_SUPPRESSED_ALL: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinalizerSource {
    DirectUpdate,
    ComposerFast,
    ComposerGen,
}

#[inline]
fn current_tid() -> u32 {
    // SAFETY: Win32 `GetCurrentThreadId` has no preconditions.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

/// Validated `crSkeleton` header snapshot read from title memory.
#[derive(Clone, Copy, Debug)]
pub struct SkeletonHeader {
    pub skel_ptr: usize,
    pub data_ptr: usize,
    pub total_n: u32,
    pub mapped_m: u32,
    pub desc_count: u32,
    pub flags: u8,
    pub lod_level: u8,
}

/// Validates and reads a retail `crSkeleton` header from `skel_ptr`.
pub unsafe fn read_skeleton_header(skel_ptr: usize) -> Option<SkeletonHeader> {
    if !natives::plausible_ptr(skel_ptr) {
        return None;
    }
    let data_ptr = unsafe { natives::read_u64(skel_ptr + SKEL_DATA_OFF) as usize };
    if !natives::plausible_ptr(data_ptr) {
        return None;
    }
    let total_n = unsafe { natives::read_u32(skel_ptr + SKEL_TOTAL_BONES_OFF) as i32 };
    let mapped_m = unsafe { natives::read_u32(skel_ptr + SKEL_MAPPED_BONES_OFF) as i32 };
    if total_n <= 0 || total_n > 65535 || mapped_m <= 0 || mapped_m > total_n {
        return None;
    }
    let desc_count = unsafe { natives::read_u32(skel_ptr + SKEL_DESC_COUNT_OFF) };
    if (desc_count as usize) > SKEL_MAX_DESCS {
        return None;
    }
    let flags = unsafe { natives::read_u8(skel_ptr + SKEL_FLAGS_OFF) };
    let lod_level = unsafe { natives::read_u8(skel_ptr + SKEL_LOD_OFF) };
    Some(SkeletonHeader {
        skel_ptr,
        data_ptr,
        total_n: total_n as u32,
        mapped_m: mapped_m as u32,
        desc_count,
        flags,
        lod_level,
    })
}

/// Resolves an entity's active `crSkeleton*` on the main script thread via the
/// unified `natives::entity_skeleton_ptr(image_base, ent)` (`0x4e258a0` + fallback
/// `[[ent + 0xf0] + 0x10]`) and validates `(data_ptr, N, M, desc_count)`.
pub unsafe fn resolve_entity_skeleton(image_base: usize, ent: usize) -> Option<SkeletonHeader> {
    let skel = unsafe { natives::entity_skeleton_ptr(image_base, ent) };
    unsafe { read_skeleton_header(skel) }
}

/// Resolves the descriptor container holding `[+0x14] count` and `[+0x18..] desc*[]`:
/// prefers `hdr.skel_ptr` itself when `hdr.desc_count > 0`, otherwise falls back to
/// the ped skeleton-definition chain `[[[ent + 0xd8] + 0x80] + 0x40]` (`ped-capture.md` `[C]`).
unsafe fn resolve_descriptor_holder(hdr: &SkeletonHeader, ent: usize) -> Option<(usize, usize)> {
    if hdr.desc_count > 0 && (hdr.desc_count as usize) <= SKEL_MAX_DESCS {
        return Some((hdr.skel_ptr, hdr.desc_count as usize));
    }
    if !natives::plausible_ptr(ent) {
        return None;
    }
    let holder = unsafe { natives::read_u64(ent + 0xD8) as usize };
    if !natives::plausible_ptr(holder) {
        return None;
    }
    let visual = unsafe { natives::read_u64(holder + 0x80) as usize };
    if !natives::plausible_ptr(visual) {
        return None;
    }
    let skeletons = unsafe { natives::read_u64(visual + 0x40) as usize };
    if !natives::plausible_ptr(skeletons) {
        return None;
    }
    let count = unsafe { natives::read_u32(skeletons + SKEL_DESC_COUNT_OFF) as usize };
    if count == 0 || count > SKEL_MAX_DESCS {
        return None;
    }
    Some((skeletons, count))
}

unsafe fn read_cstr_bounded(ptr: usize, max_len: usize) -> Option<String> {
    // C strings in `.rdata` / heap are 1-byte aligned (do not require 8-byte alignment).
    if !(0x0001_0000..0x0000_8000_0000_0000).contains(&ptr) {
        return None;
    }
    let mut bytes = Vec::with_capacity(32);
    for i in 0..max_len {
        let b = unsafe { natives::read_u8(ptr + i) };
        if b == 0 {
            return (!bytes.is_empty()).then(|| String::from_utf8_lossy(&bytes).into_owned());
        }
        if !b.is_ascii_graphic() && b != b' ' {
            return None;
        }
        bytes.push(b);
    }
    None
}

/// Computes a deterministic 64-bit bone layout hash for a live `crSkeleton` (`[C]`).
/// Called only on the main script thread (and cached by `(skel_ptr, data_ptr, N, M, lod)`).
pub unsafe fn compute_live_skeleton_layout_hash(hdr: &SkeletonHeader, ent: usize) -> u64 {
    let n = (hdr.total_n as usize).min(MAX_BONES_PER_BANK * 2);
    let m = hdr.mapped_m as usize;
    let mut bone_ids = Vec::with_capacity(n);

    if let Some((desc_holder, groups)) = unsafe { resolve_descriptor_holder(hdr, ent) } {
        for g in 0..groups {
            let desc = unsafe { natives::read_u64(desc_holder + SKEL_DESCS_OFF + g * 8) as usize };
            if !natives::plausible_ptr(desc) {
                break;
            }
            let count = unsafe { *(desc.wrapping_add(DESC_BONE_COUNT_OFF) as *const u16) } as usize;
            let records = unsafe { natives::read_u64(desc + DESC_RECORDS_OFF) as usize };
            if count == 0 || count > 2048 || !natives::plausible_ptr(records) {
                continue;
            }
            for b in 0..count {
                if bone_ids.len() >= n {
                    break;
                }
                let rec = records + b * BONE_RECORD_STRIDE;
                let mut bid = unsafe { natives::read_u32(rec + BONE_RECORD_ID_OFF) };
                if bid == 0 {
                    let name_ptr = unsafe { natives::read_u64(rec + BONE_RECORD_NAME_OFF) as usize };
                    if let Some(name) = unsafe { read_cstr_bounded(name_ptr, 64) } {
                        bid = fnv1a_32_str(name.as_bytes());
                    }
                }
                bone_ids.push(bid);
            }
        }
    }

    let remap_off = qts_remap_offset(m, 0);
    let parent_off = qts_parent_offset(m, hdr.total_n as usize, 0);
    let remap = unsafe {
        std::slice::from_raw_parts((hdr.data_ptr + remap_off) as *const i16, n)
    };
    let parent = unsafe {
        std::slice::from_raw_parts((hdr.data_ptr + parent_off) as *const i16, n)
    };
    compute_bone_layout_hash(hdr.total_n, hdr.mapped_m, &bone_ids, remap, parent)
}

/// Copies the object-space joints a host-owned puppet's skeleton holds right now (its last
/// finished pose, recorded, animated or neutral) to the end of `out`; the joint count.
/// Script thread only, as `ProbeTwistTest::prepare_from_live_puppet` reads them.
pub unsafe fn read_standing_pose(
    image_base: usize,
    ent: usize,
    out: &mut Vec<BoneQts>,
    remaining: usize,
) -> Option<usize> {
    let hdr = unsafe { resolve_entity_skeleton(image_base, ent) }?;
    let m = hdr.mapped_m as usize;
    if m == 0 || m > MAX_CAPTURE_QTS_PER_ENTITY || m > remaining {
        return None;
    }
    let start = out.len();
    out.resize(start + m, BoneQts::default());
    // SAFETY: `data_ptr` holds `2 * m + 1` entries, the object-space bank begins at `m + 1`;
    // `out` has just grown by `m` entries of the same 48-byte layout.
    unsafe {
        std::ptr::copy_nonoverlapping(
            (hdr.data_ptr + qts_bank2_offset(m, 0)) as *const u8,
            out.as_mut_ptr().add(start) as *mut u8,
            m * QTS_STRIDE_BYTES,
        );
    }
    if !sanitize_qts_slice(&mut out[start..]) {
        out.truncate(start);
        return None;
    }
    Some(m)
}

/// Index of the first of `names` (best first, letter case ignored) the skeleton has
/// and is using at its present detail level.
pub unsafe fn find_bone_by_names(
    hdr: &SkeletonHeader,
    ent: usize,
    names: &[&str],
) -> Option<usize> {
    let n = hdr.total_n as usize;
    let m = hdr.mapped_m as usize;
    if n == 0 || m == 0 || m > MAX_BONES_PER_BANK {
        return None;
    }
    let remap = unsafe {
        std::slice::from_raw_parts((hdr.data_ptr + qts_remap_offset(m, 0)) as *const i16, n)
    };
    let (desc_holder, groups) = unsafe { resolve_descriptor_holder(hdr, ent) }?;
    let mut best: Option<(usize, usize)> = None;
    let mut flat_idx = 0usize;
    for g in 0..groups {
        let desc = unsafe { natives::read_u64(desc_holder + SKEL_DESCS_OFF + g * 8) as usize };
        if !natives::plausible_ptr(desc) {
            break;
        }
        let count = unsafe { *(desc.wrapping_add(DESC_BONE_COUNT_OFF) as *const u16) } as usize;
        let records = unsafe { natives::read_u64(desc + DESC_RECORDS_OFF) as usize };
        if count > 0 && count <= 2048 && natives::plausible_ptr(records) {
            for b in 0..count {
                let idx = flat_idx + b;
                if idx >= n {
                    break;
                }
                if remap[idx] < 0 || (remap[idx] as usize) >= m {
                    continue;
                }
                let rec = records + b * BONE_RECORD_STRIDE;
                let name_ptr = unsafe { natives::read_u64(rec + BONE_RECORD_NAME_OFF) as usize };
                let Some(name) = (unsafe { read_cstr_bounded(name_ptr, 96) }) else {
                    continue;
                };
                if let Some(rank) = names.iter().position(|w| w.eq_ignore_ascii_case(&name))
                    && best.is_none_or(|(r, _)| rank < r)
                {
                    best = Some((rank, idx));
                }
            }
        }
        flat_idx = flat_idx.saturating_add(count);
    }
    best.map(|(_, idx)| idx)
}

/// Searches descriptor bone names (`ped-capture.md` / `ped_reader.cpp` `[C]`) for an
/// upper-arm bone (preferring right upper arm) for the live screenshot +45° twist probe.
pub unsafe fn find_upper_arm_bone(
    hdr: &SkeletonHeader,
    ent: usize,
) -> Option<(usize, usize, String)> {
    let n = hdr.total_n as usize;
    let m = hdr.mapped_m as usize;
    if n == 0 || m == 0 || m > MAX_BONES_PER_BANK {
        return None;
    }
    let remap = unsafe {
        std::slice::from_raw_parts((hdr.data_ptr + qts_remap_offset(m, 0)) as *const i16, n)
    };

    let mut best: Option<(u8, usize, usize, String)> = None;
    if let Some((desc_holder, groups)) = unsafe { resolve_descriptor_holder(hdr, ent) } {
        let mut flat_idx = 0usize;
        for g in 0..groups {
            let desc = unsafe { natives::read_u64(desc_holder + SKEL_DESCS_OFF + g * 8) as usize };
            if !natives::plausible_ptr(desc) {
                break;
            }
            let count = unsafe { *(desc.wrapping_add(DESC_BONE_COUNT_OFF) as *const u16) } as usize;
            let records = unsafe { natives::read_u64(desc + DESC_RECORDS_OFF) as usize };
            if count == 0 || count > 2048 || !natives::plausible_ptr(records) {
                flat_idx = flat_idx.saturating_add(count);
                continue;
            }
            for b in 0..count {
                let idx = flat_idx + b;
                if idx >= n {
                    break;
                }
                let mapped = remap[idx];
                if mapped < 0 || (mapped as usize) >= m {
                    continue;
                }
                let rec = records + b * BONE_RECORD_STRIDE;
                let name_ptr = unsafe { natives::read_u64(rec + BONE_RECORD_NAME_OFF) as usize };
                let Some(name) = (unsafe { read_cstr_bounded(name_ptr, 96) }) else {
                    continue;
                };
                let lower = name.to_ascii_lowercase();
                let prio = if lower.contains("r_upperarm") || lower.contains("upperarm_r") {
                    4
                } else if lower.contains("upperarm") {
                    3
                } else if lower.contains("clavicle") || lower.contains("forearm") {
                    2
                } else if lower.contains("arm") {
                    1
                } else {
                    0
                };
                if prio > 0 && best.as_ref().is_none_or(|b| prio > b.0) {
                    best = Some((prio, idx, mapped as usize, name));
                }
            }
            flat_idx = flat_idx.saturating_add(count);
        }
    }
    if let Some((_, idx, mapped, name)) = best {
        return Some((idx, mapped, name));
    }
    // Fallback: pick a mapped non-root bone if descriptor names were unavailable.
    let start = (n / 4).clamp(1, n.saturating_sub(1));
    for off in 0..n {
        let idx = (start + off) % n;
        if idx == 0 {
            continue;
        }
        let mapped = remap[idx];
        if mapped >= 0 && (mapped as usize) < m {
            return Some((idx, mapped as usize, format!("bone_{idx}")));
        }
    }
    None
}

/// Per-frame main-thread cache avoiding redundant descriptor hashing every tick.
#[derive(Default)]
pub struct LayoutHashCache {
    entries: Vec<(usize, usize, u32, u32, u8, u64)>,
}

impl LayoutHashCache {
    pub fn new() -> Self {
        Self {
            entries: Vec::with_capacity(MAX_CAPTURE_ENTITIES * 2),
        }
    }

    pub unsafe fn get_or_compute(&mut self, hdr: &SkeletonHeader, ent: usize) -> u64 {
        if let Some(&(_, _, _, _, _, h)) = self.entries.iter().find(|&&(s, d, n, m, lod, _)| {
            s == hdr.skel_ptr
                && d == hdr.data_ptr
                && n == hdr.total_n
                && m == hdr.mapped_m
                && lod == hdr.lod_level
        }) {
            return h;
        }
        let h = unsafe { compute_live_skeleton_layout_hash(hdr, ent) };
        if let Some(slot) = self.entries.iter_mut().find(|e| e.0 == hdr.skel_ptr) {
            *slot = (
                hdr.skel_ptr,
                hdr.data_ptr,
                hdr.total_n,
                hdr.mapped_m,
                hdr.lod_level,
                h,
            );
        } else {
            if self.entries.len() >= MAX_CAPTURE_ENTITIES * 4 {
                self.entries.clear();
            }
            self.entries.push((
                hdr.skel_ptr,
                hdr.data_ptr,
                hdr.total_n,
                hdr.mapped_m,
                hdr.lod_level,
                h,
            ));
        }
        h
    }
}

/// Core lock-free bulk pose finalizer handler shared by `0x4da4db0` (`crSkeleton::Update`),
/// `0x48ab040` (fast motion-tree composer job), and `0x48ab3f0` (generic composer job).
/// Separated from the `extern "system"` trampolines so unit tests can invoke it directly
/// on synthetic `crSkeleton` memory buffers.
#[cfg(test)]
pub unsafe fn handle_pose_finalizer<F>(rcu: &PoseRcu, skel: usize, call_original: F) -> bool
where
    F: FnOnce(usize),
{
    unsafe { handle_pose_finalizer_with_source(rcu, skel, FinalizerSource::DirectUpdate, call_original) }
}

pub unsafe fn handle_pose_finalizer_with_source<F>(
    rcu: &PoseRcu,
    skel: usize,
    source: FinalizerSource,
    call_original: F,
) -> bool
where
    F: FnOnce(usize),
{
    CALLS_TOTAL_1S.fetch_add(1, Ordering::Relaxed);
    CALLS_TOTAL_ALL.fetch_add(1, Ordering::Relaxed);
    match source {
        FinalizerSource::DirectUpdate => {
            CALLS_DB0_1S.fetch_add(1, Ordering::Relaxed);
            CALLS_DB0_ALL.fetch_add(1, Ordering::Relaxed);
        }
        FinalizerSource::ComposerFast => {
            CALLS_FAST_1S.fetch_add(1, Ordering::Relaxed);
            CALLS_FAST_ALL.fetch_add(1, Ordering::Relaxed);
        }
        FinalizerSource::ComposerGen => {
            CALLS_GEN_1S.fetch_add(1, Ordering::Relaxed);
            CALLS_GEN_ALL.fetch_add(1, Ordering::Relaxed);
        }
    }

    let main_tid = MAIN_TID.load(Ordering::Relaxed);
    if main_tid != 0 && current_tid() != main_tid {
        CALLS_WORKER_1S.fetch_add(1, Ordering::Relaxed);
    }
    if TRACKED_PLAYER_SKEL.load(Ordering::Relaxed) == skel && skel != 0 {
        CALLS_PLAYER_1S.fetch_add(1, Ordering::Relaxed);
        CALLS_PLAYER_ALL.fetch_add(1, Ordering::Relaxed);
    }
    if TRACKED_PROBE_PUPPET_SKEL.load(Ordering::Relaxed) == skel && skel != 0 {
        CALLS_PUPPET_1S.fetch_add(1, Ordering::Relaxed);
        CALLS_PUPPET_ALL.fetch_add(1, Ordering::Relaxed);
    }

    let guard = rcu.acquire_read();
    let entry = guard.data().table.lookup(skel);

    // 1. OVERRIDE PATH (pre-original + skip original): host-owned puppets ONLY.
    if let Some(e) = entry
        && e.kind == WATCH_OVERRIDE
    {
        if let Some(ov) = guard.data().overrides.get(e.slot_idx as usize)
            && ov.qts_len > 0
            && let Some(hdr) = unsafe { read_skeleton_header(skel) }
        {
            // SAFETY: the header was read just now; the title's own writer is skipped below.
            let written = unsafe {
                write_recorded_pose(
                    &hdr,
                    &ov.qts[..ov.qts_len as usize],
                    ov.pose_flags,
                    ov.puppet_id,
                    rcu.override_pairing(ov.pairing_slot as usize),
                )
            };
            if written > 0 {
                OVERRIDE_HITS_1S.fetch_add(1, Ordering::Relaxed);
                OVERRIDE_HITS_ALL.fetch_add(1, Ordering::Relaxed);
                // Skip original pose finalizer so animation does not fight our override.
                return true;
            }
        }
        // Fallback if skeleton header wasn't ready yet: let original run so nothing corrupts.
        drop(guard);
        call_original(skel);
        return false;
    }

    // 2. NON-PUPPET PATH: run original finalizer first.
    let capture_slot = entry.and_then(|e| (e.kind == WATCH_CAPTURE).then_some(e.slot_idx as usize));
    // Release RCU read guard across original execution; `capture_rings` live for `'static`.
    drop(guard);

    call_original(skel);

    // 3. CAPTURE PATH (post-original): copy Bank 2 (object-space accumulated QTS, `M` entries)
    // into the entity's triple-buffered seqlock ring.
    if let Some(slot_idx) = capture_slot
        && let Some(ring) = rcu.capture_ring(slot_idx)
        && let Some(hdr) = unsafe { read_skeleton_header(skel) }
    {
        let m = hdr.mapped_m as usize;
        if m > 0 && m <= MAX_CAPTURE_QTS_PER_ENTITY {
            let bank2_off = qts_bank2_offset(m, 0);
            let byte_len = m * QTS_STRIDE_BYTES;
            // SAFETY: `hdr.data_ptr` holds `2*M + 1` contiguous 48-byte QTS entries; Bank 2 starts at `(M+1)*48`.
            let raw_bank2 = unsafe {
                std::slice::from_raw_parts((hdr.data_ptr + bank2_off) as *const u8, byte_len)
            };
            let copied = ring.write_raw(
                skel,
                hdr.data_ptr,
                hdr.total_n,
                hdr.mapped_m,
                hdr.lod_level,
                hdr.flags,
                raw_bank2,
            );
            if copied > 0 {
                CAPTURE_HITS_1S.fetch_add(1, Ordering::Relaxed);
                CAPTURE_HITS_ALL.fetch_add(1, Ordering::Relaxed);
                CAPTURE_BYTES_1S.fetch_add(copied as u64, Ordering::Relaxed);
                CAPTURE_BYTES_ALL.fetch_add(copied as u64, Ordering::Relaxed);
            }
        } else {
            CAPTURE_SKIPPED_CAP.fetch_add(1, Ordering::Relaxed);
        }
    }
    false
}

/// Core lock-free handler for motion-tree composer jobs `0x48ab040` / `0x48ab3f0` (`bool(Job* rcx)`).
/// Extracts `crSkeleton*` from `[job + POSE_JOB_SKEL_OFF]` (`[C]`), delegates to
/// `handle_pose_finalizer_with_source`, and returns `1` immediately when overridden.
pub unsafe fn handle_composer_job<F>(
    rcu: &PoseRcu,
    job: usize,
    source: FinalizerSource,
    call_original: F,
) -> u8
where
    F: FnOnce(usize) -> u8,
{
    if !natives::plausible_ptr(job) {
        return call_original(job);
    }
    let skel = unsafe { natives::read_u64(job + POSE_JOB_SKEL_OFF) as usize };
    if !natives::plausible_ptr(skel) {
        return call_original(job);
    }
    unsafe { handle_composer_job_inner(rcu, job, skel, source, *BY_TITLE, call_original) }
}

unsafe fn handle_composer_job_inner<F>(
    rcu: &PoseRcu,
    job: usize,
    skel: usize,
    source: FinalizerSource,
    by_title: bool,
    call_original: F,
) -> u8
where
    F: FnOnce(usize) -> u8,
{
    let mut orig_ret = 1u8;
    if by_title {
        let values = unsafe { natives::read_u64(job + POSE_JOB_VALUES_OFF) as usize };
        let places = unsafe { natives::read_u64(job + POSE_JOB_PLACES_OFF) as usize };
        let frame = unsafe { composer_frame(job) };
        let bank_1 = source == FinalizerSource::ComposerFast;
        if let Some((_, worked_mask)) = unsafe {
            give_the_title_inner(
                rcu,
                skel,
                frame,
                values,
                places,
                TitleFeed::Composer { bank_1 },
                true,
            )
        } {
            orig_ret = call_original(job);
            unsafe { composed_by_title(rcu, skel, values, worked_mask != 0) };
            return orig_ret;
        }
    }
    let skipped = unsafe {
        handle_pose_finalizer_with_source(rcu, skel, source, |_| {
            orig_ret = call_original(job);
        })
    };
    if skipped {
        if clothes_arm() & CLOTHES_FRAME != 0 {
            let fill_unset = clothes_arm() & CLOTHES_UNSET != 0;
            let fed = unsafe { feed_motion_frame(job, skel, fill_unset) };
            if fed > 0 && FRAMES_FED_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
                tracing::info!(fed, "scene-pose: the title's own frame gets the recorded joints too");
            }
        }
        return 1;
    }
    orig_ret
}

/// `[job + 0x28]`: the values of the motion tree's frame. `[job + 0x38]`: 12 bytes for every
/// joint of the whole skeleton, first the places of its move, its turn and its scale among them,
/// in steps of 4 bytes (`[C]` `0x48ab040`, `0x48ab3f0` -> `0x4da5740` -> `0x4da5a80`).
const POSE_JOB_VALUES_OFF: usize = 0x28;
const POSE_JOB_PLACES_OFF: usize = 0x38;
const FRAME_PLACE_STRIDE: usize = 12;
const FRAME_PLACE_MISSING: u16 = 0x8000;
const FRAME_PLACE_MASK: u16 = 0x7FFF;

/// `[C]` `0x48ae090`, `0x4e6298f`: how long the values of a frame are, in bytes; in its description.
const FRAME_BYTES_OFF: usize = 0x34;
/// `[C]` `0x4e629ad`: a place the frame does not have points at its last 32 bytes.
const FRAME_TAIL: usize = 32;
/// `[C]` `0x4f8341d`, `0x5239b61`: that description, in the loose job and in the swing job.
const JOB_FRAME_OFF: usize = 0x30;
/// `[C]` `0x48aa6da`, `0x4e29fa0`: a composer job has the address of `+0xB0` of its tree instead; the
/// description stands at `+8` of the tree.
const POSE_JOB_COUNTER_OFF: usize = 0x40;
const COUNTER_BEHIND_FRAME: usize = 0xB0 - 0x08;
static OTHER_FRAME_ALL: AtomicU64 = AtomicU64::new(0);

/// Whether the places in `places` lie within the frame they are used on. Such a table is made for one
/// length, and the length changes with a person's detail level and clothes. With one of a longer
/// frame our numbers went on over the jobs of the tree, which lie right behind its frames, and the
/// game ended (`title+0x5002FC9`: places for 33,584 bytes, a frame of some 10,000). `frame` is its
/// description; where nobody knows it, or there are no places, the answer is yes.
///
/// # Safety
/// `places` is 0 or a table for the live skeleton `hdr`.
unsafe fn places_fit(places: usize, hdr: &SkeletonHeader, frame: usize, by: &str) -> bool {
    if !natives::plausible_ptr(frame) || !natives::plausible_ptr(places) {
        return true;
    }
    let bytes = unsafe { natives::read_u32(frame + FRAME_BYTES_OFF) } as usize;
    for joint in 0..(hdr.total_n as usize).min(MAX_BONES_PER_BANK * 2) {
        let place = (places + joint * FRAME_PLACE_STRIDE) as *const [u16; 3];
        for raw in unsafe { place.read_unaligned() } {
            let at = usize::from(raw & FRAME_PLACE_MASK) * 4;
            if raw & FRAME_PLACE_MISSING != 0 && at + FRAME_TAIL == bytes {
                return true; // Made for this length.
            }
            if at + size_of::<[f32; 4]>() > bytes {
                if OTHER_FRAME_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
                    tracing::warn!(
                        by,
                        bytes,
                        at,
                        joint,
                        joints = hdr.total_n,
                        live = hdr.mapped_m,
                        level = hdr.lod_level,
                        "scene-pose: a table of places for a longer frame was not used (said once)"
                    );
                }
                return false;
            }
        }
    }
    true
}

/// The next jobs of the tree (`0x48aa870` -> `0x48aaa10`, then `0x48b4960` -> `0x4da4c60`) pose
/// the other parts of the person out of the same frame, not out of the skeleton. The frame of a
/// recorded person holds what the title would have played, somebody who stands. So the joints as
/// seen from their parents (Bank 1) are written there as well. Absent channels
/// (`place & 0x8000 != 0`, `[C]` `0x4e629ad`) point at a shared tail sentinel and are skipped;
/// present unkeyed slots (`0xFFFFFFFF`) are filled. Returns the number of values written.
///
/// # Safety
/// `job` is a composer job at its start, `skel` its skeleton; the title's writer, which reads
/// the same values, is skipped.
unsafe fn feed_motion_frame(job: usize, skel: usize, fill_unset: bool) -> usize {
    let values = unsafe { natives::read_u64(job + POSE_JOB_VALUES_OFF) as usize };
    let places = unsafe { natives::read_u64(job + POSE_JOB_PLACES_OFF) as usize };
    unsafe { feed_frame(composer_frame(job), values, places, skel, fill_unset) }
}

/// The description of the frame of a composer job.
///
/// # Safety
/// `job` is one at its start.
unsafe fn composer_frame(job: usize) -> usize {
    let counter = unsafe { natives::read_u64(job + POSE_JOB_COUNTER_OFF) } as usize;
    counter.wrapping_sub(COUNTER_BEHIND_FRAME)
}

/// `feed_motion_frame` with the two tables at hand; `frame`: see `places_fit`.
///
/// # Safety
/// The tables are those of the frame of `skel`, and nobody else uses them now.
unsafe fn feed_frame(
    frame: usize,
    values: usize,
    places: usize,
    skel: usize,
    fill_unset: bool,
) -> usize {
    if !*LOCAL_BANK {
        return 0; // Bank 1 is not ours then.
    }
    let mapped = 0x0001_0000..0x0000_8000_0000_0000;
    if !mapped.contains(&values) || values % 16 != 0 || !mapped.contains(&places) {
        return 0;
    }
    let Some(hdr) = (unsafe { read_skeleton_header(skel) }) else {
        return 0;
    };
    let (n, m) = (hdr.total_n as usize, hdr.mapped_m as usize);
    if m > MAX_BONES_PER_BANK || !unsafe { places_fit(places, &hdr, frame, "frame") } {
        return 0;
    }
    let mut written = 0usize;
    for joint in 0..n {
        let remap = (hdr.data_ptr + qts_remap_offset(m, joint)) as *const i16;
        let Some(live) = usize::try_from(unsafe { remap.read_unaligned() })
            .ok()
            .filter(|&j| j < m)
        else {
            continue;
        };
        let local = (hdr.data_ptr + qts_bank1_offset(live)) as *const BoneQts;
        let local = unsafe { local.read_unaligned() };
        let place = (places + joint * FRAME_PLACE_STRIDE) as *const [u16; 3];
        let place = unsafe { place.read_unaligned() };
        let [x, y, z] = local.trans;
        let [sx, sy, sz] = local.scale;
        let news = [[x, y, z, 0.0], local.quat, [sx, sy, sz, 1.0]];
        for (kind, new) in news.into_iter().enumerate() {
            // Only a turn has a fourth number.
            let numbers = if kind == 1 { 4 } else { 3 };
            let raw_place = place[kind];
            if fill_unset && (raw_place & FRAME_PLACE_MISSING) != 0 {
                continue; // Absent from the frame descriptor: points at the shared tail sentinel.
            }
            let to = values + usize::from(raw_place & FRAME_PLACE_MASK) * 4;
            if to % 16 != 0 {
                continue; // The title reads them aligned.
            }
            let to = to as *mut [f32; 4];
            let mut value = unsafe { to.read() };
            let unset = value[..numbers].iter().any(|v| v.to_bits() == u32::MAX);
            if (!fill_unset && unset)
                || (!unset && (0..numbers).all(|k| (value[k] - new[k]).abs() < 1e-6))
            {
                continue;
            }
            value[..numbers].copy_from_slice(&new[..numbers]);
            if fill_unset && numbers < 4 && value[3].to_bits() == u32::MAX {
                value[3] = new[3];
            }
            unsafe { to.write(value) };
            written += 1;
        }
    }
    written
}

static FRAMES_FED_ALL: AtomicU64 = AtomicU64::new(0);

/// `bool(Job*)`: the step of the motion tree that works out, from the pose in the frame, what
/// follows the body: two lists of the person's own small programs (`[C]` `0x48b13f8`,
/// `0x48b158f`). It is not one of the composer jobs and runs on the title's pose of a recorded
/// person, somebody who stands on their own origin; loose clothes and long hair stayed there.
pub const SWING_JOB_RVA: usize = 0x048B_1350;
pub const SWING_JOB_PROLOGUE: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x98,
    0x00, 0x00, 0x00,
];
/// `[C]` `0x5239b5a..0x5239b7d`: the values as in the composer jobs; the holder of the skeleton
/// (`[creature + 0x80]`, skeleton at `+0x40`); the holder of the places, which begin at `+0x20`
/// behind its pointer (`0x48aa6c3..0x48aa6d6` makes `[job + 0x38]` of a composer job so).
const SWING_JOB_HOLDER_OFF: usize = 0x38;
const SWING_JOB_LAYOUT_OFF: usize = 0x40;
const HOLDER_SKELETON_OFF: usize = 0x40;
const LAYOUT_PLACES_OFF: usize = 0x20;
static SWING_ORIG: AtomicUsize = AtomicUsize::new(0);
static SWING_ALL: AtomicU64 = AtomicU64::new(0);

/// Gives the frame of a recorded person the recorded pose before that step reads it. Returns the
/// number of values written.
///
/// # Safety
/// `job` is such a job at its start.
pub unsafe fn feed_swing_job(rcu: &PoseRcu, job: usize, fill_unset: bool) -> usize {
    unsafe { feed_swing_job_inner(rcu, job, fill_unset, *BY_TITLE, true).0 }
}

unsafe fn feed_swing_job_inner(
    rcu: &PoseRcu,
    job: usize,
    fill_unset: bool,
    by_title: bool,
    legacy: bool,
) -> (usize, Option<(usize, usize)>) {
    let follow = |at: usize| {
        let to = if natives::plausible_ptr(at) {
            unsafe { natives::read_u64(at) as usize }
        } else {
            0
        };
        if natives::plausible_ptr(to) { to } else { 0 }
    };
    if rcu.override_active_count() == 0 || !natives::plausible_ptr(job) {
        return (0, None);
    }
    let holder = follow(job + SWING_JOB_HOLDER_OFF);
    let layout = follow(follow(job + SWING_JOB_LAYOUT_OFF));
    if holder == 0 || layout == 0 {
        return (0, None);
    }
    let skel = follow(holder + HOLDER_SKELETON_OFF);
    let values = unsafe { natives::read_u64(job + POSE_JOB_VALUES_OFF) as usize };
    let frame = unsafe { natives::read_u64(job + JOB_FRAME_OFF) as usize };
    if by_title
        && let Some((fed, _)) = unsafe {
            give_the_title_inner(
                rcu,
                skel,
                frame,
                values,
                layout + LAYOUT_PLACES_OFF,
                TitleFeed::Swing,
                true,
            )
        }
    {
        return (fed, Some((skel, values)));
    }
    if !legacy {
        return (0, None);
    }
    // Writes both banks; the frame takes the joints as seen from their parents.
    if skel == 0 || !unsafe { pose_the_pieces(rcu, skel) } {
        return (0, None);
    }
    (
        unsafe { feed_frame(frame, values, layout + LAYOUT_PLACES_OFF, skel, fill_unset) },
        None,
    )
}

unsafe extern "system" fn swing_job_detour(job: usize) -> u8 {
    let orig: unsafe extern "system" fn(usize) -> u8 =
        unsafe { std::mem::transmute(SWING_ORIG.load(Ordering::Acquire)) };
    pose_dump::swing(job, "swing.door");
    let mut worked: Option<(&PoseRcu, usize, usize)> = None;
    let by_title = *BY_TITLE;
    let legacy = clothes_arm() & CLOTHES_SWING != 0;
    if let Some(rcu) = POSE_RCU.get()
        && (by_title || legacy)
        && super::is_world_ready()
    {
        let fill_unset = clothes_arm() & CLOTHES_UNSET != 0;
        let (fed, title_target) =
            unsafe { feed_swing_job_inner(rcu, job, fill_unset, by_title, legacy) };
        if fed > 0 && SWING_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::info!(fed, "scene-pose: what swings on a person follows the recorded pose");
        }
        if let Some((skel, values)) = title_target {
            worked = Some((rcu, skel, values));
        }
    }
    pose_dump::swing(job, "swing.in");
    let done = unsafe { orig(job) };
    if let Some((rcu, skel, values)) = worked {
        unsafe { mark_title_worked_worn(rcu, skel, values, WORKED_BY_SWING) };
    }
    pose_dump::swing(job, "swing.out");
    done
}

/// `void(solver*, frame_data*, values*, ctx*, extra*, f32 dt)`: second-list solver invoked from
/// `0x48b1350` (`0x48b158f`, `0x48b1654`, `0x48b16c6`) and `0x2bb3e70` (`0x2bb416d`). When the
/// creature component `[0x9fee6b8]` (`[creature + 0x98]`) supplies its separate `0x1fbfb701`
/// frame (`0x48b1406..0x48b1654`), or when called from `0x2bb3e70`, `values` (`r8`) is not the
/// main `[job + 0x28]` frame fed by `feed_swing_job`; `ctx` (`r9`, built by `0x4e32090` /
/// `0x4e320f0`) carries `[ctx + 0x00]` = `layout` (`places` at `+0x20`) and `[ctx + 0x08]` =
/// `skel`.
pub const SWING_SOLVER_RVA: usize = 0x006E_9390;
pub const SWING_SOLVER_PROLOGUE: [u8; 16] = [
    0x55, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x58,
];
const SWING_CTX_LAYOUT_OFF: usize = 0x00;
const SWING_CTX_SKEL_OFF: usize = 0x08;
static SWING_SOLVER_ORIG: AtomicUsize = AtomicUsize::new(0);
static SWING_SOLVER_ALL: AtomicU64 = AtomicU64::new(0);
static SWING_ALT: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
    std::env::var("XIAOHU_EDITOR_POSE_SWING_ALT").as_deref() != Ok("0")
});

/// Feeds the frame passed to `0x6e9390` from its own `ctx` (`[ctx + 0x00]` layout,
/// `[ctx + 0x08]` skeleton) when `skel` belongs to an active recorded puppet.
///
/// # Safety
/// `values` and `ctx` are live arguments at entry to `0x6e9390`.
pub unsafe fn feed_swing_ctx(
    rcu: &PoseRcu,
    values: usize,
    ctx: usize,
    fill_unset: bool,
) -> usize {
    unsafe { feed_swing_ctx_inner(rcu, 0, values, ctx, fill_unset, *BY_TITLE, true) }
}

unsafe fn feed_swing_ctx_inner(
    rcu: &PoseRcu,
    frame: usize,
    values: usize,
    ctx: usize,
    fill_unset: bool,
    by_title: bool,
    legacy: bool,
) -> usize {
    let follow = |at: usize| {
        let to = if natives::plausible_ptr(at) {
            unsafe { natives::read_u64(at) as usize }
        } else {
            0
        };
        if natives::plausible_ptr(to) { to } else { 0 }
    };
    if rcu.override_active_count() == 0
        || !natives::plausible_ptr(ctx)
        || !natives::plausible_ptr(values)
    {
        return 0;
    }
    let layout = follow(ctx + SWING_CTX_LAYOUT_OFF);
    let skel = follow(ctx + SWING_CTX_SKEL_OFF);
    if layout == 0 || skel == 0 {
        return 0;
    }
    if by_title
        && let Some((fed, _)) = unsafe {
            give_the_title_inner(
                rcu,
                skel,
                frame,
                values,
                layout + LAYOUT_PLACES_OFF,
                TitleFeed::SwingSolver,
                true,
            )
        }
    {
        return fed;
    }
    if !legacy || !unsafe { pose_the_pieces(rcu, skel) } {
        return 0;
    }
    unsafe { feed_frame(frame, values, layout + LAYOUT_PLACES_OFF, skel, fill_unset) }
}

unsafe extern "system" fn swing_solver_detour(
    solver: usize,
    frame_data: usize,
    values: usize,
    ctx: usize,
    extra: usize,
    dt: f32,
) {
    let orig: unsafe extern "system" fn(usize, usize, usize, usize, usize, f32) =
        unsafe { std::mem::transmute(SWING_SOLVER_ORIG.load(Ordering::Acquire)) };
    let by_title = *BY_TITLE;
    let legacy = clothes_arm() & CLOTHES_SWING != 0 && *SWING_ALT;
    if let Some(rcu) = POSE_RCU.get()
        && (by_title || legacy)
        && super::is_world_ready()
    {
        let fill_unset = clothes_arm() & CLOTHES_UNSET != 0;
        // `[C]` `0x48b157b`, `0x48b163d`, `0x2bb415b`: `frame_data` describes `values`.
        let fed = unsafe {
            feed_swing_ctx_inner(rcu, frame_data, values, ctx, fill_unset, by_title, legacy)
        };
        if fed > 0 && SWING_SOLVER_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::info!(
                fed,
                "scene-pose: secondary swing frame gets the recorded pose (0x6e9390)"
            );
        }
    }
    pose_dump::swing_solver(solver, values, ctx, "solver.in");
    unsafe { orig(solver, frame_data, values, ctx, extra, dt) };
    pose_dump::swing_solver(solver, values, ctx, "solver.out")
}

/// What keeps the clothes of a recorded person with the body. Bit 0: it is moved without the
/// title's teleport (`puppets.rs`).
pub const CLOTHES_GLIDE: u8 = 1;
/// Bit 1: the title's frame gets its joints (`feed_motion_frame`).
const CLOTHES_FRAME: u8 = 2;
/// Bit 2: the look of the player's copy is built once more (`look.rs`).
pub const CLOTHES_LOOK: u8 = 4;
/// Bit 3: the skeleton of the pieces gets the recorded pose right before they are drawn.
const CLOTHES_DRAWN: u8 = 8;
/// Bit 4: it gets the recorded pose before cloth and hair are simulated.
const CLOTHES_PRESIM: u8 = 16;
/// Bit 5: values the title's frame has a place for, but no number, are filled in too.
const CLOTHES_UNSET: u8 = 32;
/// Bit 6: joints of clothes the recording lacks go with the body joint they lie on.
const CLOTHES_WORN: u8 = 64;
/// Bit 7: the title works out what swings on the person from the recorded pose.
const CLOTHES_SWING: u8 = 128;
/// What players get.
const CLOTHES_SHIPPED: u8 = CLOTHES_GLIDE
    | CLOTHES_FRAME
    | CLOTHES_DRAWN
    | CLOTHES_PRESIM
    | CLOTHES_UNSET
    | CLOTHES_WORN
    | CLOTHES_SWING;
/// The order in which `XIAOHU_EDITOR_CLOTHES_TRY=scenes` goes through them, scene by scene.
const CLOTHES_TRIES: [u8; 5] = [
    CLOTHES_SHIPPED,
    0,
    CLOTHES_SHIPPED & !CLOTHES_SWING,
    CLOTHES_SHIPPED & !CLOTHES_WORN,
    CLOTHES_SHIPPED & !CLOTHES_DRAWN,
];

static CLOTHES_CHOSEN: std::sync::LazyLock<u8> = std::sync::LazyLock::new(|| {
    let mut arm = 0;
    for (switch, bit) in [
        ("XIAOHU_EDITOR_POSE_GLIDE", CLOTHES_GLIDE),
        ("XIAOHU_EDITOR_POSE_FRAME", CLOTHES_FRAME),
        ("XIAOHU_EDITOR_POSE_PIECES", CLOTHES_DRAWN),
        ("XIAOHU_EDITOR_POSE_PIECES_PRESIM", CLOTHES_PRESIM),
        ("XIAOHU_EDITOR_POSE_FRAME_UNSET", CLOTHES_UNSET),
        ("XIAOHU_EDITOR_POSE_WORN", CLOTHES_WORN),
        ("XIAOHU_EDITOR_POSE_SWING", CLOTHES_SWING),
    ] {
        if std::env::var(switch).as_deref() != Ok("0") {
            arm |= bit;
        }
    }
    if std::env::var("XIAOHU_EDITOR_CLOTHES_LOOK").as_deref() == Ok("1") {
        arm |= CLOTHES_LOOK;
    }
    arm
});
static CLOTHES_TRY: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
    std::env::var("XIAOHU_EDITOR_CLOTHES_TRY").as_deref() == Ok("scenes")
});
/// The way of the scene that is on; `u8::MAX`: as chosen.
static CLOTHES_ARM: AtomicU8 = AtomicU8::new(u8::MAX);
static CLOTHES_SCENES: AtomicUsize = AtomicUsize::new(0);

pub fn clothes_arm() -> u8 {
    match CLOTHES_ARM.load(Ordering::Relaxed) {
        u8::MAX => *CLOTHES_CHOSEN,
        arm => arm,
    }
}

/// A scene begins: with `XIAOHU_EDITOR_CLOTHES_TRY=scenes` it gets the next way.
pub fn next_clothes_try() {
    if *CLOTHES_TRY {
        let scene = CLOTHES_SCENES.fetch_add(1, Ordering::Relaxed);
        let arm = CLOTHES_TRIES[scene % CLOTHES_TRIES.len()];
        CLOTHES_ARM.store(arm, Ordering::Relaxed);
        tracing::info!(
            scene = scene + 1,
            glide = arm & CLOTHES_GLIDE != 0,
            frame = arm & CLOTHES_FRAME != 0,
            drawn = arm & CLOTHES_DRAWN != 0,
            presim = arm & CLOTHES_PRESIM != 0,
            unset = arm & CLOTHES_UNSET != 0,
            worn = arm & CLOTHES_WORN != 0,
            swing = arm & CLOTHES_SWING != 0,
            "scene-pose: clothes, the way of this scene"
        );
    }
}

/// Joints of the first list, and where the parents of all others stand (`[C]` `0x4da5a50`).
const SKEL_BODY_JOINTS_OFF: usize = 0x1D0;
const SKEL_WORN_PARENTS_OFF: usize = 0x198;
const DESC_PARENTS_OFF: usize = 0x40;

/// Detail levels of a joint list (mask bits `0x4000 << level`, counts at `+0x6e + 2 * level`;
/// `[C]` `0x53883b0`, `0x5388850`).
const SKEL_LEVELS: usize = 5;
const DESC_LEVEL_COUNTS_OFF: usize = 0x6E;
const BONE_RECORD_LEVEL_MASK_OFF: usize = 0x40;

/// The joints of a skeleton as its descriptions give them: first the body, then what is worn.
pub trait JointLists {
    fn lists(&self) -> usize;
    fn joints(&self, list: usize) -> usize;
    /// How many joints of `list` the detail `level` has.
    fn joints_at(&self, list: usize, level: usize) -> usize;
    fn in_level(&self, list: usize, joint: usize, level: usize) -> bool;
    /// The joint's own place and turn at rest, from its parent.
    fn rest(&self, list: usize, joint: usize) -> BoneQts;
    /// The parent that place is seen from; both are joints of the whole skeleton.
    fn above(&self, joint: usize) -> Option<usize>;
}

/// A worn joint on the body: the body joint it goes with, and how it lies on it at rest.
#[derive(Clone, Copy)]
pub struct OnBody {
    pub body: usize,
    pub lies: BoneQts,
}

/// A piece that hangs on the body itself, a hat on the head, stays with that joint this near (m).
const HANGS_ON_PARENT_M: f32 = 0.12;

/// `XIAOHU_EDITOR_POSE_WORN_SIZE=0`: clothes swell with the body joint they lie on (to compare).
static WORN_KEEPS_SIZE: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
    std::env::var("XIAOHU_EDITOR_POSE_WORN_SIZE").as_deref() != Ok("0")
});

/// A body joint as clothes see it: its place and turn, without its size. The title swells and
/// squeezes the body's helper joints (up to a third of them by more than a tenth);
/// the clothes' joints on them keep their size in recordings of live people.
fn holds_clothes(body: BoneQts) -> BoneQts {
    if *WORN_KEEPS_SIZE {
        BoneQts {
            scale: [1.0; 3],
            ..body
        }
    } else {
        body
    }
}

/// For every worn joint, in order, the body joint it lies on when the person stands at rest.
///
/// Clothes bring joints of their own. Without recorded numbers for them they kept their rest
/// pose below their parent; where that is another joint of the clothes, a sleeve hangs down
/// beside a raised arm. In recordings of live people a worn joint keeps its place on the nearest
/// body joint to some millimetres (half of them under 8, nine of ten under 40) while it moves by
/// up to 30 cm.
///
/// `shown(joint)`: the skeleton holds this joint at its present detail level.
pub fn lay_on_body(src: &impl JointLists, shown: impl Fn(usize) -> bool) -> Vec<OnBody> {
    let body = src.joints(0);
    let mut rest: Vec<BoneQts> = Vec::new();
    for list in 0..src.lists() {
        for joint in 0..src.joints(list) {
            let up = src
                .above(rest.len())
                .and_then(|p| rest.get(p))
                .copied()
                .unwrap_or(IDENTITY_QTS);
            rest.push(below_parent(&up, &src.rest(list, joint)));
        }
    }
    let apart = |a: usize, b: usize| {
        let d: [f32; 3] = std::array::from_fn(|k| rest[a].trans[k] - rest[b].trans[k]);
        d.iter().map(|v| v * v).sum::<f32>()
    };
    let nothing = OnBody {
        body: usize::MAX,
        lies: IDENTITY_QTS,
    };
    (body..rest.len())
        .map(|worn| {
            let hangs = src.above(worn).filter(|&p| {
                p < body && shown(p) && apart(p, worn) < HANGS_ON_PARENT_M * HANGS_ON_PARENT_M
            });
            let on = hangs.or_else(|| {
                (0..body)
                    .filter(|&b| shown(b))
                    .min_by(|&a, &b| apart(a, worn).total_cmp(&apart(b, worn)))
            });
            on.and_then(|b| {
                let lies = seen_from_parent(&holds_clothes(rest[b]), &rest[worn])?;
                Some(OnBody { body: b, lies })
            })
            .unwrap_or(nothing)
        })
        .collect()
}

/// `XIAOHU_EDITOR_POSE_LEVEL=0`: the detail level of a recording is told by its number of joints
/// alone, as before (to compare).
static LEVEL_BY_SHAPE: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var("XIAOHU_EDITOR_POSE_LEVEL").as_deref() != Ok("0"));

/// More joints than this no clothes bring (seen: 295 beside a body of 560, all the other lists).
const WORN_JOINTS_MOST: usize = 640;
/// A joint farther than this from where it belongs counts no more than this.
const MISFIT_MOST_MM: f32 = 100.0;
/// Bodies read at the right level stay under 23 mm, at a wrong one they are over 54.
const FITS_MM: u32 = 35;
const FITS_ALIKE_MM: u32 = 15;

/// How far, on average, the body's joints stand from their rest place below their parent, in
/// millimetres, when `recorded` is read as detail `level`. One joint too few or too many shifts
/// all that follow, which shows at once.
fn body_misfit_mm(src: &impl JointLists, recorded: &[BoneQts], level: usize) -> u32 {
    let body = src.joints(0);
    if body == 0 || body > MAX_BONES_PER_BANK * 2 {
        return MISFIT_MOST_MM as u32;
    }
    let step = (body / 100).max(1);
    let mut entry = [u16::MAX; MAX_BONES_PER_BANK * 2];
    let (mut next, mut looked_at, mut sum) = (0usize, 0u32, 0.0f32);
    for joint in 0..body {
        let there = src.in_level(0, joint, level);
        if there && next < u16::MAX as usize {
            entry[joint] = next as u16;
        }
        next += usize::from(there);
        if joint % step != 0 {
            continue;
        }
        let up = src
            .above(joint)
            .filter(|&p| p < joint)
            .map(|p| entry[p])
            .filter(|&e| e != u16::MAX)
            .map(usize::from);
        let this = (entry[joint] != u16::MAX).then_some(entry[joint] as usize);
        let (Some(up), Some(this)) = (up, this) else {
            continue; // No parent, or one this level lacks.
        };
        let (Some(up), Some(this)) = (recorded.get(up), recorded.get(this)) else {
            return MISFIT_MOST_MM as u32;
        };
        let rest = src.rest(0, joint).trans;
        let off = seen_from_parent(up, this).map_or(MISFIT_MOST_MM, |q| {
            let d: [f32; 3] = std::array::from_fn(|k| q.trans[k] - rest[k]);
            d.iter().map(|v| v * v).sum::<f32>().sqrt() * 1000.0
        });
        sum += off.min(MISFIT_MOST_MM); // (Not a number: the most.)
        looked_at += 1;
    }
    if looked_at == 0 {
        MISFIT_MOST_MM as u32
    } else {
        (sum / looked_at as f32) as u32
    }
}

/// The detail level a pose was recorded with, and whether it has the joints of all lists.
/// `None` = this recording does not belong to this skeleton.
///
/// The number of joints does not tell it when the double wears other clothes: 830 recorded
/// joints are nearer to level 1 of a double with 878 than to its level 0, but the body of level 1
/// lacks six joints from the 246th on, and one with 776 was refused and stood there stiff.
/// So the body's shape decides; the number only where that says nothing.
pub fn recorded_level(
    src: &impl JointLists,
    recorded: &[BoneQts],
    live_level: usize,
) -> Option<(usize, bool)> {
    let m = recorded.len();
    let total = |level: usize| {
        (0..src.lists())
            .map(|l| src.joints_at(l, level))
            .sum::<usize>()
    };
    if *LEVEL_BY_SHAPE {
        let mut found = [None; SKEL_LEVELS];
        let mut best = u32::MAX;
        for level in 0..SKEL_LEVELS {
            let body = if src.lists() > 0 { src.joints_at(0, level) } else { 0 };
            if (1..=m).contains(&body) && m - body <= WORN_JOINTS_MOST {
                let misfit = body_misfit_mm(src, recorded, level);
                best = best.min(misfit);
                found[level] = Some((misfit, total(level).abs_diff(m), level));
            }
        }
        if best == u32::MAX {
            return None;
        }
        // Among those that fit alike (vehicles, whose levels differ little) the number decides.
        return found
            .into_iter()
            .flatten()
            .filter(|f| f.0 <= best + FITS_ALIKE_MM)
            .min_by_key(|&(_, off, level)| (off, level != live_level, level))
            .filter(|&(misfit, off, _)| misfit <= FITS_MM || off <= 16.max(m / 8))
            .map(|(_, off, level)| (level, off == 0));
    }
    let live_level = live_level.min(SKEL_LEVELS - 1);
    if let Some(level) = std::iter::once(live_level)
        .chain(0..SKEL_LEVELS)
        .find(|&level| total(level) == m)
    {
        return Some((level, true));
    }
    (0..SKEL_LEVELS)
        .filter(|&level| src.lists() > 0 && (1..=m).contains(&src.joints_at(0, level)))
        .map(|level| (total(level).abs_diff(m), level))
        .min()
        .filter(|&(off, _)| off <= 16.max(m / 8))
        .map(|(_, level)| (level, false))
}

/// Writes object-space joints recorded at one detail level into a skeleton that is drawn at
/// another. A list holds the joints its level HAS, in order: entry `j` of one level is not
/// entry `j` of the other. Joints the recording lacks follow their parent in their rest pose;
/// those of clothes follow the body (`on_body`, empty = as the others), unless their parent
/// belongs to the clothes too and was recorded.
/// Returns the number of entries written, 0 when the recording does not fit.
#[allow(clippy::too_many_arguments)]
pub fn apply_across_levels(
    dst_data: &mut [u8],
    live_m: usize,
    remap: &[i16],
    parent: &[i16],
    recorded: &[BoneQts],
    live_level: usize,
    src: &impl JointLists,
    on_body: &[OnBody],
) -> usize {
    let n = remap.len().min(parent.len());
    if live_m == 0
        || live_m > MAX_BONES_PER_BANK
        || n > MAX_BONES_PER_BANK * 2
        || dst_data.len() < (2 * live_m + 1) * QTS_STRIDE_BYTES
        || (0..src.lists()).map(|l| src.joints(l)).sum::<usize>() != n
    {
        return 0;
    }
    let Some((level, same_lists)) = recorded_level(src, recorded, live_level) else {
        return 0;
    };
    let at = |j: usize| qts_bank2_offset(live_m, j);
    let entry_of = |joint: i16| usize::try_from(joint).ok().filter(|&j| j < live_m);
    let body = src.joints(0);
    let mut known = [false; MAX_BONES_PER_BANK * 2];
    let mut written = 0usize;
    let mut i = 0usize; // joint of the whole skeleton
    let mut r = 0usize; // entry of the recorded list
    for list in 0..src.lists() {
        for joint in 0..src.joints(list) {
            let entry = src.in_level(list, joint, level).then_some(r);
            r += usize::from(entry.is_some());
            let this = i;
            i += 1;
            let Some(live) = entry_of(remap[this]) else {
                continue;
            };
            // Only the body is certain when the lists differ.
            let from = entry
                .filter(|_| same_lists || list == 0)
                .and_then(|e| recorded.get(e));
            let lies_on = this
                .checked_sub(body)
                .and_then(|worn| on_body.get(worn))
                .filter(|_| !src.above(this).is_some_and(|p| p >= body && p < n && known[p]))
                .and_then(|on| Some((entry_of(*remap.get(on.body)?)?, on.lies)));
            let q = if let Some(q) = from {
                known[this] = true;
                sanitize_bone_qts(q)
            } else if let Some((on, lies)) = lies_on {
                below_parent(&holds_clothes(read_qts(dst_data, at(on))), &lies)
            } else {
                let rest = src.rest(list, joint);
                // A parent stands before its children: it is written already.
                let above = usize::try_from(parent[this])
                    .ok()
                    .filter(|&p| p < this)
                    .and_then(|p| entry_of(remap[p]));
                match above {
                    Some(p) => below_parent(&read_qts(dst_data, at(p)), &rest),
                    None => below_parent(&IDENTITY_QTS, &rest),
                }
            };
            write_qts(dst_data, at(live), &q);
            written += 1;
        }
    }
    written
}

const IDENTITY_QTS: BoneQts = BoneQts {
    quat: [0.0, 0.0, 0.0, 1.0],
    trans: [0.0; 3],
    pad0: 0.0,
    scale: [1.0; 3],
    pad1: 0.0,
};

/// `[C]` as `crSkeleton::UpdateBone` (`0x4da4e20`) puts a joint under its parent.
fn below_parent(up: &BoneQts, rest: &BoneQts) -> BoneQts {
    let turned = quat_rotate_vec3(
        up.quat,
        std::array::from_fn(|k| rest.trans[k] * up.scale[k]),
    );
    BoneQts {
        quat: quat_norm(quat_mul(up.quat, rest.quat)),
        trans: std::array::from_fn(|k| up.trans[k] + turned[k]),
        pad0: 0.0,
        scale: std::array::from_fn(|k| up.scale[k] * rest.scale[k]),
        pad1: 0.0,
    }
}

/// The joint `q` as seen from its parent `up`: `below_parent` the other way round.
/// `None` where the parent is squeezed to nothing.
fn seen_from_parent(up: &BoneQts, q: &BoneQts) -> Option<BoneQts> {
    if up.scale.iter().any(|s| s.abs() < 1e-4) {
        return None;
    }
    let back = quat_conj(quat_norm(up.quat));
    let away = quat_rotate_vec3(back, std::array::from_fn(|k| q.trans[k] - up.trans[k]));
    Some(BoneQts {
        quat: quat_norm(quat_mul(back, q.quat)),
        trans: std::array::from_fn(|k| away[k] / up.scale[k]),
        pad0: q.pad0,
        scale: std::array::from_fn(|k| q.scale[k] / up.scale[k]),
        pad1: q.pad1,
    })
}

/// Recordings hold the joints as they stand in the body (Bank 2). The title's own writers
/// (`0x48ab040`, `0x4da5740`) fill Bank 1, the joints as seen from their parents, in the same
/// go. They are skipped for our people, so Bank 1 kept the pose the person was made with:
/// whatever reads it saw somebody who stands still while the body walked.
///
/// `own_parent(joint, parent)`: the parent in the table is the joint's real one, not a stand-in
/// for one this detail level lacks; between those the title puts a transform of its own.
/// Returns the number of joints written.
pub fn fill_local_bank(
    dst_data: &mut [u8],
    live_m: usize,
    remap: &[i16],
    parent: &[i16],
    own_parent: impl Fn(usize, i16) -> bool,
) -> usize {
    if live_m == 0 || dst_data.len() < (2 * live_m + 1) * QTS_STRIDE_BYTES {
        return 0;
    }
    let entry_of = |joint: i16| usize::try_from(joint).ok().filter(|&j| j < live_m);
    let mut written = 0usize;
    for (joint, (&entry, &above)) in remap.iter().zip(parent).enumerate() {
        let Some(live) = entry_of(entry) else {
            continue;
        };
        let up = if above < 0 {
            qts_root_offset(live_m)
        } else {
            match remap.get(above as usize).copied().and_then(entry_of) {
                Some(p) if own_parent(joint, above) => qts_bank2_offset(live_m, p),
                _ => continue,
            }
        };
        let up = read_qts(dst_data, up);
        let q = read_qts(dst_data, qts_bank2_offset(live_m, live));
        if let Some(mut local) = seen_from_parent(&up, &q)
            && local.trans.iter().chain(&local.scale).all(|v| v.is_finite())
        {
            let old = read_qts(dst_data, qts_bank1_offset(live));
            (local.pad0, local.pad1) = (old.pad0, old.pad1);
            write_qts(dst_data, qts_bank1_offset(live), &local);
            written += 1;
        }
    }
    written
}

fn read_qts(buf: &[u8], off: usize) -> BoneQts {
    let from = &buf[off..off + QTS_STRIDE_BYTES];
    // SAFETY: 48 bytes of plain `f32`, read without asking for an alignment.
    unsafe { from.as_ptr().cast::<BoneQts>().read_unaligned() }
}

fn write_qts(buf: &mut [u8], off: usize, q: &BoneQts) {
    let to = &mut buf[off..off + QTS_STRIDE_BYTES];
    // SAFETY: as above.
    unsafe { to.as_mut_ptr().cast::<BoneQts>().write_unaligned(*q) };
}

/// The lists of a live skeleton: `[skel + 0x14]` descriptions from `[skel + 0x18]` on.
struct LiveJoints {
    skel: usize,
    lists: usize,
    total_n: usize,
    body_joints: usize,
}

impl LiveJoints {
    /// `None` when a description is not where it should be.
    ///
    /// # Safety
    /// `hdr` was read from a live skeleton that stays while the result is used.
    unsafe fn of(hdr: &SkeletonHeader) -> Option<Self> {
        let mut live = Self {
            skel: hdr.skel_ptr,
            lists: hdr.desc_count as usize,
            total_n: hdr.total_n as usize,
            body_joints: 0,
        };
        let good = (1..=SKEL_MAX_DESCS).contains(&live.lists)
            && live.total_n <= MAX_BONES_PER_BANK * 2
            && (0..live.lists).all(|l| {
                natives::plausible_ptr(live.desc(l))
                    && live.joints(l) <= MAX_BONES_PER_BANK * 2
                    && (live.joints(l) == 0 || natives::plausible_ptr(live.record(l, 0)))
            })
            && (0..live.lists).map(|l| live.joints(l)).sum::<usize>() == live.total_n;
        if !good {
            return None;
        }
        let body = live.joints(0);
        let split = unsafe { natives::read_u32(live.skel + SKEL_BODY_JOINTS_OFF) } as usize;
        if split != body {
            return None;
        }
        live.body_joints = body;
        Some(live)
    }

    fn desc(&self, list: usize) -> usize {
        unsafe { natives::read_u64(self.skel + SKEL_DESCS_OFF + list * 8) as usize }
    }

    /// The parent a joint of the whole skeleton is described with (`[C]` `0x4da5a50`).
    fn described_parent(&self, joint: usize) -> Option<i16> {
        if joint >= self.total_n {
            return None;
        }
        let split = unsafe { natives::read_u32(self.skel + SKEL_BODY_JOINTS_OFF) } as usize;
        if split != self.body_joints {
            return None;
        }
        let (table, at) = if joint < split {
            (self.desc(0) + DESC_PARENTS_OFF, joint)
        } else {
            (self.skel + SKEL_WORN_PARENTS_OFF, joint - split)
        };
        let table = unsafe { natives::read_u64(table) as usize };
        natives::plausible_ptr(table).then(|| unsafe { *((table + at * 2) as *const i16) })
    }

    fn record(&self, list: usize, joint: usize) -> usize {
        let records = unsafe { natives::read_u64(self.desc(list) + DESC_RECORDS_OFF) as usize };
        records + joint * BONE_RECORD_STRIDE
    }
}

impl JointLists for LiveJoints {
    fn lists(&self) -> usize {
        self.lists
    }
    fn joints(&self, list: usize) -> usize {
        let count = unsafe { *((self.desc(list) + DESC_BONE_COUNT_OFF) as *const i16) };
        usize::try_from(count).unwrap_or(0)
    }
    fn joints_at(&self, list: usize, level: usize) -> usize {
        let at = self.desc(list) + DESC_LEVEL_COUNTS_OFF + level * 2;
        usize::from(unsafe { *(at as *const u16) })
    }
    fn in_level(&self, list: usize, joint: usize, level: usize) -> bool {
        let at = self.record(list, joint) + BONE_RECORD_LEVEL_MASK_OFF;
        let mask = unsafe { natives::read_u32(at) };
        mask & (0x4000 << level) != 0
    }
    fn rest(&self, list: usize, joint: usize) -> BoneQts {
        // The first 48 bytes of a record; the id of the joint sits in the first gap.
        unsafe { (self.record(list, joint) as *const BoneQts).read_unaligned() }
    }
    fn above(&self, joint: usize) -> Option<usize> {
        usize::try_from(self.described_parent(joint)?).ok()
    }
}

/// Fingerprint of one person's skeleton descriptions and active/total joint counts.
/// Changes whenever the skeleton's descriptions or joint lengths (`live_m`, `total_n`) change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct OnBodyKey {
    puppet_id: u64,
    skel_ptr: usize,
    descs_hash: u64,
    live_m: usize,
    total_n: usize,
}

impl OnBodyKey {
    fn of(puppet_id: u64, joints: &LiveJoints, live_m: usize, total_n: usize) -> Self {
        let mut h: u64 = 0xCBF2_9CE4_8422_2325;
        let mut mix = |v: usize| {
            h ^= v as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01B3);
        };
        mix(joints.lists());
        for list in 0..joints.lists() {
            mix(joints.desc(list));
            let count = joints.joints(list);
            mix(count);
            if count > 0 {
                mix(joints.record(list, 0));
            }
        }
        Self {
            puppet_id,
            skel_ptr: joints.skel,
            descs_hash: h,
            live_m,
            total_n,
        }
    }
}

#[derive(Default)]
struct CachedOnBody {
    key: OnBodyKey,
    on_body: Vec<OnBody>,
}

/// Per-puppet worn-joint pairing cache (no global lock, no per-frame allocation once built).
/// Built once per person and reused across all pose hooks and frames until its descriptions
/// or joint lengths (`live_m`, `total_n`) change.
#[repr(align(64))]
struct PersonPairing {
    puppet_id: AtomicU64,
    last_told_recorded: AtomicUsize,
    /// Which pose (`PUBLISHED`) the title last put this person together from; 0: none. And which
    /// of their skeletons that was.
    composed_at: AtomicU64,
    composed_skel: AtomicUsize,
    /// Motion-tree frame `values` (`[job + 0x28]`) on which `0x48b0590` (non-cloth-mesh path) or
    /// `0x48b1350` wrote simulated worn joints under `BY_TITLE=1` in the current tree pass;
    /// cleared when the composer finishes (`composed_by_title`). 0: none.
    worked_values: AtomicUsize,
    /// `PUBLISHED` generation when `worked_values` was stamped.
    worked_gen: AtomicU64,
    /// Bit 0: `0x48b0590` (non-cloth-mesh path); bit 1: `0x48b1350`.
    worked_by: AtomicU8,
    /// `[0]` = primary skeleton, `[1]` = distinct pieces skeleton if any.
    slots: std::sync::RwLock<[CachedOnBody; 2]>,
    #[cfg(test)]
    rebuilds: AtomicUsize,
}

impl PersonPairing {
    fn new() -> Self {
        Self {
            puppet_id: AtomicU64::new(0),
            last_told_recorded: AtomicUsize::new(0),
            composed_at: AtomicU64::new(0),
            composed_skel: AtomicUsize::new(0),
            worked_values: AtomicUsize::new(0),
            worked_gen: AtomicU64::new(0),
            worked_by: AtomicU8::new(0),
            slots: std::sync::RwLock::new([CachedOnBody::default(), CachedOnBody::default()]),
            #[cfg(test)]
            rebuilds: AtomicUsize::new(0),
        }
    }

    fn bind(&self, puppet_id: u64) {
        if self.puppet_id.load(Ordering::Acquire) != puppet_id {
            self.puppet_id.store(puppet_id, Ordering::Release);
            self.last_told_recorded.store(0, Ordering::Relaxed);
            self.composed_at.store(0, Ordering::Release);
            self.worked_values.store(0, Ordering::Release);
            self.worked_gen.store(0, Ordering::Release);
            self.worked_by.store(0, Ordering::Release);
        }
    }

    fn clear(&self) {
        if self.puppet_id.swap(0, Ordering::AcqRel) != 0 {
            self.last_told_recorded.store(0, Ordering::Relaxed);
            self.worked_values.store(0, Ordering::Release);
            self.worked_gen.store(0, Ordering::Release);
            self.worked_by.store(0, Ordering::Release);
        }
    }

    fn release_memory(&self) {
        self.puppet_id.store(0, Ordering::Release);
        self.last_told_recorded.store(0, Ordering::Relaxed);
        self.worked_values.store(0, Ordering::Release);
        self.worked_gen.store(0, Ordering::Release);
        self.worked_by.store(0, Ordering::Release);
        if let Ok(mut guard) = self.slots.try_write() {
            for slot in guard.iter_mut() {
                slot.key = OnBodyKey::default();
                slot.on_body.clear();
                slot.on_body.shrink_to_fit();
            }
        }
    }

    fn mark_worked_worn(&self, values: usize, by: u8) {
        if values == 0 || by == 0 {
            return;
        }
        self.worked_gen
            .store(PUBLISHED.load(Ordering::Acquire), Ordering::Release);
        if self.worked_values.swap(values, Ordering::AcqRel) == values {
            self.worked_by.fetch_or(by, Ordering::AcqRel);
        } else {
            self.worked_by.store(by, Ordering::Release);
        }
    }

    fn worked_worn_mask(&self, values: usize) -> u8 {
        if values == 0 || self.worked_values.load(Ordering::Acquire) != values {
            return 0;
        }
        let stamped_gen = self.worked_gen.load(Ordering::Acquire);
        if PUBLISHED.load(Ordering::Acquire).wrapping_sub(stamped_gen) <= 1 {
            self.worked_by.load(Ordering::Acquire)
        } else {
            0
        }
    }

    fn clear_worked_worn(&self, values: usize) {
        if values != 0
            && self
                .worked_values
                .compare_exchange(values, 0, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            self.worked_by.store(0, Ordering::Release);
        }
    }

    /// Runs `f` with this person's cached `OnBody` slice, computing it at most once
    /// until `key` changes (zero allocation and zero global lock on steady-state calls).
    fn with_on_body<R>(
        &self,
        puppet_id: u64,
        joints: &LiveJoints,
        remap: &[i16],
        live_m: usize,
        f: impl FnOnce(&[OnBody]) -> R,
    ) -> R {
        let key = OnBodyKey::of(puppet_id, joints, live_m, remap.len());
        {
            let guard = self
                .slots
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(slot) = guard.iter().find(|s| s.key == key) {
                return f(&slot.on_body);
            }
        }
        {
            let mut guard = self
                .slots
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !guard.iter().any(|s| s.key == key) {
                let idx = if guard[0].key.puppet_id == puppet_id
                    && guard[0].key.skel_ptr != key.skel_ptr
                {
                    1
                } else {
                    0
                };
                let shown = |joint: usize| {
                    remap
                        .get(joint)
                        .is_some_and(|&j| usize::try_from(j).is_ok_and(|j| j < live_m))
                };
                guard[idx].on_body = lay_on_body(joints, shown);
                guard[idx].key = key;
                self.last_told_recorded.store(0, Ordering::Relaxed);
                #[cfg(test)]
                self.rebuilds.fetch_add(1, Ordering::Relaxed);
            }
        }
        let guard = self
            .slots
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let slice = guard
            .iter()
            .find(|s| s.key == key)
            .map_or(&[][..], |s| s.on_body.as_slice());
        f(slice)
    }

    fn needs_tell(&self, recorded_len: usize) -> bool {
        self.last_told_recorded.load(Ordering::Relaxed) != recorded_len
    }

    fn mark_told(&self, recorded_len: usize) {
        self.last_told_recorded
            .store(recorded_len, Ordering::Relaxed);
    }
}

/// One line for each of the first pairings of a recording with a skeleton: whether both wear the
/// same, and how far the clothes would stand from where they are now without `on_body`.
#[allow(clippy::too_many_arguments)]
fn tell_across_levels(
    dst: &[u8],
    m: usize,
    remap: &[i16],
    parent: &[i16],
    recorded: &[BoneQts],
    level: usize,
    joints: &LiveJoints,
    on_body: &[OnBody],
) {
    static TOLD_FULL: AtomicBool = AtomicBool::new(false);
    static TOLD: std::sync::Mutex<Vec<[usize; 3]>> = std::sync::Mutex::new(Vec::new());
    if TOLD_FULL.load(Ordering::Relaxed) {
        return;
    }
    let body = joints.joints(0);
    let pair = [recorded.len(), m, body];
    {
        let mut told = TOLD.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if told.len() >= 16 || told.contains(&pair) {
            if told.len() >= 16 {
                TOLD_FULL.store(true, Ordering::Relaxed);
            }
            return;
        }
        told.push(pair);
        if told.len() >= 16 {
            TOLD_FULL.store(true, Ordering::Relaxed);
        }
    }
    let mut old = dst.to_vec();
    apply_across_levels(&mut old, m, remap, parent, recorded, level, joints, &[]);
    let mut moved: Vec<f32> = (body..remap.len())
        .filter_map(|j| usize::try_from(remap[j]).ok().filter(|&j| j < m))
        .map(|j| {
            let at = qts_bank2_offset(m, j);
            let (a, b) = (read_qts(&old, at).trans, read_qts(dst, at).trans);
            (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
        })
        .collect();
    moved.sort_by(f32::total_cmp);
    let mm = |v: Option<&f32>| v.map_or(0, |v| (v * 1000.0) as u32);
    // A worn joint below another worn joint: what makes a sleeve hang.
    let in_a_row = (body..remap.len())
        .filter(|&j| joints.above(j).is_some_and(|p| p >= body))
        .count();
    let found = recorded_level(joints, recorded, level);
    tracing::info!(
        recorded = recorded.len(),
        live = m,
        level,
        recorded_level = found.map_or(99, |f| f.0),
        same_clothes = found.is_some_and(|f| f.1),
        lists = joints.lists(),
        body_joints = body,
        worn_joints = remap.len().saturating_sub(body),
        in_a_row,
        on_body = !on_body.is_empty(),
        moved_mid_mm = mm(moved.get(moved.len() / 2)),
        moved_max_mm = mm(moved.last()),
        "scene-pose: joints of clothes the recording does not hold"
    );
}

static REFUSED_ALL: AtomicU64 = AtomicU64::new(0);

/// Bring a recorded pose into the live skeleton `hdr`, at whatever detail it is drawn now.
///
/// # Safety
/// `hdr` was just read from a live skeleton, and nobody else writes its joints.
unsafe fn write_recorded_pose(
    hdr: &SkeletonHeader,
    recorded: &[BoneQts],
    pose_flags: u32,
    puppet_id: u64,
    pairing: Option<&PersonPairing>,
) -> usize {
    let m = hdr.mapped_m as usize;
    let Some(entries) = qts_entry_count(m) else {
        return 0;
    };
    // SAFETY: `data` holds `2 * M + 1` entries, then the two tables of `N` numbers.
    let dst = unsafe {
        std::slice::from_raw_parts_mut(hdr.data_ptr as *mut u8, entries * QTS_STRIDE_BYTES)
    };
    let one_list = pose_flags & PUPPET_POSE_BONES_DUAL_BANK == 0
        && (pose_flags & PUPPET_POSE_BONES_ACCUM_ONLY != 0 || recorded.len() != entries);
    if !one_list {
        return apply_override_to_raw_qts_buffer(dst, m, recorded, pose_flags);
    }
    let n = hdr.total_n as usize;
    // SAFETY: as above.
    let (remap, parent) = unsafe {
        let table = |off: usize| std::slice::from_raw_parts((hdr.data_ptr + off) as *const i16, n);
        (
            table(qts_remap_offset(m, 0)),
            table(qts_parent_offset(m, n, 0)),
        )
    };
    let joints = unsafe { LiveJoints::of(hdr) };
    let written = if let Some(joints) = joints.as_ref().filter(|_| recorded.len() != m) {
        let level = usize::from(hdr.lod_level);
        let mut run = |on_body: &[OnBody]| {
            let written =
                apply_across_levels(dst, m, remap, parent, recorded, level, joints, on_body);
            if written > 0 && pairing.is_none_or(|p| p.needs_tell(recorded.len())) {
                tell_across_levels(dst, m, remap, parent, recorded, level, joints, on_body);
                if let Some(p) = pairing {
                    p.mark_told(recorded.len());
                }
            }
            written
        };
        let written = if clothes_arm() & CLOTHES_WORN != 0 {
            if let Some(p) = pairing {
                p.with_on_body(puppet_id, joints, remap, m, run)
            } else {
                let shown = |joint: usize| {
                    remap
                        .get(joint)
                        .is_some_and(|&j| usize::try_from(j).is_ok_and(|j| j < m))
                };
                let on_body = lay_on_body(joints, shown);
                run(&on_body)
            }
        } else {
            run(&[])
        };
        if written == 0 && REFUSED_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::warn!(
                recorded = recorded.len(),
                live = m,
                level,
                body_joints = joints.joints(0),
                "scene-pose: a recorded pose does not fit this person, who stands as the title has it"
            );
        }
        if OVERRIDE_ACROSS_LEVELS_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::info!(
                recorded = recorded.len(),
                live = m,
                level = hdr.lod_level,
                written,
                "scene-pose: a pose goes into another detail level than it was recorded with"
            );
        }
        written
    } else {
        apply_override_to_raw_qts_buffer(dst, m, recorded, pose_flags)
    };
    if written > 0 && *LOCAL_BANK {
        let locals = fill_local_bank(dst, m, remap, parent, |joint, above| {
            m == n || joints.as_ref().and_then(|j| j.described_parent(joint)) == Some(above)
        });
        if LOCAL_BANK_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::info!(
                joints = n,
                live = m,
                locals,
                "scene-pose: joints are also written as seen from their parents"
            );
        }
    }
    written
}

/// `XIAOHU_EDITOR_POSE_LOCAL=0`: recorded people as before, Bank 1 left alone (to compare).
static LOCAL_BANK: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var("XIAOHU_EDITOR_POSE_LOCAL").as_deref() != Ok("0"));

/// Core lock-free `0x4da4e20` (`crSkeleton::UpdateBone`) guard for overridden puppets.
pub unsafe fn handle_partial_bone<F>(
    rcu: &PoseRcu,
    skel: usize,
    bone_idx: u32,
    call_original: F,
) -> bool
where
    F: FnOnce(usize, u32),
{
    if rcu.override_active_count() != 0 && skel != 0 {
        let guard = rcu.acquire_read();
        if let Some(e) = guard.data().table.lookup(skel)
            && e.kind == WATCH_OVERRIDE
            && !(VEHICLES_POSE_THEMSELVES.load(Ordering::Relaxed)
                && guard
                    .data()
                    .overrides
                    .get(e.slot_idx as usize)
                    .is_some_and(|ov| ov.pose_flags & POSE_OF_A_VEHICLE != 0))
        {
            PARTIAL_SUPPRESSED_1S.fetch_add(1, Ordering::Relaxed);
            PARTIAL_SUPPRESSED_ALL.fetch_add(1, Ordering::Relaxed);
            return true;
        }
    }
    call_original(skel, bone_idx);
    false
}

unsafe extern "system" fn pose_finalizer_detour(skel: usize) {
    let orig: unsafe extern "system" fn(usize) =
        unsafe { std::mem::transmute(POSE_ORIG.load(Ordering::Acquire)) };
    if !super::is_world_ready() {
        unsafe { orig(skel) };
        return;
    }
    let Some(rcu) = POSE_RCU.get() else {
        unsafe { orig(skel) };
        return;
    };
    pose_dump::skeleton(skel, "update.in");
    unsafe {
        handle_pose_finalizer_with_source(rcu, skel, FinalizerSource::DirectUpdate, |s| orig(s));
    }
    pose_dump::skeleton(skel, "update.out");
}

unsafe extern "system" fn pose_composer_fast_detour(job: usize) -> u8 {
    let orig: unsafe extern "system" fn(usize) -> u8 =
        unsafe { std::mem::transmute(POSE_COMPOSER_FAST_ORIG.load(Ordering::Acquire)) };
    if !super::is_world_ready() {
        return unsafe { orig(job) };
    }
    let Some(rcu) = POSE_RCU.get() else {
        return unsafe { orig(job) };
    };
    pose_dump::composer(job, "composer.in");
    let done = unsafe { handle_composer_job(rcu, job, FinalizerSource::ComposerFast, |j| orig(j)) };
    pose_dump::composer(job, "composer.out");
    done
}

unsafe extern "system" fn pose_composer_gen_detour(job: usize) -> u8 {
    let orig: unsafe extern "system" fn(usize) -> u8 =
        unsafe { std::mem::transmute(POSE_COMPOSER_GEN_ORIG.load(Ordering::Acquire)) };
    if !super::is_world_ready() {
        return unsafe { orig(job) };
    }
    let Some(rcu) = POSE_RCU.get() else {
        return unsafe { orig(job) };
    };
    pose_dump::composer(job, "composer.in");
    let done = unsafe { handle_composer_job(rcu, job, FinalizerSource::ComposerGen, |j| orig(j)) };
    pose_dump::composer(job, "composer.out");
    done
}

/// `(skeleton*, values*, places*)`: poses `crSkeleton` Bank 1 & Bank 2 directly from a frame.
/// Called unhooked on a ped's pieces skeleton (`[[creature + 0x80] + 0x40]`) inside worker job
/// `0x2bb4390` (`0x2bb4564`) immediately before cloth/hair/secondary simulation (`0x2bb457b` ->
/// `0x4eecdc0`, whose outputs are uploaded to the GPU in `0x3b0180` at `0x3b0d0a..0x3b0e39`),
/// and before both render matrix builders `0x3b1d47` (`0x534dba0`) and `0x3b1e99` (`0x4e33280`).
pub const POSE_FROM_FRAME_RVA: usize = 0x04DA_5740;
pub const POSE_FROM_FRAME_PROLOGUE: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x28,
    0x01, 0x00, 0x00,
];
static POSE_FROM_FRAME_ORIG: AtomicUsize = AtomicUsize::new(0);
static POSE_FROM_FRAME_ALL: AtomicU64 = AtomicU64::new(0);

/// `(skeleton*, matrices*, u32 count, u16 joints*)`: makes the matrices the pieces of a person are
/// drawn with, out of Bank 2 (`[C]` `0x3b1680` -> `0x534d620` -> `0x534dba0`).
pub const PIECES_MATRICES_RVA: usize = 0x0534_DBA0;
pub const PIECES_MATRICES_PROLOGUE: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xD8,
    0x00, 0x00, 0x00,
];
static PIECES_ORIG: AtomicUsize = AtomicUsize::new(0);
static PIECES_ALL: AtomicU64 = AtomicU64::new(0);

/// `pieces` if it is a skeleton beside the body's, else 0. Says for the first person which it is.
///
/// # Safety
/// `body` was read just now from the same person; script thread.
pub unsafe fn note_pieces_skeleton(
    body: &SkeletonHeader,
    pieces: usize,
    is_person: bool,
) -> usize {
    static TOLD: AtomicBool = AtomicBool::new(false);
    if clothes_arm() & (CLOTHES_DRAWN | CLOTHES_PRESIM) == 0 {
        return 0;
    }
    let other = unsafe { read_skeleton_header(pieces) }.filter(|h| h.skel_ptr != body.skel_ptr);
    if is_person && !TOLD.swap(true, Ordering::Relaxed) {
        tracing::info!(
            one_skeleton = pieces == body.skel_ptr,
            body_joints = body.total_n,
            body_live = body.mapped_m,
            pieces_joints = other.map_or(0, |h| h.total_n),
            pieces_live = other.map_or(0, |h| h.mapped_m),
            "scene-pose: the skeleton a person's pieces are drawn with"
        );
    }
    other.map_or(0, |h| h.skel_ptr)
}

/// Right before the pieces of a recorded person are drawn, the skeleton they are drawn with gets
/// the recorded pose. Whoever posed it since (the title's own animation does), clothes, hair and
/// hat stand where the body stands. `true`: written.
///
/// # Safety
/// `skel` is the live skeleton the title is about to read.
pub unsafe fn pose_the_pieces(rcu: &PoseRcu, skel: usize) -> bool {
    if skel == 0 || rcu.override_active_count() == 0 {
        return false;
    }
    let guard = rcu.acquire_read();
    let Some(e) = guard.data().table.lookup(skel) else {
        return false;
    };
    if e.kind != WATCH_OVERRIDE {
        return false;
    }
    let Some(ov) = guard.data().overrides.get(e.slot_idx as usize) else {
        return false;
    };
    let Some(hdr) = (unsafe { read_skeleton_header(skel) }) else {
        return false;
    };
    let recorded = &ov.qts[..ov.qts_len as usize];
    if recorded.is_empty() {
        return false;
    }
    let written = unsafe {
        write_recorded_pose(
            &hdr,
            recorded,
            ov.pose_flags,
            ov.puppet_id,
            rcu.override_pairing(ov.pairing_slot as usize),
        )
    };
    if PIECES_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::info!(
            recorded = recorded.len(),
            joints = hdr.total_n,
            live = hdr.mapped_m,
            written,
            "scene-pose: the pieces of a recorded person are drawn in the recorded pose"
        );
    }
    written > 0
}

/// Core handler for `0x4da5740` (`crSkeleton` direct frame pose, called at `0x2bb4564` on the
/// pieces skeleton right before `0x4eecdc0` cloth/hair simulation). Runs the original writer
/// first to preserve valid baseline/root state, then applies the recorded pose when `skel`
/// belongs to an active puppet override.
pub unsafe fn handle_pose_from_frame<F>(
    rcu: &PoseRcu,
    skel: usize,
    values: usize,
    places: usize,
    call_original: F,
) -> bool
where
    F: FnOnce(usize, usize, usize),
{
    let by_title = *BY_TITLE;
    let given = unsafe {
        give_the_title_inner(rcu, skel, 0, values, places, TitleFeed::DirectFrame, by_title)
    }
    .is_some();
    call_original(skel, values, places);
    if given {
        return true;
    }
    if clothes_arm() & CLOTHES_PRESIM == 0 {
        return false;
    }
    let written = unsafe { pose_the_pieces(rcu, skel) };
    if written && POSE_FROM_FRAME_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::info!(
            skel = format_args!("{skel:#x}"),
            "scene-pose: pieces skeleton posed before cloth simulation (0x4da5740)"
        );
    }
    written
}

unsafe extern "system" fn pose_from_frame_detour(skel: usize, values: usize, places: usize) {
    let orig: unsafe extern "system" fn(usize, usize, usize) =
        unsafe { std::mem::transmute(POSE_FROM_FRAME_ORIG.load(Ordering::Acquire)) };
    if !super::is_world_ready() || (!*BY_TITLE && clothes_arm() & CLOTHES_PRESIM == 0) {
        unsafe { orig(skel, values, places) };
        return;
    }
    let Some(rcu) = POSE_RCU.get() else {
        unsafe { orig(skel, values, places) };
        return;
    };
    pose_dump::from_frame(skel, values, places, "presim.in");
    unsafe {
        handle_pose_from_frame(rcu, skel, values, places, |s, v, p| orig(s, v, p));
    }
    pose_dump::from_frame(skel, values, places, "presim.out");
}

/// `(parts of a person*, f32 seconds, ..)`: simulates cloth, hair and what else swings. Its other
/// caller (`0x2ba92c2`) does not come by `0x4da5740`, so the pose is given at its door as well.
pub const CLOTH_SIM_RVA: usize = 0x04EE_CDC0;
pub const CLOTH_SIM_PROLOGUE: [u8; 15] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x78, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x60,
];
static CLOTH_SIM_ORIG: AtomicUsize = AtomicUsize::new(0);
static CLOTH_SIM_ALL: AtomicU64 = AtomicU64::new(0);
/// `(parts of a person*) -> creature*`, as its callers use it (`[C]` `0x2bb43d8`, `0x2b9835d`).
const FN_CREATURE_OF_PARTS: usize = 0x04DB_7870;
const CREATURE_OF_PARTS_CODE: [u8; 3] = [0x0F, 0xB6, 0x05];
static CREATURE_OF_PARTS: AtomicUsize = AtomicUsize::new(0);

/// In the parts: whether the step asked for with the job counts and not the argument, and that
/// step (`[C]` `0x4eece2d`; `0x32acca` leaves it there).
const PARTS_HAVE_STEP: usize = 0x439;
const PARTS_STEP: usize = 0x43C;
static HAIR_TIME_ALL: AtomicU64 = AtomicU64::new(0);

/// Whose skeleton of a scene `skel` is; 0: nobody's.
fn puppet_of(rcu: &PoseRcu, skel: usize) -> u64 {
    if skel == 0 {
        return 0;
    }
    let guard = rcu.acquire_read();
    let data = guard.data();
    data.table
        .lookup(skel)
        .filter(|e| e.kind == WATCH_OVERRIDE)
        .and_then(|e| data.overrides.get(e.slot_idx as usize))
        .map_or(0, |ov| ov.puppet_id)
}

fn said_hair_time(puppet: u64, seconds: f32, by: &str) {
    if puppet != 0 && HAIR_TIME_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::info!(
            seconds = f64::from(seconds),
            by,
            "scene-pose: hair and clothes of recorded people go by the scene's time (XIAOHU_EDITOR_STILL_HAIR)"
        );
    }
}

/// `bool(Job*)`: a piece that hangs loose works out its moving frames, wind and all (`[C]`
/// `0x48b0590` -> `0x42a5940`); one job for each such node of a person's motion tree. The node
/// asked for it with the step of the tree (`0x4f8342d`).
pub const LOOSE_JOB_RVA: usize = 0x048B_0590;
pub const LOOSE_JOB_PROLOGUE: [u8; 17] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0xB8, 0x38, 0x84, 0x00,
    0x00,
];
/// `[C]` `0x5002fc9`, `0x5003065`: what the tree works on, in it the creature, whose `+0x80` is
/// the holder of the skeleton; `0x48b0601`: the step; `0x48b0607`: the piece.
const LOOSE_JOB_TREE_OFF: usize = 0x38;
const TREE_CREATURE_OFF: usize = 0x98;
const CREATURE_HOLDER_OFF: usize = 0x80;
const LOOSE_JOB_PIECE_OFF: usize = 0x40;
const LOOSE_JOB_STEP_OFF: usize = 0x48;
static LOOSE_ORIG: AtomicUsize = AtomicUsize::new(0);

/// Gives such a job the scene's step in place of the title's.
///
/// # Safety
/// `job` is one at its start.
unsafe fn time_loose_job(rcu: Option<&PoseRcu>, job: usize) {
    let follow = |at: usize| {
        let to = if natives::plausible_ptr(at) {
            unsafe { natives::read_u64(at) as usize }
        } else {
            0
        };
        if natives::plausible_ptr(to) { to } else { 0 }
    };
    if !natives::plausible_ptr(job) {
        return;
    }
    let puppet = rcu.filter(|r| r.override_active_count() != 0).map_or(0, |rcu| {
        let creature = follow(follow(job + LOOSE_JOB_TREE_OFF) + TREE_CREATURE_OFF);
        let holder = follow(creature + CREATURE_HOLDER_OFF);
        puppet_of(rcu, follow(holder + HOLDER_SKELETON_OFF))
    });
    let piece = follow(job + LOOSE_JOB_PIECE_OFF);
    if let Some(own) = super::hair_time::seconds(puppet, piece) {
        unsafe { ((job + LOOSE_JOB_STEP_OFF) as *mut f32).write_volatile(own) };
        said_hair_time(puppet, own, "loose piece");
    }
}

/// `[C]` `0x48b063c`: `4` = Verlet cloth (`0x42a5940` -> `0x42a5cf0`), else strand hair
/// (`0x48b0880` -> `0x429ccd0` -> `0x5088850`).
const TREE_KIND_OFF: usize = 0xD2;
const TREE_KIND_CLOTH: u8 = 4;
/// `[C]` `0x48b0631`: active transform pointer on `piece` (`[job + 0x40]`); null = inactive piece.
const PIECE_TRANSFORM_OFF: usize = 0x60;
/// `[C]` `0x2b9fbc0` (`cmd 0x13` from `0x52ae150` warp=1 -> `0x2b98708`), `0x2ba65db` (creation):
/// setting bit `0x10` at `[piece + 0x207]` runs the title's own warp/creation cloth & hair reset
/// (`0x42a59d2` -> `0x54d0b90` / `0x19b50` / `0x4e19c0` / `[+0x205]|=2` on cloth; `0x429cdb4` ->
/// `0x1d5b00` / `0x428f7a0` / `0x4e19c0` / `[+0x205]|=2` on hair), then clears bit `0x10` at
/// `0x42a65eb` / `0x5088bc4`.
const PIECE_RESET_FLAGS_OFF: usize = 0x207;
const PIECE_RESET_WARP_BIT: u8 = 0x10;
/// `[C]` `0x5088883` skips `0x508b280` (`0x1d5b00`) and `0x428f7a0` when `dt <= 1e-6`
/// (`[sim_cfg + 0x1f4] == 0`, set at `0x429ec74`); `0x508b649` computes `1.0 / dt` when `dt > 1e-7`.
/// On paused scenes (`hair_time` sets `dt = 0.0`), supply a safe small step on non-cloth (hair)
/// trees so strands still snap cleanly to the recorded pose.
const PIN_STEP_GATE: f32 = 1e-6;
const PIN_MIN_STRAND_STEP: f32 = 1.0 / 120.0;
/// Bit 0 = cloth (`kind == 4`) logged, bit 1 = hair (`kind != 4`) logged.
static CLOTH_PIN_TOLD: AtomicU8 = AtomicU8::new(0);

/// On by default since the pictures of 27 Dec 2026 (the same take, with and without): left to the
/// title's simulation the shorts of a walking person came through the hem of the shirt after a
/// jump, while playing and from behind; pinned the shirt was whole. It hangs a little stiffer.
/// `XIAOHU_EDITOR_CLOTH_PIN=0`: as before. It runs the title's warp/creation cloth & hair reset
/// (`[piece + 0x207] |= 0x10`) on our doubles in every `0x48b0590` step, so loose clothes and hair
/// stay pinned stiffly to the recorded body across plays, seeks, cuts, and pauses.
static CLOTH_PIN: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var("XIAOHU_EDITOR_CLOTH_PIN").as_deref() != Ok("0"));

/// Applies the title's warp/creation cloth & hair reset (`[piece + 0x207] |= 0x10`, `[C]`
/// `0x2b9fbc0` / `0x2ba65db`) to a host-owned double's active `0x48b0590` loose-piece job.
/// Ensures `[job + 0x28]` holds the recorded pose when `already_fed` is false (e.g. with
/// `XIAOHU_EDITOR_POSE_LOOSE=0`), and ensures `dt > 1e-6` on strand-hair trees (`[tree + 0xd2] != 4`)
/// so paused/seeked scenes still run `0x508b280` (`0x1d5b00`) and `0x428f7a0` (`[C]` `0x5088883`).
/// Returns `Some((tree_kind, prev_flags, fed))` when the reset was armed; `None` for non-puppets
/// or inactive/invalid jobs.
///
/// # Safety
/// `job` is a live `0x48b0590` job at entry, before the title reads `[piece + 0x207]`.
pub unsafe fn pin_loose_job(
    rcu: &PoseRcu,
    job: usize,
    already_fed: bool,
) -> Option<(u8, u8, usize)> {
    let follow = |at: usize| {
        let to = if natives::plausible_ptr(at) {
            unsafe { natives::read_u64(at) as usize }
        } else {
            0
        };
        if natives::plausible_ptr(to) { to } else { 0 }
    };
    if rcu.override_active_count() == 0 || !natives::plausible_ptr(job) {
        return None;
    }
    let tree = follow(job + LOOSE_JOB_TREE_OFF);
    let piece = follow(job + LOOSE_JOB_PIECE_OFF);
    if tree == 0 || piece == 0 {
        return None;
    }
    let holder = follow(follow(tree + TREE_CREATURE_OFF) + CREATURE_HOLDER_OFF);
    let skel = follow(holder + HOLDER_SKELETON_OFF);
    if puppet_of(rcu, skel) == 0 {
        return None;
    }
    // Match `0x48b0631`: skip pieces with no active transform (`[piece + 0x60] == 0`).
    if unsafe { natives::read_u64(piece + PIECE_TRANSFORM_OFF) } == 0 {
        return None;
    }
    let fed = if already_fed {
        0
    } else {
        unsafe { pose_loose_job(rcu, job) }
    };
    let flags_ptr = (piece + PIECE_RESET_FLAGS_OFF) as *mut u8;
    // SAFETY: `piece` is a live `0x48b0590` piece whose `+0x207` byte holds the title's reset bits
    // (`0x42a59d2` / `0x429cdb4`); atomic OR preserves all sibling bits cleanly.
    let prev_flags = unsafe { AtomicU8::from_ptr(flags_ptr) }
        .fetch_or(PIECE_RESET_WARP_BIT, Ordering::AcqRel);
    let tree_kind = unsafe { natives::read_u8(tree + TREE_KIND_OFF) };
    if tree_kind != TREE_KIND_CLOTH {
        let step_ptr = (job + LOOSE_JOB_STEP_OFF) as *mut f32;
        let step = unsafe { step_ptr.read_volatile() };
        if !step.is_finite() || step <= PIN_STEP_GATE {
            unsafe { step_ptr.write_volatile(PIN_MIN_STRAND_STEP) };
        }
    }
    Some((tree_kind, prev_flags, fed))
}

unsafe extern "system" fn loose_job_detour(job: usize) -> u8 {
    let orig: unsafe extern "system" fn(usize) -> u8 =
        unsafe { std::mem::transmute(LOOSE_ORIG.load(Ordering::Acquire)) };
    pose_dump::loose(job, "loose.door");
    let mut worked: Option<(&PoseRcu, usize, usize)> = None;
    if super::is_world_ready() {
        let rcu = POSE_RCU.get().map(|rcu| &**rcu);
        unsafe { time_loose_job(rcu, job) };
        if let Some(rcu) = rcu {
            let by_title = *BY_TITLE;
            let legacy = *LOOSE_POSED && clothes_arm() & CLOTHES_SWING != 0;
            let mut already_fed = false;
            let mut fed = 0usize;
            if by_title || legacy {
                let res = unsafe {
                    pose_loose_job_inner(
                        rcu,
                        job,
                        by_title,
                        legacy,
                        TREE_LAYOUT_INIT.load(Ordering::Acquire),
                        ALT_FRAME_COMP_TYPE_PTR.load(Ordering::Acquire),
                    )
                };
                fed = res.fed;
                already_fed = true;
                if fed > 0 && LOOSE_POSED_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
                    tracing::info!(
                        fed,
                        "scene-pose: loose clothes and hair stand on the recorded pose (0x48b0590)"
                    );
                }
                if by_title && res.title_fed && res.tree_kind != TREE_KIND_CLOTH {
                    worked = Some((rcu, res.skel, res.values));
                }
            }
            if *CLOTH_PIN
                && let Some((tree_kind, prev_flags, pin_fed)) =
                    unsafe { pin_loose_job(rcu, job, already_fed) }
            {
                let bit = if tree_kind == TREE_KIND_CLOTH { 1 } else { 2 };
                if CLOTH_PIN_TOLD.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
                    let kind = if tree_kind == TREE_KIND_CLOTH {
                        "cloth"
                    } else {
                        "hair"
                    };
                    tracing::info!(
                        kind,
                        tree_kind,
                        prev_flags = format_args!("{prev_flags:#04x}"),
                        fed = fed + pin_fed,
                        "scene-pose: cloth and hair pinned with the title's warp reset (XIAOHU_EDITOR_CLOTH_PIN=1, 0x48b0590)"
                    );
                }
            }
        }
    }
    pose_dump::loose(job, "loose.in");
    let done = unsafe { orig(job) };
    if let Some((rcu, skel, values)) = worked {
        unsafe { mark_title_worked_worn(rcu, skel, values, WORKED_BY_LOOSE) };
    }
    pose_dump::loose(job, "loose.out");
    done
}

/// `[C]` `0x5089470`: where the tree keeps the holder of the places (`+0x20` behind its pointer).
/// `0x4f833b0` (maker of `0x48b0590`) never calls `0x5089470`, and `0x48aa630` (`0x48aa6c3`) is
/// gated on `([tree + 0xd3] & 0x10) != 0`; `0x50893a0` lazily calls `0x5089470(tree)` at
/// `0x50893e3`. Call `0x5089470` at entry when `[tree + 0x88] == 0`.
const TREE_LAYOUT_OFF: usize = 0x88;
const FN_TREE_LAYOUT_INIT: usize = 0x0508_9470;
const TREE_LAYOUT_INIT_CODE: [u8; 16] = [
    0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0x81, 0x98, 0x00, 0x00, 0x00, 0x48, 0x89, 0xCE, 0x48,
];
static TREE_LAYOUT_INIT: AtomicUsize = AtomicUsize::new(0);
static LOOSE_LAYOUT_NULL_ALL: AtomicU64 = AtomicU64::new(0);
static LOOSE_BY_TITLE_UNGATED_ALL: AtomicU64 = AtomicU64::new(0);
static LOOSE_ID_ROOT_ALL: AtomicU64 = AtomicU64::new(0);

/// `[C]` `0x48b06a2..0x48b06e9`: on non-cloth-mesh trees (`[tree + 0xd2] != 4`), `0x48b0590` reads
/// `[creature + 0xc0 + [0x9fee6b8]]` -> `[creature + 0x10 + slot*8]` -> `f32 [comp + 0x50] > 0.001`
/// (`[0x6159ec4]`) before loading a second `0x1fbfb701` frame via `0x4eb0a10` -> `0x461050`.
const LOOSE_ALT_FRAME_INSN_RVA: usize = 0x048B_06A2;
const LOOSE_ALT_FRAME_INSN_CODE: [u8; 7] = [0x0F, 0xB6, 0x05, 0x0F, 0xE0, 0x73, 0x05];
const ALT_FRAME_COMP_TYPE_RVA: usize = 0x09FE_E6B8;
const CREATURE_COMP_PTRS_OFF: usize = 0x10;
const CREATURE_COMP_MAP_OFF: usize = 0xC0;
const CREATURE_COMP_MAX_SLOTS: usize = 14;
const ALT_FRAME_COMP_WEIGHT_OFF: usize = 0x50;
const ALT_FRAME_WEIGHT_EPS: f32 = 0.001;
static ALT_FRAME_COMP_TYPE_PTR: AtomicUsize = AtomicUsize::new(0);
static LOOSE_ALT_CHECKED_ALL: AtomicU64 = AtomicU64::new(0);
static LOOSE_ALT_FRAME_ALL: AtomicU64 = AtomicU64::new(0);

/// `[C]` `0x48ab1cb`: the fourth number of a place is the joint's parent.
const FRAME_PARENT_MASK: u16 = 0x07FF;
static LOOSE_POSED_ALL: AtomicU64 = AtomicU64::new(0);

/// `XIAOHU_EDITOR_POSE_LOOSE=0`: loose pieces stand on the title's own pose, as before (to compare).
static LOOSE_POSED: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var("XIAOHU_EDITOR_POSE_LOOSE").as_deref() != Ok("0"));

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct LooseAltFrame {
    has_comp: bool,
    weight: f32,
    active: bool,
}

/// Lock-free, read-only mirror of the `0x48b063c..0x48b06e9` gate that decides whether `0x48b0590`
/// loads a second `0x1fbfb701` frame via `0x4eb0a10` -> `0x461050`.
///
/// # Safety
/// `creature` is a live `crCreature*` (`[tree + 0x98]`) and `comp_type_ptr`, when non-zero, points
/// at the `u8` component type index (`[image_base + 0x9fee6b8]`).
unsafe fn inspect_loose_alt_frame(
    creature: usize,
    tree_kind: u8,
    comp_type_ptr: usize,
) -> LooseAltFrame {
    if !natives::plausible_ptr(creature) || !natives::plausible_ptr(comp_type_ptr) {
        return LooseAltFrame::default();
    }
    let comp_type = unsafe { natives::read_u8(comp_type_ptr) } as usize;
    let slot = unsafe { natives::read_u8(creature + CREATURE_COMP_MAP_OFF + comp_type) } as usize;
    if slot == 0xFF || slot >= CREATURE_COMP_MAX_SLOTS {
        return LooseAltFrame::default();
    }
    let comp = unsafe { natives::read_u64(creature + CREATURE_COMP_PTRS_OFF + slot * 8) as usize };
    if !natives::plausible_ptr(comp) {
        return LooseAltFrame::default();
    }
    let weight = f32::from_bits(unsafe { natives::read_u32(comp + ALT_FRAME_COMP_WEIGHT_OFF) });
    // Matches x86 `vucomiss xmm0, [0x6159ec4]; jbe` (false for NaN and `<= 0.001`).
    let active = tree_kind != TREE_KIND_CLOTH && weight > ALT_FRAME_WEIGHT_EPS;
    LooseAltFrame {
        has_comp: true,
        weight,
        active,
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct LooseJobFeed {
    fed: usize,
    title_fed: bool,
    skel: usize,
    values: usize,
    tree_kind: u8,
}

/// Gives the frame a loose piece stands on the recorded pose. This job comes before the composer:
/// it hung shirts, shorts and long hair on the title's own pose of a recorded person, somebody who
/// stands on their own origin, while the body was drawn as recorded.
///
/// # Safety
/// `job` is one at its start.
unsafe fn pose_loose_job(rcu: &PoseRcu, job: usize) -> usize {
    unsafe {
        pose_loose_job_inner(
            rcu,
            job,
            *BY_TITLE,
            true,
            TREE_LAYOUT_INIT.load(Ordering::Acquire),
            ALT_FRAME_COMP_TYPE_PTR.load(Ordering::Acquire),
        )
        .fed
    }
}

unsafe fn pose_loose_job_inner(
    rcu: &PoseRcu,
    job: usize,
    by_title: bool,
    legacy: bool,
    layout_init_fn: usize,
    comp_type_ptr: usize,
) -> LooseJobFeed {
    let follow = |at: usize| {
        let to = if natives::plausible_ptr(at) {
            unsafe { natives::read_u64(at) as usize }
        } else {
            0
        };
        if natives::plausible_ptr(to) { to } else { 0 }
    };
    if rcu.override_active_count() == 0 || !natives::plausible_ptr(job) {
        return LooseJobFeed::default();
    }
    let tree = follow(job + LOOSE_JOB_TREE_OFF);
    if tree == 0 {
        return LooseJobFeed::default();
    }
    let creature = follow(tree + TREE_CREATURE_OFF);
    let holder = follow(creature + CREATURE_HOLDER_OFF);
    let skel = follow(holder + HOLDER_SKELETON_OFF);
    let person = puppet_of(rcu, skel);
    if skel == 0 || person == 0 {
        return LooseJobFeed::default();
    }
    // `[C]` `0x48b0631`: a piece without this is not worked out, and the frame not looked at.
    let piece = follow(job + LOOSE_JOB_PIECE_OFF);
    if piece != 0 && unsafe { natives::read_u64(piece + PIECE_TRANSFORM_OFF) } == 0 {
        return LooseJobFeed::default();
    }
    let mut layout = follow(tree + TREE_LAYOUT_OFF);
    let tree_kind = if by_title || comp_type_ptr != 0 || layout == 0 {
        unsafe { natives::read_u8(tree + TREE_KIND_OFF) }
    } else {
        TREE_KIND_CLOTH
    };
    if by_title && LOOSE_BY_TITLE_UNGATED_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::info!(
            person,
            tree_kind,
            loose_posed = *LOOSE_POSED,
            swing_arm = clothes_arm() & CLOTHES_SWING != 0,
            "scene-pose: loose piece reached under XIAOHU_EDITOR_POSE_BY_TITLE without LOOSE_POSED/SWING gate (0x48b0590)"
        );
    }
    if comp_type_ptr != 0 {
        let alt = unsafe { inspect_loose_alt_frame(creature, tree_kind, comp_type_ptr) };
        if LOOSE_ALT_CHECKED_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::info!(
                person,
                tree_kind,
                has_comp = alt.has_comp,
                weight = f64::from(alt.weight),
                active = alt.active,
                "scene-pose: checked loose piece second 0x1fbfb701 frame gate (0x48b0590)"
            );
        }
        if alt.active && LOOSE_ALT_FRAME_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::info!(
                person,
                tree_kind,
                weight = f64::from(alt.weight),
                "scene-pose: loose piece took second 0x1fbfb701 frame path (0x48b0590 -> 0x461050)"
            );
        }
    }
    // `[C]` The step itself asks for the places before it uses them, whether there are some or not
    // (`0x50893a0` -> `0x5089470` -> `0x4e2abb0`): they belong to one skeleton and one frame, told by
    // a key in their first 8 bytes, and are made anew when those have changed (other clothes). Old
    // places would send our numbers past the end of the frame.
    let was_there = layout != 0;
    if layout_init_fn != 0 {
        // SAFETY: the title makes the same call with the same tree on the same thread a moment later.
        let init: unsafe extern "system" fn(usize) -> usize =
            unsafe { std::mem::transmute(layout_init_fn) };
        let _ = unsafe { init(tree) };
        layout = follow(tree + TREE_LAYOUT_OFF);
    }
    if !was_there && LOOSE_LAYOUT_NULL_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::info!(
            person,
            tree = format_args!("{tree:#x}"),
            tree_kind,
            filled = layout != 0,
            has_init = layout_init_fn != 0,
            "scene-pose: loose piece arrived with null tree layout ([tree+0x88]==0), initialized via 0x5089470"
        );
    }
    if layout == 0 {
        return LooseJobFeed {
            fed: 0,
            title_fed: false,
            skel,
            values: 0,
            tree_kind,
        };
    }
    let values = unsafe { natives::read_u64(job + POSE_JOB_VALUES_OFF) as usize };
    let frame = unsafe { natives::read_u64(job + JOB_FRAME_OFF) as usize };
    if by_title
        && let Some((fed, _)) = unsafe {
            give_the_title_inner(
                rcu,
                skel,
                frame,
                values,
                layout + LAYOUT_PLACES_OFF,
                TitleFeed::Loose,
                true,
            )
        }
    {
        return LooseJobFeed {
            fed,
            title_fed: true,
            skel,
            values,
            tree_kind,
        };
    }
    if !legacy || !unsafe { pose_the_pieces(rcu, skel) } {
        return LooseJobFeed {
            fed: 0,
            title_fed: false,
            skel,
            values,
            tree_kind,
        };
    }
    let Some(hdr) = (unsafe { read_skeleton_header(skel) }) else {
        return LooseJobFeed {
            fed: 0,
            title_fed: false,
            skel,
            values,
            tree_kind,
        };
    };
    let fed = unsafe { feed_frame_for_sum(frame, values, layout + LAYOUT_PLACES_OFF, &hdr) };
    LooseJobFeed {
        fed,
        title_fed: false,
        skel,
        values,
        tree_kind,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FrameFeedSpec {
    /// `true` for `0x48ab040` (`ComposerFast`): missing (`0x8000`) channels come from Bank 1
    /// (`[C]` `0x4e35140`). `false` for `0x4da5740`, `0x48b1350`, and `0x48b0590` (`0x4de9660`).
    composing: bool,
    /// `true` for `0x48b0590` (`[C]` `0x4de9070` starts root bones from `IDENTITY_QTS` and never
    /// reads `qts_root_offset(m)`). `false` for `0x48ab040`, `0x48ab3f0`, `0x4da5740`, `0x48b1350`,
    /// and `0x6e9390`.
    identity_root: bool,
    /// `true` when `list > 0` worn joints worked out earlier in this pass must stay untouched.
    keep_worn: bool,
    /// `true` where the title makes the skeleton out of this frame and nothing else. A joint moved
    /// by other means has no place in it (`0x8000`) and would come out at rest: such a pose is not
    /// for the title to put together (`None`), we write it ourselves as before.
    must_hold: bool,
}

/// So far (m) a joint may come out beside the recorded one with `FrameFeedSpec::must_hold`.
const HOLDS_WITHIN_M: f32 = 0.005;
static NOT_HELD_ALL: AtomicU64 = AtomicU64::new(0);

/// Writes the pose of Bank 2 into a frame for a reader that adds the joints up by itself, from the
/// frame alone (`[C]` `0x4de9660` / `0x4de9070`: identity root, value or rest pose where absent).
/// Unlike the composer it also goes through joints this detail level lacks. Those stand at rest
/// here, and what hangs on them is seen from there, so every joint the level has comes out where
/// Bank 2 has it. Returns the number of values written.
///
/// # Safety
/// The tables are those of the frame of the live skeleton `hdr`; nobody else uses them now.
unsafe fn feed_frame_for_sum(
    frame: usize,
    values: usize,
    places: usize,
    hdr: &SkeletonHeader,
) -> usize {
    if !unsafe { places_fit(places, hdr, frame, "loose piece") } {
        return 0;
    }
    let Some(joints) = (unsafe { LiveJoints::of(hdr) }) else {
        return 0;
    };
    let m = hdr.mapped_m as usize;
    let mut joint = 0usize;
    let known = |_: usize, _: usize| {
        let live = (hdr.data_ptr + qts_remap_offset(m, joint)) as *const i16;
        joint += 1;
        let live = usize::try_from(unsafe { live.read_unaligned() })
            .ok()
            .filter(|&j| j < m)?;
        let at = (hdr.data_ptr + qts_bank2_offset(m, live)) as *const BoneQts;
        Some(unsafe { at.read_unaligned() })
    };
    let spec = FrameFeedSpec {
        composing: false,
        identity_root: true,
        keep_worn: false,
        must_hold: false,
    };
    unsafe { feed_frame_joints(values, places, hdr, &joints, spec, known) }.unwrap_or(0)
}

/// Writes joints into a frame, each as seen from its parent. `known(list, joint of that list)`,
/// asked once for every joint in order: where it stands in the body. A joint nobody knows (or a
/// preserved worn joint when `spec.keep_worn`) keeps the frame's own numbers untouched; one the
/// skeleton's level lacks stands at rest.
/// Returns the number of values written; `None` when the tables cannot be those of a frame.
///
/// # Safety
/// As `feed_frame_for_sum`; with `spec.composing` Bank 1 of the skeleton is ours to write.
unsafe fn feed_frame_joints(
    values: usize,
    places: usize,
    hdr: &SkeletonHeader,
    joints: &LiveJoints,
    spec: FrameFeedSpec,
    mut known: impl FnMut(usize, usize) -> Option<BoneQts>,
) -> Option<usize> {
    thread_local! {
        static STANDS: std::cell::RefCell<Vec<BoneQts>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }
    let mapped = 0x0001_0000..0x0000_8000_0000_0000;
    let (n, m) = (hdr.total_n as usize, hdr.mapped_m as usize);
    if !mapped.contains(&values)
        || values % 16 != 0
        || !mapped.contains(&places)
        || m > MAX_BONES_PER_BANK
        || n > MAX_BONES_PER_BANK * 2
    {
        return None;
    }
    let place_of = |joint: usize| {
        let at = (places + joint * FRAME_PLACE_STRIDE) as *const [u16; 4];
        unsafe { at.read_unaligned() }
    };
    let up_of = |place: [u16; 4]| {
        let up = place[3] & FRAME_PARENT_MASK;
        (up != FRAME_PARENT_MASK).then_some(usize::from(up))
    };
    // A parent stands before its children; else this is no such table, and nothing is touched.
    if (0..n).any(|joint| up_of(place_of(joint)).is_some_and(|up| up >= joint)) {
        return None;
    }
    // Where a value has its own place in the frame. Those without one share a place.
    let slot = |raw: u16| {
        let at = values + usize::from(raw & FRAME_PLACE_MASK) * 4;
        (raw & FRAME_PLACE_MISSING == 0 && at % 16 == 0).then_some(at as *mut [f32; 4])
    };
    let is_unset = |v: &[f32; 4]| v.iter().any(|v| v.to_bits() == u32::MAX);
    let get = |raw: u16| {
        slot(raw)
            .map(|at| unsafe { at.read() })
            .filter(|v| !is_unset(v))
    };
    let put = |raw: u16, new: [f32; 4], numbers: usize| {
        let Some(at) = slot(raw) else {
            return 0;
        };
        let mut value = unsafe { at.read() };
        if !is_unset(&value) && (0..numbers).all(|k| (value[k] - new[k]).abs() < 1e-6) {
            return 0;
        }
        value[..numbers].copy_from_slice(&new[..numbers]);
        if value[3].to_bits() == u32::MAX {
            value[3] = new[3];
        }
        unsafe { at.write(value) };
        1
    };
    let skel_root = (hdr.data_ptr + qts_root_offset(m)) as *const BoneQts;
    let skel_root = unsafe { skel_root.read_unaligned() };
    let root = if spec.identity_root {
        IDENTITY_QTS
    } else {
        skel_root
    };
    let mut off = 0.0f32;
    let written = STANDS.with_borrow_mut(|stands| {
        stands.clear();
        let mut written = 0usize;
        for (list, in_list) in
            (0..joints.lists()).flat_map(|l| (0..joints.joints(l)).map(move |j| (l, j)))
        {
            let joint = stands.len();
            let place = place_of(joint);
            let up = up_of(place)
                .and_then(|up| stands.get(up))
                .copied()
                .unwrap_or(root);
            let live = (hdr.data_ptr + qts_remap_offset(m, joint)) as *const i16;
            let live = usize::try_from(unsafe { live.read_unaligned() })
                .ok()
                .filter(|&j| j < m);
            let preserve = spec.keep_worn && list > 0;
            // Always advance `known` once per joint in order, even when preserving worn slots.
            let this = known(list, in_list).filter(|_| !preserve);
            let (mut stands_at, mut local) = match (live, this) {
                (Some(_), Some(q)) => (q, seen_from_parent(&up, &q)),
                (Some(live_idx), None) => {
                    let mut own = if spec.composing {
                        let at = (hdr.data_ptr + qts_bank1_offset(live_idx)) as *const BoneQts;
                        unsafe { at.read_unaligned() }
                    } else {
                        joints.rest(list, in_list)
                    };
                    if let Some([x, y, z, _]) = get(place[0]) {
                        own.trans = [x, y, z];
                    }
                    if let Some(quat) = get(place[1]) {
                        own.quat = quat;
                    }
                    if let Some([x, y, z, _]) = get(place[2]) {
                        own.scale = [x, y, z];
                    }
                    // Never write back into `values` for unknown or preserved worn joints.
                    (below_parent(&up, &own), None)
                }
                (None, _) => {
                    let rest = joints.rest(list, in_list);
                    (
                        below_parent(&up, &rest),
                        (!preserve).then_some(rest),
                    )
                }
            };
            // Who adds the frame up takes the rest pose where a joint has no place in it. What hangs
            // on that joint is seen from where it will stand.
            if let Some(own) = local.as_mut().filter(|_| !spec.composing) {
                let absent = [0, 1, 2].map(|kind| slot(place[kind]).is_none());
                if absent.contains(&true) {
                    let rest = joints.rest(list, in_list);
                    if absent[0] {
                        own.trans = rest.trans;
                    }
                    if absent[1] {
                        own.quat = rest.quat;
                    }
                    if absent[2] {
                        own.scale = rest.scale;
                    }
                    stands_at = below_parent(&up, own);
                    if let Some(q) = this {
                        let d: f32 = (0..3).map(|k| (stands_at.trans[k] - q.trans[k]).powi(2)).sum();
                        off = off.max(d);
                    }
                }
            }
            stands.push(stands_at);
            let Some(local) =
                local.filter(|l| l.trans.iter().chain(&l.scale).all(|v| v.is_finite()))
            else {
                continue;
            };
            let [x, y, z] = local.trans;
            let [sx, sy, sz] = local.scale;
            written += put(place[0], [x, y, z, 0.0], 3)
                + put(place[1], local.quat, 4)
                + put(place[2], [sx, sy, sz, 1.0], 3);
            if let Some(live) = live.filter(|_| spec.composing && this.is_some()) {
                let at = (hdr.data_ptr + qts_bank1_offset(live)) as *mut BoneQts;
                let mut own = unsafe { at.read_unaligned() };
                if slot(place[0]).is_none() {
                    own.trans = local.trans;
                }
                if slot(place[1]).is_none() {
                    own.quat = local.quat;
                }
                if slot(place[2]).is_none() {
                    own.scale = local.scale;
                }
                unsafe { at.write_unaligned(own) };
            }
        }
        written
    });
    if spec.must_hold && off > HOLDS_WITHIN_M * HOLDS_WITHIN_M {
        if NOT_HELD_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::info!(
                joints = n,
                live = m,
                off_mm = f64::from(off.sqrt() * 1000.0),
                "scene-pose: the title's frame has no place for a part of this pose; written by us"
            );
        }
        return None;
    }
    if spec.identity_root && LOOSE_ID_ROOT_ALL.fetch_add(1, Ordering::Relaxed) == 0 {
        let root_mm = (0..3)
            .map(|k| skel_root.trans[k].powi(2))
            .sum::<f32>()
            .sqrt()
            * 1000.0;
        let root_deg = quat_angle_deg(skel_root.quat, IDENTITY_QTS.quat);
        tracing::info!(
            written,
            root_mm = f64::from(root_mm),
            root_deg = f64::from(root_deg),
            "scene-pose: loose piece frame fed with identity root for 0x4de9070 (0x48b0590)"
        );
    }
    Some(written)
}

/// The skeleton of `parts` as the detour below finds it; only for the dump.
fn pieces_of_parts(parts: usize) -> usize {
    if !natives::plausible_ptr(parts) || !super::is_world_ready() {
        return 0;
    }
    // SAFETY: the title calls the same with the same at `0x2bb43d8`; live parts, handed over now.
    unsafe {
        let creature_of: unsafe extern "system" fn(usize) -> usize =
            std::mem::transmute(CREATURE_OF_PARTS.load(Ordering::Acquire));
        natives::creature_pieces_skeleton_ptr(creature_of(parts))
    }
}

/// `XIAOHU_EDITOR_POSE_BY_TITLE` (on; `0` = we write the skeleton): the title puts recorded people together itself. The frame of
/// its motion tree gets the recorded joints before each step that reads it, and its composer,
/// cloth, hair and all else run as for a living person. We write the skeleton only where no tree
/// has run for that person since the pose before last (`pose_the_pieces`), and when its detail
/// level is made anew (`0x4da4db0`).
static BY_TITLE: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var("XIAOHU_EDITOR_POSE_BY_TITLE").as_deref() != Ok("0"));
/// Counts the poses handed out (`PoseRcu::publish`).
static PUBLISHED: AtomicU64 = AtomicU64::new(1);

/// Runs `f` with the skeleton and the recorded joints of the person `skel` belongs to, if it is one
/// of ours with its joints in one list.
///
/// # Safety
/// `skel` is a live skeleton the title is working on.
unsafe fn with_recorded<R>(
    rcu: &PoseRcu,
    skel: usize,
    f: impl FnOnce(&SkeletonHeader, &[BoneQts], &OverrideSlot) -> Option<R>,
) -> Option<R> {
    if skel == 0 || rcu.override_active_count() == 0 {
        return None;
    }
    let guard = rcu.acquire_read();
    let entry = guard.data().table.lookup(skel)?;
    if entry.kind != WATCH_OVERRIDE {
        return None;
    }
    let ov = guard.data().overrides.get(entry.slot_idx as usize)?;
    let recorded = &ov.qts[..ov.qts_len as usize];
    let hdr = unsafe { read_skeleton_header(skel) }?;
    let entries = qts_entry_count(hdr.mapped_m as usize)?;
    let one_list = ov.pose_flags & PUPPET_POSE_BONES_DUAL_BANK == 0
        && (ov.pose_flags & PUPPET_POSE_BONES_ACCUM_ONLY != 0 || recorded.len() != entries);
    if recorded.is_empty() || !one_list {
        return None;
    }
    f(&hdr, recorded, ov)
}

const WORKED_BY_LOOSE: u8 = 1;
const WORKED_BY_SWING: u8 = 2;
/// `XIAOHU_EDITOR_POSE_KEEP_WORKED=1` (off, to compare): with `XIAOHU_EDITOR_POSE_BY_TITLE=1` the
/// joints of clothes stay as the title's simulation of now leaves them. The recording holds them
/// too, worked out when it was made; taking those, a film shows the same clothes every time, also
/// after a jump, in a pause and picture by picture.
static KEEP_WORKED: std::sync::LazyLock<AtomicBool> = std::sync::LazyLock::new(|| {
    AtomicBool::new(std::env::var("XIAOHU_EDITOR_POSE_KEEP_WORKED").as_deref() == Ok("1"))
});
static BY_TITLE_WORN_KEPT_ALL: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TitleFeed {
    Loose,
    Swing,
    SwingSolver,
    DirectFrame,
    Composer { bank_1: bool },
}

/// Stamps `values` (`[job + 0x28]`) on `skel`'s pairing after `0x48b0590` (non-cloth-mesh path) or
/// `0x48b1350` wrote simulated worn joints, so downstream consumers on the same tree pass preserve
/// `list > 0` instead of overwriting them back to static recorded joints.
///
/// # Safety
/// `skel` is a live skeleton just worked on by `0x48b0590` or `0x48b1350`.
unsafe fn mark_title_worked_worn(rcu: &PoseRcu, skel: usize, values: usize, by: u8) {
    if skel == 0 || values == 0 {
        return;
    }
    let _ = unsafe {
        with_recorded(rcu, skel, |_, _, ov| {
            if let Some(p) = rcu.override_pairing(ov.pairing_slot as usize) {
                p.mark_worked_worn(values, by);
            }
            Some(())
        })
    };
}

/// With `XIAOHU_EDITOR_POSE_BY_TITLE=1`: writes the recorded joints of the person into the title's
/// frame. Returns `(values_written, worked_mask)` where `worked_mask != 0` means simulated worn
/// joints (`list > 0`) from an earlier loose/swing step on the same `values` buffer were kept
/// untouched; `None`: this is not for the title to do (switched off, nobody of ours, a recording
/// or a frame that does not fit).
///
/// # Safety
/// The tables are those of a frame of `skel`, and nobody else uses them now; `frame`: see
/// `places_fit`.
unsafe fn give_the_title_inner(
    rcu: &PoseRcu,
    skel: usize,
    frame: usize,
    values: usize,
    places: usize,
    stage: TitleFeed,
    by_title: bool,
) -> Option<(usize, u8)> {
    if !by_title {
        return None;
    }
    unsafe {
        with_recorded(rcu, skel, |hdr, recorded, ov| {
            if !places_fit(places, hdr, frame, "step of the title") {
                return None;
            }
            let worked_mask = rcu
                .override_pairing(ov.pairing_slot as usize)
                .map_or(0, |p| p.worked_worn_mask(values));
            let keep_worn = worked_mask != 0
                && KEEP_WORKED.load(Ordering::Relaxed)
                && !matches!(stage, TitleFeed::SwingSolver | TitleFeed::DirectFrame);
            let spec = FrameFeedSpec {
                composing: matches!(stage, TitleFeed::Composer { bank_1: true }),
                identity_root: matches!(stage, TitleFeed::Loose),
                keep_worn,
                must_hold: matches!(
                    stage,
                    TitleFeed::Composer { bank_1: false } | TitleFeed::DirectFrame
                ),
            };
            let fed = feed_frame_recorded(values, places, hdr, recorded, spec)?;
            if matches!(stage, TitleFeed::Composer { .. })
                && keep_worn
                && BY_TITLE_WORN_KEPT_ALL.fetch_add(1, Ordering::Relaxed) == 0
            {
                tracing::info!(
                    person = ov.puppet_id,
                    fed_body = fed,
                    from_loose = worked_mask & WORKED_BY_LOOSE != 0,
                    from_swing = worked_mask & WORKED_BY_SWING != 0,
                    "scene-pose: composer kept simulated worn joints from loose/swing (XIAOHU_EDITOR_POSE_BY_TITLE)"
                );
            }
            Some((fed, if keep_worn { worked_mask } else { 0 }))
        })
    }
}

/// Joints of clothes the recording lacks keep what the title gives them. Joints the skeleton's
/// detail level lacks stand at rest, as the composer takes them (`[C]` `0x4da5ae0`).
///
/// `spec.composing`: this frame goes to the composer `0x48ab040` now. Where it has no place for a
/// joint's move, turn or size, that one takes Bank 1 as it is (`[C]` `0x4e35140`), so that part is
/// put there. All others (`0x4da5740`, the loose pieces) take the rest pose.
///
/// # Safety
/// As `give_the_title_inner`.
unsafe fn feed_frame_recorded(
    values: usize,
    places: usize,
    hdr: &SkeletonHeader,
    recorded: &[BoneQts],
    spec: FrameFeedSpec,
) -> Option<usize> {
    let joints = unsafe { LiveJoints::of(hdr) }?;
    let (level, same_lists) = recorded_level(&joints, recorded, usize::from(hdr.lod_level))?;
    let mut entry = 0usize;
    let known = |list: usize, in_list: usize| {
        let this = joints.in_level(list, in_list, level).then_some(entry);
        entry += usize::from(this.is_some());
        this.filter(|_| same_lists || list == 0)
            .and_then(|e| recorded.get(e))
            .map(sanitize_bone_qts)
    };
    unsafe { feed_frame_joints(values, places, hdr, &joints, spec, known) }
}

/// The title has put the person together: notes it, clears the per-pass worn-joint stamp so the
/// next frame starts fresh even on a reused buffer, and says now and then how far its joints are
/// from the recorded ones.
///
/// # Safety
/// The composer has just come back from `skel`.
unsafe fn composed_by_title(rcu: &PoseRcu, skel: usize, values: usize, kept_worn: bool) {
    static ALL: AtomicU64 = AtomicU64::new(0);
    OVERRIDE_HITS_1S.fetch_add(1, Ordering::Relaxed);
    OVERRIDE_HITS_ALL.fetch_add(1, Ordering::Relaxed);
    let round = ALL.fetch_add(1, Ordering::Relaxed);
    let tell = round < 8 || (round < 12_000 && round % 601 == 0);
    unsafe {
        with_recorded(rcu, skel, |hdr, recorded, ov| {
            if let Some(p) = rcu.override_pairing(ov.pairing_slot as usize) {
                p.composed_skel.store(skel, Ordering::Release);
                p.composed_at
                    .store(PUBLISHED.load(Ordering::Acquire), Ordering::Release);
                p.clear_worked_worn(values);
            }
            if !tell {
                return None::<()>;
            }
            let off = composed_off(hdr, recorded)?;
            tracing::info!(
                round,
                person = ov.puppet_id,
                recorded = recorded.len(),
                live = hdr.mapped_m,
                level = hdr.lod_level,
                kept_worn,
                looked_at = off.looked_at,
                over_1_mm = off.over_1_mm,
                worst_mm = f64::from(off.worst_mm),
                worst_joint = off.worst_joint,
                worst_turn_deg = f64::from(off.worst_turn_deg),
                body_over_1_mm = off.body_over_1_mm,
                body_worst_mm = f64::from(off.body_worst_mm),
                "scene-pose: the title put a recorded person together, this far from the recording (XIAOHU_EDITOR_POSE_BY_TITLE)"
            );
            None
        })
    };
}

#[derive(Debug, Default)]
struct ComposedOff {
    looked_at: usize,
    over_1_mm: usize,
    worst_mm: f32,
    worst_joint: usize,
    worst_turn_deg: f32,
    body_over_1_mm: usize,
    body_worst_mm: f32,
}

/// How far the joints in Bank 2 are from the recorded ones.
///
/// # Safety
/// `hdr` was just read from a live skeleton.
unsafe fn composed_off(hdr: &SkeletonHeader, recorded: &[BoneQts]) -> Option<ComposedOff> {
    let joints = unsafe { LiveJoints::of(hdr) }?;
    let m = hdr.mapped_m as usize;
    let (level, same_lists) = recorded_level(&joints, recorded, usize::from(hdr.lod_level))?;
    let mut off = ComposedOff::default();
    let (mut joint, mut entry) = (0usize, 0usize);
    for list in 0..joints.lists() {
        for in_list in 0..joints.joints(list) {
            let live = (hdr.data_ptr + qts_remap_offset(m, joint)) as *const i16;
            let live = usize::try_from(unsafe { live.read_unaligned() }).ok();
            let this = joints.in_level(list, in_list, level).then_some(entry);
            entry += usize::from(this.is_some());
            joint += 1;
            let (Some(live), Some(q)) = (
                live.filter(|&j| j < m),
                this.filter(|_| same_lists || list == 0)
                    .and_then(|e| recorded.get(e)),
            ) else {
                continue;
            };
            let at = (hdr.data_ptr + qts_bank2_offset(m, live)) as *const BoneQts;
            let is = unsafe { at.read_unaligned() };
            let mm = (0..3)
                .map(|k| (is.trans[k] - q.trans[k]).powi(2))
                .sum::<f32>()
                .sqrt()
                * 1000.0;
            let mm = if mm.is_finite() { mm } else { f32::MAX };
            off.looked_at += 1;
            off.over_1_mm += usize::from(mm > 1.0);
            if mm > off.worst_mm {
                (off.worst_mm, off.worst_joint) = (mm, joint - 1);
            }
            if list == 0 {
                off.body_over_1_mm += usize::from(mm > 1.0);
                off.body_worst_mm = off.body_worst_mm.max(mm);
            }
            off.worst_turn_deg = off.worst_turn_deg.max(quat_angle_deg(is.quat, q.quat));
        }
    }
    Some(off)
}

/// Whether the title has put this person together from the pose of now or the one before.
fn title_is_at_it(rcu: &PoseRcu, skel: usize) -> bool {
    if !*BY_TITLE {
        return false;
    }
    // SAFETY: the title is about to read this skeleton.
    unsafe {
        with_recorded(rcu, skel, |_, _, ov| {
            let person = rcu.override_pairing(ov.pairing_slot as usize)?;
            let at = person.composed_at.load(Ordering::Acquire);
            Some(at != 0
                && person.composed_skel.load(Ordering::Acquire) == skel
                && PUBLISHED.load(Ordering::Acquire).wrapping_sub(at) <= 1)
        })
    }
    .unwrap_or(false)
}

unsafe extern "system" fn cloth_sim_detour(parts: usize, seconds: f32, third: usize) -> usize {
    let orig: unsafe extern "system" fn(usize, f32, usize) -> usize =
        unsafe { std::mem::transmute(CLOTH_SIM_ORIG.load(Ordering::Acquire)) };
    let mut puppet = 0;
    if let Some(rcu) = POSE_RCU.get()
        && rcu.override_active_count() != 0
        && super::is_world_ready()
        && natives::plausible_ptr(parts)
    {
        let creature_of: unsafe extern "system" fn(usize) -> usize =
            unsafe { std::mem::transmute(CREATURE_OF_PARTS.load(Ordering::Acquire)) };
        let creature = unsafe { creature_of(parts) };
        let skel = unsafe { natives::creature_pieces_skeleton_ptr(creature) };
        puppet = puppet_of(rcu, skel);
        if clothes_arm() & CLOTHES_PRESIM != 0
            && !title_is_at_it(rcu, skel)
            && unsafe { pose_the_pieces(rcu, skel) }
            && CLOTH_SIM_ALL.fetch_add(1, Ordering::Relaxed) == 0
        {
            tracing::info!("scene-pose: cloth and hair are simulated on the recorded pose (0x4eecdc0)");
        }
    }
    let mut seconds = seconds;
    if let Some(own) = super::hair_time::seconds(puppet, parts) {
        seconds = own;
        if natives::plausible_ptr(parts) {
            // SAFETY: the parts the title hands over to simulate; this job alone works on them.
            unsafe {
                if natives::read_u8(parts + PARTS_HAVE_STEP) != 0 {
                    ((parts + PARTS_STEP) as *mut f32).write_volatile(own);
                }
            }
        }
        said_hair_time(puppet, own, "parts");
    }
    if !pose_dump::on() {
        return unsafe { orig(parts, seconds, third) };
    }
    let skel = pieces_of_parts(parts);
    pose_dump::cloth(parts, skel, seconds, "cloth.in");
    let done = unsafe { orig(parts, seconds, third) };
    pose_dump::cloth(parts, skel, seconds, "cloth.out");
    done
}

unsafe extern "system" fn pieces_matrices_detour(
    skel: usize,
    out: usize,
    count: u32,
    joints: usize,
) -> usize {
    let orig: unsafe extern "system" fn(usize, usize, u32, usize) -> usize =
        unsafe { std::mem::transmute(PIECES_ORIG.load(Ordering::Acquire)) };
    if let Some(rcu) = POSE_RCU.get()
        && clothes_arm() & CLOTHES_DRAWN != 0
        && rcu.override_active_count() != 0
        && super::is_world_ready()
        && !title_is_at_it(rcu, skel)
    {
        pose_dump::skeleton(skel, "pieces.door");
        unsafe { pose_the_pieces(rcu, skel) };
    }
    let done = unsafe { orig(skel, out, count, joints) };
    pose_dump::matrices(skel, out, count as usize, joints, "pieces.out");
    done
}

/// Ours, among the flags of a pose: it is that of a vehicle. Its doors, wheels and lights are played
/// themselves, so what the title does to single joints of it (`0x4da4e20`) is right.
pub const POSE_OF_A_VEHICLE: u32 = 1 << 15;
/// Set once, at the start, by who plays them.
pub static VEHICLES_POSE_THEMSELVES: AtomicBool = AtomicBool::new(false);

thread_local! {
    static JOINTS_OF_THE_TITLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// While `f` runs, what the title does on this thread to single joints counts, also in a skeleton
/// that holds a recorded pose (`wheel_play`).
pub fn with_joints_of_the_title(f: impl FnOnce()) {
    JOINTS_OF_THE_TITLE.with(|j| j.set(true));
    f();
    JOINTS_OF_THE_TITLE.with(|j| j.set(false));
}

unsafe extern "system" fn partial_bone_detour(skel: usize, bone_idx: u32) {
    let orig: unsafe extern "system" fn(usize, u32) =
        unsafe { std::mem::transmute(PARTIAL_ORIG.load(Ordering::Acquire)) };
    if !super::is_world_ready() {
        unsafe { orig(skel, bone_idx) };
        return;
    }
    let Some(rcu) = POSE_RCU.get() else {
        unsafe { orig(skel, bone_idx) };
        return;
    };
    if JOINTS_OF_THE_TITLE.with(std::cell::Cell::get) {
        unsafe { orig(skel, bone_idx) };
        return;
    }
    unsafe {
        handle_partial_bone(rcu, skel, bone_idx, |s, b| orig(s, b));
    }
}

/// Installs the `0x4da4db0` (`crSkeleton::Update`), `0x48ab040` / `0x48ab3f0`
/// (motion-tree composer workers), and `0x4da4e20` partial-bone guard detours
/// before title threads start.
/// Only called when `XIAOHU_MOD_HOST_API=1`, `XIAOHU_EDITOR_SCENE=1`, and
/// `XIAOHU_EDITOR_SCENE_POSE=1`.
///
/// # Safety
/// `base` is the mapped verified retail 1.0.2.1 title image and no title thread is running yet.
pub unsafe fn install(base: usize, size: usize) -> bool {
    if size <= POSE_PARTIAL_BONE_RVA + POSE_PARTIAL_BONE_PROLOGUE.len() {
        tracing::warn!("scene-pose: image too small for pose detours");
        return false;
    }
    let _ = POSE_RCU.get_or_init(PoseRcu::new);

    let main_ok = match unsafe {
        xiaohu_loader::detour(
            base + POSE_FINALIZER_RVA,
            &POSE_FINALIZER_PROLOGUE,
            &[],
            pose_finalizer_detour as *const () as usize,
            &POSE_ORIG,
        )
    } {
        Ok(()) => {
            POSE_HOOK_INSTALLED.store(true, Ordering::Release);
            true
        }
        Err(err) => {
            tracing::warn!("scene-pose: 0x4da4db0 detour unavailable: {err}");
            false
        }
    };

    if !main_ok {
        return false;
    }

    let composer_fast_ok = match unsafe {
        xiaohu_loader::detour(
            base + POSE_COMPOSER_FAST_RVA,
            &POSE_COMPOSER_FAST_PROLOGUE,
            &[],
            pose_composer_fast_detour as *const () as usize,
            &POSE_COMPOSER_FAST_ORIG,
        )
    } {
        Ok(()) => {
            POSE_COMPOSER_FAST_INSTALLED.store(true, Ordering::Release);
            true
        }
        Err(err) => {
            tracing::warn!("scene-pose: 0x48ab040 composer-fast detour unavailable: {err}");
            false
        }
    };

    let composer_gen_ok = match unsafe {
        xiaohu_loader::detour(
            base + POSE_COMPOSER_GEN_RVA,
            &POSE_COMPOSER_GEN_PROLOGUE,
            &[],
            pose_composer_gen_detour as *const () as usize,
            &POSE_COMPOSER_GEN_ORIG,
        )
    } {
        Ok(()) => {
            POSE_COMPOSER_GEN_INSTALLED.store(true, Ordering::Release);
            true
        }
        Err(err) => {
            tracing::warn!("scene-pose: 0x48ab3f0 composer-gen detour unavailable: {err}");
            false
        }
    };

    let partial_ok = match unsafe {
        xiaohu_loader::detour(
            base + POSE_PARTIAL_BONE_RVA,
            &POSE_PARTIAL_BONE_PROLOGUE,
            &[],
            partial_bone_detour as *const () as usize,
            &PARTIAL_ORIG,
        )
    } {
        Ok(()) => {
            PARTIAL_HOOK_INSTALLED.store(true, Ordering::Release);
            true
        }
        Err(err) => {
            tracing::warn!("scene-pose: 0x4da4e20 partial-bone guard unavailable: {err}");
            false
        }
    };

    // Both ways are chosen scene by scene (`clothes_arm`), so both are always in place.
    let pieces_presim_ok =
        size > POSE_FROM_FRAME_RVA + POSE_FROM_FRAME_PROLOGUE.len()
            && match unsafe {
                xiaohu_loader::detour(
                    base + POSE_FROM_FRAME_RVA,
                    &POSE_FROM_FRAME_PROLOGUE,
                    &[],
                    pose_from_frame_detour as *const () as usize,
                    &POSE_FROM_FRAME_ORIG,
                )
            } {
                Ok(()) => true,
                Err(err) => {
                    tracing::warn!("scene-pose: 0x4da5740 pre-sim pieces detour unavailable: {err}");
                    false
                }
            };

    CREATURE_OF_PARTS.store(base + FN_CREATURE_OF_PARTS, Ordering::Release);
    let cloth_sim_ok = size > CLOTH_SIM_RVA + CLOTH_SIM_PROLOGUE.len()
        && unsafe { ((base + FN_CREATURE_OF_PARTS) as *const [u8; 3]).read_unaligned() }
            == CREATURE_OF_PARTS_CODE
        && match unsafe {
            xiaohu_loader::detour(
                base + CLOTH_SIM_RVA,
                &CLOTH_SIM_PROLOGUE,
                &[],
                cloth_sim_detour as *const () as usize,
                &CLOTH_SIM_ORIG,
            )
        } {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!("scene-pose: 0x4eecdc0 cloth simulation detour unavailable: {err}");
                false
            }
        };

    let swing_ok = size > SWING_JOB_RVA + SWING_JOB_PROLOGUE.len()
        && match unsafe {
            xiaohu_loader::detour(
                base + SWING_JOB_RVA,
                &SWING_JOB_PROLOGUE,
                &[],
                swing_job_detour as *const () as usize,
                &SWING_ORIG,
            )
        } {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!("scene-pose: 0x48b1350 detour unavailable: {err}");
                false
            }
        };

    let swing_solver_ok = size > SWING_SOLVER_RVA + SWING_SOLVER_PROLOGUE.len()
        && match unsafe {
            xiaohu_loader::detour(
                base + SWING_SOLVER_RVA,
                &SWING_SOLVER_PROLOGUE,
                &[],
                swing_solver_detour as *const () as usize,
                &SWING_SOLVER_ORIG,
            )
        } {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!("scene-pose: 0x6e9390 detour unavailable: {err}");
                false
            }
        };

    let tree_layout_init_ok = size > FN_TREE_LAYOUT_INIT + TREE_LAYOUT_INIT_CODE.len()
        && unsafe { ((base + FN_TREE_LAYOUT_INIT) as *const [u8; 16]).read_unaligned() }
            == TREE_LAYOUT_INIT_CODE;
    if tree_layout_init_ok {
        TREE_LAYOUT_INIT.store(base + FN_TREE_LAYOUT_INIT, Ordering::Release);
    }

    let loose_alt_frame_ok = size > ALT_FRAME_COMP_TYPE_RVA
        && size > LOOSE_ALT_FRAME_INSN_RVA + LOOSE_ALT_FRAME_INSN_CODE.len()
        && unsafe { ((base + LOOSE_ALT_FRAME_INSN_RVA) as *const [u8; 7]).read_unaligned() }
            == LOOSE_ALT_FRAME_INSN_CODE;
    if loose_alt_frame_ok {
        ALT_FRAME_COMP_TYPE_PTR.store(base + ALT_FRAME_COMP_TYPE_RVA, Ordering::Release);
    }

    let loose_ok = size > LOOSE_JOB_RVA + LOOSE_JOB_PROLOGUE.len()
        && match unsafe {
            xiaohu_loader::detour(
                base + LOOSE_JOB_RVA,
                &LOOSE_JOB_PROLOGUE,
                &[],
                loose_job_detour as *const () as usize,
                &LOOSE_ORIG,
            )
        } {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!("scene-pose: 0x48b0590 detour unavailable: {err}");
                false
            }
        };

    let pieces_ok = size > PIECES_MATRICES_RVA + PIECES_MATRICES_PROLOGUE.len()
        && match unsafe {
            xiaohu_loader::detour(
                base + PIECES_MATRICES_RVA,
                &PIECES_MATRICES_PROLOGUE,
                &[],
                pieces_matrices_detour as *const () as usize,
                &PIECES_ORIG,
            )
        } {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!("scene-pose: 0x534dba0 pieces detour unavailable: {err}");
                false
            }
        };

    if pose_dump::install(base) {
        unsafe { pose_dump::install_hooks(base, size) };
    }

    tracing::info!(
        pieces_presim_ok,
        cloth_sim_ok,
        loose_ok,
        tree_layout_init_ok,
        loose_alt_frame_ok,
        pieces_ok,
        swing_ok,
        swing_solver_ok,
        finalizer_rva = format_args!("{POSE_FINALIZER_RVA:#x}"),
        composer_fast_rva = format_args!("{POSE_COMPOSER_FAST_RVA:#x}"),
        composer_fast_ok,
        composer_gen_rva = format_args!("{POSE_COMPOSER_GEN_RVA:#x}"),
        composer_gen_ok,
        partial_rva = format_args!("{POSE_PARTIAL_BONE_RVA:#x}"),
        partial_ok,
        max_capture_entities = MAX_CAPTURE_ENTITIES,
        max_override_puppets = MAX_OVERRIDE_PUPPETS,
        max_bones_per_bank = MAX_BONES_PER_BANK,
        max_capture_qts_per_entity = MAX_CAPTURE_QTS_PER_ENTITY,
        max_qts_per_entity = MAX_QTS_PER_ENTITY,
        "scene-pose: installed Stage B3 lock-free RCU pose detours"
    );
    true
}

pub fn is_installed() -> bool {
    POSE_HOOK_INSTALLED.load(Ordering::Acquire)
}

pub fn rcu() -> Option<&'static PoseRcu> {
    POSE_RCU.get().map(|b| b.as_ref())
}

pub fn note_main_thread_and_targets(player_skel: usize, probe_puppet_skel: usize) {
    MAIN_TID.store(current_tid(), Ordering::Relaxed);
    TRACKED_PLAYER_SKEL.store(player_skel, Ordering::Relaxed);
    TRACKED_PROBE_PUPPET_SKEL.store(probe_puppet_skel, Ordering::Relaxed);
}

pub fn publish(captures: &[CaptureTarget], overrides: &[OverrideTarget<'_>]) -> bool {
    let Some(rcu) = rcu() else {
        return false;
    };
    rcu.publish(captures, overrides)
}

pub fn read_captured_pose(
    stable_id: u64,
    out_qts: &mut Vec<BoneQts>,
    max_append: usize,
) -> Option<(usize, u64, u32, u32)> {
    rcu()?.read_captured_pose(stable_id, out_qts, max_append)
}

pub fn clear_overrides() {
    if let Some(rcu) = rcu() {
        rcu.clear_overrides_and_sync();
    }
}

/// These people are about to be deleted; the others of the scene go on.
pub fn drop_overrides(gone: impl Fn(u64) -> bool) {
    if let Some(rcu) = rcu() {
        rcu.drop_overrides_and_sync(gone);
    }
}

pub fn clear_all() {
    if let Some(rcu) = rcu() {
        let (cap, ov) = rcu.active_counts();
        if cap != 0 || ov != 0 {
            rcu.clear_all_and_sync();
        }
    }
}

pub fn on_detach() {
    TRACKED_PLAYER_SKEL.store(0, Ordering::Relaxed);
    TRACKED_PROBE_PUPPET_SKEL.store(0, Ordering::Relaxed);
    if let Some(rcu) = rcu() {
        rcu.clear_all_and_sync();
    }
}

// ---------------------------------------------------------------------------
// Probe telemetry & 1-bone upper-arm +45 deg twist test (`XIAOHU_EDITOR_SCENE_PROBE`)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct PoseTelemetry1s {
    pub calls_total_1s: u64,
    pub calls_db0_1s: u64,
    pub calls_fast_1s: u64,
    pub calls_gen_1s: u64,
    pub calls_worker_1s: u64,
    pub calls_player_1s: u64,
    pub calls_puppet_1s: u64,
    pub capture_hits_1s: u64,
    pub capture_bytes_1s: u64,
    pub capture_skipped_cap: u64,
    pub override_hits_1s: u64,
    pub partial_suppressed_1s: u64,
    pub capture_watched: usize,
    pub capture_ready: usize,
    pub override_watched: usize,
    pub entity_hits: Vec<EntityHitStat>,
}

pub fn take_telemetry_1s() -> PoseTelemetry1s {
    let (capture_watched, override_watched, capture_ready, entity_hits) = match rcu() {
        Some(r) => {
            let (c, o) = r.active_counts();
            (c, o, r.ready_capture_rings_count(), r.take_entity_hit_stats())
        }
        None => (0, 0, 0, Vec::new()),
    };
    PoseTelemetry1s {
        calls_total_1s: CALLS_TOTAL_1S.swap(0, Ordering::Relaxed),
        calls_db0_1s: CALLS_DB0_1S.swap(0, Ordering::Relaxed),
        calls_fast_1s: CALLS_FAST_1S.swap(0, Ordering::Relaxed),
        calls_gen_1s: CALLS_GEN_1S.swap(0, Ordering::Relaxed),
        calls_worker_1s: CALLS_WORKER_1S.swap(0, Ordering::Relaxed),
        calls_player_1s: CALLS_PLAYER_1S.swap(0, Ordering::Relaxed),
        calls_puppet_1s: CALLS_PUPPET_1S.swap(0, Ordering::Relaxed),
        capture_hits_1s: CAPTURE_HITS_1S.swap(0, Ordering::Relaxed),
        capture_bytes_1s: CAPTURE_BYTES_1S.swap(0, Ordering::Relaxed),
        capture_skipped_cap: CAPTURE_SKIPPED_CAP.load(Ordering::Relaxed),
        override_hits_1s: OVERRIDE_HITS_1S.swap(0, Ordering::Relaxed),
        partial_suppressed_1s: PARTIAL_SUPPRESSED_1S.swap(0, Ordering::Relaxed),
        capture_watched,
        capture_ready,
        override_watched,
        entity_hits,
    }
}

pub fn telemetry_totals() -> (u64, u64, u64, u64, u64, u64, u64) {
    (
        CALLS_TOTAL_ALL.load(Ordering::Relaxed),
        CALLS_PLAYER_ALL.load(Ordering::Relaxed),
        CALLS_PUPPET_ALL.load(Ordering::Relaxed),
        CAPTURE_HITS_ALL.load(Ordering::Relaxed),
        CAPTURE_BYTES_ALL.load(Ordering::Relaxed),
        OVERRIDE_HITS_ALL.load(Ordering::Relaxed),
        PARTIAL_SUPPRESSED_ALL.load(Ordering::Relaxed),
    )
}

pub fn telemetry_hook_totals() -> (u64, u64, u64, u64) {
    (
        CALLS_DB0_ALL.load(Ordering::Relaxed),
        CALLS_FAST_ALL.load(Ordering::Relaxed),
        CALLS_GEN_ALL.load(Ordering::Relaxed),
        CAPTURE_SKIPPED_CAP.load(Ordering::Relaxed),
    )
}

/// Formats per-entity hit stats concisely for 1s probe logging.
pub fn format_entity_hit_stats(stats: &[EntityHitStat]) -> String {
    if stats.is_empty() {
        return String::from("none");
    }
    let mut out = String::new();
    let mut ped_num = 0usize;
    for (i, s) in stats.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let label = if s.is_player {
            String::from("player")
        } else {
            ped_num += 1;
            format!("ped{ped_num}")
        };
        let _ = std::fmt::Write::write_fmt(
            &mut out,
            format_args!(
                "{label}:{}/s(tot={},M={},lod={})",
                s.hits_1s, s.hits_total, s.mapped_m, s.lod_level
            ),
        );
    }
    out
}

/// Self-contained 1-bone upper-arm +45° twist probe executed on cycle 1 when
/// both `XIAOHU_EDITOR_SCENE_POSE=1` and `XIAOHU_EDITOR_SCENE_PROBE=1` are set.
pub struct ProbeTwistTest {
    pub active: bool,
    pub done: bool,
    pub verified: bool,
    pub hold_frames: u32,
    pub target_bone_idx: usize,
    pub target_mapped_slot: usize,
    pub target_bone_name: String,
    pub descendants_rotated: usize,
    pub expected_bank2_quat: [f32; 4],
    pub base_bank2_quat: [f32; 4],
    pub twist_angle_deg: f32,
    pub readback_err_deg: f32,
    pub last_prep_err: Option<&'static str>,
    pub twisted_qts: Vec<BoneQts>,
}

impl ProbeTwistTest {
    pub const HOLD_TARGET_FRAMES: u32 = 180; // ~6 s at 30 fps for live screenshot capture
    pub const VERIFY_AT_FRAME: u32 = 12;

    pub fn new() -> Self {
        Self {
            active: false,
            done: false,
            verified: false,
            hold_frames: 0,
            target_bone_idx: 0,
            target_mapped_slot: 0,
            target_bone_name: String::new(),
            descendants_rotated: 0,
            expected_bank2_quat: [0.0, 0.0, 0.0, 1.0],
            base_bank2_quat: [0.0, 0.0, 0.0, 1.0],
            twist_angle_deg: 0.0,
            readback_err_deg: -1.0,
            last_prep_err: None,
            twisted_qts: Vec::new(),
        }
    }

    /// Attempts to snapshot the puppet's live `crSkeleton` QTS buffer, locate its
    /// upper-arm bone, apply a +45° rigid subtree twist, and store the resulting
    /// dual-bank QTS buffer ready to submit via `scene_apply_frame`.
    pub unsafe fn prepare_from_live_puppet(
        &mut self,
        image_base: usize,
        puppet_id: u64,
        puppet_ent: usize,
    ) -> bool {
        let Some(hdr) = (unsafe { resolve_entity_skeleton(image_base, puppet_ent) }) else {
            self.last_prep_err = Some("no_skeleton");
            return false;
        };
        let m = hdr.mapped_m as usize;
        let n = hdr.total_n as usize;
        let Some(entries) = qts_entry_count(m) else {
            self.last_prep_err = Some("mapped_m_exceeds_cap");
            return false;
        };
        let byte_len = entries * QTS_STRIDE_BYTES;
        let mut qts = vec![BoneQts::default(); entries];
        unsafe {
            std::ptr::copy_nonoverlapping(
                hdr.data_ptr as *const u8,
                qts.as_mut_ptr() as *mut u8,
                byte_len,
            );
        }
        // Validate & sanitize Bank 2 (required for skinning) and Bank 1 + Root independently
        // so isolated helper/dummy bones in an 817-bone skeleton never reject the pose.
        if !sanitize_qts_slice(&mut qts[m + 1..2 * m + 1]) || !sanitize_qts_slice(&mut qts[..m]) {
            self.last_prep_err = Some("invalid_qts_buffer");
            return false;
        }
        qts[m] = sanitize_bone_qts(&qts[m]);

        let remap = unsafe {
            std::slice::from_raw_parts((hdr.data_ptr + qts_remap_offset(m, 0)) as *const i16, n)
        };
        let parent = unsafe {
            std::slice::from_raw_parts(
                (hdr.data_ptr + qts_parent_offset(m, n, 0)) as *const i16,
                n,
            )
        };
        let Some((bone_idx, mapped_slot, bone_name)) =
            (unsafe { find_upper_arm_bone(&hdr, puppet_ent) })
        else {
            self.last_prep_err = Some("no_arm_bone");
            return false;
        };
        let layout_hash = unsafe { compute_live_skeleton_layout_hash(&hdr, puppet_ent) };

        let bank2_idx = m + 1 + mapped_slot;
        let base_q = quat_norm(qts[bank2_idx].quat);
        // +45 deg around local Z axis: `sin(22.5 deg)`, `cos(22.5 deg)`.
        let half = std::f32::consts::FRAC_PI_4 * 0.5;
        let delta_q = [0.0, 0.0, half.sin(), half.cos()];
        let rotated = apply_bone_subtree_twist(&mut qts, m, remap, parent, bone_idx, delta_q);
        if rotated == 0 {
            self.last_prep_err = Some("zero_descendants_rotated");
            return false;
        }
        let target_q = quat_norm(qts[bank2_idx].quat);
        let twist_deg = quat_angle_deg(base_q, target_q);

        self.active = true;
        self.hold_frames = 0;
        self.target_bone_idx = bone_idx;
        self.target_mapped_slot = mapped_slot;
        self.target_bone_name = bone_name;
        self.descendants_rotated = rotated;
        self.base_bank2_quat = base_q;
        self.expected_bank2_quat = target_q;
        self.twist_angle_deg = twist_deg;
        self.last_prep_err = None;
        self.twisted_qts = qts;

        tracing::info!(
            puppet_id,
            skel = format_args!("{:#x}", hdr.skel_ptr),
            bone_idx,
            mapped_slot,
            bone_name = self.target_bone_name.as_str(),
            total_n = hdr.total_n,
            mapped_m = hdr.mapped_m,
            descendants_rotated = rotated,
            twist_angle_deg = format_args!("{twist_deg:.2}"),
            layout_hash = format_args!("{layout_hash:#018x}"),
            "scene-pose-probe: 1-bone twist active (upper arm +45 deg)"
        );
        true
    }

    /// Reads back the live Bank 2 quaternion for the twisted bone to verify that
    /// our pre-skinning override actively fired (`override_hits > 0`) and held
    /// the target quaternion (`err_deg < 1.0`).
    pub unsafe fn verify_readback(&mut self, image_base: usize, puppet_ent: usize, final_check: bool) {
        if self.verified {
            return;
        }
        let Some(hdr) = (unsafe { resolve_entity_skeleton(image_base, puppet_ent) }) else {
            return;
        };
        let m = hdr.mapped_m as usize;
        if self.target_mapped_slot >= m {
            return;
        }
        let off = qts_bank2_offset(m, self.target_mapped_slot);
        let mut live_q = [0.0f32; 4];
        unsafe {
            std::ptr::copy_nonoverlapping(
                (hdr.data_ptr + off) as *const f32,
                live_q.as_mut_ptr(),
                4,
            );
        }
        let err_deg = quat_angle_deg(live_q, self.expected_bank2_quat);
        let delta_from_base = quat_angle_deg(live_q, self.base_bank2_quat);
        let ov_hits = OVERRIDE_HITS_ALL.load(Ordering::Relaxed);
        self.readback_err_deg = err_deg;
        self.verified = err_deg < 1.0 && ov_hits > 0;
        if self.verified || final_check {
            tracing::info!(
                bone_name = self.target_bone_name.as_str(),
                bone_idx = self.target_bone_idx,
                mapped_slot = self.target_mapped_slot,
                hold_frames = self.hold_frames,
                expected_twist_deg = format_args!("{:.2}", self.twist_angle_deg),
                observed_delta_deg = format_args!("{delta_from_base:.2}"),
                readback_err_deg = format_args!("{err_deg:.3}"),
                verified = self.verified,
                override_hits = ov_hits,
                partial_suppressed = PARTIAL_SUPPRESSED_ALL.load(Ordering::Relaxed),
                "scene-pose-probe: 1-bone twist verified"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Unit tests (ring bounds, RCU table, QTS 48B layout, override gating, teardown)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    fn identity_qts(tx: f32, ty: f32, tz: f32) -> BoneQts {
        BoneQts {
            quat: [0.0, 0.0, 0.0, 1.0],
            trans: [tx, ty, tz],
            pad0: 0.0,
            scale: [1.0, 1.0, 1.0],
            pad1: 0.0,
        }
    }

    /// Synthetic `crSkeleton` + contiguous QTS/remap/parent heap buffer for offline testing.
    struct SyntheticSkeleton {
        header: Vec<u8>,
        data: Vec<u8>,
    }

    impl SyntheticSkeleton {
        fn new(n: usize, m: usize) -> Self {
            assert!(m <= n && m > 0);
            let qts_bytes = (2 * m + 1) * QTS_STRIDE_BYTES;
            let total_data = qts_bytes + 4 * n;
            let mut data = vec![0u8; total_data];

            // Fill Bank 1, Root, Bank 2 with valid distinct QTS entries (bounded in meters).
            for idx in 0..(2 * m + 1) {
                let q = identity_qts((idx as f32) * 0.01, (idx as f32) * 0.005, 1.0);
                let off = idx * QTS_STRIDE_BYTES;
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        (&q as *const BoneQts) as *const u8,
                        data.as_mut_ptr().add(off),
                        QTS_STRIDE_BYTES,
                    );
                }
            }
            // Remap: first `m` bones mapped 1:1, remainder `-1`.
            let remap_off = qts_remap_offset(m, 0);
            for i in 0..n {
                let v: i16 = if i < m { i as i16 } else { -1 };
                data[remap_off + i * 2..remap_off + i * 2 + 2].copy_from_slice(&v.to_le_bytes());
            }
            // Parent chain: `0 -> -1`, `i -> i - 1`.
            let parent_off = qts_parent_offset(m, n, 0);
            for i in 0..n {
                let p: i16 = if i == 0 { -1 } else { (i - 1) as i16 };
                data[parent_off + i * 2..parent_off + i * 2 + 2].copy_from_slice(&p.to_le_bytes());
            }

            let mut header = vec![0u8; 0x1E8];
            let data_ptr = data.as_ptr() as usize;
            header[SKEL_DATA_OFF..SKEL_DATA_OFF + 8]
                .copy_from_slice(&(data_ptr as u64).to_le_bytes());
            header[SKEL_DESC_COUNT_OFF..SKEL_DESC_COUNT_OFF + 4]
                .copy_from_slice(&0u32.to_le_bytes());
            header[SKEL_TOTAL_BONES_OFF..SKEL_TOTAL_BONES_OFF + 4]
                .copy_from_slice(&(n as i32).to_le_bytes());
            header[SKEL_MAPPED_BONES_OFF..SKEL_MAPPED_BONES_OFF + 4]
                .copy_from_slice(&(m as i32).to_le_bytes());
            header[SKEL_FLAGS_OFF] = 1;
            header[SKEL_LOD_OFF] = 0;
            Self { header, data }
        }

        fn ptr(&self) -> usize {
            self.header.as_ptr() as usize
        }

        fn read_qts(&self, entry_idx: usize) -> BoneQts {
            let off = entry_idx * QTS_STRIDE_BYTES;
            let mut out = BoneQts::default();
            unsafe {
                std::ptr::copy_nonoverlapping(
                    self.data.as_ptr().add(off),
                    (&mut out as *mut BoneQts) as *mut u8,
                    QTS_STRIDE_BYTES,
                );
            }
            out
        }
    }

    #[test]
    fn qts_layout_offsets_and_48_byte_stride_match_retail() {
        assert_eq!(size_of::<BoneQts>(), 48);
        assert_eq!(std::mem::offset_of!(BoneQts, quat), 0);
        assert_eq!(std::mem::offset_of!(BoneQts, trans), 16);
        assert_eq!(std::mem::offset_of!(BoneQts, pad0), 28);
        assert_eq!(std::mem::offset_of!(BoneQts, scale), 32);
        assert_eq!(std::mem::offset_of!(BoneQts, pad1), 44);

        let m = 120usize;
        let n = 140usize;
        assert_eq!(qts_entry_count(m), Some(241));
        assert_eq!(qts_entry_count(0), None);
        assert_eq!(qts_entry_count(MAX_BONES_PER_BANK), Some(MAX_QTS_PER_ENTITY));
        assert_eq!(qts_entry_count(MAX_BONES_PER_BANK + 1), None);

        assert_eq!(qts_bank1_offset(0), 0);
        assert_eq!(qts_bank1_offset(5), 240);
        assert_eq!(qts_root_offset(m), 120 * 48);
        assert_eq!(qts_bank2_offset(m, 0), 121 * 48);
        assert_eq!(qts_bank2_offset(m, 3), 124 * 48);
        // `ped_reader.cpp:122`: `96 * M + 0x30 + 2 * i`.
        assert_eq!(qts_remap_offset(m, 0), 96 * m + 48);
        assert_eq!(qts_remap_offset(m, 7), 96 * m + 48 + 14);
        assert_eq!(qts_parent_offset(m, n, 0), 96 * m + 48 + 2 * n);
    }

    #[test]
    fn ring_bounds_reject_oversized_short_and_nan_payloads() {
        let ring = EntityCaptureRing::new();
        ring.bind(42, 0x1000_0000, 0xDEAD_BEEF, true);

        // Over MAX_CAPTURE_QTS_PER_ENTITY rejected.
        let huge = vec![0u8; 64];
        assert_eq!(
            ring.write_raw(
                0x1000_0000,
                0x2000_0000,
                1200,
                (MAX_CAPTURE_QTS_PER_ENTITY + 1) as u32,
                0,
                0,
                &huge
            ),
            0
        );
        // Too-short raw slice rejected.
        assert_eq!(
            ring.write_raw(0x1000_0000, 0x2000_0000, 4, 4, 0, 0, &huge),
            0
        );

        // Valid 4-bone Bank-2 write (4 entries = 192 B).
        let mut raw = vec![0u8; 4 * QTS_STRIDE_BYTES];
        for i in 0..4 {
            let q = identity_qts((i + 10) as f32, 0.0, 0.0);
            unsafe {
                std::ptr::copy_nonoverlapping(
                    (&q as *const BoneQts) as *const u8,
                    raw.as_mut_ptr().add(i * QTS_STRIDE_BYTES),
                    QTS_STRIDE_BYTES,
                );
            }
        }
        assert_eq!(
            ring.write_raw(0x1000_0000, 0x2000_0000, 4, 4, 0, 0, &raw),
            4 * QTS_STRIDE_BYTES
        );

        // Read respects `max_append` budget bound.
        let mut out = Vec::new();
        assert!(ring.read_latest_into(42, &mut out, 3).is_none());
        assert!(out.is_empty());

        // Exact fit succeeds and preserves layout hash & Bank-2 entries.
        let (cnt, layout, tn, mm) = ring.read_latest_into(42, &mut out, 4).unwrap();
        assert_eq!((cnt, layout, tn, mm), (4, 0xDEAD_BEEF, 4, 4));
        assert_eq!(ring.latest_meta(), Some((42, 0x1000_0000, 0xDEAD_BEEF, 4, 4)));
        assert_eq!(out.len(), 4);
        assert_eq!(out[2].trans[0], 12.0);

        // Per-entity hit counter tracked cleanly.
        let st = ring.take_hit_stat().expect("bound ring stat");
        assert!(st.is_player);
        assert_eq!(st.hits_1s, 1);
        assert_eq!(st.hits_total, 1);
        assert_eq!(st.mapped_m, 4);

        // Wrong stable_id returns None.
        let mut out2 = Vec::new();
        assert!(ring.read_latest_into(99, &mut out2, 16).is_none());

        // NaN quaternion written into ring is rejected on read.
        let bad = BoneQts {
            quat: [f32::NAN, 0.0, 0.0, 1.0],
            trans: [0.0; 3],
            pad0: 0.0,
            scale: [1.0; 3],
            pad1: 0.0,
        };
        unsafe {
            std::ptr::copy_nonoverlapping(
                (&bad as *const BoneQts) as *const u8,
                raw.as_mut_ptr(),
                QTS_STRIDE_BYTES,
            );
        }
        assert_eq!(
            ring.write_raw(0x1000_0000, 0x2000_0000, 4, 4, 0, 0, &raw),
            4 * QTS_STRIDE_BYTES
        );
        out2.clear();
        assert!(ring.read_latest_into(42, &mut out2, 16).is_none());
        assert!(out2.is_empty());
    }

    #[test]
    fn a_late_pose_of_the_last_owner_never_reaches_the_next_one() {
        let ring = EntityCaptureRing::new();
        let raw = vec![0u8; 4 * QTS_STRIDE_BYTES];
        ring.bind(1, 0x1000, 11, false);
        assert_ne!(ring.write_raw(0x1000, 0x2000, 4, 4, 0, 0, &raw), 0);
        ring.bind(2, 0x3000, 22, false);
        // The worker looked the ring up for person 1 and is done only now.
        assert_eq!(ring.write_raw(0x1000, 0x2000, 4, 4, 0, 0, &raw), 0);
        assert!(!ring.has_sample.load(Ordering::Acquire));
        // The refusal leaves the ring usable, and a copy under way is waited for but not for ever.
        assert_ne!(ring.write_raw(0x3000, 0x2000, 4, 4, 0, 0, &raw), 0);
        ring.write_lock.store(true, Ordering::Release);
        ring.clear();
        assert!(!ring.has_sample.load(Ordering::Acquire));
        assert!(ring.write_lock.load(Ordering::Acquire), "not our lock to let go");
        ring.write_lock.store(false, Ordering::Release);
        assert_eq!(ring.write_raw(0x3000, 0x2000, 4, 4, 0, 0, &raw), 0);
    }

    #[test]
    fn rcu_table_lookup_and_multithreaded_publish_are_race_free() {
        let mut tbl = WatchHashTable::new();
        for i in 1..=40usize {
            let ptr = 0x0000_0200_0000_0000 + i * 0x200;
            assert!(tbl.insert(WatchEntry {
                skel_ptr: ptr,
                kind: WATCH_CAPTURE,
                slot_idx: i as u16,
                flags: 0,
            }));
        }
        assert_eq!(tbl.len(), 40);
        for i in 1..=40usize {
            let ptr = 0x0000_0200_0000_0000 + i * 0x200;
            let e = tbl.lookup(ptr).expect("must find inserted pointer");
            assert_eq!(e.slot_idx, i as u16);
        }
        assert!(tbl.lookup(0).is_none());
        assert!(tbl.lookup(0x0000_0200_FFFF_0000).is_none());

        // Concurrent readers + writer publishing across generations.
        let rcu = Arc::new(PoseRcu::new());
        let stop = Arc::new(AtomicBool::new(false));
        let hits = Arc::new(AtomicUsize::new(0));
        let target_skel = 0x0000_0200_1234_0000usize;

        let mut threads = Vec::new();
        for _ in 0..4 {
            let r = Arc::clone(&rcu);
            let s = Arc::clone(&stop);
            let h = Arc::clone(&hits);
            threads.push(std::thread::spawn(move || {
                while !s.load(Ordering::Relaxed) {
                    let g = r.acquire_read();
                    if let Some(e) = g.data().table.lookup(target_skel) {
                        assert_eq!(e.kind, WATCH_CAPTURE);
                        h.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }));
        }

        let cap = [CaptureTarget {
            stable_id: 7,
            skel_ptr: target_skel,
            layout_hash: 0x1234_5678,
            is_player: true,
        }];
        for iter in 0..200 {
            if iter % 2 == 0 {
                let _ = rcu.publish(&cap, &[]);
            } else {
                let _ = rcu.publish(&[], &[]);
            }
            std::thread::yield_now();
        }
        stop.store(true, Ordering::Relaxed);
        for t in threads {
            t.join().unwrap();
        }
        rcu.clear_all_and_sync();
        assert_eq!(rcu.active_counts(), (0, 0));
    }

    #[test]
    fn override_gating_modifies_only_puppets_and_skips_original() {
        let rcu = PoseRcu::new();
        let puppet = SyntheticSkeleton::new(6, 4);
        let non_puppet = SyntheticSkeleton::new(6, 4);

        let mut ov_bones = vec![identity_qts(0.0, 0.0, 0.0); 9];
        // Distinctive overridden Bank 1 & Bank 2 values.
        let half = std::f32::consts::FRAC_PI_4 * 0.5;
        ov_bones[1].quat = [0.0, 0.0, half.sin(), half.cos()];
        ov_bones[4].trans = [10.0, 20.0, 30.0]; // Root
        ov_bones[5 + 1].quat = [0.0, 0.0, half.sin(), half.cos()]; // Bank 2 bone 1
        ov_bones[5 + 1].trans = [1.5, 2.5, 3.5];

        let cap = [CaptureTarget {
            stable_id: 100,
            skel_ptr: non_puppet.ptr(),
            layout_hash: 0xABCD,
            is_player: true,
        }];
        let ov = [OverrideTarget {
            puppet_id: 1,
            skel_ptr: puppet.ptr(),
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_DUAL_BANK,
            bones: &ov_bones,
            is_probe_puppet: false,
        }];
        assert!(rcu.publish(&cap, &ov));
        assert_eq!(rcu.override_active_count(), 1);

        // Puppet: detour skips original and writes override into Bank 1, Root, Bank 2.
        let mut puppet_orig_called = false;
        let skipped = unsafe {
            handle_pose_finalizer(&rcu, puppet.ptr(), |_| {
                puppet_orig_called = true;
            })
        };
        assert!(skipped, "puppet override must skip original 0x4da4db0");
        assert!(!puppet_orig_called);
        assert_eq!(puppet.read_qts(4).trans, [10.0, 20.0, 30.0]);
        assert!((puppet.read_qts(6).trans[0] - 1.5).abs() < 1e-6);
        assert!(quat_angle_deg(puppet.read_qts(6).quat, ov_bones[6].quat) < 1e-3);

        // Partial-bone `0x4da4e20` is suppressed for puppet, NOT for non-puppet.
        let mut partial_puppet_orig = false;
        assert!(unsafe {
            handle_partial_bone(&rcu, puppet.ptr(), 1, |_, _| {
                partial_puppet_orig = true;
            })
        });
        assert!(!partial_puppet_orig);

        let mut partial_non_puppet_orig = false;
        assert!(!unsafe {
            handle_partial_bone(&rcu, non_puppet.ptr(), 1, |_, _| {
                partial_non_puppet_orig = true;
            })
        });
        assert!(partial_non_puppet_orig);

        // Non-puppet: original runs, skeleton is NOT mutated by override, capture ring filled!
        let before = non_puppet.read_qts(6);
        let mut non_puppet_orig_called = false;
        let skipped_np = unsafe {
            handle_pose_finalizer(&rcu, non_puppet.ptr(), |_| {
                non_puppet_orig_called = true;
            })
        };
        assert!(!skipped_np);
        assert!(non_puppet_orig_called);
        assert_eq!(non_puppet.read_qts(6), before);

        let mut captured = Vec::new();
        let (cnt, layout, tn, mm) = rcu.read_captured_pose(100, &mut captured, 64).unwrap();
        // Capture ring stores Bank 2 (M = 4 entries; Bank 2 bone 1 = full QTS index 6).
        assert_eq!((cnt, layout, tn, mm), (4, 0xABCD, 6, 4));
        assert_eq!(captured[1], before);

        // Teardown clears overrides immediately: puppet resumes normal original execution.
        rcu.clear_overrides_and_sync();
        assert_eq!(rcu.override_active_count(), 0);
        let mut after_teardown_orig = false;
        let skipped_after = unsafe {
            handle_pose_finalizer(&rcu, puppet.ptr(), |_| {
                after_teardown_orig = true;
            })
        };
        assert!(!skipped_after);
        assert!(after_teardown_orig);
    }

    #[test]
    fn subtree_twist_rotates_upper_arm_and_children_by_45_degrees() {
        let m = 4usize;
        let mut qts = vec![identity_qts(0.0, 0.0, 0.0); 2 * m + 1];
        // Bank 2: bone 0 (spine) at origin, bone 1 (upper arm) at (1,0,0),
        // bone 2 (forearm) at (2,0,0), bone 3 (head, child of spine) at (0,0,1).
        qts[m + 1 + 0] = identity_qts(0.0, 0.0, 0.0);
        qts[m + 1 + 1] = identity_qts(1.0, 0.0, 0.0);
        qts[m + 1 + 2] = identity_qts(2.0, 0.0, 0.0);
        qts[m + 1 + 3] = identity_qts(0.0, 0.0, 1.0);
        let remap = [0i16, 1, 2, 3];
        let parent = [-1i16, 0, 1, 0];

        let half = std::f32::consts::FRAC_PI_4 * 0.5;
        let dq = [0.0, 0.0, half.sin(), half.cos()];
        let rotated = apply_bone_subtree_twist(&mut qts, m, &remap, &parent, 1, dq);
        assert_eq!(rotated, 2); // upper arm + forearm only!

        // Shoulder stays pinned at (1,0,0) and rotates +45 deg.
        assert!((qts[m + 1 + 1].trans[0] - 1.0).abs() < 1e-5);
        assert!(qts[m + 1 + 1].trans[1].abs() < 1e-5);
        assert!((quat_angle_deg(qts[m + 1 + 1].quat, [0.0, 0.0, 0.0, 1.0]) - 45.0).abs() < 0.05);

        // Forearm swings rigidly around (1,0,0) by +45 deg to (1 + cos45, sin45, 0).
        let c45 = std::f32::consts::FRAC_1_SQRT_2;
        assert!((qts[m + 1 + 2].trans[0] - (1.0 + c45)).abs() < 1e-4);
        assert!((qts[m + 1 + 2].trans[1] - c45).abs() < 1e-4);

        // Unrelated sibling (head, bone 3) is completely untouched.
        assert_eq!(qts[m + 1 + 3].trans, [0.0, 0.0, 1.0]);
        assert!(quat_angle_deg(qts[m + 1 + 3].quat, [0.0, 0.0, 0.0, 1.0]) < 1e-4);
    }

    #[test]
    fn layout_hash_is_deterministic_and_sensitive_to_topology() {
        let remap = [0i16, 1, 2, -1];
        let parent = [-1i16, 0, 1, 2];
        let ids = [0x1111, 0x2222, 0x3333, 0x4444];
        let h1 = compute_bone_layout_hash(4, 3, &ids, &remap, &parent);
        let h2 = compute_bone_layout_hash(4, 3, &ids, &remap, &parent);
        assert_ne!(h1, 0);
        assert_eq!(h1, h2);
        // Changing LOD count M or bone ID changes hash.
        let h_lod = compute_bone_layout_hash(4, 2, &ids, &remap, &parent);
        let h_id = compute_bone_layout_hash(4, 3, &[0x1111, 0x9999, 0x3333, 0x4444], &remap, &parent);
        assert_ne!(h1, h_lod);
        assert_ne!(h1, h_id);
    }

    #[test]
    fn capture_selector_prioritizes_player_and_nearest_non_puppet_peds() {
        let cands = [
            CaptureCandidate { stable_id: 10, entity_ptr: 0x100, dist_sq: 50.0, is_player: false, is_puppet: false },
            CaptureCandidate { stable_id: 11, entity_ptr: 0x200, dist_sq: 5.0, is_player: false, is_puppet: true },
            CaptureCandidate { stable_id: 12, entity_ptr: 0x300, dist_sq: 10.0, is_player: false, is_puppet: false },
            CaptureCandidate { stable_id: 1, entity_ptr: 0x400, dist_sq: 0.0, is_player: true, is_puppet: false },
            CaptureCandidate { stable_id: 13, entity_ptr: 0x500, dist_sq: 20.0, is_player: false, is_puppet: false },
        ];
        assert!(select_capture_entities(&cands, 0).is_empty());
        let one = select_capture_entities(&cands, 1);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].stable_id, 1);

        let three = select_capture_entities(&cands, 3);
        assert_eq!(
            three.iter().map(|c| c.stable_id).collect::<Vec<_>>(),
            vec![1, 12, 13]
        );
    }

    #[test]
    fn override_lod_mismatch_clamps_safely_without_oob() {
        // Recorded M=4 (9 entries), live M=2 (5 entries).
        let mut dst = vec![0u8; 5 * QTS_STRIDE_BYTES];
        let mut src = vec![identity_qts(0.0, 0.0, 0.0); 9];
        src[0].trans = [1.0, 0.0, 0.0];
        src[1].trans = [2.0, 0.0, 0.0];
        src[4].trans = [9.0, 9.0, 9.0]; // Root
        src[5].trans = [11.0, 0.0, 0.0]; // Bank 2[0]
        src[6].trans = [12.0, 0.0, 0.0]; // Bank 2[1]

        let written = apply_override_to_raw_qts_buffer(&mut dst, 2, &src, PUPPET_POSE_BONES_DUAL_BANK);
        assert_eq!(written, 5);

        let read_entry = |idx: usize| -> BoneQts {
            let mut q = BoneQts::default();
            unsafe {
                std::ptr::copy_nonoverlapping(
                    dst.as_ptr().add(idx * QTS_STRIDE_BYTES),
                    (&mut q as *mut BoneQts) as *mut u8,
                    QTS_STRIDE_BYTES,
                );
            }
            q
        };
        assert_eq!(read_entry(0).trans[0], 1.0);
        assert_eq!(read_entry(1).trans[0], 2.0);
        assert_eq!(read_entry(2).trans, [9.0, 9.0, 9.0]);
        assert_eq!(read_entry(3).trans[0], 11.0);
        assert_eq!(read_entry(4).trans[0], 12.0);
    }

    #[test]
    fn descriptor_upper_arm_lookup_and_cross_allocation_layout_hash() {
        let name_spine = b"SKEL_Spine0\0";
        let name_arm_l = b"SKEL_L_UpperArm\0";
        let name_arm_r = b"SKEL_R_UpperArm\0";
        let name_hand_r = b"SKEL_R_Hand\0";
        let names: [&[u8]; 4] = [name_spine, name_arm_l, name_arm_r, name_hand_r];
        let ids: [u32; 4] = [0x1001, 0x2002, 0x3003, 0x4004];

        let mut records = vec![0u8; 4 * BONE_RECORD_STRIDE];
        for i in 0..4 {
            let rec = i * BONE_RECORD_STRIDE;
            records[rec + BONE_RECORD_ID_OFF..rec + BONE_RECORD_ID_OFF + 4]
                .copy_from_slice(&ids[i].to_le_bytes());
            let name_ptr = names[i].as_ptr() as u64;
            records[rec + BONE_RECORD_NAME_OFF..rec + BONE_RECORD_NAME_OFF + 8]
                .copy_from_slice(&name_ptr.to_le_bytes());
        }

        let mut desc = vec![0u8; 0x80];
        let rec_ptr = records.as_ptr() as u64;
        desc[DESC_RECORDS_OFF..DESC_RECORDS_OFF + 8].copy_from_slice(&rec_ptr.to_le_bytes());
        desc[DESC_BONE_COUNT_OFF..DESC_BONE_COUNT_OFF + 2]
            .copy_from_slice(&(4u16).to_le_bytes());

        // Build two distinct `SyntheticSkeleton` allocations at different heap addresses
        // sharing the same bone topology and descriptor.
        let mut skel_a = SyntheticSkeleton::new(4, 4);
        let mut skel_b = SyntheticSkeleton::new(4, 4);
        let desc_ptr = desc.as_ptr() as u64;
        for sk in [&mut skel_a, &mut skel_b] {
            sk.header[SKEL_DESC_COUNT_OFF..SKEL_DESC_COUNT_OFF + 4]
                .copy_from_slice(&1u32.to_le_bytes());
            sk.header[SKEL_DESCS_OFF..SKEL_DESCS_OFF + 8]
                .copy_from_slice(&desc_ptr.to_le_bytes());
        }

        let hdr_a = unsafe { read_skeleton_header(skel_a.ptr()) }.expect("hdr_a");
        let hdr_b = unsafe { read_skeleton_header(skel_b.ptr()) }.expect("hdr_b");
        assert_ne!(hdr_a.skel_ptr, hdr_b.skel_ptr);
        assert_ne!(hdr_a.data_ptr, hdr_b.data_ptr);

        // Layout hashes must match across distinct heap allocations!
        let hash_a = unsafe { compute_live_skeleton_layout_hash(&hdr_a, 0) };
        let hash_b = unsafe { compute_live_skeleton_layout_hash(&hdr_b, 0) };
        assert_ne!(hash_a, 0);
        assert_eq!(hash_a, hash_b);

        // Upper-arm finder prefers `SKEL_R_UpperArm` (index 2, mapped 2).
        let (idx, mapped, found_name) =
            unsafe { find_upper_arm_bone(&hdr_a, 0) }.expect("upper arm found");
        assert_eq!((idx, mapped), (2, 2));
        assert_eq!(found_name, "SKEL_R_UpperArm");
    }

    #[test]
    fn lod0_player_817_bones_capture_and_override_roundtrip() {
        let rcu = PoseRcu::new();
        let player = SyntheticSkeleton::new(817, 817);
        let puppet = SyntheticSkeleton::new(817, 817);

        let mut dual_override = vec![identity_qts(0.0, 0.0, 0.0); 2 * 817 + 1];
        let half = std::f32::consts::FRAC_PI_4 * 0.5;
        dual_override[817 + 1 + 42].quat = [0.0, 0.0, half.sin(), half.cos()];
        dual_override[817 + 1 + 42].trans = [3.25, -1.5, 0.75];

        let cap = [CaptureTarget {
            stable_id: 1,
            skel_ptr: player.ptr(),
            layout_hash: 0xC5AD_CE3F_EBA2_514F,
            is_player: true,
        }];
        let ov = [OverrideTarget {
            puppet_id: 9,
            skel_ptr: puppet.ptr(),
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_DUAL_BANK,
            bones: &dual_override,
            is_probe_puppet: true,
        }];
        assert!(rcu.publish(&cap, &ov));

        // Capture Bank 2 (817 entries <= 1025 mod playback cap).
        let mut orig_ran = false;
        assert!(!unsafe { handle_pose_finalizer(&rcu, player.ptr(), |_| orig_ran = true) });
        assert!(orig_ran);

        let mut captured = Vec::new();
        let (cnt, lh, n, m) = rcu
            .read_captured_pose(1, &mut captured, MAX_BONES_PER_SNAPSHOT)
            .expect("817-bone player capture must succeed");
        assert_eq!((cnt, lh, n, m), (817, 0xC5AD_CE3F_EBA2_514F, 817, 817));
        assert!(cnt <= 1025, "captured Bank 2 must fit mod <= 1025 cap");
        assert_eq!(captured[42], player.read_qts(817 + 1 + 42));

        // Dual-bank override on 817-bone puppet skips original and writes Bank 2 bone 42.
        let mut pup_orig = false;
        assert!(unsafe { handle_pose_finalizer(&rcu, puppet.ptr(), |_| pup_orig = true) });
        assert!(!pup_orig);
        assert_eq!(puppet.read_qts(817 + 1 + 42).trans, [3.25, -1.5, 0.75]);

        // Bank-2-only override (as sent by mod playback with `BONES_ACCUM_ONLY`) also works for M=817.
        let ov_accum = [OverrideTarget {
            puppet_id: 9,
            skel_ptr: puppet.ptr(),
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
            bones: &captured,
            is_probe_puppet: false,
        }];
        assert!(rcu.publish(&cap, &ov_accum));
        assert!(unsafe { handle_pose_finalizer(&rcu, puppet.ptr(), |_| panic!("must skip")) });
        assert_eq!(puppet.read_qts(817 + 1 + 42), player.read_qts(817 + 1 + 42));
    }

    #[test]
    fn composer_job_detours_extract_skel_at_plus_0x30_for_capture_and_override() {
        let rcu = PoseRcu::new();
        let player = SyntheticSkeleton::new(817, 817);
        let ped = SyntheticSkeleton::new(210, 201);
        let puppet = SyntheticSkeleton::new(817, 817);

        let mut job_player = [0u64; 10];
        job_player[POSE_JOB_SKEL_OFF / 8] = player.ptr() as u64;
        let mut job_ped = [0u64; 10];
        job_ped[POSE_JOB_SKEL_OFF / 8] = ped.ptr() as u64;
        let mut job_puppet = [0u64; 10];
        job_puppet[POSE_JOB_SKEL_OFF / 8] = puppet.ptr() as u64;

        let mut ov_bones = vec![identity_qts(0.0, 0.0, 0.0); 817];
        ov_bones[10].trans = [7.0, 8.0, 9.0];

        let caps = [
            CaptureTarget {
                stable_id: 1,
                skel_ptr: player.ptr(),
                layout_hash: 0x1111,
                is_player: true,
            },
            CaptureTarget {
                stable_id: 2,
                skel_ptr: ped.ptr(),
                layout_hash: 0x2222,
                is_player: false,
            },
        ];
        let ovs = [OverrideTarget {
            puppet_id: 77,
            skel_ptr: puppet.ptr(),
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
            bones: &ov_bones,
            is_probe_puppet: true,
        }];
        assert!(rcu.publish(&caps, &ovs));

        // `0x48ab040` (ComposerFast) captures player post-original and returns original's `1`.
        let mut fast_calls = 0usize;
        let ret_p = unsafe {
            handle_composer_job(
                &rcu,
                job_player.as_ptr() as usize,
                FinalizerSource::ComposerFast,
                |_| {
                    fast_calls += 1;
                    1
                },
            )
        };
        assert_eq!((ret_p, fast_calls), (1, 1));

        // `0x48ab3f0` (ComposerGen) captures NPC ped post-original twice.
        let mut gen_calls = 0usize;
        for _ in 0..2 {
            let ret_n = unsafe {
                handle_composer_job(
                    &rcu,
                    job_ped.as_ptr() as usize,
                    FinalizerSource::ComposerGen,
                    |_| {
                        gen_calls += 1;
                        1
                    },
                )
            };
            assert_eq!(ret_n, 1);
        }
        assert_eq!(gen_calls, 2);

        // Per-entity hit rate stats report player (1/s) and ped1 (2/s) cleanly.
        let stats = rcu.take_entity_hit_stats();
        assert_eq!(stats.len(), 2);
        assert!(stats[0].is_player && stats[0].hits_1s == 1 && stats[0].mapped_m == 817);
        assert!(!stats[1].is_player && stats[1].hits_1s == 2 && stats[1].mapped_m == 201);
        let formatted = format_entity_hit_stats(&stats);
        assert!(formatted.contains("player:1/s(tot=1,M=817,lod=0)"));
        assert!(formatted.contains("ped1:2/s(tot=2,M=201,lod=0)"));

        // `0x48ab040` on overridden puppet skips original, returns `1`, and writes Bank 2.
        let mut pup_orig_called = false;
        let ret_ov = unsafe {
            handle_composer_job(
                &rcu,
                job_puppet.as_ptr() as usize,
                FinalizerSource::ComposerFast,
                |_| {
                    pup_orig_called = true;
                    0
                },
            )
        };
        assert_eq!(ret_ov, 1);
        assert!(!pup_orig_called);
        assert_eq!(puppet.read_qts(817 + 1 + 10).trans, [7.0, 8.0, 9.0]);
    }

    #[test]
    fn the_titles_frame_gets_the_joints_seen_from_their_parents() {
        // Joints 0 and 1 are there at this level, joint 2 is not.
        let puppet = SyntheticSkeleton::new(3, 2);
        let hdr = unsafe { read_skeleton_header(puppet.ptr()) }.expect("header");
        let turn = [0.6f32, 0.0, 0.0, 0.8];
        for entry in 0..2 {
            let q = BoneQts {
                quat: turn,
                scale: [2.0, 1.0, 1.0],
                ..identity_qts(1.0 + entry as f32, 5.0, 6.0)
            };
            let at = (hdr.data_ptr + qts_bank1_offset(entry)) as *mut BoneQts;
            unsafe { at.write_unaligned(q) };
        }
        #[repr(C, align(16))]
        struct Values([[f32; 4]; 7]);
        let none = f32::from_bits(u32::MAX);
        let mut values = Values([[7.0; 4]; 7]);
        values.0[4] = [none; 4];
        values.0[6] = [none; 4];
        // Move, turn, scale. Joint 0's turn is absent (`0x8000` -> shared tail sentinel at slot 6);
        // joint 1's turn is present in the frame descriptor (bit 15 clear) but unkeyed (`u32::MAX`).
        let mut places = [[0u16; 6]; 3];
        places[0][..3].copy_from_slice(&[0, 24 | 0x8000, 8]);
        places[1][..3].copy_from_slice(&[12, 16, 20]);
        places[2][..3].copy_from_slice(&[4, 4, 4]);
        let mut job = [0u64; 10];
        job[POSE_JOB_VALUES_OFF / 8] = values.0.as_mut_ptr() as u64;
        job[POSE_JOB_PLACES_OFF / 8] = places.as_ptr() as u64;
        let fed = unsafe { feed_motion_frame(job.as_ptr() as usize, puppet.ptr(), true) };
        assert_eq!(fed, 5);
        let got = unsafe { std::ptr::read_volatile(&values.0) };
        assert_eq!(got[0], [1.0, 5.0, 6.0, 7.0]);
        assert_eq!(got[1], [7.0; 4]);
        assert_eq!(got[2], [2.0, 1.0, 1.0, 7.0]);
        assert_eq!(got[3], [2.0, 5.0, 6.0, 7.0]);
        assert_eq!(got[4], turn);
        assert_eq!(got[5], [2.0, 1.0, 1.0, 7.0]);
        assert!(got[6].iter().all(|v| v.to_bits() == u32::MAX));
        // Without a frame nothing happens.
        let empty = [0u64; 10];
        let fed = unsafe { feed_motion_frame(empty.as_ptr() as usize, puppet.ptr(), true) };
        assert_eq!(fed, 0);
    }

    #[test]
    fn a_loose_piece_of_a_paused_scene_gets_no_time_and_a_strangers_keeps_its_own() {
        let rcu = PoseRcu::new();
        let puppet = SyntheticSkeleton::new(2, 2);
        let bones = vec![identity_qts(0.0, 0.0, 0.0); 2];
        const ID: u64 = 0x7E57_C21;
        let ov = [OverrideTarget {
            puppet_id: ID,
            skel_ptr: puppet.ptr(),
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
            bones: &bones,
            is_probe_puppet: false,
        }];
        let mut holder = [0u64; 9];
        holder[HOLDER_SKELETON_OFF / 8] = puppet.ptr() as u64;
        let mut creature = [0u64; 17];
        creature[CREATURE_HOLDER_OFF / 8] = holder.as_ptr() as u64;
        let mut tree = [0u64; 20];
        tree[TREE_CREATURE_OFF / 8] = creature.as_ptr() as u64;
        let piece = [0u64; 2];
        let mut job = [0u64; 12];
        job[LOOSE_JOB_TREE_OFF / 8] = tree.as_ptr() as u64;
        job[LOOSE_JOB_PIECE_OFF / 8] = piece.as_ptr() as u64;
        job[LOOSE_JOB_STEP_OFF / 8] = u64::from(0.016f32.to_bits());
        let at = job.as_mut_ptr() as usize;
        let step = || f32::from_bits(unsafe { natives::read_u32(at + LOOSE_JOB_STEP_OFF) });
        unsafe { time_loose_job(Some(&rcu), at) };
        assert_eq!(step(), 0.016);
        assert!(rcu.publish(&[], &ov));
        // The same pose for long enough, and nothing said of the scene's time.
        super::super::hair_time::staged(ID, 0, std::time::Duration::from_secs(1));
        for _ in 0..40 {
            unsafe { time_loose_job(Some(&rcu), at) };
        }
        assert_eq!(step(), 0.0);
    }

    #[test]
    fn the_swing_step_gets_the_recorded_pose_in_its_frame() {
        let rcu = PoseRcu::new();
        let puppet = SyntheticSkeleton::new(2, 2);
        let mut bones = vec![identity_qts(0.0, 0.0, 0.0); 2];
        bones[0].trans = [0.0, 0.25, 0.0];
        #[repr(C, align(16))]
        struct Values([[f32; 4]; 2]);
        let mut values = Values([[0.0; 4]; 2]);
        // Behind 0x20 bytes: joint 0's move at the second value, all else absent.
        let mut layout = [0x8000u16; 16 + 12];
        layout[16] = 4;
        let layout_at = [0u64; 2].map(|_| layout.as_ptr() as u64);
        let mut holder = [0u64; 9];
        holder[HOLDER_SKELETON_OFF / 8] = puppet.ptr() as u64;
        let mut job = [0u64; 11];
        job[POSE_JOB_VALUES_OFF / 8] = values.0.as_mut_ptr() as u64;
        job[SWING_JOB_HOLDER_OFF / 8] = holder.as_ptr() as u64;
        job[SWING_JOB_LAYOUT_OFF / 8] = layout_at.as_ptr() as u64;
        let at = job.as_ptr() as usize;
        // Not one of ours: untouched.
        assert_eq!(unsafe { feed_swing_job(&rcu, at, true) }, 0);
        let ov = [OverrideTarget {
            puppet_id: 5,
            skel_ptr: puppet.ptr(),
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
            bones: &bones,
            is_probe_puppet: false,
        }];
        assert!(rcu.publish(&[], &ov));
        assert_eq!(unsafe { feed_swing_job(&rcu, at, true) }, 1);
        let got = unsafe { std::ptr::read_volatile(&values.0) };
        // As seen from the root of the stand-in, which is not at zero; nothing else is touched.
        let root = puppet.read_qts(2).trans;
        assert_eq!(got[0], [0.0; 4]);
        assert!((0..3).all(|k| (got[1][k] - (bones[0].trans[k] - root[k])).abs() < 1e-5), "{got:?}");
        // A job without its holders is left alone.
        job[SWING_JOB_LAYOUT_OFF / 8] = 0;
        assert_eq!(unsafe { feed_swing_job(&rcu, job.as_ptr() as usize, true) }, 0);
    }

    #[test]
    fn a_loose_piece_stands_on_the_recorded_pose_when_it_adds_the_frame_up() {
        // Four joints in a row; the second is not in the level the skeleton has now.
        const N: usize = 4;
        let turned = |deg: f32, x: f32, y: f32, z: f32| {
            let half = deg.to_radians() * 0.5;
            BoneQts {
                quat: [half.sin(), 0.0, 0.0, half.cos()],
                ..identity_qts(x, y, z)
            }
        };
        let rest = [
            identity_qts(0.0, 0.0, 1.0),
            turned(20.0, 0.0, 0.1, 0.2),
            turned(-35.0, 0.0, 0.0, 0.3),
            turned(10.0, 0.05, 0.0, 0.25),
        ];
        let mut records = vec![0u8; N * BONE_RECORD_STRIDE];
        for (j, q) in rest.iter().enumerate() {
            write_qts(&mut records, j * BONE_RECORD_STRIDE, q);
        }
        let parents: [i16; N] = [-1, 0, 1, 2];
        let mut desc = vec![0u8; 0x80];
        desc[DESC_RECORDS_OFF..DESC_RECORDS_OFF + 8]
            .copy_from_slice(&(records.as_ptr() as u64).to_le_bytes());
        desc[DESC_PARENTS_OFF..DESC_PARENTS_OFF + 8]
            .copy_from_slice(&(parents.as_ptr() as u64).to_le_bytes());
        desc[DESC_BONE_COUNT_OFF..DESC_BONE_COUNT_OFF + 2]
            .copy_from_slice(&(N as i16).to_le_bytes());
        let mut puppet = SyntheticSkeleton::new(N, 3);
        puppet.header[SKEL_DESC_COUNT_OFF..SKEL_DESC_COUNT_OFF + 4]
            .copy_from_slice(&1u32.to_le_bytes());
        puppet.header[SKEL_DESCS_OFF..SKEL_DESCS_OFF + 8]
            .copy_from_slice(&(desc.as_ptr() as u64).to_le_bytes());
        puppet.header[SKEL_BODY_JOINTS_OFF..SKEL_BODY_JOINTS_OFF + 4]
            .copy_from_slice(&(N as u32).to_le_bytes());
        for (i, v) in [0i16, -1, 1, 2].iter().enumerate() {
            let at = qts_remap_offset(3, i);
            puppet.data[at..at + 2].copy_from_slice(&v.to_le_bytes());
        }
        let at = qts_root_offset(3);
        write_qts(&mut puppet.data, at, &IDENTITY_QTS);
        // The recording: a dancer 25 cm in front of their own origin.
        let bones = [
            turned(15.0, 0.0, 0.25, 0.9),
            turned(70.0, 0.1, 0.30, 1.3),
            turned(-50.0, 0.2, 0.55, 1.5),
        ];
        // The title's frame: somebody at rest on the origin, some of it without a number.
        #[repr(C, align(16))]
        struct Values([[f32; 4]; 3 * N + 1]);
        let mut values = Values([[f32::from_bits(u32::MAX); 4]; 3 * N + 1]);
        for (j, q) in rest.iter().enumerate().take(3) {
            let [x, y, z] = q.trans;
            values.0[3 * j] = [x, y, z, 0.0];
            values.0[3 * j + 1] = q.quat;
        }
        let mut layout = vec![0u16; 16 + 6 * N];
        for j in 0..N {
            let place = &mut layout[16 + 6 * j..];
            for kind in 0..3 {
                place[kind] = ((3 * j + kind) * 4) as u16;
            }
            place[3] = parents[j] as u16 & FRAME_PARENT_MASK;
        }
        // `0x4de9660`: the value, or the rest pose; then below the parent.
        let sum = |values: &[[f32; 4]]| {
            let mut stands: Vec<BoneQts> = Vec::new();
            for j in 0..N {
                let set = |kind: usize| {
                    let v = values[3 * j + kind];
                    (v[0].to_bits() != u32::MAX).then_some(v)
                };
                let local = BoneQts {
                    quat: set(1).unwrap_or(rest[j].quat),
                    trans: set(0).map_or(rest[j].trans, |v| [v[0], v[1], v[2]]),
                    scale: set(2).map_or(rest[j].scale, |v| [v[0], v[1], v[2]]),
                    ..IDENTITY_QTS
                };
                let up = usize::try_from(parents[j]).map_or(IDENTITY_QTS, |p| stands[p]);
                stands.push(below_parent(&up, &local));
            }
            stands
        };
        let off = |stands: &[BoneQts]| {
            [0usize, 2, 3]
                .iter()
                .zip(&bones)
                .map(|(&j, q)| {
                    let d: f32 = (0..3).map(|k| (stands[j].trans[k] - q.trans[k]).powi(2)).sum();
                    d.sqrt().max(quat_angle_deg(stands[j].quat, q.quat) / 100.0)
                })
                .fold(0.0f32, f32::max)
        };
        assert!(off(&sum(&values.0)) > 0.25, "that was the fault");

        let mut holder = [0u64; 9];
        holder[HOLDER_SKELETON_OFF / 8] = puppet.ptr() as u64;
        let mut creature = [0u64; 17];
        creature[CREATURE_HOLDER_OFF / 8] = holder.as_ptr() as u64;
        let mut tree = [0u64; 32];
        tree[TREE_CREATURE_OFF / 8] = creature.as_ptr() as u64;
        tree[TREE_LAYOUT_OFF / 8] = layout.as_ptr() as u64;
        let mut job = [0u64; 12];
        job[POSE_JOB_VALUES_OFF / 8] = values.0.as_mut_ptr() as u64;
        job[LOOSE_JOB_TREE_OFF / 8] = tree.as_ptr() as u64;
        let at = job.as_ptr() as usize;
        let rcu = PoseRcu::new();
        // Nobody's of ours: untouched.
        assert_eq!(unsafe { pose_loose_job(&rcu, at) }, 0);
        let ov = [OverrideTarget {
            puppet_id: 7,
            skel_ptr: puppet.ptr(),
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
            bones: &bones,
            is_probe_puppet: false,
        }];
        assert!(rcu.publish(&[], &ov));
        // The places were made for a longer frame than this one is now: nothing is written, or it
        // would go over what lies behind the frame.
        let mut frame = [0u64; 8];
        frame[FRAME_BYTES_OFF / 8] = ((3 * N as u64 - 1) * 16) << 32;
        job[JOB_FRAME_OFF / 8] = frame.as_mut_ptr() as u64;
        let bits = |v: &Values| unsafe { std::ptr::read_volatile(&v.0) }.map(|v| v.map(f32::to_bits));
        let before = bits(&values);
        for by_title in [false, true] {
            let fed = unsafe { pose_loose_job_inner(&rcu, at, by_title, true, 0, 0) }.fed;
            assert_eq!(fed, 0);
        }
        assert_eq!(bits(&values), before);
        frame[FRAME_BYTES_OFF / 8] = (size_of::<Values>() as u64) << 32;
        job[JOB_FRAME_OFF / 8] = frame.as_mut_ptr() as u64;
        assert!(unsafe { pose_loose_job(&rcu, at) } > 0);
        let fed = unsafe { std::ptr::read_volatile(&values.0) };
        assert!(off(&sum(&fed)) < 1e-3, "{:?}", sum(&fed));
        assert!(fed[3 * N].iter().all(|v| v.to_bits() == u32::MAX));
        // The second piece of the same person finds it done.
        assert_eq!(unsafe { pose_loose_job(&rcu, at) }, 0);
    }

    #[test]
    fn swing_solver_ctx_feeds_separate_frame() {
        let rcu = PoseRcu::new();
        let puppet = SyntheticSkeleton::new(2, 2);
        let mut bones = vec![identity_qts(0.0, 0.0, 0.0); 2];
        bones[0].trans = [0.0, 0.25, 0.0];
        #[repr(C, align(16))]
        struct Values([[f32; 4]; 2]);
        let mut alt_values = Values([[0.0; 4]; 2]);
        let mut layout = [0x8000u16; 16 + 12];
        layout[16] = 4;
        let mut ctx = [0u64; 4];
        ctx[SWING_CTX_LAYOUT_OFF / 8] = layout.as_ptr() as u64;
        ctx[SWING_CTX_SKEL_OFF / 8] = puppet.ptr() as u64;
        let vals_ptr = alt_values.0.as_mut_ptr() as usize;
        let ctx_ptr = ctx.as_ptr() as usize;
        assert_eq!(unsafe { feed_swing_ctx(&rcu, vals_ptr, ctx_ptr, true) }, 0);
        let ov = [OverrideTarget {
            puppet_id: 5,
            skel_ptr: puppet.ptr(),
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
            bones: &bones,
            is_probe_puppet: false,
        }];
        assert!(rcu.publish(&[], &ov));
        assert_eq!(unsafe { feed_swing_ctx(&rcu, vals_ptr, ctx_ptr, true) }, 1);
        let got = unsafe { std::ptr::read_volatile(&alt_values.0) };
        let root = puppet.read_qts(2).trans;
        assert_eq!(got[0], [0.0; 4]);
        assert!(
            (0..3).all(|k| (got[1][k] - (bones[0].trans[k] - root[k])).abs() < 1e-5),
            "{got:?}"
        );
        // Second call on an already-fed frame writes nothing.
        assert_eq!(unsafe { feed_swing_ctx(&rcu, vals_ptr, ctx_ptr, true) }, 0);
        // Missing layout is skipped safely.
        ctx[SWING_CTX_LAYOUT_OFF / 8] = 0;
        assert_eq!(unsafe { feed_swing_ctx(&rcu, vals_ptr, ctx.as_ptr() as usize, true) }, 0);
    }

    #[test]
    fn the_pieces_are_drawn_in_the_pose_of_the_body() {
        let rcu = PoseRcu::new();
        let body = SyntheticSkeleton::new(10, 10);
        let pieces = SyntheticSkeleton::new(10, 10);
        let stranger = SyntheticSkeleton::new(10, 10);
        let mut bones = vec![identity_qts(0.0, 0.0, 0.0); 10];
        bones[3].trans = [7.0, 8.0, 9.0];
        let ov = [OverrideTarget {
            puppet_id: 5,
            skel_ptr: body.ptr(),
            pieces_skel_ptr: pieces.ptr(),
            pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
            bones: &bones,
            is_probe_puppet: false,
        }];
        assert!(!unsafe { pose_the_pieces(&rcu, pieces.ptr()) });
        assert!(rcu.publish(&[], &ov));
        // The title poses them its own way, then they are drawn.
        assert!(unsafe { pose_the_pieces(&rcu, pieces.ptr()) });
        assert_eq!(pieces.read_qts(10 + 1 + 3).trans, [7.0, 8.0, 9.0]);
        assert!(unsafe { pose_the_pieces(&rcu, body.ptr()) });
        assert_eq!(body.read_qts(10 + 1 + 3).trans, [7.0, 8.0, 9.0]);
        let before = stranger.read_qts(10 + 1 + 3);
        assert!(!unsafe { pose_the_pieces(&rcu, stranger.ptr()) });
        assert_eq!(stranger.read_qts(10 + 1 + 3), before);
        // One person, although two skeletons.
        assert_eq!(rcu.override_active_count(), 1);
        // `0x4da5740` (pre-cloth pieces pose) runs original then applies the recorded pose.
        let pieces_hdr = unsafe { read_skeleton_header(pieces.ptr()) }.expect("pieces header");
        let mut orig_calls = 0usize;
        assert!(unsafe {
            handle_pose_from_frame(&rcu, pieces.ptr(), 0, 0, |_, _, _| {
                orig_calls += 1;
                let slot = (pieces_hdr.data_ptr + qts_bank2_offset(10, 3)) as *mut BoneQts;
                slot.write_unaligned(identity_qts(0.0, 0.0, 0.0));
            })
        });
        assert_eq!(orig_calls, 1);
        assert_eq!(pieces.read_qts(10 + 1 + 3).trans, [7.0, 8.0, 9.0]);
        assert!(!unsafe {
            handle_pose_from_frame(&rcu, stranger.ptr(), 0, 0, |_, _, _| {
                orig_calls += 1;
            })
        });
        assert_eq!(orig_calls, 2);
    }

    #[test]
    fn sanitize_qts_slice_clamps_isolated_helper_bones_and_rejects_corrupt_banks() {
        assert!(bone_qts_is_valid(&identity_qts(1.0, 2.0, 3.0)));
        let mut bones = vec![identity_qts(1.0, 2.0, 3.0); 10];
        // Isolated zero-quat helper bone is normalized to identity.
        bones[3].quat = [0.0, 0.0, 0.0, 0.0];
        assert!(!bone_qts_is_valid(&bones[3]));
        assert!(sanitize_qts_slice(&mut bones));
        assert_eq!(bones[3].quat, [0.0, 0.0, 0.0, 1.0]);

        // Majority zeroed buffer (corrupt/uninitialized) is rejected.
        let mut mostly_zero = vec![identity_qts(0.0, 0.0, 0.0); 10];
        for b in mostly_zero.iter_mut().take(6) {
            b.quat = [0.0; 4];
        }
        assert!(!sanitize_qts_slice(&mut mostly_zero));

        // Any NaN rejects the whole slice.
        let mut with_nan = vec![identity_qts(0.0, 0.0, 0.0); 10];
        with_nan[5].trans[1] = f32::NAN;
        assert!(!sanitize_qts_slice(&mut with_nan));
    }

    #[test]
    fn a_pigeon_at_ten_metres_waits_for_a_person_at_twenty() {
        let of = |metres: f32, animal| rank_distance(metres * metres, animal);
        assert!(of(20.0, false) < of(10.0, true));
        assert!(of(3.0, true) < of(10.0, false), "a dog beside the player keeps its movement");
        assert_eq!(of(7.0, false), 49.0);
    }

    #[test]
    fn order_capture_candidates_preserves_all_non_puppets_for_skeleton_filtering() {
        let cands = [
            CaptureCandidate { stable_id: 20, entity_ptr: 0x200, dist_sq: 30.0, is_player: false, is_puppet: false },
            CaptureCandidate { stable_id: 10, entity_ptr: 0x100, dist_sq: 5.0, is_player: false, is_puppet: false },
            CaptureCandidate { stable_id: 99, entity_ptr: 0x990, dist_sq: 1.0, is_player: false, is_puppet: true },
            CaptureCandidate { stable_id: 1, entity_ptr: 0x010, dist_sq: 0.0, is_player: true, is_puppet: false },
            CaptureCandidate { stable_id: 15, entity_ptr: 0x150, dist_sq: 12.0, is_player: false, is_puppet: false },
        ];
        let ordered = order_capture_candidates(&cands);
        assert_eq!(
            ordered.iter().map(|c| c.stable_id).collect::<Vec<_>>(),
            vec![1, 10, 15, 20]
        );
    }

    /// A body of six joints (0 hip, 1 spine, 2 helper, 3 arm, 4 hand, 5 finger) and one worn
    /// joint. Level 0 has all, level 1 has hip, arm, hand of the body and nothing worn.
    struct Joints;
    const FAR: [usize; 3] = [0, 3, 4];

    impl JointLists for Joints {
        fn lists(&self) -> usize {
            2
        }
        fn joints(&self, list: usize) -> usize {
            [6, 1][list]
        }
        fn joints_at(&self, list: usize, level: usize) -> usize {
            [[6, 3, 0, 0, 0], [1, 0, 0, 0, 0]][list][level]
        }
        fn in_level(&self, list: usize, joint: usize, level: usize) -> bool {
            level == 0 || (level == 1 && list == 0 && FAR.contains(&joint))
        }
        fn rest(&self, _: usize, _: usize) -> BoneQts {
            identity_qts(0.0, 0.0, 0.5)
        }
        fn above(&self, joint: usize) -> Option<usize> {
            [None, Some(0), Some(1), Some(1), Some(3), Some(4), Some(4)][joint]
        }
    }

    /// Shoulder and hand; worn: a sleeve with a joint at each, the second below the first,
    /// the first on the shoulder; and a cap 5 cm off the shoulder.
    struct Sleeve;

    impl JointLists for Sleeve {
        fn lists(&self) -> usize {
            3
        }
        fn joints(&self, list: usize) -> usize {
            [2, 2, 1][list]
        }
        fn joints_at(&self, list: usize, level: usize) -> usize {
            if level == 0 { self.joints(list) } else { 0 }
        }
        fn in_level(&self, _: usize, _: usize, level: usize) -> bool {
            level == 0
        }
        fn rest(&self, list: usize, joint: usize) -> BoneQts {
            // The arm hangs down 60 cm.
            match (list, joint) {
                (0, 0) => identity_qts(0.0, 0.0, 1.5),
                (0, 1) => identity_qts(0.0, 0.0, -0.6),
                (1, 0) => identity_qts(0.0, 0.0, 0.0),
                (1, 1) => identity_qts(0.02, 0.0, -0.6),
                _ => identity_qts(0.0, 0.0, 0.05),
            }
        }
        fn above(&self, joint: usize) -> Option<usize> {
            [None, Some(0), Some(0), Some(2), Some(0)][joint]
        }
    }

    #[test]
    fn a_sleeve_of_other_clothes_goes_with_the_arm() {
        let on = lay_on_body(&Sleeve, |_| true);
        assert_eq!(on.iter().map(|o| o.body).collect::<Vec<_>>(), [0, 1, 0]);
        // Recorded in other clothes with one joint, the arm raised above the head.
        let mut recorded = [
            identity_qts(0.0, 0.0, 1.5),
            identity_qts(0.0, 0.0, 2.1),
            identity_qts(9.0, 9.0, 9.0),
        ];
        recorded[1].quat = [0.0, 1.0, 0.0, 0.0];
        let remap = [0i16, 1, 2, 3, 4];
        let parent = [-1i16, 0, 0, 2, 0];
        let place = |on: &[OnBody], j: usize| {
            let mut raw = vec![0u8; 11 * QTS_STRIDE_BYTES];
            let n = apply_across_levels(&mut raw, 5, &remap, &parent, &recorded, 0, &Sleeve, on);
            assert_eq!(n, 5);
            read_qts(&raw, qts_bank2_offset(5, j)).trans
        };
        // As it was: the cuff hangs down.
        assert!((place(&[], 3)[2] - 0.9).abs() < 1e-5);
        // Now it lies on the raised hand, turned with it; the cap stays where it was.
        let cuff = place(&on, 3);
        assert!((cuff[2] - 2.1).abs() < 1e-5 && (cuff[0] + 0.02).abs() < 1e-5, "{cuff:?}");
        assert!((place(&on, 4)[2] - 1.55).abs() < 1e-5);
        // A swollen hand neither swells the cuff nor pushes it away.
        recorded[1].scale = [2.0, 0.5, 2.0];
        let mut raw = vec![0u8; 11 * QTS_STRIDE_BYTES];
        apply_across_levels(&mut raw, 5, &remap, &parent, &recorded, 0, &Sleeve, &on);
        let cuff = read_qts(&raw, qts_bank2_offset(5, 3));
        assert_eq!(cuff.scale, [1.0; 3]);
        assert!((cuff.trans[0] + 0.02).abs() < 1e-5, "{cuff:?}");
        // A hand this detail level lacks is not taken.
        assert_eq!(lay_on_body(&Sleeve, |j| j != 1)[1].body, 0);
    }

    fn entry(raw: &[u8], m: usize, j: usize) -> f32 {
        read_qts(raw, qts_bank2_offset(m, j)).trans[2]
    }

    #[test]
    fn a_person_recorded_far_away_is_put_together_rightly_when_near() {
        // Recorded: hip 1 m, arm 2 m, hand 3 m high. Shown with all seven joints.
        let recorded = [1.0, 2.0, 3.0].map(|z| identity_qts(0.0, 0.0, z));
        let remap = [0i16, 1, 2, 3, 4, 5, 6];
        let parent = [-1i16, 0, 1, 1, 3, 4, 4];
        let mut raw = vec![0u8; 15 * QTS_STRIDE_BYTES];
        let n = apply_across_levels(&mut raw, 7, &remap, &parent, &recorded, 0, &Joints, &[]);
        assert_eq!(n, 7);
        let z: Vec<f32> = (0..7).map(|j| entry(&raw, 7, j)).collect();
        // Spine and helper stand on the hip, the finger and the worn joint on the hand.
        assert_eq!(z, [1.0, 1.5, 2.0, 2.0, 3.0, 3.5, 3.5]);
        // Entry by entry, as it was before, the spine would have got the arm.
        let mut old = vec![0u8; 15 * QTS_STRIDE_BYTES];
        apply_override_to_raw_qts_buffer(&mut old, 7, &recorded, PUPPET_POSE_BONES_ACCUM_ONLY);
        assert_eq!(entry(&old, 7, 1), 2.0);
    }

    #[test]
    fn joints_seen_from_their_parents_put_the_same_person_together_again() {
        // Hip, thigh, shin, and a fourth whose own parent is not there at this level.
        let half = std::f32::consts::FRAC_PI_8;
        let turned = |x: f32, z: f32, scale: f32| BoneQts {
            quat: [half.sin() * x, 0.0, half.sin() * (1.0 - x), half.cos()],
            scale: [scale, 1.0, 1.0],
            ..identity_qts(0.1, 0.2, z)
        };
        let standing = [
            turned(0.0, 1.0, 1.0),
            turned(1.0, 0.8, 1.2),
            turned(0.0, 0.7, 0.5),
            turned(1.0, 0.4, 1.0),
        ];
        let (m, remap, parent) = (4, [0i16, 1, 2, -1, 3], [-1i16, 0, 1, 1, 1]);
        let mut raw = vec![0u8; (2 * m + 1) * QTS_STRIDE_BYTES];
        let root = BoneQts {
            quat: [0.0, half.sin(), 0.0, half.cos()],
            ..identity_qts(0.0, 0.3, 0.0)
        };
        write_qts(&mut raw, qts_root_offset(m), &root);
        for (j, q) in standing.iter().enumerate() {
            write_qts(&mut raw, qts_bank2_offset(m, j), q);
        }
        let mut idle = identity_qts(9.0, 9.0, 9.0);
        idle.pad0 = 7.0;
        for j in 0..m {
            write_qts(&mut raw, qts_bank1_offset(j), &idle);
        }
        let own = |joint: usize, _: i16| joint != 4;
        assert_eq!(fill_local_bank(&mut raw, m, &remap, &parent, own), 3);
        for (j, up) in [(0usize, root), (1, standing[0]), (2, standing[1])] {
            let local = read_qts(&raw, qts_bank1_offset(j));
            assert_eq!(local.pad0, 7.0);
            let again = below_parent(&up, &local);
            assert!(quat_angle_deg(again.quat, standing[j].quat) < 0.1);
            for k in 0..3 {
                assert!((again.trans[k] - standing[j].trans[k]).abs() < 1e-5);
                assert!((again.scale[k] - standing[j].scale[k]).abs() < 1e-5);
            }
            assert_eq!(read_qts(&raw, qts_bank2_offset(m, j)), standing[j]);
        }
        assert_eq!(read_qts(&raw, qts_bank1_offset(3)), idle);
    }

    #[test]
    fn a_person_recorded_near_is_right_when_far() {
        let recorded: Vec<BoneQts> = (0..7).map(|z| identity_qts(0.0, 0.0, z as f32)).collect();
        let remap = [0i16, -1, -1, 1, 2, -1, -1];
        let parent = [-1i16, 0, 0, 0, 3, 4, 4];
        let mut raw = vec![0u8; 7 * QTS_STRIDE_BYTES];
        assert_eq!(
            apply_across_levels(&mut raw, 3, &remap, &parent, &recorded, 1, &Joints, &[]),
            3
        );
        assert_eq!([0, 1, 2].map(|j| entry(&raw, 3, j)), [0.0, 3.0, 4.0]);
    }

    /// A chain of 20 body joints, each its own length below the last, and 100 of clothes.
    /// Level 1 lacks body joint 5 and 10 of the clothes.
    struct Chain;

    impl JointLists for Chain {
        fn lists(&self) -> usize {
            2
        }
        fn joints(&self, list: usize) -> usize {
            [20, 100][list]
        }
        fn joints_at(&self, list: usize, level: usize) -> usize {
            [[20, 19, 0, 0, 0], [100, 90, 0, 0, 0]][list][level]
        }
        fn in_level(&self, list: usize, joint: usize, level: usize) -> bool {
            level == 0 || (level == 1 && if list == 0 { joint != 5 } else { joint < 90 })
        }
        fn rest(&self, _: usize, joint: usize) -> BoneQts {
            identity_qts(0.0, 0.0, 0.1 * (joint % 4) as f32)
        }
        fn above(&self, joint: usize) -> Option<usize> {
            joint.checked_sub(1).map(|p| p.min(19))
        }
    }

    #[test]
    fn the_body_tells_the_level_when_the_clothes_differ() {
        // The body as `level` holds it, then `worn` joints of other clothes.
        let person = |level: usize, worn: usize| {
            let mut z = 0.0;
            let mut all: Vec<BoneQts> = Vec::new();
            for joint in 0..20 {
                z += Chain.rest(0, joint).trans[2];
                if Chain.in_level(0, joint, level) {
                    all.push(identity_qts(0.0, 0.0, z));
                }
            }
            all.extend((0..worn).map(|_| identity_qts(3.0, 0.0, 0.0)));
            all
        };
        // By number these are nearer to level 1 (109), or belong to nobody.
        assert_eq!(recorded_level(&Chain, &person(0, 85), 0), Some((0, false)));
        assert_eq!(recorded_level(&Chain, &person(0, 40), 0), Some((0, false)));
        assert_eq!(recorded_level(&Chain, &person(1, 95), 0), Some((1, false)));
        // The number fits: the clothes are the same.
        assert_eq!(recorded_level(&Chain, &person(0, 100), 1), Some((0, true)));
        assert_eq!(recorded_level(&Chain, &person(1, 90), 0), Some((1, true)));
    }

    #[test]
    fn other_clothes_keep_the_body_and_a_strange_recording_is_left_out() {
        let level = |m: usize, live| {
            let any: Vec<BoneQts> = (0..m).map(|z| identity_qts(0.0, 0.0, z as f32)).collect();
            recorded_level(&Joints, &any, live)
        };
        assert_eq!(level(7, 1), Some((0, true)));
        assert_eq!(level(3, 0), Some((1, true)));
        assert_eq!(level(9, 0), Some((0, false)));
        assert_eq!(level(200, 0), None);
        // Nine recorded joints: six of the body, three of clothes the double does not wear.
        let recorded: Vec<BoneQts> = (0..9).map(|z| identity_qts(0.0, 0.0, z as f32)).collect();
        let remap = [0i16, 1, 2, 3, 4, 5, 6];
        let parent = [-1i16, 0, 1, 1, 3, 4, 4];
        let mut raw = vec![0u8; 15 * QTS_STRIDE_BYTES];
        assert_eq!(
            apply_across_levels(&mut raw, 7, &remap, &parent, &recorded, 0, &Joints, &[]),
            7
        );
        assert_eq!(entry(&raw, 7, 5), 5.0);
        assert_eq!(entry(&raw, 7, 6), 4.5, "the worn joint hangs on the hand");
        let strange = vec![identity_qts(0.0, 0.0, 0.0); 200];
        assert_eq!(
            apply_across_levels(&mut raw, 7, &remap, &parent, &strange, 0, &Joints, &[]),
            0
        );
    }

    #[test]
    fn per_person_pairing_is_built_once_until_lengths_change() {
        // Two descriptors: body (2 joints) + worn sleeve (3 joints), total N = 5.
        let mut body_recs = vec![0u8; 2 * BONE_RECORD_STRIDE];
        let mut worn_recs = vec![0u8; 3 * BONE_RECORD_STRIDE];
        let put_rec = |buf: &mut [u8], idx: usize, q: BoneQts, mask: u32| {
            let off = idx * BONE_RECORD_STRIDE;
            unsafe {
                (buf.as_mut_ptr().add(off) as *mut BoneQts).write_unaligned(q);
            }
            buf[off + BONE_RECORD_LEVEL_MASK_OFF..off + BONE_RECORD_LEVEL_MASK_OFF + 4]
                .copy_from_slice(&mask.to_le_bytes());
        };
        // Both joints in level 0 (`0x4000`); body joint 0 also in level 1 (`0x8000`).
        put_rec(&mut body_recs, 0, identity_qts(0.0, 0.0, 1.5), 0xC000);
        put_rec(&mut body_recs, 1, identity_qts(0.0, 0.0, -0.6), 0x4000);
        put_rec(&mut worn_recs, 0, identity_qts(0.0, 0.0, 0.0), 0x4000);
        put_rec(&mut worn_recs, 1, identity_qts(0.02, 0.0, -0.6), 0x4000);
        put_rec(&mut worn_recs, 2, identity_qts(0.0, 0.0, 0.05), 0x4000);

        let body_parents: Vec<i16> = vec![-1, 0];
        let worn_parents: Vec<i16> = vec![0, 2, 0];

        let mut body_desc = vec![0u8; 0x80];
        body_desc[DESC_RECORDS_OFF..DESC_RECORDS_OFF + 8]
            .copy_from_slice(&(body_recs.as_ptr() as u64).to_le_bytes());
        body_desc[DESC_PARENTS_OFF..DESC_PARENTS_OFF + 8]
            .copy_from_slice(&(body_parents.as_ptr() as u64).to_le_bytes());
        body_desc[DESC_BONE_COUNT_OFF..DESC_BONE_COUNT_OFF + 2]
            .copy_from_slice(&(2i16).to_le_bytes());
        body_desc[DESC_LEVEL_COUNTS_OFF..DESC_LEVEL_COUNTS_OFF + 2]
            .copy_from_slice(&(2u16).to_le_bytes());
        body_desc[DESC_LEVEL_COUNTS_OFF + 2..DESC_LEVEL_COUNTS_OFF + 4]
            .copy_from_slice(&(1u16).to_le_bytes());

        let mut worn_desc = vec![0u8; 0x80];
        worn_desc[DESC_RECORDS_OFF..DESC_RECORDS_OFF + 8]
            .copy_from_slice(&(worn_recs.as_ptr() as u64).to_le_bytes());
        worn_desc[DESC_BONE_COUNT_OFF..DESC_BONE_COUNT_OFF + 2]
            .copy_from_slice(&(3i16).to_le_bytes());
        worn_desc[DESC_LEVEL_COUNTS_OFF..DESC_LEVEL_COUNTS_OFF + 2]
            .copy_from_slice(&(3u16).to_le_bytes());

        let mut skel = SyntheticSkeleton::new(5, 5);
        skel.header[SKEL_DESC_COUNT_OFF..SKEL_DESC_COUNT_OFF + 4]
            .copy_from_slice(&2u32.to_le_bytes());
        skel.header[SKEL_DESCS_OFF..SKEL_DESCS_OFF + 8]
            .copy_from_slice(&(body_desc.as_ptr() as u64).to_le_bytes());
        skel.header[SKEL_DESCS_OFF + 8..SKEL_DESCS_OFF + 16]
            .copy_from_slice(&(worn_desc.as_ptr() as u64).to_le_bytes());
        skel.header[SKEL_BODY_JOINTS_OFF..SKEL_BODY_JOINTS_OFF + 4]
            .copy_from_slice(&2u32.to_le_bytes());
        skel.header[SKEL_WORN_PARENTS_OFF..SKEL_WORN_PARENTS_OFF + 8]
            .copy_from_slice(&(worn_parents.as_ptr() as u64).to_le_bytes());

        // Recorded pose has 3 bones (body 2 + 1 worn != live 5).
        let recorded = [
            identity_qts(0.0, 0.0, 1.5),
            BoneQts {
                quat: [0.0, 1.0, 0.0, 0.0],
                ..identity_qts(0.0, 0.0, 2.1)
            },
            identity_qts(9.0, 9.0, 9.0),
        ];

        let rcu = PoseRcu::new();
        let ov = [OverrideTarget {
            puppet_id: 42,
            skel_ptr: skel.ptr(),
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
            bones: &recorded,
            is_probe_puppet: false,
        }];
        assert!(rcu.publish(&[], &ov));

        // Multiple pose hook calls and multiple frame republishes build pairing only once.
        for _ in 0..4 {
            assert!(unsafe { handle_pose_finalizer(&rcu, skel.ptr(), |_| {}) });
            assert!(unsafe { pose_the_pieces(&rcu, skel.ptr()) });
            assert!(rcu.publish(&[], &ov));
        }
        let slot = rcu.acquire_read().data().overrides[0].pairing_slot as usize;
        let pairing = rcu.override_pairing(slot).unwrap();
        assert_eq!(pairing.rebuilds.load(Ordering::Relaxed), 1);

        // Changing live mapped length (`mapped_m`: 5 -> 4) rebuilds once, then caches again.
        let mut skel_lod = SyntheticSkeleton::new(5, 4);
        skel_lod.header[SKEL_DESC_COUNT_OFF..SKEL_DESC_COUNT_OFF + 4]
            .copy_from_slice(&2u32.to_le_bytes());
        skel_lod.header[SKEL_DESCS_OFF..SKEL_DESCS_OFF + 8]
            .copy_from_slice(&(body_desc.as_ptr() as u64).to_le_bytes());
        skel_lod.header[SKEL_DESCS_OFF + 8..SKEL_DESCS_OFF + 16]
            .copy_from_slice(&(worn_desc.as_ptr() as u64).to_le_bytes());
        skel_lod.header[SKEL_BODY_JOINTS_OFF..SKEL_BODY_JOINTS_OFF + 4]
            .copy_from_slice(&2u32.to_le_bytes());
        skel_lod.header[SKEL_WORN_PARENTS_OFF..SKEL_WORN_PARENTS_OFF + 8]
            .copy_from_slice(&(worn_parents.as_ptr() as u64).to_le_bytes());
        let ov2 = [OverrideTarget {
            puppet_id: 42,
            skel_ptr: skel_lod.ptr(),
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
            bones: &recorded,
            is_probe_puppet: false,
        }];
        assert!(rcu.publish(&[], &ov2));
        for _ in 0..3 {
            assert!(unsafe { handle_pose_finalizer(&rcu, skel_lod.ptr(), |_| {}) });
        }
        assert_eq!(pairing.rebuilds.load(Ordering::Relaxed), 2);

        rcu.clear_overrides_and_sync();
        assert!(pairing.slots.read().unwrap().iter().all(|s| s.on_body.is_empty()));
    }

    #[test]
    fn live_joints_rejects_mismatched_totals_or_split_and_bounds_described_parent() {
        let body_recs = vec![0u8; 2 * BONE_RECORD_STRIDE];
        let worn_recs = vec![0u8; 2 * BONE_RECORD_STRIDE];
        let body_parents: Vec<i16> = vec![-1, 0];
        let worn_parents: Vec<i16> = vec![1, 2];

        let mut body_desc = vec![0u8; 0x80];
        body_desc[DESC_RECORDS_OFF..DESC_RECORDS_OFF + 8]
            .copy_from_slice(&(body_recs.as_ptr() as u64).to_le_bytes());
        body_desc[DESC_PARENTS_OFF..DESC_PARENTS_OFF + 8]
            .copy_from_slice(&(body_parents.as_ptr() as u64).to_le_bytes());
        body_desc[DESC_BONE_COUNT_OFF..DESC_BONE_COUNT_OFF + 2]
            .copy_from_slice(&(2i16).to_le_bytes());

        let mut worn_desc = vec![0u8; 0x80];
        worn_desc[DESC_RECORDS_OFF..DESC_RECORDS_OFF + 8]
            .copy_from_slice(&(worn_recs.as_ptr() as u64).to_le_bytes());
        worn_desc[DESC_BONE_COUNT_OFF..DESC_BONE_COUNT_OFF + 2]
            .copy_from_slice(&(2i16).to_le_bytes());

        let mut skel = SyntheticSkeleton::new(4, 4);
        skel.header[SKEL_DESC_COUNT_OFF..SKEL_DESC_COUNT_OFF + 4]
            .copy_from_slice(&2u32.to_le_bytes());
        skel.header[SKEL_DESCS_OFF..SKEL_DESCS_OFF + 8]
            .copy_from_slice(&(body_desc.as_ptr() as u64).to_le_bytes());
        skel.header[SKEL_DESCS_OFF + 8..SKEL_DESCS_OFF + 16]
            .copy_from_slice(&(worn_desc.as_ptr() as u64).to_le_bytes());
        skel.header[SKEL_WORN_PARENTS_OFF..SKEL_WORN_PARENTS_OFF + 8]
            .copy_from_slice(&(worn_parents.as_ptr() as u64).to_le_bytes());

        // Split mismatch (`SKEL_BODY_JOINTS_OFF = 3 != body joints 2`): refused.
        skel.header[SKEL_BODY_JOINTS_OFF..SKEL_BODY_JOINTS_OFF + 4]
            .copy_from_slice(&3u32.to_le_bytes());
        let hdr = unsafe { read_skeleton_header(skel.ptr()) }.unwrap();
        assert!(unsafe { LiveJoints::of(&hdr) }.is_none());

        // Matching split (`2`) and matching sum (`2 + 2 == 4`): accepted and bounded.
        skel.header[SKEL_BODY_JOINTS_OFF..SKEL_BODY_JOINTS_OFF + 4]
            .copy_from_slice(&2u32.to_le_bytes());
        let live = unsafe { LiveJoints::of(&hdr) }.expect("valid skeleton");
        assert_eq!(live.described_parent(0), Some(-1));
        assert_eq!(live.described_parent(1), Some(0));
        assert_eq!(live.described_parent(2), Some(1));
        assert_eq!(live.described_parent(3), Some(2));
        assert_eq!(live.described_parent(4), None);

        // Sum mismatch (`2 + 3 == 5 != total_n 4`): refused before indexing worn parents.
        worn_desc[DESC_BONE_COUNT_OFF..DESC_BONE_COUNT_OFF + 2]
            .copy_from_slice(&(3i16).to_le_bytes());
        assert!(unsafe { LiveJoints::of(&hdr) }.is_none());
    }

    #[test]
    fn cloth_pin_arms_warp_reset_bit_only_for_active_puppets_and_preserves_other_bits() {
        let rcu = PoseRcu::new();
        let puppet = SyntheticSkeleton::new(2, 2);
        let bones = vec![identity_qts(0.0, 0.0, 0.0); 2];
        let ov = [OverrideTarget {
            puppet_id: 0x56_01,
            skel_ptr: puppet.ptr(),
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
            bones: &bones,
            is_probe_puppet: false,
        }];
        let mut holder = [0u64; 9];
        holder[HOLDER_SKELETON_OFF / 8] = puppet.ptr() as u64;
        let mut creature = [0u64; 17];
        creature[CREATURE_HOLDER_OFF / 8] = holder.as_ptr() as u64;
        let mut tree = [0u64; 32];
        tree[TREE_CREATURE_OFF / 8] = creature.as_ptr() as u64;
        let tree_bytes = tree.as_mut_ptr() as *mut u8;
        unsafe { *tree_bytes.add(TREE_KIND_OFF) = TREE_KIND_CLOTH };
        let mut piece = [0u64; 0x48];
        let piece_ptr = piece.as_mut_ptr() as usize;
        let piece_bytes = piece.as_mut_ptr() as *mut u8;
        unsafe { *piece_bytes.add(PIECE_RESET_FLAGS_OFF) = 0x05 };
        let transform_dummy = [0u64; 8];
        let mut job = [0u64; 12];
        job[LOOSE_JOB_TREE_OFF / 8] = tree.as_ptr() as u64;
        job[LOOSE_JOB_PIECE_OFF / 8] = piece_ptr as u64;
        job[LOOSE_JOB_STEP_OFF / 8] = u64::from(0.016f32.to_bits());
        let job_ptr = job.as_mut_ptr() as usize;
        let flags = || unsafe { natives::read_u8(piece_ptr + PIECE_RESET_FLAGS_OFF) };
        let step = || f32::from_bits(unsafe { natives::read_u32(job_ptr + LOOSE_JOB_STEP_OFF) });

        // Not a host-owned puppet: untouched.
        piece[PIECE_TRANSFORM_OFF / 8] = transform_dummy.as_ptr() as u64;
        assert_eq!(unsafe { pin_loose_job(&rcu, job_ptr, true) }, None);
        assert_eq!(flags(), 0x05);
        assert_eq!(step(), 0.016);

        // Publish puppet override, but piece has null transform (`[piece + 0x60] == 0`): skipped.
        assert!(rcu.publish(&[], &ov));
        piece[PIECE_TRANSFORM_OFF / 8] = 0;
        assert_eq!(unsafe { pin_loose_job(&rcu, job_ptr, true) }, None);
        assert_eq!(flags(), 0x05);

        // Active cloth piece: sets bit `0x10`, preserves `0x05`, leaves `dt` untouched.
        piece[PIECE_TRANSFORM_OFF / 8] = transform_dummy.as_ptr() as u64;
        assert_eq!(
            unsafe { pin_loose_job(&rcu, job_ptr, true) },
            Some((TREE_KIND_CLOTH, 0x05, 0))
        );
        assert_eq!(flags(), 0x05 | PIECE_RESET_WARP_BIT);
        assert_eq!(step(), 0.016);

        // Paused cloth piece (`dt == 0.0`): keeps `dt == 0.0` (0x42a5cf0 still runs 0x54d0b90).
        job[LOOSE_JOB_STEP_OFF / 8] = u64::from(0.0f32.to_bits());
        unsafe { *piece_bytes.add(PIECE_RESET_FLAGS_OFF) = 0x02 };
        assert_eq!(
            unsafe { pin_loose_job(&rcu, job_ptr, true) },
            Some((TREE_KIND_CLOTH, 0x02, 0))
        );
        assert_eq!(flags(), 0x02 | PIECE_RESET_WARP_BIT);
        assert_eq!(step(), 0.0);
    }

    #[test]
    fn cloth_pin_bumps_zero_step_only_on_strand_hair_trees() {
        let rcu = PoseRcu::new();
        let puppet = SyntheticSkeleton::new(2, 2);
        let bones = vec![identity_qts(0.0, 0.0, 0.0); 2];
        let ov = [OverrideTarget {
            puppet_id: 0x56_02,
            skel_ptr: puppet.ptr(),
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
            bones: &bones,
            is_probe_puppet: false,
        }];
        assert!(rcu.publish(&[], &ov));
        let mut holder = [0u64; 9];
        holder[HOLDER_SKELETON_OFF / 8] = puppet.ptr() as u64;
        let mut creature = [0u64; 17];
        creature[CREATURE_HOLDER_OFF / 8] = holder.as_ptr() as u64;
        let mut tree = [0u64; 32];
        tree[TREE_CREATURE_OFF / 8] = creature.as_ptr() as u64;
        let tree_bytes = tree.as_mut_ptr() as *mut u8;
        unsafe { *tree_bytes.add(TREE_KIND_OFF) = 1 }; // non-cloth (strand hair)
        let mut piece = [0u64; 0x48];
        let piece_ptr = piece.as_mut_ptr() as usize;
        let transform_dummy = [0u64; 8];
        piece[PIECE_TRANSFORM_OFF / 8] = transform_dummy.as_ptr() as u64;
        let mut job = [0u64; 12];
        job[LOOSE_JOB_TREE_OFF / 8] = tree.as_ptr() as u64;
        job[LOOSE_JOB_PIECE_OFF / 8] = piece_ptr as u64;
        job[LOOSE_JOB_STEP_OFF / 8] = u64::from(0.0f32.to_bits());
        let job_ptr = job.as_mut_ptr() as usize;
        let step = || f32::from_bits(unsafe { natives::read_u32(job_ptr + LOOSE_JOB_STEP_OFF) });
        let flags = || unsafe { natives::read_u8(piece_ptr + PIECE_RESET_FLAGS_OFF) };

        // Paused strand-hair job (`dt = 0.0`): bumped to `PIN_MIN_STRAND_STEP` so `0x5088883`
        // does not skip `0x1d5b00` / `0x428f7a0`.
        assert_eq!(unsafe { pin_loose_job(&rcu, job_ptr, true) }, Some((1, 0, 0)));
        assert_eq!(flags(), PIECE_RESET_WARP_BIT);
        assert_eq!(step(), PIN_MIN_STRAND_STEP);

        // Playing strand-hair job (`dt = 0.033`): normal `dt` preserved.
        job[LOOSE_JOB_STEP_OFF / 8] = u64::from(0.033f32.to_bits());
        assert_eq!(
            unsafe { pin_loose_job(&rcu, job_ptr, true) },
            Some((1, PIECE_RESET_WARP_BIT, 0))
        );
        assert_eq!(step(), 0.033);
    }

    #[test]
    fn cloth_pin_feeds_frame_when_loose_feeding_was_off() {
        const N: usize = 2;
        let mut records = vec![0u8; N * BONE_RECORD_STRIDE];
        write_qts(&mut records, 0, &identity_qts(0.0, 0.0, 1.0));
        write_qts(&mut records, BONE_RECORD_STRIDE, &identity_qts(0.0, 0.0, 0.5));
        let parents: [i16; N] = [-1, 0];
        let mut desc = vec![0u8; 0x80];
        desc[DESC_RECORDS_OFF..DESC_RECORDS_OFF + 8]
            .copy_from_slice(&(records.as_ptr() as u64).to_le_bytes());
        desc[DESC_PARENTS_OFF..DESC_PARENTS_OFF + 8]
            .copy_from_slice(&(parents.as_ptr() as u64).to_le_bytes());
        desc[DESC_BONE_COUNT_OFF..DESC_BONE_COUNT_OFF + 2]
            .copy_from_slice(&(N as i16).to_le_bytes());

        let mut puppet = SyntheticSkeleton::new(N, N);
        puppet.header[SKEL_DESC_COUNT_OFF..SKEL_DESC_COUNT_OFF + 4]
            .copy_from_slice(&1u32.to_le_bytes());
        puppet.header[SKEL_DESCS_OFF..SKEL_DESCS_OFF + 8]
            .copy_from_slice(&(desc.as_ptr() as u64).to_le_bytes());
        puppet.header[SKEL_BODY_JOINTS_OFF..SKEL_BODY_JOINTS_OFF + 4]
            .copy_from_slice(&(N as u32).to_le_bytes());
        write_qts(&mut puppet.data, qts_root_offset(N), &IDENTITY_QTS);

        let bones = [identity_qts(0.0, 0.35, 1.0), identity_qts(0.0, 0.35, 1.5)];
        let rcu = PoseRcu::new();
        let ov = [OverrideTarget {
            puppet_id: 0x56_03,
            skel_ptr: puppet.ptr(),
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
            bones: &bones,
            is_probe_puppet: false,
        }];
        assert!(rcu.publish(&[], &ov));

        #[repr(C, align(16))]
        struct Values([[f32; 4]; 6]);
        let mut values = Values([[0.0; 4]; 6]);
        let mut layout = vec![0u16; 16 + 6 * N];
        for j in 0..N {
            let place = &mut layout[16 + 6 * j..];
            for kind in 0..3 {
                place[kind] = ((3 * j + kind) * 4) as u16;
            }
            place[3] = parents[j] as u16 & FRAME_PARENT_MASK;
        }
        let mut holder = [0u64; 9];
        holder[HOLDER_SKELETON_OFF / 8] = puppet.ptr() as u64;
        let mut creature = [0u64; 17];
        creature[CREATURE_HOLDER_OFF / 8] = holder.as_ptr() as u64;
        let mut tree = [0u64; 32];
        tree[TREE_CREATURE_OFF / 8] = creature.as_ptr() as u64;
        tree[TREE_LAYOUT_OFF / 8] = layout.as_ptr() as u64;
        let tree_bytes = tree.as_mut_ptr() as *mut u8;
        unsafe { *tree_bytes.add(TREE_KIND_OFF) = TREE_KIND_CLOTH };
        let mut piece = [0u64; 0x48];
        let transform_dummy = [0u64; 8];
        piece[PIECE_TRANSFORM_OFF / 8] = transform_dummy.as_ptr() as u64;
        let mut job = [0u64; 12];
        job[POSE_JOB_VALUES_OFF / 8] = values.0.as_mut_ptr() as u64;
        job[LOOSE_JOB_TREE_OFF / 8] = tree.as_ptr() as u64;
        job[LOOSE_JOB_PIECE_OFF / 8] = piece.as_ptr() as u64;
        job[LOOSE_JOB_STEP_OFF / 8] = u64::from(0.016f32.to_bits());

        let (kind, prev, fed) =
            unsafe { pin_loose_job(&rcu, job.as_mut_ptr() as usize, false) }.expect("pinned");
        assert_eq!((kind, prev), (TREE_KIND_CLOTH, 0));
        assert!(fed > 0);
        let flags = unsafe { natives::read_u8(piece.as_ptr() as usize + PIECE_RESET_FLAGS_OFF) };
        assert_eq!(flags, PIECE_RESET_WARP_BIT);
        let got = unsafe { std::ptr::read_volatile(&values.0) };
        assert!((got[0][1] - 0.35).abs() < 1e-5, "{got:?}");
    }

    #[test]
    fn loose_job_uses_identity_root_when_skeleton_root_offset_is_nonzero() {
        const N: usize = 3;
        let turned = |deg: f32, x: f32, y: f32, z: f32| {
            let half = deg.to_radians() * 0.5;
            BoneQts {
                quat: [0.0, 0.0, half.sin(), half.cos()],
                ..identity_qts(x, y, z)
            }
        };
        let rest = [
            identity_qts(0.0, 0.0, 1.0),
            identity_qts(0.0, 0.0, 0.4),
            identity_qts(0.0, 0.0, 0.3),
        ];
        let mut records = vec![0u8; N * BONE_RECORD_STRIDE];
        for (j, q) in rest.iter().enumerate() {
            write_qts(&mut records, j * BONE_RECORD_STRIDE, q);
            records[j * BONE_RECORD_STRIDE + BONE_RECORD_LEVEL_MASK_OFF
                ..j * BONE_RECORD_STRIDE + BONE_RECORD_LEVEL_MASK_OFF + 4]
                .copy_from_slice(&0x4000u32.to_le_bytes());
        }
        let parents: [i16; N] = [-1, 0, 1];
        let mut desc = vec![0u8; 0x80];
        desc[DESC_RECORDS_OFF..DESC_RECORDS_OFF + 8]
            .copy_from_slice(&(records.as_ptr() as u64).to_le_bytes());
        desc[DESC_PARENTS_OFF..DESC_PARENTS_OFF + 8]
            .copy_from_slice(&(parents.as_ptr() as u64).to_le_bytes());
        desc[DESC_BONE_COUNT_OFF..DESC_BONE_COUNT_OFF + 2]
            .copy_from_slice(&(N as i16).to_le_bytes());
        desc[DESC_LEVEL_COUNTS_OFF..DESC_LEVEL_COUNTS_OFF + 2]
            .copy_from_slice(&(N as u16).to_le_bytes());

        let mut puppet = SyntheticSkeleton::new(N, N);
        puppet.header[SKEL_DESC_COUNT_OFF..SKEL_DESC_COUNT_OFF + 4]
            .copy_from_slice(&1u32.to_le_bytes());
        puppet.header[SKEL_DESCS_OFF..SKEL_DESCS_OFF + 8]
            .copy_from_slice(&(desc.as_ptr() as u64).to_le_bytes());
        puppet.header[SKEL_BODY_JOINTS_OFF..SKEL_BODY_JOINTS_OFF + 4]
            .copy_from_slice(&(N as u32).to_le_bytes());
        // Non-identity skeleton root offset: `0x48ab040` multiplies root bones below this,
        // whereas `0x4de9070` (`0x48b0590`) always starts from `IDENTITY_QTS`.
        let skel_root = turned(30.0, 0.4, -0.3, 0.2);
        write_qts(&mut puppet.data, qts_root_offset(N), &skel_root);

        let recorded = [
            turned(15.0, 0.1, 0.25, 0.9),
            turned(45.0, 0.2, 0.35, 1.3),
            turned(-25.0, 0.3, 0.50, 1.6),
        ];
        let rcu = PoseRcu::new();
        let ov = [OverrideTarget {
            puppet_id: 0x54_01,
            skel_ptr: puppet.ptr(),
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
            bones: &recorded,
            is_probe_puppet: false,
        }];
        assert!(rcu.publish(&[], &ov));

        #[repr(C, align(16))]
        struct Values([[f32; 4]; 3 * N]);
        let mut values = Values([[0.0; 4]; 3 * N]);
        let mut layout = vec![0u16; 16 + 6 * N];
        for j in 0..N {
            let place = &mut layout[16 + 6 * j..];
            for kind in 0..3 {
                place[kind] = ((3 * j + kind) * 4) as u16;
            }
            place[3] = parents[j] as u16 & FRAME_PARENT_MASK;
        }
        let sum_from = |vals: &[[f32; 4]], start_root: BoneQts| {
            let mut stands: Vec<BoneQts> = Vec::new();
            for j in 0..N {
                let local = BoneQts {
                    trans: [vals[3 * j][0], vals[3 * j][1], vals[3 * j][2]],
                    quat: vals[3 * j + 1],
                    scale: [vals[3 * j + 2][0], vals[3 * j + 2][1], vals[3 * j + 2][2]],
                    ..IDENTITY_QTS
                };
                let up = usize::try_from(parents[j]).map_or(start_root, |p| stands[p]);
                stands.push(below_parent(&up, &local));
            }
            stands
        };
        let max_err = |stands: &[BoneQts]| {
            stands
                .iter()
                .zip(&recorded)
                .map(|(a, b)| {
                    let d = (0..3)
                        .map(|k| (a.trans[k] - b.trans[k]).powi(2))
                        .sum::<f32>()
                        .sqrt();
                    d.max(quat_angle_deg(a.quat, b.quat) / 100.0)
                })
                .fold(0.0f32, f32::max)
        };

        let mut holder = [0u64; 9];
        holder[HOLDER_SKELETON_OFF / 8] = puppet.ptr() as u64;
        let mut creature = [0u64; 17];
        creature[CREATURE_HOLDER_OFF / 8] = holder.as_ptr() as u64;
        let mut tree = [0u64; 32];
        tree[TREE_CREATURE_OFF / 8] = creature.as_ptr() as u64;
        tree[TREE_LAYOUT_OFF / 8] = layout.as_ptr() as u64;
        let mut job = [0u64; 12];
        job[POSE_JOB_VALUES_OFF / 8] = values.0.as_mut_ptr() as u64;
        job[LOOSE_JOB_TREE_OFF / 8] = tree.as_ptr() as u64;

        // Legacy (`BY_TITLE=0`) loose feed: `0x4de9070` accumulates from `IDENTITY_QTS`.
        assert!(unsafe { pose_loose_job(&rcu, job.as_ptr() as usize) } > 0);
        let fed_legacy = unsafe { std::ptr::read_volatile(&values.0) };
        assert!(max_err(&sum_from(&fed_legacy, IDENTITY_QTS)) < 1e-3);

        // `BY_TITLE=1` loose feed also uses `IDENTITY_QTS`.
        values.0 = [[0.0; 4]; 3 * N];
        let loose_res = unsafe {
            pose_loose_job_inner(&rcu, job.as_ptr() as usize, true, false, 0, 0)
        };
        assert!(loose_res.title_fed && loose_res.fed > 0);
        let fed_title = unsafe { std::ptr::read_volatile(&values.0) };
        assert!(max_err(&sum_from(&fed_title, IDENTITY_QTS)) < 1e-3);

        // Composer feed (`0x48ab040`) still divides out `qts_root_offset(m)` so accumulating from
        // `skel_root` yields the exact same recorded pose.
        let places_ptr = unsafe { layout.as_ptr().add(LAYOUT_PLACES_OFF / 2) as usize };
        assert!(
            unsafe {
                give_the_title_inner(
                    &rcu,
                    puppet.ptr(),
                    0,
                    values.0.as_mut_ptr() as usize,
                    places_ptr,
                    TitleFeed::Composer { bank_1: true },
                    true,
                )
            }
            .is_some()
        );
        let fed_comp = unsafe { std::ptr::read_volatile(&values.0) };
        assert!(max_err(&sum_from(&fed_comp, skel_root)) < 1e-3);
        assert!(max_err(&sum_from(&fed_comp, IDENTITY_QTS)) > 0.3);
    }

    #[test]
    fn by_title_takes_recorded_clothes_and_keeps_simulated_ones_only_when_asked() {
        // Two descriptors: body (2 joints: hip, shoulder) + worn (2 joints: shirt, hem).
        const N: usize = 4;
        let turned = |deg: f32, x: f32, y: f32, z: f32| {
            let half = deg.to_radians() * 0.5;
            BoneQts {
                quat: [half.sin(), 0.0, 0.0, half.cos()],
                ..identity_qts(x, y, z)
            }
        };
        let mut body_recs = vec![0u8; 2 * BONE_RECORD_STRIDE];
        let mut worn_recs = vec![0u8; 2 * BONE_RECORD_STRIDE];
        let put_rec = |buf: &mut [u8], idx: usize, q: BoneQts| {
            let off = idx * BONE_RECORD_STRIDE;
            write_qts(buf, off, &q);
            buf[off + BONE_RECORD_LEVEL_MASK_OFF..off + BONE_RECORD_LEVEL_MASK_OFF + 4]
                .copy_from_slice(&0x4000u32.to_le_bytes());
        };
        put_rec(&mut body_recs, 0, identity_qts(0.0, 0.0, 1.0));
        put_rec(&mut body_recs, 1, identity_qts(0.0, 0.0, 0.5));
        put_rec(&mut worn_recs, 0, identity_qts(0.0, 0.0, -0.1));
        put_rec(&mut worn_recs, 1, identity_qts(0.0, 0.0, -0.2));

        let body_parents: [i16; 2] = [-1, 0];
        let worn_parents: [i16; 2] = [1, 2];
        let all_parents: [i16; N] = [-1, 0, 1, 2];

        let mut body_desc = vec![0u8; 0x80];
        body_desc[DESC_RECORDS_OFF..DESC_RECORDS_OFF + 8]
            .copy_from_slice(&(body_recs.as_ptr() as u64).to_le_bytes());
        body_desc[DESC_PARENTS_OFF..DESC_PARENTS_OFF + 8]
            .copy_from_slice(&(body_parents.as_ptr() as u64).to_le_bytes());
        body_desc[DESC_BONE_COUNT_OFF..DESC_BONE_COUNT_OFF + 2]
            .copy_from_slice(&2i16.to_le_bytes());
        body_desc[DESC_LEVEL_COUNTS_OFF..DESC_LEVEL_COUNTS_OFF + 2]
            .copy_from_slice(&2u16.to_le_bytes());

        let mut worn_desc = vec![0u8; 0x80];
        worn_desc[DESC_RECORDS_OFF..DESC_RECORDS_OFF + 8]
            .copy_from_slice(&(worn_recs.as_ptr() as u64).to_le_bytes());
        worn_desc[DESC_BONE_COUNT_OFF..DESC_BONE_COUNT_OFF + 2]
            .copy_from_slice(&2i16.to_le_bytes());
        worn_desc[DESC_LEVEL_COUNTS_OFF..DESC_LEVEL_COUNTS_OFF + 2]
            .copy_from_slice(&2u16.to_le_bytes());

        let mut puppet = SyntheticSkeleton::new(N, N);
        puppet.header[SKEL_DESC_COUNT_OFF..SKEL_DESC_COUNT_OFF + 4]
            .copy_from_slice(&2u32.to_le_bytes());
        puppet.header[SKEL_DESCS_OFF..SKEL_DESCS_OFF + 8]
            .copy_from_slice(&(body_desc.as_ptr() as u64).to_le_bytes());
        puppet.header[SKEL_DESCS_OFF + 8..SKEL_DESCS_OFF + 16]
            .copy_from_slice(&(worn_desc.as_ptr() as u64).to_le_bytes());
        puppet.header[SKEL_BODY_JOINTS_OFF..SKEL_BODY_JOINTS_OFF + 4]
            .copy_from_slice(&2u32.to_le_bytes());
        puppet.header[SKEL_WORN_PARENTS_OFF..SKEL_WORN_PARENTS_OFF + 8]
            .copy_from_slice(&(worn_parents.as_ptr() as u64).to_le_bytes());
        let skel_root = turned(20.0, 0.25, -0.15, 0.1);
        write_qts(&mut puppet.data, qts_root_offset(N), &skel_root);

        // `same_lists == true` (all 4 joints recorded).
        let recorded = [
            turned(10.0, 0.0, 0.3, 1.0),
            turned(15.0, 0.0, 0.35, 1.5),
            turned(15.0, 0.0, 0.35, 1.4),
            turned(15.0, 0.0, 0.35, 1.2),
        ];
        let rcu = PoseRcu::new();
        let ov = [OverrideTarget {
            puppet_id: 0x54_02,
            skel_ptr: puppet.ptr(),
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
            bones: &recorded,
            is_probe_puppet: false,
        }];
        assert!(rcu.publish(&[], &ov));

        #[repr(C, align(16))]
        struct Values([[f32; 4]; 3 * N]);
        let mut values = Values([[0.0; 4]; 3 * N]);
        let mut layout = vec![0u16; 16 + 6 * N];
        for j in 0..N {
            let place = &mut layout[16 + 6 * j..];
            for kind in 0..3 {
                place[kind] = ((3 * j + kind) * 4) as u16;
            }
            place[3] = all_parents[j] as u16 & FRAME_PARENT_MASK;
        }
        let places_ptr = unsafe { layout.as_ptr().add(LAYOUT_PLACES_OFF / 2) as usize };
        let values_ptr = values.0.as_mut_ptr() as usize;

        let mut holder = [0u64; 9];
        holder[HOLDER_SKELETON_OFF / 8] = puppet.ptr() as u64;
        let mut creature = [0u64; 17];
        creature[CREATURE_HOLDER_OFF / 8] = holder.as_ptr() as u64;
        let mut tree = [0u64; 32];
        tree[TREE_CREATURE_OFF / 8] = creature.as_ptr() as u64;
        tree[TREE_LAYOUT_OFF / 8] = layout.as_ptr() as u64;
        // Path B (`tree_kind != 4`): writes simulated worn bones into `[job + 0x28]`.
        unsafe { *(tree.as_mut_ptr() as *mut u8).add(TREE_KIND_OFF) = 1 };

        let mut loose_job = [0u64; 12];
        loose_job[POSE_JOB_VALUES_OFF / 8] = values_ptr as u64;
        loose_job[LOOSE_JOB_TREE_OFF / 8] = tree.as_ptr() as u64;
        let layout_at = [layout.as_ptr() as u64; 2];
        let mut swing_job = [0u64; 11];
        swing_job[POSE_JOB_VALUES_OFF / 8] = values_ptr as u64;
        swing_job[SWING_JOB_HOLDER_OFF / 8] = holder.as_ptr() as u64;
        swing_job[SWING_JOB_LAYOUT_OFF / 8] = layout_at.as_ptr() as u64;
        let mut comp_job = [0u64; 10];
        comp_job[POSE_JOB_VALUES_OFF / 8] = values_ptr as u64;
        comp_job[POSE_JOB_SKEL_OFF / 8] = puppet.ptr() as u64;
        comp_job[POSE_JOB_PLACES_OFF / 8] = places_ptr as u64;

        // What players get: what the title's steps made of the shirt goes, the recorded one is worn.
        let local_shirt = seen_from_parent(&recorded[1], &recorded[2]).unwrap();
        let shirt_off = |v: &[[f32; 4]]| {
            (0..3).map(|k| (v[3 * 2][k] - local_shirt.trans[k]).abs()).fold(0.0f32, f32::max)
        };
        assert!(!KEEP_WORKED.load(Ordering::Relaxed));
        let loose = loose_job.as_ptr() as usize;
        assert!(unsafe { pose_loose_job_inner(&rcu, loose, true, false, 0, 0) }.title_fed);
        values.0[3 * 2] = [0.42, -0.18, 0.05, 0.0];
        unsafe { mark_title_worked_worn(&rcu, puppet.ptr(), values_ptr, WORKED_BY_LOOSE) };
        let mut seen = f32::MAX;
        unsafe {
            handle_composer_job_inner(
                &rcu,
                comp_job.as_ptr() as usize,
                puppet.ptr(),
                FinalizerSource::ComposerFast,
                true,
                |_| {
                    seen = shirt_off(&std::ptr::read_volatile(&values.0));
                    1
                },
            )
        };
        assert!(seen < 1e-4, "{seen}");
        KEEP_WORKED.store(true, Ordering::Relaxed);

        // 1. Loose step runs first, feeds all 4 joints, then mock `0x48b0590` simulates shirt (j=2).
        let res = unsafe {
            pose_loose_job_inner(&rcu, loose_job.as_ptr() as usize, true, false, 0, 0)
        };
        assert!(res.title_fed && res.fed > 0 && res.tree_kind == 1);
        let sim_shirt = turned(25.0, 0.42, -0.18, 0.05);
        values.0[3 * 2] = [sim_shirt.trans[0], sim_shirt.trans[1], sim_shirt.trans[2], 0.0];
        values.0[3 * 2 + 1] = sim_shirt.quat;
        unsafe { mark_title_worked_worn(&rcu, puppet.ptr(), values_ptr, WORKED_BY_LOOSE) };

        // 2. Swing step runs next on the same `values`: must NOT clobber simulated shirt (j=2),
        // then mock `0x48b1350` simulates hem (j=3).
        let (_, swing_target) =
            unsafe { feed_swing_job_inner(&rcu, swing_job.as_ptr() as usize, true, true, false) };
        assert_eq!(swing_target, Some((puppet.ptr(), values_ptr)));
        assert_eq!(values.0[3 * 2][..3], sim_shirt.trans);
        assert_eq!(values.0[3 * 2 + 1], sim_shirt.quat);
        let sim_hem = turned(-30.0, 0.0, 0.11, -0.22);
        values.0[3 * 3] = [sim_hem.trans[0], sim_hem.trans[1], sim_hem.trans[2], 0.0];
        values.0[3 * 3 + 1] = sim_hem.quat;
        unsafe { mark_title_worked_worn(&rcu, puppet.ptr(), values_ptr, WORKED_BY_SWING) };

        // 3. Composer runs on the same `values`: body (j=0,1) refreshed with `skel_root`, worn
        // (j=2,3) kept intact and composed into Bank 2!
        let hdr = unsafe { read_skeleton_header(puppet.ptr()) }.expect("hdr");
        let ret = unsafe {
            handle_composer_job_inner(
                &rcu,
                comp_job.as_ptr() as usize,
                puppet.ptr(),
                FinalizerSource::ComposerFast,
                true,
                |_| {
                    let mut stands = Vec::new();
                    for j in 0..N {
                        let local = BoneQts {
                            trans: [values.0[3 * j][0], values.0[3 * j][1], values.0[3 * j][2]],
                            quat: values.0[3 * j + 1],
                            scale: [
                                values.0[3 * j + 2][0],
                                values.0[3 * j + 2][1],
                                values.0[3 * j + 2][2],
                            ],
                            ..IDENTITY_QTS
                        };
                        let up = usize::try_from(all_parents[j]).map_or(skel_root, |p| stands[p]);
                        let acc = below_parent(&up, &local);
                        stands.push(acc);
                        let b1 = (hdr.data_ptr + qts_bank1_offset(j)) as *mut BoneQts;
                        let b2 = (hdr.data_ptr + qts_bank2_offset(N, j)) as *mut BoneQts;
                        b1.write_unaligned(local);
                        b2.write_unaligned(acc);
                    }
                    1
                },
            )
        };
        assert_eq!(ret, 1);
        // Body joints match recorded pose (< 1 mm).
        for j in 0..2 {
            let got = puppet.read_qts(N + 1 + j);
            let d = (0..3)
                .map(|k| (got.trans[k] - recorded[j].trans[k]).powi(2))
                .sum::<f32>()
                .sqrt();
            assert!(d < 1e-4, "body joint {j} drifted: {d}");
        }
        // Worn joints kept the simulated locals from `0x48b0590` and `0x48b1350`!
        let want_shirt = below_parent(&recorded[1], &sim_shirt);
        let want_hem = below_parent(&want_shirt, &sim_hem);
        for (j, want) in [(2usize, want_shirt), (3usize, want_hem)] {
            let got = puppet.read_qts(N + 1 + j);
            let d = (0..3)
                .map(|k| (got.trans[k] - want.trans[k]).powi(2))
                .sum::<f32>()
                .sqrt();
            assert!(d < 1e-4, "simulated worn joint {j} was clobbered: got={got:?} want={want:?}");
        }

        // 4. Next frame on the SAME recycled `values` pointer: composer cleared the stamp, so clip
        // overwrite + next loose step feeds all 4 joints fresh again.
        values.0 = [[0.0; 4]; 3 * N];
        let res2 = unsafe {
            pose_loose_job_inner(&rcu, loose_job.as_ptr() as usize, true, false, 0, 0)
        };
        assert!(res2.title_fed && res2.fed > 0);
        // Worn joint 2 now reflects `recorded[2]` relative to `recorded[1]` (not 0 or `sim_shirt`).
        let expected_local_2 = seen_from_parent(&recorded[1], &recorded[2]).unwrap();
        assert!((0..3).all(|k| (values.0[3 * 2][k] - expected_local_2.trans[k]).abs() < 1e-4));
        KEEP_WORKED.store(false, Ordering::Relaxed);
    }

    #[test]
    fn loose_job_initializes_null_tree_layout_and_ungates_by_title() {
        static MOCK_LAYOUT: AtomicUsize = AtomicUsize::new(0);
        static INIT_CALLS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn mock_init(tree: usize) -> usize {
            INIT_CALLS.fetch_add(1, Ordering::Relaxed);
            let layout = MOCK_LAYOUT.load(Ordering::Acquire);
            unsafe { ((tree + TREE_LAYOUT_OFF) as *mut u64).write(layout as u64) };
            tree + TREE_LAYOUT_OFF
        }

        const N: usize = 2;
        let mut records = vec![0u8; N * BONE_RECORD_STRIDE];
        for j in 0..N {
            write_qts(&mut records, j * BONE_RECORD_STRIDE, &identity_qts(0.0, 0.0, 0.5));
            records[j * BONE_RECORD_STRIDE + BONE_RECORD_LEVEL_MASK_OFF
                ..j * BONE_RECORD_STRIDE + BONE_RECORD_LEVEL_MASK_OFF + 4]
                .copy_from_slice(&0x4000u32.to_le_bytes());
        }
        let parents: [i16; N] = [-1, 0];
        let mut desc = vec![0u8; 0x80];
        desc[DESC_RECORDS_OFF..DESC_RECORDS_OFF + 8]
            .copy_from_slice(&(records.as_ptr() as u64).to_le_bytes());
        desc[DESC_PARENTS_OFF..DESC_PARENTS_OFF + 8]
            .copy_from_slice(&(parents.as_ptr() as u64).to_le_bytes());
        desc[DESC_BONE_COUNT_OFF..DESC_BONE_COUNT_OFF + 2]
            .copy_from_slice(&(N as i16).to_le_bytes());
        desc[DESC_LEVEL_COUNTS_OFF..DESC_LEVEL_COUNTS_OFF + 2]
            .copy_from_slice(&(N as u16).to_le_bytes());

        let mut puppet = SyntheticSkeleton::new(N, N);
        puppet.header[SKEL_DESC_COUNT_OFF..SKEL_DESC_COUNT_OFF + 4]
            .copy_from_slice(&1u32.to_le_bytes());
        puppet.header[SKEL_DESCS_OFF..SKEL_DESCS_OFF + 8]
            .copy_from_slice(&(desc.as_ptr() as u64).to_le_bytes());
        puppet.header[SKEL_BODY_JOINTS_OFF..SKEL_BODY_JOINTS_OFF + 4]
            .copy_from_slice(&(N as u32).to_le_bytes());
        let stranger = SyntheticSkeleton::new(N, N);

        let bones = [identity_qts(0.0, 0.45, 1.0), identity_qts(0.0, 0.45, 1.5)];
        let rcu = PoseRcu::new();
        let ov = [OverrideTarget {
            puppet_id: 0x54_03,
            skel_ptr: puppet.ptr(),
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
            bones: &bones,
            is_probe_puppet: false,
        }];
        assert!(rcu.publish(&[], &ov));

        #[repr(C, align(16))]
        struct Values([[f32; 4]; 3 * N]);
        let mut values = Values([[0.0; 4]; 3 * N]);
        let mut layout = vec![0u16; 16 + 6 * N];
        for j in 0..N {
            let place = &mut layout[16 + 6 * j..];
            for kind in 0..3 {
                place[kind] = ((3 * j + kind) * 4) as u16;
            }
            place[3] = parents[j] as u16 & FRAME_PARENT_MASK;
        }
        MOCK_LAYOUT.store(layout.as_ptr() as usize, Ordering::Release);
        INIT_CALLS.store(0, Ordering::Release);

        let mut holder = [0u64; 9];
        holder[HOLDER_SKELETON_OFF / 8] = stranger.ptr() as u64;
        let mut creature = [0u64; 17];
        creature[CREATURE_HOLDER_OFF / 8] = holder.as_ptr() as u64;
        let mut tree = [0u64; 32];
        tree[TREE_CREATURE_OFF / 8] = creature.as_ptr() as u64;
        tree[TREE_LAYOUT_OFF / 8] = 0; // Null `[tree + 0x88]` at the door!
        let mut job = [0u64; 12];
        job[POSE_JOB_VALUES_OFF / 8] = values.0.as_mut_ptr() as u64;
        job[LOOSE_JOB_TREE_OFF / 8] = tree.as_ptr() as u64;
        let init_ptr = mock_init as *const () as usize;

        // Stranger with null `[tree + 0x88]` must NEVER invoke the initializer.
        let r0 = unsafe {
            pose_loose_job_inner(&rcu, job.as_ptr() as usize, true, false, init_ptr, 0)
        };
        assert_eq!((r0.fed, INIT_CALLS.load(Ordering::Relaxed)), (0, 0));
        assert_eq!(tree[TREE_LAYOUT_OFF / 8], 0);

        // Recorded puppet with `by_title = true, legacy = false` (ungated from `LOOSE_POSED` /
        // `CLOTHES_SWING`) initializes `[tree + 0x88]` once and feeds the frame.
        unsafe { ((holder.as_mut_ptr() as usize + HOLDER_SKELETON_OFF) as *mut u64).write(puppet.ptr() as u64) };
        let r1 = unsafe {
            pose_loose_job_inner(&rcu, job.as_ptr() as usize, true, false, init_ptr, 0)
        };
        assert!(r1.title_fed && r1.fed > 0);
        assert_eq!(INIT_CALLS.load(Ordering::Relaxed), 1);
        assert_eq!(tree[TREE_LAYOUT_OFF / 8], layout.as_ptr() as u64);
        assert!((values.0[0][1] - 0.45).abs() < 1e-5);

        // A piece that is not worked out: nobody is asked for anything.
        let mut piece = [0u64; 16];
        job[LOOSE_JOB_PIECE_OFF / 8] = piece.as_ptr() as u64;
        let idle = unsafe {
            pose_loose_job_inner(&rcu, job.as_ptr() as usize, true, true, init_ptr, 0)
        };
        assert_eq!((idle.fed, INIT_CALLS.load(Ordering::Relaxed)), (0, 1));
        piece[PIECE_TRANSFORM_OFF / 8] = 1;
        std::hint::black_box(&piece);

        // Places of other clothes, far outside this frame: the title makes them anew first.
        let old = vec![0x7000u16; 16 + 6 * N];
        for by_title in [true, false] {
            let kept = (tree.as_mut_ptr() as usize + TREE_LAYOUT_OFF) as *mut u64;
            unsafe { kept.write(old.as_ptr() as u64) };
            values.0 = [[0.0; 4]; 3 * N];
            let r = unsafe {
                pose_loose_job_inner(&rcu, job.as_ptr() as usize, by_title, true, init_ptr, 0)
            };
            assert!(r.fed > 0 && r.title_fed == by_title);
            assert_eq!(unsafe { kept.read() }, layout.as_ptr() as u64);
        }

        // All switches off (`by_title = false, legacy = false`): leaves `values` untouched.
        values.0 = [[0.0; 4]; 3 * N];
        let r2 = unsafe {
            pose_loose_job_inner(&rcu, job.as_ptr() as usize, false, false, init_ptr, 0)
        };
        assert_eq!((r2.fed, r2.title_fed), (0, false));
        assert_eq!(values.0[0], [0.0; 4]);
    }

    #[test]
    fn a_worker_put_aside_in_the_middle_of_a_pose_is_waited_for() {
        let rcu = PoseRcu::new();
        let bones = [identity_qts(0.0, 0.0, 1.0)];
        let ov = [OverrideTarget {
            puppet_id: 3,
            skel_ptr: 0x1000_0000,
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
            bones: &bones,
            is_probe_puppet: false,
        }];
        assert!(rcu.publish(&[], &ov));
        let done = AtomicBool::new(false);
        std::thread::scope(|s| {
            let guard = rcu.acquire_read();
            let done = &done;
            s.spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(60));
                done.store(true, Ordering::SeqCst);
                drop(guard);
            });
            rcu.drop_overrides_and_sync(|_| true);
            assert!(done.load(Ordering::SeqCst), "the person was deleted under the worker");
        });
        // One that never comes back does not hold the game for ever.
        assert!(rcu.publish(&[], &ov));
        let _lost = rcu.acquire_read();
        let since = std::time::Instant::now();
        rcu.clear_overrides_and_sync();
        assert!(since.elapsed() < WAIT_FOR_WORKERS * 4);
    }

    #[test]
    fn who_is_deleted_leaves_the_others_their_pose() {
        let people: Vec<SyntheticSkeleton> = (0..3).map(|_| SyntheticSkeleton::new(4, 4)).collect();
        let filmed = SyntheticSkeleton::new(4, 4);
        let pieces = SyntheticSkeleton::new(4, 4);
        let bones: Vec<Vec<BoneQts>> = (0..3)
            .map(|p| (0..4).map(|j| identity_qts(p as f32, 0.0, j as f32)).collect())
            .collect();
        let rcu = PoseRcu::new();
        let ov: Vec<OverrideTarget<'_>> = (0..3)
            .map(|p| OverrideTarget {
                puppet_id: 11 + p as u64,
                skel_ptr: people[p].ptr(),
                pieces_skel_ptr: if p == 2 { pieces.ptr() } else { 0 },
                pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
                bones: &bones[p],
                is_probe_puppet: false,
            })
            .collect();
        let cap = [CaptureTarget {
            stable_id: 5,
            skel_ptr: filmed.ptr(),
            layout_hash: 1,
            is_player: true,
        }];
        assert!(rcu.publish(&cap, &ov));
        rcu.drop_overrides_and_sync(|id| id == 11);
        assert_eq!((rcu.active_counts(), rcu.override_active_count()), ((1, 2), 2));
        assert!(!unsafe { pose_the_pieces(&rcu, people[0].ptr()) });
        for (skel, p) in [(&people[1], 1usize), (&people[2], 2), (&pieces, 2)] {
            assert!(unsafe { pose_the_pieces(&rcu, skel.ptr()) });
            assert_eq!(skel.read_qts(4 + 1 + 3).trans, bones[p][3].trans);
            assert_eq!(puppet_of(&rcu, skel.ptr()), 11 + p as u64);
        }
        rcu.drop_overrides_and_sync(|_| true);
        assert_eq!((rcu.active_counts(), rcu.override_active_count()), ((1, 0), 0));
        assert!(!unsafe { pose_the_pieces(&rcu, people[2].ptr()) });
    }

    #[test]
    fn a_pose_the_titles_frame_has_no_place_for_is_written_by_us() {
        const N: usize = 2;
        let mut records = vec![0u8; N * BONE_RECORD_STRIDE];
        for j in 0..N {
            let at = j * BONE_RECORD_STRIDE;
            write_qts(&mut records, at, &identity_qts(0.0, 0.0, 0.5));
            records[at + BONE_RECORD_LEVEL_MASK_OFF..at + BONE_RECORD_LEVEL_MASK_OFF + 4]
                .copy_from_slice(&0x4000u32.to_le_bytes());
        }
        let parents: [i16; N] = [-1, 0];
        let mut desc = vec![0u8; 0x80];
        desc[DESC_RECORDS_OFF..DESC_RECORDS_OFF + 8]
            .copy_from_slice(&(records.as_ptr() as u64).to_le_bytes());
        desc[DESC_PARENTS_OFF..DESC_PARENTS_OFF + 8]
            .copy_from_slice(&(parents.as_ptr() as u64).to_le_bytes());
        desc[DESC_BONE_COUNT_OFF..DESC_BONE_COUNT_OFF + 2]
            .copy_from_slice(&(N as i16).to_le_bytes());
        desc[DESC_LEVEL_COUNTS_OFF..DESC_LEVEL_COUNTS_OFF + 2]
            .copy_from_slice(&(N as u16).to_le_bytes());
        let mut puppet = SyntheticSkeleton::new(N, N);
        puppet.header[SKEL_DESC_COUNT_OFF..SKEL_DESC_COUNT_OFF + 4]
            .copy_from_slice(&1u32.to_le_bytes());
        puppet.header[SKEL_DESCS_OFF..SKEL_DESCS_OFF + 8]
            .copy_from_slice(&(desc.as_ptr() as u64).to_le_bytes());
        puppet.header[SKEL_BODY_JOINTS_OFF..SKEL_BODY_JOINTS_OFF + 4]
            .copy_from_slice(&(N as u32).to_le_bytes());
        write_qts(&mut puppet.data, qts_root_offset(N), &IDENTITY_QTS);

        #[repr(C, align(16))]
        struct Values([[f32; 4]; 3 * N + 1]);
        let mut values = Values([[f32::from_bits(u32::MAX); 4]; 3 * N + 1]);
        // The second joint's move has no place: it points behind the last value.
        let mut layout = vec![0u16; 16 + 6 * N];
        for j in 0..N {
            for kind in 0..3 {
                layout[16 + 6 * j + kind] = ((3 * j + kind) * 4) as u16;
            }
            layout[16 + 6 * j + 3] = parents[j] as u16 & FRAME_PARENT_MASK;
        }
        layout[16 + 6] = (3 * N * 4) as u16 | FRAME_PLACE_MISSING;
        let mut job = [0u64; 10];
        job[POSE_JOB_VALUES_OFF / 8] = values.0.as_mut_ptr() as u64;
        job[POSE_JOB_SKEL_OFF / 8] = puppet.ptr() as u64;
        job[POSE_JOB_PLACES_OFF / 8] = layout[16..].as_ptr() as u64;

        // As the frame can say it, and 40 cm out of that joint's rest.
        for (up, by_the_title) in [(0.5f32, true), (0.9, false)] {
            let bones = [identity_qts(0.0, 0.0, 1.0), identity_qts(0.0, 0.0, 1.0 + up)];
            let rcu = PoseRcu::new();
            let ov = [OverrideTarget {
                puppet_id: 0x4B_02,
                skel_ptr: puppet.ptr(),
                pieces_skel_ptr: 0,
                pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
                bones: &bones,
                is_probe_puppet: false,
            }];
            assert!(rcu.publish(&[], &ov));
            let mut called = false;
            let ret = unsafe {
                handle_composer_job_inner(
                    &rcu,
                    job.as_ptr() as usize,
                    puppet.ptr(),
                    FinalizerSource::ComposerGen,
                    true,
                    |_| {
                        called = true;
                        1
                    },
                )
            };
            assert_eq!((ret, called), (1, by_the_title), "{up}");
            if !by_the_title {
                assert!((puppet.read_qts(N + 1 + 1).trans[2] - 1.0 - up).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn loose_alt_frame_gate_counts_only_active_non_cloth_jobs() {
        const N: usize = 2;
        let mut records = vec![0u8; N * BONE_RECORD_STRIDE];
        for j in 0..N {
            write_qts(&mut records, j * BONE_RECORD_STRIDE, &identity_qts(0.0, 0.0, 0.5));
        }
        let parents: [i16; N] = [-1, 0];
        let mut desc = vec![0u8; 0x80];
        desc[DESC_RECORDS_OFF..DESC_RECORDS_OFF + 8]
            .copy_from_slice(&(records.as_ptr() as u64).to_le_bytes());
        desc[DESC_PARENTS_OFF..DESC_PARENTS_OFF + 8]
            .copy_from_slice(&(parents.as_ptr() as u64).to_le_bytes());
        desc[DESC_BONE_COUNT_OFF..DESC_BONE_COUNT_OFF + 2]
            .copy_from_slice(&(N as i16).to_le_bytes());
        let mut puppet = SyntheticSkeleton::new(N, N);
        puppet.header[SKEL_DESC_COUNT_OFF..SKEL_DESC_COUNT_OFF + 4]
            .copy_from_slice(&1u32.to_le_bytes());
        puppet.header[SKEL_DESCS_OFF..SKEL_DESCS_OFF + 8]
            .copy_from_slice(&(desc.as_ptr() as u64).to_le_bytes());
        puppet.header[SKEL_BODY_JOINTS_OFF..SKEL_BODY_JOINTS_OFF + 4]
            .copy_from_slice(&(N as u32).to_le_bytes());
        let bones = [identity_qts(0.0, 0.2, 1.0), identity_qts(0.0, 0.2, 1.5)];
        let rcu = PoseRcu::new();
        let ov = [OverrideTarget {
            puppet_id: 0x54_04,
            skel_ptr: puppet.ptr(),
            pieces_skel_ptr: 0,
            pose_flags: PUPPET_POSE_BONES_ACCUM_ONLY,
            bones: &bones,
            is_probe_puppet: false,
        }];
        assert!(rcu.publish(&[], &ov));

        let mut comp = [0u64; 16];
        let mut creature = [0u64; 40];
        let mut holder = [0u64; 9];
        holder[HOLDER_SKELETON_OFF / 8] = puppet.ptr() as u64;
        creature[CREATURE_HOLDER_OFF / 8] = holder.as_ptr() as u64;
        let comp_type = 5u64; // (its first byte; the title keeps it on 8 bytes, `0x9fee6b8`)
        let comp_type_ptr = (&raw const comp_type) as usize;
        let creature_ptr = creature.as_mut_ptr() as usize;

        // Absent component (`slot == 0xFF`).
        unsafe { *((creature_ptr + CREATURE_COMP_MAP_OFF + 5) as *mut u8) = 0xFF };
        let a0 = unsafe { inspect_loose_alt_frame(creature_ptr, 1, comp_type_ptr) };
        assert!(!a0.has_comp && !a0.active);

        // Present component at slot 3 with weight at/below threshold or NaN: inactive.
        let comp_ptr = comp.as_mut_ptr() as usize;
        unsafe {
            *((creature_ptr + CREATURE_COMP_MAP_OFF + 5) as *mut u8) = 3;
            *((creature_ptr + CREATURE_COMP_PTRS_OFF + 3 * 8) as *mut u64) = comp_ptr as u64;
            *((comp_ptr + ALT_FRAME_COMP_WEIGHT_OFF) as *mut u32) = 0.001f32.to_bits();
        }
        let a1 = unsafe { inspect_loose_alt_frame(creature_ptr, 1, comp_type_ptr) };
        assert!(a1.has_comp && !a1.active);
        unsafe { *((comp_ptr + ALT_FRAME_COMP_WEIGHT_OFF) as *mut u32) = f32::NAN.to_bits() };
        let a_nan = unsafe { inspect_loose_alt_frame(creature_ptr, 1, comp_type_ptr) };
        assert!(a_nan.has_comp && !a_nan.active);

        // Weight > 0.001 on cloth tree (`tree_kind == 4`): `0x48b0590` takes `0x42a5940`, inactive.
        unsafe { *((comp_ptr + ALT_FRAME_COMP_WEIGHT_OFF) as *mut u32) = 0.75f32.to_bits() };
        let a2 = unsafe { inspect_loose_alt_frame(creature_ptr, TREE_KIND_CLOTH, comp_type_ptr) };
        assert!(a2.has_comp && !a2.active);

        // Weight > 0.001 on non-cloth tree (`tree_kind == 1`): active and counted!
        let a3 = unsafe { inspect_loose_alt_frame(creature_ptr, 1, comp_type_ptr) };
        assert!(a3.has_comp && a3.active && (a3.weight - 0.75).abs() < 1e-6);

        #[repr(C, align(16))]
        struct Values([[f32; 4]; 3 * N]);
        let mut values = Values([[0.0; 4]; 3 * N]);
        let mut layout = vec![0u16; 16 + 6 * N];
        for j in 0..N {
            let place = &mut layout[16 + 6 * j..];
            for kind in 0..3 {
                place[kind] = ((3 * j + kind) * 4) as u16;
            }
            place[3] = parents[j] as u16 & FRAME_PARENT_MASK;
        }
        let mut tree = [0u64; 32];
        tree[TREE_CREATURE_OFF / 8] = creature_ptr as u64;
        tree[TREE_LAYOUT_OFF / 8] = layout.as_ptr() as u64;
        unsafe { *(tree.as_mut_ptr() as *mut u8).add(TREE_KIND_OFF) = 1 };
        let mut job = [0u64; 12];
        job[POSE_JOB_VALUES_OFF / 8] = values.0.as_mut_ptr() as u64;
        job[LOOSE_JOB_TREE_OFF / 8] = tree.as_ptr() as u64;

        let before = LOOSE_ALT_FRAME_ALL.load(Ordering::Relaxed);
        let res = unsafe {
            pose_loose_job_inner(&rcu, job.as_ptr() as usize, false, true, 0, comp_type_ptr)
        };
        assert!(res.fed > 0);
        assert!(LOOSE_ALT_FRAME_ALL.load(Ordering::Relaxed) >= before + 1);
    }
}
