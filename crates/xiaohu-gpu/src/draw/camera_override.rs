//! Frame-local copies of the retail title's camera-relative view constants.
#[path = "camera_temporal.rs"]
mod temporal;
use super::{HostList, Placed, Root, Source, State};
use crate::descriptor::{View, host::HostHeap};
use crate::pipeline::host::Plan;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, Once};
use xiaohu_core::mod_api::{
    PRE_VIEW, TITLE_CAMERA, VIEW_EPOCH, ViewPose, valid_view_pose as valid,
};
use xiaohu_shader::ResourceType;

fn temporal_aa(hash: u64) -> bool {
    matches!(hash, 0xac8367cf999810a6 | 0x72b07f1606fb310f)
}
// Compute temporal-resolve passes proven from offline DXIL to reproject via
// +0x1a0..+0x1d0 (prev VP) and take an explicit out-of-viewport skip-history
// branch when `abs(prev_ndc.x) > 1.0` or `prev_u > 1.0` (so `reject_taa_history`
// cleanly selects current-frame data with zero NaN/edge-clamping):
// - CS_TemporalResolveOpaque* (81c535cf, 4031c6c0, 3c9d23fa): slot 1, entry 18
// - CS_TemporalResolve1_* (6547aeee, 0ffd3b91, 34992f2b, cdaa46da): slot 1, entry 20
// - CS_TemporalResolve2_Opaque_FrameStatistics (71883e40, ray-traced reflections): slot 1, entry 19.
//   Its reflected-point history alone; the history along the motion vectors it tests against
//   depth and normal, and our own behind it starts anew (crate::refl_calm)
// - CS_TemporalResolveAlpha* / Water* (068786c4, 1069ceb5, 780546be, 441c0b39): slot 1, entry 12
// - CS_TemporalResolve_7c243909 (8c8c2931): slot 0, entry 5
// - CS_TransmissionVolumetricsTemporal* (5c79138e, 0dec87e3 @ 1/12; c7fd991b @ 1/13; 9e27bded @ 1/10)
// Excluded by negative DXIL proof: CS_TAA2_Resolve* (df11dcd0, 22f49712: reprojects
// from the velocity texture rather than +0x1a0) and CS_ScreenProbes_TemporalResolve*
// (2fc5d11e et al.: clamps prev UV to <1.0 rather than taking an out-of-bounds skip).
fn temporal_resolve_slot(hash: u64) -> Option<(u8, usize)> {
    match hash {
        0x81c535cf85fd9fd5 | 0x4031c6c05fa7ec48 | 0x3c9d23fa83d63d43 => Some((1, 18)),
        0x6547aeeef562cc81
        | 0x0ffd3b911e35e7d0
        | 0x34992f2b65a789a5
        | 0xcdaa46da629ca631 => Some((1, 20)),
        0x71883e40620a567a => Some((1, 19)),
        0x068786c4b7e04851
        | 0x1069ceb574bc92ca
        | 0x780546beec578f2c
        | 0x441c0b3940ddfa2d
        | 0x5c79138e77a33090
        | 0x0dec87e3f4dc77a5 => Some((1, 12)),
        0x8c8c2931614f0d21 => Some((0, 5)),
        0xc7fd991b910dc7fe => Some((1, 13)),
        0x9e27bded35fe7c33 => Some((1, 10)),
        _ => None,
    }
}
// Hair strand programs whose per-object 3x4 transforms stay relative to the
// title's own camera on the title-camera route:
// - VS_HairStrandGeometry: 8e7634e5 x2 (VBuffer), ca666146 (GBuffer),
//   540170d4 (PedEntityMask), 6c733d35 (CascadeShadow; cascade CBV is ortho
//   so native() returns None and leaves cascade draws untouched), and
//   5c1bc890 (LocalShadow, e3886531: shifts strand from main CBV +0xd0 to
//   local-light CBV +0x190/+0x1d0..+0x200).
// - CS_VisHair_969c6f85 (b6df66af, edc43d3e): reads the same 176-byte hair
//   transform record and re-projects strand endpoints through +0x160..+0x190.
// - PS_SmhPedEntityMask_540170d4 (316642a2): reads +0xc0.z to turn TEXCOORD4.z
//   (from f9f378aa, title-camera-relative) into world height.
// Deferred shadow receivers (CS_ShadowRenderTiledMiscHair*,
// PS_ShadowRender*_HAIR*, CS_GenerateShadowMasks*) are NOT listed: they read
// G-buffer pixels already in edited-camera space (zero hair-buffer reads).
fn hair_strand(hash: u64) -> bool {
    matches!(
        hash,
        0x1df91ec81a678fd0
            | 0xae6c164eea5aa84b
            | 0x43cfb5b69105e332
            | 0xf9f378aa4d487320
            | 0x643101624bd14159
            | 0xe38865315b050ed9
            | 0xb6df66af105d8b2d
            | 0xedc43d3e658a4b9d
            | 0x316642a29f9cd8b4
    )
}
type Words = [u32; 120];
type Mat = [[f32; 4]; 4];

fn matrix(data: &Words, word: usize) -> Mat {
    std::array::from_fn(|i| std::array::from_fn(|j| f32::from_bits(data[word + 4 * i + j])))
}
fn store(data: &mut Words, word: usize, m: Mat) {
    for (out, x) in data[word..word + 16]
        .iter_mut()
        .zip(m.into_iter().flatten())
    {
        *out = x.to_bits();
    }
}
fn product(a: Mat, b: Mat) -> Mat {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..4).map(|k| a[i][k] * b[k][j]).sum()))
}
fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}
fn native(w: &Words) -> Option<ViewPose> {
    let projection = matrix(w, 16);
    if projection[2][3] != -1.0
        || projection[3][3] != 0.0
        || projection[0][0] <= 0.0
        || projection[1][1] <= 0.0
        || projection[3][2] <= 0.0
    {
        return None;
    }
    let v = matrix(w, 0);
    let inv = matrix(w, 32);
    let vp = matrix(w, 88);
    let measured = product(v, projection);
    if !(0..4).all(|i| (0..4).all(|j| close(v[i][j], inv[j][i]) && close(measured[i][j], vp[i][j])))
        || !v[3].iter().zip([0., 0., 0., 1.]).all(|(a, b)| close(*a, b))
    {
        return None;
    }
    let mut pose = [0.; 13];
    for i in 0..3 {
        pose[i * 3..i * 3 + 3].copy_from_slice(&inv[i][..3]);
        pose[9 + i] = -f32::from_bits(w[48 + i]);
    }
    pose[12] = (2.0 * (1.0 / projection[1][1]).atan()).to_degrees();
    valid(&pose).then_some(pose)
}

fn view(p: &ViewPose, origin: &[f32]) -> Mat {
    let mut v = [[0.; 4]; 4];
    for axis in 0..3 {
        for k in 0..3 {
            v[k][axis] = p[axis * 3 + k];
            v[3][axis] += (origin[k] - p[9 + k]) * v[k][axis];
        }
    }
    v[3][3] = 1.;
    v
}

fn projection(mut p: Mat, fov: f32) -> Mat {
    let focal = 1.0 / (0.5 * fov.to_radians()).tan();
    p[0][0] *= focal / p[1][1];
    p[1][1] = focal;
    p
}

fn rewrite(
    original: &Words,
    base: &ViewPose,
    edited: &ViewPose,
    previous: &ViewPose,
) -> Option<Words> {
    if !valid(edited) || !valid(previous) {
        return None;
    }
    let origin = &base[9..12];
    let v = view(edited, origin);
    let old = view(previous, origin);
    let mut inv = [[0.; 4]; 4];
    for i in 0..3 {
        inv[i][..3].copy_from_slice(&edited[i * 3..i * 3 + 3]);
        inv[3][i] = edited[9 + i] - origin[i];
    }
    inv[3][3] = 1.;
    let p = projection(matrix(original, 16), edited[12]);
    // The title reprojects with this frame's jitter, even for the previous view.
    let old_p = projection(matrix(original, 72), previous[12]);
    let mut out = *original;
    // Keep the native geometry origin and packed XY cell. Draws already hold
    // positions relative to it. Apply the camera displacement in V exactly once.
    for (offset, m) in [
        (0, v),
        (16, p),
        (32, inv),
        (56, old),
        (72, old_p),
        (88, product(v, p)),
        (104, product(old, old_p)),
    ] {
        if !m.iter().flatten().all(|v| v.is_finite()) {
            return None;
        }
        store(&mut out, offset, m);
    }
    Some(out)
}

// In CS_ApplyTemporalAA, the out-of-viewport branch selects current colour.
// Its homogeneous divide maps (3, 0, 0, 1) to UV (2, 0.5) for every point.
fn reject_taa_history(words: &mut Words) {
    let mut offscreen = [[0.; 4]; 4];
    offscreen[3] = [3., 0., 0., 1.];
    store(words, 104, offscreen);
}

// Only the measured scene mesh shaders establish which title-space pose
// corresponds to rendered world geometry. A title callback may run earlier
// than a draw, so both consumers share one editor decision per interval.
#[derive(Default)]
struct Decision {
    epoch: u64,
    frame: u64,
    observed: Option<(u64, ViewPose)>,
    edited: Option<(ViewPose, bool)>,
    published: Option<ViewPose>,
    published_frame: u64,
    // Previous published edited pose so 1-frame update/render pipelining during
    // smooth orbits still recognizes the incoming title CBV for hair alignment
    // and native-baseline preservation.
    prev_published: Option<ViewPose>,
    prev_published_frame: u64,
    last_confirmation: Option<bool>,
    // The title's own main-view pose at its last matched publication.
    title_native: Option<(u64, ViewPose)>,
    // Published before `prev_published`: the title builds some pictures ahead.
    older: [Option<(u64, ViewPose)>; OLDER],
    // The frame of the editor's last cut, and of its last jump of any kind: a fast
    // move jumps in every frame and is no cut.
    cut_at: u64,
    jumped_at: u64,
    // The editor said nothing in the last frame, which kept its pose.
    kept: bool,
    // Of this scene: pictures seen, and those the title built with another camera.
    pictures: u32,
    wrong: u32,
    // Of these, the ones the title built with the editor's pose of a picture before.
    behind: u32,
    // The pose the last picture was kept back for, until one built with it comes.
    waited_for: Option<ViewPose>,
    // The editor's camera goes on whether its pictures are shown or not: a flight or a
    // preview, not a film, which waits for each.
    running: bool,
    // The editor's last place, until the title's pictures are taken from elsewhere again:
    // its script camera can stand there for some pictures more.
    left: Option<(u64, ViewPose)>,
    // The title's own camera in its main viewport, known by its object, and when that was made.
    main: Option<(u64, ViewPose)>,
}

