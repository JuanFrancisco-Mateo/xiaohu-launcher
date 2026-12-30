//! The waves of the shallow water rest between two of their own steps (`XIAOHU_NATIVE_PC_WAVE_REST=1`; off until it is measured).
//!
//! Around the camera the title works out how things stir the water, on two grids, one within the other. Its waves go on in steps of a thirtieth of a second,
//! but in every frame it moves both grids to the camera, blends in what lies under the water and works out the step under way once more, from the same
//! state. With more than 30 frames a second most of that comes to what is there already. Here a grid stays where its step began ([`HELD_WITHIN`]), and as
//! long as nothing else feeds it, what was worked out for the step stays too.
//!
//! This is for water in the picture. [`super::water_rest`] is for a picture without, and leaves all of the title's water out; the two go together.
//!
//! **When not.** For two seconds behind a cut, a load or a pause; when a grid is set up anew, a step begins, the camera went farther than that, or a boat, a
//! swimmer, a wave of a script's or anything else that stirs the water has moved ([`Made`]).
//!
//! The places in the engine and the rule are taken over from another project (`native/NOTICE.md`).
use std::hash::{DefaultHasher, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;

use super::parts::WAVE_REST;
use super::probe_rest::{Beat, CUT, TIME_JUMPS, Title, leads};

/// Four functions of the title's: where a frame's view lies (it says where the grids are to be), what lies under the water, how the grids move with it, and
/// the waves. Each has one call that ours stands in, and the calls are the title's own.
const VIEW: usize = 0x1F9_1490;
const BLEND: usize = 0x2E6_9A50;
const TRAILS: usize = 0x5_A760;
const WAVES: usize = 0xAA_2D40;
const CALLS: [(usize, [u8; 5]); 4] = [
    (0x262_2217, [0xE8, 0x74, 0xF2, 0x96, 0xFF]),
    (0x2E7_97CE, [0xE8, 0x7D, 0x02, 0xFF, 0xFF]),
    (0xAA_2B56, [0xE8, 0x05, 0x7C, 0x5B, 0xFF]),
    (0xAA_2A9A, [0xE8, 0xA1, 0x02, 0x00, 0x00]),
];

/// The two grids, the coarse one first, and in each: its buffers of states, two bytes that say it is set up anew, how far it moved in a step (for each side),
/// the time left over of a step, the number of the step, what feeds it, and the bodies in it (for each side) with their turn.
const GRIDS: [usize; 2] = [0xA4D_C080, 0xA6F_C7E0];
const COARSE: usize = 0;
const STATES: usize = 0x70;
const SET_UP: [usize; 2] = [0x34, 0x2_D1C0];
const MOVED: [usize; 2] = [0x2_D2B0, 0x2_D2B8];
const LEFT: usize = 0x2_D2C8;
const TURN: usize = 0x2_D2E4;
const PLANES: usize = 0x9_D318;
const STIRRED: usize = 0x9_D320;
const BODIES: usize = 0x2_D2F4;
const BODIES_OF_THE_NEXT: usize = 0x3_8010;
const BODIES_TURN: usize = 0x9_D310;
const STIRRED_BY_SCRIPTS: usize = 0x92D_B3B0;
const NO_BODIES: usize = 0x7C8_226A;
const HULLS: usize = 0x7EC_81EC;

/// The frame's clock (ms), and behind it the frame's step (s). A step of the waves takes so long.
const CLOCK: usize = 0xABB_EF40;
const SECONDS: usize = CLOCK + 0xC;
const STEP: f32 = 1.0 / 30.0;

/// Where the grids are to be, for this frame and the next: four places, of which the last is the fine grid's; and the clock they are of.
const SIDE: usize = 0x76A_AACC;
const CENTRES: usize = 0x76B_8A10;
const CENTRES_OF_THE_NEXT: usize = 0x1E0;
const CENTRES_CLOCK: usize = 0x20;
/// So far from the camera (metres, each way) a grid may stay until its next step.
const HELD_WITHIN: f32 = 3.0;

const CODE: [(usize, &[u8]); 9] = [
    (VIEW, &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE]),
    (BLEND, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x80, 0x08, 0, 0]),
    (TRAILS, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x30]),
    (WAVES, &[0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28]),
    (CUT, &[0x80, 0x3D, 0x61, 0xBA, 0x73, 0x06, 0, 0x0F, 0x84, 0x03, 0xE7, 0xD7, 0x02, 0xB0, 0x01, 0xC3]),
    (TIME_JUMPS, &[0x8B, 0x05, 0x6A, 0x4B, 0x81, 0x05, 0x89, 0xC1, 0xF7, 0xD9, 0x0F, 0x48, 0xC8]),
    // The constant the title takes for a step ([`STEP`]).
    (0x615_B6B4, &[0x89, 0x88, 0x08, 0x3D]),
    // vaddss xmm1, xmm1, dword ptr [rcx+8]; cmp byte ptr [rcx+34h], 0.
    (0x4FE_FB58, &[0xC5, 0xF2, 0x58, 0x49, 0x08]),
    (0x2E6_9470, &[0x80, 0x79, 0x34, 0x00]),
];
/// As [`super::probe_rest`]'s: the place, where the displacement stands that leads there, what the instruction has behind it.
const NAMED_AT: [(usize, usize, usize); 16] = [
    (VIEW, 0x262_2218, 0),
    (BLEND, 0x2E7_97CF, 0),
    (TRAILS, 0xAA_2B57, 0),
    (WAVES, 0xAA_2A9B, 0),
    (GRIDS[0], 0x2E7_97CA, 0),
    (GRIDS[1], 0x2E7_97E1, 0),
    (GRIDS[0] + TURN, 0x2E6_9AF7, 0),
    (SECONDS, 0x2E6_94A6, 0),
    (CLOCK, 0x222_6744, 0),
    (CLOCK, 0x84_4320, 0),
    (CENTRES, 0x84_42FF, 0),
    (CENTRES, 0x1F9_14B3, 0),
    (SIDE, 0x4E6_0057, 0),
    (STIRRED_BY_SCRIPTS, 0x88_D62A, 0),
    (NO_BODIES, 0x62_B462, 0),
    (HULLS, 0xAA_3C5E, 0),
];
/// Distances inside a grid that the title's code has as numbers: where they stand.
const FIELDS: [(usize, usize); 14] = [
    (0xAA_2A2A, SET_UP[1]),
    (0xAA_2E7C, TURN),
    (0x5_A770, TURN),
    (0x5_A77E, MOVED[0]),
    (0x5_A787, MOVED[1]),
    (0x2E6_94B4, LEFT - 8),
    (0x13A_8706, LEFT),
    (0x534_B703, PLANES),
    (0x62_AAFC, STIRRED),
    (0x62_B430, BODIES_TURN),
    (0x62_B449, BODIES_OF_THE_NEXT),
    (0x62_B450, BODIES),
    (0x1F9_14CE, CENTRES_OF_THE_NEXT),
    (0x2E6_9B0C, GRIDS[1] - GRIDS[0] + STATES),
];

