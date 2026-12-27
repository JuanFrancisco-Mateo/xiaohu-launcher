//! Script-VM native invoker, GC mutator guard, read-only entity/model helpers,
//! and transform math for the host scene runtime (retail build 1.0.2.1).
//!
//! Ported from the proven `coop-m0` / `coop-ghost` / `coop-natives-*` harness.
#![allow(dead_code)]

use crate::test_drive::{HANDLER, Native, native};
use xiaohu_core::mod_api::SceneTransform;

/// BLAKE3 of the verified Xbox Series retail 1.0.2.1 image.
pub const RETAIL_BUILD: &str =
    "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// Global storing the runtime native base (`== image_base` in live runs).
pub const G_NATIVE_BASE_RVA: usize = 0x098C_1810;

/// `call 0x3de2540` inside `scrThread::Execute` (`+0x03DE_1F10`).
pub const SCRIPT_TICK_CALL_SITE: usize = 0x03DE_204F;
pub const SCRIPT_TICK_TARGET: usize = 0x03DE_2540;

/// `scrProgram` vtable RVA.
pub const SCR_PROGRAM_VTABLE_RVA: usize = 0x0654_FD08;

/// Script dependency `0x48391b87` and local class indices for `Promise<Ped>` / `Promise<Vehicle>`.
pub const PROMISE_DEP_HASH: u32 = 0x4839_1B87;
pub const PROMISE_PED_LOCAL_IDX: u32 = 1303;
pub const PROMISE_VEH_LOCAL_IDX: u32 = 2810;
pub const PROMISE_TYPE_META_STRIDE: usize = 0x88;
pub const PROMISE_TYPE_META_FLAGS: u64 = 0x3025;
pub const PROMISE_TYPE_META_LAYOUT: u32 = 0x0003_0020;

pub const PROMISE_STATE_OFF: usize = 0x12;
pub const PROMISE_STATE_COMPLETE: u8 = 5;
pub const PROMISE_STATE_CANCELLED: u8 = 6;
pub const PROMISE_STATE_FAILED: u8 = 7;

/// Loading screen active flag (`0x21b6fc0`: `BYTE [base + 0x7127450] != 0`)
/// and scripts-paused flag (`[*(base + 0x7bc4ff0) + 0x6f6] != 0`).
pub const LOADING_SCREEN_ACTIVE_RVA: usize = 0x0712_7450;
pub const SCRIPTS_PAUSED_OBJ_RVA: usize = 0x07BC_4FF0;
pub const SCRIPTS_PAUSED_OFF: usize = 0x06F6;
/// Byte: the title's scripts say that a mission is on (`MISC::GET_MISSION_FLAG`, `0x3eb0740`). The
/// title's own save asks it as well (`0x289c4f6`).
pub const MISSION_FLAG_RVA: usize = 0x098F_84A8;

/// Internal engine helpers (verified statically & live on build 1.0.2.1).
pub const FN_GC_ENTER_MUTATOR: usize = 0x0067_1590;
pub const FN_GC_LEAVE_MUTATOR: usize = 0x0067_1B00;
pub const FN_GET_CUR_SCRIPT_HANDLER: usize = 0x00A5_4D90;
pub const FN_ADD_GC_ROOT: usize = 0x0517_1EC0;
pub const FN_REL_GC_ROOT: usize = 0x0517_1EF0;
pub const GC_ROOT_TABLES_RVA: usize = 0x0ABC_3B80;

/// Direct read-only engine helpers (verified in `re-b0-rva.md` and PE disassembly).
pub const FN_MODEL_INFO_BY_HASH: usize = 0x000B_F810; // (u64 hash64, *mut u32 out_idx, u8 flag) -> CBaseModelInfo*
pub const FN_RESOLVE_SCRIPT_HANDLE: usize = 0x0043_72D0; // (const [u64;2]*) -> fwEntity*
pub const FN_ENTITY_TO_HANDLE_RO: usize = 0x0026_ADF0; // (fwEntity*, u8 createIfMissing=0) -> const [u64;2]*
pub const FN_ENTITY_GET_SKELETON: usize = 0x04E2_58A0; // (fwEntity*) -> crSkeleton*
pub const FN_MODEL_INFO_LOOKUP: usize = 0x04E9_29D0; // (u32 idx) -> CBaseModelInfo*

/// Authoritative `crCreatureComponentSkeleton` lookup constants (`[C]` verified in
/// `0x48aa630` and `0x4da4d50` in retail 1.0.2.1):
/// `creature = [ent + 0xd8]`, `type_idx = *(u8*)(base + 0xab7f600)`,
/// `slot = *(u8*)(creature + 0xc0 + type_idx)`, `comp = *(usize*)(creature + 0x10 + slot*8)`,
/// verified against vtable `base + 0x667aad0`, main body `crSkeleton* = *(usize*)(comp + 0x60)`.
pub const CREATURE_SKEL_COMP_TYPE_RVA: usize = 0x0AB7_F600;
pub const CREATURE_SKEL_COMP_VTABLE_RVA: usize = 0x0667_AAD0;
pub const ENTITY_CREATURE_OFF: usize = 0xD8;
pub const CREATURE_COMP_COUNT_OFF: usize = 0x0C;
pub const CREATURE_COMP_SLOTS_OFF: usize = 0x10;
pub const CREATURE_COMP_LOOKUP_OFF: usize = 0xC0;
pub const CREATURE_COMP_SKEL_OFF: usize = 0x60;
pub const CREATURE_MAX_COMPS: usize = 64;

/// `CBaseModelInfo` model-type byte offset (`BYTE [mi + 0x99] & 7`: 5 = vehicle, 6 = ped).
pub const MODEL_INFO_KIND_OFF: usize = 0x99;
pub const MODEL_KIND_VEHICLE: u8 = 5;
pub const MODEL_KIND_PED: u8 = 6;

/// Verified standalone script native handler RVAs.
pub const NATIVE_GET_GAME_TIMER: usize = 0x03E8_5810;
pub const NATIVE_GET_FRAME_COUNT: usize = 0x03E8_5700;
/// The title's count of frames, all that `GET_FRAME_COUNT` reads (`0x3eb1ef0`).
pub const FRAME_COUNT_RVA: usize = 0x0ABB_EF44;
/// `() -> bool`: a save is under way or stands in the title's queue (`0x1580e80`).
pub const NATIVE_IS_SAVE_IN_PROGRESS: usize = 0x0446_00C0;
pub const NATIVE_PLAYER_PED_ID: usize = 0x0450_4480;
pub const NATIVE_DOES_ENTITY_EXIST: usize = 0x03C0_7510;
pub const NATIVE_GET_ENTITY_COORDS: usize = 0x03C0_9D00;
/// `(entity) -> bool`, true for none at all (`0x437550`), and `(entity) -> i32`, 0 at the end.
const IS_ENTITY_DEAD: Native = native(0x03C0_DDB0, 0x18AF_B445_82A4_E077);
const GET_ENTITY_HEALTH: Native = native(0x03C0_9F50, 0x158C_3F08_7DC9_7878);
/// `(entity) -> bool`: whether the title's scripts let it be seen, whatever else hides it
/// (`0x4f4e390(thing, 2)`; `SET_ENTITY_VISIBLE` writes the same). True where none ever spoke of it.
const IS_ENTITY_VISIBLE_TO_SCRIPT: Native = native(0x03C0_E750, 0x1880_CDE5_0DEC_38DB);
pub const NATIVE_GET_ENTITY_HEADING: usize = 0x03C0_9ED0;
pub const NATIVE_GET_ENTITY_MODEL: usize = 0x03C0_A460;

