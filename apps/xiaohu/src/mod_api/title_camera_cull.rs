//! Streaming-camera, streamer-frustum, interior-lookup, and cut-flag hooks for
//! the opt-in title-camera path (`XIAOHU_EDITOR_TITLE_CAMERA=1`).
//!
//! When the free camera moves far or turns away from the native camera,
//! `0x140a81940` otherwise feeds the unmodified native camera and player focus
//! into `0x1411c68f0` (scene/box streamer camera `0x149a62e00`, streamer
//! frustum `0x149a62ef0` via `0x1411c6ca0`, and box-streamer focus
//! `0x14800a1a0`), runs the `[gVpObj+0x870]` interior lookup (`0x1421356c0`) on
//! the unmodified camera, and omits the `CameraFrame+0xa4` cut bit (`0x04`)
//! that resets previous-frame motion and the portal tracker (`0x1408760c0`).
use super::{BASE, CameraFrame, Transform, requested_main, view_epoch, with_widened_fov};
use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use xiaohu_core::mod_api::{PRE_VIEW, TITLE_CAMERA, ViewPose, valid_view_pose};

/// Retail `CameraFrame` flag byte offset (`+0xa4`, word index 41).
/// Bit 2 (`0x04`) triggers both `0x140874f5d` (prev-transform reset) and
/// `0x1408753c3 -> 0x1408760c0` (portal-tracker relocation) in `0x140874e80`.
const FRAME_FLAGS_WORD: usize = 0xa4 / 4;
const CAMERA_CUT_FLAG: u32 = 0x04;
/// All the bits `IsCameraCut` asks for. The title sets them where its own camera cuts,
/// which is no cut of the editor's.
const TITLE_CUT_FLAGS: u32 = 0x0c;

/// Retail scalar `0.7 * pi / 360` at `0x14616be60`, used by `0x1411c6bbe` when
/// computing `tan_y` for the `0x90`-byte streamer frustum at `0x149a62ef0`.
const STREAMER_FRUSTUM_HALF_RAD_PER_DEG: f32 = 0.006_108_652_3;

/// Jump thresholds for signalling a retail camera cut on the edited frame:
/// >= 2.0 m translation, > 15 deg orientation change, or >= 5.0 deg FOV jump.
const CUT_DIST_SQ_METERS: f32 = 4.0;
const CUT_COS_ANGLE: f32 = 0.965_925_8;
const CUT_FOV_DEG: f32 = 5.0;

const STREAMER_SET_CAM_SITE: usize = 0x00a8_1ae1;
const STREAMER_SET_CAM_TARGET: usize = 0x011c_68f0;
const STREAMER_SET_CAM_CALL: [u8; 5] = [0xe8, 0x0a, 0x4e, 0x74, 0x00];
const STREAMER_SET_CAM_PROLOGUE: [u8; 10] =
    [0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0xa0, 0x01, 0x00, 0x00];

const STREAMER_FRUSTUM_SITE: usize = 0x011c_6c34;
const STREAMER_FRUSTUM_TARGET: usize = 0x011c_6ca0;
const STREAMER_FRUSTUM_CALL: [u8; 5] = [0xe8, 0x67, 0x00, 0x00, 0x00];
const STREAMER_FRUSTUM_PROLOGUE: [u8; 7] = [0x48, 0x81, 0xec, 0xa8, 0x00, 0x00, 0x00];

const INTERIOR_LOOKUP_SITE: usize = 0x04a2_4884;
const INTERIOR_LOOKUP_TARGET: usize = 0x0213_56c0;
const INTERIOR_LOOKUP_CALL: [u8; 5] = [0xe8, 0x37, 0x0e, 0x71, 0xfd];
const INTERIOR_LOOKUP_PROLOGUE: [u8; 11] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x53,
];