/// Lists of what feeds a grid: where the count stands in one, where the first thing, and how large each is. No more of one is looked at than [`MOST`].
struct List {
    count: usize,
    first: usize,
    each: usize,
}
const OF_PLANES: List = List { count: 4, first: 8, each: 0x18 };
const OF_STIRS: List = List { count: 4, first: 0x10, each: 0x20 };
const OF_SCRIPTS: List = List { count: 0x20, first: 0x30, each: 0x20 };
const MOST: usize = 0x100;

impl List {
    /// # Safety
    /// `list` is nought or such a list of the title's.
    unsafe fn adds(&self, list: usize, to: &mut DefaultHasher) {
        // SAFETY: by contract.
        let count = if list == 0 { 0 } else { unsafe { ((list + self.count) as *const i32).read_unaligned() } };
        let count = usize::try_from(count).unwrap_or(0).min(MOST);
        to.write_usize(count);
        if count > 0 {
            // SAFETY: by contract; so many things of that size stand there.
            to.write(unsafe { std::slice::from_raw_parts((list + self.first) as *const u8, count * self.each) });
        }
    }
}

type Centres = [[f32; 2]; 4];

fn centres([coarse, fine]: [[f32; 2]; 2]) -> Centres {
    [coarse, coarse, coarse, fine]
}

