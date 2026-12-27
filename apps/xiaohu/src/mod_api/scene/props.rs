//! Prop (`CObject`) puppets for the scene runtime: create, place, attach to a
//! bone of another puppet, set down on the ground, and the search for the live
//! double of a recorded prop.
//!
//! Until 26 Dec 2026 the host refused every prop: the title's object natives had
//! not been found. They sit in the script-native cluster `0x04c12450..0x04c18380`
//! (behind the cutscene natives, in front of the camera ones); the handle check
//! `0x133bbd0` with the type hash `0x9cec50b6` ("CObject") gives them away.
//!
//! `[C]` read in the code of build 1.0.2.1, `[I]` concluded and to be seen in a run.
//!
//! - `CREATE_OBJECT` `0x04c129c0` / `CREATE_OBJECT_NO_OFFSET` `0x04c12a70` -> `0x4c217d0`
//!   (entity type 5 request, spawner `0x1276fa0`), completion `0x4c21d50` -> `0x4c21ef0`
//!   -> `0x1f7b090`, the same completion ring as peds and vehicles, so the capture
//!   at `0x672280` sees it `[C]`. The request is refused (promise state 7) for an
//!   unknown model, |x| or |y| >= 32768, |z| >= 2700, or a full request list `[C]`.
//! - `Promise<T>` only copies 16 bytes of handle, and the descriptors of
//!   `Promise<Ped>` and `Promise<Vehicle>` are the same, so the ped's type id serves `[I]`.
//! - `DELETE_OBJECT` `0x04c12de0`, `ATTACH_ENTITY_TO_ENTITY` `0x03c05b90`,
//!   `DETACH_ENTITY` `0x03c071e0`, `PLACE_OBJECT_ON_GROUND_PROPERLY` `0x04c16080` `[C]`.

use xiaohu_core::mod_api::{
    ATTACH_SLOT_BODY, ATTACH_SLOT_CHEST, ATTACH_SLOT_HEAD, ATTACH_SLOT_LEFT_HAND,
    ATTACH_SLOT_RIGHT_HAND, PUPPET_POSE_PROP_ATTACH, SceneTransform,
};

use super::puppets::StagedPuppetPose;
use super::{natives, pose, snapshot};

pub const NATIVE_CREATE_OBJECT_NO_OFFSET: usize = 0x04C1_2A70;
pub const NATIVE_DELETE_OBJECT: usize = 0x04C1_2DE0;
pub const NATIVE_PLACE_OBJECT_ON_GROUND_PROPERLY: usize = 0x04C1_6080;
pub const NATIVE_ATTACH_ENTITY_TO_ENTITY: usize = 0x03C0_5B90;
pub const NATIVE_DETACH_ENTITY: usize = 0x03C0_71E0;

/// Props one lease may hold, out of `MAX_PUPPETS_PER_LEASE` (128).
pub const MAX_PROP_PUPPETS_PER_LEASE: usize = 64;
/// How far from the recorded place the live double of a moved prop is looked for.
pub const LIVE_TWIN_RADIUS_M: f32 = 1.5;
/// `PLACE_OBJECT_ON_GROUND_PROPERLY` looks 10 m down (`0x6159bd0`); a little slack.
const SNAP_MAX_MOVE_M: f32 = 12.0;

/// Model kinds (`BYTE [mi + 0x99] & 7`) that make a prop: plain, timed, weapon,
/// composite. Refused: none (0), interior (2), vehicle (5), ped (6).
#[inline]
pub fn is_prop_model_kind(raw_byte_99: u8) -> bool {
    matches!(raw_byte_99 & 7, 1 | 3 | 4 | 7)
}

/// Argument block of `CREATE_OBJECT_NO_OFFSET` (10 slots -> `Promise<T>*`).
/// The "no offset" one takes the model's origin, which is what the recorder keeps.
pub fn build_create_object_args(
    model_hash: u64,
    tf: &SceneTransform,
    promise_type_id: u32,
) -> [u64; 10] {
    let pos = natives::pack_vec3(tf.pos);
    [
        model_hash,                 // [0] +0x00: 64-bit model hash
        pos[0],                     // [1] +0x08: x | (y << 32)
        pos[1],                     // [2] +0x10: z
        0,                          // [3] +0x18: network object = false
        0,                          // [4] +0x20: script host object = false
        0,                          // [5] +0x28: not read
        0,                          // [6] +0x30: flag = false
        0,                          // [7] +0x38: i32, 0 as the request's own default
        0,                          // [8] +0x40: cancel token = null
        u64::from(promise_type_id), // [9] +0x48: Promise<T> type id
    ]
}

