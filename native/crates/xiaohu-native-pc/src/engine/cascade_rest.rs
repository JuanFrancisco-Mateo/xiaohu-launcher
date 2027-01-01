//! The two far maps of the sun's shadows take turns (`XIAOHU_NATIVE_PC_CASCADE_REST=1`, `XIAOHU_NATIVE_PC_CASCADE_REST_FAST=1`; both off until a run has shown
//! what they are worth and a film that nobody sees them).
//!
//! The title draws the sun's four maps anew in every frame, into one texture that stays. The two near ones reach some 11 metres from the camera, the third 40
//! and the last 160. On an RTX 4070 (2100 frames of a city drive, 2560x1440, DLSS Quality) the third takes 0.165 ms of drawing and 0.021 of culling with 515
//! draws, the last 0.095 and 0.012 with 135; the third's job is often the last of a frame's recording. Here one of the two rests in each frame, so each is
//! drawn 30 times a second at 60.
//!
//! **How.** The title can leave a map out by itself: [`PREPARE`] leaves a mask of four bits at [`MASK`], and what records a map (title+0x111c550) leaves at once
//! if its bit is not set, culling and all. If one is missing, the others are cleared one by one, each with three corners over its own quarter. The first map is
//! not ready for that: it goes to its clearing before the texture is bound. [`FIRST_NEW`] sends it the way the others go; with all four drawn nothing changes.
//!
//! **Why the shadows do not swim.** Where a map lies is worked out once a frame ([`UPDATE`]), into one of two blocks the render thread reads a frame later.
//! What the shaders get is made from that block and the camera of the moment (title+0x53393b0): the camera's way from where the map's own view stood. So a map
//! that rests gets back all that was worked out for it when it was drawn ([`Slice`]), and its shadows stay where they are in the world. The axes of the sun are
//! one set for all maps; they turn 0.002 degrees a frame, 6 mm at 160 metres.
//!
//! **What is seen.** In a map that rests, what moves has its shadow of the frame before. So one map's rest ends where the camera has gone too far since it was
//! drawn: the player's car goes with the camera, and its long shadow in a low sun reaches into the third map. [`CASCADE_REST`] lets the third rest only up to
//! walking and slow driving ([`Limits::CAREFUL`]), [`CASCADE_REST_FAST`] also at speed: that is how the run tells what the careful one gives away. A car that
//! passes by has a shadow 30 times a second either way, from 11 metres on. Where the camera turns, a map that rests lacks a strip at its edge. There the
//! shaders take the next map (they go by whether a point lies in a map), and past [`Limits::edge`] it is drawn anew.
//!
//! **When not.** Never the two near maps; and none in cutscenes, for [`WARM_UP`] frames behind a cut, a jump of the clock or of the sun, another number or
//! size of maps, another texture, or frames in which the title prepared no shadows.
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};

use xiaohu_native_game::hooks::Function;

use super::parts::{CASCADE_REST, CASCADE_REST_FAST, Part};
use super::probe_rest::{CUT, TIME_JUMPS, Title};

/// `update(view, camera's viewport)`: works out where the four maps lie, for the block of the side that is being made.
const UPDATE: Function = Function {
    rva: 0x97_DB60,
    entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0xB8, 0x78, 0x2C, 0x00, 0x00],
    rip_relative: &[],
};

/// `prepare(phase)`, on the render thread: among other things which maps are drawn ([`MASK`]).
const PREPARE: Function = Function {
    rva: 0x7B_4FC0,
    entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x28, 0x08, 0x00, 0x00],
    rip_relative: &[],
};

/// In what records a map: `test edi, edi; je <clear the whole texture>` becomes `cmp edi, ebx; jb <the same>`. `edi` is the map's number, `ebx` 1 if all are
/// drawn and else 0. Only the first map of four goes there, as before; the first of fewer binds the texture and clears its own quarter, as the others do.
const FIRST: usize = 0x111_C641;
const FIRST_WAS: [u8; 8] = [0x85, 0xFF, 0x0F, 0x84, 0x8B, 0x00, 0x00, 0x00];
const FIRST_NEW: [u8; 8] = [0x39, 0xDF, 0x0F, 0x82, 0x8B, 0x00, 0x00, 0x00];