const OLDER: usize = 3;

/// `XIAOHU_EDITOR_CAMERA_KEEP=0`: as before (to compare). The title's main view is
/// then taken for that only while its own camera stands within 0.25 m of the one
/// last drawn, and a picture built with the title's camera is shown.
static KEEP: LazyLock<bool> =
    LazyLock::new(|| std::env::var("XIAOHU_EDITOR_CAMERA_KEEP").as_deref() != Ok("0"));

pub fn editor_camera_keep() -> bool {
    *KEEP
}

/// `XIAOHU_EDITOR_CAMERA_WHOLE=0`: as before (to compare). A picture the title built
/// with the editor's pose of the picture before is then bent to the pose of now, in the
/// constants of its meshes alone.
static WHOLE: LazyLock<bool> = LazyLock::new(|| {
    *KEEP && std::env::var("XIAOHU_EDITOR_CAMERA_WHOLE").as_deref() != Ok("0")
});

/// The title was made to place the hair strands relative to the camera of the view
/// they are drawn for, as it does the world: ours need no shift any more.
static STRANDS_FOLLOW: AtomicBool = AtomicBool::new(false);

pub fn title_strands_follow_view() {
    STRANDS_FOLLOW.store(true, Ordering::Release);
}

static EDITING: AtomicBool = AtomicBool::new(false);

/// Whether a mod's camera stands in the title's place now.
pub fn editor_camera_active() -> bool {
    EDITING.load(Ordering::Acquire) && PRE_VIEW.active()
}

/// The editor's camera of the last picture, for what stands the title's own camera there.
static PLACE: Mutex<Option<ViewPose>> = Mutex::new(None);