pub const NATIVE_SET_ENTITY_AS_MISSION_ENTITY: usize = 0x03C1_2F00;
pub const NATIVE_FREEZE_ENTITY_POSITION: usize = 0x03C0_8A00;
pub const NATIVE_SET_ENTITY_COLLISION: usize = 0x03C1_34D0;
pub const NATIVE_SET_ENTITY_INVINCIBLE: usize = 0x03C1_4370;
pub const NATIVE_SET_ENTITY_VISIBLE: usize = 0x03C1_4F80;
pub const NATIVE_SET_ENTITY_COORDS_AND_HEADING: usize = 0x03C1_35B0;
pub const NATIVE_SET_ENTITY_HEADING: usize = 0x03C1_3B80;
pub const NATIVE_SET_ENTITY_ROTATION: usize = 0x03C1_4D00;
pub const NATIVE_DELETE_ENTITY: usize = 0x03C0_6F40;

pub const NATIVE_CLONE_PED: usize = 0x04BC_89C0;
/// 64-bit model-hash `CREATE_PED` (`0x84fac91ed5fe7b56` -> `0x4bedab0` -> `0x115b2f0` ->
/// `0x4bed600` -> `0xbf810(u64)`, checking `[mi + 0x99] & 7 == 6`).
/// Note: `0x04BC_8F60` truncates `args[0]` to a 32-bit template hash (`0x1a3430`) and
/// returns NULL for 64-bit `CBaseModelInfo` ped hashes.
pub const NATIVE_CREATE_PED: usize = 0x04BC_8CF0;
pub const NATIVE_DELETE_PED: usize = 0x04BC_9280;
pub const NATIVE_SET_BLOCKING_OF_NON_TEMPORARY_EVENTS: usize = 0x04BD_5CB0;
pub const NATIVE_SET_PED_CAN_RAGDOLL: usize = 0x04BD_83B0;
pub const NATIVE_SET_PED_OUTFIT: usize = 0x04BD_A380;

pub const NATIVE_SET_PED_INTO_VEHICLE: usize = 0x04BF_8EA0;
pub const NATIVE_GET_SEAT_PED_IS_IN: usize = 0x04BF_4CF0;
/// `(ped, bool the last one too) -> vehicle`
pub const NATIVE_GET_VEHICLE_OF_PED: usize = 0x04BF_5050;
pub const NATIVE_CLEAR_PED_TASKS_IMMEDIATELY: usize = 0x044B_D5C0;

pub const NATIVE_CREATE_VEHICLE_REQUEST: usize = 0x04A8_01F0;
pub const NATIVE_CREATE_VEHICLE_REQUEST_EX: usize = 0x04A8_0260;
pub const NATIVE_CREATE_VEHICLE_HANDLE_REQ: usize = 0x04A8_0330;
pub const NATIVE_DOES_VEH_OBJ_REQUEST_EXIST: usize = 0x04A8_11A0;
pub const NATIVE_GET_VEHICLE_FROM_REQUEST: usize = 0x04A8_7610;
pub const NATIVE_DELETE_VEHICLE: usize = 0x04A8_0530;

pub const NATIVE_REQUEST_MODEL: usize = 0x0446_1060;
pub const NATIVE_HAS_MODEL_LOADED: usize = 0x0446_95E0;
pub const NATIVE_SET_MODEL_AS_NO_LONGER_NEEDED: usize = 0x0446_0770;
pub const NATIVE_IS_MODEL_A_PED: usize = 0x0446_04E0;
pub const NATIVE_IS_MODEL_A_VEHICLE: usize = 0x0446_0540;

pub const NATIVE_SET_WEATHER_TYPE: usize = 0x03E9_20D0;
pub const NATIVE_SET_WEATHER_TYPE_TRANSITION: usize = 0x03E9_2010;
pub const NATIVE_CLEAR_OVERRIDE_WEATHER: usize = 0x03E8_3470;
pub const NATIVE_PAUSE_CLOCK: usize = 0x03CD_53C0;

/// `() -> bool`: the camera that wanders about a player who does nothing is on.
pub const NATIVE_IS_IDLE_CAMERA_ON: usize = 0x03CD_3DC0;
/// `()`: sends it away.
pub const NATIVE_END_IDLE_CAMERA: usize = 0x03CD_9730;

pub const NATIVE_SET_VEHICLE_DENSITY: usize = 0x04A9_2990;
pub const NATIVE_SET_RANDOM_VEHICLE_DENSITY: usize = 0x04A9_0FD0;
pub const NATIVE_SET_AMBIENT_VEHICLE_DENSITY: usize = 0x04A9_2940;
pub const NATIVE_SET_PARKED_VEHICLE_DENSITY: usize = 0x04A9_08C0;
pub const NATIVE_SET_PED_DENSITY_A: usize = 0x04BD_BD40;
pub const NATIVE_SET_PED_DENSITY_B: usize = 0x04BD_B5E0;
pub const NATIVE_SET_PED_DENSITY_C: usize = 0x04BD_8960;
pub const NATIVE_CLEAR_AREA: usize = 0x03E8_2F40;

/// Verified retail vehicle appearance & paint/mod setters (`re-b0-rva.md` item 6,
/// `re-paint-crowd.md`). Note: `0x4a926f0`/`0x4a92750`/`0x4a927b0`/`0x4a92890` write
/// `CVehicleDamage` (`col 1`), NOT paint; real paint/mods use `comp30` (`col 0x1e`)
/// plus the customization natives below.
pub const NATIVE_SET_VEHICLE_DIRT_LEVEL: usize = 0x04A9_2AA0;
pub const NATIVE_SET_VEHICLE_DOOR_OPEN: usize = 0x04A9_2E20;
pub const NATIVE_SET_VEHICLE_DOOR_SHUT: usize = 0x04A9_2E90;
pub const NATIVE_SET_VEHICLE_LIGHTS: usize = 0x04A9_3C10;
pub const NATIVE_SET_VEHICLE_TYRES_CAN_BURST: usize = 0x04A9_4F50;
pub const NATIVE_SET_VEHICLE_TYRE_BURST: usize = 0x04A9_4C70;
pub const NATIVE_SET_VEHICLE_TYRE_FIXED: usize = 0x04A9_4CE0;
pub const NATIVE_SET_VEHICLE_PRESET_HASH: usize = 0x04A7_E950;
pub const NATIVE_ADD_VEHICLE_MOD_HASH: usize = 0x04A7_E390;
pub const NATIVE_REMOVE_VEHICLE_MOD_HASH: usize = 0x04A8_CF40;
pub const NATIVE_SET_VEHICLE_LIVERY_INDEX: usize = 0x04A9_3DF0;

/// Persistent always-running world/shared scripts.
pub const PREFERRED_SCRIPTS: &[u32] = &[
    0x08D1_7348, // Shared
    0xB63F_E7D7, // world controller A
    0xBAB1_B2FB, // world controller B
    0x0E8E_47D1, // persistent system A
    0x17CA_1D94, // persistent system B
    0xE435_BF6C, // ScriptBase
];

pub type EntityHandle = [u64; 2];

