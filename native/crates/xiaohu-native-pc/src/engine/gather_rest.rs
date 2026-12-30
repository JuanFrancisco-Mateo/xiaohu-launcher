//! The rays that gather the light around rest in the frames between the console's (`XIAOHU_NATIVE_PC_GATHER_REST=1`; off until it is measured and looked at).
//!
//! With ray tracing the title lays probes over the picture, sends rays from them, filters what they bring, gathers it for every point and mixes it with the
//! frames before. In a frame that rests none of that is recorded but the last step, and that shows only what was there, where it is now
//! (`render/gather_rest.rs`). Here it is decided which frames rest, and the title's count of these frames is kept: its rays go by that count, so frames
//! that were traced are counted one after the other as on the console, and one that rests has a number far off ([`APART`]) that nobody goes on from.
//!
//! **When not.** Beside what [`super::probe_rest`] says (under 40 frames a second, after a cut, in cutscenes): while the view turns fast enough that something
//! new comes into the picture at its edge, and in the [`SETTLES`] frames behind that, for there is no earlier light to show; and with Ray Reconstruction,
//! which wants the rays of every frame. So it saves while one stands, walks or drives straight on, and next to nothing while one looks around.
//!
//! The places in the engine and the way are taken over from another project (`native/NOTICE.md`).
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use xiaohu_native_game::hooks::Function;

use super::parts::GATHER_REST;
use super::probe_rest::{Beat, CAMERA, CAMERA_IN_USE, CAMERAS, CUT, Change, RAYS, STEPS, Step, TIME_JUMPS, Title, leads};
use crate::render::gather_rest as passes;

/// `gathers()`: what a frame's gathering goes by (push rbx; sub rsp, 20h), called once a frame right behind the light caches' update.
const GATHERS: Function = Function { rva: 0x22_A3B0, entry: &[0x53, 0x48, 0x83, 0xEC, 0x20], rip_relative: &[] };
/// The frames before are not to be used; and for how many frames more.
const REFUSED: usize = 0x6B4_DD00;
const REFUSED_FOR: usize = 0x876_A1A8;
/// The count, 5 bits of it or 16; the function adds one.
const COUNT: usize = 0x876_A124;
/// So far from the last whole frame's number is that of one at rest.
const APART: u32 = 16;

const CODE: [(usize, &[u8]); 4] = [
    (RAYS, &[0x48, 0x83, 0xEC, 0x28, 0xE8, 0x17, 0xC7, 0xD1, 0x04]),
    (CUT, &[0x80, 0x3D, 0x61, 0xBA, 0x73, 0x06, 0, 0x0F, 0x84, 0x03, 0xE7, 0xD7, 0x02, 0xB0, 0x01, 0xC3]),
    (TIME_JUMPS, &[0x8B, 0x05, 0x6A, 0x4B, 0x81, 0x05, 0x89, 0xC1, 0xF7, 0xD9, 0x0F, 0x48, 0xC8]),
    // mov r8d, 0FFFFh; mov edx, 1Fh; inc ecx.
    (0x22_A49A, &[0x41, 0xB8, 0xFF, 0xFF, 0, 0, 0xBA, 0x1F, 0, 0, 0, 0xFF, 0xC1]),
];
/// As [`super::probe_rest`]'s: the place, where the displacement stands that leads there, what the instruction has behind it.
const NAMED_AT: [(usize, usize, usize); 7] = [
    (GATHERS.rva, 0x22_99EC, 0),
    (REFUSED, 0x22_A3CF, 0),
    (REFUSED_FOR, 0x22_A3F9, 0),
    (COUNT, 0x22_A496, 0),
    (COUNT, 0x22_A4B1, 0),
    (CAMERAS, 0x22_CFFC, 0),
    (CAMERA_IN_USE, 0x22_CFF5, 0),
];

