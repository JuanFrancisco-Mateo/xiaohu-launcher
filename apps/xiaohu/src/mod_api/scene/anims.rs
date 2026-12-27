//! The title's own animations on host-owned people (Director mode, ABI v4).
//!
//! What was read in the retail 1.0.2.1 image (all `[C]` unless marked):
//!
//! - The title has ONE way to play a clip on an entity from outside:
//!   `TASK_SCRIPTED_ANIMATION` (`0x044c15b0`), three slots: the entity (2) and a
//!   pointer to a block of 0x90 bytes. The worker `0x044f2930` hands `block + 8` to
//!   the constructor `0x04a4e870`, which was read to its end: [`clip_block`].
//! - Blend times are SECONDS (`0x02136360` ends a clip that plays once as soon as
//!   the time left is not more than the blend-out).
//! - Flag bit 0 = loop (`task + 0x9d9`), bit 1 = hold the last frame (`0x04a3c410`).
//! - A dictionary is one hash (Jenkins one-at-a-time of the lower-case name) in the
//!   table behind `[0x0ab73ae8]`. It is streamed in parts. Older notes call
//!   `0x04469f80 / 0x04469640 / 0x04469d90` the dictionary natives: those three work
//!   on the PARTICLE store (`PtFxAssetStore`) and never load an animation.
//! - The task itself asks for its dictionary with `0x002d9100(&request, hash, 7, 1, -1)`
//!   and lets go with `0x04d9c190(&request)`. We do the same with a request of our
//!   own, so nothing is entered in a game script's resource list, and nothing of a
//!   script can be released by us.
//! - Moving a person with slot 5 of `SET_ENTITY_COORDS_AND_HEADING` = 0 clears its
//!   tasks (`0x01caad90` -> `0x01c97b40`, the worker of `CLEAR_PED_TASKS_IMMEDIATELY`).
//!   The scene moves its people at every tick, so that slot must be 1 here.
//!
//! Before the capability is offered, [`BYTE_CHECKS`] compares the code this file
//! relies on with the image in memory. One difference and the feature stays off.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use xiaohu_core::mod_api::{
    ANIM_FLAG_HOLD_LAST_FRAME, ANIM_FLAG_LOOP, ANIM_NAME_LEN, ANIM_REFUSED_BAD_REQUEST,
    ANIM_REFUSED_IN_VEHICLE, ANIM_REFUSED_LOAD_TIMEOUT, ANIM_REFUSED_NO_SUCH_CLIP,
    ANIM_REFUSED_NO_SUCH_DICT, ANIM_REFUSED_TITLE, ANIM_REFUSED_TOO_MANY, ANIM_STATE_FINISHED,
    ANIM_STATE_LOADING, ANIM_STATE_NONE, ANIM_STATE_PLAYING, ANIM_STATE_REFUSED, AnimClipInfo,
    AnimRequest, AnimStatus, SceneTransform,
};

use super::natives;

const NATIVE_TASK_SCRIPTED_ANIMATION: usize = 0x044C_15B0;
const NATIVE_STOP_ANIM_TASK: usize = 0x044C_41A0;
const NATIVE_IS_ENTITY_PLAYING_ANIM: usize = 0x03C0_E3E0;
const NATIVE_GET_ENTITY_ANIM_CURRENT_TIME: usize = 0x03C0_9840;

/// `(request*, u32 dict, i32 priority, u8 now, u16 -1)`.
const FN_DICT_REQUEST: usize = 0x002D_9100;
/// `(request*)`.
const FN_DICT_RELEASE: usize = 0x04D9_C190;
/// `(request.object) -> u8`.
const FN_DICT_LOADED: usize = 0x0526_AC00;
/// `(u32 dict, u32 clip, u8 0 = by the table of dictionaries) -> clip*`.
const FN_FIND_CLIP: usize = 0x0139_6220;
/// `(u32* out, u32 part)`.
const FN_PART_REMAP: usize = 0x0031_1360;
/// `(u32 part) -> part dictionary*`, null when it is not in memory.
const FN_PART_DICT: usize = 0x02BA_E1F0;

/// The lock every script native takes around its worker; the same thread may take it again.
const TITLE_LOCK: usize = 0x0AAD_44E0;
const FN_LOCK: usize = 0x0000_4B40;
const FN_UNLOCK: usize = 0x04D9_DAB0;

/// Pointer to the table of all dictionaries.
const DICT_TABLE_PTR: usize = 0x0AB7_3AE8;
/// Pointer to the holder of all open requests.
const DICT_HOLDER_PTR: usize = 0x0AB7_F638;
/// Everything the title can execute lies below this.
const TEXT_END: usize = 0x05F4_1000;
/// The priority the scripted task itself asks with.
const DICT_PRIORITY: i32 = 7;

pub const MAX_ANIMATED: usize = 32;
/// Script ticks a dictionary may take (10 s at 60 a second).
const LOAD_TICKS: u32 = 600;
/// Script ticks until the title must report the clip as playing.
const START_TICKS: u32 = 120;
/// Script ticks a stopped clip may blend out before its record goes.
const STOP_TICKS: u32 = 90;
/// A looping clip that something else cut off is started again this often.
const MAX_RESTARTS: u8 = 3;
const MAX_DICTS: usize = 1 << 18;
const MAX_CLIPS: usize = 4096;

