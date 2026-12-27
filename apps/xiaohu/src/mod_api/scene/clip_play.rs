//! Title-driven clip playback and locomotion for 3D replay puppets (`XIAOHU_EDITOR_POSE_BY_CLIP`).
//!
//! Opt-in behind `XIAOHU_EDITOR_POSE_BY_CLIP` (`0` / unset by default: zero captures,
//! zero native calls, zero hooks, zero behavior change).
//!
//! When enabled:
//! 1. During recording (`snapshot::gather_snapshot`), captures each live ped's active
//!    `CTaskScriptedAnimation` (primary and secondary slots: dictionary hash, clip hash,
//!    live normalized phase `[0, 1]`, live rate, flags, dictionary table flag), live
//!    `CPedMotionData` MoveBlendRatio, and a compact 16-joint Bank-2 body pose fingerprint
//!    into a bounded in-memory host sidecar ring (no ABI v4 or `.vclip` format changes).
//! 2. During 3D Replay (`puppets::SceneLeaseManager::tick_on_script_thread`), matches each
//!    ped double to its recorded track (by model, outfit, position, and pose fingerprint —
//!    surviving seeks, loops, pauses, slow motion, and `settle=2` frame-by-frame exports),
//!    excludes the double from `pose::WATCH_OVERRIDE` so the title's own motion tree,
//!    composer, loose-piece spring solver (`0x48b0590`), swing (`0x48b1350`/`0x6e9390`),
//!    cloth/hair (`0x4eecdc0`), and skinning run natively, and drives the double via:
//!    - **Tier 1 (recorded scripted clip)**: `TASK_SCRIPTED_ANIMATION` (`0x44c15b0`) plus
//!      runtime phase/rate scrubbing (`0x17f1a90` -> `0x17f1b50` `SetTime` and `0x13eff20`
//!      `SetRate`).
//!    - **Tier 2 (non-scripted locomotion / old `.vclip` files)**: `CPedMotionData`
//!      MoveBlendRatio clamp/reset natives (`0x4bda030`/`0x4bd9930`/`0x4bc8200`/`0x4bc7ee0`)
//!      driven by captured MBR or horizontal ground speed `|Δpos_xy| / Δt`.
//!
//! Retail 1.0.2.1 title evidence (all `[C]` verified in PE disassembly / bytes):
//! - `CPedIntelligence` (`col 0x46`, `0x04DA_10F0([ped + 0x9c])`):
//!   - Primary task tree `[intel + 0x650]`, searched by `0x04F3_EA60(tree, task_type=1, prio=3)`
//!     (matches `0x5c30aec..0x5c30bb2`).
//!   - Secondary task slot `t = [[intel + 0x658] + 0x28]` when `([t + 0xd0] & 0x7ff) == 1`
//!     (matches `0x5c30bb7..0x5c30bdb`).
//! - `CTaskScriptedAnimation` (`task_type == 1`):
//!   - `[task + 0x588]` -> 0x200-byte params object (`+0x70` dict hash, `+0x74` clip hash,
//!     `+0x78` start phase, `+0x7c` rate, `+0x94` weight, `+0xc0` filter, `+0xdc`/`+0xfc`
//!     blends, `+0x1a0` duration_ms; `0x4a4f470..0x4a4f548`, `0x4a4f6e7`, `0x52cb85d`).
//!   - `[task + 0x118]` `u8`: `0` = logical dictionary table (`ClipBlock::by_table = 1`),
//!     `1` = part hash (`0x4a4f112`, `0x4a503f8`).
//!   - `[task + 0x4c0]` `crClip*` (`0x4a50411`, `0x52cb850`).
//!   - `[task + 0x500]` `u64` flags (bit 0 = loop, bit 1 = hold last frame; `0x4a3c410`,
//!     `0x4a4f83b`).
//!   - `[task + 0x1f8]` `fwMoveNetworkPlayer*` (`0x5228df0`).
//!   - Live normalized phase `[0, 1]`: `0x052C_B6A0(task) -> f32` (queries MoVE `"PhaseOut"`
//!     `0x82d32a3c` / fallback `0x900ad3b2` / `[task + 0xaa8]`).
//!   - Live rate: `0x0503_FBB0(task) -> f32` (queries MoVE `0xc9dceb75` / `[[task+0x588]+0x7c]`).
//!   - Runtime phase scrub: `0x017F_1A90(task, phase_0_to_1)` converts to seconds via
//!     `0x17f1ad0` and tail-jumps to `0x017F_1B50(task, time_s)`, writing `[task + 0x75c]`
//!     and pushing MoVE `0x2140d84d` / `anim_director` `col 6` `0x01c9258e` (called paired
//!     with `0x13eff20` at `0x17f18a2`, `0x2fac7fc`, `0x3d3e1e6`, `0x5204d49`).
//!   - Runtime rate scrub: `0x013E_FF20(task, rate)` (writes `[task + 0x5cc]`/`[+0x77c]`,
//!     pushes MoVE `0x008fa91e` / `col 6` `0x09406b3b`; `rate == 0.0` freezes at `[task+0x75c]`
//!     with bit `0x8` of `[task + 0x798]`).
//! - `CPedMotionData` (`col 0x2c`, `0x04D9_F7C0([ped + 0x9c])`):
//!   - Motion blend block at `[md + 0x14b0]`: clamped desired MBR XY at `[md + 0x14d0..+0x14d8]`
//!     (`0x9072e0`, `0x908680`), min/max clamps via `0x04BD_A030`/`0x04BD_9930` and resets via
//!     `0x04BC_8200`/`0x04BC_7EE0`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

use xiaohu_core::mod_api::{BoneQts, SceneTransform, timestamp_ns};

use super::{anims, natives};

// ---------------------------------------------------------------------------
// Retail 1.0.2.1 RVAs and verified 16-byte prologues (`[C]`)
// ---------------------------------------------------------------------------

const FN_COL46_PED_INTEL: usize = 0x04DA_10F0;
const FN_TASK_TREE_FIND: usize = 0x04F3_EA60;
const FN_SCRIPTED_GET_PHASE: usize = 0x052C_B6A0;
const FN_SCRIPTED_GET_RATE: usize = 0x0503_FBB0;
const FN_SCRIPTED_SET_PHASE: usize = 0x017F_1A90;
const FN_SCRIPTED_SET_RATE: usize = 0x013E_FF20;
const FN_COL2C_MOTION_DATA: usize = 0x04D9_F7C0;

const NATIVE_SET_PED_MIN_MOVE_BLEND_RATIO: usize = 0x04BD_A030;
const NATIVE_SET_PED_MAX_MOVE_BLEND_RATIO: usize = 0x04BD_9930;
const NATIVE_RESET_PED_MIN_MOVE_BLEND_RATIO: usize = 0x04BC_8200;
const NATIVE_RESET_PED_MAX_MOVE_BLEND_RATIO: usize = 0x04BC_7EE0;

const TASK_TYPE_SCRIPTED_ANIM: u32 = 1;
const TASK_PRIORITY_PRIMARY: u32 = 3;

#[rustfmt::skip]
const SCRIPTED_BYTE_CHECKS: &[(&str, usize, &[u8])] = &[
    ("col 0x46 CPedIntelligence", FN_COL46_PED_INTEL, &[
        0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x06, 0x00, 0x75, 0x3A, 0x81, 0xE1,
    ]),
    ("CTaskTree::FindByType", FN_TASK_TREE_FIND, &[
        0x8B, 0x05, 0xF2, 0x57, 0xCF, 0x02, 0x4C, 0x8D, 0x0D, 0xA3, 0x65, 0xA1, 0x05, 0x48, 0xC1, 0xE0,
    ]),
    ("CTaskScriptedAnimation::GetPhase", FN_SCRIPTED_GET_PHASE, &[
        0x56, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x89, 0xCE, 0xC7, 0x44, 0x24, 0x2C, 0x00, 0x00, 0x00, 0x00,
    ]),
    ("CTaskScriptedAnimation::GetRate", FN_SCRIPTED_GET_RATE, &[
        0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE, 0xE8, 0x33, 0x92, 0x1E, 0x00, 0x48, 0x85, 0xC0,
    ]),
    ("CTaskScriptedAnimation::SetPhase", FN_SCRIPTED_SET_PHASE, &[
        0x56, 0x48, 0x83, 0xEC, 0x30, 0x4C, 0x8D, 0x44, 0x24, 0x2C, 0x48, 0x89, 0xCE, 0x41, 0xC7, 0x00,
    ]),
    ("CTaskScriptedAnimation::SetTime", 0x017F_1B50, &[
        0x56, 0x48, 0x83, 0xEC, 0x50, 0xC5, 0xF8, 0x29, 0x7C, 0x24, 0x40, 0xC5, 0xF8, 0x29, 0x74, 0x24,
    ]),
    ("CTaskScriptedAnimation::SetRate", FN_SCRIPTED_SET_RATE, &[
        0x56, 0x57, 0x48, 0x83, 0xEC, 0x48, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x30, 0xC5, 0xF8, 0x28, 0xF1,
    ]),
];