#[repr(C)]
pub struct ScrNativeCallContext {
    pub args: *mut u64,
    pub ret: *mut u64,
    pub arg_count: u32,
    pub ret_count: u32,
}

type NativeHandler = unsafe extern "system" fn(*mut ScrNativeCallContext);
type VoidFn = unsafe extern "system" fn();
type GetCurScriptHandlerFn = unsafe extern "system" fn() -> usize;
type AddGcRootFn = unsafe extern "system" fn(usize) -> i32;
type RelGcRootFn = unsafe extern "system" fn(i32);

/// RAII guard for the title's re-entrant GC mutator lock.
pub struct GcMutatorGuard {
    image_base: usize,
}

impl GcMutatorGuard {
    /// # Safety
    /// Must run on the title's script thread with a mapped retail 1.0.2.1 image.
    pub unsafe fn enter(image_base: usize) -> Self {
        let f: VoidFn = unsafe { std::mem::transmute(image_base + FN_GC_ENTER_MUTATOR) };
        unsafe { f() };
        Self { image_base }
    }
}

impl Drop for GcMutatorGuard {
    fn drop(&mut self) {
        let f: VoidFn = unsafe { std::mem::transmute(self.image_base + FN_GC_LEAVE_MUTATOR) };
        unsafe { f() };
    }
}

#[inline]
pub fn is_null_handle(h: EntityHandle) -> bool {
    h[0] == 0 && h[1] == 0
}

#[inline]
pub fn plausible_ptr(p: usize) -> bool {
    p >= 0x0001_0000 && p < 0x0000_8000_0000_0000 && (p & 7) == 0
}

#[inline]
pub fn pack_vec3(v: [f32; 3]) -> [u64; 2] {
    let lo = u64::from(v[0].to_bits()) | (u64::from(v[1].to_bits()) << 32);
    let hi = u64::from(v[2].to_bits());
    [lo, hi]
}

#[inline]
pub fn unpack_vec3(ret: [u64; 4]) -> [f32; 3] {
    [
        f32::from_bits(ret[0] as u32),
        f32::from_bits((ret[0] >> 32) as u32),
        f32::from_bits(ret[1] as u32),
    ]
}

#[inline]
pub fn dist3(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

pub fn transform_is_valid(t: &SceneTransform) -> bool {
    t.pos.iter().all(|v| v.is_finite() && v.abs() < 16_384.0)
        && t.axes.iter().flatten().all(|v| v.is_finite())
        && t.axes.iter().all(|row| {
            let len_sq = row[0] * row[0] + row[1] * row[1] + row[2] * row[2];
            len_sq > 0.01 && len_sq < 100.0
        })
}

/// Extracts heading in radians `[0, 2*pi)` matching `GET_ENTITY_HEADING_RAD`
/// (`atan2f(right.y, forward.y)`, heading 0 = `+Y`).
pub fn heading_from_basis(axes: &[[f32; 3]; 3]) -> f32 {
    let mut h = axes[0][1].atan2(axes[1][1]);
    if !h.is_finite() {
        return 0.0;
    }
    if h < 0.0 {
        h += std::f32::consts::TAU;
    }
    h
}

/// Extracts Euler angles `[pitch_x, roll_y, yaw_z]` in radians for
/// `SET_ENTITY_ROTATION` (`rotOrder = 2`, row-vector `R_y(roll) * R_x(pitch) * R_z(yaw)`).
pub fn euler_from_basis(axes: &[[f32; 3]; 3]) -> [f32; 3] {
    let right = axes[0];
    let fwd = axes[1];
    let up = axes[2];
    let sin_p = fwd[2].clamp(-1.0, 1.0);
    let pitch = sin_p.asin();
    let cos_p = pitch.cos();
    let (roll, yaw) = if cos_p.abs() > 1e-4 {
        ((-right[2]).atan2(up[2]), (-fwd[0]).atan2(fwd[1]))
    } else {
        (0.0, right[1].atan2(right[0]))
    };
    [pitch, roll, yaw]
}

/// Builds the title row-vector basis `[right, forward, up]` from Euler radians
/// `[pitch_x, roll_y, yaw_z]` (`R_y(roll) * R_x(pitch) * R_z(yaw)`).
pub fn basis_from_euler(pitch: f32, roll: f32, yaw: f32) -> [[f32; 3]; 3] {
    let (sp, cp) = pitch.sin_cos();
    let (sr, cr) = roll.sin_cos();
    let (sy, cy) = yaw.sin_cos();
    let rx = cr * cy - sr * sp * sy;
    let ry = cr * sy + sr * sp * cy;
    let rz = -sr * cp;
    let fx = -cp * sy;
    let fy = cp * cy;
    let fz = sp;
    let ux = sr * cy + cr * sp * sy;
    let uy = sr * sy - cr * sp * cy;
    let uz = cr * cp;
    [[rx, ry, rz], [fx, fy, fz], [ux, uy, uz]]
}

#[inline]
pub unsafe fn read_u8(addr: usize) -> u8 {
    unsafe { *(addr as *const u8) }
}

#[inline]
pub unsafe fn read_u32(addr: usize) -> u32 {
    unsafe { *(addr as *const u32) }
}

#[inline]
pub unsafe fn read_u64(addr: usize) -> u64 {
    unsafe { *(addr as *const u64) }
}

/// Invokes a standalone script native handler on the title's script thread.
///
/// # Safety
/// Must be called on the script thread (inside `GcMutatorGuard` for GC-allocating natives).
pub unsafe fn call_native(
    image_base: usize,
    rva: usize,
    in_args: &[u64],
    ret_count: u32,
) -> [u64; 4] {
    let mut args = [0u64; 16];
    let n = in_args.len().min(args.len());
    args[..n].copy_from_slice(&in_args[..n]);
    let mut ret = [0u64; 4];
    let mut ctx = ScrNativeCallContext {
        args: args.as_mut_ptr(),
        ret: ret.as_mut_ptr(),
        arg_count: n as u32,
        ret_count,
    };
    let f: NativeHandler = unsafe { std::mem::transmute(image_base + rva) };
    unsafe { f(&mut ctx) };
    ret
}

pub unsafe fn get_cur_script_handler(image_base: usize) -> usize {
    let f: GetCurScriptHandlerFn =
        unsafe { std::mem::transmute(image_base + FN_GET_CUR_SCRIPT_HANDLER) };
    unsafe { f() }
}

pub unsafe fn add_gc_root(image_base: usize, obj: usize) -> i32 {
    let f: AddGcRootFn = unsafe { std::mem::transmute(image_base + FN_ADD_GC_ROOT) };
    unsafe { f(obj) }
}

pub unsafe fn rel_gc_root(image_base: usize, handle: i32) {
    if handle >= 0 {
        let f: RelGcRootFn = unsafe { std::mem::transmute(image_base + FN_REL_GC_ROOT) };
        unsafe { f(handle) };
    }
}

/// The calling thread's block of the title's static TLS. Never slot 0 of the
/// thread's array: that is another module's, and a title offset lies past its end.
fn title_tls() -> Option<usize> {
    xiaohu_loader::title_tls_block().filter(|&block| plausible_ptr(block))
}

/// Resolves the live pointer from the per-domain GC root slot table.
/// Must be called on the script thread under `GcMutatorGuard`.
pub unsafe fn resolve_gc_root(image_base: usize, handle: i32) -> Option<usize> {
    if handle < 0 || image_base == 0 {
        return None;
    }
    let tls0 = title_tls()?;
    let domain = unsafe { read_u32(tls0 + 0x1458) as i32 };
    if !(0..8).contains(&domain) {
        return None;
    }
    let table = image_base + GC_ROOT_TABLES_RVA + (domain as usize) * 0x30;
    let cap = unsafe { read_u32(table + 0x04) as i32 };
    if handle >= cap {
        return None;
    }
    let slots = unsafe { read_u64(table + 0x08) as usize };
    if !plausible_ptr(slots) {
        return None;
    }
    let obj = unsafe { read_u64(slots + (handle as usize) * 8) as usize };
    plausible_ptr(obj).then_some(obj)
}

/// Verified per-tick `Promise<Ped>` and `Promise<Vehicle>` type IDs for the
/// currently executing `scrProgram*`. Never cache across frames because multiple
/// programs can share a single `CGameScriptHandler*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LivePromiseTypes {
    pub ped_type_id: u32,
    pub veh_type_id: u32,
}