/// Where the editor's camera stood in the last picture; nothing while none is on.
pub fn editor_camera_pose() -> Option<ViewPose> {
    if !editor_camera_active() {
        return None;
    }
    *PLACE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The last even and the last odd frame whose picture the title built with another
/// camera than the editor's.
static WRONG: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static HELD_IN_ROW: AtomicU32 = AtomicU32::new(0);
static HELD: AtomicU32 = AtomicU32::new(0);
/// Past so many wrong pictures one after another they are shown all the same: a
/// wrong picture is better than one that stands still.
const HELD_AT_MOST: u32 = 8;

fn mark_wrong(frame: u64) {
    WRONG[(frame & 1) as usize].store(frame, Ordering::Release);
}

/// Of a picture that is wrong or not, with `in_row` wrong ones right before it:
/// whether it is kept back, and the count from here on.
fn hold(wrong: bool, in_row: u32) -> (bool, u32) {
    if !wrong {
        return (false, 0);
    }
    let in_row = in_row.saturating_add(1);
    (in_row <= HELD_AT_MOST, in_row)
}

/// Whether the picture of `frame` is neither shown nor given to a mod, because the
/// title built it with its own camera while the editor's was on: the one before it
/// stays on the screen, and a film takes its picture from the next one. For the
/// presenting thread.
pub(crate) fn hold_back(frame: u64) -> bool {
    let wrong = frame != 0 && WRONG[(frame & 1) as usize].load(Ordering::Acquire) == frame;
    let before = HELD_IN_ROW.load(Ordering::Relaxed);
    if !wrong && before == 0 {
        return false;
    }
    let (held, in_row) = hold(wrong, before);
    HELD_IN_ROW.store(in_row, Ordering::Relaxed);
    if held {
        HELD.fetch_add(1, Ordering::Relaxed);
    }
    held
}

static DECISION: Mutex<Decision> = Mutex::new(Decision {
    epoch: 0,
    frame: 0,
    observed: None,
    edited: None,
    published: None,
    published_frame: 0,
    prev_published: None,
    prev_published_frame: 0,
    last_confirmation: None,
    title_native: None,
    older: [None; OLDER],
    cut_at: 0,
    jumped_at: 0,
    kept: false,
    pictures: 0,
    wrong: 0,
    behind: 0,
    waited_for: None,
    running: false,
    left: None,
    main: None,
});

fn same_view(a: &ViewPose, b: &ViewPose) -> bool {
    a[..9]
        .iter()
        .zip(&b[..9])
        .all(|(x, y)| (x - y).abs() < 0.015)
        && a[9..12]
            .iter()
            .zip(&b[9..12])
            .all(|(x, y)| (x - y).abs() < 0.25)
        && (a[12] - b[12]).abs() < 0.5
}

impl Decision {
    // Multi-frame-in-flight pipelining between the title update thread and
    // queue::presented() can separate Title and Mesh observations by 2-3 frames.
    const MAX_OBSERVATION_AGE: u64 = 4;
    fn recent_published(&self, frame: u64, seen: u64, published: Option<ViewPose>, pose: &ViewPose) -> bool {
        frame
            .checked_sub(seen)
            .is_some_and(|age| age <= Self::MAX_OBSERVATION_AGE)
            && published.is_some_and(|p| received(pose, &p))
    }
    fn published_matches(&self, frame: u64, pose: &ViewPose) -> bool {
        self.recent_published(frame, self.published_frame, self.published, pose)
            || self.recent_published(frame, self.prev_published_frame, self.prev_published, pose)
            || self
                .older
                .iter()
                .flatten()
                .any(|&(seen, p)| self.recent_published(frame, seen, Some(p), pose))
    }
    // Whether the title was given this pose in this scene, however long ago: it may
    // draw on without building a new view.
    fn was_given(&self, pose: &ViewPose) -> bool {
        self.published
            .into_iter()
            .chain(self.prev_published)
            .chain(self.older.iter().flatten().map(|&(_, p)| p))
            .any(|p| received(pose, &p))
    }
    // The title's main viewport, known by its object, takes the editor's camera
    // wherever the title's own has wandered or cut to. Only the world has to be
    // there: drawn lately, or under the editor's camera already.
    fn follows(&self, frame: u64) -> bool {
        self.edited.is_some()
            || self.observed.is_some_and(|(seen, _)| {
                frame
                    .checked_sub(seen)
                    .is_some_and(|age| age <= Self::MAX_OBSERVATION_AGE)
            })
    }
    // Of a draw that is none of the world's meshes. Where none of those was in sight in this picture
    // and the one before, as in a look into the sky, it says as much as they do: the title draws, and
    // with the camera of its main viewport. Without it a freeze was refused there, and a scene did
    // not get its camera.
    fn saw_other(&mut self, frame: u64, native: &ViewPose) {
        let within = |seen: u64, pictures: u64| frame.abs_diff(seen) <= pictures;
        if !self.observed.is_some_and(|(seen, _)| within(seen, 1))
            && self.main.is_some_and(|(made, own)| {
                within(made, Self::MAX_OBSERVATION_AGE) && same_view(&own, native)
            })
        {
            self.observed = Some((frame, *native));
        }
    }
    fn publish(&mut self, frame: u64, native: ViewPose, pose: ViewPose) {
        if self.published != Some(pose) {
            if let Some(before) = self.prev_published {
                self.older.rotate_right(1);
                self.older[0] = Some((self.prev_published_frame, before));
            }
            self.prev_published = self.published;
            self.prev_published_frame = self.published_frame;
            self.last_confirmation = None;
        }
        self.published = Some(pose);
        self.published_frame = frame;
        self.title_native = Some((frame, native));
    }
    fn saw_mesh(&mut self, frame: u64, native: ViewPose) {
        let baseline = if self.was_given(&native) {
            self.observed.map_or(native, |(_, p)| p)
        } else {
            native
        };
        self.observed = Some((frame, baseline));
    }
    fn jumped(&mut self, frame: u64) {
        if self.jumped_at == 0 || frame.saturating_sub(self.jumped_at) > Self::MAX_OBSERVATION_AGE {
            self.cut_at = frame;
        }
        self.jumped_at = frame;
    }
    // Whether the picture whose main meshes hold `native` was built with another
    // camera than the editor's of now: the title's own, or the one before a cut.
    // Its lights, shadows and culling are then of that place, and rewriting the
    // main constants does not mend them.
    fn built_elsewhere(&self, frame: u64, native: &ViewPose) -> bool {
        let Some((pose, _)) = self.edited else {
            return false;
        };
        if received(native, &pose) {
            return false;
        }
        let behind_a_cut = self.cut_at != 0
            && frame.checked_sub(self.cut_at).is_some_and(|age| age <= 2)
            && temporal::is_large_jump(native, &pose);
        behind_a_cut || !self.was_given(native)
    }
    // Whether the picture whose main meshes hold `native` was built with a pose the
    // editor gave before the one of now, and is no wrong one (`built_elsewhere`). The
    // two ask for the pose on two threads: where the editor's camera has just moved, the
    // meshes of a picture can hear of it before the title does, which made the view for
    // that picture already.
    fn built_behind(&self, frame: u64, native: &ViewPose) -> bool {
        self.edited.is_some_and(|(pose, _)| !received(native, &pose))
            && self.was_given(native)
            && !self.built_elsewhere(frame, native)
    }
    // The pose the picture is drawn with. One built with an earlier pose stays as the
    // title built it. Its sun shadows, lights and culling have the view from buffers of
    // their own, which are not rewritten: with the meshes alone moved on, each pixel's
    // place in the world comes out beside the surface it lies on, and a wall that stands
    // in the sun lies in its own shadow for that picture.
    fn drawn(&self, frame: u64, native: &ViewPose, pose: ViewPose) -> ViewPose {
        if self.built_behind(frame, native) { *native } else { pose }
    }
    // The editor's pose of a new picture, `before` the one of the last. A film stays at
    // its pose until a picture of it was given to it; a camera that goes on although the
    // picture was kept back does not wait, and keeping back more would only halve what
    // is seen of its way.
    fn asked(&mut self, before: Option<ViewPose>, now: Option<ViewPose>) {
        if before == now {
            self.running = false;
            return;
        }
        if self.waited_for.is_some() && self.waited_for == before {
            self.running = true;
        }
        self.waited_for = None;
    }
    // Of the main meshes of a picture: whether it is kept back because it was built with
    // an earlier pose and the camera waits for the one of now.
    fn waits(&mut self, frame: u64, native: &ViewPose) -> bool {
        if !self.built_behind(frame, native) {
            if self.edited.is_some_and(|(pose, _)| received(native, &pose)) {
                self.waited_for = None;
            }
            return false;
        }
        self.behind = self.behind.saturating_add(1);
        if self.running {
            return false;
        }
        self.waited_for = self.edited.map(|(pose, _)| pose);
        true
    }
    // Whether a view record holds the very camera the title made its main view from,
    // and not the editor's already. While the title's own script camera follows the
    // editor's, that is the editor's place of a tick ago.
    fn is_titles_camera_now(&self, frame: u64, record: &ViewPose) -> bool {
        self.edited.is_some()
            && self
                .title_native
                .is_some_and(|(seen, own)| self.recent_published(frame, seen, Some(own), record))
            && !self.published.is_some_and(|p| received(record, &p))
    }
    // The title's pictures are taken from its own camera again, some pictures after the
    // editor's went off: true once, where that is a jump.
    fn came_back(&mut self, frame: u64, native: &ViewPose) -> bool {
        const SOON: u64 = 30;
        let back = self.edited.is_none()
            && self.left.is_some_and(|(gone, left)| {
                frame.saturating_sub(gone) <= SOON && temporal::is_large_jump(&left, native)
            });
        if back {
            self.left = None;
        }
        back
    }
    // Whether `native`, met beside the constants the frame began with, is the title's
    // main view: other views (a mirror's) are drawn with the same shaders.
    fn is_main(&self, native: &ViewPose) -> bool {
        self.was_given(native)
            || self
                .title_native
                .or(self.observed)
                .is_none_or(|(_, own)| same_view(&own, native))
    }
    // True on the title-camera route when an editor camera is active this frame
    // and the title rendered this frame's CBV with a recently published edited pose
    // (either current or 1-frame-pipelined previous pose during smooth orbits).
    #[cfg(test)]
    fn title_active(&self, frame: u64, received_pose: &ViewPose) -> bool {
        self.edited.is_some()
            && self.frame == frame
            && self.published_matches(frame, received_pose)
    }
    // On the title route, world geometry is relative to the edited camera once
    // the title receives the pose, while hair strands stay relative to the
    // title's own camera. Returns (title camera, edited camera). No frame or age is
    // asked for: two pictures can be drawn under one frame number, and the title can
    // draw on with an older view. What was given is forgotten when the scene ends.
    fn hair_frame(&self, received_pose: &ViewPose) -> Option<(ViewPose, ViewPose)> {
        let (pose, _) = self.edited?;
        let (_, native) = self.title_native?;
        self.was_given(received_pose).then_some((native, pose))
    }
    fn recognizes(&self, frame: u64, pose: &ViewPose) -> bool {
        self.observed.is_some_and(|(seen, base)| {
            frame
                .checked_sub(seen)
                .is_some_and(|age| age <= Self::MAX_OBSERVATION_AGE)
                && same_view(&base, pose)
        })
    }
}

fn received(a: &ViewPose, b: &ViewPose) -> bool {
    a[..9]
        .iter()
        .zip(&b[..9])
        .all(|(x, y)| (x - y).abs() < 0.0005)
        && a[9..12]
            .iter()
            .zip(&b[9..12])
            .all(|(x, y)| (x - y).abs() < 0.005)
        && (a[12] - b[12]).abs() < 0.01
}

fn decision(frame: u64, epoch: u64, native: ViewPose, source: Sample) -> Option<(ViewPose, bool)> {
    let mut state = DECISION.lock().unwrap_or_else(|e| e.into_inner());
    if state.epoch != epoch {
        *state = Decision {
            epoch,
            ..Decision::default()
        };
        EDITING.store(false, Ordering::Release);
    }
    // The count of pictures can step on while the title's thread is on its way here.
    // Turned away, it would build this view with its own camera.
    let frame = if *KEEP && matches!(source, Sample::Title | Sample::Main) {
        frame.max(state.frame)
    } else {
        frame
    };
    if *KEEP && matches!(source, Sample::Main) {
        state.main = Some((frame, native));
    }
    if frame < state.frame {
        return None;
    }
    let was_published = state.published_matches(frame, &native);
    match source {
        Sample::Title if !state.recognizes(frame, &native) => {
            // Made in the same tick as the main view: it gets the very pose that got.
            let same = *KEEP && state.is_titles_camera_now(frame, &native);
            return state.published.filter(|_| same).map(|pose| (pose, false));
        }
        Sample::Main if !state.follows(frame) => return None,
        Sample::MeshAhead if !state.is_main(&native) => return None,
        Sample::Mesh | Sample::MeshAhead => {
            OBSERVED_FRAME.store(frame, Ordering::Release);
            state.saw_mesh(frame, native);
            if state.published.is_some() && state.last_confirmation != Some(was_published) {
                tracing::debug!(frame, position=?&native[9..12], title_pose_received=was_published,
                    "editor main mesh sampled before constants fallback");
                state.last_confirmation = Some(was_published);
            }
        }
        _ => {}
    }
    if state.frame != frame {
        let edit = PRE_VIEW
            .edited_pose(frame, native)
            .filter(|(p, _)| valid(p));
        if VIEW_EPOCH.get().map_or(0, |query| query()) != epoch {
            return None;
        }
        // The editor gives no pose where another of its threads holds its lock: its
        // last one stays for one picture. Nothing in two in a row is the scene's end.
        let kept = *KEEP && edit.is_none() && state.edited.is_some() && !state.kept;
        let edit = if kept { state.edited } else { edit };
        state.kept = kept;
        let prev_edit = state.edited.map(|(p, _)| p);
        let next_edit = edit.map(|(p, _)| p);
        if !kept {
            state.asked(prev_edit, next_edit);
        }
        if next_edit != prev_edit {
            xiaohu_core::mod_api::EDITOR_POSES.fetch_add(1, Ordering::Release);
            let cut = temporal::request_is_cut(prev_edit, next_edit, &native);
            if cut {
                state.jumped(frame);
                tracing::info!(frame, requested=?next_edit.map(|p| [p[9],p[10],p[11],p[12]]),
                    native_position=?&native[9..12], "editor world camera request changed");
                crate::dlss::editor_camera_cut(frame);
            } else {
                tracing::debug!(frame, requested=?next_edit.map(|p| [p[9],p[10],p[11],p[12]]),
                    native_position=?&native[9..12], "editor world camera smooth move");
            }
        }
        state.edited = edit;
        state.frame = frame;
        *PLACE.lock().unwrap_or_else(|e| e.into_inner()) = next_edit;
        if next_edit != prev_edit {
            state.left = prev_edit.filter(|_| next_edit.is_none()).map(|p| (frame, p));
        }
        EDITING.store(edit.is_some(), Ordering::Release);
        if edit.is_none() {
            if state.pictures != 0 {
                tracing::info!(
                    frame,
                    pictures = state.pictures,
                    built_with_another_camera = state.wrong,
                    built_with_the_pose_before = state.behind,
                    kept_back = HELD.swap(0, Ordering::Relaxed),
                    "editor camera: off; the pictures of this scene"
                );
            }
            state.pictures = 0;
            state.wrong = 0;
            state.behind = 0;
            state.waited_for = None;
            state.running = false;
            state.older = [None; OLDER];
            state.cut_at = 0;
            state.jumped_at = 0;
            state.published = None;
            state.published_frame = 0;
            state.prev_published = None;
            state.prev_published_frame = 0;
            state.last_confirmation = None;
            state.title_native = None;
        }
    }
    if matches!(source, Sample::Mesh) && state.came_back(frame, &native) {
        crate::dlss::editor_camera_cut(frame);
    }
    if matches!(source, Sample::Title | Sample::Main) {
        let (pose, hide) = state.edited?;
        if state.published != Some(pose)
            && state
                .published
                .is_none_or(|prev| temporal::is_large_jump(&prev, &pose))
        {
            tracing::info!(frame, position=?&native[9..12], edited=?&pose[9..12], "editor world title input matched");
        }
        state.publish(frame, native, pose);
        if hide {
            crate::hudless::request(frame, epoch);
        }
    }
    if matches!(source, Sample::Mesh | Sample::MeshAhead) && state.edited.is_some() {
        state.pictures = state.pictures.saturating_add(1);
        if state.built_elsewhere(frame, &native) {
            state.wrong = state.wrong.saturating_add(1);
            let shown = frame + u64::from(matches!(source, Sample::MeshAhead));
            tracing::debug!(frame, shown, position=?&native[9..12], "editor camera: a picture was built with another camera");
            if *KEEP {
                mark_wrong(shown);
            }
        } else if *WHOLE && state.waits(frame, &native) {
            mark_wrong(frame + u64::from(matches!(source, Sample::MeshAhead)));
        }
    }
    state.edited
}

#[derive(Clone, Copy)]
enum Sample {
    /// A view record of the title, which may be another than the main one.
    Title,
    /// The title's main viewport, known by its object.
    Main,
    Mesh,
    /// A main mesh of the next picture, drawn while the one before it was not yet
    /// counted as shown.
    MeshAhead,
    OtherDraw,
}

pub fn title_camera_pose(frame: u64, epoch: u64, native: ViewPose) -> Option<ViewPose> {
    decision(frame, epoch, native, Sample::Title).map(|(pose, _)| pose)
}

/// [`title_camera_pose`] for the title's main viewport itself: `native` may be
/// anywhere, as the title's camera moves and cuts on under the editor's.
pub fn title_main_camera_pose(frame: u64, epoch: u64, native: ViewPose) -> Option<ViewPose> {
    let source = if *KEEP { Sample::Main } else { Sample::Title };
    decision(frame, epoch, native, source).map(|(pose, _)| pose)
}

struct Frame {
    epoch: u64,
    id: u64,
    original: Words,
    output: Option<Words>,
    pose: Option<ViewPose>,
    base: ViewPose,
    prev_motion: Option<ViewPose>,
    exit_settle: bool,
    geometry_seen: bool,
    // A main mesh with other constants than `original` was met.
    ahead_seen: bool,
}
static FRAME: Mutex<Option<Frame>> = Mutex::new(None);

impl Frame {
    /// What the passes of `frame` got in place of the title's `bytes`; `None`
    /// if they got those.
    fn given(&self, frame: u64, bytes: &[u8; 480]) -> Option<[u8; 480]> {
        let output = self.output.as_ref().filter(|_| self.id == frame)?;
        let same = |(word, at): (&u32, &[u8; 4])| word.to_le_bytes() == *at;
        if !self.original.iter().zip(bytes.as_chunks::<4>().0).all(same) {
            return None;
        }
        let mut given = [0; 480];
        for (to, word) in given.as_chunks_mut::<4>().0.iter_mut().zip(output) {
            *to = word.to_le_bytes();
        }
        Some(given)
    }
}
// When the editor observes a native view and declines it (normal gameplay),
// subsequent binds for that frame can use the ordinary stage caches.
static OBSERVED_FRAME: AtomicU64 = AtomicU64::new(0);
static DECLINED: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
pub(super) struct Bind {
    frame: u64,
    epoch: u64,
}

/// Whether a mod's camera stands in the title's place in the last frame its
/// main view was drawn for.
pub(crate) fn edits() -> bool {
    PRE_VIEW.active()
        && FRAME.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|f| f.pose.is_some())
}