/// Argument block of `ATTACH_ENTITY_TO_ENTITY` (14 slots): `offset` is relative to
/// bone `bone_index` of `parent` (-1 = the entity itself), angles in radians, order 2
/// as for `SET_ENTITY_ROTATION`.
pub fn build_attach_args(
    prop: natives::EntityHandle,
    parent: natives::EntityHandle,
    bone_index: i32,
    offset: &SceneTransform,
) -> [u64; 14] {
    let pos = natives::pack_vec3(offset.pos);
    let rot = natives::pack_vec3(natives::euler_from_basis(&offset.axes));
    [
        prop[0],
        prop[1],
        parent[0],
        parent[1],
        bone_index as i64 as u64, // [4] +0x20: i32 bone index
        pos[0],                   // [5] +0x28: offset
        pos[1],
        rot[0], // [7] +0x38: rotation
        rot[1],
        0, // [9] +0x48: collision while attached = false
        0, // [10] +0x50
        0, // [11] +0x58
        0, // [12] +0x60
        2, // [13] +0x68: rotation order
    ]
}

/// Bone names for an attach slot, best first; empty = the entity itself.
/// `PH_*` is the title's own holder bone in the palm, `SKEL_*` the wrist.
pub fn attach_slot_bones(slot: i32) -> Option<&'static [&'static str]> {
    match slot {
        ATTACH_SLOT_RIGHT_HAND => Some(&["PH_R_Hand", "SKEL_R_Hand"]),
        ATTACH_SLOT_LEFT_HAND => Some(&["PH_L_Hand", "SKEL_L_Hand"]),
        ATTACH_SLOT_HEAD => Some(&["SKEL_Head"]),
        ATTACH_SLOT_CHEST => Some(&["SKEL_Spine3", "SKEL_Spine2", "SKEL_Spine1"]),
        ATTACH_SLOT_BODY => Some(&[]),
        _ => None,
    }
}

/// What a prop is attached to, and how.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attachment {
    pub parent_puppet_id: u64,
    pub slot: i32,
    pub offset: SceneTransform,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum SnapState {
    #[default]
    Idle,
    Requested,
    Done(SceneTransform),
    NoGround,
}