/// Retail `camInterface::IsCameraCut()` (`0x144dacd70`):
/// `test BYTE PTR [rip+0x528026d], 0xc` (`0x14a02cfe4` = `gCamFrame+0xa4`),
/// `setne al`, `ret`. Called by ~85 retail subsystems including auto-exposure
/// adaptation (`0x140ca8a24`) and temporal blend resets (`0x140f335ce`).
const IS_CAMERA_CUT_SITE: usize = 0x04da_cd70;
const IS_CAMERA_CUT_BYTES: [u8; 11] = [
    0xf6, 0x05, 0x6d, 0x02, 0x28, 0x05, 0x0c, 0x0f, 0x95, 0xc0, 0xc3,
];
const RETAIL_CAM_FRAME_FLAGS_RVA: usize = 0x0a02_cfe4;

/// First 64 bytes of `CameraFrame` copied onto the stack by `0x140a81965`:
/// rows are `right`, `forward`, `up`, and 32 m-cell packed `position`.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct PackedMatrix64([u32; 16]);

impl PackedMatrix64 {
    fn native(&self, fov: f32) -> Option<ViewPose> {
        let mut p = [0.0; 13];
        let bits = self.0[15];
        for col in 0..3 {
            p[col] = f32::from_bits(self.0[col]);
            p[3 + col] = f32::from_bits(self.0[8 + col]);
            p[6 + col] = -f32::from_bits(self.0[4 + col]);
            p[9 + col] = f32::from_bits(self.0[12 + col]);
        }
        p[9] += (bits as i16 as f32) * 32.0;
        p[10] += ((bits >> 16) as i16 as f32) * 32.0;
        p[12] = fov;
        valid_view_pose(&p).then_some(p)
    }

    fn apply(&mut self, pose: &ViewPose) -> Option<()> {
        let t = Transform::from_pose(pose)?.0;
        for col in 0..3 {
            self.0[col] = t[0][col].to_bits();
            self.0[4 + col] = (-t[2][col]).to_bits();
            self.0[8 + col] = t[1][col].to_bits();
        }
        self.0[12..16].copy_from_slice(&t[3].map(f32::to_bits));
        Some(())
    }
}

/// Unpacked camera matrix expected by `0x1411c6ca0` (`vmovaps` loads):
/// rows are `right`, `up`, `back (-forward)`, and unpacked world `position`.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, PartialEq)]
struct UnpackedMat4([[f32; 4]; 4]);

impl UnpackedMat4 {
    fn from_pose(pose: &ViewPose, base: &Self) -> Self {
        Self([
            [pose[0], pose[1], pose[2], base.0[0][3]],
            [pose[3], pose[4], pose[5], base.0[1][3]],
            [pose[6], pose[7], pose[8], base.0[2][3]],
            [pose[9], pose[10], pose[11], base.0[3][3]],
        ])
    }
}

/// 16-byte aligned 4-float vector for `vmovaps` operands (`focus_pos`, `tan_x`, `tan_y`).
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, PartialEq)]
struct AlignedVec4([f32; 4]);

impl AlignedVec4 {
    fn scaled(&self, factor: f32) -> Self {
        Self([
            self.0[0] * factor,
            self.0[1] * factor,
            self.0[2] * factor,
            self.0[3] * factor,
        ])
    }
}

#[derive(Clone, Copy)]
struct StreamerFrustumOverride {
    pose: ViewPose,
    native_fov: f32,
}

thread_local! {
    static STREAMER_FRUSTUM_OVERRIDE: Cell<Option<StreamerFrustumOverride>> = const { Cell::new(None) };
}

struct FrustumOverrideGuard;

impl FrustumOverrideGuard {
    fn arm(pose: ViewPose, native_fov: f32) -> Self {
        STREAMER_FRUSTUM_OVERRIDE.with(|slot| {
            slot.set(Some(StreamerFrustumOverride { pose, native_fov }));
        });
        Self
    }
}

impl Drop for FrustumOverrideGuard {
    fn drop(&mut self) {
        STREAMER_FRUSTUM_OVERRIDE.with(|slot| slot.set(None));
    }
}

