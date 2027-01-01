//! What rough things reflect of the sky without rays, by what lies over each of them ([`LOCAL_COVER`]; `docs/PC_RENDER.md`, "Light without rays").
//!
//! The engine's probes have the sky's light under a roof, a bridge or a house on stilts as in the open, and metal, paint and sand there reflected it: a ladder
//! under a house glowed white. [`super::estimate`] holds that down in rooms, by one number for the whole picture, and that number went by where one looked.
//! Here each place is asked. `shaders/estimate_cover.hlsl` notes in blocks of half a metre, which stay where they are in the world, what the picture shows
//! that is solid, and looks from each of the estimate's 160x90 points up through them, to four sides and above. What is found goes over what the engine's
//! gather has left, behind `hold_shine`: as much of the sky's light as is covered becomes the light around, and never all of it. What was never seen counts
//! as open.
//!
//! The programs stand in this one (no shader pack has them, and nobody waits for a new one). Their files are empty until somebody compiles them.
use std::sync::OnceLock;
use std::time::Instant;

use super::estimate::{barrier, compute_pso};
use super::*;
use crate::engine::parts::{LOCAL_COVER, ROOM_SHINE};
use crate::render::generate;
use crate::render::rays::own_buffer;

const CODE: [&[u8]; 5] = [
    include_bytes!("../../shaders/estimate_cover_sweep.dxil"),
    include_bytes!("../../shaders/estimate_cover_see_through.dxil"),
    include_bytes!("../../shaders/estimate_cover_see_solid.dxil"),
    include_bytes!("../../shaders/estimate_cover_look_up.dxil"),
    include_bytes!("../../shaders/estimate_cover_hold_cover.dxil"),
];
/// What each is called where the card's time goes by names.
const NAMES: [&str; 5] = ["local cover: sweep", "local cover: see through", "local cover: see solid", "local cover: look up", "local cover: hold"];
/// The last of them; the others run once in front of it.
const HOLD: usize = 4;
/// The columns are swept eight by eight, the points too.
const GROUPS: [[u32; 2]; 4] = [[16, 16], [20, 12], [20, 12], [20, 12]];
/// 128x128 columns and twice the points, 16 bytes each (`kept` in the shader).
const KEPT_BYTES: u64 = (128 * 128 + 2 * 160 * 90) * 16;
/// Half its height at a distance of one, as the estimate takes every camera to see (`tan_y` in `shaders/estimate.hlsl`).
const TAN_Y: f32 = 0.45;
/// How long it takes for about two thirds of a change to be seen (seconds).
const SETTLES: f32 = 0.3;
/// A camera that moved farther in a frame (metres), turned by more than 60 degrees, or was not here for so long (seconds) looks at something new.
const JUMP: f32 = 4.0;
const TURN: f32 = 0.5;
const PAUSE: f32 = 0.5;

/// Whether this is there: only without rays, only beside [`ROOM_SHINE`], which has the probes' light looked at, and only with its programs.
fn holds(rays: bool) -> bool {
    if rays || !LOCAL_COVER.wanted() || !ROOM_SHINE.wanted() {
        return false;
    }
    if CODE.iter().any(|code| code.is_empty()) {
        LOCAL_COVER.is_not("shaders/estimate_cover_*.dxil were never compiled");
        return false;
    }
    LOCAL_COVER.is_there("what rough things reflect of the sky goes by what lies over each of them");
    true
}

struct Made {
    signature: ID3D12RootSignature,
    programs: Vec<ID3D12PipelineState>,
    kept: ID3D12Resource,
}

impl Made {
    fn new(device: &ID3D12Device) -> Result<Made, String> {
        // SAFETY: plain creation; a program of ours, whose root signature stands in it.
        let signature: ID3D12RootSignature = unsafe { device.CreateRootSignature(0, CODE[0]) }.map_err(err("the local cover's root signature"))?;
        let programs = CODE.iter().map(|code| compute_pso(device, &signature, code)).collect::<Result<Vec<_>, _>>()?;
        // (New memory of the card's is nought: no column has anything in it.)
        Ok(Made { signature, programs, kept: own_buffer(device, KEPT_BYTES)? })
    }
}

/// A camera: its axes (right, up, back) and its place in the world, and how much wider it sees than [`TAN_Y`].
#[derive(Clone, Copy, Debug, PartialEq)]
struct Eye {
    rows: [[f32; 3]; 4],
    wider: f32,
}