/// Prop part of a puppet record; stays at its default for peds and vehicles.
#[derive(Clone, Copy, Debug, Default)]
pub struct PropState {
    pub attached: Option<Attachment>,
    pub last_transform: Option<SceneTransform>,
    pub snap: SnapState,
    pub twin_searched: bool,
    /// Recorded without what it rides on (`riders`).
    pub rider: super::riders::Rider,
    pub rider_met: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PropMove {
    /// Nothing to do: it is where it should be, or its actor is not there yet.
    Keep,
    Place,
    /// Take it off its actor, then place it.
    DetachAndPlace,
    Attach(Attachment),
}

/// True when a staged pose asks for the prop to be held by another puppet.
pub fn wants_attach(pose_flags: u32, parent_puppet_id: u64) -> bool {
    (pose_flags & PUPPET_POSE_PROP_ATTACH) != 0 && parent_puppet_id != 0
}

/// Decides what a staged pose means for a prop. A prop that has not moved costs
/// no native call, so a street full of placed props is free.
pub fn plan_prop_move(state: &PropState, sp: &StagedPuppetPose, parent_ready: bool) -> PropMove {
    if wants_attach(sp.pose_flags, sp.parent_puppet_id) {
        let want = Attachment {
            parent_puppet_id: sp.parent_puppet_id,
            slot: sp.seat_or_slot,
            offset: sp.transform,
        };
        return if !parent_ready || state.attached == Some(want) {
            PropMove::Keep
        } else {
            PropMove::Attach(want)
        };
    }
    if state.attached.is_some() {
        return PropMove::DetachAndPlace;
    }
    if state.last_transform == Some(sp.transform) {
        PropMove::Keep
    } else {
        PropMove::Place
    }
}

/// Applies a staged pose to a ready prop.
///
/// # Safety
/// Script thread, inside `GcMutatorGuard`; `handle` is a living object.
pub unsafe fn apply_staged(
    base: usize,
    handle: natives::EntityHandle,
    state: &mut PropState,
    sp: &StagedPuppetPose,
    parent: Option<natives::EntityHandle>,
    place: unsafe fn(usize, natives::EntityHandle, &SceneTransform),
) {
    match plan_prop_move(state, sp, parent.is_some()) {
        PropMove::Keep => {}
        PropMove::Place => {
            unsafe { place(base, handle, &sp.transform) };
            state.last_transform = Some(sp.transform);
        }
        PropMove::DetachAndPlace => {
            unsafe {
                natives::call_native(base, NATIVE_DETACH_ENTITY, &[handle[0], handle[1], 1, 0], 0);
                natives::call_native(
                    base,
                    natives::NATIVE_FREEZE_ENTITY_POSITION,
                    &[handle[0], handle[1], 1],
                    0,
                );
                place(base, handle, &sp.transform);
            }
            state.attached = None;
            state.last_transform = Some(sp.transform);
        }
        PropMove::Attach(want) => {
            let Some(parent_handle) = parent else {
                return;
            };
            let bone_index = match unsafe { resolve_attach_bone(base, parent_handle, want.slot) } {
                Some(index) => index,
                None => {
                    tracing::warn!(
                        puppet_id = sp.puppet_id,
                        parent_puppet_id = want.parent_puppet_id,
                        slot = want.slot,
                        "scene-props: the actor has no such bone; the prop hangs on the actor's middle"
                    );
                    -1
                }
            };
            let args = build_attach_args(handle, parent_handle, bone_index, &want.offset);
            unsafe {
                natives::call_native(
                    base,
                    natives::NATIVE_FREEZE_ENTITY_POSITION,
                    &[handle[0], handle[1], 0],
                    0,
                );
                natives::call_native(base, NATIVE_ATTACH_ENTITY_TO_ENTITY, &args, 0);
            }
            tracing::info!(
                puppet_id = sp.puppet_id,
                parent_puppet_id = want.parent_puppet_id,
                slot = want.slot,
                bone_index,
                "scene-props: attached"
            );
            state.attached = Some(want);
            state.last_transform = None;
        }
    }
}

/// Bone index in the parent's skeleton for `slot`; `Some(-1)` for the entity itself.
unsafe fn resolve_attach_bone(
    base: usize,
    parent: natives::EntityHandle,
    slot: i32,
) -> Option<i32> {
    let names = attach_slot_bones(slot)?;
    if names.is_empty() {
        return Some(-1);
    }
    let ent = unsafe { natives::handle_to_entity(base, parent) };
    let hdr = unsafe { pose::resolve_entity_skeleton(base, ent) }?;
    unsafe { pose::find_bone_by_names(&hdr, ent, names) }.and_then(|i| i32::try_from(i).ok())
}

/// Sets a ready, unattached prop down on what is below it and reads the place back.
///
/// # Safety
/// Script thread, inside `GcMutatorGuard`; `handle` is a living object.
pub unsafe fn snap_to_ground(base: usize, handle: natives::EntityHandle) -> SnapState {
    let ent = unsafe { natives::handle_to_entity(base, handle) };
    let Some(before) = (unsafe { read_transform(ent) }) else {
        return SnapState::NoGround;
    };
    let found = unsafe {
        // The search wants the object's own collision shape; no physics step runs
        // before it is switched off again.
        natives::call_native(
            base,
            natives::NATIVE_SET_ENTITY_COLLISION,
            &[handle[0], handle[1], 1, 1, 0],
            0,
        );
        let r = natives::call_native(
            base,
            NATIVE_PLACE_OBJECT_ON_GROUND_PROPERLY,
            &[handle[0], handle[1], 0, 0],
            1,
        );
        natives::call_native(
            base,
            natives::NATIVE_SET_ENTITY_COLLISION,
            &[handle[0], handle[1], 0, 0, 0],
            0,
        );
        natives::call_native(
            base,
            natives::NATIVE_FREEZE_ENTITY_POSITION,
            &[handle[0], handle[1], 1],
            0,
        );
        (r[0] & 0xff) != 0
    };
    let after = unsafe { read_transform(ent) };
    let state = judge_snap(found, &before, after);
    tracing::info!(found, before = ?before.pos, ?state, "scene-props: set down");
    state
}

/// A place too far away or without numbers counts as "no ground".
fn judge_snap(found: bool, before: &SceneTransform, after: Option<SceneTransform>) -> SnapState {
    match after {
        Some(tf)
            if found
                && natives::transform_is_valid(&tf)
                && natives::dist3(tf.pos, before.pos) <= SNAP_MAX_MOVE_M =>
        {
            SnapState::Done(tf)
        }
        _ => SnapState::NoGround,
    }
}

unsafe fn read_transform(ent: usize) -> Option<SceneTransform> {
    if !natives::plausible_ptr(ent) {
        return None;
    }
    let mut raw = [0u8; 64];
    unsafe {
        std::ptr::copy_nonoverlapping((ent + 0x40) as *const u8, raw.as_mut_ptr(), raw.len());
    }
    snapshot::decode_entity_transform(&raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tf(x: f32, yaw: f32) -> SceneTransform {
        SceneTransform {
            axes: natives::basis_from_euler(0.0, 0.0, yaw),
            pos: [x, -5600.0, 4.0],
        }
    }

    fn staged(x: f32) -> StagedPuppetPose {
        StagedPuppetPose {
            puppet_id: 5,
            visible: true,
            transform: tf(x, 0.0),
            parent_puppet_id: 0,
            seat_or_slot: -3,
            pose_flags: 0,
            stands_since: super::super::hair_time::Since::next(None, std::time::Instant::now()).0,
            bones: Vec::new(),
        }
    }

    #[test]
    fn create_object_args_keep_hash_place_and_type_id() {
        let args = build_create_object_args(0xc6fa_8aa8_5abc_6724, &tf(-2390.5, 0.4), 3521);
        assert_eq!(args[0], 0xc6fa_8aa8_5abc_6724);
        assert_eq!(
            natives::unpack_vec3([args[1], args[2], 0, 0]),
            [-2390.5, -5600.0, 4.0]
        );
        assert_eq!(&args[3..9], &[0; 6]);
        assert_eq!(args[9], 3521);
    }

    #[test]
    fn attach_args_carry_bone_offset_and_radians() {
        let mut offset = tf(0.0, 0.5);
        offset.pos = [0.05, 0.02, -0.01];
        let args = build_attach_args([1, 2], [3, 4], 37, &offset);
        assert_eq!(&args[0..4], &[1, 2, 3, 4]);
        assert_eq!(args[4] as i32, 37);
        assert_eq!(
            natives::unpack_vec3([args[5], args[6], 0, 0]),
            [0.05, 0.02, -0.01]
        );
        let rot = natives::unpack_vec3([args[7], args[8], 0, 0]);
        assert!(rot[0].abs() < 1e-5 && rot[1].abs() < 1e-5 && (rot[2] - 0.5).abs() < 1e-4);
        assert_eq!(args[13], 2);
        assert_eq!(build_attach_args([1, 2], [3, 4], -1, &offset)[4] as i32, -1);
    }

    #[test]
    fn only_prop_kinds_pass() {
        for (kind, ok) in [
            (0u8, false),
            (1, true),
            (2, false),
            (3, true),
            (4, true),
            (5, false),
            (6, false),
            (7, true),
        ] {
            assert_eq!(is_prop_model_kind(kind | 0xA8), ok, "kind {kind}");
        }
    }

    #[test]
    fn an_unmoved_prop_costs_nothing() {
        let mut state = PropState::default();
        let sp = staged(1.0);
        assert_eq!(plan_prop_move(&state, &sp, false), PropMove::Place);
        state.last_transform = Some(sp.transform);
        assert_eq!(plan_prop_move(&state, &sp, false), PropMove::Keep);
        assert_eq!(plan_prop_move(&state, &staged(1.1), false), PropMove::Place);
    }

    #[test]
    fn attach_waits_for_the_actor_runs_once_and_ends_with_detach() {
        let mut state = PropState::default();
        let mut sp = staged(0.05);
        sp.parent_puppet_id = 9;
        sp.seat_or_slot = ATTACH_SLOT_RIGHT_HAND;
        // Without the flag a parent id means nothing for a prop.
        assert_eq!(plan_prop_move(&state, &sp, true), PropMove::Place);
        sp.pose_flags = PUPPET_POSE_PROP_ATTACH;
        assert_eq!(plan_prop_move(&state, &sp, false), PropMove::Keep);
        let PropMove::Attach(a) = plan_prop_move(&state, &sp, true) else {
            panic!("expected attach");
        };
        state.attached = Some(a);
        assert_eq!(plan_prop_move(&state, &sp, true), PropMove::Keep);
        // Another hand or offset attaches anew.
        sp.seat_or_slot = ATTACH_SLOT_LEFT_HAND;
        assert!(matches!(
            plan_prop_move(&state, &sp, true),
            PropMove::Attach(_)
        ));
        assert_eq!(
            plan_prop_move(&state, &staged(3.0), false),
            PropMove::DetachAndPlace
        );
    }

    #[test]
    fn attach_slots_name_bones() {
        assert_eq!(
            attach_slot_bones(ATTACH_SLOT_RIGHT_HAND).unwrap()[0],
            "PH_R_Hand"
        );
        assert!(attach_slot_bones(ATTACH_SLOT_BODY).unwrap().is_empty());
        assert!(attach_slot_bones(0).is_none());
        assert!(attach_slot_bones(-3).is_none());
    }

    #[test]
    fn snap_is_judged_by_what_came_out() {
        let before = tf(1.0, 0.0);
        let mut near = before;
        near.pos[2] -= 1.2;
        assert_eq!(judge_snap(true, &before, Some(near)), SnapState::Done(near));
        assert_eq!(judge_snap(false, &before, Some(near)), SnapState::NoGround);
        assert_eq!(judge_snap(true, &before, None), SnapState::NoGround);
        let mut far = before;
        far.pos[2] -= 50.0;
        assert_eq!(judge_snap(true, &before, Some(far)), SnapState::NoGround);
    }
}