/// What a grid's waves were worked out from.
#[derive(Clone, Copy, PartialEq)]
struct Made {
    states: [usize; 2],
    turn: u32,
    moved: [f32; 2],
    /// Of the fine grid, whose edge is the coarse one's: how often that was worked out.
    edges: u32,
    fed_by: u64,
    /// Bodies and hulls. Fewer of them than when it was worked out change nothing before the next step.
    moving: [i32; 2],
}

impl Made {
    /// # Safety
    /// On a thread of the title's that works at the water, for the grid at `grid`.
    unsafe fn now(title: Title, grid: usize, edges: u32) -> Made {
        // SAFETY: by contract; the title's own data, which its functions around read the same way.
        unsafe {
            let turn = title.read::<u32>(grid + TURN);
            let last = 4 * (1 - (turn as usize & 1));
            let mut fed_by = DefaultHasher::new();
            OF_PLANES.adds(title.read(grid + PLANES), &mut fed_by);
            let stirred = title.read::<usize>(grid + STIRRED);
            OF_STIRS.adds(stirred, &mut fed_by);
            OF_SCRIPTS.adds(if stirred == 0 { 0 } else { title.read(STIRRED_BY_SCRIPTS) }, &mut fed_by);
            let moving = if title.read::<u8>(NO_BODIES) & 1 == 1 {
                [0; 2]
            } else {
                let of_this_frame = 1 - (title.read::<u32>(grid + BODIES_TURN) as usize & 1);
                [title.read(grid + BODIES + BODIES_OF_THE_NEXT * of_this_frame), title.read(HULLS)]
            };
            Made { states: title.read(grid + STATES), turn, moved: MOVED.map(|field| title.read(grid + field + last)), edges, fed_by: fed_by.finish(), moving }
        }
    }

    /// # Safety
    /// As [`Made::now`].
    unsafe fn is_the_step_of(&self, title: Title, grid: usize) -> bool {
        // SAFETY: by contract.
        unsafe { self.states == title.read::<[usize; 2]>(grid + STATES) && self.turn == title.read::<u32>(grid + TURN) }
    }

    fn is_where(&self, now: &Made) -> bool {
        (self.states, self.turn, self.moved) == (now.states, now.turn, now.moved)
    }

    fn holds_all_of(&self, now: &Made) -> bool {
        self.moving.iter().zip(now.moving).all(|(made, now)| *made >= now) && Made { moving: self.moving, ..*now } == *self
    }
}

/// # Safety
/// As [`Made::now`].
unsafe fn a_step_begins(title: Title, grid: usize, seconds: f32) -> bool {
    // SAFETY: by contract.
    unsafe { title.read::<f32>(grid + LEFT) + seconds.min(STEP) >= STEP }
}

#[derive(Clone, Copy)]
struct Grid {
    made: Option<Made>,
    centre: [f32; 2],
    in_place: bool,
    rests: bool,
}

struct Water {
    beat: Beat,
    calm: bool,
    grids: [Grid; 2],
    coarse_runs: u32,
    viewed: Option<Instant>,
}

impl Water {
    const fn new() -> Water {
        Water { beat: Beat::new(0), calm: true, grids: [Grid { made: None, centre: [0.0; 2], in_place: false, rests: false }; 2], coarse_runs: 0, viewed: None }
    }

    /// The frame's view is about to be set up: a grid whose step goes on stays where it is.
    ///
    /// # Safety
    /// On the thread that sets up the view.
    unsafe fn stays(&mut self, title: Title, may_rest: bool, now: Instant) {
        // SAFETY: by contract; the title's own data.
        unsafe {
            let at = CENTRES + CENTRES_OF_THE_NEXT * (1 - (title.read::<u32>(SIDE) as usize & 1));
            let passed = self.viewed.replace(now).map_or(STEP, |last| now.saturating_duration_since(last).as_secs_f32());
            // (Where the clock has not gone on yet, the frame's step is still the last one's.)
            let seconds = if title.read::<u32>(CLOCK) == title.read::<u32>(at + CENTRES_CLOCK) { passed } else { title.read(SECONDS) };
            let [.., coarse, fine] = title.read::<Centres>(at);
            for ((grid, rva), asked) in self.grids.iter_mut().zip(GRIDS).zip([coarse, fine]) {
                let near = grid.centre.iter().zip(asked).all(|(held, asked)| (held - asked).abs() <= HELD_WITHIN);
                let goes_on = grid.made.is_some_and(|made| made.is_the_step_of(title, rva)) && !a_step_begins(title, rva, seconds);
                if !(may_rest && near && goes_on) {
                    grid.centre = asked;
                }
            }
            let held = self.grids.map(|grid| grid.centre);
            if held != [coarse, fine] {
                title.write(at, centres(held));
            }
        }
    }