/// Validates a `Promise<T>` `type_meta` entry (`[dep_prog + 0x30] + local_idx * 0x88`):
/// `+0x08 == 0x3025` (`kind = 5`, GC sweep stride `0x38`), `+0x6c >= 0`,
/// `+0x70 == 0x0003_0020` (`0x18 + 0x20 = 0x38` bytes).
#[inline]
pub fn verify_promise_type_meta(flags: u64, alloc_guard: i32, layout: u32) -> bool {
    flags == PROMISE_TYPE_META_FLAGS && alloc_guard >= 0 && layout == PROMISE_TYPE_META_LAYOUT
}

/// `(out: 12 bytes, model hash, outfit) -> out`: names one of the outfits of a character. The
/// title's `CREATE_PED` by template makes its own that way (`[C]` `0x115b0cb` -> `0x115b1e0`).
/// An outfit the character does not have gives "none" (`0x2794793`, `0x27947b9`).
const FN_OUTFIT_KEY: usize = 0x0279_46F0;
const FN_OUTFIT_KEY_CODE: [u8; 10] = [0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE, 0x48, 0xB8];

/// Whether the 12 bytes `{outfit, set, kind, ..}` name an outfit; `0x..5` is "none".
pub fn names_an_outfit(outfit: u32, kind: u8) -> bool {
    outfit != 0 && kind & 0x0F == 4
}

/// What `CREATE_PED` takes to dress a new person in `outfit`; `None` = the character has no such
/// outfit, or the title is another one.
///
/// # Safety
/// Script thread, retail 1.0.2.1 mapped at `base`, the model's info is loaded.
pub unsafe fn outfit_key(base: usize, model_hash: u64, outfit: u32) -> Option<[u32; 3]> {
    let at = base + FN_OUTFIT_KEY;
    if outfit == 0
        || unsafe { std::slice::from_raw_parts(at as *const u8, 10) } != &FN_OUTFIT_KEY_CODE[..]
    {
        return None;
    }
    type Make = unsafe extern "system" fn(*mut u32, u64, u32) -> *mut u32;
    let make: Make = unsafe { std::mem::transmute(at) };
    // One more word than it writes.
    let mut key = [0u32; 4];
    unsafe { make(key.as_mut_ptr(), model_hash, outfit) };
    if names_an_outfit(key[0], key[2] as u8) {
        return Some([key[0], key[1], key[2]]);
    }
    // Many people in the street wear a variant: then the number is the variant's, and the
    // routine above knows whole outfits only (`[C]` `0xdde063`).
    let (whole, index) = unsafe { outfit_of_variant(base, model_hash, outfit) }?;
    unsafe { make(key.as_mut_ptr(), model_hash, whole) };
    names_an_outfit(key[0], key[2] as u8)
        .then(|| variant_key([key[0], key[1], key[2]], outfit, index))
}

/// `(model hash, u16 index) -> outfit record`, null behind the last one. A record has 0x20 bytes:
/// `[+0]` its number, `[+0xc]` variants at `[+0x10]` (`[C]` `0x1d6fda1`, `0x2794811`).
const FN_OUTFIT_AT: usize = 0x01D6_FCE0;
const FN_OUTFIT_AT_CODE: [u8; 10] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0x1D];

/// Byte 11 of a 12-byte outfit key uses `0xFF` as the "no variant / whole outfit" sentinel,
/// so at most 255 variants (indices `0..=254`) are addressable.
const MAX_OUTFIT_VARIANTS: u32 = 255;

/// The outfit that has `variant`, and which of its variants that is.
///
/// # Safety
/// As `outfit_key`.
unsafe fn outfit_of_variant(base: usize, model_hash: u64, variant: u32) -> Option<(u32, u8)> {
    let at = base + FN_OUTFIT_AT;
    if unsafe { std::slice::from_raw_parts(at as *const u8, 10) } != &FN_OUTFIT_AT_CODE[..] {
        return None;
    }
    type At = unsafe extern "system" fn(u64, u32) -> usize;
    let outfit_at: At = unsafe { std::mem::transmute(at) };
    for i in 0..4096u32 {
        let record = unsafe { outfit_at(model_hash, i) };
        if !plausible_ptr(record) {
            return None;
        }
        // The title counts the variants in one byte, reserving 0xFF for the whole outfit.
        let count = unsafe { read_u32(record + 0x0C) }.min(MAX_OUTFIT_VARIANTS) as usize;
        let list = unsafe { read_u64(record + 0x10) } as usize;
        if count == 0 || list % 4 != 0 || !plausible_ptr(list & !7) {
            continue;
        }
        let variants = unsafe { std::slice::from_raw_parts(list as *const u32, count) };
        if let Some(index) = variants.iter().position(|&v| v == variant) {
            return Some((unsafe { read_u32(record) }, index as u8));
        }
    }
    None
}

/// The 12 bytes of a whole outfit turned into those of one of its variants, as `0x27947c0` makes
/// them: the variant's number, bit 0 of byte 9, its place in byte 11.
fn variant_key(whole: [u32; 3], variant: u32, index: u8) -> [u32; 3] {
    let last = (whole[2] & 0x00FF_FFFF) | 0x100 | (u32::from(index) << 24);
    [variant, whole[1], last]
}

/// Puts the outfit into the arguments of `build_create_ped_args`.
pub fn dress(args: &mut [u64; 14], key: [u32; 3]) {
    // `[C]` `0x4bc8d24`, `0x4bc8d38`: 8 bytes from +0x40, 4 from +0x48.
    args[8] = u64::from(key[0]) | (u64::from(key[1]) << 32);
    args[9] = u64::from(key[2]);
}