/// What has to stand in the title for all this to be true.
const CODE: [(usize, &[u8]); 14] = [
    // `PREPARE` writes the phase's `MASK`.
    (0x7B_5171, &[0x22, 0x05, 0x63, 0x96, 0xD2, 0x07, 0x88, 0x86, 0x04, 0x4A, 0x00, 0x00]),
    // `UPDATE` reads `SIDE`.
    (0x97_DBD3, &[0x48, 0x63, 0x05, 0xB6, 0x9E, 0xBA, 0x07]),
    // `PREPARE` reads `SIDE`.
    (0x7B_5012, &[0x48, 0x63, 0x05, 0x77, 0x2A, 0xD7, 0x07]),
    // `UPDATE` reads `COUNT`.
    (0x97_DC66, &[0x8B, 0x05, 0x68, 0xFF, 0xB5, 0x07]),
    // `PREPARE` reads `HALF`.
    (0x7B_52FA, &[0x44, 0x8A, 0x05, 0x00, 0x87, 0xD2, 0x07]),
    // `UPDATE` mirrors `[block+0x2E90]`, `[block+0x2E80]` and `[block+0x3240]` into globals.
    (0x97_F646, &[0xC5, 0xF8, 0x28, 0x8E, 0x90, 0x2E, 0x00, 0x00, 0xC5, 0xF8, 0x29, 0x0D, 0x2A, 0xDB, 0xB5]),
    (0x97_F656, &[0xC5, 0xF8, 0x28, 0x8E, 0x80, 0x2E, 0x00, 0x00, 0xC5, 0xF8, 0x29, 0x0D, 0x2A, 0xDB, 0xB5]),
    (0x97_F67F, &[0xC5, 0xF8, 0x5C, 0xC1, 0xC5, 0xF8, 0x29, 0x05, 0x75, 0xDD, 0xB5]),
    // What records a map: the test of its bit (`movzx eax, byte [r14+rax+4A04h]; bt eax, ecx`).
    (0x111_C5AD, &[0x41, 0x0F, 0xB6, 0x84, 0x06, 0x04, 0x4A, 0x00, 0x00, 0x0F, 0xA3, 0xC8]),
    (FIRST, &FIRST_WAS),
    // Behind FIRST: whether all are drawn, and the quarter that is cleared if not.
    (0x111_C69D, &[0x84, 0xDB, 0x0F, 0x85]),
    // The shaders' numbers take a map's half width from the block (`vmovaps xmm9, [rsi+2E40h]`).
    (0x533_94B5, &[0xC5, 0x78, 0x28, 0x8E, 0x40, 0x2E, 0x00, 0x00]),
    // `CUT` and `TIME_JUMPS` questions shared with `probe_rest`.
    (CUT, &[0x80, 0x3D, 0x61, 0xBA, 0x73, 0x06, 0, 0x0F, 0x84, 0x03, 0xE7, 0xD7, 0x02, 0xB0, 0x01, 0xC3]),
    (TIME_JUMPS, &[0x8B, 0x05, 0x6A, 0x4B, 0x81, 0x05, 0x89, 0xC1, 0xF7, 0xD9, 0x0F, 0x48, 0xC8]),
];

/// The two blocks, one for each side, and which side the update makes just now.
const BLOCKS: usize = 0x84D_C9C0 + 0x2F50;
const BLOCK: usize = 0x3360;
const SIDE: usize = 0x852_7A90;
/// How many maps there are, and whether they are the half ones.
const COUNT: usize = 0x84D_DBD4;
const HALF: usize = 0x84D_DA01;
/// Copies the update makes of some of a block's numbers, for its own threads.
const COPIES: [usize; 3] = [0x84D_D180, 0x84D_D190, 0x84D_D400];