fn frustum_tan_scale(native_fov: f32, edited_fov: f32) -> Option<f32> {
    if !(1.0..=175.0).contains(&native_fov) || !(1.0..=175.0).contains(&edited_fov) {
        return None;
    }
    if (edited_fov - native_fov).abs() <= 1e-4 {
        return Some(1.0);
    }
    let denom = (native_fov * STREAMER_FRUSTUM_HALF_RAD_PER_DEG).tan();
    let numer = (edited_fov * STREAMER_FRUSTUM_HALF_RAD_PER_DEG).tan();
    if !denom.is_finite() || denom.abs() <= 1e-6 || !numer.is_finite() {
        return None;
    }
    let scale = numer / denom;
    (scale.is_finite() && (0.05..=20.0).contains(&scale)).then_some(scale)
}

#[derive(Default)]
struct CutTracker {
    last_edited: Option<ViewPose>,
}

impl CutTracker {
    fn is_large_jump(a: &ViewPose, b: &ViewPose) -> bool {
        let dx = b[9] - a[9];
        let dy = b[10] - a[10];
        let dz = b[11] - a[11];
        if dx * dx + dy * dy + dz * dz >= CUT_DIST_SQ_METERS {
            return true;
        }
        let dot_right = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        if dot_right < CUT_COS_ANGLE {
            return true;
        }
        let dot_back = a[6] * b[6] + a[7] * b[7] + a[8] * b[8];
        if dot_back < CUT_COS_ANGLE {
            return true;
        }
        (b[12] - a[12]).abs() >= CUT_FOV_DEG
    }

    fn on_edited(&mut self, pose: ViewPose) -> bool {
        let cut = match self.last_edited {
            None => true,
            Some(prev) => Self::is_large_jump(&prev, &pose),
        };
        self.last_edited = Some(pose);
        cut
    }

    fn prev_for_publish(&self, pose: ViewPose) -> ViewPose {
        match self.last_edited {
            Some(prev) if !Self::is_large_jump(&prev, &pose) => prev,
            _ => pose,
        }
    }

    fn on_exit(&mut self, native: Option<ViewPose>) -> bool {
        let Some(prev) = self.last_edited.take() else {
            return false;
        };
        match native {
            Some(curr) => Self::is_large_jump(&prev, &curr),
            None => true,
        }
    }
}

static CUT_ACTIVE: AtomicBool = AtomicBool::new(false);
static CUT_TICK_ACTIVE: AtomicBool = AtomicBool::new(false);
static CUT_TRACKER: Mutex<CutTracker> = Mutex::new(CutTracker { last_edited: None });

pub(super) fn has_active_cut_state() -> bool {
    CUT_ACTIVE.load(Ordering::Relaxed)
}

pub(super) fn clear_cut_tick() {
    CUT_TICK_ACTIVE.store(false, Ordering::Release);
}

pub(super) fn prev_edited_for_publish(pose: ViewPose) -> ViewPose {
    CUT_TRACKER
        .lock()
        .map(|tracker| tracker.prev_for_publish(pose))
        .unwrap_or(pose)
}

pub(super) fn mark_cut_on_edited(frame: &mut CameraFrame, pose: ViewPose) -> bool {
    let cut = CUT_TRACKER
        .lock()
        .map(|mut tracker| tracker.on_edited(pose))
        .unwrap_or(true);
    CUT_ACTIVE.store(true, Ordering::Relaxed);
    CUT_TICK_ACTIVE.store(cut, Ordering::Release);
    if xiaohu_gpu::editor_camera_keep() {
        frame.0[FRAME_FLAGS_WORD] &= !TITLE_CUT_FLAGS;
    }
    if cut {
        frame.0[FRAME_FLAGS_WORD] |= CAMERA_CUT_FLAG;
    }
    cut
}

