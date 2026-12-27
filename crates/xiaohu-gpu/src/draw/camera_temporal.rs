//! Cut detection and previous-frame pose bookkeeping for the opt-in
//! title-camera path (`XIAOHU_EDITOR_TITLE_CAMERA=1`).
//!
//! Temporal upscalers (DLSS/FSR/XeSS) and the title's 19 temporal-resolve
//! compute shaders must reset ONLY on genuine camera cuts (entry, large
//! translation/rotation/FOV jumps, frame gaps, or title-base settle frames),
//! and accumulate history cleanly with exact `prev_rendered -> curr_edited`
//! motion vectors on stationary and smoothly orbiting frames.
use xiaohu_core::mod_api::ViewPose;

/// Jump thresholds matching `apps/xiaohu/src/mod_api/title_camera_cull.rs`:
/// >= 2.0 m translation, > 15 deg yaw/pitch/roll, or >= 5.0 deg vertical FOV.
pub(super) const CUT_DIST_SQ_METERS: f32 = 4.0;
pub(super) const CUT_COS_ANGLE: f32 = 0.965_925_8;
pub(super) const CUT_FOV_DEG: f32 = 5.0;

pub(super) fn is_large_jump(a: &ViewPose, b: &ViewPose) -> bool {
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

/// Whether a transition in the requested editor pose represents a real camera
/// cut rather than smooth frame-to-frame motion.
pub(super) fn request_is_cut(
    prev: Option<ViewPose>,
    next: Option<ViewPose>,
    native: &ViewPose,
) -> bool {
    match (prev, next) {
        (None, None) => false,
        (None, Some(_)) => true,
        (Some(p), Some(n)) => is_large_jump(&p, &n),
        (Some(p), None) => is_large_jump(&p, native),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TitleStep {
    /// `(current_pose, previous_pose_for_motion)` to write into the 480-byte
    /// camera CBV, or `None` to leave the native CBV untouched.
    pub(super) rewrite: Option<(ViewPose, ViewPose)>,
    /// True only on a genuine camera cut (entry, large jump, frame gap, or
    /// 1-frame-pipelined title `base` jump settle).
    pub(super) cut: bool,
    /// True on the first native frame after exit so the next frame catches a
    /// 1-frame-pipelined jump of the title CBV `base` back to native.
    pub(super) exit_settle: bool,
}

/// Computes the rewrite pair `(curr, prev_for_motion)` and cut flag for one
/// frame on the `TITLE_CAMERA=1` path.
pub(super) fn plan_title_step(
    frame: u64,
    prev_frame_id: Option<u64>,
    prev_pose: Option<ViewPose>,
    prev_base: Option<ViewPose>,
    prev_exit_settle: bool,
    base: ViewPose,
    edited: Option<ViewPose>,
) -> TitleStep {
    let adjacent = prev_frame_id.is_some_and(|id| id.checked_add(1) == Some(frame));
    let base_jumped = adjacent && prev_base.is_some_and(|pb| is_large_jump(&pb, &base));

    if let Some(pose) = edited {
        let prev_rendered = if adjacent { prev_pose } else { None };
        let pose_cut = match prev_rendered {
            None => true,
            Some(prev) => is_large_jump(&prev, &pose),
        };
        let cut = pose_cut || base_jumped;
        let previous = if cut {
            pose
        } else {
            prev_rendered.unwrap_or(pose)
        };
        return TitleStep {
            rewrite: Some((pose, previous)),
            cut,
            exit_settle: false,
        };
    }

    if let Some(prev_edited) = prev_pose {
        let cut = !adjacent || is_large_jump(&prev_edited, &base) || base_jumped;
        let previous = if cut { base } else { prev_edited };
        return TitleStep {
            rewrite: Some((base, previous)),
            cut,
            exit_settle: true,
        };
    }

    if prev_exit_settle && adjacent && base_jumped {
        return TitleStep {
            rewrite: Some((base, base)),
            cut: true,
            exit_settle: false,
        };
    }

    TitleStep {
        rewrite: None,
        cut: false,
        exit_settle: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(x: f32, y: f32, z: f32, yaw_deg: f32, fov: f32) -> ViewPose {
        let (s, c) = yaw_deg.to_radians().sin_cos();
        [c, s, 0.0, 0.0, 0.0, 1.0, s, -c, 0.0, x, y, z, fov]
    }

    fn rolled_pose(x: f32, y: f32, z: f32, roll_deg: f32, fov: f32) -> ViewPose {
        let (s, c) = roll_deg.to_radians().sin_cos();
        // Keep back = (0, -1, 0) fixed while rolling right/up around forward.
        [c, 0.0, s, -s, 0.0, c, 0.0, -1.0, 0.0, x, y, z, fov]
    }

    #[test]
    fn large_jump_detects_translation_yaw_roll_and_fov_cuts_but_allows_smooth_motion() {
        let a = pose(-2395.0, -5669.0, 5.7, 0.0, 60.0);
        // Smooth orbit / slow dolly / gentle FOV ease: NOT a cut.
        assert!(!is_large_jump(&a, &pose(-2394.8, -5668.9, 5.75, 2.5, 60.5)));
        assert!(!is_large_jump(&a, &pose(-2393.1, -5669.0, 5.7, 14.0, 64.9)));
        assert!(!is_large_jump(&a, &rolled_pose(-2395.0, -5669.0, 5.7, 10.0, 60.0)));
        // Translation >= 2.0 m: cut.
        assert!(is_large_jump(&a, &pose(-2393.0, -5669.0, 5.7, 0.0, 60.0)));
        // Yaw > 15 deg: cut.
        assert!(is_large_jump(&a, &pose(-2395.0, -5669.0, 5.7, 16.0, 60.0)));
        // Pure roll > 15 deg (with back unchanged): cut.
        assert!(is_large_jump(&a, &rolled_pose(-2395.0, -5669.0, 5.7, 20.0, 60.0)));
        // FOV >= 5.0 deg: cut.
        assert!(is_large_jump(&a, &pose(-2395.0, -5669.0, 5.7, 0.0, 65.0)));
    }

    #[test]
    fn request_is_cut_distinguishes_entry_smooth_orbit_cut_and_exit() {
        let native = pose(-2407.0, -5660.0, 3.9, 0.0, 49.55);
        let edit_a = pose(-2395.0, -5669.0, 5.7, 30.0, 60.0);
        let edit_a_orbit = pose(-2394.9, -5669.0, 5.7, 31.5, 60.0);
        let edit_b = pose(-2393.0, -5671.0, 6.2, 60.0, 60.0);

        assert!(!request_is_cut(None, None, &native));
        assert!(request_is_cut(None, Some(edit_a), &native));
        assert!(!request_is_cut(Some(edit_a), Some(edit_a), &native));
        assert!(!request_is_cut(Some(edit_a), Some(edit_a_orbit), &native));
        assert!(request_is_cut(Some(edit_a_orbit), Some(edit_b), &native));
        assert!(request_is_cut(Some(edit_b), None, &native));
        // Exiting from near-native pose does not force a cut.
        assert!(!request_is_cut(Some(native), None, &native));
    }

    #[test]
    fn still_camera_resets_only_on_entry_and_base_settle_then_accumulates() {
        let native = pose(-2407.0, -5660.0, 3.9, 0.0, 49.55);
        let edited = pose(-2395.0, -5669.0, 5.7, 30.0, 60.0);

        // Frame 7800: native gameplay.
        let s0 = plan_title_step(7800, None, None, None, false, native, None);
        assert_eq!(s0, TitleStep { rewrite: None, cut: false, exit_settle: false });

        // Frame 7801: entry into edited camera while title CBV still holds native.
        let s1 = plan_title_step(7801, Some(7800), None, Some(native), false, native, Some(edited));
        assert_eq!(s1.rewrite, Some((edited, edited)));
        assert!(s1.cut);

        // Frame 7802: title delivers edited in `base` (base jumps native -> edited).
        let s2 = plan_title_step(7802, Some(7801), Some(edited), Some(native), false, edited, Some(edited));
        assert_eq!(s2.rewrite, Some((edited, edited)));
        assert!(s2.cut);

        // Frame 7803..7825: stationary at edited — zero cuts, full temporal accumulation.
        let s3 = plan_title_step(7803, Some(7802), Some(edited), Some(edited), false, edited, Some(edited));
        assert_eq!(s3.rewrite, Some((edited, edited)));
        assert!(!s3.cut);
    }

    #[test]
    fn smooth_orbit_keeps_exact_prev_to_curr_motion_without_cutting_and_zeros_on_stop() {
        let p0 = pose(-2395.0, -5669.0, 5.7, 30.0, 60.0);
        let p1 = pose(-2394.9, -5669.05, 5.7, 31.0, 60.0);
        let p2 = pose(-2394.8, -5669.10, 5.7, 32.0, 60.0);

        // Frame 7850: orbit begins (title CBV still holds p0, editor wants p1).
        let s1 = plan_title_step(7850, Some(7849), Some(p0), Some(p0), false, p0, Some(p1));
        assert_eq!(s1.rewrite, Some((p1, p0)));
        assert!(!s1.cut);

        // Frame 7851: orbit continues (title CBV now holds p1, editor wants p2).
        let s2 = plan_title_step(7851, Some(7850), Some(p1), Some(p0), false, p1, Some(p2));
        assert_eq!(s2.rewrite, Some((p2, p1)));
        assert!(!s2.cut);

        // Frame 7852: camera stops at p2 (title CBV now holds p2 with 1-frame-lagged prev=p1).
        // `rewrite` sets prev=p2 so frame 7852 has exact zero motion, not phantom p1->p2.
        let s3 = plan_title_step(7852, Some(7851), Some(p2), Some(p1), false, p2, Some(p2));
        assert_eq!(s3.rewrite, Some((p2, p2)));
        assert!(!s3.cut);
    }

    #[test]
    fn real_cut_and_delayed_exit_reset_cleanly_then_return_to_native() {
        let native = pose(-2407.0, -5660.0, 3.9, 0.0, 49.55);
        let p_a = pose(-2395.0, -5669.0, 5.7, 30.0, 60.0);
        let p_b = pose(-2393.0, -5671.0, 6.2, 60.0, 60.0);

        // Cut from p_a to p_b: cut on request frame (7906) and base-settle frame (7907).
        let c0 = plan_title_step(7906, Some(7905), Some(p_a), Some(p_a), false, p_a, Some(p_b));
        assert_eq!(c0.rewrite, Some((p_b, p_b)));
        assert!(c0.cut);
        let c1 = plan_title_step(7907, Some(7906), Some(p_b), Some(p_a), false, p_b, Some(p_b));
        assert_eq!(c1.rewrite, Some((p_b, p_b)));
        assert!(c1.cut);
        let c2 = plan_title_step(7908, Some(7907), Some(p_b), Some(p_b), false, p_b, Some(p_b));
        assert_eq!(c2.rewrite, Some((p_b, p_b)));
        assert!(!c2.cut);

        // Frame gap forces a cut reset.
        let gap = plan_title_step(7911, Some(7908), Some(p_b), Some(p_b), false, p_b, Some(p_b));
        assert_eq!(gap.rewrite, Some((p_b, p_b)));
        assert!(gap.cut);

        // Exit at 7936 while title CBV still holds p_b, then title returns to native at 7937.
        let e0 = plan_title_step(7936, Some(7935), Some(p_b), Some(p_b), false, p_b, None);
        assert_eq!(e0.rewrite, Some((p_b, p_b)));
        assert!(!e0.cut);
        assert!(e0.exit_settle);

        let e1 = plan_title_step(7937, Some(7936), None, Some(p_b), e0.exit_settle, native, None);
        assert_eq!(e1.rewrite, Some((native, native)));
        assert!(e1.cut);
        assert!(!e1.exit_settle);

        // Frame 7938: back to untouched native gameplay.
        let e2 = plan_title_step(7938, Some(7937), None, Some(native), e1.exit_settle, native, None);
        assert_eq!(e2, TitleStep { rewrite: None, cut: false, exit_settle: false });
    }
}