/// Of the phase: which maps are drawn, a bit each.
const MASK: usize = 0x4A04;
/// Of a viewport: where its camera stands in the world.
const STANDS: usize = 0xF0;

/// Of a block, for each map: one over its width and depth, the view it is drawn with, the ball it has to hold, its least and greatest places along the sun's
/// axes, half its width, a number of its depth, half its depth, the size of a point, where it ends (twice), and the border in which it goes over into the next.
const INVERSE: usize = 0x120;
const VIEWS: usize = 0x1000;
const VIEW: usize = 0x760;
const BALLS: usize = 0x2D80;
const LEAST: usize = 0x2DC0;
const MOST: usize = 0x2E00;
const HALF_WIDTH: usize = 0x2E40;
const DEPTH: usize = 0x2E80;
const HALF_DEPTH: usize = 0x2E90;
const POINT: usize = 0x2EA0;
const ENDS: usize = 0x3200;
const ENDS_DEPTH: usize = 0x3210;
const BORDER: usize = 0x3240;
/// Of a block, for all maps: the sun's axes, a number of the border, and the texture.
const SUN: usize = 0x2EF0;
const BIAS: usize = 0x3238;
const TEXTURE: usize = 0x3268;

const MAPS: usize = 4;
/// The third map; the last is behind it.
const THIRD: usize = 2;
const ALL: u8 = 0xFF;
/// So many frames are drawn whole behind everything that makes the maps anew.
const WARM_UP: u32 = 4;
/// The sun jumped if one of its axes moved by more in a frame (0.3 degrees; its own way is a hundredth of that).
const SUN_JUMPS: f32 = 5.0e-3;
/// So many updates without a [`PREPARE`] between them, and the texture is as old as nobody knows. (The two threads may pass each other by one.)
const UNSEEN: u32 = 3;

/// How far a map may be from what it would be in this frame and still rest.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Limits {
    /// The camera's way since the map was drawn, in metres: the third map's, and the last one's.
    way: [f32; 2],
    /// The way of what it has to hold, in parts of half its width.
    edge: f32,
}

impl Limits {
    /// 7 metres a second at 60 frames for the third map, 60 for the last.
    const CAREFUL: Limits = Limits { way: [0.12, 1.0], edge: 0.04 };
    /// As far as the last one for both.
    const FAST: Limits = Limits { way: [1.0, 1.0], edge: 0.06 };
}

/// What a frame's choice goes by.
#[derive(Clone, Copy)]
struct Now {
    /// None: the parts are held off, or a cutscene plays.
    limits: Option<Limits>,
    /// A cut, a jump of the clock, or frames nobody drew.
    anew: bool,
    count: i32,
    half: u8,
    texture: usize,
    sun: [[f32; 4]; 3],
    /// Where the camera stands.
    stands: [f32; 3],
    /// For each map the middle of what it has to hold, and half its width.
    holds: [([f32; 3], f32); MAPS],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum Why {
    ThirdRests,
    LastRests,
    /// With three maps the third rests in every other frame.
    NobodysTurn,
    WarmUp,
    Held,
    Anew,
    /// The camera went too far for it.
    Way,
    /// It turned too far.
    Edge,
}
const WHYS: usize = Why::Edge as usize + 1;
static TIMES: [AtomicU64; WHYS] = [const { AtomicU64::new(0) }; WHYS];

/// Whose turn it is. (No memory of the title's is touched here.)
struct Turns {
    warm_up: u32,
    turn: bool,
    like: Option<(i32, u8, usize, [[f32; 4]; 3])>,
    /// Where the camera and the middle of what each map holds were when it was drawn last.
    drawn: [Option<([f32; 3], [f32; 3])>; MAPS],
}

impl Turns {
    const fn new() -> Turns {
        Turns { warm_up: WARM_UP, turn: false, like: None, drawn: [None; MAPS] }
    }