pub(super) fn mark_cut_on_exit(frame: &mut CameraFrame, native: Option<ViewPose>) -> bool {
    // The title's script camera still stands where the editor's was: the cut comes when it goes.
    if CUT_ACTIVE.load(Ordering::Relaxed) && super::super::scene::script_camera::is_on() {
        CUT_TICK_ACTIVE.store(false, Ordering::Release);
        return false;
    }
    if !CUT_ACTIVE.swap(false, Ordering::Relaxed) {
        CUT_TICK_ACTIVE.store(false, Ordering::Release);
        return false;
    }
    let cut = CUT_TRACKER
        .lock()
        .map(|mut tracker| tracker.on_exit(native))
        .unwrap_or(false);
    CUT_TICK_ACTIVE.store(cut, Ordering::Release);
    if cut {
        frame.0[FRAME_FLAGS_WORD] |= CAMERA_CUT_FLAG;
    }
    cut
}

fn is_camera_cut_state(
    retail_flags: u8,
    title_camera: bool,
    pre_view_active: bool,
    cut_tick_active: bool,
) -> bool {
    (retail_flags & 0x0c) != 0 || (title_camera && pre_view_active && cut_tick_active)
}

unsafe extern "system" fn is_camera_cut() -> u8 {
    let base = BASE.load(Ordering::Acquire);
    let retail_flags = unsafe { ((base + RETAIL_CAM_FRAME_FLAGS_RVA) as *const u8).read_volatile() };
    let title_camera = TITLE_CAMERA.load(Ordering::Acquire);
    let pre_view = PRE_VIEW.active();
    let under_ours = title_camera
        && pre_view
        && has_active_cut_state()
        && xiaohu_gpu::editor_camera_keep();
    u8::from(is_camera_cut_state(
        titles_cut(retail_flags, under_ours),
        title_camera,
        pre_view,
        CUT_TICK_ACTIVE.load(Ordering::Acquire),
    ))
}

/// The title's own cut bits as far as they count: not where the editor's camera is on.
fn titles_cut(retail_flags: u8, under_ours: bool) -> u8 {
    if under_ours { 0 } else { retail_flags }
}

unsafe extern "system" fn streamer_set_cam(
    matrix: *const PackedMatrix64,
    fov: f32,
    lod_scale: f32,
    focus_pos: *const AlignedVec4,
) {
    let base = BASE.load(Ordering::Acquire);
    let original: unsafe extern "system" fn(
        *const PackedMatrix64,
        f32,
        f32,
        *const AlignedVec4,
    ) = unsafe { std::mem::transmute(base + STREAMER_SET_CAM_TARGET) };
    if !TITLE_CAMERA.load(Ordering::Acquire) || !PRE_VIEW.active() || matrix.is_null() {
        return unsafe { original(matrix, fov, lod_scale, focus_pos) };
    }
    let mut local_mat = unsafe { matrix.read_unaligned() };
    let native = local_mat.native(fov).map(with_widened_fov);
    if let Some((pose, epoch)) = native.and_then(requested_main)
        && local_mat.apply(&pose).is_some()
        && view_epoch() == epoch
    {
        let orig_w = if focus_pos.is_null() {
            0.0
        } else {
            unsafe { (*focus_pos).0[3] }
        };
        let local_focus = AlignedVec4([pose[9], pose[10], pose[11], orig_w]);
        let _guard = FrustumOverrideGuard::arm(pose, fov);
        unsafe { original(&local_mat, pose[12], lod_scale, &local_focus) };
    } else {
        unsafe { original(matrix, fov, lod_scale, focus_pos) };
    }
}