/// `(what, where, bytes)`: the code this file relies on.
#[rustfmt::skip]
const BYTE_CHECKS: &[(&str, usize, &[u8])] = &[
    ("TASK_SCRIPTED_ANIMATION", 0x044C_15B0, &[
        0x56, 0x48, 0x83, 0xEC, 0x40, 0x83, 0x79, 0x10, 0x00, 0x48, 0x89, 0xCE, 0x0F, 0x88, 0x98, 0x00,
    ]),
    ("..reads the block's pointer from slot 2", 0x044C_15CE, &[
        0x48, 0x8B, 0x06, 0x48, 0x8B, 0x0D, 0xA0, 0xCB, 0x70, 0x06, 0x48, 0x8B, 0x50, 0x10,
    ]),
    ("task maker, start", 0x044F_2930, &[
        0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x88,
    ]),
    ("..secondary slot bit at +0x40", 0x044F_29ED, &[
        0x4C, 0x8B, 0x6B, 0x40,
    ]),
    ("..ped path: constructor(task, block+8)", 0x044F_2A62, &[
        0x4C, 0x89, 0xF1, 0x48, 0x89, 0xFA, 0xE8, 0x03, 0xBE, 0x55, 0x00,
    ]),
    ("constructor, start", 0x04A4_E870, &[
        0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x18,
    ]),
    ("..blend out/in +0x18 (+8)", 0x04A4_F470, &[
        0xC5, 0xFA, 0x10, 0x47, 0x18, 0xC4, 0xC1, 0x7A, 0x11, 0x86, 0xDC, 0x00, 0x00, 0x00,
    ]),
    ("..blend out +0x1c", 0x04A4_F47E, &[
        0xC5, 0xFA, 0x10, 0x47, 0x1C, 0xC4, 0xC1, 0x7A, 0x11, 0x86, 0xFC, 0x00, 0x00, 0x00,
    ]),
    ("..mover blend +0x48", 0x04A4_F48C, &[
        0xC5, 0xFA, 0x10, 0x47, 0x48, 0xC4, 0xC1, 0x7A, 0x11, 0x86, 0x1C, 0x01, 0x00, 0x00,
    ]),
    ("..duration +0x20", 0x04A4_F49A, &[
        0x8B, 0x47, 0x20, 0x41, 0x89, 0x86, 0xA0, 0x01, 0x00, 0x00,
    ]),
    ("..flags +0x30", 0x04A4_F4A4, &[
        0x48, 0x8B, 0x57, 0x30, 0x48, 0x85, 0xD2, 0x74, 0x0F,
    ]),
    ("..clip block +0..+0x10", 0x04A4_F51E, &[
        0x8B, 0x07, 0x85, 0xC0, 0x74, 0x24, 0x41, 0x89, 0x46, 0x70, 0x8B, 0x4F, 0x04, 0x41, 0x89, 0x4E,
        0x74, 0xC5, 0xFB, 0x10, 0x47, 0x08, 0xC4, 0xC1, 0x7B, 0x11, 0x46, 0x78, 0xC5, 0xFA, 0x10, 0x47,
        0x10, 0xC4, 0xC1, 0x7A, 0x11, 0x86, 0x94, 0x00, 0x00, 0x00,
    ]),
    ("..dictionary kind +0x80", 0x04A4_F112, &[
        0x8A, 0x87, 0x80, 0x00, 0x00, 0x00, 0x34, 0x01,
    ]),
    ("..facial +0x60", 0x04A4_F587, &[
        0xC5, 0xF8, 0x10, 0x47, 0x64, 0xC5, 0xF8, 0xC6, 0x4F, 0x60, 0x04, 0xC4,
    ]),
    ("STOP_ANIM_TASK", 0x044C_41A0, &[
        0x56, 0x57, 0x48, 0x83, 0xEC, 0x38, 0x83, 0x79, 0x10, 0x00, 0x48, 0x89, 0xCE, 0x78, 0x3E, 0x48,
    ]),
    ("..worker", 0x044E_C5A0, &[
        0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x60, 0xC5, 0xF8, 0x29, 0x74, 0x24,
    ]),
    ("IS_ENTITY_PLAYING_ANIM", 0x03C0_E3E0, &[
        0x56, 0x57, 0x48, 0x83, 0xEC, 0x38, 0x83, 0x79, 0x10, 0x00, 0x48, 0x89, 0xCE, 0x78, 0x47, 0x48,
    ]),
    ("..worker", 0x03C2_C2E0, &[
        0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x41, 0xF6, 0xC1, 0x01, 0x75, 0x0C, 0x31, 0xDB, 0x89,
    ]),
    ("GET_ENTITY_ANIM_CURRENT_TIME", 0x03C0_9840, &[
        0x56, 0x57, 0x48, 0x83, 0xEC, 0x38, 0x83, 0x79, 0x10, 0x00, 0x48, 0x89, 0xCE, 0x78, 0x4C, 0x48,
    ]),
    ("..worker", 0x03C3_1080, &[
        0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x48, 0xC5, 0xF8, 0x10, 0x01, 0x89, 0xD7, 0x44,
    ]),
    ("dictionary request", 0x002D_9100, &[
        0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x44, 0x0F,
    ]),
    ("dictionary release", 0x04D9_C190, &[
        0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x01, 0x48, 0x85, 0xC0, 0x74,
    ]),
    ("dictionary loaded", 0x0526_AC00, &[
        0x48, 0x85, 0xC9, 0x0F, 0x85, 0x07, 0x00, 0x00, 0x00, 0x31, 0xC0, 0xC3,
    ]),
    ("..switch", 0x0526_AC10, &[
        0xB8, 0x02, 0x02, 0x00, 0x00, 0x48, 0x8D, 0x15, 0x68, 0x1A, 0x4E, 0x01, 0xC4, 0xE2, 0x78, 0xF7,
        0x41, 0x10, 0x48, 0x63, 0x04, 0x82, 0x48, 0x01, 0xD0, 0xFF, 0xE0, 0x48, 0x83,
    ]),
    ("find clip", 0x0139_6220, &[
        0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x89, 0xCE, 0x89, 0x54, 0x24, 0x34,
    ]),
    ("..logical table", 0x0139_6295, &[
        0x48, 0x8B, 0x05, 0x4C, 0xD8, 0x7D, 0x09, 0x44, 0x8B, 0x40, 0x20,
    ]),
    ("part remap", 0x0031_1360, &[
        0x56, 0x53, 0x85, 0xD2, 0x74, 0x67, 0x44, 0x8B, 0x0D, 0xB3, 0xE0, 0x8C, 0x07, 0x45, 0x85, 0xC9,
    ]),
    ("part dictionary", 0x02BA_E1F0, &[
        0x56, 0x48, 0x83, 0xEC, 0x20, 0x85, 0xC9, 0x0F, 0x84, 0x83, 0x00, 0x00, 0x00, 0x89, 0xC8, 0x31,
    ]),
    ("warp native", 0x03C1_35B0, &[
        0x56, 0x57, 0x48, 0x83, 0xEC, 0x58, 0x83, 0x79, 0x10, 0x00, 0x48, 0x89, 0xCE, 0x78, 0x64, 0x48,
    ]),
    ("..slot 5 keep tasks", 0x03C1_35E0, &[
        0x83, 0x78, 0x28, 0x00,
    ]),
    ("end of clip: hold bit", 0x04A3_C410, &[
        0x40, 0x8A, 0xBE, 0x00, 0x05, 0x00, 0x00, 0x40, 0x80, 0xE7, 0x02, 0x40, 0xD0, 0xEF,
    ]),
    ("loop bit", 0x04A4_F83B, &[
        0x8A, 0x86, 0x00, 0x05, 0x00, 0x00, 0x24, 0x01, 0x88, 0x86, 0xD9, 0x09, 0x00, 0x00,
    ]),
    ("..takes the natives' lock", 0x044C_15C2, &[
        0x48, 0x8D, 0x0D, 0x17, 0x2F, 0x61, 0x06, 0xE8, 0x72, 0x35, 0xB4, 0xFB,
    ]),
    ("lock", 0x0000_4B40, &[
        0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x8B, 0x69, 0x1C, 0x48,
    ]),
    ("unlock", 0x04D9_DAB0, &[
        0x48, 0x8B, 0x01, 0xFF, 0x49, 0x10, 0x75, 0x2A, 0x49, 0xB8, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF,
    ]),
];

/// Compares [`BYTE_CHECKS`] with the mapped image; names the first difference.
///
/// # Safety
/// `base .. base + size` is the mapped title image.
pub unsafe fn code_is_known(base: usize, size: usize) -> Result<(), &'static str> {
    for &(what, rva, bytes) in BYTE_CHECKS {
        if rva + bytes.len() > size {
            return Err(what);
        }
        let there = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, bytes.len()) };
        if there != bytes {
            return Err(what);
        }
    }
    Ok(())
}

static AVAILABLE: AtomicBool = AtomicBool::new(false);

/// Called once from `scene::install`. Nothing is hooked.
///
/// # Safety
/// `base .. base + size` is the mapped title image.
pub unsafe fn install(base: usize, size: usize) -> bool {
    let known = unsafe { code_is_known(base, size) };
    if let Err(what) = known {
        tracing::warn!(
            what,
            "scene-anims: the title's code differs here, animations stay off"
        );
    }
    AVAILABLE.store(known.is_ok(), Ordering::Release);
    known.is_ok()
}

pub fn is_available() -> bool {
    AVAILABLE.load(Ordering::Acquire)
}

// ---------------------------------------------------------------------------
// The block of TASK_SCRIPTED_ANIMATION
// ---------------------------------------------------------------------------

#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipBlock {
    /// Not read by the title.
    pub head: [u32; 2],
    pub dict: u32,
    pub clip: u32,
    pub start_phase: f32,
    pub rate: f32,
    pub weight: f32,
    /// Bone filter; 0 = the whole body.
    pub filter: u32,
    pub blend_in_s: f32,
    pub blend_out_s: f32,
    /// -1 = as long as the clip is.
    pub duration_ms: i32,
    /// Phase given from outside (0 = the clip runs by itself).
    pub phase_control: [u32; 2],
    pub ik_flags: u32,
    pub flags: u64,
    /// Bit 0 = second task slot (over another task).
    pub slot_flags: u64,
    pub more_flags: u64,
    /// Below 0 = as `blend_in_s`.
    pub mover_blend_s: f32,
    pub unused_54: u32,
    pub origin: [f32; 4],
    pub turn: [f32; 4],
    pub face_clip: u32,
    pub face_data: [u32; 3],
    /// 1 = `dict` is a hash of the table of dictionaries (the usual way).
    pub by_table: u32,
    pub tail: u32,
}

const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<ClipBlock>() == 0x90);
    assert!(offset_of!(ClipBlock, dict) == 0x08);
    assert!(offset_of!(ClipBlock, start_phase) == 0x10);
    assert!(offset_of!(ClipBlock, rate) == 0x14);
    assert!(offset_of!(ClipBlock, filter) == 0x1C);
    assert!(offset_of!(ClipBlock, blend_in_s) == 0x20);
    assert!(offset_of!(ClipBlock, duration_ms) == 0x28);
    assert!(offset_of!(ClipBlock, phase_control) == 0x2C);
    assert!(offset_of!(ClipBlock, ik_flags) == 0x34);
    assert!(offset_of!(ClipBlock, flags) == 0x38);
    assert!(offset_of!(ClipBlock, slot_flags) == 0x40);
    assert!(offset_of!(ClipBlock, more_flags) == 0x48);
    assert!(offset_of!(ClipBlock, mover_blend_s) == 0x50);
    assert!(offset_of!(ClipBlock, origin) == 0x58);
    assert!(offset_of!(ClipBlock, turn) == 0x68);
    assert!(offset_of!(ClipBlock, face_clip) == 0x78);
    assert!(offset_of!(ClipBlock, by_table) == 0x88);
};