    /// The map that rests in this frame, if one does, and why it is so.
    fn one(&mut self, now: &Now) -> (Option<usize>, Why) {
        let (rests, why) = self.choose(now);
        for (map, drawn) in self.drawn.iter_mut().enumerate() {
            if rests != Some(map) {
                *drawn = Some((now.stands, now.holds[map].0));
            }
        }
        (rests, why)
    }

    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    fn choose(&mut self, now: &Now) -> (Option<usize>, Why) {
        let before = self.like.replace((now.count, now.half, now.texture, now.sun));
        let like_before = before.is_some_and(|(count, half, texture, sun)| (count, half, texture) == (now.count, now.half, now.texture) && !sun_jumped(&sun, &now.sun));
        let Some(limits) = now.limits else {
            self.warm_up = WARM_UP;
            return (None, Why::Held);
        };
        if now.anew || !like_before || !(3..=MAPS as i32).contains(&now.count) {
            self.warm_up = WARM_UP;
            return (None, Why::Anew);
        }
        if self.warm_up > 0 {
            self.warm_up -= 1;
            return (None, Why::WarmUp);
        }
        self.turn = !self.turn;
        let map = if self.turn { THIRD } else { THIRD + 1 };
        if map >= now.count as usize {
            return (None, Why::NobodysTurn);
        }
        let Some((stood, held)) = self.drawn[map] else { return (None, Why::WarmUp) };
        let (holds, half_width) = now.holds[map];
        // (Written so that a number that is none draws the map.)
        if !(way(stood, now.stands) <= limits.way[map - THIRD]) {
            return (None, Why::Way);
        }
        if !(way(held, holds) <= limits.edge * half_width) {
            return (None, Why::Edge);
        }
        (Some(map), if map == THIRD { Why::ThirdRests } else { Why::LastRests })
    }
}

/// How far apart two places are.
fn way(from: [f32; 3], to: [f32; 3]) -> f32 {
    from.iter().zip(to).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt()
}

#[allow(clippy::neg_cmp_op_on_partial_ord)]
fn sun_jumped(was: &[[f32; 4]; 3], is: &[[f32; 4]; 3]) -> bool {
    // (The fourth number of an axis is no part of it.)
    was.iter().zip(is).any(|(was, is)| was[..3].iter().zip(&is[..3]).any(|(a, b)| !((a - b).abs() <= SUN_JUMPS)))
}

/// All that a block has for one map alone.
struct Slice {
    view: [u8; VIEW],
    /// [`FOURS`].
    fours: [[f32; 4]; 5],
    /// [`ONES`].
    ones: [f32; 6],
}
/// What has four numbers for each map, and what has one.
const FOURS: [usize; 5] = [INVERSE, BALLS, LEAST, MOST, HALF_WIDTH];
const ONES: [usize; 6] = [DEPTH, HALF_DEPTH, POINT, ENDS, ENDS_DEPTH, BORDER];

impl Slice {
    /// # Safety
    /// `block` is the side the update makes, on its thread; `map` is below [`MAPS`].
    unsafe fn of(block: usize, map: usize) -> Slice {
        // SAFETY: by contract; all places lie in the block.
        unsafe {
            Slice {
                view: ((block + VIEWS + map * VIEW) as *const [u8; VIEW]).read(),
                fours: FOURS.map(|at| ((block + at + map * 16) as *const [f32; 4]).read()),
                ones: ONES.map(|at| ((block + at + map * 4) as *const f32).read()),
            }
        }
    }