#[rustfmt::skip]
const LOCO_BYTE_CHECKS: &[(&str, usize, &[u8])] = &[
    ("col 0x2c CPedMotionData", FN_COL2C_MOTION_DATA, &[
        0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x06, 0x00, 0x75, 0x3A, 0x81, 0xE1,
    ]),
    ("SET_PED_MIN_MOVE_BLEND_RATIO", NATIVE_SET_PED_MIN_MOVE_BLEND_RATIO, &[
        0x56, 0x48, 0x83, 0xEC, 0x40, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x30, 0x83, 0x79, 0x10, 0x00, 0x48,
    ]),
    ("SET_PED_MIN_MOVE_BLEND_RATIO worker", 0x04BE_04B0, &[
        0x48, 0x83, 0xEC, 0x38, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x20, 0x48, 0x85, 0xC9, 0x74, 0x3C, 0x8B,
    ]),
    ("SET_PED_MAX_MOVE_BLEND_RATIO", NATIVE_SET_PED_MAX_MOVE_BLEND_RATIO, &[
        0x56, 0x48, 0x83, 0xEC, 0x40, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x30, 0x83, 0x79, 0x10, 0x00, 0x48,
    ]),
    ("SET_PED_MAX_MOVE_BLEND_RATIO worker", 0x04BE_0BD0, &[
        0x48, 0x83, 0xEC, 0x38, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x20, 0x48, 0x85, 0xC9, 0x74, 0x3C, 0x8B,
    ]),
    ("RESET_PED_MIN_MOVE_BLEND_RATIO", NATIVE_RESET_PED_MIN_MOVE_BLEND_RATIO, &[
        0x56, 0x48, 0x83, 0xEC, 0x30, 0x83, 0x79, 0x10, 0x00, 0x48, 0x89, 0xCE, 0x78, 0x4C, 0x48, 0x8D,
    ]),
    ("RESET_PED_MIN_MOVE_BLEND_RATIO worker", 0x04BE_E4D0, &[
        0x48, 0x83, 0xEC, 0x28, 0x48, 0x85, 0xC9, 0x74, 0x17, 0x8B, 0x89, 0x9C, 0x00, 0x00, 0x00, 0xE8,
    ]),
    ("RESET_PED_MAX_MOVE_BLEND_RATIO", NATIVE_RESET_PED_MAX_MOVE_BLEND_RATIO, &[
        0x56, 0x48, 0x83, 0xEC, 0x30, 0x83, 0x79, 0x10, 0x00, 0x48, 0x89, 0xCE, 0x78, 0x4C, 0x48, 0x8D,
    ]),
    ("RESET_PED_MAX_MOVE_BLEND_RATIO worker", 0x04BE_E6F0, &[
        0x48, 0x83, 0xEC, 0x28, 0x48, 0x85, 0xC9, 0x74, 0x17, 0x8B, 0x89, 0x9C, 0x00, 0x00, 0x00, 0xE8,
    ]),
];

// ---------------------------------------------------------------------------
// Configuration (`XIAOHU_EDITOR_POSE_BY_CLIP`)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipPlayMode {
    /// Default: disabled (zero overhead, zero behavior change).
    Off,
    /// Full clip-driven playback: scripted clips (with phase/rate scrub) + locomotion
    /// for non-scripted peds; keeps `FREEZE_ENTITY_POSITION(1)`.
    All,
    /// Same as `All`, but clears `FREEZE_ENTITY_POSITION` while a non-scripted ped has
    /// active horizontal gait (`mbr > 0.1`), testing whether freeze blocks `CTaskMotionPed`.
    AllUnfrozen,
    /// Takes over only peds that matched a recorded `CTaskScriptedAnimation`; non-scripted
    /// peds keep the existing bone-override path.
    ScriptedOnly,
}

impl ClipPlayMode {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "0" | "off" | "false" | "no" => Some(Self::Off),
            "1" | "on" | "true" | "yes" | "all" => Some(Self::All),
            "all_unfrozen" | "unfrozen" => Some(Self::AllUnfrozen),
            "scripted" | "scripted_only" => Some(Self::ScriptedOnly),
            _ => None,
        }
    }

    #[inline]
    pub fn is_on(self) -> bool {
        !matches!(self, Self::Off)
    }

    #[inline]
    pub fn drives_non_scripted(self) -> bool {
        matches!(self, Self::All | Self::AllUnfrozen)
    }

    #[inline]
    pub fn unfreeze_locomotion(self) -> bool {
        matches!(self, Self::AllUnfrozen)
    }
}

static MODE: LazyLock<ClipPlayMode> = LazyLock::new(|| match std::env::var("XIAOHU_EDITOR_POSE_BY_CLIP") {
    Ok(raw) => match ClipPlayMode::parse(&raw) {
        Some(m) => m,
        None => {
            tracing::warn!(
                value = raw.as_str(),
                "scene-clip-play: unknown XIAOHU_EDITOR_POSE_BY_CLIP value; staying off"
            );
            ClipPlayMode::Off
        }
    },
    Err(_) => ClipPlayMode::Off,
});

static SCRIPTED_OK: AtomicBool = AtomicBool::new(false);
static LOCO_OK: AtomicBool = AtomicBool::new(false);

static LOG_CAPTURED: AtomicU64 = AtomicU64::new(0);
static LOG_MATCHED: AtomicU64 = AtomicU64::new(0);
static LOG_STARTED: AtomicU64 = AtomicU64::new(0);
static LOG_SCRUBBED: AtomicU64 = AtomicU64::new(0);
static LOG_LOCO: AtomicU64 = AtomicU64::new(0);

#[inline]
pub fn mode() -> ClipPlayMode {
    *MODE
}

#[inline]
pub fn enabled() -> bool {
    MODE.is_on()
}

pub fn scripted_available() -> bool {
    SCRIPTED_OK.load(Ordering::Acquire) && anims::is_available()
}

pub fn locomotion_available() -> bool {
    LOCO_OK.load(Ordering::Acquire)
}