    /// Whether what lies under the water stays as it was blended.
    ///
    /// # Safety
    /// As [`Made::now`].
    unsafe fn leaves_the_blend(&mut self, title: Title, may_rest: bool) -> bool {
        let made = &mut self.grids[COARSE].made;
        // SAFETY: by contract.
        let goes_on = unsafe { made.is_some_and(|made| made.is_the_step_of(title, GRIDS[COARSE])) && !a_step_begins(title, GRIDS[COARSE], title.read(SECONDS)) };
        if !(may_rest && goes_on) {
            *made = None;
        }
        may_rest && goes_on
    }

    /// For grid `which`: whether it is moved, and whether its waves are worked out ([`Grid::rests`]).
    ///
    /// # Safety
    /// As [`Made::now`].
    unsafe fn chooses(&mut self, title: Title, which: usize, may_rest: bool) -> bool {
        // SAFETY: by contract.
        let (now, set_up) = unsafe {
            let edges = if which == COARSE { 0 } else { self.coarse_runs };
            (Made::now(title, GRIDS[which], edges), SET_UP.iter().any(|field| title.read::<u8>(GRIDS[which] + field) != 0))
        };
        let grid = &mut self.grids[which];
        grid.in_place = may_rest && !set_up && grid.made.is_some_and(|made| made.is_where(&now));
        grid.rests = grid.in_place && grid.made.is_some_and(|made| made.holds_all_of(&now));
        if !grid.rests {
            grid.made = Some(now);
            self.coarse_runs = self.coarse_runs.wrapping_add(u32::from(which == COARSE));
        }
        FRAMES[usize::from(grid.rests)].fetch_add(1, Relaxed);
        grid.in_place
    }
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static PLACED: AtomicBool = AtomicBool::new(false);
static WATER: Mutex<Water> = Mutex::new(Water::new());
/// Grids since the last line: worked out, and left.
static FRAMES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn water() -> MutexGuard<'static, Water> {
    WATER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// (Until all four are in place each does only what the title's own does.)
fn works() -> bool {
    PLACED.load(Acquire) && WAVE_REST.works()
}

fn which(title: Title, grid: usize) -> Option<usize> {
    GRIDS.iter().position(|rva| title.0 + rva == grid)
}

unsafe extern "system" fn view(windows: usize) -> usize {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    let title = Title(BASE.load(Acquire));
    let (now, began) = (Instant::now(), BEGAN.get_or_init(Instant::now));
    let now_us = now.saturating_duration_since(*began).as_micros() as u64;
    // SAFETY: we stand in for the title's own call, on its thread.
    unsafe {
        let cut = title.says(CUT) || title.says(TIME_JUMPS);
        let mut water = water();
        water.beat.frame(now_us, cut);
        water.calm = water.beat.is_calm(now_us) || crate::script_watch::cutscene_plays();
        let may_rest = works() && !water.calm;
        water.stays(title, may_rest, now);
        drop(water);
        std::mem::transmute::<usize, unsafe extern "system" fn(usize) -> usize>(title.0 + VIEW)(windows)
    }
}

unsafe extern "system" fn blend() {
    let title = Title(BASE.load(Acquire));
    // SAFETY: as above.
    unsafe {
        let left = {
            let mut water = water();
            let may_rest = works() && !water.calm;
            water.leaves_the_blend(title, may_rest)
        };
        if !left {
            std::mem::transmute::<usize, unsafe extern "system" fn()>(title.0 + BLEND)();
        }
    }
}

unsafe extern "system" fn trails(grid: usize, context: usize, read: usize, written: usize, width: u32, height: u32) {
    let title = Title(BASE.load(Acquire));
    // SAFETY: as above, with the title's arguments.
    unsafe {
        let in_place = which(title, grid).is_some_and(|which| {
            let mut water = water();
            let may_rest = works() && !water.calm;
            water.chooses(title, which, may_rest)
        });
        if !in_place {
            let original: unsafe extern "system" fn(usize, usize, usize, usize, u32, u32) = std::mem::transmute(title.0 + TRAILS);
            original(grid, context, read, written, width, height);
        }
    }
}

unsafe extern "system" fn waves(grid: usize, context: usize, emptied: u32, seconds: *mut f32) {
    let title = Title(BASE.load(Acquire));
    let rests = which(title, grid).is_some_and(|which| std::mem::take(&mut water().grids[which].rests));
    if !rests {
        // SAFETY: as above, with the title's arguments.
        unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(usize, usize, u32, *mut f32)>(title.0 + WAVES)(grid, context, emptied, seconds) };
    }
}