/// The title's camera constants as the passes of this frame were given them:
/// with a mod's camera in the title's place, if it has put one there. For what
/// of ours reads them from the title's memory itself.
pub(super) fn as_drawn(bytes: &mut [u8; 480]) {
    if !PRE_VIEW.active() {
        return;
    }
    let Some(frame) = crate::queue::presented().checked_add(1) else { return };
    let held = FRAME.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(given) = held.as_ref().and_then(|f| f.given(frame, bytes)) {
        *bytes = given;
    }
}

pub(super) fn begin(pipeline: &super::HostPipeline) -> Option<Bind> {
    let frame = crate::queue::presented().checked_add(1)?;
    // A declined frame can still need a temporal reset or its first named
    // mesh observation to validate the next title publication.
    let taa_cut = crate::dlss::editor_cut_frame(frame)
        && pipeline.stages.iter().any(|s| {
            temporal_aa(s.shader.hash_u64)
                || (TITLE_CAMERA.load(Ordering::Acquire)
                    && temporal_resolve_slot(s.shader.hash_u64).is_some())
        });
    if !PRE_VIEW.active()
        || (!taa_cut
            && DECLINED.load(Ordering::Acquire) == frame
            && !(TITLE_CAMERA.load(Ordering::Acquire)
                && OBSERVED_FRAME.load(Ordering::Acquire) != frame
                && pipeline.stages.iter().any(|s| {
                    matches!(
                        s.shader.hash_u64,
                        0xadc5c689b0552cc2 | 0x89a622617919c92a | 0xfd08d25a8c755b78
                    )
                })))
    {
        return None;
    }
    if pipeline.stages.iter().any(|s| {
        matches!(
            s.shader.hash_u64,
            0xff2afa5e9a460ff0 | 0x9b330a4c15bc3e97 | 0x92615d286d0dd6e8
        )
    }) {
        return None;
    }
    let epoch = VIEW_EPOCH.get()?();
    (epoch != 0).then_some(Bind { frame, epoch })
}

fn edited_words(frame: u64, epoch: u64, words: &Words, seed: bool) -> Option<Words> {
    let mut held = FRAME.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(current) = held.as_mut().filter(|f| f.epoch == epoch) {
        if current.id == frame {
            if seed && TITLE_CAMERA.load(Ordering::Acquire) {
                // Other constants than those the frame began with: the passes before
                // were the last ones of the picture before.
                let (source, seen) = if current.original == *words {
                    (Sample::Mesh, &mut current.geometry_seen)
                } else {
                    (Sample::MeshAhead, &mut current.ahead_seen)
                };
                if !*seen && let Some(base) = native(words) {
                    *seen = true;
                    decision(frame, epoch, base, source);
                }
            }
            return (current.original == *words)
                .then_some(current.output)
                .flatten();
        }
        if current.id > frame {
            return None;
        }
    }
    let base = native(words)?;
    // Before the first measured main mesh, a matching title viewport can
    // identify the same buffer in an earlier depth/velocity/compute pass.
    let title = TITLE_CAMERA.load(Ordering::Acquire);
    // On the title route seed every frame from a measured main mesh. An
    // unrelated viewport can also match its own thread-local viewport.
    if !seed {
        if !crate::dlssfg::matches_camera_pose(&base) {
            return None;
        }
        if title {
            let mut state = DECISION.lock().unwrap_or_else(|e| e.into_inner());
            if state.epoch != epoch {
                return None;
            }
            state.saw_other(frame, &base);
            if !(state.recognizes(frame, &base) || state.published_matches(frame, &base)) {
                return None;
            }
        }
    }
    static FIRST: Once = Once::new();
    FIRST.call_once(|| tracing::info!(frame, position=?&base[9..12], vertical_fov=base[12], seed, "editor main view observed"));
    let request = if title {
        decision(
            frame,
            epoch,
            base,
            if seed {
                Sample::Mesh
            } else {
                Sample::OtherDraw
            },
        )
    } else {
        PRE_VIEW
            .edited_pose(frame, base)
            .filter(|(pose, _)| valid(pose))
    };
    let (edited, hide) = request.map_or((None, false), |(pose, hide)| (Some(pose), hide));
    let edited = edited.map(|pose| {
        if !title || !*WHOLE {
            return pose;
        }
        let state = DECISION.lock().unwrap_or_else(|e| e.into_inner());
        if state.epoch == epoch { state.drawn(frame, &base, pose) } else { pose }
    });
    if VIEW_EPOCH.get().map_or(0, |query| query()) != epoch {
        return None;
    }
    let prev_frame = held.as_ref().filter(|p| p.epoch == epoch);
    let was_edited = held.as_ref().is_some_and(|f| f.pose.is_some());
    let (cut, output, prev_motion, exit_settle) = if title {
        let step = temporal::plan_title_step(
            frame,
            prev_frame.map(|p| p.id),
            prev_frame.and_then(|p| p.pose),
            prev_frame.map(|p| p.base),
            prev_frame.is_some_and(|p| p.exit_settle),
            base,
            edited,
        );
        let out = step
            .rewrite
            .and_then(|(curr, prev_m)| rewrite(words, &base, &curr, &prev_m));
        (
            step.cut,
            out,
            step.rewrite.map(|(_, prev_m)| prev_m),
            step.exit_settle,
        )
    } else {
        let prev = prev_frame
            .filter(|p| p.id.checked_add(1) == Some(frame))
            .and_then(|p| p.pose);
        let cut = edited != prev || (was_edited && edited.is_none());
        let output = if let Some(pose) = edited {
            rewrite(words, &base, &pose, &pose)
        } else if was_edited {
            // First native frame after the edit. Velocity and temporal shaders must
            // see this frame's native pose in both transforms.
            rewrite(words, &base, &base, &base)
        } else {
            None
        };
        (cut, output, edited, false)
    };
    if cut && output.is_some() {
        crate::dlss::editor_camera_cut(frame);
        if title && let Some(pose) = edited {
            tracing::info!(frame, native_position=?&base[9..12], requested_position=?&pose[9..12],
                main_constants_received_pose=received(&base, &pose),
                "editor world camera render check before fallback");
        }
    }
    if edited.is_some() && output.is_some() && hide {
        crate::hudless::request(frame, epoch);
    }
    if output.is_none() {
        DECLINED.store(frame, Ordering::Release);
    }
    if was_edited != edited.is_some() {
        tracing::info!(
            frame,
            applied = edited.is_some(),
            "editor draw camera transition"
        );
    }
    *held = Some(Frame {
        epoch,
        id: frame,
        original: *words,
        output,
        pose: edited,
        base,
        prev_motion,
        exit_settle,
        geometry_seen: seed,
        ahead_seen: false,
    });
    output
}

// Pack world origin into the retail +0xd0 layout: (rem_x, rem_y, z, i16(cx, cy))
// where 32 * cx + rem_x == origin_x and 32 * cy + rem_y == origin_y.
fn pack_origin(pose: &ViewPose) -> Option<[u32; 4]> {
    let mut rem = [pose[9], pose[10], pose[11]];
    let mut packed = 0u32;
    for axis in 0..2 {
        let cell = (rem[axis] / 32.).trunc();
        if !(i16::MIN as f32..=i16::MAX as f32).contains(&cell) {
            return None;
        }
        packed |= u32::from(cell as i16 as u16) << (16 * axis);
        rem[axis] -= cell * 32.;
    }
    Some([rem[0].to_bits(), rem[1].to_bits(), rem[2].to_bits(), packed])
}

// Hair main-view CBV on the title route: V/inv/VP express the edited camera
// relative to the title's own camera, prevV/prevVP express `previous` relative
// to the same origin (exact camera motion vectors during smooth orbits), while
// +0xc0 and +0xd0 carry the title's own origin so local-shadow (e3886531) and
// ped-mask (316642a2) shaders recover true world coordinates from
// title-camera-relative strand transforms.
fn hair_rewrite(
    received: &Words,
    title: &ViewPose,
    edited: &ViewPose,
    previous: &ViewPose,
) -> Option<Words> {
    let mut out = rewrite(received, title, edited, previous)?;
    let origin = pack_origin(title)?;
    for k in 0..3 {
        out[48 + k] = (-title[9 + k]).to_bits();
    }
    out[52..56].copy_from_slice(&origin);
    Some(out)
}

// On the title-camera route, reject temporal history on the 19 proven compute
// shaders ONLY on real camera cuts (`cut_frame == true`), never on still or
// smoothly moving frames, so RTGI/RTAO/shadow/volumetric/TAA history accumulates.
fn should_reject_temporal_history(
    temporal: bool,
    fallback_taa: bool,
    title_camera: bool,
    cut_frame: bool,
    is_main_view: bool,
) -> bool {
    (temporal && title_camera && cut_frame && is_main_view) || (fallback_taa && cut_frame)
}

// Main constants for hair strands on the title route: the edited view expressed
// relative to the title's own camera, so their transforms land with the world.
// `moved`: the world's constants were rewritten for the edited view; else the world
// is drawn as the title built it, with the pose received.
fn hair_words(frame: u64, epoch: u64, words: &Words, moved: bool) -> Option<Words> {
    if !TITLE_CAMERA.load(Ordering::Acquire) || STRANDS_FOLLOW.load(Ordering::Acquire) {
        return None;
    }
    let received_pose = native(words)?;
    let (title, edited) = {
        let state = DECISION.lock().unwrap_or_else(|e| e.into_inner());
        if state.epoch != epoch {
            return None;
        }
        state.hair_frame(&received_pose)?
    };
    if !moved {
        return hair_rewrite(words, &title, &received_pose, &received_pose);
    }
    // The pose the world of this picture is drawn with, and the one before.
    let (edited, previous) = {
        let held = FRAME.lock().unwrap_or_else(|e| e.into_inner());
        let world = held.as_ref().filter(|f| f.epoch == epoch && f.id == frame);
        let edited = world.and_then(|f| f.pose).unwrap_or(edited);
        (edited, world.and_then(|f| f.prev_motion).unwrap_or(edited))
    };
    hair_rewrite(words, &title, &edited, &previous)
}

pub(super) struct Cached {
    list: u64,
    part: u64,
    heap: usize,
    frame: u64,
    epoch: u64,
    words: Words,
    slot: u32,
}