    /// # Safety
    /// As [`Slice::of`].
    unsafe fn goes_back(&self, block: usize, map: usize) {
        // SAFETY: by contract; all places lie in the block.
        unsafe {
            ((block + VIEWS + map * VIEW) as *mut [u8; VIEW]).write(self.view);
            for (at, four) in FOURS.iter().zip(self.fours) {
                ((block + at + map * 16) as *mut [f32; 4]).write(four);
            }
            for (at, one) in ONES.iter().zip(self.ones) {
                ((block + at + map * 4) as *mut f32).write(one);
            }
        }
    }
}

struct State {
    turns: Turns,
    /// Of the third map and the last, as each was drawn last.
    slices: [Option<Slice>; MAPS - THIRD],
    prepared: u32,
    unseen: u32,
}

static STATE: Mutex<State> = Mutex::new(State { turns: Turns::new(), slices: [const { None }; MAPS - THIRD], prepared: 0, unseen: 0 });
static BASE: AtomicUsize = AtomicUsize::new(0);
static UPDATES: AtomicUsize = AtomicUsize::new(0);
static PREPARES: AtomicUsize = AtomicUsize::new(0);
/// Which maps are drawn, from the update to the render thread, for each side.
static DRAWS: [AtomicU8; 2] = [const { AtomicU8::new(ALL) }; 2];
static PREPARED: AtomicU32 = AtomicU32::new(0);

fn limits() -> Option<Limits> {
    let goes = |part: &Part| part.is_in_place() && part.works();
    if crate::script_watch::cutscene_plays() {
        None
    } else if goes(&CASCADE_REST_FAST) {
        Some(Limits::FAST)
    } else {
        goes(&CASCADE_REST).then_some(Limits::CAREFUL)
    }
}

/// What the update copies of the border: for each map one less twice the number of all and its own.
fn border(all: f32, own: [f32; 4]) -> [f32; 4] {
    own.map(|own| 1.0 - (all + all + own))
}

unsafe extern "system" fn update(view: usize, camera: usize) {
    // SAFETY: the title's function with its own arguments.
    unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(usize, usize)>(UPDATES.load(Acquire))(view, camera) };
    if camera == 0 {
        return;
    }
    let title = Title(BASE.load(Acquire));
    // SAFETY: the update's thread, behind its own function, which has just read and written all of these: its side's block is nobody else's until the sides
    // change, and the render thread reads the other one.
    let (side, block, now) = unsafe {
        let side = (title.read::<i32>(SIDE) & 1) as usize;
        let block = title.0 + BLOCKS + side * BLOCK;
        let four = |at: usize, map: usize| ((block + at + map * 16) as *const [f32; 4]).read();
        let now = Now {
            limits: limits(),
            anew: title.says(CUT) || title.says(TIME_JUMPS),
            count: title.read(COUNT),
            half: title.read(HALF),
            texture: ((block + TEXTURE) as *const usize).read(),
            sun: ((block + SUN) as *const [[f32; 4]; 3]).read(),
            stands: ((camera + STANDS) as *const [f32; 3]).read(),
            holds: std::array::from_fn(|map| {
                let ([x, y, z, _], [across, up, ..]) = (four(BALLS, map), four(HALF_WIDTH, map));
                ([x, y, z], across.min(up))
            }),
        };
        (side, block, now)
    };
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let state = &mut *state;
    let prepared = PREPARED.load(Acquire);
    state.unseen = if prepared == state.prepared { state.unseen.saturating_add(1) } else { 0 };
    state.prepared = prepared;
    let now = Now { anew: now.anew || state.unseen >= UNSEEN, ..now };
    let (rests, why) = state.turns.one(&now);
    let mut draws = ALL;
    for (map, slice) in (THIRD..MAPS).zip(&mut state.slices) {
        // (A map that rests was drawn before, and its slice was taken then.)
        match slice {
            Some(slice) if rests == Some(map) => {
                // SAFETY: as above.
                unsafe { slice.goes_back(block, map) };
                draws &= !(1 << map);
            }
            // SAFETY: as above.
            _ => *slice = Some(unsafe { Slice::of(block, map) }),
        }
    }
    if draws != ALL {
        // SAFETY: as above; the update's own copies, made by it on this thread a moment ago.
        unsafe {
            title.write(COPIES[0], ((block + HALF_DEPTH) as *const [f32; 4]).read());
            title.write(COPIES[1], ((block + DEPTH) as *const [f32; 4]).read());
            title.write(COPIES[2], border(((block + BIAS) as *const f32).read(), ((block + BORDER) as *const [f32; 4]).read()));
        }
    }
    DRAWS[side].store(draws, Release);
    TIMES[why as usize].fetch_add(1, Relaxed);
}