/// Pure helper packing the 14-slot argument block for 64-bit `CREATE_PED`
/// (`0x04bc8cf0`, hash `0x84fac91ed5fe7b56`, impl `0x4bedab0` -> `0x115b2f0` -> `0x4bed600`).
pub fn build_create_ped_args(
    model_hash: u64,
    tf: &SceneTransform,
    ped_type_id: u32,
) -> [u64; 14] {
    let pos = pack_vec3(tf.pos);
    let hdg = heading_from_basis(&tf.axes);
    [
        model_hash,               // [0] +0x00: full 64-bit ped model hash from [mi + 0x60]
        pos[0],                   // [1] +0x08: packed x | (y << 32)
        pos[1],                   // [2] +0x10: z
        u64::from(hdg.to_bits()), // [3] +0x18: headingRad
        1u64,                     // [4] +0x20: bMissionEntity = true
        0u64,                     // [5] +0x28: bNet = false
        0u64,                     // [6] +0x30: bScriptHost = false
        0u64,                     // [7] +0x38: padding
        0u64,                     // [8] +0x40: the outfit, 12 bytes (`dress`); 0 = by chance
        0u64,                     // [9] +0x48: its last 4
        0u64,                     // [10] +0x50: flag = false
        0u64,                     // [11] +0x58: outfit array ptr = null
        0u64,                     // [12] +0x60: cancel token = null
        u64::from(ped_type_id),   // [13] +0x68: Promise<Ped> type_id (dep.base + 1303)
    ]
}

/// Pure helper packing the 14-slot argument block for `CREATE_VEHICLE_REQUEST_EX`
/// (`0x04a80260`, impl `0x4ab82c0`) using the full 64-bit `model_hash` (`+0x46 = 0, +0x47 = 0`).
pub fn build_create_vehicle_ex_args(
    model_hash: u64,
    tf: &SceneTransform,
    veh_type_id: u32,
) -> [u64; 14] {
    let pos = pack_vec3(tf.pos);
    let hdg = heading_from_basis(&tf.axes);
    [
        model_hash,               // [0] +0x00: full 64-bit model hash from [mi + 0x60]
        0u64,                     // [1] +0x08: preset hash (0 = none)
        0u64,                     // [2] +0x10: extra array ptr
        0u64,                     // [3] +0x18: extra count
        pos[0],                   // [4] +0x20: packed x | (y << 32)
        pos[1],                   // [5] +0x28: z
        u64::from(hdg.to_bits()), // [6] +0x30: headingRad
        1u64,                     // [7] +0x38: bMissionEntity=1, bNet=0
        0u64,                     // [8] +0x40: flags (+0x46=0, +0x47=0 => direct 64-bit model_hash)
        0u64,                     // [9] +0x48
        0u64,                     // [10] +0x50
        0u64,                     // [11] +0x58
        0u64,                     // [12] +0x60: cancel token
        u64::from(veh_type_id),   // [13] +0x68: Promise<Vehicle> type_id (dep.base + 2810)
    ]
}

/// Pure helper validating a `CBaseModelInfo` kind byte (`BYTE [mi + 0x99] & 7`).
#[inline]
pub fn model_kind_matches_actor(raw_byte_99: u8, expected_kind: u8) -> bool {
    (raw_byte_99 & 7) == expected_kind
}

/// Returns true while the title's loading screen is active (`0x21b6fc0`: `BYTE [base + 0x7127450] != 0`).
pub unsafe fn is_loading_screen_active(image_base: usize) -> bool {
    if image_base == 0 {
        return true;
    }
    unsafe { read_u8(image_base + LOADING_SCREEN_ACTIVE_RVA) != 0 }
}

/// Returns true if the title's script pause flag (`[*(base + 0x7bc4ff0) + 0x6f6]`) is set.
pub unsafe fn are_scripts_paused(image_base: usize) -> bool {
    if image_base == 0 {
        return true;
    }
    let obj = unsafe { read_u64(image_base + SCRIPTS_PAUSED_OBJ_RVA) as usize };
    if !plausible_ptr(obj) {
        return false;
    }
    unsafe { read_u8(obj + SCRIPTS_PAUSED_OFF) != 0 }
}

/// Whether the two natives [`is_dead`] asks are the ones they should be.
///
/// # Safety
/// `image_base` is the mapped title image, and big enough for them.
pub unsafe fn can_tell_death(image_base: usize) -> bool {
    [IS_ENTITY_DEAD, GET_ENTITY_HEALTH].iter().all(|n| {
        // SAFETY: the caller's promise.
        n.is_itself(unsafe { std::slice::from_raw_parts((image_base + n.at) as *const u8, HANDLER) })
    })
}

/// Whether somebody who exists is dead: both natives have to say so.
///
/// # Safety
/// As [`call_native`], with [`can_tell_death`] asked before.
pub unsafe fn is_dead(image_base: usize, who: EntityHandle) -> bool {
    // SAFETY: the caller's promise.
    unsafe {
        call_native(image_base, IS_ENTITY_DEAD.at, &who, 1)[0] as u8 != 0
            && call_native(image_base, GET_ENTITY_HEALTH.at, &who, 1)[0] as u32 as i32 <= 0
    }
}

/// Whether a script of the title keeps this one out of sight itself. (Of the few vehicles in the
/// title's own book, `0x51ccaf0`, it is not known: they keep their reasons there.)
///
/// # Safety
/// As [`call_native`]; `who` exists.
pub unsafe fn a_script_hides(image_base: usize, who: EntityHandle) -> bool {
    let n = IS_ENTITY_VISIBLE_TO_SCRIPT;
    // SAFETY: the caller's promise; the image is bigger than that.
    unsafe {
        n.is_itself(std::slice::from_raw_parts((image_base + n.at) as *const u8, HANDLER))
            && call_native(image_base, n.at, &who, 1)[0] as u8 == 0
    }
}

/// Whether `who` is the living player, or the vehicle they are in or came with.
///
/// # Safety
/// As [`call_native`].
pub unsafe fn is_the_players(image_base: usize, who: EntityHandle) -> bool {
    // SAFETY: the caller's promise.
    unsafe {
        let ped = call_native(image_base, NATIVE_PLAYER_PED_ID, &[], 2);
        let player = [ped[0], ped[1]];
        if is_null_handle(player) {
            return false;
        }
        let of = call_native(image_base, NATIVE_GET_VEHICLE_OF_PED, &[player[0], player[1], 1], 2);
        who == player || who == [of[0], of[1]]
    }
}

/// Whether a mission is on.
pub unsafe fn is_mission_on(image_base: usize) -> bool {
    image_base != 0 && unsafe { read_u8(image_base + MISSION_FLAG_RVA) != 0 }
}

unsafe fn verify_dep_promise_slot(dep_prog: usize, local_idx: u32) -> bool {
    let type_table = unsafe { read_u64(dep_prog + 0x30) as usize };
    if !plausible_ptr(type_table) {
        return false;
    }
    let Some(off) = (local_idx as usize).checked_mul(PROMISE_TYPE_META_STRIDE) else {
        return false;
    };
    let meta = type_table.wrapping_add(off);
    let flags = unsafe { read_u64(meta + 0x08) };
    let alloc_guard = unsafe { read_u32(meta + 0x6c) as i32 };
    let layout = unsafe { read_u32(meta + 0x70) };
    verify_promise_type_meta(flags, alloc_guard, layout)
}

/// The `GtaThread*` that runs now, as listed at `0x9df7858`, or 0. `[tls0 + 0x1478]`, like `rcx`
/// at the script tick (`given`), is what its program runs in, not the thread itself
/// (`0x3de2048`); that one stands there at `+0x08` (`0x3de1f1e`, its number then read at `+0x348`).
pub unsafe fn active_script_thread(given: usize) -> usize {
    // SAFETY: the caller is on the title's script thread, inside a script.
    let runs_in = title_tls()
        .map(|tls0| unsafe { read_u64(tls0 + 0x1478) as usize })
        .filter(|&at| plausible_ptr(at))
        .unwrap_or(given);
    if !plausible_ptr(runs_in) {
        return 0;
    }
    // SAFETY: as above.
    let thread = unsafe { read_u64(runs_in + 0x08) as usize };
    if plausible_ptr(thread) { thread } else { 0 }
}