/// The block for one request. All flags but "loop" and "hold" stay 0, which is what
/// the title's own code passes for a plain clip: no physics, no interruption rules.
pub fn clip_block(req: &AnimRequest) -> ClipBlock {
    let mut flags = 0u64;
    if req.flags & ANIM_FLAG_LOOP != 0 {
        flags |= 1;
    } else if req.flags & ANIM_FLAG_HOLD_LAST_FRAME != 0 {
        flags |= 2;
    }
    ClipBlock {
        head: [0; 2],
        dict: req.dict_hash,
        clip: req.clip_hash,
        start_phase: req.start_phase,
        rate: req.rate,
        weight: 1.0,
        filter: 0,
        blend_in_s: req.blend_in_s,
        blend_out_s: req.blend_out_s,
        duration_ms: -1,
        phase_control: [0; 2],
        ik_flags: 0,
        flags,
        slot_flags: 0,
        more_flags: 0,
        mover_blend_s: -1.0,
        unused_54: 0,
        origin: [0.0; 4],
        turn: [0.0; 4],
        face_clip: 0,
        face_data: [0; 3],
        by_table: 1,
        tail: 0,
    }
}

pub fn request_is_valid(req: &AnimRequest) -> bool {
    let time = |v: f32| v.is_finite() && (0.0..=10.0).contains(&v);
    req.size as usize == size_of::<AnimRequest>()
        && req.dict_hash != 0
        && req.clip_hash != 0
        && req.flags & !(ANIM_FLAG_LOOP | ANIM_FLAG_HOLD_LAST_FRAME) == 0
        && time(req.blend_in_s)
        && time(req.blend_out_s)
        && req.rate.is_finite()
        && (0.05..=4.0).contains(&req.rate)
        && req.start_phase.is_finite()
        && (0.0..1.0).contains(&req.start_phase)
}

// ---------------------------------------------------------------------------
// The title behind a trait, so the order of calls is tested without the game
// ---------------------------------------------------------------------------

/// The title's request record (16 bytes), kept by us.
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DictHold {
    object: usize,
    priority: u32,
    /// Not the title's: whose hash this is.
    dict: u32,
}

pub trait Title {
    fn dict_exists(&mut self, dict: u32) -> bool;
    fn hold(&mut self, dict: u32) -> Option<DictHold>;
    fn release(&mut self, hold: DictHold);
    fn loaded(&mut self, hold: &DictHold) -> bool;
    /// Length in seconds, `None` when the dictionary has no such clip.
    fn clip_length(&mut self, dict: u32, clip: u32) -> Option<f32>;
    fn start(&mut self, ped: natives::EntityHandle, block: &ClipBlock);
    fn stop(&mut self, ped: natives::EntityHandle, dict: u32, clip: u32, blend_out_s: f32);
    fn playing(&mut self, ped: natives::EntityHandle, dict: u32, clip: u32) -> bool;
    fn phase(&mut self, ped: natives::EntityHandle, dict: u32, clip: u32) -> f32;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Loading { ticks: u32 },
    Starting { ticks: u32 },
    Playing,
    Stopping { ticks: u32 },
    Finished,
    Refused { why: u32 },
}

#[derive(Clone, Debug)]
struct Actor {
    lease_id: u64,
    puppet_id: u64,
    req: AnimRequest,
    stage: Stage,
    hold: Option<DictHold>,
    /// The clip the title was last told to play on this person.
    on_title: Option<(u32, u32)>,
    length_s: f32,
    phase: f32,
    restarts: u8,
    last_root: Option<SceneTransform>,
}

/// What `puppets.rs` knows about one person at this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    /// Still being made.
    Coming,
    Ready(natives::EntityHandle),
    InVehicle,
    Gone,
}

/// All running animations of a scene.
#[derive(Debug, Default)]
pub struct AnimBook {
    actors: Vec<Actor>,
}

impl AnimBook {
    /// 1 = taken, below 0 = refused (`-ANIM_REFUSED_..`).
    pub fn play(&mut self, lease_id: u64, puppet_id: u64, req: &AnimRequest) -> i32 {
        if !request_is_valid(req) {
            return -(ANIM_REFUSED_BAD_REQUEST as i32);
        }
        if let Some(actor) = self.find_mut(lease_id, puppet_id) {
            // The clip that runs now stays until the new one is in memory: the title's
            // own task keeps its dictionary, so ours can go to the new one at once.
            actor.req = *req;
            actor.stage = Stage::Loading { ticks: 0 };
            actor.phase = 0.0;
            actor.length_s = 0.0;
            actor.restarts = 0;
            return 1;
        }
        if self.actors.len() >= MAX_ANIMATED {
            return -(ANIM_REFUSED_TOO_MANY as i32);
        }
        self.actors.push(Actor {
            lease_id,
            puppet_id,
            req: *req,
            stage: Stage::Loading { ticks: 0 },
            hold: None,
            on_title: None,
            length_s: 0.0,
            phase: 0.0,
            restarts: 0,
            last_root: None,
        });
        1
    }

    pub fn stop(&mut self, lease_id: u64, puppet_id: u64, blend_out_s: f32) -> bool {
        if !blend_out_s.is_finite() || !(0.0..=10.0).contains(&blend_out_s) {
            return false;
        }
        let Some(actor) = self.find_mut(lease_id, puppet_id) else {
            return false;
        };
        actor.req.blend_out_s = blend_out_s;
        actor.stage = Stage::Stopping { ticks: 0 };
        true
    }

    pub fn status(&self, lease_id: u64, puppet_id: u64) -> AnimStatus {
        let mut out = AnimStatus {
            size: size_of::<AnimStatus>() as u32,
            ..AnimStatus::default()
        };
        let Some(actor) = self
            .actors
            .iter()
            .find(|a| a.lease_id == lease_id && a.puppet_id == puppet_id)
        else {
            return out;
        };
        out.dict_hash = actor.req.dict_hash;
        out.clip_hash = actor.req.clip_hash;
        out.phase = actor.phase;
        out.length_s = actor.length_s;
        out.state = match actor.stage {
            Stage::Loading { .. } | Stage::Starting { .. } => ANIM_STATE_LOADING,
            Stage::Playing => ANIM_STATE_PLAYING,
            Stage::Stopping { .. } => ANIM_STATE_NONE,
            Stage::Finished => ANIM_STATE_FINISHED,
            Stage::Refused { why } => {
                out.refusal = why;
                ANIM_STATE_REFUSED
            }
        };
        out
    }

    fn find_mut(&mut self, lease_id: u64, puppet_id: u64) -> Option<&mut Actor> {
        self.actors
            .iter_mut()
            .find(|a| a.lease_id == lease_id && a.puppet_id == puppet_id)
    }

    /// The title's task moves this person's bones now: no recorded pose over it, and
    /// moving the person must not clear its tasks.
    pub fn owns_pose(&self, puppet_id: u64) -> bool {
        self.actors.iter().any(|a| {
            a.puppet_id == puppet_id
                && a.on_title.is_some()
                && !matches!(a.stage, Stage::Finished | Stage::Refused { .. })
        })
    }

    /// Remembers where an animated person was put; `true` when it already stands there.
    pub fn root_is_unchanged(&mut self, puppet_id: u64, to: &SceneTransform) -> bool {
        let Some(a) = self.actors.iter_mut().find(|a| a.puppet_id == puppet_id) else {
            return false;
        };
        if a.last_root.as_ref() == Some(to) {
            return true;
        }
        a.last_root = Some(*to);
        false
    }

    pub fn is_empty(&self) -> bool {
        self.actors.is_empty()
    }

    /// One script tick. `at` answers for `(scene, person)`; an unknown one is `Gone`.
    pub fn tick(&mut self, title: &mut impl Title, at: impl Fn(u64, u64) -> Presence) {
        self.actors.retain_mut(|a| {
            let presence = at(a.lease_id, a.puppet_id);
            let keep = a.step(title, presence);
            if !keep && let Some(hold) = a.hold.take() {
                title.release(hold);
            }
            keep
        });
    }
}

