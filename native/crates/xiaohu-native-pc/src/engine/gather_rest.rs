//! The rays that gather the light around rest in the frames between the console's (`XIAOHU_NATIVE_PC_GATHER_REST=1`; off until it is measured and looked at).
//!
//! With ray tracing the title lays probes over the picture, sends rays from them, filters what they bring, gathers it for every point and mixes it with the
//! frames before. In a frame that rests none of that is recorded but the last step, and that shows only what was there, where it is now
//! (`render/gather_rest.rs`). Here it is decided which frames rest, and the title's count of these frames is kept: its rays go by that count, so frames
//! that were traced are counted one after the other as on the console, and one that rests has a number far off ([`APART`]) that nobody goes on from.
//!
//! **When not.** Beside what [`super::probe_rest`] says (under 40 frames a second, after a cut, in cutscenes): while the view turns fast enough that something
//! new comes into the picture at its edge, and in the [`SETTLES`] frames behind that, for there is no earlier light to show; and with Ray Reconstruction,
//! which wants the rays of every frame. So it saves while one stands, walks or drives straight on, and next to nothing while one looks around. With
//! `XIAOHU_NATIVE_PC_REST_DRIVE=1` (off by itself) this uses [`DRIVE`] so gentle curves and slopes still rest while fast turns and fast sideways slides keep
//! tracing every frame; [`super::mirror_rest`] keeps [`STRICT`] then, for reflections show edge error far more clearly.
//!
//! **At a walk** (`XIAOHU_NATIVE_PC_REST_WALK=1`, the part `rest_walk`; off by itself, and it is seen): both go on resting while the camera moves slowly and
//! evenly ([`walk`]): up to 0.8 % of the picture new at an edge in a frame for the light around, 0.5 % for the reflections, and no more than half of that
//! more than in the frame before. A frame that brings more, or comes with a jolt, is traced at once, and those behind it; a cut, a jump of the clock and
//! history the title throws away stop every rest for two seconds as before. In play the strict rule never rests (a drive on foot: 300 of 300 frames traced).
//!
//! **While the view turns a little** (`XIAOHU_NATIVE_PC_REST_TURN=1`, the part `rest_turn`; off by itself until a run and a film have shown it): this alone, not the
//! reflections, rests by [`TURN`]: what the frames at rest bring new at an edge together stays within what our program looks around for, and the next
//! traced frame begins anew there, for a point without an earlier light keeps none of what it was lent.
//!
//! **Without ray tracing** (`XIAOHU_NATIVE_PC_GATHER_REST_RAYLESS=1` beside the switch above, the part `gather_rest_rayless`; off by itself, a trial). The
//! title runs these passes there as well: of those that rest, the gather and the filter alone take 1.2 ms of an RTX 4070's 22 with 2560x1440 drawn (run
//! `opus-hitsrest-gpu`, 1 Jan 2027). Their rays find nothing, and `raise` of ours writes over the light in every frame, also in one that
//! rests (`render/estimate.rs` follows the last step, which runs). What a rest leaves a frame old is what rough things reflect of the probes' light. Not
//! beside what tells the sky by the engine's own light (`XIAOHU_NATIVE_REFLECT_SKY`, `XIAOHU_NATIVE_SKY_LIGHT`): in a frame at rest that would be ours.
//!
//! The places in the engine and the way are taken over from another project (`native/NOTICE.md`).
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};

use xiaohu_native_game::hooks::Function;

use super::beats::{self, Who};
use super::parts::{GATHER_REST, GATHER_REST_RAYLESS, REFLECT_SKY, REST_TURN, REST_WALK, SKY_LIGHT};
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

/// When a view counts as turning, and for how many frames behind it nothing rests.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rule {
    /// So much of the picture may be new at an edge without a frame being traced for it.
    unseen: f32,
    /// So many frames behind one with more than `unseen` are traced too.
    settles: u32,
    /// So much more may be new than in the frame before: more is a jolt, and counts as a turn.
    uneven: f32,
    /// So much may be new since the last traced frame, all frames at rest behind it taken together: with more this one is traced, and nothing settles.
    together: f32,
}