/// Mirrors `0x192d3f9..0x192d40f`: reads `cur_thread = [tls0 + 0x1478]` and invokes
/// `cur_thread->vtable[+0x20]()` so we inspect the exact `scrProgram*` that
/// `CLONE_PED` / `CREATE_PED` / `CREATE_VEHICLE_REQUEST_EX` will look up `type_id` in.
unsafe fn resolve_active_program(image_base: usize, thread: usize) -> Option<usize> {
    let expected_vt = (image_base + SCR_PROGRAM_VTABLE_RVA) as u64;
    if let Some(tls0) = title_tls() {
        let cur_thread = unsafe { read_u64(tls0 + 0x1478) as usize };
        if plausible_ptr(cur_thread) {
            let vt = unsafe { read_u64(cur_thread) as usize };
            if plausible_ptr(vt) {
                let get_prog_addr = unsafe { read_u64(vt + 0x20) as usize };
                if plausible_ptr(get_prog_addr) {
                    let get_prog: unsafe extern "system" fn(usize) -> usize =
                        unsafe { std::mem::transmute(get_prog_addr) };
                    let prog = unsafe { get_prog(cur_thread) };
                    if plausible_ptr(prog) && unsafe { read_u64(prog) } == expected_vt {
                        return Some(prog);
                    }
                }
            }
        }
    }
    if !plausible_ptr(thread) {
        return None;
    }
    let frame = unsafe { read_u64(thread + 0x48) as usize };
    if !plausible_ptr(frame) {
        return None;
    }
    let prog = unsafe { read_u64(frame + 0x08) as usize };
    if plausible_ptr(prog) && unsafe { read_u64(prog) } == expected_vt {
        Some(prog)
    } else {
        None
    }
}

/// Inspects the active `scrThread*` (`rcx`) and resolves `(prog_hash, LivePromiseTypes)`
/// directly from the live `scrProgram*` used by `0x192d3c0`, validating both
/// `Promise<Ped>` (1303) and `Promise<Vehicle>` (2810) `type_meta` descriptors.
pub unsafe fn inspect_script_thread(
    image_base: usize,
    thread: usize,
) -> Option<(u32, Option<LivePromiseTypes>)> {
    let prog = unsafe { resolve_active_program(image_base, thread)? };
    let expected_vt = (image_base + SCR_PROGRAM_VTABLE_RVA) as u64;
    let prog_hash = unsafe { read_u32(prog + 0x10) };

    let deps_cnt = unsafe { read_u32(prog + 0x144) as usize };
    let deps_ptr = unsafe { read_u64(prog + 0x148) as usize };
    let mut live_types = None;
    if deps_cnt > 0 && deps_cnt <= 256 && plausible_ptr(deps_ptr) {
        for j in 0..deps_cnt {
            let entry = deps_ptr + j * 24;
            let dep_prog = unsafe { read_u64(entry) as usize };
            let base = unsafe { read_u32(entry + 0x10) };
            let end = unsafe { read_u32(entry + 0x14) };
            if !plausible_ptr(dep_prog) || unsafe { read_u64(dep_prog) } != expected_vt {
                continue;
            }
            if unsafe { read_u32(dep_prog + 0x10) } != PROMISE_DEP_HASH {
                continue;
            }
            let ped_id = base.saturating_add(PROMISE_PED_LOCAL_IDX);
            let veh_id = base.saturating_add(PROMISE_VEH_LOCAL_IDX);
            if ped_id < end
                && veh_id < end
                && unsafe { verify_dep_promise_slot(dep_prog, PROMISE_PED_LOCAL_IDX) }
                && unsafe { verify_dep_promise_slot(dep_prog, PROMISE_VEH_LOCAL_IDX) }
            {
                live_types = Some(LivePromiseTypes {
                    ped_type_id: ped_id,
                    veh_type_id: veh_id,
                });
                break;
            }
        }
    }
    Some((prog_hash, live_types))
}

/// Strictly read-only `CBaseModelInfo` lookup by 64-bit model hash (`0xbf810`),
/// returning the raw model-kind byte `[mi + 0x99]` if found.
pub unsafe fn model_info_kind_byte_by_hash(image_base: usize, model_hash: u64) -> Option<u8> {
    if image_base == 0 || model_hash == 0 {
        return None;
    }
    let lookup: unsafe extern "system" fn(u64, *mut u32, u8) -> usize =
        unsafe { std::mem::transmute(image_base + FN_MODEL_INFO_BY_HASH) };
    let mi = unsafe { lookup(model_hash, std::ptr::null_mut(), 0) };
    if !plausible_ptr(mi) {
        return None;
    }
    Some(unsafe { read_u8(mi + MODEL_INFO_KIND_OFF) })
}

/// Strictly read-only check that `model_hash` resolves via `0xbf810` to a `CVehicleModelInfo`
/// (`(BYTE [mi + 0x99] & 7) == 5`, matching `IS_MODEL_A_VEHICLE` `0x5e523c0` and `CREATE_VEHICLE_REQUEST_EX`).
pub unsafe fn is_model_hash_vehicle(image_base: usize, model_hash: u64) -> bool {
    unsafe { model_info_kind_byte_by_hash(image_base, model_hash) }
        .is_some_and(|b| model_kind_matches_actor(b, MODEL_KIND_VEHICLE))
}

/// Strictly read-only 64-bit model hash read (`[ent+0x20] -> 0x4e929d0([+0x5c]) -> [+0x60]`).
pub unsafe fn entity_model_hash(image_base: usize, ent: usize) -> u64 {
    if !plausible_ptr(ent) {
        return 0;
    }
    let arch = unsafe { read_u64(ent + 0x20) as usize };
    if !plausible_ptr(arch) {
        return 0;
    }
    let idx = unsafe { read_u32(arch + 0x5c) };
    let lookup: unsafe extern "system" fn(u32) -> usize =
        unsafe { std::mem::transmute(image_base + FN_MODEL_INFO_LOOKUP) };
    let mi = unsafe { lookup(idx) };
    if !plausible_ptr(mi) {
        return 0;
    }
    unsafe { read_u64(mi + 0x60) }
}

/// Strictly read-only entity -> 16-byte script handle lookup (`0x26adf0(ent, 0)`).
/// Never allocates GUID extensions or mutates the global Swiss table.
pub unsafe fn entity_to_handle_readonly(image_base: usize, ent: usize) -> Option<EntityHandle> {
    if !plausible_ptr(ent) {
        return None;
    }
    let f: unsafe extern "system" fn(usize, u8) -> *const EntityHandle =
        unsafe { std::mem::transmute(image_base + FN_ENTITY_TO_HANDLE_RO) };
    let ptr = unsafe { f(ent, 0) };
    if ptr.is_null() {
        return None;
    }
    let h = unsafe { ptr.read_unaligned() };
    (!is_null_handle(h)).then_some(h)
}