impl Actor {
    fn refuse(&mut self, title: &mut impl Title, why: u32) {
        if let Some(hold) = self.hold.take() {
            title.release(hold);
        }
        tracing::info!(
            puppet_id = self.puppet_id,
            dict = format_args!("{:#010x}", self.req.dict_hash),
            clip = format_args!("{:#010x}", self.req.clip_hash),
            why,
            "scene-anims: refused"
        );
        self.stage = Stage::Refused { why };
    }

    /// `false` = this record is done with and goes.
    fn step(&mut self, title: &mut impl Title, presence: Presence) -> bool {
        let ped = match presence {
            Presence::Gone => return false,
            Presence::Coming => return true,
            Presence::InVehicle => {
                if matches!(self.stage, Stage::Stopping { .. }) {
                    return false;
                }
                if !matches!(self.stage, Stage::Refused { .. } | Stage::Finished) {
                    self.on_title = None;
                    self.refuse(title, ANIM_REFUSED_IN_VEHICLE);
                }
                return true;
            }
            Presence::Ready(ped) => ped,
        };
        let dict = self.req.dict_hash;
        let clip = self.req.clip_hash;
        match self.stage {
            Stage::Loading { ticks } => {
                if self.hold.is_some_and(|h| h.dict != dict)
                    && let Some(old) = self.hold.take()
                {
                    title.release(old);
                }
                if self.hold.is_none() && title.dict_exists(dict) {
                    self.hold = title.hold(dict);
                }
                let Some(hold) = self.hold else {
                    self.refuse(title, ANIM_REFUSED_NO_SUCH_DICT);
                    return true;
                };
                if !title.loaded(&hold) {
                    if ticks >= LOAD_TICKS {
                        self.refuse(title, ANIM_REFUSED_LOAD_TIMEOUT);
                    } else {
                        self.stage = Stage::Loading { ticks: ticks + 1 };
                    }
                    return true;
                }
                let Some(length) = title.clip_length(dict, clip) else {
                    self.refuse(title, ANIM_REFUSED_NO_SUCH_CLIP);
                    return true;
                };
                self.length_s = length;
                title.start(ped, &clip_block(&self.req));
                self.on_title = Some((dict, clip));
                self.last_root = None;
                self.stage = Stage::Starting { ticks: 0 };
            }
            Stage::Starting { ticks } => {
                if title.playing(ped, dict, clip) {
                    self.phase = title.phase(ped, dict, clip);
                    self.stage = Stage::Playing;
                } else if ticks >= START_TICKS {
                    self.on_title = None;
                    self.refuse(title, ANIM_REFUSED_TITLE);
                } else {
                    self.stage = Stage::Starting { ticks: ticks + 1 };
                }
            }
            Stage::Playing => {
                if title.playing(ped, dict, clip) {
                    self.phase = title.phase(ped, dict, clip);
                } else if self.req.flags & ANIM_FLAG_LOOP != 0 && self.restarts < MAX_RESTARTS {
                    self.restarts += 1;
                    self.on_title = None;
                    self.stage = Stage::Loading { ticks: 0 };
                } else {
                    self.on_title = None;
                    self.phase = 1.0;
                    if let Some(hold) = self.hold.take() {
                        title.release(hold);
                    }
                    self.stage = Stage::Finished;
                }
            }
            Stage::Stopping { ticks } => {
                let Some((dict, clip)) = self.on_title else {
                    return false;
                };
                if ticks == 0 {
                    title.stop(ped, dict, clip, self.req.blend_out_s);
                } else if ticks >= STOP_TICKS || !title.playing(ped, dict, clip) {
                    return false;
                }
                self.stage = Stage::Stopping { ticks: ticks + 1 };
            }
            Stage::Finished | Stage::Refused { .. } => {}
        }
        true
    }
}

// ---------------------------------------------------------------------------
// The live title
// ---------------------------------------------------------------------------

/// The title under `base`, on its script thread inside `GcMutatorGuard`. Holds the lock of
/// the script natives while it lives: the workers called here expect it to be taken.
pub struct LiveTitle {
    base: usize,
}

type LockFn = unsafe extern "system" fn(usize);

impl Drop for LiveTitle {
    fn drop(&mut self) {
        let unlock: LockFn = unsafe { std::mem::transmute(self.base + FN_UNLOCK) };
        unsafe { unlock(self.base + TITLE_LOCK) };
    }
}

impl LiveTitle {
    /// # Safety
    /// Script thread, GC mutator held, retail 1.0.2.1 mapped at `base`, [`is_available`].
    pub unsafe fn new(base: usize) -> Self {
        let lock: LockFn = unsafe { std::mem::transmute(base + FN_LOCK) };
        unsafe { lock(base + TITLE_LOCK) };
        Self { base }
    }

    fn find_clip(&self, dict: u32, clip: u32) -> Option<usize> {
        type Find = unsafe extern "system" fn(u32, u32, u8) -> usize;
        let find: Find = unsafe { std::mem::transmute(self.base + FN_FIND_CLIP) };
        let p = unsafe { find(dict, clip, 0) };
        natives::plausible_ptr(p).then_some(p)
    }

    /// Fifth entry of the clip's method table: its length in seconds.
    fn length_of(&self, clip: usize) -> f32 {
        let table = unsafe { natives::read_u64(clip) } as usize;
        if !natives::plausible_ptr(table) {
            return 0.0;
        }
        let method = unsafe { natives::read_u64(table + 0x20) } as usize;
        if !(self.base..self.base + TEXT_END).contains(&method) {
            return 0.0;
        }
        type Length = unsafe extern "system" fn(usize) -> f32;
        let length: Length = unsafe { std::mem::transmute(method) };
        let s = unsafe { length(clip) };
        if s.is_finite() && (0.0..3600.0).contains(&s) {
            s
        } else {
            0.0
        }
    }

    /// Whether the title still knows the object of `hold` under its hash. After a
    /// change of world the holder may have been emptied; then nothing is to be given back.
    fn still_held(&self, hold: &DictHold) -> bool {
        let holder = unsafe { natives::read_u64(self.base + DICT_HOLDER_PTR) } as usize;
        natives::plausible_ptr(holder)
            && unsafe { chained_find(holder + 0x50, hold.dict) } == Some(hold.object)
    }
}

/// `{nodes**, u32 count}` with nodes `{u64 key, value, next}`.
unsafe fn chained_find(map: usize, key: u32) -> Option<usize> {
    let heads = unsafe { natives::read_u64(map) } as usize;
    let count = unsafe { natives::read_u32(map + 8) };
    if !natives::plausible_ptr(heads) || count == 0 {
        return None;
    }
    let mut node = unsafe { natives::read_u64(heads + (key % count) as usize * 8) } as usize;
    for _ in 0..4096 {
        if !natives::plausible_ptr(node) {
            return None;
        }
        if unsafe { natives::read_u64(node) } == u64::from(key) {
            return Some(unsafe { natives::read_u64(node + 8) } as usize);
        }
        node = unsafe { natives::read_u64(node + 16) } as usize;
    }
    None
}

impl Title for LiveTitle {
    fn dict_exists(&mut self, dict: u32) -> bool {
        let table = unsafe { natives::read_u64(self.base + DICT_TABLE_PTR) } as usize;
        natives::plausible_ptr(table) && unsafe { table_slot(table, dict) }.is_some()
    }

    fn hold(&mut self, dict: u32) -> Option<DictHold> {
        type Request = unsafe extern "system" fn(*mut DictHold, u32, i32, u32, u32);
        let request: Request = unsafe { std::mem::transmute(self.base + FN_DICT_REQUEST) };
        let mut hold = DictHold {
            object: 0,
            priority: 0xFFFF,
            dict,
        };
        unsafe { request(&mut hold, dict, DICT_PRIORITY, 1, 0xFFFF) };
        natives::plausible_ptr(hold.object).then_some(hold)
    }

    fn release(&mut self, mut hold: DictHold) {
        if !self.still_held(&hold) {
            tracing::info!(
                dict = format_args!("{:#010x}", hold.dict),
                "scene-anims: the title dropped this dictionary by itself"
            );
            return;
        }
        type Release = unsafe extern "system" fn(*mut DictHold);
        let release: Release = unsafe { std::mem::transmute(self.base + FN_DICT_RELEASE) };
        unsafe { release(&mut hold) };
    }