unsafe extern "system" fn prepare(phase: usize) {
    // SAFETY: the title's function with its own argument.
    unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(usize)>(PREPARES.load(Acquire))(phase) };
    let title = Title(BASE.load(Acquire));
    // SAFETY: the title's own number, which the function has just read: the render thread has the other side.
    let side = ((unsafe { title.read::<i32>(SIDE) } ^ 1) & 1) as usize;
    PREPARED.fetch_add(1, Release);
    // (Taken, not read: should this come twice for one update, all maps are drawn with the views they have.)
    let draws = DRAWS[side].swap(ALL, AcqRel);
    if draws != ALL {
        let mask = (phase + MASK) as *mut u8;
        // SAFETY: the function has just written this byte; the recording threads, which read it, get their jobs later.
        unsafe { mask.write(mask.read() & draws) };
    }
}

fn said(times: [u64; WHYS]) -> Option<String> {
    let frames: u64 = times.iter().sum();
    let of = |why: Why| times[why as usize];
    (frames > of(Why::Held)).then(|| {
        format!(
            "the sun's far shadow maps: in {frames} frames the third rested {} times and the last {}; both were drawn in {} for the camera's way, in {} for its turning, in {} behind a cut or another sun, in {} as it was nobody's turn, in {} held off",
            of(Why::ThirdRests),
            of(Why::LastRests),
            of(Why::Way),
            of(Why::Edge),
            of(Why::Anew) + of(Why::WarmUp),
            of(Why::NobodysTurn),
            of(Why::Held)
        )
    })
}