/// Entity -> 16-byte script handle lookup for active playback theatre isolation
/// (`0x26adf0(ent, 1)`). ONLY used during an active playback theatre lease to
/// hide/freeze nearby ambient actors; NEVER called during snapshot capture.
pub unsafe fn entity_to_handle_for_theatre(image_base: usize, ent: usize) -> Option<EntityHandle> {
    if !plausible_ptr(ent) {
        return None;
    }
    let f: unsafe extern "system" fn(usize, u8) -> *const EntityHandle =
        unsafe { std::mem::transmute(image_base + FN_ENTITY_TO_HANDLE_RO) };
    let ptr = unsafe { f(ent, 1) };
    if ptr.is_null() {
        return None;
    }
    let h = unsafe { ptr.read_unaligned() };
    (!is_null_handle(h)).then_some(h)
}

/// The title's own entity -> script handle (`0x2a6520(ent, out, 2)`, some 500 callers). Where
/// `0x26adf0` finds no holder for a handle on the entity, this one adds it (`0x445690`).
const FN_ENTITY_TO_SCRIPT_HANDLE: usize = 0x002A_6520;
/// `u64`: the pool those holders come from. The title stops (`int3`) when it is empty.
const HANDLE_HOLDER_POOL_PTR_RVA: usize = 0x098F_84A0;
/// Holders that must stay free for the title.
const HANDLE_HOLDERS_LEFT_LEAST: u32 = 4096;

/// Whether the pool of handle holders has room for more of ours.
fn holders_to_spare(capacity: u32, in_use: u32) -> bool {
    capacity <= 0x00FF_FFFF
        && capacity.checked_sub(in_use).is_some_and(|free| free >= HANDLE_HOLDERS_LEFT_LEAST)
}

/// Entity -> script handle for things the title's map made (a cone, a chair, luggage): they
/// carry no holder for a handle until a script asks for one, so both lookups above say `None`.
///
/// # Safety
/// Script thread, during a playback theatre lease; `ent` is a live entity. Never during capture.
pub unsafe fn entity_to_handle_made(image_base: usize, ent: usize) -> Option<EntityHandle> {
    if !plausible_ptr(ent) {
        return None;
    }
    let pool = unsafe { read_u64(image_base + HANDLE_HOLDER_POOL_PTR_RVA) as usize };
    if !plausible_ptr(pool)
        || !holders_to_spare(unsafe { read_u32(pool + 0x0C) }, unsafe { read_u32(pool + 0x10) })
    {
        return None;
    }
    let f: unsafe extern "system" fn(usize, *mut EntityHandle, u32) =
        unsafe { std::mem::transmute(image_base + FN_ENTITY_TO_SCRIPT_HANDLE) };
    let mut h: EntityHandle = [0; 2];
    unsafe { f(ent, &mut h, 2) };
    (!is_null_handle(h)).then_some(h)
}

/// Thread-safe handle -> entity pointer lookup (`0x4372d0(&handle)`).
pub unsafe fn handle_to_entity(image_base: usize, handle: EntityHandle) -> usize {
    if is_null_handle(handle) {
        return 0;
    }
    let f: unsafe extern "system" fn(*const EntityHandle) -> usize =
        unsafe { std::mem::transmute(image_base + FN_RESOLVE_SCRIPT_HANDLE) };
    unsafe { f(&handle) }
}

/// Resolves the authoritative main-body animated `crSkeleton*` from `crCreature`
/// (`[ent + 0xd8]`), matching the exact path used by `0x48aa630` (motion-tree
/// composer -> `0x48ab040` / `0x48ab3f0`) and `0x4da4d50` (`crSkeleton::Update`).
/// Never returns a face/hair/attachment sub-skeleton (`[C]`).
pub unsafe fn creature_main_skeleton_ptr(image_base: usize, ent: usize) -> usize {
    if image_base == 0 || !plausible_ptr(ent) {
        return 0;
    }
    let creature = unsafe { read_u64(ent + ENTITY_CREATURE_OFF) as usize };
    if !plausible_ptr(creature) {
        return 0;
    }
    let type_idx = unsafe { read_u8(image_base + CREATURE_SKEL_COMP_TYPE_RVA) as usize };
    if type_idx >= CREATURE_MAX_COMPS {
        return 0;
    }
    let count = unsafe { read_u32(creature + CREATURE_COMP_COUNT_OFF) as usize };
    if count == 0 || count > CREATURE_MAX_COMPS {
        return 0;
    }
    let slot = unsafe { read_u8(creature + CREATURE_COMP_LOOKUP_OFF + type_idx) as usize };
    if slot >= count {
        return 0;
    }
    let comp = unsafe { read_u64(creature + CREATURE_COMP_SLOTS_OFF + slot * 8) as usize };
    if !plausible_ptr(comp) {
        return 0;
    }
    let expected_vt = (image_base + CREATURE_SKEL_COMP_VTABLE_RVA) as u64;
    if unsafe { read_u64(comp) } != expected_vt {
        return 0;
    }
    let skel = unsafe { read_u64(comp + CREATURE_COMP_SKEL_OFF) as usize };
    if plausible_ptr(skel) { skel } else { 0 }
}

/// The skeleton a person's pieces (clothes, hair, hat) are drawn with: `[[creature + 0x80] + 0x40]`
/// (`[C]` `0x3b1b8d`, handed to `0x534dba0`). 0 when there is none.
pub unsafe fn pieces_skeleton_ptr(ent: usize) -> usize {
    if !plausible_ptr(ent) {
        return 0;
    }
    unsafe { creature_pieces_skeleton_ptr(read_u64(ent + ENTITY_CREATURE_OFF) as usize) }
}

/// The same from the creature on.
pub unsafe fn creature_pieces_skeleton_ptr(creature: usize) -> usize {
    if !plausible_ptr(creature) {
        return 0;
    }
    let holder = unsafe { read_u64(creature + 0x80) as usize };
    if !plausible_ptr(holder) {
        return 0;
    }
    let skel = unsafe { read_u64(holder + 0x40) as usize };
    if plausible_ptr(skel) { skel } else { 0 }
}