impl State {
    fn camera_slot(
        &mut self,
        list: &HostList,
        host: &HostHeap,
        heap: usize,
        frame: u64,
        epoch: u64,
        words: Words,
    ) -> Option<u32> {
        if let Some(c) = &self.camera_copy
            && c.list == list.id()
            && c.part == self.part
            && c.heap == heap
            && c.frame == frame
            && c.epoch == epoch
            && c.words == words
        {
            return Some(c.slot);
        }
        let (buffer, offset, _, dst) = list.scratch_view(480)?;
        let slot = self.single(heap, host)?;
        // The allocation and raw descriptor are owned by this list until retirement.
        unsafe { std::ptr::copy_nonoverlapping(words.as_ptr().cast::<u8>(), dst, 480) };
        if host.raw_at_list_held(slot, &buffer, offset, 480).is_none() {
            self.return_single(heap, slot);
            return None;
        }
        self.camera_copy = Some(Box::new(Cached {
            list: list.id(),
            part: self.part,
            heap,
            frame,
            epoch,
            words,
            slot,
        }));
        Some(slot)
    }

    pub(super) fn camera_tables(
        &mut self,
        list: &HostList,
        host: &HostHeap,
        heap: usize,
        compute: bool,
        plan: &Plan,
        hash: u64,
        words: &mut Vec<u32>,
        starts: &mut [Placed],
        bind: Bind,
    ) -> Option<()> {
        let Bind { frame, epoch } = bind;
        for placed in starts {
            let Some(table_plan) = plan.tables.get(usize::from(placed.table_idx)) else {
                continue;
            };
            let Some(&Root::Table(table)) = self.roots_ref(compute).get(usize::from(placed.slot))
            else {
                continue;
            };
            for (index, kind) in table_plan.named.iter().take(placed.len).enumerate() {
                if *kind != Some(ResourceType::Cbv) {
                    continue;
                }
                let Some(descriptor) = table
                    .checked_add(index as u64 * 32)
                    .and_then(crate::descriptor::view)
                else {
                    continue;
                };
                let range = match descriptor {
                    View::Constant(a, n) => Some((a, u64::from(n))),
                    v => crate::descriptor::host::buffer_range(&v),
                };
                let temporal_aa_slot =
                    compute && temporal_aa(hash) && placed.slot == 1 && index == 24;
                let temporal_resolve = compute
                    && TITLE_CAMERA.load(Ordering::Acquire)
                    && temporal_resolve_slot(hash) == Some((placed.slot, index));
                let temporal = temporal_aa_slot || temporal_resolve;
                let Some((address, len)) =
                    range.filter(|&(_, len)| len == 480 || (temporal && len >= 480))
                else {
                    continue;
                };
                let Some(original) = super::camera_cb::snapshot(address, len) else {
                    continue;
                };
                let seed = placed.slot == 1
                    && matches!(
                        (hash, index),
                        (0xadc5c689b0552cc2, 10)
                            | (0x89a622617919c92a, 12)
                            | (0xfd08d25a8c755b78, 9)
                    );
                let mut edited = edited_words(frame, epoch, &original, seed);
                if (edited.is_some() || (*KEEP && EDITING.load(Ordering::Acquire)))
                    && hair_strand(hash)
                    && let Some(hair) = hair_words(frame, epoch, &original, edited.is_some())
                {
                    edited = Some(hair);
                }
                let has_taa_mask =
                    temporal_aa_slot && table_plan.named.get(13) == Some(&Some(ResourceType::Srv));
                let cut_frame = crate::dlss::editor_cut_frame(frame);
                let reject_history = should_reject_temporal_history(
                    temporal,
                    has_taa_mask,
                    TITLE_CAMERA.load(Ordering::Acquire),
                    cut_frame,
                    native(&original).is_some(),
                );
                let mut mask_slot = None;
                let out = if reject_history {
                    // Reject previous-frame reprojection via offscreen +0x1a0.
                    // For CS_ApplyTemporalAA*, entry 13 supplies the per-pixel
                    // mask: a typed null selects the matrix path for moving
                    // objects as well as scenery.
                    let mut copy = edited.unwrap_or(original);
                    reject_taa_history(&mut copy);
                    if has_taa_mask {
                        let slot = self.single(heap, host)?;
                        host.make_null(slot);
                        mask_slot = Some(slot);
                    }
                    Some(copy)
                } else {
                    edited
                };
                let Some(out) = out else {
                    continue;
                };
                let slot = self.camera_slot(list, host, heap, frame, epoch, out)?;
                let start = match placed.source {
                    Source::Own(off) => off,
                    Source::Table(at) => {
                        let off = words.len();
                        words.extend_from_slice(&self.built_ref(compute, at).words[..placed.len]);
                        placed.source = Source::Own(off);
                        off
                    }
                    // (None is kept or named under a camera override.)
                    Source::Kept(at, i) => {
                        let off = words.len();
                        words.extend_from_slice(self.built_ref(compute, at).own_words(i));
                        placed.source = Source::Own(off);
                        off
                    }
                };
                if let Some(mask) = mask_slot {
                    words[start + 13] = mask;
                }
                words[start + index] = slot;
            }
        }
        Some(())
    }

    /// Rewrites a promoted root CBV (`XIAOHU_DIRECT_BINDINGS`) when the camera
    /// override is active, returning a 256-byte aligned scratch GPU address if
    /// the view was rewritten.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn camera_promoted_cbv(
        &mut self,
        list: &HostList,
        compute: bool,
        hash: u64,
        slot: u8,
        index: usize,
        address: u64,
        len: u64,
        bind: Bind,
    ) -> Option<u64> {
        let Bind { frame, epoch } = bind;
        let temporal_aa_slot = compute && temporal_aa(hash) && slot == 1 && index == 24;
        let temporal_resolve = compute
            && TITLE_CAMERA.load(Ordering::Acquire)
            && temporal_resolve_slot(hash) == Some((slot, index));
        let temporal = temporal_aa_slot || temporal_resolve;
        if !(len == 480 || (temporal && len >= 480)) {
            return None;
        }
        let original = super::camera_cb::snapshot(address, len)?;
        let seed = slot == 1
            && matches!(
                (hash, index),
                (0xadc5c689b0552cc2, 10)
                    | (0x89a622617919c92a, 12)
                    | (0xfd08d25a8c755b78, 9)
            );
        let mut edited = edited_words(frame, epoch, &original, seed);
        if (edited.is_some() || (*KEEP && EDITING.load(Ordering::Acquire)))
            && hair_strand(hash)
            && let Some(hair) = hair_words(frame, epoch, &original, edited.is_some())
        {
            edited = Some(hair);
        }
        let cut_frame = crate::dlss::editor_cut_frame(frame);
        let reject_history = should_reject_temporal_history(
            temporal,
            temporal_aa_slot,
            TITLE_CAMERA.load(Ordering::Acquire),
            cut_frame,
            native(&original).is_some(),
        );
        let out = if reject_history {
            let mut copy = edited.unwrap_or(original);
            reject_taa_history(&mut copy);
            Some(copy)
        } else {
            edited
        }?;
        let (_, _, gpu, dst) = list.scratch_view(480)?;
        // SAFETY: `list.scratch_view(480)` reserves >= 480 writable bytes held until retirement.
        unsafe { std::ptr::copy_nonoverlapping(out.as_ptr().cast::<u8>(), dst, 480) };
        Some(gpu)
    }
}