/// The usual rule: what the title's 16-frame mean wants when a sharp edge comes in, and what [`super::mirror_rest`] keeps by itself.
pub(super) const STRICT: Rule = Rule { unseen: UNSEEN, settles: SETTLES, uneven: f32::INFINITY, together: f32::INFINITY };
/// For a drive (`XIAOHU_NATIVE_PC_REST_DRIVE=1`, off by itself; diffuse light alone): up to 0.8 % new at an edge (under half the 32-pixel search of the
/// rested shader, and still under half across two rested frames at 90 fps), keeping [`NEAR`] at 5 m so parked cars and walls at 3 to 5 m do not smear on a
/// sideways slide, and a 4-frame pause behind a fast turn.
const DRIVE: Rule = Rule { unseen: 0.008, settles: 4, uneven: f32::INFINITY, together: f32::INFINITY };
/// While the view turns a little ([`REST_TURN`]; the light around alone): 1.5 % of the picture, 26 of 1704 drawn pixels, where the rested shader looks for a
/// light up to 32 pixels off. At 60 frames a second that is a turn of some 45 degrees a second ([`STRICT`]: 8, [`DRIVE`]: 25). It holds for all frames at rest
/// in a row together, so a higher frame rate does not widen the strip.
const TURN: Rule = Rule { unseen: 0.015, settles: 4, uneven: f32::INFINITY, together: 0.015 };
/// At a walk ([`REST_WALK`]): the share of the picture that may be new at an edge in a frame for the light around (as [`DRIVE`]'s, by the same reckoning:
/// 6.8 of 1704 drawn pixels a frame, under half of the rested shader's search over two frames), and what the reflections take of it: they are shown where
/// the surface went, not where what it mirrors did, so less has to do for them. `XIAOHU_NATIVE_PC_REST_WALK_EDGE=<0.0025 to 0.02>` says another share.
const WALK_EDGE: f32 = 0.008;
const WALK_EDGE_NAME: &str = "XIAOHU_NATIVE_PC_REST_WALK_EDGE";
const MIRRORS_TAKE: f32 = 0.625;

/// The rule at a walk. Never stricter than [`STRICT`] nor wider than 2 % of the picture; a frame may bring half the share more than the one before (a
/// start or a stop over two frames and more is even, a flick of the stick is not), and behind a frame that was traced for it 4 more are, 6 of the reflections.
pub(super) fn walk_rule(said: Option<f32>, mirrors: bool) -> Rule {
    let edge = said.filter(|share| share.is_finite()).unwrap_or(WALK_EDGE).clamp(UNSEEN, 0.02);
    let unseen = if mirrors { (edge * MIRRORS_TAKE).max(UNSEEN) } else { edge };
    Rule { unseen, settles: if mirrors { 6 } else { 4 }, uneven: 0.5 * unseen, together: f32::INFINITY }
}

/// Whether the rests go on at a walk just now ([`REST_WALK`]), and then by which rule. Asked only where a rest is in place.
pub(super) fn walk(mirrors: bool) -> Option<Rule> {
    static SAID: OnceLock<Option<f32>> = OnceLock::new();
    REST_WALK.on().then(|| walk_rule(*SAID.get_or_init(|| std::env::var(WALK_EDGE_NAME).ok().and_then(|share| share.trim().parse().ok())), mirrors))
}

/// Whether the light around goes on resting while the view turns a little just now ([`REST_TURN`]), and then by which rule.
fn turn() -> Option<Rule> {
    REST_TURN.on().then_some(TURN)
}

const REST_DRIVE: &str = "XIAOHU_NATIVE_PC_REST_DRIVE";

fn rule_of(drive: bool) -> Rule {
    if drive { DRIVE } else { STRICT }
}