impl Eye {
    /// None: the numbers are no camera's.
    fn of(matrix: &[[f32; 4]; 4], degrees: f32) -> Option<Eye> {
        let rows = matrix.map(|[x, y, z, _]| [x, y, z]);
        let wider = (degrees.to_radians() / 2.0).tan() / TAN_Y;
        let sound = rows.iter().flatten().all(|v| v.is_finite()) && rows[..3].iter().all(|&axis| (dot(axis, axis) - 1.0).abs() < 0.02);
        (sound && degrees > 0.5 && degrees < 170.0).then_some(Eye { rows, wider })
    }

    /// Whether the picture goes on from the one that `was` saw.
    fn goes_on(&self, was: &Eye) -> bool {
        let moved: [f32; 3] = std::array::from_fn(|i| self.rows[3][i] - was.rows[3][i]);
        dot(moved, moved) < JUMP * JUMP && dot(self.rows[2], was.rows[2]) > TURN
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// What was there when this ran last.
#[derive(Clone, Copy)]
struct Last {
    eye: Eye,
    at: Instant,
    /// How many times since it began anew, and how many at all.
    since: u32,
    count: u32,
}

/// The share of this frame in what is kept: by seconds, so as fast at 30 frames a second as at 120, and behind a cut each of the first frames counts as
/// much as the others.
fn share(seconds: f32, since: u32) -> f32 {
    (1.0 - (-seconds.max(0.0) / SETTLES).exp()).max(1.0 / (since as f32 + 1.0)).min(1.0)
}

/// The constants behind the estimate's own (`Eye` in the shader), and what is to be kept for the next.
fn next(eye: Eye, now: Instant, last: Option<Last>) -> ([[f32; 4]; 8], Last) {
    let seconds = last.map_or(f32::INFINITY, |l| now.saturating_duration_since(l.at).as_secs_f32());
    let before = last.filter(|l| seconds < PAUSE && eye.goes_on(&l.eye));
    let since = before.map_or(0, |l| l.since.saturating_add(1));
    let count = last.map_or(0, |l| l.count.wrapping_add(1));
    let was = before.map_or(eye, |l| l.eye);
    // (By the golden section: 64 frames lie evenly over the range.)
    let round = ((count % 64) as f32 * 0.618_034).fract();
    let row = |of: &Eye, i: usize, more: f32| [of.rows[i][0], of.rows[i][1], of.rows[i][2], more];
    let words = [
        row(&eye, 0, eye.wider),
        row(&eye, 1, if before.is_some() { share(seconds, since) } else { 1.0 }),
        row(&eye, 2, round),
        row(&eye, 3, (count & 1) as f32),
        row(&was, 0, was.wider),
        row(&was, 1, 0.0),
        row(&was, 2, 0.0),
        row(&was, 3, 0.0),
    ];
    (words, Last { eye, at: now, since, count })
}

/// What the renderer keeps for it.
pub(super) struct Cover {
    there: bool,
    made: OnceLock<Option<Made>>,
    last: Mutex<Option<Last>>,
}

impl Cover {
    pub(super) fn new(rays: bool) -> Cover {
        Cover { there: holds(rays), made: OnceLock::new(), last: Mutex::new(None) }
    }

    /// Whether it does what it is for just now.
    pub(super) fn works(&self) -> bool {
        self.there && LOCAL_COVER.works() && !matches!(self.made.get(), Some(None))
    }
}

impl Recorder {
    /// Behind `hold_shine`: the pictures at the slots `shines` are what is reflected of the probes' light, of the depth's `size`.
    ///
    /// # Safety
    /// As `follow` of [`super::estimate`]: the engine's program has just used what the slots show, in the layouts these programs need.
    pub(in crate::render) unsafe fn hold_cover(&mut self, list: &ID3D12GraphicsCommandList7, depth: u32, shines: &[u32], size: [u32; 2]) {
        let r = self.shared();
        let Some(estimates) = self.passes() else { return };
        let make = || Made::new(&r.device).inspect_err(|e| tracing::warn!("local cover: none: {e}")).ok();
        let (Some(made), Some(&first)) = (r.estimate.cover.made.get_or_init(make).as_ref(), shines.first()) else { return };
        let Some(eye) = generate::camera().and_then(|c| Eye::of(&c.matrix, c.degrees)) else {
            return r.why("local cover: the engine's camera is not found");
        };
        let words = {
            let mut last = r.estimate.cover.last.lock().unwrap_or_else(|e| e.into_inner());
            let (words, now) = next(eye, Instant::now(), *last);
            *last = Some(now);
            words
        };
        let set = [0, 0, size[0], size[1], 0, 0];
        let [cells, points] = estimates.kept();
        // SAFETY: a list with the views' heap; what the slots show is in place, by the caller; buffers and programs that live as long as the renderer.
        unsafe {
            barrier(list, true);
            list.SetComputeRootSignature(&made.signature);
            list.SetComputeRoot32BitConstants(0, set.len() as u32, set.as_ptr().cast(), 0);
            list.SetComputeRootDescriptorTable(1, r.views.card(depth));
            list.SetComputeRootDescriptorTable(2, r.views.card(first));
            list.SetComputeRootUnorderedAccessView(3, cells.GetGPUVirtualAddress());
            list.SetComputeRootUnorderedAccessView(4, points.GetGPUVirtualAddress());
            list.SetComputeRoot32BitConstants(5, 32, words.as_ptr().cast(), 0);
            list.SetComputeRootUnorderedAccessView(6, made.kept.GetGPUVirtualAddress());
            let once = GROUPS.iter().enumerate().map(|(n, &groups)| (n, groups, first));
            let each = shines.iter().map(|&shine| (HOLD, size.map(|s| s.div_ceil(8)), shine));
            for (n, [x, y], shine) in once.chain(each) {
                // (Beside the numbers of the estimate's own parts.)
                self.timed(1 << 61 | 1 << 8 | n as u64, || format!("our own: {}", NAMES[n]));
                if n == HOLD {
                    list.SetComputeRootDescriptorTable(2, r.views.card(shine));
                }
                list.SetPipelineState(&made.programs[n]);
                list.Dispatch(x, y, 1);
                barrier(list, false);
            }
        }
        self.forget_state(1);
        self.waits_for_ours();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const LEVEL: [[f32; 4]; 4] = [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, -1.0, 0.0, 0.0], [100.0, 200.0, 3.0, 1.0]];

    fn eye() -> Eye {
        Eye::of(&LEVEL, 48.455).unwrap()
    }

    #[test]
    fn a_camera_is_one_by_its_axes() {
        assert!((eye().wider - 1.0).abs() < 1e-3);
        assert!(Eye::of(&[[0.0; 4]; 4], 50.0).is_none() && Eye::of(&LEVEL, 0.0).is_none() && Eye::of(&LEVEL, f32::NAN).is_none());
        let mut nowhere = LEVEL;
        nowhere[3][0] = f32::NAN;
        assert!(Eye::of(&nowhere, 50.0).is_none());
    }

    #[test]
    fn what_is_kept_goes_by_seconds_and_begins_anew_at_a_cut() {
        // Half a second at 30 frames a second comes to the same as at 120.
        let left = |fps: u32| (0..fps / 2).fold(1.0, |left, _| left * (1.0 - share(1.0 / fps as f32, 1000)));
        assert!((left(30) - left(120)).abs() < 0.01 && left(60) < 0.25);
        let begin = Instant::now();
        let later = |ms| begin + Duration::from_millis(ms);
        let (words, first) = next(eye(), begin, None);
        assert_eq!((words[1][3], words[3][3], first.since), (1.0, 0.0, 0));
        // (The second frame is half of two.)
        let (words, second) = next(eye(), later(16), Some(first));
        assert_eq!((words[1][3], words[3][3], second.since), (0.5, 1.0, 1));
        assert_eq!(words[7][..3], [100.0, 200.0, 3.0]);
        // Elsewhere, turned around, or away for a while: nothing of before counts, and the halves still take turns.
        let mut far = eye();
        far.rows[3][0] += 5.0;
        let mut round = eye();
        round.rows[2] = [0.0, 1.0, 0.0];
        for (eye, at) in [(far, 32), (round, 32), (eye(), 1000)] {
            let (words, third) = next(eye, later(at), Some(second));
            assert_eq!((words[1][3], words[3][3], third.since), (1.0, 0.0, 0));
        }
    }

    #[test]
    fn the_shader_has_the_same_numbers() {
        let text = include_str!("../../shaders/estimate_cover.hlsl");
        assert!(text.contains("#define SIDE 128\n") && text.contains("#define KEPT_POINTS (SIDE * SIDE * 16)"));
        assert!(text.contains("RootConstants(num32BitConstants=32, b1), UAV(u3)") && size_of::<[[f32; 4]; 8]>() == 32 * 4);
        assert!(include_str!("../../shaders/estimate.hlsl").contains("static const float tan_y = 0.45;"));
        assert!(GROUPS[0] == [128 / 8; 2] && GROUPS[1..].iter().all(|g| g[0] * 8 >= 160 && g[1] * 8 >= 90));
        // All of its programs or none.
        let there = CODE.iter().filter(|code| !code.is_empty()).count();
        assert!(there == 0 || there == CODE.len(), "{there}");
        assert_eq!(text.matches("[RootSignature(RS_COVER)]").count(), CODE.len());
    }
}