/// For the log: how often which map rested since the last time, and what kept them from it.
pub(crate) fn line() -> Option<String> {
    said(std::array::from_fn(|why| TIMES[why].swap(0, Relaxed)))
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    // (Both are asked: each says for itself whether it is there.)
    let wanted: Vec<&Part> = [&CASCADE_REST, &CASCADE_REST_FAST].into_iter().filter(|part| part.wanted()).collect();
    if wanted.is_empty() {
        return;
    }
    let not = |why: &str| wanted.iter().for_each(|part| part.is_not(why));
    // SAFETY: code of the program mapped at `base`, by contract.
    let is = |at: usize, code: &[u8]| unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) == code };
    if let Some((at, _)) = CODE.iter().find(|(at, code)| !is(*at, code)) {
        return not(&format!("+{at:#x} is not the code expected"));
    }
    BASE.store(base, Release);
    // (In this order each that is in place alone changes nothing: with all maps drawn the first goes where it went, and without `update` none rests.)
    // SAFETY: by contract; the bytes are compared, and each function of ours has the signature of the one it stands before.
    let done = unsafe {
        super::change(base, FIRST, &FIRST_WAS, &FIRST_NEW, "the clearing of the sun's first map")
            .and_then(|()| super::before(base, &PREPARE, prepare as *const () as usize, &PREPARES, "which of the sun's maps are drawn"))
            .and_then(|()| super::before(base, &UPDATE, update as *const () as usize, &UPDATES, "where the sun's maps lie"))
    };
    match done {
        Ok(()) => {
            for part in &wanted {
                part.is_there(if std::ptr::eq(*part, &CASCADE_REST) {
                    "the two far maps of the sun's shadows take turns, the nearer of them at low speed"
                } else {
                    "the two far maps of the sun's shadows take turns, at speed too"
                });
            }
        }
        Err(e) => not(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUN_AT: [[f32; 4]; 3] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

    fn now(x: f32) -> Now {
        let holds = [(3.0, 2.0), (8.0, 6.0), (30.0, 25.0), (100.0, 90.0)].map(|(ahead, half)| ([x + ahead, 0.0, 0.0], half));
        Now { limits: Some(Limits::CAREFUL), anew: false, count: 4, half: 0, texture: 7, sun: SUN_AT, stands: [x, 0.0, 0.0], holds }
    }

    /// Turns that are warm, at 0.
    fn warm() -> Turns {
        let mut turns = Turns::new();
        assert_eq!(turns.one(&now(0.0)).1, Why::Anew);
        for _ in 0..WARM_UP {
            assert_eq!(turns.one(&now(0.0)), (None, Why::WarmUp));
        }
        turns
    }

    #[test]
    fn the_two_far_maps_take_turns_and_never_rest_twice_running() {
        let mut turns = warm();
        let rested: Vec<_> = (0..8).map(|n| turns.one(&now(n as f32 * 0.02)).0).collect();
        assert_eq!(rested, [Some(2), Some(3), Some(2), Some(3), Some(2), Some(3), Some(2), Some(3)]);
    }

    #[test]
    fn with_three_maps_the_third_rests_in_every_other_frame_and_with_two_none() {
        let with = |count: i32| {
            let mut turns = Turns::new();
            (0..WARM_UP + 5).map(|_| turns.one(&Now { count, ..now(0.0) }).0).skip(WARM_UP as usize + 1).collect::<Vec<_>>()
        };
        assert_eq!(with(3), [Some(2), None, Some(2), None]);
        assert_eq!(with(2), [None; 4]);
    }

    #[test]
    fn at_speed_the_third_map_rests_only_with_the_fast_part() {
        // 0.3 metres a frame: 18 metres a second at 60 frames.
        let drive = |limits: Limits| {
            let mut turns = warm();
            (1..=4).map(|n| turns.one(&Now { limits: Some(limits), ..now(n as f32 * 0.3) })).collect::<Vec<_>>()
        };
        assert_eq!(drive(Limits::CAREFUL), [(None, Why::Way), (Some(3), Why::LastRests), (None, Why::Way), (Some(3), Why::LastRests)]);
        assert_eq!(drive(Limits::FAST).iter().map(|one| one.0).collect::<Vec<_>>(), [Some(2), Some(3), Some(2), Some(3)]);
        // And past every limit both are drawn.
        let mut turns = warm();
        assert!((1..=4).all(|n| turns.one(&Now { limits: Some(Limits::FAST), ..now(n as f32 * 1.5) }) == (None, Why::Way)));
    }

    #[test]
    fn a_map_that_would_lack_a_wide_strip_is_drawn() {
        let mut turns = warm();
        // The camera stands and turns: what the third map holds goes aside by 2 metres of 25, what the last one holds by 2 of 90.
        let turned = |aside: f32| {
            let mut now = now(0.0);
            now.holds.iter_mut().for_each(|(middle, _)| middle[1] = aside);
            now
        };
        assert_eq!(turns.one(&turned(2.0)), (None, Why::Edge));
        assert_eq!(turns.one(&turned(4.0)), (Some(3), Why::LastRests));
        // It is measured from where the map was drawn last, not from the frame before.
        assert_eq!(turns.one(&turned(4.5)), (Some(2), Why::ThirdRests));
        let broken = Now { stands: [f32::NAN; 3], ..turned(4.5) };
        assert_eq!(turns.one(&broken), (None, Why::Way));
    }

    #[test]
    fn what_makes_the_maps_anew_draws_all_and_a_while_longer() {
        let sun = [[0.99, 0.14, 0.0, 0.0], [-0.14, 0.99, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        for other in [Now { anew: true, ..now(0.0) }, Now { half: 1, ..now(0.0) }, Now { texture: 8, ..now(0.0) }, Now { sun, ..now(0.0) }] {
            let mut turns = warm();
            assert_eq!(turns.one(&now(0.0)).0, Some(2));
            assert_eq!(turns.one(&other), (None, Why::Anew));
            // (What it is like now stays.)
            let after = Now { anew: false, ..other };
            assert!((0..WARM_UP).all(|_| turns.one(&after) == (None, Why::WarmUp)));
            assert!(turns.one(&after).0.is_some());
        }
        let mut turns = warm();
        assert_eq!(turns.one(&Now { limits: None, ..now(0.0) }), (None, Why::Held));
        assert!((0..WARM_UP).all(|_| turns.one(&now(0.0)) == (None, Why::WarmUp)));
        // The sun's own way in a frame is no jump.
        let mut a_little = SUN_AT;
        a_little[0][1] = 4.0e-5;
        assert!(!sun_jumped(&SUN_AT, &a_little) && sun_jumped(&SUN_AT, &sun));
    }

    #[test]
    fn a_slice_comes_back_to_its_own_map_and_touches_no_other() {
        let mut block: Vec<u128> = (0..BLOCK as u128 / 16).map(|n| n * 0x0101_0101_0101_0101).collect();
        let was = block.clone();
        let at = block.as_mut_ptr() as usize;
        // SAFETY: a block of our own of the title's size.
        unsafe {
            let slice = Slice::of(at, 2);
            block.fill(0);
            slice.goes_back(at, 2);
        }
        let (was, is) = (bytes(&was), bytes(&block));
        let of_map = |map: usize| {
            let mut places = vec![(VIEWS + map * VIEW, VIEW)];
            places.extend(FOURS.iter().map(|at| (at + map * 16, 16)));
            places.extend(ONES.iter().map(|at| (at + map * 4, 4)));
            places
        };
        let ours = of_map(2);
        for (n, (was, is)) in was.iter().zip(is).enumerate() {
            let in_it = ours.iter().any(|(from, long)| (*from..from + long).contains(&n));
            assert_eq!(is, if in_it { *was } else { 0 }, "{n:#x}");
        }
        // No two maps share a byte, and all of them lie in front of what is of no map.
        let mut all: Vec<_> = (0..MAPS).flat_map(of_map).collect();
        all.sort_unstable();
        assert!(all.windows(2).all(|two| two[0].0 + two[0].1 <= two[1].0) && all.last().is_some_and(|(from, long)| from + long <= TEXTURE));
    }

    fn bytes(of: &[u128]) -> Vec<u8> {
        of.iter().flat_map(|n| n.to_ne_bytes()).collect()
    }

    #[test]
    fn the_first_map_still_clears_all_where_all_are_drawn() {
        // Only the two bytes that compare and the kind of jump are other ones; the way is the same: title+0x111c6d4.
        assert_eq!(FIRST_WAS[4..], FIRST_NEW[4..]);
        let way = i32::from_le_bytes(FIRST_NEW[4..].try_into().unwrap());
        assert_eq!((FIRST + 8).wrapping_add_signed(way as isize), 0x111_C6D4);
        // What the title asks and what it is asked now, for each map with all drawn (1) and with one missing (0).
        for (map, all) in (0..4u32).flat_map(|map| [(map, 1u32), (map, 0)]) {
            assert_eq!(map < all, map == 0 && all == 1);
        }
    }

    #[test]
    fn the_copies_are_what_the_title_works_out() {
        assert_eq!(border(0.25, [0.125, 0.25, 0.0, 0.5]), [0.375, 0.25, 0.5, 0.0]);
    }

    #[test]
    fn the_line_says_who_rested_and_nothing_while_all_is_held_off() {
        let mut times = [0; WHYS];
        times[Why::Held as usize] = 300;
        assert_eq!(said(times), None);
        times[Why::ThirdRests as usize] = 20;
        times[Why::LastRests as usize] = 140;
        times[Why::Way as usize] = 120;
        let line = said(times).unwrap();
        assert!(line.contains("in 580 frames the third rested 20 times and the last 140; both were drawn in 120 for the camera's way"), "{line}");
    }
}