/// Of both, what the reflections lean on too: the three questions, and the camera's place.
pub(super) fn shared_code() -> [(usize, &'static [u8]); 3] {
    [CODE[0], CODE[1], CODE[2]]
}

pub(super) fn shared_names() -> [(usize, usize, usize); 2] {
    [NAMED_AT[5], NAMED_AT[6]]
}

// ---------------------------------------------------------------------------
// The title's count.
// ---------------------------------------------------------------------------

/// The number of the last frame that was traced, while frames rest.
struct Counted {
    whole: Option<u32>,
}

impl Counted {
    /// Before the title counts a frame: what its count has to be, so that a traced frame follows the last traced one.
    fn before(&mut self, count: u32, rests: bool, apart: u32) -> u32 {
        let whole = self.whole.unwrap_or(count);
        self.whole = rests.then_some(whole);
        whole.wrapping_add(if rests { apart - 1 } else { 0 })
    }
}

// ---------------------------------------------------------------------------
// The view.
// ---------------------------------------------------------------------------

/// Of a camera: its three axes and its place (right, up, back, place), and near, far, the angle in degrees and the aspect.
const STANCE: usize = 0xC0;
const LENS: usize = 0x6D0;

/// So much of the picture's half width may be new at an edge without a frame being traced for it.
const UNSEEN: f32 = 0.0025;
/// So many frames behind one with more than that are traced too: the title's mean over the frames before has come together again.
const SETTLES: u32 = 16;
/// Looked at for something near and something far (metres).
const NEAR: f32 = 5.0;
const FAR: f32 = 5000.0;
const BORDER: [[f32; 2]; 8] = [[-1.0, 0.0], [1.0, 0.0], [0.0, -1.0], [0.0, 1.0], [-1.0, -1.0], [-1.0, 1.0], [1.0, -1.0], [1.0, 1.0]];

type Axis = [f32; 3];

fn dot(a: Axis, b: Axis) -> f32 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}

#[derive(Clone, Copy)]
struct Eye {
    axes: [Axis; 3],
    place: Axis,
    half: [f32; 2],
}

impl Eye {
    /// `None`: what stands there is no camera. (Then nothing rests.)
    ///
    /// # Safety
    /// On the thread of the title's update.
    unsafe fn of(title: Title) -> Option<Eye> {
        // SAFETY: by contract; the camera in use of the title's two.
        let ([right, up, back, place], [_, _, degrees, aspect]) = unsafe {
            let camera = CAMERAS + (title.read::<u32>(CAMERA_IN_USE) & 1) as usize * CAMERA;
            (title.read::<[[f32; 4]; 4]>(camera + STANCE).map(|[x, y, z, _]| [x, y, z]), title.read::<[f32; 4]>(camera + LENS))
        };
        let axes = [right, up, back];
        let high = (0.5 * degrees).to_radians().tan();
        let stands = axes.into_iter().all(|axis| (0.98..1.02).contains(&dot(axis, axis))) && place.into_iter().all(f32::is_finite);
        let sees = (0.01..100.0).contains(&high) && (0.1..10.0).contains(&aspect);
        (stands && sees).then_some(Eye { axes, place, half: [high * aspect, high] })
    }

    /// How much of this eye's picture, at its edge and so far off, `other` did not see: 0, or the share of the picture (1: nothing of it was seen).
    fn unseen_by(&self, other: &Eye, far: f32) -> f32 {
        let unseen = |[x, y]: [f32; 2]| {
            let from_it: Axis = std::array::from_fn(|n| {
                let ray = x * self.half[0] * self.axes[0][n] + y * self.half[1] * self.axes[1][n] - self.axes[2][n];
                far * ray + self.place[n] - other.place[n]
            });
            let [across, above, behind] = other.axes.map(|axis| dot(axis, from_it));
            let edge = (across.abs() / other.half[0]).max(above.abs() / other.half[1]);
            if behind < 0.0 { (0.5 * (edge / -behind - 1.0)).clamp(0.0, 1.0) } else { 1.0 }
        };
        BORDER.into_iter().map(unseen).fold(0.0, f32::max)
    }
}

struct View {
    before: Option<Eye>,
    settles_in: u32,
}

impl View {
    const fn new() -> View {
        View { before: None, settles_in: 0 }
    }

    /// A frame with this eye: whether the view turns or has turned just now.
    fn turns(&mut self, now: Option<Eye>) -> bool {
        let before = std::mem::replace(&mut self.before, now);
        let unseen = now.zip(before).map_or(1.0, |(now, before)| {
            now.unseen_by(&before, NEAR).max(now.unseen_by(&before, FAR)).max(before.unseen_by(&now, FAR))
        });
        self.settles_in = if unseen > UNSEEN { SETTLES } else { self.settles_in.saturating_sub(1) };
        self.settles_in > 0
    }
}