/// Single authoritative read-only `crSkeleton*` lookup shared by `pose`, `probe`,
/// and `snapshot`:
/// 1. Primary (`[C]`): `crCreature` -> `crCreatureComponentSkeleton` (`vtable 0x667aad0`)
///    -> `[comp + 0x60]` (the exact main-body skeleton driven by `0x48ab040` / `0x48ab3f0`
///    and `0x4da4db0`).
/// 2. Fallback 1: `fwEntity::GetSkeleton` (`0x4e258a0(ent)`).
/// 3. Fallback 2: direct read of `[[ent + 0xf0] + 0x10]`.
pub unsafe fn entity_skeleton_ptr(image_base: usize, ent: usize) -> usize {
    if image_base == 0 || !plausible_ptr(ent) {
        return 0;
    }
    let main_body = unsafe { creature_main_skeleton_ptr(image_base, ent) };
    if plausible_ptr(main_body) {
        return main_body;
    }
    let get_skel: unsafe extern "system" fn(usize) -> usize =
        unsafe { std::mem::transmute(image_base + FN_ENTITY_GET_SKELETON) };
    let primary = unsafe { get_skel(ent) };
    if plausible_ptr(primary) {
        return primary;
    }
    let draw = unsafe { read_u64(ent + 0xF0) as usize };
    if !plausible_ptr(draw) {
        return 0;
    }
    let fallback = unsafe { read_u64(draw + 0x10) as usize };
    if plausible_ptr(fallback) { fallback } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_handle_is_made_when_the_titles_pool_runs_low() {
        assert!(holders_to_spare(20_000, 1_000));
        assert!(!holders_to_spare(20_000, 20_000 - HANDLE_HOLDERS_LEFT_LEAST + 1));
        assert!(!holders_to_spare(20_000, 20_001), "a count that cannot be");
        assert!(!holders_to_spare(u32::MAX, 0), "that is no pool");
    }

    #[test]
    fn euler_and_heading_roundtrip_across_orientations() {
        let cases = [
            (0.0f32, 0.0f32, 0.0f32),
            (0.0, 0.0, 1.25),
            (0.0, 0.0, -2.1),
            (0.35, -0.22, 0.85),
            (-0.4, 0.5, -1.75),
        ];
        for (p, r, y) in cases {
            let basis = basis_from_euler(p, r, y);
            let [ep, er, ey] = euler_from_basis(&basis);
            assert!((ep - p).abs() < 1e-4, "pitch {ep} != {p}");
            assert!((er - r).abs() < 1e-4, "roll {er} != {r}");
            let mut dy = ey - y;
            while dy > std::f32::consts::PI {
                dy -= std::f32::consts::TAU;
            }
            while dy < -std::f32::consts::PI {
                dy += std::f32::consts::TAU;
            }
            assert!(dy.abs() < 1e-4, "yaw {ey} != {y}");
            if p == 0.0 && r == 0.0 {
                let h = heading_from_basis(&basis);
                let mut dh = h - y;
                while dh > std::f32::consts::PI {
                    dh -= std::f32::consts::TAU;
                }
                while dh < -std::f32::consts::PI {
                    dh += std::f32::consts::TAU;
                }
                assert!(dh.abs() < 1e-4, "heading {h} != {y}");
            }
        }
    }

    #[test]
    fn transform_validation_rejects_nan_and_out_of_world_bounds() {
        let mut t = SceneTransform {
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            pos: [-2394.0, -5665.0, 3.8],
        };
        assert!(transform_is_valid(&t));
        t.pos[0] = f32::NAN;
        assert!(!transform_is_valid(&t));
        t.pos[0] = 25_000.0;
        assert!(!transform_is_valid(&t));
        t.pos[0] = 0.0;
        t.axes[0] = [0.0, 0.0, 0.0];
        assert!(!transform_is_valid(&t));
    }

    #[test]
    fn a_new_person_is_dressed_in_the_first_twelve_bytes() {
        let tf = SceneTransform {
            axes: basis_from_euler(0.0, 0.0, 0.75),
            pos: [1.0, 2.0, 3.0],
        };
        let plain = build_create_ped_args(7, &tf, 9);
        let mut args = plain;
        dress(&mut args, [0x1111_2222, 0x3333_4444, 0xff03_0414]);
        assert_eq!(args[8], 0x3333_4444_1111_2222);
        assert_eq!(args[9], 0xff03_0414);
        (args[8], args[9]) = (0, 0);
        assert_eq!(args, plain);
        assert_eq!(variant_key([7, 8, 0xff03_0414], 9, 2), [9, 8, 0x0203_0514]);
        assert_eq!(MAX_OUTFIT_VARIANTS, 255);
        assert_ne!(
            variant_key([7, 8, 0xff03_0414], 9, (MAX_OUTFIT_VARIANTS - 1) as u8)[2] >> 24,
            0xFF
        );
        assert!(names_an_outfit(1, 0x14) && names_an_outfit(1, 4));
        assert!(!names_an_outfit(1, 0x25) && !names_an_outfit(0, 4));
    }

    #[test]
    fn create_ped_args_preserve_64bit_model_hash_and_promise_ped_type_id() {
        assert_eq!(NATIVE_CREATE_PED, 0x04BC_8CF0);
        let model_hash: u64 = 0x1004_a37e_aecc_10a3;
        let tf = SceneTransform {
            axes: basis_from_euler(0.0, 0.0, 0.75),
            pos: [-2392.25, -5661.5, 4.5],
        };
        let ped_type_id: u32 = 2218 + PROMISE_PED_LOCAL_IDX;
        let args = build_create_ped_args(model_hash, &tf, ped_type_id);

        assert_eq!(args[0], model_hash);
        assert_eq!(args[0] >> 32, 0x1004_a37e);
        let unpacked = unpack_vec3([args[1], args[2], 0, 0]);
        assert_eq!(unpacked, tf.pos);
        let hdg = f32::from_bits(args[3] as u32);
        assert!((hdg - 0.75).abs() < 1e-4);
        assert_eq!(args[4], 1); // bMissionEntity = true
        assert_eq!(&args[5..13], &[0; 8]);
        assert_eq!(args[13], u64::from(ped_type_id));
    }

    #[test]
    fn create_vehicle_ex_args_preserve_64bit_model_hash_and_promise_veh_type_id() {
        let model_hash: u64 = 0xf6a2_671d_b763_f034;
        let tf = SceneTransform {
            axes: basis_from_euler(0.0, 0.0, 1.25),
            pos: [-2390.5, -5660.25, 4.75],
        };
        let veh_type_id: u32 = 2218 + PROMISE_VEH_LOCAL_IDX;
        let args = build_create_vehicle_ex_args(model_hash, &tf, veh_type_id);

        assert_eq!(args[0], model_hash);
        assert_eq!(args[0] >> 32, 0xf6a2_671d);
        assert_eq!(args[1], 0);
        assert_eq!(args[2], 0);
        assert_eq!(args[3], 0);
        let unpacked = unpack_vec3([args[4], args[5], 0, 0]);
        assert_eq!(unpacked, tf.pos);
        let hdg = f32::from_bits(args[6] as u32);
        assert!((hdg - 1.25).abs() < 1e-4);
        assert_eq!(args[7], 1); // bMissionEntity=1, bNet=0
        assert_eq!(&args[8..12], &[0, 0, 0, 0]); // +0x46=0, +0x47=0 => direct 64-bit model hash
        assert_eq!(args[12], 0);
        assert_eq!(args[13], u64::from(veh_type_id));
    }

    #[test]
    fn promise_type_meta_and_model_kind_validators_match_retail_layout() {
        // Promise<Ped> (1303) & Promise<Vehicle> (2810) in 0x48391b87.
        assert!(verify_promise_type_meta(0x3025, 0, 0x0003_0020));
        // Stale class[3521] in 0x17ca1d94 (the 08:01 crash cause) and Shared must be rejected.
        assert!(!verify_promise_type_meta(0x1, 0, 0x0));
        assert!(!verify_promise_type_meta(0x902b, 0, 0x0703_0028));
        assert!(!verify_promise_type_meta(0x3025, -1, 0x0003_0020));

        // CBaseModelInfo +0x99 low 3 bits: 5 = vehicle, 6 = ped.
        assert!(model_kind_matches_actor(0x05, MODEL_KIND_VEHICLE));
        assert!(model_kind_matches_actor(0xA5, MODEL_KIND_VEHICLE));
        assert!(!model_kind_matches_actor(0x06, MODEL_KIND_VEHICLE));
        assert!(model_kind_matches_actor(0x06, MODEL_KIND_PED));
        assert!(model_kind_matches_actor(0xF6, MODEL_KIND_PED));
        assert!(!model_kind_matches_actor(0x05, MODEL_KIND_PED));
    }
}