/// Whether the camera override forces a promoted table SRV at `(slot, index)`
/// to a null view (matching `CS_ApplyTemporalAA*` entry 13 on cut frames).
pub(super) fn force_null_srv(
    compute: bool,
    hash: u64,
    slot: u8,
    index: u32,
    bind: Bind,
) -> bool {
    compute
        && temporal_aa(hash)
        && slot == 1
        && index == 13
        && crate::dlss::editor_cut_frame(bind.frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(data: &[u8; 480]) -> Words {
        std::array::from_fn(|i| u32::from_le_bytes(data[4 * i..4 * i + 4].try_into().unwrap()))
    }

    #[test]
    fn retail_geometry_and_cascade_views_at_4205() {
        let original = words(include_bytes!("camera_fixtures/main.bin"));
        let native = native(&original).unwrap();
        assert!((native[12] - 49.55).abs() < 0.01);
        assert!((native[9] + 2392.5527).abs() < 0.001);
        assert!(super::native(&words(include_bytes!("camera_fixtures/cascade.bin"))).is_none());
    }

    #[test]
    fn world_authority_rejects_local_stale_and_future_camera_samples() {
        let mut world = [
            1., 0., 0., 0., 1., 0., 0., 0., 1., -2344.8, -5857.5, 11.5, 51.28,
        ];
        let state = Decision {
            observed: Some((4400, world)),
            ..Decision::default()
        };
        assert!(state.recognizes(4401, &world));
        assert!(state.recognizes(4400 + Decision::MAX_OBSERVATION_AGE, &world));
        assert!(!state.recognizes(4399, &world));
        assert!(!state.recognizes(4400 + Decision::MAX_OBSERVATION_AGE + 1, &world));
        world[9..12].copy_from_slice(&[0., -3., 1.]);
        assert!(!state.recognizes(4400, &world));
    }

    #[test]
    fn a_look_into_the_sky_is_the_main_view_too() {
        let sky = [
            1., 0., 0., 0., 1., 0., 0., 0., 1., -2316.3, -4745.1, 30.1, 35.05,
        ];
        let mut mirror = sky;
        mirror[0] = -1.;
        mirror[8] = -1.;
        let mut state = Decision::default();
        // Nobody knows the main viewport yet, or the title makes it and draws nothing with it.
        state.saw_other(100, &sky);
        assert!(!state.follows(100));
        state.main = Some((102, sky));
        assert!(!state.follows(102));
        state.saw_other(101, &mirror);
        assert!(!state.follows(102));
        // The title's thread is some pictures ahead of the draws.
        state.saw_other(101, &sky);
        assert!(state.follows(102) && state.recognizes(102, &sky));
        // It goes on as long as both do, and no longer.
        for frame in 102..120 {
            state.main = Some((frame + 1, sky));
            state.saw_other(frame, &sky);
            assert!(state.follows(frame + 1), "{frame}");
        }
        state.saw_other(130, &sky);
        assert!(!state.follows(130));
        // Where the world's own meshes are in sight, they alone say it.
        let mut state = Decision {
            observed: Some((200, mirror)),
            main: Some((200, sky)),
            ..Decision::default()
        };
        state.saw_other(201, &sky);
        assert_eq!(state.observed, Some((200, mirror)));
    }

    #[test]
    fn a_reader_of_the_titles_constants_gets_the_moved_camera_of_its_frame_alone() {
        let bytes = *include_bytes!("camera_fixtures/main.bin");
        let original = words(&bytes);
        let base = native(&original).unwrap();
        let mut moved = base;
        moved[9] += 5.;
        let output = rewrite(&original, &base, &moved, &moved).unwrap();
        let mut frame = Frame {
            epoch: 1,
            id: 7801,
            original,
            output: Some(output),
            pose: Some(moved),
            base,
            prev_motion: None,
            exit_settle: false,
            geometry_seen: true,
            ahead_seen: false,
        };
        assert_eq!(words(&frame.given(7801, &bytes).unwrap()), output);
        assert!(frame.given(7802, &bytes).is_none(), "another frame's");
        let mut other = bytes;
        other[200] ^= 1;
        assert!(frame.given(7801, &other).is_none(), "another view's");
        frame.output = None;
        assert!(frame.given(7801, &bytes).is_none(), "the title's own camera");
    }

    #[test]
    fn temporal_cut_rejects_history_without_changing_the_current_view() {
        let original = words(include_bytes!("camera_fixtures/main.bin"));
        let mut cut = original;
        reject_taa_history(&mut cut);
        assert_eq!(cut[..104], original[..104]);
        for point in [[0., 0., 0., 1.], [150., -480., 17., 1.]] {
            let clip = product([point; 4], matrix(&cut, 104))[0];
            assert_eq!(clip, [3., 0., 0., 1.]);
        }
    }

    fn clip(point: [f32; 3], vp: Mat) -> [f32; 4] {
        product([[point[0], point[1], point[2], 1.]; 4], vp)[0]
    }

    // fable-freecam-script-phases-h: 'move 3 -2 1 12' from the frozen title
    // camera. The title renders world geometry relative to the edited camera;
    // hair strand transforms stay relative to the title's own camera.
    fn moved_title_scene() -> (Words, ViewPose, ViewPose, Words) {
        let original = words(include_bytes!("camera_fixtures/main.bin"));
        let title = native(&original).unwrap();
        let (sin, cos) = 12f32.to_radians().sin_cos();
        let mut edited = title;
        for axis in 0..3 {
            let [x, y] = [title[axis * 3], title[axis * 3 + 1]];
            edited[axis * 3] = x * cos - y * sin;
            edited[axis * 3 + 1] = x * sin + y * cos;
        }
        for (k, d) in [3., -2., 1.].into_iter().enumerate() {
            edited[9 + k] += d;
        }
        // The title builds the frame from the edited camera: zero view
        // translation and the edited position in +0xc0 and +0xd0.
        let mut received = rewrite(&original, &edited, &edited, &edited).unwrap();
        for k in 0..3 {
            received[48 + k] = (-edited[9 + k]).to_bits();
        }
        received[52..56].copy_from_slice(&pack_origin(&edited).unwrap());
        (original, title, edited, received)
    }

    #[test]
    fn hair_strands_land_with_world_geometry_after_the_title_receives_the_edit() {
        let (_, title, edited, received) = moved_title_scene();
        assert!(super::received(&native(&received).unwrap(), &edited));
        let hair = hair_rewrite(&received, &title, &edited, &edited).unwrap();
        // Projection, jitter and +0xcc stay; +0xc0/+0xd0 hold the title origin.
        assert_eq!(hair[51], received[51]);
        assert_eq!(matrix(&hair, 16), matrix(&received, 16));
        let mut ghost = 0f32;
        // Points a few metres around the character, as offsets from the title camera.
        for near in [[0.5f32, 4., -1.], [-2., 9., 0.3], [6., -3., 2.]] {
            let strand: [f32; 3] = near;
            let geometry = std::array::from_fn(|k| near[k] + (title[9 + k] - edited[9 + k]));
            let want = clip(geometry, matrix(&received, 88));
            let got = clip(strand, matrix(&hair, 88));
            for c in 0..4 {
                assert!((want[c] - got[c]).abs() < 1e-2, "{want:?} {got:?}");
            }
            // Without the hair copy the strands keep the title camera's place.
            let before = clip(strand, matrix(&received, 88));
            ghost = ghost.max((before[0] / before[3] - want[0] / want[3]).abs());
            let prev_want = clip(geometry, matrix(&received, 104));
            let prev_got = clip(strand, matrix(&hair, 104));
            for c in 0..4 {
                assert!((prev_want[c] - prev_got[c]).abs() < 1e-2);
            }
        }
        assert!(ghost > 0.1);
        // The inverse places the camera at the edited pose in strand space.
        let inv = matrix(&hair, 32);
        for k in 0..3 {
            assert!((inv[3][k] - (edited[9 + k] - title[9 + k])).abs() < 1e-4);
        }
    }

    // Exact arithmetic of VS_HairStrandGeometry_5c1bc890 (e38865315b050ed9)
    // lines 716-765 & 991-998: shifts a main-camera-relative strand point into
    // local-light space using cb_main[+0xd0] and cb_light[+0x190].
    fn local_shadow_pos(strand: [f32; 3], cb_main: &Words, light_origin: [f32; 3]) -> [f32; 3] {
        let rx = f32::from_bits(cb_main[52]);
        let ry = f32::from_bits(cb_main[53]);
        let rz = f32::from_bits(cb_main[54]);
        let cells = cb_main[55];
        let cx = (cells as i16) as f32;
        let cy = ((cells >> 16) as i16) as f32;
        let tx = (light_origin[0] * 0.03125).trunc();
        let ty = (light_origin[1] * 0.03125).trunc();
        let out_x = -32. * (tx - cx) + (32. * tx + ((rx + strand[0]) - light_origin[0]));
        let out_y = -32. * (ty - cy) + (32. * ty + ((ry + strand[1]) - light_origin[1]));
        let out_z = strand[2] - (light_origin[2] - rz);
        [out_x, out_y, out_z]
    }

    #[test]
    fn hair_local_shadow_and_ped_mask_recover_world_position_through_title_origin() {
        let (_, title, edited, received) = moved_title_scene();
        let hair = hair_rewrite(&received, &title, &edited, &edited).unwrap();
        // A nearby streetlamp / local shadow caster in world coordinates.
        let light = [title[9] + 5.5, title[10] - 8.25, title[11] + 4.0];
        for strand in [[0.5f32, 4., -1.], [-2., 9., 0.3], [6., -3., 2.]] {
            let world: [f32; 3] = std::array::from_fn(|k| title[9 + k] + strand[k]);
            let want: [f32; 3] = std::array::from_fn(|k| world[k] - light[k]);
            let got = local_shadow_pos(strand, &hair, light);
            let before = local_shadow_pos(strand, &received, light);
            for k in 0..3 {
                assert!((got[k] - want[k]).abs() < 1e-4, "{got:?} {want:?}");
            }
            let err_before = (0..3)
                .map(|k| (before[k] - want[k]).powi(2))
                .sum::<f32>()
                .sqrt();
            // Without the title origin, the local shadow shifts by ||(3,-2,1)|| = 3.74 m.
            assert!((err_before - 14f32.sqrt()).abs() < 1e-3, "{err_before}");
            // PS_SmhPedEntityMask (316642a2) recovers world Z as TEXCOORD4.z - cb[+0xc0].z.
            let world_z_got = strand[2] - f32::from_bits(hair[50]);
            let world_z_before = strand[2] - f32::from_bits(received[50]);
            assert!((world_z_got - world[2]).abs() < 1e-4);
            assert!((world_z_before - world[2] - 1.0).abs() < 1e-4);
        }
        // Out-of-range world coordinate fails pack_origin cleanly.
        let mut outside = title;
        outside[9] = 1_048_576.;
        assert!(pack_origin(&outside).is_none());
        assert!(hair_rewrite(&received, &outside, &edited, &edited).is_none());
    }

    #[test]
    fn hair_copy_needs_a_received_title_edit_in_this_interval() {
        let (_, title, edited, _) = moved_title_scene();
        let state = Decision {
            epoch: 7,
            frame: 4451,
            edited: Some((edited, false)),
            published: Some(edited),
            published_frame: 4451,
            title_native: Some((4451, title)),
            ..Decision::default()
        };
        assert_eq!(state.hair_frame(&edited), Some((title, edited)));
        // Constants fallback: the frame still holds the title's pose, and the
        // ordinary rewrite already moves world and hair together.
        assert_eq!(state.hair_frame(&title), None);
        // The title draws on with a view built long ago: the strands stay on.
        let older = Decision {
            published_frame: 4451 - Decision::MAX_OBSERVATION_AGE - 1,
            title_native: Some((4451 - Decision::MAX_OBSERVATION_AGE - 1, title)),
            ..state
        };
        assert_eq!(older.hair_frame(&edited), Some((title, edited)));
        let restored = Decision {
            edited: None,
            ..state
        };
        assert_eq!(restored.hair_frame(&edited), None);
        let unpublished = Decision {
            published: None,
            ..state
        };
        assert_eq!(unpublished.hair_frame(&edited), None);
    }

    #[test]
    fn hair_programs_cover_strands_local_shadow_vishair_and_exclude_deferred_receivers() {
        for h in [
            0x1df91ec81a678fd0,
            0xae6c164eea5aa84b,
            0x43cfb5b69105e332,
            0xf9f378aa4d487320,
            0x643101624bd14159,
            0xe38865315b050ed9,
            0xb6df66af105d8b2d,
            0xedc43d3e658a4b9d,
            0x316642a29f9cd8b4,
        ] {
            assert!(hair_strand(h), "expected hair_strand({h:#x})");
        }
        // Deferred screen-space shadow receivers (CS_ShadowRenderTiledMiscHair*,
        // PS_ShadowRender*_HAIR*, CS_GenerateShadowMasks*), world mesh VS, and
        // local-space strand generation must stay on the edited camera.
        for h in [
            0x240cb516c1af0bc3,
            0x1d44a723bdebbf27,
            0xb4b0427232707598,
            0xabd7a22106898c66,
            0x6bd53ecf467637c6,
            0xfd2805573aefa442,
            0x78b4d3bd707e20cc,
            0x8ec2c9086ca763e4,
            0xb34b1133cb5eea06,
            0x5c5db2d5e56c6865,
            0x36c47ce4df7d6904,
            0x400f9f493e7bf3b8,
            0x0a5ecfee6b79e13b,
            0x2889c21328c69e58,
            0xfd08d25a8c755b78,
            0x72f552f4553fb5f9,
        ] {
            assert!(!hair_strand(h), "unexpected hair_strand({h:#x})");
        }
        // Cascade shadow CBV (used by 643101624bd14159) is orthographic, so
        // native() returns None and hair_words never alters cascade passes.
        assert!(native(&words(include_bytes!("camera_fixtures/cascade.bin"))).is_none());
    }

    #[test]
    fn edited_view_has_inverse_and_history_relative_to_this_frames_native_origin() {
        let original = words(include_bytes!("camera_fixtures/main.bin"));
        let base = native(&original).unwrap();
        let mut now = [
            1.,
            0.,
            0.,
            0.,
            1.,
            0.,
            0.,
            0.,
            1.,
            base[9] + 4.,
            base[10] - 2.,
            base[11] + 1.,
            82.,
        ];
        let mut prev = now;
        prev[9] -= 0.5;
        prev[12] = 60.;
        let output = rewrite(&original, &base, &now, &prev).unwrap();
        assert_eq!(&output[48..56], &original[48..56]);
        let v = matrix(&output, 0);
        assert_eq!(v[3], [-4., 2., -1., 1.]);
        let identity = product(v, matrix(&output, 32));
        for i in 0..4 {
            for j in 0..4 {
                assert!(close(identity[i][j], if i == j { 1. } else { 0. }));
            }
        }
        assert_eq!(matrix(&output, 56)[3], [-3.5, 2., -1., 1.]);
        assert_eq!(matrix(&output, 88), product(v, matrix(&output, 16)));
        assert_eq!(
            matrix(&output, 104),
            product(matrix(&output, 56), matrix(&output, 72))
        );
        assert_eq!(matrix(&output, 16)[2], matrix(&original, 16)[2]);
        assert_eq!(matrix(&output, 72)[2], matrix(&original, 72)[2]);
        assert!(matrix(&output, 16)[1][1] < matrix(&output, 72)[1][1]);
        now[3] = f32::NAN;
        assert!(rewrite(&original, &base, &now, &prev).is_none());
    }

    #[test]
    fn title_active_history_bypass_requires_published_and_received_moved_camera() {
        let (_, title, edited, _) = moved_title_scene();
        let state = Decision {
            epoch: 3,
            frame: 7500,
            edited: Some((edited, true)),
            published: Some(edited),
            published_frame: 7500,
            title_native: Some((7500, title)),
            ..Decision::default()
        };
        assert!(state.title_active(7500, &edited));
        // Constants fallback (title still sees native pose): must NOT activate.
        assert!(!state.title_active(7500, &title));
        // Stale frame, cleared edit, or unpublished pose: must NOT activate.
        assert!(!state.title_active(7501, &edited));
        assert!(!Decision { edited: None, ..state }.title_active(7500, &edited));
        assert!(!Decision { published: None, ..state }.title_active(7500, &edited));
        assert!(
            !Decision {
                published_frame: 7500 - Decision::MAX_OBSERVATION_AGE - 1,
                ..state
            }
            .title_active(7500, &edited)
        );
    }

    fn looking_north(at: [f32; 3], fov: f32) -> ViewPose {
        [1., 0., 0., 0., 0., 1., 0., -1., 0., at[0], at[1], at[2], fov]
    }

    // The title's own script camera stands where the editor's stood a tick ago.
    #[test]
    fn the_titles_script_camera_follows_and_its_leaving_is_one_cut() {
        let at = |x: f32| looking_north([x, -190., 3.], 50.);
        let mut state = Decision {
            frame: 100,
            edited: Some((at(1.1), false)),
            observed: Some((99, at(-40.))),
            ..Decision::default()
        };
        state.publish(100, at(1.0), at(1.1));
        // A record of that camera is the main view's; one that has the editor's place already
        // is left as it is, and so is another view.
        assert!(!state.recognizes(100, &at(1.0)));
        assert!(state.is_titles_camera_now(100, &at(1.0)));
        assert!(!state.is_titles_camera_now(100, &at(1.1)));
        assert!(!state.is_titles_camera_now(100, &at(1.05)));
        assert!(!state.is_titles_camera_now(100 + Decision::MAX_OBSERVATION_AGE + 1, &at(1.0)));
        // The editor's camera is off, the title's stands there for two pictures more.
        state.edited = None;
        state.left = Some((101, at(1.1)));
        assert!(!state.is_titles_camera_now(101, &at(1.0)));
        assert!(!state.came_back(101, &at(1.1)));
        assert!(!state.came_back(102, &at(1.1)));
        assert!(state.came_back(103, &at(-40.)));
        assert!(!state.came_back(104, &at(-80.)));
        // Long after it, a jump is the title's own affair.
        state.left = Some((101, at(1.1)));
        assert!(!state.came_back(500, &at(-40.)));
    }

    // The title's own camera in the run of 26 Dec 2026 (steps-run.log): where it stood
    // in the pictures it was drawn with while the editor's camera was on. It wandered
    // (5178 to 5227), and cut (5239, 5298, 5358, 5417, 5476).
    const TITLES_OWN: [(u64, [f32; 3]); 10] = [
        (5177, [-2413.394, -5660.7007, 7.9981394]),
        (5199, [-2413.2253, -5660.953, 7.9974756]),
        (5213, [-2413.0684, -5661.189, 7.9968166]),
        (5227, [-2412.913, -5661.4224, 7.996346]),
        (5239, [-2414.421, -5661.4985, 4.1188374]),
        (5298, [-2400.122, -5663.4834, 3.877988]),
        (5334, [-2400.1716, -5663.449, 3.8848681]),
        (5358, [-2414.9648, -5664.0063, 4.349709]),
        (5417, [-2409.66, -5656.928, 7.774407]),
        (5476, [-2413.683, -5671.322, 3.9718866]),
    ];

    #[test]
    fn the_wandering_and_cutting_title_camera_of_the_log_never_gets_into_a_picture() {
        let edited = looking_north([-2391.422, -5662.6367, 3.7881794], 60.);
        // The title's view of one tick, and the main meshes of the picture made of it.
        let run = |keep: bool| {
            let first = looking_north(TITLES_OWN[0].1, 50.);
            let mut state = Decision {
                frame: 5176,
                edited: Some((edited, false)),
                observed: Some((5176, first)),
                ..Decision::default()
            };
            let mut wrong = Vec::new();
            for frame in 5177..5480u64 {
                let next = TITLES_OWN.partition_point(|&(at, _)| at <= frame);
                let own = looking_north(TITLES_OWN[next - 1].1, 50.);
                state.frame = frame;
                let taken = if keep {
                    state.follows(frame)
                } else {
                    state.recognizes(frame, &own)
                };
                let built = if taken {
                    state.publish(frame, own, edited);
                    edited
                } else {
                    own
                };
                if state.built_elsewhere(frame, &built) {
                    wrong.push(frame);
                }
                state.saw_mesh(frame, built);
                // The strands of every picture built with the edit are put beside its world.
                if taken {
                    assert_eq!(state.hair_frame(&built), Some((own, edited)), "{frame}");
                }
            }
            wrong
        };
        // The old likeness test loses one picture wherever the title's camera went on
        // by more than 0.25 m, and those are the frames of the log.
        assert_eq!(run(false), [5199, 5227, 5239, 5298, 5358, 5417, 5476]);
        assert_eq!(run(true), [0u64; 0]);
    }

    #[test]
    fn a_picture_of_another_camera_is_known_for_one_and_a_late_one_of_ours_is_not() {
        let own = looking_north([-2413.394, -5660.7007, 7.9981394], 50.);
        let mut state = Decision {
            frame: 100,
            edited: None,
            observed: Some((100, own)),
            ..Decision::default()
        };
        assert!(!state.built_elsewhere(100, &own), "no editor camera");
        // Every picture another pose, half a metre on: the title may be some behind.
        let at = |i: u64| looking_north([-2391. + 0.5 * i as f32, -5662., 4.], 60.);
        for i in 0..5 {
            state.edited = Some((at(i), false));
            state.publish(101 + i, own, at(i));
        }
        for i in 0..5 {
            assert!(!state.built_elsewhere(105, &at(i)), "{i} was given");
        }
        assert!(state.built_elsewhere(105, &own));
        // A cut: the picture still built from the old place is not shown.
        let there = looking_north([-2350., -5600., 9.], 40.);
        state.jumped(110);
        state.edited = Some((there, false));
        assert!(state.built_elsewhere(110, &at(4)));
        state.publish(110, own, there);
        assert!(state.built_elsewhere(111, &at(4)));
        assert!(!state.built_elsewhere(111, &there));
        // A move that jumps in every picture is no cut and is shown.
        for frame in 116..120 {
            state.jumped(frame);
        }
        assert_eq!(state.cut_at, 116);
        // Beside the frame's own constants only the title's main view counts.
        assert!(state.is_main(&own) && state.is_main(&there));
        assert!(!state.is_main(&looking_north([-2413., -5640., -7.], 50.)));
    }

    // The export of 26 Dec 2026: the film's camera steps on once its picture is taken,
    // and the meshes of a picture often ask before the title does (`meshes_first`).
    // Gives of each picture shown: the pose asked for and the one it is drawn with.
    fn film(waits: bool, meshes_first: impl Fn(u64) -> bool) -> Vec<(ViewPose, ViewPose)> {
        let own = looking_north([-764.5, -192.4, 3.4], 50.);
        let at = |i: u64| looking_north([-761. + 0.09 * i as f32, -190., 2.6], 50.);
        let mut state = Decision { observed: Some((99, own)), ..Decision::default() };
        state.edited = Some((at(0), false));
        state.publish(99, own, at(0));
        let (mut built, mut step, mut shown) = (at(0), 0, Vec::new());
        for frame in 100..160u64 {
            let pose = at(step);
            state.asked(state.edited.map(|(p, _)| p), Some(pose));
            state.edited = Some((pose, false));
            // The title made this picture's view before the pose was new, or after.
            if !meshes_first(frame) {
                state.publish(frame, own, pose);
                built = pose;
            }
            let native = built;
            let drawn = state.drawn(frame, &native, pose);
            assert!(received(&drawn, &native), "{frame}: one camera for the whole picture");
            let held = state.waits(frame, &native);
            state.saw_mesh(frame, native);
            state.publish(frame, own, pose);
            built = pose;
            if !held {
                shown.push((pose, drawn));
            }
            if !held || !waits {
                step += 1;
            }
        }
        shown
    }

    #[test]
    fn a_film_gets_only_pictures_wholly_built_with_the_pose_it_asked_for() {
        for every in [1, 2, 3, 7] {
            let shown = film(true, |frame| frame % every == 0);
            assert!(shown.len() >= 30, "{every}: {}", shown.len());
            for (i, (asked, drawn)) in shown.iter().enumerate() {
                assert_eq!(asked, drawn, "picture {i}, meshes first at every {every}");
            }
            // No step of the way is left out or shown twice.
            assert!(shown.windows(2).all(|w| (0.08..0.1).contains(&(w[1].0[9] - w[0].0[9]))));
        }
    }

    #[test]
    fn a_flight_keeps_its_pictures_and_shows_each_as_it_was_built() {
        let shown = film(false, |_| true);
        assert_eq!(shown.len(), 59, "one alone waits");
        assert!(shown[1..].iter().all(|(asked, drawn)| drawn[9] < asked[9]));
        assert!(shown.windows(2).all(|w| w[1].1[9] > w[0].1[9]));
        // Nothing waits where the title is in time.
        assert_eq!(film(false, |_| false).len(), 60);
    }

    #[test]
    fn a_picture_behind_a_cut_or_of_the_titles_camera_is_not_taken_for_a_late_one() {
        let own = looking_north([-764.5, -192.4, 3.4], 50.);
        let from = looking_north([-761., -190., 2.6], 50.);
        let to = looking_north([-700., -150., 9.], 50.);
        let mut state = Decision { observed: Some((99, own)), ..Decision::default() };
        state.publish(99, own, from);
        state.edited = Some((to, false));
        state.jumped(100);
        assert!(state.built_elsewhere(100, &from) && !state.built_behind(100, &from));
        assert!(state.built_elsewhere(100, &own) && !state.built_behind(100, &own));
        assert_eq!(state.drawn(100, &own, to), to);
        state.publish(100, own, to);
        assert!(!state.built_behind(101, &to));
        assert_eq!(state.drawn(101, &to, to), to);
    }

    #[test]
    fn wrong_pictures_are_kept_back_but_never_for_long() {
        let mut in_row = 0;
        let mut shown = Vec::new();
        for picture in 0..20u32 {
            let (held, next) = hold(picture != 0 && picture != 15, in_row);
            in_row = next;
            if !held {
                shown.push(picture);
            }
        }
        assert_eq!(shown, [0, 9, 10, 11, 12, 13, 14, 15]);
        assert_eq!(hold(true, u32::MAX), (false, u32::MAX));
    }

    #[test]
    fn two_frame_pipelining_keeps_title_pose_and_native_baseline_stable() {
        let (_, title, edited, _) = moved_title_scene();
        // 2-frame-deep pipelining (age == 2) keeps recognizes, published_matches,
        // title_active, and hair_frame all valid without alternating to native.
        let pipelined = Decision {
            epoch: 9,
            frame: 7832,
            observed: Some((7830, title)),
            edited: Some((edited, false)),
            published: Some(edited),
            published_frame: 7830,
            title_native: Some((7830, title)),
            ..Decision::default()
        };
        assert!(pipelined.recognizes(7832, &title));
        assert!(pipelined.published_matches(7832, &edited));
        assert!(pipelined.title_active(7832, &edited));
        assert_eq!(pipelined.hair_frame(&edited), Some((title, edited)));
        // Past MAX_OBSERVATION_AGE (age == 5), stale observations still expire.
        let expired_frame = 7830 + Decision::MAX_OBSERVATION_AGE + 1;
        assert!(!pipelined.recognizes(expired_frame, &title));
        assert!(!pipelined.published_matches(expired_frame, &edited));

        // Even when a delayed Mesh sample arrives with the already-edited pose after
        // published_frame aged out (`was_published == false`), decision() preserves
        // the native `observed` baseline instead of overwriting it with `edited`.
        {
            let mut state = DECISION.lock().unwrap_or_else(|e| e.into_inner());
            *state = Decision {
                epoch: 999_001,
                frame: 7830,
                observed: Some((7830, title)),
                edited: Some((edited, false)),
                published: Some(edited),
                published_frame: 7830,
                title_native: Some((7830, title)),
                ..Decision::default()
            };
        }
        let stale_frame = 7830 + Decision::MAX_OBSERVATION_AGE + 2;
        let _ = decision(stale_frame, 999_001, edited, Sample::Mesh);
        {
            let mut state = DECISION.lock().unwrap_or_else(|e| e.into_inner());
            assert_eq!(state.observed, Some((stale_frame, title)));
            assert!(state.recognizes(stale_frame, &title));
            assert!(!state.recognizes(stale_frame, &edited));
            *state = Decision::default();
        }
    }

    #[test]
    fn temporal_resolve_slots_match_dxil_proven_shaders_and_exclude_clamped_or_non_temporal_passes()
    {
        for (h, slot, idx) in [
            (0x81c535cf85fd9fd5, 1, 18),
            (0x4031c6c05fa7ec48, 1, 18),
            (0x3c9d23fa83d63d43, 1, 18),
            (0x6547aeeef562cc81, 1, 20),
            (0x0ffd3b911e35e7d0, 1, 20),
            (0x34992f2b65a789a5, 1, 20),
            (0xcdaa46da629ca631, 1, 20),
            (0x71883e40620a567a, 1, 19),
            (0x068786c4b7e04851, 1, 12),
            (0x1069ceb574bc92ca, 1, 12),
            (0x780546beec578f2c, 1, 12),
            (0x441c0b3940ddfa2d, 1, 12),
            (0x8c8c2931614f0d21, 0, 5),
            (0x5c79138e77a33090, 1, 12),
            (0x0dec87e3f4dc77a5, 1, 12),
            (0xc7fd991b910dc7fe, 1, 13),
            (0x9e27bded35fe7c33, 1, 10),
        ] {
            assert_eq!(temporal_resolve_slot(h), Some((slot, idx)), "hash {h:#x}");
            assert!(!hair_strand(h), "temporal shader {h:#x} must not overlap hair_strand");
        }
        // Excluded by negative DXIL proof (CS_TAA2_Resolve*, CS_ScreenProbes_TemporalResolve*,
        // PS_VelocityFill, cable mesh VS, world mesh VS).
        for h in [
            0xdf11dcd012cd7382,
            0x22f4971293b8fdcc,
            0x2fc5d11ece80c884,
            0x34fb51b8a0312e82,
            0x5053352ac4370ca1,
            0x2bed88a03a2f5558,
            0xcf76630573822d04,
            0x3b4f6eb5edb79848,
            0x9ab96b7a002d6ac8,
            0x38ad582f523fd7cf,
            0xadc5c689b0552cc2,
        ] {
            assert_eq!(temporal_resolve_slot(h), None, "unexpected temporal_resolve_slot({h:#x})");
        }
        // Verify reject_taa_history satisfies both NDC-bounds (|ndc.x| > 1) and
        // UV-bounds (u > 1) rejection tests used across all 19 temporal shaders.
        let original = words(include_bytes!("camera_fixtures/main.bin"));
        let mut rejected = original;
        reject_taa_history(&mut rejected);
        let clip = clip([12.5, -44.0, 3.25], matrix(&rejected, 104));
        let ndc_x = clip[0] / clip[3];
        let prev_u = ndc_x * 0.5 + 0.5;
        assert!(ndc_x.abs() > 1.0 && prev_u > 1.0);
        assert_eq!(rejected[..104], original[..104]);
    }

    #[test]
    fn temporal_history_rejection_runs_only_on_cuts_never_on_still_or_orbit_frames() {
        // Stationary / smoothly orbiting frame (cut_frame = false): NEVER reject
        // history on either TITLE_CAMERA=1 or constants fallback.
        assert!(!should_reject_temporal_history(true, false, true, false, true));
        assert!(!should_reject_temporal_history(true, true, true, false, true));
        assert!(!should_reject_temporal_history(true, true, false, false, true));
        // Real cut frame (cut_frame = true): reject on all 19 temporal shaders
        // when TITLE_CAMERA=1 and main-view perspective CBV, and on TAA mask
        // shaders on constants fallback.
        assert!(should_reject_temporal_history(true, false, true, true, true));
        assert!(should_reject_temporal_history(true, true, true, true, true));
        assert!(should_reject_temporal_history(true, true, false, true, true));
        // Non-main-view (e.g. ortho shadow CBV) on TITLE_CAMERA=1 without fallback mask: excluded.
        assert!(!should_reject_temporal_history(true, false, true, true, false));
        // Non-temporal shaders: never rejected.
        assert!(!should_reject_temporal_history(false, false, true, true, true));
    }

    #[test]
    fn smooth_orbit_keeps_hair_aligned_and_projects_prev_edited_motion_accurately() {
        let (_, title, prev_edited, received_prev) = moved_title_scene();
        let mut curr_edited = prev_edited;
        curr_edited[9] += 0.15;
        curr_edited[10] -= 0.10;
        curr_edited[11] += 0.05;
        // 1-frame-pipelined orbit: title CBV holds `prev_edited` while editor now
        // requests `curr_edited` (> 5 mm away). `prev_published` keeps hair_frame active.
        let orbit_state = Decision {
            epoch: 11,
            frame: 7900,
            observed: Some((7899, title)),
            edited: Some((curr_edited, false)),
            published: Some(curr_edited),
            published_frame: 7900,
            prev_published: Some(prev_edited),
            prev_published_frame: 7899,
            title_native: Some((7899, title)),
            ..Decision::default()
        };
        assert!(orbit_state.title_active(7900, &prev_edited));
        assert_eq!(
            orbit_state.hair_frame(&prev_edited),
            Some((title, curr_edited))
        );
        // World geometry rewrite and hair_rewrite must agree on BOTH current VP (+0x160)
        // and previous VP (+0x1a0) for any world point during the orbit.
        let world_cb = rewrite(&received_prev, &prev_edited, &curr_edited, &prev_edited).unwrap();
        let hair_cb = hair_rewrite(&received_prev, &title, &curr_edited, &prev_edited).unwrap();
        // Jitter rows in P and prevP stay untouched from the title's CBV.
        assert_eq!(matrix(&world_cb, 16)[2], matrix(&received_prev, 16)[2]);
        assert_eq!(matrix(&world_cb, 72)[2], matrix(&received_prev, 72)[2]);
        assert_eq!(matrix(&hair_cb, 16)[2], matrix(&received_prev, 16)[2]);
        assert_eq!(matrix(&hair_cb, 72)[2], matrix(&received_prev, 72)[2]);
        for strand in [[0.5f32, 4.0, -1.0], [-2.0, 9.0, 0.3], [6.0, -3.0, 2.0]] {
            let geom: [f32; 3] =
                std::array::from_fn(|k| strand[k] + (title[9 + k] - prev_edited[9 + k]));
            let curr_w = clip(geom, matrix(&world_cb, 88));
            let curr_h = clip(strand, matrix(&hair_cb, 88));
            let prev_w = clip(geom, matrix(&world_cb, 104));
            let prev_h = clip(strand, matrix(&hair_cb, 104));
            for c in 0..4 {
                assert!((curr_w[c] - curr_h[c]).abs() < 1e-2, "curr {curr_w:?} vs {curr_h:?}");
                assert!((prev_w[c] - prev_h[c]).abs() < 1e-2, "prev {prev_w:?} vs {prev_h:?}");
            }
            // Verify non-zero camera motion between prev and curr during the orbit.
            let dx = (curr_w[0] / curr_w[3] - prev_w[0] / prev_w[3]).abs();
            let dy = (curr_w[1] / curr_w[3] - prev_w[1] / prev_w[3]).abs();
            assert!(dx + dy > 1e-3, "expected non-zero orbit motion, got dx={dx} dy={dy}");
        }
    }
}