    fn loaded(&mut self, hold: &DictHold) -> bool {
        type Loaded = unsafe extern "system" fn(usize) -> u8;
        let loaded: Loaded = unsafe { std::mem::transmute(self.base + FN_DICT_LOADED) };
        self.still_held(hold) && unsafe { loaded(hold.object) } & 1 != 0
    }

    fn clip_length(&mut self, dict: u32, clip: u32) -> Option<f32> {
        self.find_clip(dict, clip).map(|c| self.length_of(c))
    }

    fn start(&mut self, ped: natives::EntityHandle, block: &ClipBlock) {
        let at = std::ptr::from_ref(block) as u64;
        unsafe {
            natives::call_native(
                self.base,
                NATIVE_TASK_SCRIPTED_ANIMATION,
                &[ped[0], ped[1], at],
                0,
            );
        }
        tracing::info!(
            dict = format_args!("{:#010x}", block.dict),
            clip = format_args!("{:#010x}", block.clip),
            flags = block.flags,
            "scene-anims: started"
        );
    }

    fn stop(&mut self, ped: natives::EntityHandle, dict: u32, clip: u32, blend_out_s: f32) {
        unsafe {
            natives::call_native(
                self.base,
                NATIVE_STOP_ANIM_TASK,
                &[
                    ped[0],
                    ped[1],
                    u64::from(dict),
                    u64::from(clip),
                    u64::from(blend_out_s.to_bits()),
                ],
                0,
            );
        }
    }

    fn playing(&mut self, ped: natives::EntityHandle, dict: u32, clip: u32) -> bool {
        let ret = unsafe {
            natives::call_native(
                self.base,
                NATIVE_IS_ENTITY_PLAYING_ANIM,
                &[ped[0], ped[1], u64::from(dict), u64::from(clip), 1],
                1,
            )
        };
        ret[0] & 0xFF != 0
    }