// ---------------------------------------------------------------------------
// The hook.
// ---------------------------------------------------------------------------

/// What the frames before leave for the next: here, and for the reflections ([`super::mirror_rest`]), which have one of their own.
pub(super) struct State {
    beat: Beat,
    view: View,
    counted: Counted,
}

/// (Half a period behind the light caches: at 60 frames a second the two take turns.)
static STATE: Mutex<State> = Mutex::new(State::new(16_667));
static BODY: AtomicUsize = AtomicUsize::new(0);
static PLACED: OnceLock<Title> = OnceLock::new();
/// Frames since the last line, by [`Step`].
static FRAMES: [AtomicU64; STEPS] = [const { AtomicU64::new(0) }; STEPS];
/// And those in which the title does not trust the frame before, and those in which nothing of ours could show it again ([`passes::ready`]).
static WHY: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

unsafe extern "system" fn gathers() {
    if let Some(&title) = PLACED.get() {
        // SAFETY: we stand in for a function of the update's, on its thread.
        unsafe { frame(title) };
    }
    // SAFETY: what the detour left of the function this stands in for, which has no arguments.
    unsafe { std::mem::transmute::<usize, unsafe extern "system" fn()>(BODY.load(Acquire))() };
}

/// # Safety
/// On the thread of the title's update, before the title counts the frame.
unsafe fn frame(title: Title) {
    // SAFETY: by contract; the title's own data.
    let refused = unsafe { title.read::<u8>(REFUSED) != 0 || title.read::<i32>(REFUSED_FOR) > 1 };
    let ready = passes::ready();
    WHY[0].fetch_add(refused.into(), Relaxed);
    WHY[1].fetch_add((!ready).into(), Relaxed);
    // SAFETY: by contract.
    let step = unsafe { STATE.lock().unwrap_or_else(PoisonError::into_inner).frame(title, GATHER_REST.works(), refused || !ready, (COUNT, APART)) };
    passes::frame(step == Step::Rests);
    FRAMES[step as usize].fetch_add(1, Relaxed);
}

impl State {
    /// `behind_us`: see [`Beat::new`].
    pub(super) const fn new(behind_us: u64) -> State {
        State { beat: Beat::new(behind_us), view: View::new(), counted: Counted { whole: None } }
    }

    /// Whether the frame rests, and its number. `refuses`: what the title keeps of the frames before is not to be used, or nothing can rest. `count`: where the
    /// title counts, and how far off a frame at rest is.
    ///
    /// # Safety
    /// On the thread of the title's update, before the title counts the frame.
    pub(super) unsafe fn frame(&mut self, title: Title, works: bool, refuses: bool, (count, apart): (usize, u32)) -> Step {
        static BEGAN: OnceLock<Instant> = OnceLock::new();
        let now_us = BEGAN.get_or_init(Instant::now).elapsed().as_micros() as u64;
        // SAFETY: by contract; questions the title asks there itself, and its own data.
        let (anew, eye, counted) = unsafe { (title.says(CUT) || title.says(TIME_JUMPS) || !title.says(RAYS), Eye::of(title), title.read::<u32>(count)) };
        self.beat.frame(now_us, anew || refuses);
        let turns = self.view.turns(eye);
        let step = self.beat.choose(now_us, works && !crate::script_watch::cutscene_plays(), Change::Nothing, turns);
        let before = self.counted.before(counted, step == Step::Rests, apart);
        if before != counted {
            // SAFETY: by contract.
            unsafe { title.write(count, before) };
        }
        step
    }
}