fn verify_table(image: &[u8], checks: &[(&'static str, usize, &[u8])]) -> Result<(), (&'static str, usize)> {
    for &(what, rva, expected) in checks {
        let end = rva.saturating_add(expected.len());
        if end > image.len() || &image[rva..end] != expected {
            return Err((what, rva));
        }
    }
    Ok(())
}

/// Called once from `scene::install`. No-op when `XIAOHU_EDITOR_POSE_BY_CLIP` is off.
///
/// # Safety
/// `base .. base + size` is the mapped retail 1.0.2.1 title image.
pub unsafe fn install(base: usize, size: usize) {
    let m = mode();
    if !m.is_on() {
        return;
    }
    let image = unsafe { std::slice::from_raw_parts(base as *const u8, size) };
    let scripted_res = verify_table(image, SCRIPTED_BYTE_CHECKS);
    let loco_res = verify_table(image, LOCO_BYTE_CHECKS);
    if let Err((what, rva)) = scripted_res {
        tracing::warn!(
            what,
            rva = format_args!("{rva:#x}"),
            "scene-clip-play: retail code mismatch; scripted clip capture/scrub disabled"
        );
    }
    if let Err((what, rva)) = loco_res {
        tracing::warn!(
            what,
            rva = format_args!("{rva:#x}"),
            "scene-clip-play: retail code mismatch; locomotion fallback disabled"
        );
    }
    let scripted_ok = scripted_res.is_ok() && anims::is_available();
    let loco_ok = loco_res.is_ok();
    SCRIPTED_OK.store(scripted_ok, Ordering::Release);
    LOCO_OK.store(loco_ok, Ordering::Release);
    tracing::info!(
        mode = ?m,
        scripted_ok,
        loco_ok,
        unfreeze_locomotion = m.unfreeze_locomotion(),
        "scene-clip-play: installed (XIAOHU_EDITOR_POSE_BY_CLIP)"
    );
}

pub fn on_detach() {
    SCRIPTED_OK.store(false, Ordering::Release);
    LOCO_OK.store(false, Ordering::Release);
    if enabled() {
        CAPTURE_BOOK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        DRIVEN_ENTITIES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

// ---------------------------------------------------------------------------
// Compact Bank-2 body pose fingerprint + host-side capture sidecar ring
// ---------------------------------------------------------------------------

pub const SIG_JOINTS: usize = 16;
const MAX_TRACKS: usize = 96;
const MAX_SAMPLES_PER_TRACK: usize = 900;
/// Gap between recordings above which a new track is started for the same entity (3 s).
const TAKE_GAP_NS: u64 = 3_000_000_000;
/// Max world distance from puppet position to recorded track sample to allow a match (m).
const MAX_MATCH_DIST_M: f32 = 2.5;
/// Scene step code for cut/seek (`hair_time::CUT`).
pub const SCENE_STEP_CUT: u16 = 0xFFFF;
/// Scene step unit in seconds (`100 us`).
const SCENE_STEP_UNIT_S: f32 = 1e-4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CapturedClip {
    pub dict_hash: u32,
    pub clip_hash: u32,
    pub phase: f32,
    pub rate: f32,
    pub flags: u64,
    pub by_table: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct CapturedSample {
    pub timestamp_ns: u64,
    pub pos: [f32; 3],
    pub primary: Option<CapturedClip>,
    pub secondary: Option<CapturedClip>,
    pub mbr: f32,
    pub bone_count: u32,
    pub pose_sig: [[f32; 3]; SIG_JOINTS],
}

#[derive(Clone, Debug)]
pub struct CapturedTrack {
    pub id: u64,
    pub stable_id: u64,
    pub model_hash: u64,
    pub outfit: u32,
    pub is_player: bool,
    pub has_scripted_clip: bool,
    pub last_timestamp_ns: u64,
    pub samples: VecDeque<CapturedSample>,
}

/// Extracts `SIG_JOINTS` evenly spaced Bank-2 body joint translations from a bone slice.
/// Handles both `ACCUM_ONLY` (`M` bones) and `DUAL_BANK` (`2*M + 1`, Bank 2 at `M+1..`).
pub fn extract_pose_sig(bones: &[BoneQts], pose_flags: u32) -> (u32, [[f32; 3]; SIG_JOINTS]) {
    let bank2 = if (pose_flags & 1) != 0 && bones.len() >= 3 && (bones.len() % 2 == 1) {
        let m = (bones.len() - 1) / 2;
        &bones[m + 1..]
    } else {
        bones
    };
    let n = bank2.len();
    let mut sig = [[0.0f32; 3]; SIG_JOINTS];
    if n < SIG_JOINTS {
        return (0, sig);
    }
    // Sample strictly within the body span (`<= 512`) so LOD-0 vs LOD-1 worn-cloth tails
    // do not shift the sampled joint indices.
    let span = n.min(512);
    for (k, out) in sig.iter_mut().enumerate() {
        let idx = (k * span) / SIG_JOINTS;
        *out = bank2[idx].trans;
    }
    (n as u32, sig)
}

#[inline]
fn dist3_sq(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

fn mean_sig_dist_sq(a: &[[f32; 3]; SIG_JOINTS], b: &[[f32; 3]; SIG_JOINTS]) -> f32 {
    let mut acc = 0.0f32;
    for k in 0..SIG_JOINTS {
        acc += dist3_sq(a[k], b[k]);
    }
    acc / (SIG_JOINTS as f32)
}

/// Shortest signed angular-like difference on the `[0, 1)` loop circle.
pub fn phase_wrap_diff(a: f32, b: f32) -> f32 {
    let mut d = (b - a).rem_euclid(1.0);
    if d > 0.5 {
        d -= 1.0;
    }
    d
}

#[derive(Debug, Default)]
pub struct ClipCaptureBook {
    next_track_id: u64,
    tracks: Vec<CapturedTrack>,
}

impl ClipCaptureBook {
    pub fn clear(&mut self) {
        self.tracks.clear();
    }

    pub fn record(
        &mut self,
        stable_id: u64,
        model_hash: u64,
        outfit: u32,
        is_player: bool,
        sample: CapturedSample,
    ) {
        let has_clip = sample.primary.is_some() || sample.secondary.is_some();
        // Record actors that have an active scripted clip, non-zero locomotion MBR, or already
        // have an open track in this take (so transitions between clip and idle stay intact).
        let existing_idx = self.tracks.iter().rposition(|t| {
            t.stable_id == stable_id
                && t.model_hash == model_hash
                && t.outfit == outfit
                && sample.timestamp_ns >= t.last_timestamp_ns
                && sample.timestamp_ns - t.last_timestamp_ns <= TAKE_GAP_NS
        });
        if let Some(i) = existing_idx {
            let t = &mut self.tracks[i];
            if t.samples.len() >= MAX_SAMPLES_PER_TRACK {
                t.samples.pop_front();
            }
            t.has_scripted_clip |= has_clip;
            t.last_timestamp_ns = sample.timestamp_ns;
            t.samples.push_back(sample);
            return;
        }
        if !has_clip && sample.mbr <= 0.05 {
            return;
        }
        if self.tracks.len() >= MAX_TRACKS {
            if let Some((oldest, _)) = self
                .tracks
                .iter()
                .enumerate()
                .min_by_key(|(_, t)| t.last_timestamp_ns)
            {
                self.tracks.swap_remove(oldest);
            }
        }
        self.next_track_id = self.next_track_id.wrapping_add(1).max(1);
        let mut samples = VecDeque::with_capacity(128);
        samples.push_back(sample);
        self.tracks.push(CapturedTrack {
            id: self.next_track_id,
            stable_id,
            model_hash,
            outfit,
            is_player,
            has_scripted_clip: has_clip,
            last_timestamp_ns: sample.timestamp_ns,
            samples,
        });
    }

    /// Finds the best captured track for a playback puppet (prefers tracks with scripted clips,
    /// exact model/outfit match, closest world position and pose fingerprint, and newest take).
    pub fn match_track(
        &self,
        model_hash: u64,
        outfit: u32,
        is_player: bool,
        pos: [f32; 3],
        bone_count: u32,
        sig: &[[f32; 3]; SIG_JOINTS],
        claimed_ids: &[u64],
    ) -> Option<(u64, usize)> {
        let max_d2 = MAX_MATCH_DIST_M * MAX_MATCH_DIST_M;
        let mut best: Option<(bool, bool, f32, u64, u64, usize)> = None;
        // Tuple sort order (better = larger):
        // (unclaimed, has_scripted_clip, -cost, last_timestamp_ns, track_id, sample_idx)
        for t in &self.tracks {
            let model_ok = (model_hash != 0 && t.model_hash == model_hash)
                || (is_player && t.is_player);
            if !model_ok {
                continue;
            }
            if outfit != 0 && t.outfit != 0 && t.outfit != outfit {
                continue;
            }
            let Some((s_idx, cost, min_pos_d2)) = best_sample_in_track(t, pos, bone_count, sig, None)
            else {
                continue;
            };
            if min_pos_d2 > max_d2 {
                continue;
            }
            let unclaimed = !claimed_ids.contains(&t.id);
            let replace = match best {
                None => true,
                Some((b_unclaimed, b_scripted, b_cost, b_ts, _, _)) => {
                    if unclaimed != b_unclaimed {
                        unclaimed
                    } else if t.has_scripted_clip != b_scripted {
                        t.has_scripted_clip
                    } else if (cost - b_cost).abs() > 0.02 {
                        cost < b_cost
                    } else {
                        t.last_timestamp_ns > b_ts
                    }
                }
            };
            if replace {
                best = Some((unclaimed, t.has_scripted_clip, cost, t.last_timestamp_ns, t.id, s_idx));
            }
        }
        best.map(|(_, _, _, _, tid, idx)| (tid, idx))
    }

    pub fn lookup_sample(
        &self,
        track_id: u64,
        pos: [f32; 3],
        bone_count: u32,
        sig: &[[f32; 3]; SIG_JOINTS],
        hint_idx: Option<usize>,
    ) -> Option<(usize, CapturedSample)> {
        let track = self.tracks.iter().find(|t| t.id == track_id)?;
        // On continuous play, first try a local window around `hint_idx` so periodic dance
        // loops advance monotonically without jumping to an earlier identical cycle.
        if let Some(hint) = hint_idx
            && let Some((idx, cost, pos_d2)) =
                best_sample_in_track(track, pos, bone_count, sig, Some(hint))
            && pos_d2 <= 1.0
            && cost <= 0.12
        {
            return track.samples.get(idx).copied().map(|s| (idx, s));
        }
        let (idx, _, pos_d2) = best_sample_in_track(track, pos, bone_count, sig, None)?;
        if pos_d2 > MAX_MATCH_DIST_M * MAX_MATCH_DIST_M {
            return None;
        }
        track.samples.get(idx).copied().map(|s| (idx, s))
    }
}

fn best_sample_in_track(
    track: &CapturedTrack,
    pos: [f32; 3],
    bone_count: u32,
    sig: &[[f32; 3]; SIG_JOINTS],
    hint: Option<usize>,
) -> Option<(usize, f32, f32)> {
    let len = track.samples.len();
    if len == 0 {
        return None;
    }
    let (lo, hi) = match hint {
        Some(h) => (h.saturating_sub(3), (h + 10).min(len)),
        None => (0, len),
    };
    let mut best: Option<(usize, f32, f32)> = None;
    for i in lo..hi {
        let s = &track.samples[i];
        let pos_d2 = dist3_sq(s.pos, pos);
        let sig_d2 = if bone_count >= SIG_JOINTS as u32 && s.bone_count == bone_count {
            mean_sig_dist_sq(&s.pose_sig, sig) * 16.0
        } else {
            0.0
        };
        let cost = pos_d2 * 4.0 + sig_d2;
        if best.is_none_or(|(_, bc, _)| cost < bc) {
            best = Some((i, cost, pos_d2));
        }
    }
    best
}

static CAPTURE_BOOK: Mutex<ClipCaptureBook> = Mutex::new(ClipCaptureBook {
    next_track_id: 0,
    tracks: Vec::new(),
});

/// Live entity pointers currently driven by `ClipPlayer` during 3D Replay, excluded from
/// `capture_ped` so playback doubles never overwrite live gameplay or Director recordings.
static DRIVEN_ENTITIES: Mutex<Vec<usize>> = Mutex::new(Vec::new());

pub fn is_driven_entity(ent: usize) -> bool {
    ent != 0
        && DRIVEN_ENTITIES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&ent)
}

fn replace_driven_entities(iter: impl Iterator<Item = usize>) {
    let mut list = DRIVEN_ENTITIES.lock().unwrap_or_else(|e| e.into_inner());
    list.clear();
    list.extend(iter.filter(|&e| e != 0));
}

// ---------------------------------------------------------------------------
// Live retail 1.0.2.1 readers & scrubbers (`[C]`)
// ---------------------------------------------------------------------------

unsafe fn ped_intelligence(base: usize, ent: usize) -> usize {
    if !natives::plausible_ptr(ent) || unsafe { natives::read_u8(ent + 0x30) } != 3 {
        return 0;
    }
    let col_id = unsafe { natives::read_u32(ent + 0x9C) };
    type GetIntel = unsafe extern "system" fn(u32) -> usize;
    let f: GetIntel = unsafe { std::mem::transmute(base + FN_COL46_PED_INTEL) };
    let intel = unsafe { f(col_id) };
    if natives::plausible_ptr(intel) { intel } else { 0 }
}

unsafe fn find_primary_scripted_task(base: usize, ent: usize) -> usize {
    let intel = unsafe { ped_intelligence(base, ent) };
    if intel == 0 {
        return 0;
    }
    let tree = unsafe { natives::read_u64(intel + 0x650) as usize };
    if !natives::plausible_ptr(tree) {
        return 0;
    }
    type FindTask = unsafe extern "system" fn(usize, u32, u32) -> usize;
    let find: FindTask = unsafe { std::mem::transmute(base + FN_TASK_TREE_FIND) };
    let task = unsafe { find(tree, TASK_TYPE_SCRIPTED_ANIM, TASK_PRIORITY_PRIMARY) };
    if natives::plausible_ptr(task) { task } else { 0 }
}

unsafe fn find_secondary_scripted_task(base: usize, ent: usize) -> usize {
    let intel = unsafe { ped_intelligence(base, ent) };
    if intel == 0 {
        return 0;
    }
    let sec_mgr = unsafe { natives::read_u64(intel + 0x658) as usize };
    if !natives::plausible_ptr(sec_mgr) {
        return 0;
    }
    let task = unsafe { natives::read_u64(sec_mgr + 0x28) as usize };
    if !natives::plausible_ptr(task) {
        return 0;
    }
    let task_type = unsafe { natives::read_u32(task + 0xD0) } & 0x7FF;
    if task_type == TASK_TYPE_SCRIPTED_ANIM { task } else { 0 }
}

unsafe fn read_scripted_task(base: usize, task: usize) -> Option<CapturedClip> {
    if !natives::plausible_ptr(task) {
        return None;
    }
    let params = unsafe { natives::read_u64(task + 0x588) as usize };
    if !natives::plausible_ptr(params) {
        return None;
    }
    let dict_hash = unsafe { natives::read_u32(params + 0x70) };
    let clip_hash = unsafe { natives::read_u32(params + 0x74) };
    if dict_hash == 0 || clip_hash == 0 {
        return None;
    }
    // `[task + 0x118] == 0` means `by_table == 1` (`[C]` `0x4a4f112: xor al, 1`).
    let by_table = unsafe { natives::read_u8(task + 0x118) } == 0;
    let flags = unsafe { natives::read_u64(task + 0x500) };

    type GetF32 = unsafe extern "system" fn(usize) -> f32;
    let get_phase: GetF32 = unsafe { std::mem::transmute(base + FN_SCRIPTED_GET_PHASE) };
    let get_rate: GetF32 = unsafe { std::mem::transmute(base + FN_SCRIPTED_GET_RATE) };
    let raw_phase = unsafe { get_phase(task) };
    let raw_rate = unsafe { get_rate(task) };
    let phase = if raw_phase.is_finite() {
        raw_phase.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let rate = if raw_rate.is_finite() && (0.0..=8.0).contains(&raw_rate) {
        raw_rate
    } else {
        1.0
    };
    Some(CapturedClip {
        dict_hash,
        clip_hash,
        phase,
        rate,
        flags,
        by_table,
    })
}

unsafe fn read_ped_motion_mbr(base: usize, ent: usize) -> f32 {
    if !locomotion_available()
        || !natives::plausible_ptr(ent)
        || unsafe { natives::read_u8(ent + 0x30) } != 3
    {
        return 0.0;
    }
    let col_id = unsafe { natives::read_u32(ent + 0x9C) };
    type GetMotion = unsafe extern "system" fn(u32) -> usize;
    let f: GetMotion = unsafe { std::mem::transmute(base + FN_COL2C_MOTION_DATA) };
    let md = unsafe { f(col_id) };
    if !natives::plausible_ptr(md) {
        return 0.0;
    }
    // `[C]` `0x9072e0`: clamped desired MBR XY at `[md + 0x14b0 + 0x20] = [md + 0x14d0]`.
    let mx = f32::from_bits(unsafe { natives::read_u32(md + 0x14D0) });
    let my = f32::from_bits(unsafe { natives::read_u32(md + 0x14D4) });
    if mx.is_finite() && my.is_finite() {
        mx.hypot(my).clamp(0.0, 3.0)
    } else {
        0.0
    }
}

/// Captures a live ped's active scripted animation(s), locomotion MBR, and 16-joint pose
/// fingerprint during `snapshot::gather_snapshot`. No-op when `XIAOHU_EDITOR_POSE_BY_CLIP` is off
/// or when `ent` is a playback double currently driven by `ClipPlayer`.
///
/// # Safety
/// Script thread inside `GcMutatorGuard`, retail 1.0.2.1 mapped at `base`.
#[allow(clippy::too_many_arguments)]
pub unsafe fn capture_ped(
    base: usize,
    now_ns: u64,
    stable_id: u64,
    model_hash: u64,
    outfit: u32,
    is_player: bool,
    ent: usize,
    transform: &SceneTransform,
    bones: &[BoneQts],
) {
    if !enabled() || is_driven_entity(ent) {
        return;
    }
    let (primary, secondary) = if scripted_available() {
        let p_task = unsafe { find_primary_scripted_task(base, ent) };
        let s_task = unsafe { find_secondary_scripted_task(base, ent) };
        if p_task != 0 || s_task != 0 {
            let _lock = unsafe { anims::LiveTitle::new(base) };
            (
                unsafe { read_scripted_task(base, p_task) },
                unsafe { read_scripted_task(base, s_task) },
            )
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };
    let mbr = unsafe { read_ped_motion_mbr(base, ent) };
    if primary.is_some() || secondary.is_some() {
        if LOG_CAPTURED.fetch_add(1, Ordering::Relaxed) == 0 {
            let c = primary.or(secondary).unwrap();
            tracing::info!(
                stable_id = format_args!("{stable_id:#x}"),
                model_hash = format_args!("{model_hash:#018x}"),
                outfit = format_args!("{outfit:#010x}"),
                dict = format_args!("{:#010x}", c.dict_hash),
                clip = format_args!("{:#010x}", c.clip_hash),
                phase = c.phase,
                rate = c.rate,
                flags = c.flags,
                has_secondary = secondary.is_some(),
                "scene-clip-play: captured live scripted clip"
            );
        }
    }
    let (bone_count, pose_sig) = extract_pose_sig(bones, 0);
    let sample = CapturedSample {
        timestamp_ns: now_ns,
        pos: transform.pos,
        primary,
        secondary,
        mbr,
        bone_count,
        pose_sig,
    };
    let mut book = CAPTURE_BOOK.lock().unwrap_or_else(|e| e.into_inner());
    book.record(stable_id, model_hash, outfit, is_player, sample);
}

// ---------------------------------------------------------------------------
// Playback state machine (behind a trait so unit tests run without the game)
// ---------------------------------------------------------------------------

/// Scrubbing / locomotion operations against the title, mocked in unit tests.
pub trait ClipPlaybackTitle {
    fn dict_exists(&mut self, dict: u32) -> bool;
    fn hold(&mut self, dict: u32) -> Option<anims::DictHold>;
    fn release(&mut self, hold: anims::DictHold);
    fn loaded(&mut self, hold: &anims::DictHold) -> bool;
    fn clip_exists(&mut self, dict: u32, clip: u32) -> bool;
    fn start(&mut self, ped: natives::EntityHandle, block: &anims::ClipBlock);
    fn stop(&mut self, ped: natives::EntityHandle, dict: u32, clip: u32, blend_out_s: f32);
    /// Returns live normalized phase `[0, 1]` if the task for `(dict, clip)` is alive in `secondary`.
    fn live_phase(&mut self, entity_ptr: usize, secondary: bool, dict: u32, clip: u32) -> Option<f32>;
    /// Sets rate (0 = freeze) and optionally scrubs phase `[0, 1]` on the active task.
    fn scrub(
        &mut self,
        entity_ptr: usize,
        secondary: bool,
        dict: u32,
        clip: u32,
        rate: f32,
        set_phase: Option<f32>,
    ) -> bool;
    fn set_mbr_clamp(&mut self, ped: natives::EntityHandle, mbr: f32, unfreeze: bool);
    fn release_mbr_clamp(&mut self, ped: natives::EntityHandle, was_unfrozen: bool);
}

/// Live retail 1.0.2.1 implementation of [`ClipPlaybackTitle`].
pub struct LiveClipTitle {
    base: usize,
    inner: anims::LiveTitle,
}

impl LiveClipTitle {
    /// # Safety
    /// Script thread inside `GcMutatorGuard`, retail 1.0.2.1 mapped at `base`, `anims::is_available()`.
    pub unsafe fn new(base: usize) -> Self {
        Self {
            base,
            inner: unsafe { anims::LiveTitle::new(base) },
        }
    }

    unsafe fn matching_task(
        &self,
        entity_ptr: usize,
        secondary: bool,
        dict: u32,
        clip: u32,
    ) -> Option<usize> {
        if !scripted_available() || !natives::plausible_ptr(entity_ptr) {
            return None;
        }
        let task = if secondary {
            unsafe { find_secondary_scripted_task(self.base, entity_ptr) }
        } else {
            unsafe { find_primary_scripted_task(self.base, entity_ptr) }
        };
        if task == 0 {
            return None;
        }
        let params = unsafe { natives::read_u64(task + 0x588) as usize };
        if !natives::plausible_ptr(params) {
            return None;
        }
        if unsafe { natives::read_u32(params + 0x70) } != dict
            || unsafe { natives::read_u32(params + 0x74) } != clip
        {
            return None;
        }
        Some(task)
    }
}

impl ClipPlaybackTitle for LiveClipTitle {
    fn dict_exists(&mut self, dict: u32) -> bool {
        <anims::LiveTitle as anims::Title>::dict_exists(&mut self.inner, dict)
    }
    fn hold(&mut self, dict: u32) -> Option<anims::DictHold> {
        <anims::LiveTitle as anims::Title>::hold(&mut self.inner, dict)
    }
    fn release(&mut self, hold: anims::DictHold) {
        <anims::LiveTitle as anims::Title>::release(&mut self.inner, hold);
    }
    fn loaded(&mut self, hold: &anims::DictHold) -> bool {
        <anims::LiveTitle as anims::Title>::loaded(&mut self.inner, hold)
    }
    fn clip_exists(&mut self, dict: u32, clip: u32) -> bool {
        <anims::LiveTitle as anims::Title>::clip_length(&mut self.inner, dict, clip).is_some()
    }
    fn start(&mut self, ped: natives::EntityHandle, block: &anims::ClipBlock) {
        <anims::LiveTitle as anims::Title>::start(&mut self.inner, ped, block);
    }
    fn stop(&mut self, ped: natives::EntityHandle, dict: u32, clip: u32, blend_out_s: f32) {
        <anims::LiveTitle as anims::Title>::stop(&mut self.inner, ped, dict, clip, blend_out_s);
    }
    fn live_phase(&mut self, entity_ptr: usize, secondary: bool, dict: u32, clip: u32) -> Option<f32> {
        let task = unsafe { self.matching_task(entity_ptr, secondary, dict, clip)? };
        type GetF32 = unsafe extern "system" fn(usize) -> f32;
        let get_phase: GetF32 = unsafe { std::mem::transmute(self.base + FN_SCRIPTED_GET_PHASE) };
        let p = unsafe { get_phase(task) };
        p.is_finite().then(|| p.clamp(0.0, 1.0))
    }
    fn scrub(
        &mut self,
        entity_ptr: usize,
        secondary: bool,
        dict: u32,
        clip: u32,
        rate: f32,
        set_phase: Option<f32>,
    ) -> bool {
        let Some(task) = (unsafe { self.matching_task(entity_ptr, secondary, dict, clip) }) else {
            return false;
        };
        type SetF32 = unsafe extern "system" fn(usize, f32);
        let set_rate: SetF32 = unsafe { std::mem::transmute(self.base + FN_SCRIPTED_SET_RATE) };
        let set_phase_fn: SetF32 = unsafe { std::mem::transmute(self.base + FN_SCRIPTED_SET_PHASE) };
        // Order matters (`[C]` `0x13eff20` -> `0x13f0034`): set rate first so `0.0` freeze
        // snapshots before `SetPhase` writes our exact target phase into `[task + 0x75c]`
        // and MoVE param `0x01c9258e`.
        let rate = if rate.is_finite() { rate.clamp(0.0, 4.0) } else { 0.0 };
        unsafe { set_rate(task, rate) };
        if let Some(p) = set_phase
            && p.is_finite()
        {
            unsafe { set_phase_fn(task, p.clamp(0.0, 0.9999)) };
        }
        true
    }
    fn set_mbr_clamp(&mut self, ped: natives::EntityHandle, mbr: f32, unfreeze: bool) {
        if !locomotion_available() || natives::is_null_handle(ped) {
            return;
        }
        let bits = u64::from(mbr.clamp(0.0, 3.0).to_bits());
        unsafe {
            natives::call_native(
                self.base,
                NATIVE_SET_PED_MIN_MOVE_BLEND_RATIO,
                &[ped[0], ped[1], bits],
                0,
            );
            natives::call_native(
                self.base,
                NATIVE_SET_PED_MAX_MOVE_BLEND_RATIO,
                &[ped[0], ped[1], bits],
                0,
            );
            if unfreeze {
                natives::call_native(
                    self.base,
                    natives::NATIVE_FREEZE_ENTITY_POSITION,
                    &[ped[0], ped[1], 0],
                    0,
                );
            }
        }
    }
    fn release_mbr_clamp(&mut self, ped: natives::EntityHandle, was_unfrozen: bool) {
        if !locomotion_available() || natives::is_null_handle(ped) {
            return;
        }
        let zero = u64::from(0.0f32.to_bits());
        let three = u64::from(3.0f32.to_bits());
        unsafe {
            // `RESET_*` clears enable bytes without restoring bounds (`[C]` `0x4bee4d0`/`0x4bee6f0`),
            // so write `[0.0, 3.0]` first.
            natives::call_native(
                self.base,
                NATIVE_SET_PED_MIN_MOVE_BLEND_RATIO,
                &[ped[0], ped[1], zero],
                0,
            );
            natives::call_native(
                self.base,
                NATIVE_SET_PED_MAX_MOVE_BLEND_RATIO,
                &[ped[0], ped[1], three],
                0,
            );
            natives::call_native(
                self.base,
                NATIVE_RESET_PED_MIN_MOVE_BLEND_RATIO,
                &[ped[0], ped[1]],
                0,
            );
            natives::call_native(
                self.base,
                NATIVE_RESET_PED_MAX_MOVE_BLEND_RATIO,
                &[ped[0], ped[1]],
                0,
            );
            if was_unfrozen {
                natives::call_native(
                    self.base,
                    natives::NATIVE_FREEZE_ENTITY_POSITION,
                    &[ped[0], ped[1], 1],
                    0,
                );
            }
        }
    }
}

/// Builds a `TASK_SCRIPTED_ANIMATION` block for playback at an exact recorded phase.
pub fn playback_clip_block(cap: CapturedClip, secondary: bool) -> anims::ClipBlock {
    // Keep bit 0 (LOOP) if recorded looping; otherwise set bit 1 (HOLD_LAST_FRAME) so the
    // task never exits while paused or scrubbed near phase 1.0.
    let flags = if (cap.flags & 1) != 0 { 1 } else { 2 };
    anims::ClipBlock {
        head: [0; 2],
        dict: cap.dict_hash,
        clip: cap.clip_hash,
        start_phase: cap.phase.clamp(0.0, 0.9999),
        rate: cap.rate.clamp(0.05, 4.0),
        weight: 1.0,
        filter: 0,
        blend_in_s: 0.0,
        blend_out_s: 0.0,
        duration_ms: -1,
        phase_control: [0; 2],
        ik_flags: 0,
        flags,
        slot_flags: u64::from(secondary),
        more_flags: 0,
        mover_blend_s: -1.0,
        unused_54: 0,
        origin: [0.0; 4],
        turn: [0.0; 4],
        face_clip: 0,
        face_data: [0; 3],
        by_table: u32::from(cap.by_table),
        tail: 0,
    }
}

/// Horizontal speed (m/s) -> title `CPedMotionData` MoveBlendRatio (`[C]` `0x9c7a60` buckets).
pub fn speed_to_mbr(mps: f32) -> f32 {
    if !mps.is_finite() || mps < 0.25 {
        return 0.0;
    }
    if mps < 1.8 {
        0.15 + (mps - 0.25) / (1.8 - 0.25) * 0.85
    } else if mps < 3.2 {
        1.0 + (mps - 1.8) / (3.2 - 1.8) * 0.65
    } else if mps < 4.8 {
        1.65 + (mps - 3.2) / (4.8 - 3.2) * 0.55
    } else {
        (2.2 + (mps - 4.8) / 2.2 * 0.8).clamp(2.2, 3.0)
    }
}

#[derive(Clone, Debug, Default)]
struct SlotDrive {
    hold: Option<(u32, anims::DictHold)>,
    on_title: Option<(u32, u32)>,
    load_ticks: u32,
    start_ticks: u32,
}

impl SlotDrive {
    fn release_all(
        &mut self,
        title: &mut impl ClipPlaybackTitle,
        handle: Option<natives::EntityHandle>,
    ) {
        if let (Some(h), Some((dict, clip))) = (handle, self.on_title.take()) {
            title.stop(h, dict, clip, 0.0);
        }
        if let Some((_, hold)) = self.hold.take() {
            title.release(hold);
        }
        self.load_ticks = 0;
        self.start_ticks = 0;
    }

    /// Drives one task slot (`primary` or `secondary`) to play `cap` at `cap.phase`.
    /// Returns `true` when the clip is live or loading for this slot.
    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        title: &mut impl ClipPlaybackTitle,
        puppet_id: u64,
        handle: natives::EntityHandle,
        entity_ptr: usize,
        secondary: bool,
        cap: CapturedClip,
        desired_rate: f32,
        force_snap: bool,
    ) -> bool {
        const MAX_LOAD_TICKS: u32 = 300;
        const MAX_START_TICKS: u32 = 90;
        const DRIFT_SNAP_THRESHOLD: f32 = 0.025;

        // Release old dictionary if switching to a different one.
        if self.hold.is_some_and(|(d, _)| d != cap.dict_hash)
            && let Some((_, old)) = self.hold.take()
        {
            title.release(old);
            self.load_ticks = 0;
        }
        if self.hold.is_none() {
            if !title.dict_exists(cap.dict_hash) {
                return false;
            }
            let Some(h) = title.hold(cap.dict_hash) else {
                return false;
            };
            self.hold = Some((cap.dict_hash, h));
            self.load_ticks = 0;
        }
        let (_, hold) = self.hold.unwrap();
        if !title.loaded(&hold) {
            self.load_ticks += 1;
            if self.load_ticks > MAX_LOAD_TICKS {
                self.release_all(title, Some(handle));
                return false;
            }
            return true;
        }

        // Start (or restart if the title dropped the task or clip changed).
        let need_start = if self.on_title == Some((cap.dict_hash, cap.clip_hash)) {
            if let Some(live_phase) = title.live_phase(entity_ptr, secondary, cap.dict_hash, cap.clip_hash) {
                self.start_ticks = 0;
                let drift = phase_wrap_diff(live_phase, cap.phase).abs();
                let snap = if force_snap || desired_rate == 0.0 || drift > DRIFT_SNAP_THRESHOLD {
                    Some(cap.phase)
                } else {
                    None
                };
                if title.scrub(entity_ptr, secondary, cap.dict_hash, cap.clip_hash, desired_rate, snap)
                    && snap.is_some()
                    && LOG_SCRUBBED.fetch_add(1, Ordering::Relaxed) == 0
                {
                    tracing::info!(
                        puppet_id,
                        secondary,
                        dict = format_args!("{:#010x}", cap.dict_hash),
                        clip = format_args!("{:#010x}", cap.clip_hash),
                        target_phase = cap.phase,
                        live_phase,
                        rate = desired_rate,
                        "scene-clip-play: scrubbing recorded clip phase on double"
                    );
                }
                false
            } else {
                self.start_ticks += 1;
                self.start_ticks > MAX_START_TICKS
            }
        } else {
            true
        };

        if need_start {
            if !title.clip_exists(cap.dict_hash, cap.clip_hash) {
                self.release_all(title, Some(handle));
                return false;
            }
            let block = playback_clip_block(cap, secondary);
            title.start(handle, &block);
            self.on_title = Some((cap.dict_hash, cap.clip_hash));
            self.start_ticks = 0;
            if LOG_STARTED.fetch_add(1, Ordering::Relaxed) == 0 {
                tracing::info!(
                    puppet_id,
                    secondary,
                    dict = format_args!("{:#010x}", cap.dict_hash),
                    clip = format_args!("{:#010x}", cap.clip_hash),
                    start_phase = cap.phase,
                    rate = cap.rate,
                    flags = block.flags,
                    "scene-clip-play: started recorded clip on double"
                );
            }
        }
        true
    }
}

#[derive(Clone, Debug, Default)]
struct LocoDrive {
    last_serial: u64,
    last_ts_ns: u64,
    last_pos: Option<[f32; 3]>,
    smoothed_mps: f32,
    stale_ticks: u8,
    applied_mbr: Option<f32>,
    unfrozen: bool,
}

impl LocoDrive {
    fn observe_speed_mbr(&mut self, sample_serial: u64, now_ns: u64, pos: [f32; 3]) -> f32 {
        const CUT_M: f32 = 3.0;
        const MIN_DT: f32 = 0.004;
        const MAX_DT: f32 = 0.5;
        const MAX_FOOT_MPS: f32 = 12.0;
        const PAUSE_TICKS: u8 = 4;

        let Some(prev) = self.last_pos else {
            self.last_pos = Some(pos);
            self.last_serial = sample_serial;
            self.last_ts_ns = now_ns;
            self.smoothed_mps = 0.0;
            self.stale_ticks = 0;
            return 0.0;
        };
        if sample_serial == self.last_serial {
            self.stale_ticks = self.stale_ticks.saturating_add(1);
            if self.stale_ticks >= PAUSE_TICKS {
                self.smoothed_mps = 0.0;
            }
            return speed_to_mbr(self.smoothed_mps);
        }
        self.stale_ticks = 0;
        let dx = pos[0] - prev[0];
        let dy = pos[1] - prev[1];
        let dz = pos[2] - prev[2];
        let dist3 = (dx * dx + dy * dy + dz * dz).sqrt();
        let horiz = dx.hypot(dy);
        let dt = now_ns.saturating_sub(self.last_ts_ns) as f32 * 1e-9;
        self.last_pos = Some(pos);
        self.last_serial = sample_serial;
        self.last_ts_ns = now_ns;
        if !dist3.is_finite() || dist3 > CUT_M || !(MIN_DT..=MAX_DT).contains(&dt) {
            self.smoothed_mps = 0.0;
            return 0.0;
        }
        let mps = horiz / dt;
        if !mps.is_finite() || mps > MAX_FOOT_MPS {
            self.smoothed_mps = 0.0;
            return 0.0;
        }
        self.smoothed_mps = if self.smoothed_mps == 0.0 {
            mps
        } else {
            self.smoothed_mps * 0.65 + mps * 0.35
        };
        speed_to_mbr(self.smoothed_mps)
    }

    fn apply(
        &mut self,
        title: &mut impl ClipPlaybackTitle,
        puppet_id: u64,
        handle: natives::EntityHandle,
        target_mbr: f32,
        allow_unfreeze: bool,
    ) {
        const HYSTERESIS: f32 = 0.08;
        let target = target_mbr.clamp(0.0, 3.0);
        let want_unfreeze = allow_unfreeze && target > 0.1;
        let changed = self
            .applied_mbr
            .is_none_or(|prev| (prev - target).abs() >= HYSTERESIS || (target == 0.0 && prev > 0.0));
        if changed || want_unfreeze != self.unfrozen {
            if target == 0.0 && self.unfrozen {
                title.release_mbr_clamp(handle, true);
                self.unfrozen = false;
                self.applied_mbr = Some(0.0);
                title.set_mbr_clamp(handle, 0.0, false);
            } else {
                title.set_mbr_clamp(handle, target, want_unfreeze);
                self.applied_mbr = Some(target);
                self.unfrozen = want_unfreeze;
            }
            if target > 0.1 && LOG_LOCO.fetch_add(1, Ordering::Relaxed) == 0 {
                tracing::info!(
                    puppet_id,
                    mbr = target,
                    unfrozen = self.unfrozen,
                    "scene-clip-play: title locomotion drives non-scripted double"
                );
            }
        }
    }

    fn release(&mut self, title: &mut impl ClipPlaybackTitle, handle: Option<natives::EntityHandle>) {
        if self.applied_mbr.is_some() || self.unfrozen {
            if let Some(h) = handle {
                title.release_mbr_clamp(h, self.unfrozen);
            }
            self.applied_mbr = None;
            self.unfrozen = false;
        }
        self.last_pos = None;
        self.smoothed_mps = 0.0;
        self.stale_ticks = 0;
    }
}

#[derive(Clone, Debug)]
struct PuppetDrive {
    lease_id: u64,
    puppet_id: u64,
    handle: natives::EntityHandle,
    entity_ptr: usize,
    owns_pose: bool,
    matched_track: Option<u64>,
    last_sample_idx: Option<usize>,
    primary: SlotDrive,
    secondary: SlotDrive,
    loco: LocoDrive,
    last_serial: u64,
    last_ts_ns: u64,
    stale_ticks: u32,
    last_root: Option<SceneTransform>,
}

/// Information passed per ready ped from `puppets.rs` step 6.
#[derive(Clone, Copy, Debug)]
pub struct StepInput<'a> {
    pub lease_id: u64,
    pub puppet_id: u64,
    pub handle: natives::EntityHandle,
    pub entity_ptr: usize,
    pub model_hash: u64,
    pub outfit: u32,
    pub is_player: bool,
    pub sample_serial: u64,
    pub now_ns: u64,
    pub scene_step: u16,
    pub pose_flags: u32,
    pub transform: &'a SceneTransform,
    pub bones: &'a [BoneQts],
}

/// Per-lease manager for `XIAOHU_EDITOR_POSE_BY_CLIP` playback, held on `SceneLeaseManager`.
#[derive(Debug, Default)]
pub struct ClipPlayer {
    puppets: Vec<PuppetDrive>,
}

impl ClipPlayer {
    pub fn is_empty(&self) -> bool {
        self.puppets.is_empty()
    }

    /// `true` while `clip_play` owns this puppet's skeleton so `pose::WATCH_OVERRIDE` skips it.
    pub fn owns_pose(&self, puppet_id: u64) -> bool {
        self.puppets.iter().any(|p| p.puppet_id == puppet_id && p.owns_pose)
    }

    /// Epsilon-tolerant transform equality for stationary animated doubles (ETRK v4 slerp
    /// introduces ~1e-6 float noise even on a motionless Director actor).
    pub fn root_is_unchanged(&mut self, puppet_id: u64, to: &SceneTransform) -> bool {
        let Some(p) = self.puppets.iter_mut().find(|p| p.puppet_id == puppet_id && p.owns_pose)
        else {
            return false;
        };
        if let Some(prev) = p.last_root.as_ref()
            && transforms_nearly_equal(prev, to)
        {
            return true;
        }
        p.last_root = Some(*to);
        false
    }

    /// Called when a ped is seated in a vehicle: stops any active clip/locomotion clamp and,
    /// in full clip mode, still keeps `owns_pose = true` so the title poses the seated ped.
    pub fn note_seated(
        &mut self,
        title: &mut impl ClipPlaybackTitle,
        mode: ClipPlayMode,
        lease_id: u64,
        puppet_id: u64,
        handle: natives::EntityHandle,
    ) {
        if let Some(p) = self
            .puppets
            .iter_mut()
            .find(|p| p.lease_id == lease_id && p.puppet_id == puppet_id)
        {
            p.primary.release_all(title, Some(handle));
            p.secondary.release_all(title, Some(handle));
            p.loco.release(title, Some(handle));
            p.last_root = None;
            p.owns_pose = mode.drives_non_scripted();
        } else if mode.drives_non_scripted() {
            self.puppets.push(PuppetDrive {
                lease_id,
                puppet_id,
                handle,
                entity_ptr: 0,
                owns_pose: true,
                matched_track: None,
                last_sample_idx: None,
                primary: SlotDrive::default(),
                secondary: SlotDrive::default(),
                loco: LocoDrive::default(),
                last_serial: 0,
                last_ts_ns: 0,
                stale_ticks: 0,
                last_root: None,
            });
        }
    }

    /// Releases dictionaries and locomotion clamps for puppets whose lease or entity is gone.
    pub fn prune_gone(
        &mut self,
        title: &mut impl ClipPlaybackTitle,
        at: impl Fn(u64, u64) -> anims::Presence,
    ) {
        self.puppets.retain_mut(|p| match at(p.lease_id, p.puppet_id) {
            anims::Presence::Gone => {
                p.primary.release_all(title, None);
                p.secondary.release_all(title, None);
                p.loco.release(title, None);
                false
            }
            anims::Presence::Coming | anims::Presence::Ready(_) | anims::Presence::InVehicle => {
                true
            }
        });
    }

    /// Pure core tick for one ready ped double (unit-testable with a mock [`ClipPlaybackTitle`]).
    pub fn step_with(
        &mut self,
        title: &mut impl ClipPlaybackTitle,
        book: &ClipCaptureBook,
        mode: ClipPlayMode,
        input: &StepInput<'_>,
    ) -> bool {
        if !mode.is_on() {
            return false;
        }
        let claimed: Vec<u64> = self
            .puppets
            .iter()
            .filter(|p| p.lease_id == input.lease_id && p.puppet_id != input.puppet_id)
            .filter_map(|p| p.matched_track)
            .collect();

        let idx = if let Some(i) = self
            .puppets
            .iter()
            .position(|p| p.lease_id == input.lease_id && p.puppet_id == input.puppet_id)
        {
            i
        } else {
            self.puppets.push(PuppetDrive {
                lease_id: input.lease_id,
                puppet_id: input.puppet_id,
                handle: input.handle,
                entity_ptr: input.entity_ptr,
                owns_pose: false,
                matched_track: None,
                last_sample_idx: None,
                primary: SlotDrive::default(),
                secondary: SlotDrive::default(),
                loco: LocoDrive::default(),
                last_serial: 0,
                last_ts_ns: 0,
                stale_ticks: 0,
                last_root: None,
            });
            self.puppets.len() - 1
        };

        let p = &mut self.puppets[idx];
        p.handle = input.handle;
        p.entity_ptr = input.entity_ptr;

        let (bone_count, sig) = extract_pose_sig(input.bones, input.pose_flags);
        if p.matched_track.is_none()
            && let Some((tid, sidx)) = book.match_track(
                input.model_hash,
                input.outfit,
                input.is_player,
                input.transform.pos,
                bone_count,
                &sig,
                &claimed,
            )
        {
            p.matched_track = Some(tid);
            p.last_sample_idx = Some(sidx);
            if LOG_MATCHED.fetch_add(1, Ordering::Relaxed) == 0 {
                tracing::info!(
                    puppet_id = input.puppet_id,
                    track_id = tid,
                    sample_idx = sidx,
                    model_hash = format_args!("{:#018x}", input.model_hash),
                    outfit = format_args!("{:#010x}", input.outfit),
                    "scene-clip-play: matched double to recorded clip track"
                );
            }
        }

        // Determine playback speed and whether this tick is paused, cut, or single-stepped
        // (export `settle=2` repeats `sample_serial` between frames, then advances once).
        let is_cut = input.scene_step == SCENE_STEP_CUT || p.last_serial == 0;
        let serial_changed = input.sample_serial != p.last_serial;
        let was_stale = p.stale_ticks >= 1;
        let dt_real_s = if p.last_ts_ns != 0 {
            (input.now_ns.saturating_sub(p.last_ts_ns) as f32 * 1e-9).clamp(0.004, 0.25)
        } else {
            1.0 / 60.0
        };
        if serial_changed {
            p.stale_ticks = 0;
            p.last_serial = input.sample_serial;
            p.last_ts_ns = input.now_ns;
        } else {
            p.stale_ticks = p.stale_ticks.saturating_add(1);
        }

        let dt_scene_s = match input.scene_step {
            SCENE_STEP_CUT => 0.0,
            1 => 0.0, // explicit 0 ms (paused)
            0 => {
                // Legacy caller without scene step encoding: advance while serial moves.
                if serial_changed { dt_real_s } else { 0.0 }
            }
            n => f32::from(n - 1) * SCENE_STEP_UNIT_S,
        };
        let paused_or_settling = !serial_changed || dt_scene_s == 0.0;
        let single_step_export = serial_changed && was_stale;

        let matched_sample = p.matched_track.and_then(|tid| {
            let hint = if is_cut { None } else { p.last_sample_idx };
            let (sidx, sample) =
                book.lookup_sample(tid, input.transform.pos, bone_count, &sig, hint)?;
            p.last_sample_idx = Some(sidx);
            Some(sample)
        });

        let mut scripted_active = false;
        if let Some(sample) = matched_sample {
            let calc_rate = |cap: CapturedClip| -> f32 {
                if paused_or_settling || single_step_export {
                    0.0
                } else {
                    ((dt_scene_s / dt_real_s) * cap.rate).clamp(0.0, 4.0)
                }
            };
            let force_snap = is_cut || paused_or_settling || single_step_export;
            if let Some(cap) = sample.primary {
                let r = calc_rate(cap);
                if p.primary.step(
                    title,
                    input.puppet_id,
                    input.handle,
                    input.entity_ptr,
                    false,
                    cap,
                    r,
                    force_snap,
                ) {
                    scripted_active = true;
                }
            } else if p.primary.on_title.is_some() || p.primary.hold.is_some() {
                p.primary.release_all(title, Some(input.handle));
            }
            if let Some(cap) = sample.secondary {
                let r = calc_rate(cap);
                if p.secondary.step(
                    title,
                    input.puppet_id,
                    input.handle,
                    input.entity_ptr,
                    true,
                    cap,
                    r,
                    force_snap,
                ) {
                    scripted_active = true;
                }
            } else if p.secondary.on_title.is_some() || p.secondary.hold.is_some() {
                p.secondary.release_all(title, Some(input.handle));
            }
        }

        if scripted_active {
            // Release any locomotion clamp while a scripted clip owns the ped.
            p.loco.release(title, Some(input.handle));
            p.owns_pose = true;
            return true;
        }

        // Tier 2: locomotion fallback for non-scripted peds (walking, running, sprinting,
        // standing, and old `.vclip` recordings from disk without a session sidecar).
        if mode.drives_non_scripted() {
            let speed_mbr = p
                .loco
                .observe_speed_mbr(input.sample_serial, input.now_ns, input.transform.pos);
            let target_mbr = if paused_or_settling {
                0.0
            } else if let Some(s) = matched_sample
                && s.mbr > 0.05
            {
                s.mbr
            } else {
                speed_mbr
            };
            p.loco.apply(
                title,
                input.puppet_id,
                input.handle,
                target_mbr,
                mode.unfreeze_locomotion(),
            );
            p.owns_pose = true;
            return true;
        }

        p.loco.release(title, Some(input.handle));
        p.owns_pose = false;
        false
    }

    fn sync_driven_entities(&self) {
        replace_driven_entities(
            self.puppets
                .iter()
                .filter(|p| p.owns_pose)
                .map(|p| p.entity_ptr),
        );
    }

    /// Live script-thread entry for `puppets.rs` step 3b (releases gone puppets).
    ///
    /// # Safety
    /// Script thread inside `GcMutatorGuard`, retail 1.0.2.1 mapped at `base`.
    pub unsafe fn prune_gone_live(
        &mut self,
        base: usize,
        at: impl Fn(u64, u64) -> anims::Presence,
    ) {
        if self.puppets.is_empty() || !anims::is_available() {
            return;
        }
        let mut title = unsafe { LiveClipTitle::new(base) };
        self.prune_gone(&mut title, at);
        self.sync_driven_entities();
    }

    /// Live script-thread entry when a ped is seated in a vehicle.
    ///
    /// # Safety
    /// Script thread inside `GcMutatorGuard`, retail 1.0.2.1 mapped at `base`.
    pub unsafe fn note_seated_live(
        &mut self,
        base: usize,
        lease_id: u64,
        puppet_id: u64,
        handle: natives::EntityHandle,
    ) {
        let m = mode();
        if !m.is_on() || !anims::is_available() {
            return;
        }
        let mut title = unsafe { LiveClipTitle::new(base) };
        self.note_seated(&mut title, m, lease_id, puppet_id, handle);
        self.sync_driven_entities();
    }

    /// Live script-thread entry for one ready ped in `puppets.rs` step 6.
    ///
    /// # Safety
    /// Script thread inside `GcMutatorGuard`, retail 1.0.2.1 mapped at `base`.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn step_ped_live(
        &mut self,
        base: usize,
        lease_id: u64,
        puppet_id: u64,
        handle: natives::EntityHandle,
        entity_ptr: usize,
        model_hash: u64,
        outfit: u32,
        is_player: bool,
        sample_serial: u64,
        scene_step: u16,
        pose_flags: u32,
        transform: &SceneTransform,
        bones: &[BoneQts],
    ) -> bool {
        let m = mode();
        if !m.is_on() || !anims::is_available() {
            return false;
        }
        let input = StepInput {
            lease_id,
            puppet_id,
            handle,
            entity_ptr,
            model_hash,
            outfit,
            is_player,
            sample_serial,
            now_ns: timestamp_ns(),
            scene_step,
            pose_flags,
            transform,
            bones,
        };
        let mut title = unsafe { LiveClipTitle::new(base) };
        let owns = {
            let book = CAPTURE_BOOK.lock().unwrap_or_else(|e| e.into_inner());
            self.step_with(&mut title, &book, m, &input)
        };
        self.sync_driven_entities();
        owns
    }
}

fn transforms_nearly_equal(a: &SceneTransform, b: &SceneTransform) -> bool {
    const POS_EPS: f32 = 1e-3;
    const AXES_EPS: f32 = 1e-3;
    (0..3).all(|k| (a.pos[k] - b.pos[k]).abs() <= POS_EPS)
        && (0..3).all(|r| (0..3).all(|c| (a.axes[r][c] - b.axes[r][c]).abs() <= AXES_EPS))
}

// ---------------------------------------------------------------------------
// Unit tests (run standalone with `rustc --edition 2024 --test`)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn tf_at(x: f32, y: f32, z: f32) -> SceneTransform {
        SceneTransform {
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            pos: [x, y, z],
        }
    }

    fn make_bones(count: usize, phase: f32) -> Vec<BoneQts> {
        (0..count)
            .map(|i| BoneQts {
                quat: [0.0, 0.0, 0.0, 1.0],
                trans: [
                    (phase * std::f32::consts::TAU + i as f32 * 0.05).sin(),
                    (phase * std::f32::consts::TAU + i as f32 * 0.03).cos(),
                    1.0 + 0.1 * phase,
                ],
                pad0: 0.0,
                scale: [1.0, 1.0, 1.0],
                pad1: 0.0,
            })
            .collect()
    }

    #[derive(Default)]
    struct FakeTitle {
        known_dicts: Vec<u32>,
        known_clips: Vec<(u32, u32)>,
        load_after: u32,
        polls: u32,
        held: i32,
        live_primary: Option<(u32, u32, f32, f32)>,
        live_secondary: Option<(u32, u32, f32, f32)>,
        scrubs: Vec<(bool, f32, Option<f32>)>,
        starts: Vec<(bool, u32, u32, f32)>,
        mbr_calls: Vec<(f32, bool)>,
        mbr_releases: usize,
    }

    impl ClipPlaybackTitle for FakeTitle {
        fn dict_exists(&mut self, dict: u32) -> bool {
            self.known_dicts.contains(&dict)
        }
        fn hold(&mut self, _dict: u32) -> Option<anims::DictHold> {
            self.held += 1;
            self.polls = 0;
            Some(anims::DictHold::default())
        }
        fn release(&mut self, _hold: anims::DictHold) {
            self.held -= 1;
        }
        fn loaded(&mut self, _hold: &anims::DictHold) -> bool {
            self.polls += 1;
            self.polls > self.load_after
        }
        fn clip_exists(&mut self, dict: u32, clip: u32) -> bool {
            self.known_clips.contains(&(dict, clip))
        }
        fn start(&mut self, _ped: natives::EntityHandle, block: &anims::ClipBlock) {
            let sec = (block.slot_flags & 1) != 0;
            self.starts.push((sec, block.dict, block.clip, block.start_phase));
            if sec {
                self.live_secondary = Some((block.dict, block.clip, block.start_phase, block.rate));
            } else {
                self.live_primary = Some((block.dict, block.clip, block.start_phase, block.rate));
            }
        }
        fn stop(&mut self, _ped: natives::EntityHandle, _dict: u32, _clip: u32, _blend: f32) {
            self.live_primary = None;
            self.live_secondary = None;
        }
        fn live_phase(&mut self, _ent: usize, sec: bool, dict: u32, clip: u32) -> Option<f32> {
            let slot = if sec { self.live_secondary } else { self.live_primary }?;
            (slot.0 == dict && slot.1 == clip).then_some(slot.2)
        }
        fn scrub(
            &mut self,
            _ent: usize,
            sec: bool,
            dict: u32,
            clip: u32,
            rate: f32,
            set_phase: Option<f32>,
        ) -> bool {
            let slot = if sec {
                &mut self.live_secondary
            } else {
                &mut self.live_primary
            };
            let Some(st) = slot.as_mut() else {
                return false;
            };
            if st.0 != dict || st.1 != clip {
                return false;
            }
            st.3 = rate;
            if let Some(p) = set_phase {
                st.2 = p;
            }
            self.scrubs.push((sec, rate, set_phase));
            true
        }
        fn set_mbr_clamp(&mut self, _ped: natives::EntityHandle, mbr: f32, unfreeze: bool) {
            self.mbr_calls.push((mbr, unfreeze));
        }
        fn release_mbr_clamp(&mut self, _ped: natives::EntityHandle, _was_unfrozen: bool) {
            self.mbr_releases += 1;
        }
    }

    #[test]
    fn mode_parsing_covers_all_options() {
        assert_eq!(ClipPlayMode::parse(""), Some(ClipPlayMode::Off));
        assert_eq!(ClipPlayMode::parse("0"), Some(ClipPlayMode::Off));
        assert_eq!(ClipPlayMode::parse("off"), Some(ClipPlayMode::Off));
        assert_eq!(ClipPlayMode::parse("1"), Some(ClipPlayMode::All));
        assert_eq!(ClipPlayMode::parse("on"), Some(ClipPlayMode::All));
        assert_eq!(ClipPlayMode::parse("ALL"), Some(ClipPlayMode::All));
        assert_eq!(
            ClipPlayMode::parse("all_unfrozen"),
            Some(ClipPlayMode::AllUnfrozen)
        );
        assert_eq!(
            ClipPlayMode::parse("scripted"),
            Some(ClipPlayMode::ScriptedOnly)
        );
        assert_eq!(ClipPlayMode::parse("invalid"), None);
    }

    #[test]
    fn four_stationary_dancing_actors_match_exact_outfit_and_seek_phase() {
        let mut book = ClipCaptureBook::default();
        let outfits = [0x1B38_7452u32, 0xA476_05D3, 0x3F4D_392B, 0xF53A_A857];
        let dict = 0x0003_FCE0u32;
        let clip = 0xB39B_C5A3u32;

        // Record 40 samples (1.33 s at 30 Hz) for 4 stationary Director actors dancing out of phase.
        for frame in 0..40u64 {
            let ts = 1_000_000_000 + frame * 33_333_333;
            for (actor_i, &outfit) in outfits.iter().enumerate() {
                let phase = ((frame as f32 / 146.0) + actor_i as f32 * 0.15) % 1.0;
                let bones = make_bones(846, phase);
                let (bc, sig) = extract_pose_sig(&bones, 0);
                book.record(
                    100 + actor_i as u64,
                    0xDEAD_0000 + actor_i as u64,
                    outfit,
                    false,
                    CapturedSample {
                        timestamp_ns: ts,
                        pos: [actor_i as f32 * 2.0, 0.0, 31.0],
                        primary: Some(CapturedClip {
                            dict_hash: dict,
                            clip_hash: clip,
                            phase,
                            rate: 1.0,
                            flags: 1,
                            by_table: true,
                        }),
                        secondary: None,
                        mbr: 0.0,
                        bone_count: bc,
                        pose_sig: sig,
                    },
                );
            }
        }

        // Replay seeks directly to frame 20 (`t = 0.65 s`) for actor 2.
        let expected_phase = ((20.0 / 146.0) + 2.0 * 0.15) % 1.0;
        let seek_bones = make_bones(846, expected_phase);
        let seek_tf = tf_at(4.0, 0.0, 31.0);
        let mut title = FakeTitle {
            known_dicts: vec![dict],
            known_clips: vec![(dict, clip)],
            load_after: 1,
            ..FakeTitle::default()
        };
        let mut player = ClipPlayer::default();

        // Tick 1: starts loading dictionary, already owns pose so WATCH_OVERRIDE never fires.
        let mut inp = StepInput {
            lease_id: 2,
            puppet_id: 8,
            handle: [1, 2],
            entity_ptr: 0x10_0000,
            model_hash: 0xDEAD_0002,
            outfit: outfits[2],
            is_player: false,
            sample_serial: 1,
            now_ns: 5_000_000_000,
            scene_step: SCENE_STEP_CUT,
            pose_flags: 2, // ACCUM_ONLY
            transform: &seek_tf,
            bones: &seek_bones,
        };
        assert!(player.step_with(&mut title, &book, ClipPlayMode::All, &inp));
        assert!(player.owns_pose(8));
        assert!(title.starts.is_empty());

        // Tick 2: dictionary loaded -> starts clip at exact seek phase!
        inp.now_ns += 16_666_667;
        assert!(player.step_with(&mut title, &book, ClipPlayMode::All, &inp));
        assert_eq!(title.starts.len(), 1);
        assert_eq!(title.starts[0].1, dict);
        assert_eq!(title.starts[0].2, clip);
        assert!((title.starts[0].3 - expected_phase).abs() < 1e-4);

        // Tick 3 (paused / export settle frame: serial unchanged): scrubs rate=0.0 + exact phase!
        inp.now_ns += 16_666_667;
        inp.scene_step = 1; // 0 ms
        assert!(player.step_with(&mut title, &book, ClipPlayMode::All, &inp));
        assert_eq!(title.live_primary.unwrap().3, 0.0);
        assert!((title.live_primary.unwrap().2 - expected_phase).abs() < 1e-4);

        // Tick 4 (export next frame after stale settle: serial advances, stays rate=0.0 + snaps!).
        let next_phase = ((21.0 / 146.0) + 2.0 * 0.15) % 1.0;
        let next_bones = make_bones(846, next_phase);
        inp.sample_serial = 2;
        inp.now_ns += 16_666_667;
        inp.scene_step = 168; // 16.7 ms
        inp.bones = &next_bones;
        assert!(player.step_with(&mut title, &book, ClipPlayMode::All, &inp));
        assert_eq!(title.live_primary.unwrap().3, 0.0);
        assert!((title.live_primary.unwrap().2 - next_phase).abs() < 1e-4);

        // Tick 5 (continuous 1x play: serial advances back-to-back -> positive rate!).
        let play_phase = ((22.0 / 146.0) + 2.0 * 0.15) % 1.0;
        let play_bones = make_bones(846, play_phase);
        inp.sample_serial = 3;
        inp.now_ns += 16_666_667;
        inp.scene_step = 168;
        inp.bones = &play_bones;
        assert!(player.step_with(&mut title, &book, ClipPlayMode::All, &inp));
        assert!(title.live_primary.unwrap().3 > 0.5);

        // Stationary actor with 1e-5 slerp noise counts as unchanged root.
        let mut noisy = seek_tf;
        noisy.pos[0] += 1e-5;
        assert!(!player.root_is_unchanged(8, &seek_tf));
        assert!(player.root_is_unchanged(8, &noisy));

        // Scene exit releases held dictionary cleanly.
        player.prune_gone(&mut title, |_, _| anims::Presence::Gone);
        assert!(player.is_empty());
        assert_eq!(title.held, 0);
    }

    #[test]
    fn non_scripted_walking_ped_falls_back_to_locomotion_and_releases_cleanly() {
        let book = ClipCaptureBook::default(); // empty: simulates old .vclip from disk
        let mut title = FakeTitle::default();
        let mut player = ClipPlayer::default();

        for step in 0..8u64 {
            let tf = tf_at(step as f32 * 0.05, 0.0, 10.0); // ~1.5 m/s walk
            let inp = StepInput {
                lease_id: 3,
                puppet_id: 11,
                handle: [3, 4],
                entity_ptr: 0x20_0000,
                model_hash: 0xABCD,
                outfit: 0,
                is_player: false,
                sample_serial: step + 1,
                now_ns: 1_000_000_000 + step * 33_333_333,
                scene_step: 334,
                pose_flags: 0,
                transform: &tf,
                bones: &[],
            };
            assert!(player.step_with(&mut title, &book, ClipPlayMode::AllUnfrozen, &inp));
        }
        assert!(player.owns_pose(11));
        assert!(
            title.mbr_calls.iter().any(|&(mbr, unfrozen)| mbr > 0.5 && mbr <= 1.05 && unfrozen),
            "expected walk MBR with unfreeze: {:?}",
            title.mbr_calls
        );

        // ScriptedOnly declines ownership when no scripted clip matched.
        let tf = tf_at(0.4, 0.0, 10.0);
        let inp = StepInput {
            lease_id: 3,
            puppet_id: 12,
            handle: [5, 6],
            entity_ptr: 0x30_0000,
            model_hash: 0xABCD,
            outfit: 0,
            is_player: false,
            sample_serial: 1,
            now_ns: 2_000_000_000,
            scene_step: 334,
            pose_flags: 0,
            transform: &tf,
            bones: &[],
        };
        assert!(!player.step_with(&mut title, &book, ClipPlayMode::ScriptedOnly, &inp));
        assert!(!player.owns_pose(12));

        // Seated ped releases locomotion clamp cleanly.
        player.note_seated(&mut title, ClipPlayMode::AllUnfrozen, 3, 11, [3, 4]);
        assert_eq!(title.mbr_releases, 1);
        assert!(player.owns_pose(11));
    }

    #[test]
    fn byte_check_tables_reject_short_or_zero_image() {
        assert!(verify_table(&[], SCRIPTED_BYTE_CHECKS).is_err());
        assert!(verify_table(&[], LOCO_BYTE_CHECKS).is_err());
        let max_rva = SCRIPTED_BYTE_CHECKS
            .iter()
            .chain(LOCO_BYTE_CHECKS.iter())
            .map(|&(_, rva, b)| rva + b.len())
            .max()
            .unwrap();
        assert!(max_rva < 0x05F4_1000);
    }

    #[test]
    fn dual_bank_pose_sig_slices_bank2_and_phase_wrap_diff_handles_loop() {
        let mut dual = make_bones(20, 0.1);
        dual.push(BoneQts::default()); // root
        dual.extend(make_bones(20, 0.7)); // bank 2
        let (bc_dual, sig_dual) = extract_pose_sig(&dual, 1);
        let (bc_acc, sig_acc) = extract_pose_sig(&make_bones(20, 0.7), 2);
        assert_eq!(bc_dual, 20);
        assert_eq!(bc_acc, 20);
        assert_eq!(sig_dual, sig_acc);

        assert!((phase_wrap_diff(0.98, 0.02) - 0.04).abs() < 1e-5);
        assert!((phase_wrap_diff(0.02, 0.98) + 0.04).abs() < 1e-5);

        replace_driven_entities([0x1000usize, 0x2000usize].into_iter());
        assert!(is_driven_entity(0x1000));
        assert!(!is_driven_entity(0x3000));
        assert!(!is_driven_entity(0));
        replace_driven_entities(std::iter::empty());
        assert!(!is_driven_entity(0x1000));
    }
}