/// For the log: how often a grid's waves were worked out since the last time, and how often they were left.
pub(crate) fn line() -> Option<String> {
    let [ran, rested] = [0, 1].map(|n: usize| FRAMES[n].swap(0, Relaxed));
    (ran + rested > 0).then(|| format!("the shallow water: its waves worked out {ran} times, and left as they were {rested} times (two grids a frame)"))
}

/// # Safety
/// As [`super::install`].
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: code of the program mapped at `base`, by contract.
    let code = |rva: usize, len: usize| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, len) };
    let four = |rva: usize| -> [u8; 4] { code(rva, 4).try_into().unwrap_or_default() };
    let mut known = CODE.iter().copied().chain(CALLS.iter().map(|(rva, bytes)| (*rva, &bytes[..])));
    if let Some((rva, _)) = known.find(|(rva, bytes)| code(*rva, bytes.len()) != *bytes) {
        return Err(format!("+{rva:#x} is not the code expected"));
    }
    if let Some((place, at, _)) = NAMED_AT.iter().find(|&&(place, at, after)| leads(at, four(at), after) != place) {
        return Err(format!("the code at +{at:#x} does not name +{place:#x}"));
    }
    if let Some((at, field)) = FIELDS.iter().find(|(at, field)| u32::from_le_bytes(four(*at)) as usize != *field) {
        return Err(format!("the code at +{at:#x} does not have {field:#x}"));
    }
    BASE.store(base, Release);
    let ours = [view as *const () as usize, blend as *const () as usize, trails as *const () as usize, waves as *const () as usize];
    for ((rva, bytes), hook) in CALLS.iter().zip(ours) {
        // SAFETY: by contract; a direct call, compared, for one of ours with the same arguments.
        unsafe { xiaohu_native_loader::call_site(base + rva, bytes, hook) }.map_err(|e| format!("+{rva:#x}: {e}"))?;
    }
    PLACED.store(true, Release);
    Ok(())
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    if !WAVE_REST.wanted() {
        return;
    }
    // SAFETY: by contract.
    match unsafe { place(base) } {
        Ok(()) => WAVE_REST.is_there("the waves of the shallow water rest between two of their own steps"),
        Err(e) => WAVE_REST.is_not(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Room for the title's data at the places it has it.
    fn title() -> Title {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        let of_grids = GRIDS.iter().flat_map(|grid| [0, LEFT, BODIES, BODIES + BODIES_OF_THE_NEXT, PLANES, SET_UP[1]].map(|field| grid + field));
        // SAFETY: memory of our own, which stays.
        unsafe {
            let base = VirtualAlloc(std::ptr::null(), 0xABC_0000, MEM_RESERVE, PAGE_READWRITE) as usize;
            assert_ne!(base, 0);
            for at in of_grids.chain([SIDE, CENTRES, CENTRES + CENTRES_OF_THE_NEXT, STIRRED_BY_SCRIPTS, NO_BODIES, HULLS, CLOCK]) {
                assert!(!VirtualAlloc((base + (at & !0xFFF)) as *const _, 0x2000, MEM_COMMIT, PAGE_READWRITE).is_null());
            }
            Title(base)
        }
    }

    /// A frame of `seconds` with the camera at `x`, as the title goes through it: whether the blend was left, and for each grid whether it stayed in place and
    /// whether its waves rested.
    fn frame(water: &mut Water, title: Title, seconds: f32, x: f32, may_rest: bool) -> (bool, [[bool; 2]; 2]) {
        unsafe {
            let side = title.read::<u32>(SIDE) ^ 1;
            title.write(SIDE, side);
            let at = CENTRES + CENTRES_OF_THE_NEXT * (1 - side as usize);
            title.write(at, centres([[x, 0.0]; 2]));
            title.write(at + CENTRES_CLOCK, 1u32);
            title.write(CLOCK, 2u32);
            title.write(SECONDS, seconds);
            water.stays(title, may_rest, Instant::now());
            let given = title.read::<Centres>(at);
            let left = water.leaves_the_blend(title, may_rest);
            let grids = [0, 1].map(|which| {
                let grid = GRIDS[which];
                let (sum, turn) = (title.read::<f32>(grid + LEFT) + seconds.min(STEP), title.read::<u32>(grid + TURN));
                let steps = sum >= STEP;
                title.write(grid + LEFT, if steps { sum - STEP } else { sum });
                title.write(grid + TURN, turn + u32::from(steps));
                // (How far the grid lies from where the step began it.)
                let last = 4 * (1 - ((turn + u32::from(steps)) as usize & 1));
                title.write(grid + MOVED[0] + last, given[2 + which][0]);
                let in_place = water.chooses(title, which, may_rest);
                [in_place, std::mem::take(&mut water.grids[which].rests)]
            });
            (left, grids)
        }
    }

    #[test]
    fn the_step_is_the_one_in_the_titles_constant() {
        let at = CODE.iter().find(|(rva, _)| *rva == 0x615_B6B4).unwrap();
        assert_eq!(at.1, STEP.to_le_bytes());
    }

    #[test]
    fn at_sixty_frames_every_other_one_rests_and_the_grid_waits_for_its_step() {
        let (title, mut water) = (title(), Water::new());
        let mut rested = 0;
        for n in 0..240 {
            let (left, grids) = frame(&mut water, title, 1.0 / 60.0, 0.05 * n as f32, true);
            assert!(grids.iter().all(|[in_place, rests]| in_place == rests) && grids[0] == grids[1], "{n}");
            assert!(left || !grids[0][1], "{n}: nothing rests over a blend that was made anew");
            rested += u32::from(grids[0][1]);
        }
        assert!((115..=122).contains(&rested), "{rested}");
    }

    #[test]
    fn at_thirty_frames_and_held_off_nothing_rests() {
        let (title, mut water) = (title(), Water::new());
        assert!((0..60).all(|n| frame(&mut water, title, 1.0 / 30.0, n as f32, true) == (false, [[false; 2]; 2])));
        assert!((0..60).all(|n| frame(&mut water, title, 1.0 / 120.0, n as f32 * 0.01, false) == (false, [[false; 2]; 2])));
    }

    #[test]
    fn a_body_that_comes_and_a_camera_that_went_far_are_not_waited_for() {
        let (title, mut water) = (title(), Water::new());
        let mut one = |x: f32| frame(&mut water, title, 0.001, x, true).1;
        one(0.0);
        assert_eq!(one(0.0), [[true; 2]; 2]);
        unsafe { title.write(HULLS, 1i32) };
        assert_eq!(one(0.0), [[true, false]; 2], "the grid stays, its waves do not");
        assert_eq!(one(0.0), [[true; 2]; 2]);
        unsafe { title.write(HULLS, 0i32) };
        assert_eq!(one(0.0), [[true; 2]; 2], "one that went changes nothing before the next step");
        assert_eq!(one(2.9), [[true; 2]; 2]);
        assert_eq!(one(3.1), [[false; 2]; 2]);
        unsafe { title.write(GRIDS[1] + SET_UP[1], 1u8) };
        assert_eq!(one(3.1), [[true; 2], [false; 2]]);
    }
}