unsafe extern "system" fn build_streamer_frustum(
    out_frustum: *mut u8,
    cam_mat: *const UnpackedMat4,
    tan_x: *const AlignedVec4,
    tan_y: *const AlignedVec4,
    near: *const AlignedVec4,
    far: *const AlignedVec4,
) {
    let base = BASE.load(Ordering::Acquire);
    let original: unsafe extern "system" fn(
        *mut u8,
        *const UnpackedMat4,
        *const AlignedVec4,
        *const AlignedVec4,
        *const AlignedVec4,
        *const AlignedVec4,
    ) = unsafe { std::mem::transmute(base + STREAMER_FRUSTUM_TARGET) };
    let override_state = STREAMER_FRUSTUM_OVERRIDE.with(Cell::get);
    let Some(state) = override_state else {
        return unsafe { original(out_frustum, cam_mat, tan_x, tan_y, near, far) };
    };
    if cam_mat.is_null() {
        return unsafe { original(out_frustum, cam_mat, tan_x, tan_y, near, far) };
    }
    let orig_mat = unsafe { cam_mat.read_unaligned() };
    let local_mat = UnpackedMat4::from_pose(&state.pose, &orig_mat);
    if !tan_x.is_null()
        && !tan_y.is_null()
        && let Some(scale) = frustum_tan_scale(state.native_fov, state.pose[12])
        && (scale - 1.0).abs() > 1e-4
    {
        let local_tan_x = unsafe { tan_x.read_unaligned() }.scaled(scale);
        let local_tan_y = unsafe { tan_y.read_unaligned() }.scaled(scale);
        unsafe { original(out_frustum, &local_mat, &local_tan_x, &local_tan_y, near, far) };
    } else {
        unsafe { original(out_frustum, &local_mat, tan_x, tan_y, near, far) };
    }
}

unsafe extern "system" fn interior_lookup(
    source: *const CameraFrame,
    mgr: *mut u8,
    out_flag: *mut u8,
) -> *mut u8 {
    let base = BASE.load(Ordering::Acquire);
    let original: unsafe extern "system" fn(*const CameraFrame, *mut u8, *mut u8) -> *mut u8 =
        unsafe { std::mem::transmute(base + INTERIOR_LOOKUP_TARGET) };
    if !TITLE_CAMERA.load(Ordering::Acquire) || !PRE_VIEW.active() || source.is_null() {
        return unsafe { original(source, mgr, out_flag) };
    }
    let mut local = unsafe { source.read_unaligned() };
    let native = local.native().map(with_widened_fov);
    if let Some((pose, epoch)) = native.and_then(requested_main)
        && local.apply(&pose).is_some()
        && view_epoch() == epoch
    {
        unsafe { original(&local, mgr, out_flag) }
    } else {
        unsafe { original(source, mgr, out_flag) }
    }
}

fn verify_call_encoding(site: usize, bytes: &[u8; 5], target: usize) -> bool {
    xiaohu_loader::callhook::is_call_to(bytes, site, target)
}