/// For the log: in how many frames since the last time the rays were traced, and why.
pub(crate) fn line() -> Option<String> {
    let [due, held, calm, turned, rests] = [0, 1, 2, 3, 4].map(|n: usize| FRAMES[n].swap(0, Relaxed));
    let ran = due + held + calm + turned;
    let [untrusted, unready] = WHY.each_ref().map(|n| n.swap(0, Relaxed));
    (PLACED.get().is_some() && ran + rests > 0).then(|| {
        format!(
            "the light the rays gather: traced in {ran} of {} frames ({due} at their turn, {calm} in a slow frame, within two seconds of a load or a cut, or where it \
             cannot rest, {turned} while the view turned, {held} held off or in a cutscene), and shown again in {rests}; the title did not trust the frame before in \
             {untrusted}, and nothing was there to show it with in {unready}",
            ran + rests
        )
    })
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    if !GATHER_REST.wanted() {
        return;
    }
    // SAFETY: code of the program mapped at `base`, by contract.
    let code = |rva: usize, len: usize| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, len) };
    if let Some((rva, _)) = CODE.iter().find(|(rva, bytes)| code(*rva, bytes.len()) != *bytes) {
        return GATHER_REST.is_not(&format!("+{rva:#x} is not the code expected"));
    }
    if let Some((place, at, _)) = NAMED_AT.iter().find(|&&(place, at, after)| leads(at, code(at, 4).try_into().unwrap_or_default(), after) != place) {
        return GATHER_REST.is_not(&format!("the code at +{at:#x} does not name +{place:#x}"));
    }
    // SAFETY: by contract; the bytes are compared, and neither function has arguments.
    match unsafe { super::before(base, &GATHERS, gathers as *const () as usize, &BODY, "the light the rays gather") } {
        Ok(()) => {
            passes::asks();
            let _ = PLACED.set(Title(base));
            GATHER_REST.is_there("the rays of the light around are traced 30 times a second, not in every frame, while the view does not turn");
        }
        Err(e) => GATHER_REST.is_not(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The title's own step behind ours: one more, in 5 bits or in 16.
    #[test]
    fn traced_frames_are_counted_one_by_one_and_those_at_rest_apart() {
        for mask in [0x1F_u32, 0xFFFF] {
            let (mut counted, mut count) = (Counted { whole: None }, 3u32);
            let mut whole = count;
            for n in 0..200 {
                let rests = match n / 50 {
                    0 => false,
                    1 => n % 3 == 0,
                    2 => n % 2 == 0,
                    _ => n % 3 != 0,
                };
                count = counted.before(count, rests, APART).wrapping_add(1) & mask;
                assert_eq!(count, if rests { whole + APART } else { whole + 1 } & mask, "frame {n}");
                if !rests {
                    whole = count;
                }
            }
        }
    }

    /// An eye that looks along `yaw` (degrees) from `place`, with the title's axes.
    fn eye(yaw: f32, place: Axis) -> Option<Eye> {
        let (sine, cosine) = yaw.to_radians().sin_cos();
        let high = 21.5f32.to_radians().tan();
        Some(Eye { axes: [[sine, -cosine, 0.0], [0.0, 0.0, 1.0], [-cosine, -sine, 0.0]], place, half: [high * 16.0 / 9.0, high] })
    }

    fn still(yaw: f32) -> View {
        let mut view = View::new();
        (0..=SETTLES).for_each(|_| _ = view.turns(eye(yaw, [0.0; 3])));
        assert!(!view.turns(eye(yaw, [0.0; 3])));
        view
    }

    #[test]
    fn a_view_that_turns_is_traced_and_one_that_goes_straight_on_may_rest() {
        let mut view = still(20.0);
        // 30 m/s straight on at 60 frames a second, and the slightest sway of the camera.
        for n in 1..120 {
            let far = 0.5 * n as f32;
            let (sine, cosine) = 20f32.to_radians().sin_cos();
            assert!(!view.turns(eye(20.0 + 0.02 * (n % 2) as f32, [far * cosine, far * sine, 0.0])), "{n}");
        }
        // Looking around with 60 degrees a second.
        let mut view = still(20.0);
        assert!((1..30).all(|n| view.turns(eye(20.0 + n as f32, [0.0; 3]))));
        let later: Vec<bool> = (0..SETTLES + 2).map(|_| view.turns(eye(49.0, [0.0; 3]))).collect();
        assert_eq!(later.iter().filter(|turns| **turns).count() as u32, SETTLES - 1);
        assert!(view.turns(None), "what is no camera is not relied on");
        assert!(view.turns(eye(49.0, [0.0; 3])));
    }
}