fn rule() -> Rule {
    static RULE: OnceLock<Rule> = OnceLock::new();
    *RULE.get_or_init(|| {
        let drive = xiaohu_native_core::switch::on(REST_DRIVE);
        if drive {
            tracing::info!("the engine: the light around keeps resting on a drive ({REST_DRIVE}=1; the reflections keep the strict rule)");
        }
        rule_of(drive)
    })
}

type Axis = [f32; 3];

fn dot(a: Axis, b: Axis) -> f32 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}

#[derive(Clone, Copy)]
pub(super) struct Eye {
    axes: [Axis; 3],
    place: Axis,
    half: [f32; 2],
}

impl Eye {
    /// `None`: what stands there is no camera. (Then nothing rests.)
    ///
    /// # Safety
    /// On the thread of the title's update.
    pub(super) unsafe fn of(title: Title) -> Option<Eye> {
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
    pub(super) fn unseen_by(&self, other: &Eye, far: f32) -> f32 {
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
    /// The same by [`STRICT`], whatever the rule is: so it is known which frames rest by a wider one alone.
    strict_in: u32,
    /// How much of the last frame's picture was new at an edge (1 where there was no camera before it), and whether there were two cameras to tell by.
    unseen: f32,
    told: bool,
    /// What the frames since the last traced one brought new, added up.
    carried: f32,
}

impl View {
    const fn new() -> View {
        View { before: None, settles_in: 0, strict_in: 0, unseen: 0.0, told: false, carried: 0.0 }
    }

    /// A frame with this eye: whether the view turns or has turned just now, by `rule`.
    fn turns_by(&mut self, now: Option<Eye>, rule: Rule) -> bool {
        let before = std::mem::replace(&mut self.before, now);
        self.told = now.is_some() && before.is_some();
        let unseen = now.zip(before).map_or(1.0, |(now, before)| {
            now.unseen_by(&before, NEAR).max(now.unseen_by(&before, FAR)).max(before.unseen_by(&now, FAR))
        });
        let grew = unseen - std::mem::replace(&mut self.unseen, unseen);
        self.strict_in = if unseen > STRICT.unseen { STRICT.settles } else { self.strict_in.saturating_sub(1) };
        self.settles_in = if unseen > rule.unseen || grew > rule.uneven { rule.settles } else { self.settles_in.saturating_sub(1) };
        if self.settles_in > 0 {
            self.traced();
            return true;
        }
        self.carried += unseen;
        self.carried > rule.together
    }

    /// The frame is traced: what is new is counted from here on.
    fn traced(&mut self) {
        self.carried = 0.0;
    }

    #[cfg(test)]
    fn turns(&mut self, now: Option<Eye>) -> bool {
        self.turns_by(now, STRICT)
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
    /// The last frame rested, and by [`STRICT`] it would have been traced for the view.
    wider: bool,
}

/// (Half a period behind the light caches: at 60 frames a second the two take turns.)
static STATE: Mutex<State> = Mutex::new(State::new(16_667));
static BODY: AtomicUsize = AtomicUsize::new(0);
static PLACED: OnceLock<Title> = OnceLock::new();
/// Frames since the last line, by [`Step`].
static FRAMES: [AtomicU64; STEPS] = [const { AtomicU64::new(0) }; STEPS];
/// And those in which the title does not trust the frame before, and those in which nothing of ours could show it again ([`passes::ready`]).
static WHY: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Since the last line: frames with a camera before them, what they brought new at an edge together and at the most (millionths of the picture), and frames
/// that rested by a wider rule than [`STRICT`] alone.
static EDGE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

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
    let (step, wider, unseen) = unsafe {
        let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
        let rayless = may_rest_without_rays(GATHER_REST_RAYLESS.on(), REFLECT_SKY.is_in_place() || SKY_LIGHT.is_in_place());
        let step = state.frame(title, GATHER_REST.works(), refused || !ready, (COUNT, APART), walk(false).or_else(turn).unwrap_or_else(rule), [rayless, beats::common()]);
        (step, state.rested_wider(), state.unseen())
    };
    passes::frame(step == Step::Rests);
    beats::chose(Who::Gather, step);
    FRAMES[step as usize].fetch_add(1, Relaxed);
    if let Some(unseen) = unseen {
        let millionths = (unseen * 1e6) as u64;
        EDGE[0].fetch_add(1, Relaxed);
        EDGE[1].fetch_add(millionths, Relaxed);
        EDGE[2].fetch_max(millionths, Relaxed);
    }
    EDGE[3].fetch_add(wider.into(), Relaxed);
}

/// Whether the light around may rest in a run without ray tracing: where its own part says so, and nothing of ours tells the sky by the light these
/// passes leave (in a frame at rest that is the light we wrote ourselves the frame before).
fn may_rest_without_rays(asked: bool, sky_is_told: bool) -> bool {
    asked && !sky_is_told
}

/// Whether what the title keeps of the frames before counts as new: behind a cut or a jump of the clock, and without rays, unless `rayless` says that a
/// run without them may rest.
fn begins_anew(cut: bool, jumps: bool, rays: bool, rayless: bool) -> bool {
    cut || jumps || !(rays || rayless)
}

impl State {
    /// `behind_us`: see [`Beat::new`].
    pub(super) const fn new(behind_us: u64) -> State {
        State { beat: Beat::new(behind_us), view: View::new(), counted: Counted { whole: None }, wider: false }
    }

    /// Whether the last frame rested by a wider rule than [`STRICT`] alone.
    pub(super) fn rested_wider(&self) -> bool {
        self.wider
    }

    /// How much of the last frame's picture was new at an edge. `None`: there were no two cameras to tell by.
    pub(super) fn unseen(&self) -> Option<f32> {
        self.view.told.then_some(self.view.unseen)
    }

    /// Whether the frame rests, and its number. `refuses`: what the title keeps of the frames before is not to be used, or nothing can rest. `count`: where the
    /// title counts, and how far off a frame at rest is. `rule`: how much new edge starts a pause and how long that lasts. `rayless`: without ray tracing
    /// it may rest too ([`may_rest_without_rays`]). `common`: its turns lie in the period that all share ([`beats`]).
    ///
    /// # Safety
    /// On the thread of the title's update, before the title counts the frame.
    pub(super) unsafe fn frame(&mut self, title: Title, works: bool, refuses: bool, (count, apart): (usize, u32), rule: Rule, [rayless, common]: [bool; 2]) -> Step {
        let now_us = beats::now_us();
        // SAFETY: by contract; questions the title asks there itself, and its own data.
        let (anew, eye, counted) = unsafe { (begins_anew(title.says(CUT), title.says(TIME_JUMPS), title.says(RAYS), rayless), Eye::of(title), title.read::<u32>(count)) };
        self.beat.frame(now_us, anew || refuses);
        let turns = self.view.turns_by(eye, rule);
        let step = self.beat.choose_in(now_us, works && !crate::script_watch::cutscene_plays(), Change::Nothing, turns, common);
        if step != Step::Rests {
            self.view.traced();
        }
        self.wider = step == Step::Rests && self.view.strict_in > 0;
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
    let [told, sum, most, wider] = EDGE.each_ref().map(|n| n.swap(0, Relaxed));
    (PLACED.get().is_some() && ran + rests > 0).then(|| {
        format!(
            "the light the rays gather: traced in {ran} of {} frames ({due} at their turn, {calm} in a slow frame, within two seconds of a load or a cut, or where it \
             cannot rest, {turned} while the view turned, {held} held off or in a cutscene), and shown again in {rests}; the title did not trust the frame before in \
             {untrusted}, and nothing was there to show it with in {unready}{}",
            ran + rests,
            edge_said(told, sum, most, wider)
        )
    })
}

/// What the line says of the view: how much of the picture a frame brought new at an edge (per cent; the strict rule lets 0.25 rest, a walk's 0.8), and
/// how many frames rested by the walk's rule alone.
fn edge_said(told: u64, sum: u64, most: u64, wider: u64) -> String {
    if told == 0 {
        return String::new();
    }
    let per_cent = |millionths: u64| millionths as f64 / 1e4;
    format!("; a frame brought {:.2} % of the picture new at an edge, {:.2} at the most; {wider} rested by a wider rule alone", per_cent(sum / told), per_cent(most))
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

/// An eye that looks along `yaw` (degrees) from `place`, with the title's axes: for the tests here and of [`super::fog_trails`].
#[cfg(test)]
pub(super) fn looking(yaw: f32, place: Axis) -> Eye {
    let (sine, cosine) = yaw.to_radians().sin_cos();
    let high = 21.5f32.to_radians().tan();
    Eye { axes: [[sine, -cosine, 0.0], [0.0, 0.0, 1.0], [-cosine, -sine, 0.0]], place, half: [high * 16.0 / 9.0, high] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_rays_nothing_rests_unless_its_own_part_says_so_and_nobody_tells_the_sky_by_that_light() {
        // As ever: a cut, a jump of the clock and a run without rays begin anew.
        assert_eq!([begins_anew(false, false, true, false), begins_anew(true, false, true, false), begins_anew(false, true, true, false)], [false, true, true]);
        assert!(begins_anew(false, false, false, false));
        // With the part a run without rays is as one with them, and a cut stays a cut.
        assert!(!begins_anew(false, false, false, true) && begins_anew(true, false, false, true) && begins_anew(false, true, false, true));
        assert!(!begins_anew(false, false, true, true));
        assert_eq!([may_rest_without_rays(false, false), may_rest_without_rays(true, false), may_rest_without_rays(true, true)], [false, true, false]);
    }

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

    fn eye(yaw: f32, place: Axis) -> Option<Eye> {
        Some(looking(yaw, place))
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

    /// A walk with a slow look around: the pan comes on over ten frames, to 12 degrees a second at 60 frames a second, 0.2 m forward a frame.
    fn walked(frames: usize) -> Vec<Option<Eye>> {
        let (mut yaw, mut at) = (0.0f32, [0.0f32; 3]);
        (1..=frames)
            .map(|n| {
                yaw += 0.02 * n.min(10) as f32;
                let (sine, cosine) = yaw.to_radians().sin_cos();
                at = [at[0] + 0.2 * cosine, at[1] + 0.2 * sine, 0.0];
                eye(yaw, at)
            })
            .collect()
    }

    #[test]
    fn at_a_walk_both_go_on_resting_and_a_jolt_or_a_fast_turn_is_traced_at_once() {
        let (light, mirrors) = (walk_rule(None, false), walk_rule(None, true));
        assert_eq!((light.unseen, light.settles, light.uneven), (0.008, 4, 0.004));
        assert!((mirrors.unseen - 0.005).abs() < 1e-6 && mirrors.settles == 6 && (mirrors.uneven - 0.0025).abs() < 1e-6);
        // What somebody says is held between the strict rule's share and 2 %, and the reflections are never below the strict one.
        assert_eq!([walk_rule(Some(0.0), false).unseen, walk_rule(Some(1.0), false).unseen, walk_rule(Some(f32::NAN), false).unseen], [UNSEEN, 0.02, 0.008]);
        assert_eq!(walk_rule(Some(0.003), true).unseen, UNSEEN);
        // The walk: by the strict rule every frame of the steady pan is traced, by the walk's none of them, from its first step on.
        for rule in [light, mirrors] {
            let (mut strict, mut wide) = (still_by(0.0, STRICT), still_by(0.0, rule));
            for (n, eye) in walked(120).into_iter().enumerate() {
                assert!(!wide.turns_by(eye, rule), "a walk, frame {n}, {rule:?}: {}", wide.unseen);
                assert!(n < 10 || strict.turns_by(eye, STRICT), "strict, frame {n}");
                assert!(n < 10 || wide.strict_in > 0, "the strict rule is kept count of beside the other, frame {n}");
            }
            // Out of that pan, looking around with 60 degrees a second is traced in every frame; so is a frame without a camera, and the one behind it.
            let mut yaw = 0.2 * 120.0 - 0.02 * 45.0;
            let at = walked(120).last().unwrap().unwrap().place;
            let mut next = |by: f32| {
                yaw += by;
                eye(yaw, at)
            };
            assert!((0..30).all(|_| wide.turns_by(next(1.0), rule)), "{rule:?}");
            assert!(wide.turns_by(None, rule) && wide.turns_by(next(0.0), rule));
            // A flick of the stick out of a view that stood (0.4 of a degree in one frame: under the light's share, but a jolt): traced at once, and
            // the frames behind it, then at rest again.
            let mut jolted = still_by(0.0, rule);
            assert!(jolted.turns_by(eye(0.4, [0.0; 3]), rule), "a jolt, {rule:?}: {}", jolted.unseen);
            let later: Vec<bool> = (0..rule.settles + 2).map(|_| jolted.turns_by(eye(0.4, [0.0; 3]), rule)).collect();
            assert_eq!(later.iter().filter(|turns| **turns).count() as u32, rule.settles - 1, "{rule:?}");
        }
        // The same flick is under the share of the rule for a drive, which knows no jolt: it is the jolt that has the light traced.
        assert!(!still_by(0.0, DRIVE).turns_by(eye(0.4, [0.0; 3]), DRIVE));
        // By the rules there were before, a jolt is nothing of its own.
        assert!(STRICT.uneven.is_infinite() && DRIVE.uneven.is_infinite());
        assert_eq!(edge_said(0, 5, 5, 5), "");
        assert_eq!(edge_said(4, 16_000, 9_000, 3), "; a frame brought 0.40 % of the picture new at an edge, 0.90 at the most; 3 rested by a wider rule alone");
    }

    #[test]
    fn while_the_view_turns_a_little_the_light_rests_and_its_strip_never_adds_up() {
        // 45 degrees a second at 60 frames a second, 1.4 % a frame: one frame rests, and with a second one it would be too much.
        let mut view = still_by(0.0, TURN);
        for n in 1..60 {
            let turns = view.turns_by(eye(0.75 * n as f32, [0.0; 3]), TURN);
            assert_eq!(turns, n % 2 == 0, "frame {n}: {}", view.unseen);
            if turns {
                view.traced();
            }
        }
        // The same turn at 120: two rest before one is traced, and by the others' rules nothing adds up.
        let mut view = still_by(0.0, TURN);
        let mut in_a_row = (0, 0);
        for n in 1..120 {
            let turns = view.turns_by(eye(0.375 * n as f32, [0.0; 3]), TURN);
            in_a_row.0 = if turns { 0 } else { in_a_row.0 + 1 };
            in_a_row.1 = in_a_row.1.max(in_a_row.0);
            if turns {
                view.traced();
            }
        }
        assert_eq!(in_a_row.1, 2);
        assert!([STRICT, DRIVE, walk_rule(None, false), walk_rule(None, true)].iter().all(|rule| rule.together.is_infinite()));
        // Looking around with 60 degrees a second is traced in every frame, and in those behind it.
        let mut view = still_by(20.0, TURN);
        assert!((1..30).all(|n| view.turns_by(eye(20.0 + n as f32, [0.0; 3]), TURN)));
        let later: Vec<bool> = (0..TURN.settles + 2).map(|_| view.turns_by(eye(49.0, [0.0; 3]), TURN)).collect();
        assert_eq!(later.iter().filter(|turns| **turns).count() as u32, TURN.settles - 1);
        // So is a slide of 12 m/s along a wall 5 m off, as the bench's camera has it, and a frame without a camera.
        let mut view = still_by(0.0, TURN);
        assert!((1..30).all(|n| view.turns_by(eye(0.0, [0.0, -0.25 * n as f32, 0.0]), TURN)));
        assert!(view.turns_by(None, TURN));
    }

    fn still_by(yaw: f32, rule: Rule) -> View {
        let mut view = View::new();
        (0..=rule.settles).for_each(|_| _ = view.turns_by(eye(yaw, [0.0; 3]), rule));
        assert!(!view.turns_by(eye(yaw, [0.0; 3]), rule));
        view
    }

    #[test]
    fn on_a_drive_gentle_curves_rest_while_sharp_bends_and_fast_slides_still_trace() {
        assert_eq!((rule_of(false), rule_of(true)), (STRICT, DRIVE));
        if std::env::var_os(REST_DRIVE).is_none() {
            assert_eq!(rule(), STRICT);
        }
        // A gentle curve (20 degrees a second) at 12 m/s and 60 frames a second, plus a 6-degree hill (0.02 m up a frame): strict traces, drive rests.
        let (mut strict, mut drive) = (still_by(0.0, STRICT), still_by(0.0, DRIVE));
        let mut at = [0.0f32; 3];
        for n in 1..90 {
            let yaw = n as f32 / 3.0;
            let (sine, cosine) = yaw.to_radians().sin_cos();
            at = [at[0] + 0.2 * cosine, at[1] + 0.2 * sine, at[2] + 0.02];
            assert!(strict.turns_by(eye(yaw, at), STRICT), "strict curve {n}");
            assert!(!drive.turns_by(eye(yaw, at), DRIVE), "drive curve {n}");
        }
        // The same 20 degrees a second bend at 25 m/s and 90 frames a second rests too.
        let mut drive = still_by(0.0, DRIVE);
        let mut at = [0.0f32; 3];
        for n in 1..90 {
            let yaw = n as f32 * (20.0 / 90.0);
            let (sine, cosine) = yaw.to_radians().sin_cos();
            at = [at[0] + (25.0 / 90.0) * cosine, at[1] + (25.0 / 90.0) * sine, 0.0];
            assert!(!drive.turns_by(eye(yaw, at), DRIVE), "drive 90fps bend {n}");
        }
        // A sharper 45 degrees a second bend still traces even at 90 frames a second (0.5 degrees a frame -> 0.94 % > 0.8 %).
        let mut drive = still_by(0.0, DRIVE);
        let mut at = [0.0f32; 3];
        for n in 1..30 {
            let yaw = 0.5 * n as f32;
            let (sine, cosine) = yaw.to_radians().sin_cos();
            at = [at[0] + (25.0 / 90.0) * cosine, at[1] + (25.0 / 90.0) * sine, 0.0];
            assert!(drive.turns_by(eye(yaw, at), DRIVE), "sharp bend {n}");
        }
        // Mild lateral drift (3 m/s at 60 fps = 0.05 m a frame) rests under drive, while a 12 m/s sideways slide (0.20 m a frame) still traces so 3 to 5 m walls and parked cars do not smear.
        let (mut strict, mut drive) = (still_by(0.0, STRICT), still_by(0.0, DRIVE));
        for n in 1..30 {
            let at = eye(0.0, [0.0, -0.05 * n as f32, 0.0]);
            assert!(strict.turns_by(at, STRICT), "strict mild sideways {n}");
            assert!(!drive.turns_by(at, DRIVE), "drive mild sideways {n}");
        }
        let mut drive = still_by(0.0, DRIVE);
        for n in 1..30 {
            assert!(drive.turns_by(eye(0.0, [0.0, -0.20 * n as f32, 0.0]), DRIVE), "fast sideways {n}");
        }
        // Looking around at 60 degrees a second still traces every frame, and settles in DRIVE.settles frames behind it.
        let mut drive = still_by(20.0, DRIVE);
        assert!((1..30).all(|n| drive.turns_by(eye(20.0 + n as f32, [0.0; 3]), DRIVE)));
        let later: Vec<bool> = (0..DRIVE.settles + 2).map(|_| drive.turns_by(eye(49.0, [0.0; 3]), DRIVE)).collect();
        assert_eq!(later.iter().filter(|turns| **turns).count() as u32, DRIVE.settles - 1);
        assert!(drive.turns_by(None, DRIVE), "what is no camera is not relied on");
        assert!(drive.turns_by(eye(49.0, [0.0; 3]), DRIVE));
    }
}