/// Installs the streaming-camera, streamer-frustum, and interior-lookup call
/// hooks on the hash-verified retail image. Called only when
/// `XIAOHU_EDITOR_TITLE_CAMERA=1` and after `title_camera::install` validates
/// the base viewport hooks.
pub(super) fn install(base: usize, size: usize) {
    let sites = [
        (
            STREAMER_SET_CAM_SITE,
            STREAMER_SET_CAM_TARGET,
            STREAMER_SET_CAM_CALL,
            &STREAMER_SET_CAM_PROLOGUE[..],
            streamer_set_cam as *const () as usize,
        ),
        (
            STREAMER_FRUSTUM_SITE,
            STREAMER_FRUSTUM_TARGET,
            STREAMER_FRUSTUM_CALL,
            &STREAMER_FRUSTUM_PROLOGUE[..],
            build_streamer_frustum as *const () as usize,
        ),
        (
            INTERIOR_LOOKUP_SITE,
            INTERIOR_LOOKUP_TARGET,
            INTERIOR_LOOKUP_CALL,
            &INTERIOR_LOOKUP_PROLOGUE[..],
            interior_lookup as *const () as usize,
        ),
    ];

    for (site, target, call_sig, prologue, _) in sites {
        if size <= site + 5 || size <= target + prologue.len() {
            tracing::warn!("editor world camera streaming/portal signatures out of bounds");
            return;
        }
        if !verify_call_encoding(base + site, &call_sig, base + target) {
            tracing::warn!(
                site = format_args!("{site:#x}"),
                "editor world camera streaming/portal call encoding mismatch"
            );
            return;
        }
        let actual_call = unsafe { std::slice::from_raw_parts((base + site) as *const u8, 5) };
        let actual_prologue =
            unsafe { std::slice::from_raw_parts((base + target) as *const u8, prologue.len()) };
        if actual_call != call_sig || actual_prologue != prologue {
            tracing::warn!(
                site = format_args!("{site:#x}"),
                "editor world camera streaming/portal signatures unavailable"
            );
            return;
        }
    }

    for (site, _, call_sig, _, hook) in sites {
        if let Err(err) = unsafe { xiaohu_loader::call_site(base + site, &call_sig, hook) } {
            tracing::warn!(
                site = format_args!("{site:#x}"),
                "editor world camera streaming/portal hook unavailable: {err}"
            );
            return;
        }
    }

    let mut cut_hook_ready = false;
    if size > IS_CAMERA_CUT_SITE + IS_CAMERA_CUT_BYTES.len()
        && size > RETAIL_CAM_FRAME_FLAGS_RVA
    {
        match unsafe {
            xiaohu_loader::replace(
                base + IS_CAMERA_CUT_SITE,
                &IS_CAMERA_CUT_BYTES,
                is_camera_cut as *const () as usize,
            )
        } {
            Ok(()) => cut_hook_ready = true,
            Err(err) => tracing::warn!(
                site = format_args!("{IS_CAMERA_CUT_SITE:#x}"),
                "editor world camera cut hook unavailable: {err}"
            ),
        }
    }

    tracing::info!(
        cut_hook_ready,
        "editor world camera streaming/portal hooks ready"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_pose(x: f32, y: f32, z: f32, yaw_deg: f32, fov: f32) -> ViewPose {
        let r = yaw_deg.to_radians();
        let (s, c) = r.sin_cos();
        // Right = (c, s, 0), Up = (0, 0, 1), Back = (s, -c, 0)
        [c, s, 0.0, 0.0, 0.0, 1.0, s, -c, 0.0, x, y, z, fov]
    }

    #[test]
    fn retail_streaming_and_interior_call_signatures_match_targets() {
        let base = 0x1_4000_0000usize;
        assert!(verify_call_encoding(
            base + STREAMER_SET_CAM_SITE,
            &STREAMER_SET_CAM_CALL,
            base + STREAMER_SET_CAM_TARGET,
        ));
        assert!(verify_call_encoding(
            base + STREAMER_FRUSTUM_SITE,
            &STREAMER_FRUSTUM_CALL,
            base + STREAMER_FRUSTUM_TARGET,
        ));
        assert!(verify_call_encoding(
            base + INTERIOR_LOOKUP_SITE,
            &INTERIOR_LOOKUP_CALL,
            base + INTERIOR_LOOKUP_TARGET,
        ));
        assert!(!verify_call_encoding(
            base + STREAMER_SET_CAM_SITE,
            &STREAMER_SET_CAM_CALL,
            base + STREAMER_SET_CAM_TARGET + 4,
        ));
    }

    #[test]
    fn packed_matrix64_roundtrips_negative_cells_and_preserves_w_lanes() {
        let mut mat = PackedMatrix64([0x1122_3344; 16]);
        let pose = sample_pose(-2414.225, -5641.95, 7.9292593, 180.0, 50.0);
        mat.apply(&pose).unwrap();
        let out = mat.native(50.0).unwrap();
        for i in 0..13 {
            assert!((out[i] - pose[i]).abs() < 1e-4, "lane {i}: {out:?} vs {pose:?}");
        }
        // Rows 0..2 w-lanes stay untouched; row 1 stores forward = -back.
        assert_eq!(mat.0[3], 0x1122_3344);
        assert_eq!(mat.0[7], 0x1122_3344);
        assert_eq!(mat.0[11], 0x1122_3344);
        assert!((f32::from_bits(mat.0[5]) - (-pose[7])).abs() < 1e-6);
    }

    #[test]
    fn unpacked_mat4_and_tan_scale_match_streamer_frustum_layout() {
        let base = UnpackedMat4([
            [1.0, 0.0, 0.0, 11.0],
            [0.0, 0.0, 1.0, 22.0],
            [0.0, -1.0, 0.0, 33.0],
            [-2414.225, -5659.95, 3.929, 1.0],
        ]);
        let pose = sample_pose(-2414.225, -5641.95, 7.929, 180.0, 75.0);
        let out = UnpackedMat4::from_pose(&pose, &base);
        assert_eq!(out.0[0][3], 11.0);
        assert_eq!(out.0[1][3], 22.0);
        assert_eq!(out.0[2][3], 33.0);
        assert_eq!(out.0[3], [-2414.225, -5641.95, 7.929, 1.0]);

        assert_eq!(frustum_tan_scale(50.0, 50.0), Some(1.0));
        let widen = frustum_tan_scale(50.0, 75.0).unwrap();
        assert!(widen > 1.5 && widen < 1.8, "unexpected scale {widen}");
        let v = AlignedVec4([0.5; 4]).scaled(widen);
        assert!((v.0[0] - 0.5 * widen).abs() < 1e-6);
        assert_eq!(frustum_tan_scale(0.0, 50.0), None);
        assert_eq!(frustum_tan_scale(50.0, f32::NAN), None);
    }

    #[test]
    fn cut_tracker_flags_entry_large_move_180_turn_and_exit_but_not_smooth_pan() {
        let mut tracker = CutTracker::default();
        let native = sample_pose(-2414.225, -5659.95, 3.929, 0.0, 50.0);
        // Entry into free camera triggers cut.
        assert!(tracker.on_edited(native));
        // Small smooth pan (< 2 m, < 15 deg, < 5 deg FOV) does not cut.
        let smooth = sample_pose(-2414.0, -5659.5, 4.0, 4.0, 50.0);
        assert!(!tracker.on_edited(smooth));
        // Exact `move 0 18 4 180` jump triggers cut.
        let jumped = sample_pose(-2414.225, -5641.95, 7.929, 180.0, 50.0);
        assert!(tracker.on_edited(jumped));
        // Holding stationary at the jumped pose does not keep cutting.
        assert!(!tracker.on_edited(jumped));
        // Pure 90-degree snap without translation triggers cut.
        let rotated = sample_pose(-2414.225, -5641.95, 7.929, 90.0, 50.0);
        assert!(tracker.on_edited(rotated));
        // Exiting back to native camera triggers exit cut once, then clears.
        assert!(tracker.on_exit(Some(native)));
        assert!(!tracker.on_exit(Some(native)));
    }

    #[test]
    fn cut_flag_sets_bit2_in_camera_frame_without_clobbering_other_flags() {
        let mut frame = CameraFrame([0; 0xb0 / 4]);
        frame.0[FRAME_FLAGS_WORD] = 0x01;
        let pose = sample_pose(-2414.225, -5641.95, 7.929, 180.0, 50.0);
        // Reset global state cleanly before asserting.
        let _ = mark_cut_on_exit(&mut CameraFrame([0; 0xb0 / 4]), None);
        assert!(!has_active_cut_state());
        assert!(mark_cut_on_edited(&mut frame, pose));
        assert!(has_active_cut_state());
        assert_eq!(frame.0[FRAME_FLAGS_WORD], 0x05);

        let mut stationary = CameraFrame([0; 0xb0 / 4]);
        assert!(!mark_cut_on_edited(&mut stationary, pose));
        assert_eq!(stationary.0[FRAME_FLAGS_WORD], 0x00);

        // The title's own camera cuts under it: no cut of this view, the rest stays.
        let mut title_cuts = CameraFrame([0; 0xb0 / 4]);
        title_cuts.0[FRAME_FLAGS_WORD] = 0x1d;
        assert!(!mark_cut_on_edited(&mut title_cuts, pose));
        assert_eq!(title_cuts.0[FRAME_FLAGS_WORD], 0x11);
        assert_eq!(titles_cut(0x0c, true), 0);
        assert_eq!(titles_cut(0x0c, false), 0x0c);

        let native = sample_pose(-2414.225, -5659.95, 3.929, 0.0, 50.0);
        let mut exit_frame = CameraFrame([0; 0xb0 / 4]);
        assert!(mark_cut_on_exit(&mut exit_frame, Some(native)));
        assert!(!has_active_cut_state());
        assert_eq!(exit_frame.0[FRAME_FLAGS_WORD], CAMERA_CUT_FLAG);
    }

    #[test]
    fn abi_structs_meet_vmovaps_16_byte_alignment_and_retail_sizes() {
        assert_eq!(std::mem::size_of::<PackedMatrix64>(), 0x40);
        assert_eq!(std::mem::align_of::<PackedMatrix64>(), 16);
        assert_eq!(std::mem::size_of::<UnpackedMat4>(), 0x40);
        assert_eq!(std::mem::align_of::<UnpackedMat4>(), 16);
        assert_eq!(std::mem::size_of::<AlignedVec4>(), 0x10);
        assert_eq!(std::mem::align_of::<AlignedVec4>(), 16);
        assert_eq!(FRAME_FLAGS_WORD * 4, 0xa4);
    }

    #[test]
    fn frustum_override_guard_clears_thread_local_on_drop() {
        let pose = sample_pose(-2414.225, -5641.95, 7.929, 180.0, 60.0);
        assert!(STREAMER_FRUSTUM_OVERRIDE.with(Cell::get).is_none());
        {
            let _guard = FrustumOverrideGuard::arm(pose, 50.0);
            let active = STREAMER_FRUSTUM_OVERRIDE.with(Cell::get).unwrap();
            assert_eq!(active.pose, pose);
            assert_eq!(active.native_fov, 50.0);
        }
        assert!(STREAMER_FRUSTUM_OVERRIDE.with(Cell::get).is_none());
    }

    #[test]
    fn is_camera_cut_signature_targets_retail_gcamframe_flags() {
        // `f6 05 <disp32> 0c` is 7 bytes; RIP-relative target = site + 7 + disp32.
        assert_eq!(IS_CAMERA_CUT_BYTES[0], 0xf6);
        assert_eq!(IS_CAMERA_CUT_BYTES[1], 0x05);
        assert_eq!(IS_CAMERA_CUT_BYTES[6], 0x0c);
        let disp = i32::from_le_bytes(IS_CAMERA_CUT_BYTES[2..6].try_into().unwrap()) as isize;
        let target = (IS_CAMERA_CUT_SITE as isize + 7 + disp) as usize;
        assert_eq!(target, RETAIL_CAM_FRAME_FLAGS_RVA);
    }

    #[test]
    fn is_camera_cut_state_propagates_editor_cut_only_on_cut_tick_and_preserves_retail_cut() {
        // Retail cut bit (0x04 or 0x08) always passes through even when editor is off.
        assert!(is_camera_cut_state(0x04, false, false, false));
        assert!(is_camera_cut_state(0x08, false, false, false));
        assert!(!is_camera_cut_state(0x00, false, false, false));
        // Editor cut tick propagates ONLY when TITLE_CAMERA + PRE_VIEW + cut_tick are all set.
        assert!(is_camera_cut_state(0x00, true, true, true));
        assert!(!is_camera_cut_state(0x00, true, true, false));
        assert!(!is_camera_cut_state(0x00, false, true, true));
        assert!(!is_camera_cut_state(0x00, true, false, true));
    }

    #[test]
    fn prev_edited_for_publish_tracks_smooth_motion_and_resets_on_cut() {
        let mut tracker = CutTracker::default();
        let a = sample_pose(-2395.0, -5669.0, 5.7, 30.0, 60.0);
        let b = sample_pose(-2394.9, -5669.0, 5.7, 31.0, 60.0);
        let c = sample_pose(-2391.0, -5669.0, 5.7, 90.0, 60.0);
        // Before any edited pose, publish resets to current pose.
        assert_eq!(tracker.prev_for_publish(a), a);
        assert!(tracker.on_edited(a));
        // Smooth orbit step returns previous edited pose `a`.
        assert_eq!(tracker.prev_for_publish(b), a);
        // Large jump resets to current pose `c`.
        assert_eq!(tracker.prev_for_publish(c), c);
    }
}