    fn phase(&mut self, ped: natives::EntityHandle, dict: u32, clip: u32) -> f32 {
        let ret = unsafe {
            natives::call_native(
                self.base,
                NATIVE_GET_ENTITY_ANIM_CURRENT_TIME,
                &[ped[0], ped[1], u64::from(dict), u64::from(clip)],
                1,
            )
        };
        let phase = f32::from_bits(ret[0] as u32);
        if phase.is_finite() {
            phase.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

// ---------------------------------------------------------------------------
// The table of dictionaries and the clips of a loaded one (reading only)
// ---------------------------------------------------------------------------

/// Table: `+0x20` u32 number of groups (a power of two), `+0x28` the groups. A group is
/// 0x110 bytes: 16 marks, then 16 entries `{u32 hash, 12 bytes}`. A mark is the low
/// 7 bits of the hash; empty and deleted entries have bit 7 set.
const GROUP_BYTES: usize = 0x110;

unsafe fn table_groups(table: usize) -> Option<(usize, u32)> {
    let groups = unsafe { natives::read_u32(table + 0x20) };
    let at = unsafe { natives::read_u64(table + 0x28) } as usize;
    let good = groups.is_power_of_two()
        && (groups as usize) * 16 <= MAX_DICTS
        && natives::plausible_ptr(at);
    good.then_some((at, groups))
}

unsafe fn table_slot(table: usize, hash: u32) -> Option<usize> {
    let (at, groups) = unsafe { table_groups(table) }?;
    if hash == 0 {
        return None;
    }
    let mut group = (hash >> 7) & (groups - 1);
    for _ in 0..groups {
        let g = at + group as usize * GROUP_BYTES;
        let mut open = false;
        for i in 0..16 {
            let mark = unsafe { natives::read_u8(g + i) };
            open |= mark == 0x80;
            if mark == (hash & 0x7F) as u8 {
                let entry = g + 0x10 + i * 0x10;
                if unsafe { natives::read_u32(entry) } == hash {
                    return Some(entry + 4);
                }
            }
        }
        if open {
            return None;
        }
        group = (group + 1) & (groups - 1);
    }
    None
}

unsafe fn table_hashes(table: usize) -> Vec<u32> {
    let Some((at, groups)) = (unsafe { table_groups(table) }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for group in 0..groups as usize {
        let g = at + group * GROUP_BYTES;
        for i in 0..16 {
            let mark = unsafe { natives::read_u8(g + i) };
            let hash = unsafe { natives::read_u32(g + 0x10 + i * 0x10) };
            // The mark repeats 7 bits of the hash: an entry that does not agree is none.
            if mark & 0x80 == 0 && hash != 0 && mark == (hash & 0x7F) as u8 {
                out.push(hash);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The parts of a dictionary: their number in bits 23..30 of the entry, their hashes
/// behind it (up to two) or in the list at `table + 0x68`.
unsafe fn dict_parts(table: usize, slot: usize) -> Vec<u32> {
    let word = unsafe { natives::read_u32(slot) };
    let count = ((word >> 23) & 0x7F) as usize;
    let first = if count < 3 {
        slot + 4
    } else {
        let list = unsafe { natives::read_u64(table + 0x68) } as usize;
        if list < 0x1_0000 {
            return Vec::new();
        }
        list + unsafe { natives::read_u32(slot + 4) } as usize * 4
    };
    (0..count)
        .map(|i| unsafe { natives::read_u32(first + i * 4) })
        .collect()
}

/// `(clip hash, clip*)` of a part in memory: `+0x48` lists, `+0x50` their number,
/// nodes `{u64 key (low half = clip), clip*, next}`.
unsafe fn part_clips(part: usize, out: &mut Vec<(u32, usize)>) {
    let heads = unsafe { natives::read_u64(part + 0x48) } as usize;
    let count = unsafe { natives::read_u32(part + 0x50) } as usize;
    if !natives::plausible_ptr(heads) || count > 1 << 16 {
        return;
    }
    for i in 0..count {
        let mut node = unsafe { natives::read_u64(heads + i * 8) } as usize;
        while natives::plausible_ptr(node) && out.len() < MAX_CLIPS {
            let key = unsafe { natives::read_u64(node) } as u32;
            let clip = unsafe { natives::read_u64(node + 8) } as usize;
            if key != 0 && natives::plausible_ptr(clip) {
                out.push((key, clip));
            }
            node = unsafe { natives::read_u64(node + 16) } as usize;
        }
    }
}

/// The name a pointer leads to, if that memory is there and holds one.
fn read_name(at: usize) -> Option<[u8; ANIM_NAME_LEN]> {
    printable_name(text_at(at)?)
}

/// Up to 256 bytes behind a pointer, if that memory can be read.
fn text_at(at: usize) -> Option<&'static [u8]> {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
        PAGE_GUARD, PAGE_READONLY, PAGE_READWRITE, PAGE_WRITECOPY, VirtualQuery,
    };
    const READABLE: u32 = PAGE_READONLY
        | PAGE_READWRITE
        | PAGE_WRITECOPY
        | PAGE_EXECUTE_READ
        | PAGE_EXECUTE_READWRITE;
    if !(0x1_0000..0x0000_8000_0000_0000).contains(&at) {
        return None;
    }
    let mut region = MEMORY_BASIC_INFORMATION::default();
    if unsafe { VirtualQuery(at as _, &mut region, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0
        || region.State != MEM_COMMIT
        || region.Protect & PAGE_GUARD != 0
        || region.Protect & READABLE == 0
    {
        return None;
    }
    let room = (region.BaseAddress as usize + region.RegionSize).saturating_sub(at);
    Some(unsafe { std::slice::from_raw_parts(at as *const u8, room.min(256)) })
}

/// The text in front of the first 0 without its folders; `None` if it is no name.
fn printable_name(bytes: &[u8]) -> Option<[u8; ANIM_NAME_LEN]> {
    let end = bytes.iter().position(|&b| b == 0)?;
    let text = &bytes[..end];
    if !text.iter().all(|&b| (0x21..0x7F).contains(&b)) {
        return None;
    }
    let short = text.rsplit(|&b| b == b'/' || b == b'\\').next()?;
    if short.iter().filter(|b| b.is_ascii_alphabetic()).count() < 3 {
        return None;
    }
    let mut out = [0u8; ANIM_NAME_LEN];
    let n = short.len().min(ANIM_NAME_LEN - 1);
    out[..n].copy_from_slice(&short[..n]);
    Some(out)
}

#[derive(Debug, Default)]
struct Browse {
    dict: u32,
    hold: Option<DictHold>,
    ticks: u32,
    /// 0 = loading, 1 = `clips` is good, below 0 = refusal.
    result: i32,
    clips: Vec<AnimClipInfo>,
}

#[derive(Debug)]
struct Catalogue {
    dicts: Vec<u32>,
    browse: Browse,
}

static CATALOGUE: Mutex<Catalogue> = Mutex::new(Catalogue {
    dicts: Vec::new(),
    browse: Browse {
        dict: 0,
        hold: None,
        ticks: 0,
        result: 0,
        clips: Vec::new(),
    },
});
/// Set by the first question, so nobody pays who never asks.
static CATALOGUE_WANTED: AtomicBool = AtomicBool::new(false);

/// -1 = not known yet (ask again next tick), 0 = no, 1 = yes.
pub fn dict_known(dict: u32) -> i32 {
    CATALOGUE_WANTED.store(true, Ordering::Release);
    let c = CATALOGUE.lock().unwrap_or_else(|e| e.into_inner());
    if c.dicts.is_empty() {
        return -1;
    }
    i32::from(c.dicts.binary_search(&dict).is_ok())
}

/// Copies up to `out.len()` hashes in rising order, returns how many there are.
pub fn list_dicts(out: &mut [u32]) -> u32 {
    CATALOGUE_WANTED.store(true, Ordering::Release);
    let c = CATALOGUE.lock().unwrap_or_else(|e| e.into_inner());
    let n = out.len().min(c.dicts.len());
    out[..n].copy_from_slice(&c.dicts[..n]);
    c.dicts.len() as u32
}

/// 1 = ready, 0 = loading, below 0 = refusal. Loads one dictionary at a time and lets
/// it go again as soon as the list is copied.
pub fn list_clips(dict: u32, out: &mut [AnimClipInfo], total: &mut u32) -> i32 {
    *total = 0;
    if dict == 0 {
        return -(ANIM_REFUSED_BAD_REQUEST as i32);
    }
    CATALOGUE_WANTED.store(true, Ordering::Release);
    let mut c = CATALOGUE.lock().unwrap_or_else(|e| e.into_inner());
    if c.browse.dict != dict {
        // The old hold stays in the record: the next script tick gives it back before
        // it asks for the new one.
        c.browse = Browse {
            dict,
            hold: c.browse.hold,
            ..Browse::default()
        };
        return 0;
    }
    if c.browse.result == 1 {
        let n = out.len().min(c.browse.clips.len());
        out[..n].copy_from_slice(&c.browse.clips[..n]);
        *total = c.browse.clips.len() as u32;
    }
    c.browse.result
}

/// Once per script tick after the people. One atomic read while nobody has asked.
///
/// # Safety
/// As [`LiveTitle::new`].
pub unsafe fn catalogue_tick(base: usize, world_ready: bool) {
    if census::wanted() && is_available() {
        unsafe { census::tick(base, world_ready) };
    }
    if !CATALOGUE_WANTED.load(Ordering::Acquire) || !is_available() {
        return;
    }
    let mut c = CATALOGUE.lock().unwrap_or_else(|e| e.into_inner());
    let mut title = unsafe { LiveTitle::new(base) };
    if !world_ready {
        if let Some(hold) = c.browse.hold.take() {
            title.release(hold);
        }
        c.browse.ticks = 0;
        return;
    }
    let table = unsafe { natives::read_u64(base + DICT_TABLE_PTR) } as usize;
    if !natives::plausible_ptr(table) {
        return;
    }
    if c.dicts.is_empty() {
        c.dicts = unsafe { table_hashes(table) };
        tracing::info!(
            dictionaries = c.dicts.len(),
            "scene-anims: table of dictionaries read"
        );
    }
    let b = &mut c.browse;
    if b.hold.is_some_and(|h| h.dict != b.dict)
        && let Some(old) = b.hold.take()
    {
        title.release(old);
    }
    if b.dict == 0 || b.result != 0 {
        return;
    }
    let slot = unsafe { table_slot(table, b.dict) };
    if b.hold.is_none() && slot.is_some() {
        b.hold = title.hold(b.dict);
    }
    let (Some(slot), Some(hold)) = (slot, b.hold) else {
        b.result = -(ANIM_REFUSED_NO_SUCH_DICT as i32);
        return;
    };
    if !title.loaded(&hold) {
        b.ticks += 1;
        if b.ticks > LOAD_TICKS {
            b.hold = None;
            title.release(hold);
            b.result = -(ANIM_REFUSED_LOAD_TIMEOUT as i32);
        }
        return;
    }
    let found = unsafe { loaded_clips(base, table, slot, b.dict, &title) };
    let name_at = name_offset(&found);
    b.clips = found
        .iter()
        .map(|&(clip_hash, clip)| AnimClipInfo {
            clip_hash,
            length_s: title.length_of(clip),
            name: name_at
                .and_then(|o| read_name(unsafe { natives::read_u64(clip + o) } as usize))
                .unwrap_or([0; ANIM_NAME_LEN]),
        })
        .collect();
    b.hold = None;
    title.release(hold);
    b.result = 1;
    tracing::info!(
        dict = format_args!("{:#010x}", b.dict),
        clips = b.clips.len(),
        name_offset = ?name_at,
        ticks = b.ticks,
        "scene-anims: dictionary listed"
    );
}

/// `(clip hash, clip*)` of every clip the title finds under the loaded group `dict`.
///
/// # Safety
/// `slot` is the group's entry in `table`, and the group is in memory.
unsafe fn loaded_clips(
    base: usize,
    table: usize,
    slot: usize,
    dict: u32,
    title: &LiveTitle,
) -> Vec<(u32, usize)> {
    type Remap = unsafe extern "system" fn(*mut u32, u32);
    type PartDict = unsafe extern "system" fn(u32) -> usize;
    let remap: Remap = unsafe { std::mem::transmute(base + FN_PART_REMAP) };
    let part_dict: PartDict = unsafe { std::mem::transmute(base + FN_PART_DICT) };
    let mut found = Vec::new();
    for part in unsafe { dict_parts(table, slot) } {
        let mut id = 0u32;
        unsafe { remap(&mut id, part) };
        let at = unsafe { part_dict(id) };
        if natives::plausible_ptr(at) {
            unsafe { part_clips(at, &mut found) };
        }
    }
    found.sort_unstable();
    found.dedup_by_key(|c| c.0);
    // Only what the title itself finds under this dictionary: a part may hold more.
    found.retain(|&(hash, _)| title.find_clip(dict, hash).is_some());
    found
}

/// A developer's tool: with `XIAOHU_ANIM_CENSUS=<file>` every group of the title is loaded
/// once, many at a time, and its clips are written down with length and name. Nothing of
/// this runs without the variable.
///
/// Lines: `g <group> <clips>`, `c <clip> <seconds> <name>`, `x <group> <why>`, at the end `end`.
mod census {
    use std::io::Write;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use super::{
        DICT_TABLE_PTR, DictHold, LOAD_TICKS, LiveTitle, Title, loaded_clips, name_offset, natives,
        table_hashes, table_slot, text_at,
    };

    /// Groups on their way at one time.
    const OPEN: usize = 96;
    /// Script ticks the world gets to come to rest first.
    const SETTLE_TICKS: u32 = 600;
    /// The title's native lock is held while a tick works.
    const TICK_TIME: Duration = Duration::from_millis(5);

    struct Census {
        out: std::io::BufWriter<std::fs::File>,
        ticks: u32,
        listed: bool,
        todo: Vec<u32>,
        open: Vec<(DictHold, u32)>,
        done: usize,
        failed: usize,
        began: Instant,
        ended: bool,
    }

    static CENSUS: Mutex<Option<Census>> = Mutex::new(None);

    fn path() -> Option<&'static str> {
        static PATH: OnceLock<Option<String>> = OnceLock::new();
        PATH.get_or_init(|| {
            std::env::var("XIAOHU_ANIM_CENSUS")
                .ok()
                .filter(|p| !p.is_empty() && p != "0")
        })
        .as_deref()
    }

    pub fn wanted() -> bool {
        path().is_some()
    }

    /// # Safety
    /// As [`LiveTitle::new`].
    pub unsafe fn tick(base: usize, world_ready: bool) {
        let mut guard = CENSUS.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            let Some(file) = path().and_then(|p| std::fs::File::create(p).ok()) else {
                return;
            };
            *guard = Some(Census {
                out: std::io::BufWriter::new(file),
                ticks: 0,
                listed: false,
                todo: Vec::new(),
                open: Vec::new(),
                done: 0,
                failed: 0,
                began: Instant::now(),
                ended: false,
            });
        }
        let Some(c) = guard.as_mut() else { return };
        if c.ended {
            return;
        }
        if !world_ready {
            if !c.open.is_empty() {
                let mut title = unsafe { LiveTitle::new(base) };
                for (hold, _) in c.open.drain(..) {
                    c.todo.push(hold.dict);
                    title.release(hold);
                }
            }
            return;
        }
        c.ticks += 1;
        if c.ticks < SETTLE_TICKS {
            return;
        }
        let table = unsafe { natives::read_u64(base + DICT_TABLE_PTR) } as usize;
        if !natives::plausible_ptr(table) {
            return;
        }
        if !c.listed {
            c.todo = unsafe { table_hashes(table) };
            c.listed = true;
            c.began = Instant::now();
            tracing::info!(groups = c.todo.len(), "scene-anims: census begins");
            return;
        }
        let started = Instant::now();
        let mut title = unsafe { LiveTitle::new(base) };
        let mut i = 0;
        while i < c.open.len() && started.elapsed() < TICK_TIME {
            let (hold, waited) = c.open[i];
            if !title.loaded(&hold) {
                if waited >= LOAD_TICKS {
                    let _ = writeln!(c.out, "x {:08x} late", hold.dict);
                    title.release(hold);
                    c.failed += 1;
                    c.open.swap_remove(i);
                } else {
                    c.open[i].1 += 1;
                    i += 1;
                }
                continue;
            }
            if let Some(slot) = unsafe { table_slot(table, hold.dict) } {
                let found = unsafe { loaded_clips(base, table, slot, hold.dict, &title) };
                let name_at = name_offset(&found);
                let _ = writeln!(c.out, "g {:08x} {}", hold.dict, found.len());
                for (hash, clip) in found {
                    let text = name_at
                        .and_then(|o| text_at(unsafe { natives::read_u64(clip + o) } as usize))
                        .unwrap_or_default();
                    let end = text.iter().position(|&b| b == 0).unwrap_or(0);
                    let _ = writeln!(
                        c.out,
                        "c {hash:08x} {:.3} {}",
                        title.length_of(clip),
                        String::from_utf8_lossy(&text[..end])
                    );
                }
            }
            title.release(hold);
            c.done += 1;
            c.open.swap_remove(i);
        }
        while c.open.len() < OPEN && started.elapsed() < TICK_TIME {
            let Some(dict) = c.todo.pop() else { break };
            match title.hold(dict) {
                Some(hold) => c.open.push((hold, 0)),
                None => {
                    let _ = writeln!(c.out, "x {dict:08x} none");
                    c.failed += 1;
                }
            }
        }
        drop(title);
        if c.ticks.is_multiple_of(600) {
            let _ = c.out.flush();
            tracing::info!(
                done = c.done,
                failed = c.failed,
                left = c.todo.len(),
                seconds = c.began.elapsed().as_secs(),
                "scene-anims: census"
            );
        }
        if c.todo.is_empty() && c.open.is_empty() {
            let _ = writeln!(c.out, "end");
            let _ = c.out.flush();
            c.ended = true;
            tracing::info!(
                done = c.done,
                failed = c.failed,
                seconds = c.began.elapsed().as_secs(),
                "scene-anims: census finished"
            );
        }
    }
}

/// `[I]` Where a clip keeps the pointer to its name, if this build kept names: the
/// first offset at which each of the first clips leads to readable text.
fn name_offset(found: &[(u32, usize)]) -> Option<usize> {
    let few = &found[..found.len().min(6)];
    if few.is_empty() {
        return None;
    }
    (0x08..=0x40).step_by(8).find(|&o| {
        few.iter()
            .all(|&(_, clip)| read_name(unsafe { natives::read_u64(clip + o) } as usize).is_some())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(dict: u32, clip: u32, flags: u32) -> AnimRequest {
        AnimRequest {
            size: size_of::<AnimRequest>() as u32,
            dict_hash: dict,
            clip_hash: clip,
            flags,
            blend_in_s: 0.25,
            blend_out_s: 0.5,
            rate: 1.0,
            start_phase: 0.0,
        }
    }

    #[derive(Default)]
    struct Fake {
        calls: Vec<String>,
        known: Vec<u32>,
        clips: Vec<(u32, u32)>,
        load_after: u32,
        asked: u32,
        playing: Option<(u32, u32)>,
        held: i32,
    }

    impl Title for Fake {
        fn dict_exists(&mut self, dict: u32) -> bool {
            self.known.contains(&dict)
        }
        fn hold(&mut self, dict: u32) -> Option<DictHold> {
            self.held += 1;
            self.asked = 0;
            self.calls.push(format!("hold {dict}"));
            Some(DictHold {
                object: 0x1_0000,
                priority: 7,
                dict,
            })
        }
        fn release(&mut self, hold: DictHold) {
            self.held -= 1;
            self.calls.push(format!("release {}", hold.dict));
        }
        fn loaded(&mut self, _: &DictHold) -> bool {
            self.asked += 1;
            self.asked > self.load_after
        }
        fn clip_length(&mut self, dict: u32, clip: u32) -> Option<f32> {
            self.clips.contains(&(dict, clip)).then_some(2.5)
        }
        fn start(&mut self, _: natives::EntityHandle, block: &ClipBlock) {
            self.playing = Some((block.dict, block.clip));
            self.calls
                .push(format!("start {} {}", block.dict, block.clip));
        }
        fn stop(&mut self, _: natives::EntityHandle, dict: u32, clip: u32, _: f32) {
            self.playing = None;
            self.calls.push(format!("stop {dict} {clip}"));
        }
        fn playing(&mut self, _: natives::EntityHandle, dict: u32, clip: u32) -> bool {
            self.playing == Some((dict, clip))
        }
        fn phase(&mut self, _: natives::EntityHandle, _: u32, _: u32) -> f32 {
            0.5
        }
    }

    fn title() -> Fake {
        Fake {
            known: vec![10, 20],
            clips: vec![(10, 1), (20, 2)],
            load_after: 2,
            ..Fake::default()
        }
    }
    const HERE: Presence = Presence::Ready([1, 2]);

    #[test]
    fn the_block_has_what_the_constructor_reads() {
        let b = clip_block(&request(0x1122, 0x3344, ANIM_FLAG_LOOP));
        let raw: [u8; 0x90] = unsafe { std::mem::transmute(b) };
        let u = |o: usize| u32::from_le_bytes(raw[o..o + 4].try_into().unwrap());
        let f = |o: usize| f32::from_bits(u(o));
        assert_eq!((u(0x08), u(0x0C)), (0x1122, 0x3344));
        assert_eq!((f(0x10), f(0x14), f(0x18)), (0.0, 1.0, 1.0));
        assert_eq!((f(0x20), f(0x24)), (0.25, 0.5));
        assert_eq!(u(0x28), u32::MAX);
        assert_eq!((u(0x38), u(0x40), u(0x48)), (1, 0, 0));
        assert_eq!(f(0x50), -1.0);
        assert_eq!(raw[0x88], 1);
        assert_eq!(
            clip_block(&request(1, 2, ANIM_FLAG_HOLD_LAST_FRAME)).flags,
            2
        );
        assert_eq!(clip_block(&request(1, 2, 0)).flags, 0);
    }

    #[test]
    fn waits_for_the_dictionary_then_plays_and_lets_go() {
        let (mut t, mut b) = (title(), AnimBook::default());
        assert_eq!(b.play(5, 9, &request(10, 1, ANIM_FLAG_LOOP)), 1);
        for _ in 0..2 {
            b.tick(&mut t, |_, _| HERE);
            assert_eq!(b.status(5, 9).state, ANIM_STATE_LOADING);
            assert!(!b.owns_pose(9), "the old pose stays until the clip starts");
        }
        b.tick(&mut t, |_, _| HERE);
        assert!(b.owns_pose(9));
        b.tick(&mut t, |_, _| HERE);
        let s = b.status(5, 9);
        assert_eq!(
            (s.state, s.phase, s.length_s),
            (ANIM_STATE_PLAYING, 0.5, 2.5)
        );
        assert!(b.stop(5, 9, 0.2));
        b.tick(&mut t, |_, _| HERE);
        b.tick(&mut t, |_, _| HERE);
        assert!(b.is_empty());
        assert_eq!(
            t.calls,
            ["hold 10", "start 10 1", "stop 10 1", "release 10"]
        );
        assert_eq!(t.held, 0);
    }

    #[test]
    fn says_why_not_and_never_starts() {
        for (req, at, why) in [
            (request(99, 1, 0), HERE, ANIM_REFUSED_NO_SUCH_DICT),
            (request(10, 77, 0), HERE, ANIM_REFUSED_NO_SUCH_CLIP),
            (
                request(10, 1, 0),
                Presence::InVehicle,
                ANIM_REFUSED_IN_VEHICLE,
            ),
        ] {
            let (mut t, mut b) = (title(), AnimBook::default());
            assert_eq!(b.play(5, 9, &req), 1);
            for _ in 0..5 {
                b.tick(&mut t, |_, _| at);
            }
            let s = b.status(5, 9);
            assert_eq!((s.state, s.refusal), (ANIM_STATE_REFUSED, why));
            assert!(t.playing.is_none() && !b.owns_pose(9));
            assert_eq!(t.held, 0);
        }
        let (mut t, mut b) = (title(), AnimBook::default());
        t.load_after = u32::MAX;
        b.play(5, 9, &request(10, 1, 0));
        for _ in 0..LOAD_TICKS + 2 {
            b.tick(&mut t, |_, _| HERE);
        }
        assert_eq!(b.status(5, 9).refusal, ANIM_REFUSED_LOAD_TIMEOUT);
        assert_eq!(t.held, 0);
    }

    #[test]
    fn a_clip_played_once_ends_and_a_cut_off_loop_starts_again() {
        let (mut t, mut b) = (title(), AnimBook::default());
        t.load_after = 0;
        b.play(5, 9, &request(10, 1, 0));
        b.tick(&mut t, |_, _| HERE);
        b.tick(&mut t, |_, _| HERE);
        t.playing = None;
        b.tick(&mut t, |_, _| HERE);
        assert_eq!(b.status(5, 9).state, ANIM_STATE_FINISHED);
        assert_eq!(t.held, 0);

        let (mut t, mut b) = (title(), AnimBook::default());
        t.load_after = 0;
        b.play(5, 9, &request(10, 1, ANIM_FLAG_LOOP));
        for _ in 0..40 {
            b.tick(&mut t, |_, _| HERE);
            b.tick(&mut t, |_, _| HERE);
            t.playing = None;
            b.tick(&mut t, |_, _| HERE);
        }
        let starts = t.calls.iter().filter(|c| c.starts_with("start")).count();
        assert_eq!(starts, 1 + usize::from(MAX_RESTARTS));
        assert_eq!(b.status(5, 9).state, ANIM_STATE_FINISHED);
        assert_eq!(t.held, 0);
    }

    #[test]
    fn a_new_clip_replaces_the_old_and_the_end_of_the_scene_gives_all_back() {
        let (mut t, mut b) = (title(), AnimBook::default());
        t.load_after = 0;
        b.play(5, 9, &request(10, 1, ANIM_FLAG_LOOP));
        b.tick(&mut t, |_, _| HERE);
        b.tick(&mut t, |_, _| HERE);
        b.play(5, 9, &request(20, 2, ANIM_FLAG_LOOP));
        assert!(
            b.owns_pose(9),
            "the old clip runs until the new one is there"
        );
        b.tick(&mut t, |_, _| HERE);
        b.tick(&mut t, |_, _| HERE);
        assert_eq!(b.status(5, 9).state, ANIM_STATE_PLAYING);
        assert_eq!(t.held, 1);
        b.tick(&mut t, |_, _| Presence::Gone);
        assert!(b.is_empty());
        assert_eq!(t.held, 0);
    }

    #[test]
    fn refuses_bad_numbers_and_too_many() {
        let mut b = AnimBook::default();
        let mut bad = vec![request(0, 1, 0), request(1, 0, 0), request(1, 1, 8)];
        for f in [f32::NAN, -1.0, 11.0] {
            let mut r = request(1, 1, 0);
            r.blend_in_s = f;
            bad.push(r);
        }
        let mut r = request(1, 1, 0);
        r.rate = 0.0;
        bad.push(r);
        r = request(1, 1, 0);
        r.start_phase = 1.0;
        bad.push(r);
        for r in bad {
            assert_eq!(b.play(1, 1, &r), -(ANIM_REFUSED_BAD_REQUEST as i32));
        }
        for id in 0..MAX_ANIMATED as u64 {
            assert_eq!(b.play(1, id + 1, &request(1, 1, 0)), 1);
        }
        assert_eq!(
            b.play(1, 999, &request(1, 1, 0)),
            -(ANIM_REFUSED_TOO_MANY as i32)
        );
    }

    #[test]
    fn stays_put_when_not_moved() {
        let mut b = AnimBook::default();
        b.play(1, 1, &request(1, 1, 0));
        let mut to = SceneTransform::default();
        assert!(!b.root_is_unchanged(1, &to));
        assert!(b.root_is_unchanged(1, &to));
        to.pos[0] = 1.0;
        assert!(!b.root_is_unchanged(1, &to));
        assert!(!b.root_is_unchanged(2, &to));
    }

    /// A table as the title lays it out, `groups` groups with linear probing.
    fn table(groups: usize, hashes: &[u32]) -> (Vec<u64>, Vec<u64>) {
        let mut g = vec![0u64; groups * GROUP_BYTES / 8];
        let at = g.as_mut_ptr() as usize;
        for i in 0..groups {
            unsafe { std::ptr::write_bytes((at + i * GROUP_BYTES) as *mut u8, 0x80, 16) };
        }
        for &h in hashes {
            let mut group = (h as usize >> 7) & (groups - 1);
            'put: loop {
                for i in 0..16 {
                    let mark = (at + group * GROUP_BYTES + i) as *mut u8;
                    if unsafe { *mark } == 0x80 {
                        unsafe {
                            *mark = (h & 0x7F) as u8;
                            let e = (at + group * GROUP_BYTES + 0x10 + i * 0x10) as *mut u32;
                            *e = h;
                            *e.add(1) = (2 << 23) | 5;
                            *e.add(2) = h ^ 1;
                            *e.add(3) = h ^ 2;
                        }
                        break 'put;
                    }
                }
                group = (group + 1) & (groups - 1);
            }
        }
        let mut t = vec![0u64; 0x100 / 8];
        t[0x20 / 8] = groups as u64;
        t[0x28 / 8] = at as u64;
        (t, g)
    }

    #[test]
    fn reads_the_table_of_dictionaries() {
        let hashes: Vec<u32> = (1..40u32)
            .map(|i| i.wrapping_mul(0x9E37_79B1) | 1)
            .collect();
        let (t, _groups) = table(4, &hashes);
        let at = t.as_ptr() as usize;
        let mut sorted = hashes.clone();
        sorted.sort_unstable();
        assert_eq!(unsafe { table_hashes(at) }, sorted);
        for &h in &hashes {
            let slot = unsafe { table_slot(at, h) }.expect("listed");
            assert_eq!(unsafe { dict_parts(at, slot) }, [h ^ 1, h ^ 2]);
        }
        assert!(unsafe { table_slot(at, 0) }.is_none());
        assert!(unsafe { table_slot(at, 0x1234_5678) }.is_none());
    }

    #[test]
    fn a_name_is_text_and_only_its_last_part() {
        let name = |b: &[u8]| {
            printable_name(b).map(|n| {
                let text: Vec<u8> = n.iter().copied().take_while(|&c| c != 0).collect();
                String::from_utf8(text).unwrap()
            })
        };
        assert_eq!(
            name(b"pack:/idle_a.clip\0x").as_deref(),
            Some("idle_a.clip")
        );
        assert_eq!(name(b"wave\0").as_deref(), Some("wave"));
        assert_eq!(name(b"\x01\x02\x03\0"), None);
        assert_eq!(name(b"12\0"), None);
        assert_eq!(name(b"no end"), None);
        let mut long = vec![b'a'; 200];
        long.push(0);
        assert_eq!(name(&long).map(|n| n.len()), Some(ANIM_NAME_LEN - 1));
    }

    #[test]
    fn byte_checks_are_in_reach_and_named() {
        for &(what, rva, bytes) in BYTE_CHECKS {
            assert!(!what.is_empty() && bytes.len() >= 4 && rva + bytes.len() < TEXT_END);
        }
    }
}
