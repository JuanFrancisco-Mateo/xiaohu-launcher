//! The two caches of bounced light are made anew at the console's pace (`XIAOHU_NATIVE_PC_PROBE_REST=1`; off until it is measured).
//!
//! With ray tracing the title keeps bounced light in two caches around the camera: one for the surfaces in view, one for what the rays hit. In every frame it
//! looks through both, chooses cells to renew, traces for them and lights them. It does so once a frame, so 30 times a second on the console and twice as
//! often here with 60 frames. `render/gi_pace.rs` leaves out a part of that (the look for changed light, and some of the cells); here a frame between two of
//! the console's leaves out all of it, on the card and in the recording. What is read from the caches stays what the last run wrote.
//!
//! **How.** One function a frame gets the caches ready ([`UPDATE`]) and says in a byte that they are at work ([`AT_WORK`]). The 21 places that record a part
//! of the work ask that byte. Here they ask one of ours ([`Own::at_work`]), which says no in a frame that rests. Two things must go on in such a frame:
//! the constants of the frame ([`tables`]), and the list of small lights the frame hands over: it has two sides that take turns, together with the sides of
//! the caches. As the caches' sides stand still at rest, the places that go by the list ask for a side of ours ([`Own::side`]).
//!
//! **When not.** Under 40 frames a second nothing rests, nor for two seconds after a load, a cut, a jump of the clock, a flash of lightning or a step into or
//! out of a building, nor in cutscenes, nor in a frame in which a lamp near the camera comes or goes (a shot, headlights). Without ray tracing the title has no
//! work to leave out, and is left alone.
//!
//! The places in the engine and the way are taken over from another project (`native/NOTICE.md`), the clock is [`super::water_rest`]'s.
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};

use xiaohu_native_game::hooks::Function;

use super::beats::{self, Who};
use super::parts::PROBE_REST;
use super::water_rest::{PERIOD_US, Turn};

/// `update()`: the caches of a frame (push r14; push rsi; push rdi; push rbx; sub rsp, 0E8h), called once a frame.
const UPDATE: Function = Function { rva: 0x22_CBA0, entry: &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0xE8, 0, 0, 0], rip_relative: &[] };
/// `tables()`: records the first part of the work (push rsi; push rdi; push rbx; sub rsp, 40h), and before it the constants, by [`CONSTANTS`].
const TABLES: Function = Function { rva: 0x358_9A40, entry: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40], rip_relative: &[] };
const CONSTANTS: usize = 0x357_3AD0;
/// Questions the update itself asks: whether there are rays, whether the camera was cut, whether the clock jumped.
pub(super) const RAYS: usize = 0x22_9B60;
pub(super) const CUT: usize = 0x202_E660;
pub(super) const TIME_JUMPS: usize = 0x356_5E20;

/// What the update leaves: the caches are at work; and of the last run that everything had to be made anew, that there was a cut, that it was in a hurry.
const AT_WORK: usize = 0x876_D283;
const ANEW: [usize; 3] = [0x876_D281, 0x876_D282, 0x876_D284];
/// With one of these at 1 or above, all cells are wanted at once.
const ALL_AT_ONCE: [usize; 2] = [0xAB4_8E98, 0xAB4_8EA0];
/// The side of the caches' tables; that of the smoke's light, which turns in every frame; and the count of the frames (16 bits).
const SIDE: usize = 0x876_AA30;
const SMOKE_SIDE: usize = 0x876_AA0C;
const FRAMES_SEEN: usize = 0x876_AA34;
/// The two sides of the frame's list of small lights: so many of 28 bytes, and behind them how many there are.
const LISTS: usize = 0x876_AA80;
const LIST: usize = 0xE04;
const COUNT: usize = 0xE00;
const LIGHT: usize = 28;
const MOST_LIGHTS: usize = COUNT / LIGHT;
/// The first two have a place of their own (the player's light is one). This word is [`NO_LIGHT`] while there is none.
const FIXED_LIGHTS: usize = 2;
const LIGHT_KIND: usize = 0x18;
const NO_LIGHT: u32 = 1;
/// The list that is drawn into the caches, and how many are in it.
const DRAWN: usize = 0x876_D2E0;
const DRAWN_COUNT: usize = 0x876_E0E0;
/// Where the boxes of the two caches lie (five corners each), and behind each where they lay before.
const BOXES: [usize; 2] = [0x876_D0A0, 0x876_D190];
const BEFORE: usize = 0x50;
type Corners = [[f32; 4]; 5];

/// `cmp byte ptr [AT_WORK], 1`, of whoever records a part of the work. (Five more that ask it light the smoke, and three draw the list of lights: they go on.)
#[rustfmt::skip]
const ASKED_BY: [usize; 21] = [
    0x357_44E7, 0x357_4BFA, 0x357_5943, 0x357_650C, 0x357_97D7, 0x357_A048, 0x357_A8F7, 0x357_ACB7, 0x357_B9A3, 0x357_C1D7, 0x357_C7E7,
    0x357_CCBA, 0x357_DA90, 0x358_05CC, 0x358_3EF4, 0x358_4540, 0x358_50D7, 0x358_55F0, 0x358_8117, 0x358_86F7, 0x358_9E7C,
];
/// A read of [`SIDE`] by whoever writes or draws the list of lights: `mov edx`, `mov eax`, `mov ecx` or `sub eax, dword ptr [SIDE]`.
const SIDE_READ_BY: [(usize, [u8; 2]); 8] = [
    (0x1E_6D06, [0x8B, 0x15]),
    (0x1E_6F72, [0x8B, 0x05]),
    (0x203_00FD, [0x8B, 0x05]),
    (0x203_0147, [0x8B, 0x05]),
    (0x358_41F2, [0x2B, 0x05]),
    (0x358_42E8, [0x8B, 0x0D]),
    (0x358_D0C0, [0x8B, 0x05]),
    (0x358_D0E5, [0x2B, 0x05]),
];

/// What the light of the place goes by: how far indoors the camera is, the building and the room, a flash of lightning, how far the clock went in a frame (s).
const INDOORS: usize = 0xAB4_BE0C;
const BUILDING: usize = 0x9F1_48D8;
const ROOM: usize = 0x9E5_813C;
const LIGHTNING: usize = 0x9AA_CAC0;
const CLOCK_STEP: usize = 0x8D7_A990;
/// The frame's lamps, with their number; the camera in use of two.
pub(super) const LAMPS: usize = 0x6B5_2050;
pub(super) const LAMPS_COUNT: usize = 0x88C_D814;
pub(super) const CAMERAS: usize = 0xA94_BBB0;
pub(super) const CAMERA_IN_USE: usize = 0xA21_0D10;
pub(super) const CAMERA: usize = 0x730;
pub(super) const CAMERA_PLACE: usize = 0xF0;
/// Of a lamp, which begins with its place: the building it is a part of, and that it came off it.
pub(super) const LAMP: usize = 0x3D0;
pub(super) const MOST_LAMPS: usize = 0x180;
const LAMP_FIXTURE: usize = 0x288;
const LAMP_CAME_OFF: usize = 0x366;

/// Code that is compared before anything is put in place, beside what the detours and the changes compare themselves.
const CODE: [(usize, &[u8]); 8] = [
    (CONSTANTS, &[0x56, 0x48, 0x81, 0xEC, 0x40, 0x03, 0, 0]),
    (RAYS, &[0x48, 0x83, 0xEC, 0x28, 0xE8, 0x17, 0xC7, 0xD1, 0x04]),
    (CUT, &[0x80, 0x3D, 0x61, 0xBA, 0x73, 0x06, 0, 0x0F, 0x84, 0x03, 0xE7, 0xD7, 0x02, 0xB0, 0x01, 0xC3]),
    (TIME_JUMPS, &[0x8B, 0x05, 0x6A, 0x4B, 0x81, 0x05, 0x89, 0xC1, 0xF7, 0xD9, 0x0F, 0x48, 0xC8]),
    // cmp byte ptr [r12+r15+366h], 0; mov rdi, qword ptr [r12+r15+288h]; add r15, 3D0h.
    (0xDC_492C, &[0x43, 0x80, 0xBC, 0x3C, 0x66, 0x03, 0, 0, 0]),
    (0xDC_4937, &[0x4B, 0x8B, 0xBC, 0x3C, 0x88, 0x02, 0, 0]),
    (0xDC_4AA4, &[0x49, 0x81, 0xC7, 0xD0, 0x03, 0, 0]),
    // imul rax, rax, 730h; vmovaps xmm2, xmmword ptr [rax+rcx+0F0h].
    (0x22_D000, &[0x48, 0x69, 0xC0, 0x30, 0x07, 0, 0, 0xC5, 0xF8, 0x28, 0x94, 0x08, 0xF0, 0, 0, 0]),
];
/// What the engine's own code names: the place, where the displacement stands that leads there, and how many bytes the instruction has behind it.
const NAMED_AT: [(usize, usize, usize); 29] = [
    (UPDATE.rva, 0x22_99E7, 0),
    (RAYS, 0x22_CBE9, 0),
    (CUT, 0x22_CD09, 0),
    (TIME_JUMPS, 0x22_CD2B, 0),
    (TABLES.rva, 0xC4_CE7E, 0),
    (CONSTANTS, 0x358_9A55, 0),
    (AT_WORK, 0x22_CBEF, 0),
    (AT_WORK, 0x358_9A49, 1),
    (ANEW[0], 0x22_CD04, 0),
    (ANEW[1], 0x22_CD0F, 0),
    (ANEW[2], 0x22_CD62, 0),
    (ALL_AT_ONCE[0], 0x22_CD76, 0),
    (ALL_AT_ONCE[1], 0x22_CD6E, 0),
    (SIDE, 0x22_D1F9, 0),
    (SMOKE_SIDE, 0x22_D20A, 0),
    (FRAMES_SEEN, 0x22_D21B, 0),
    (LISTS, 0x22_D15C, 0),
    (DRAWN, 0x22_D163, 0),
    (DRAWN_COUNT, 0x22_D184, 0),
    (BOXES[0], 0x22_CC16, 0),
    (INDOORS, 0x22_CD4F, 0),
    (BUILDING, 0x51A_1127, 0),
    (ROOM, 0x51A_113A, 0),
    (LIGHTNING, 0x49_750F, 0),
    (CLOCK_STEP, 0x356_5E22, 0),
    (LAMPS, 0xDC_4928, 0),
    (LAMPS_COUNT, 0xDC_4A9D, 0),
    (CAMERAS, 0x22_CFFC, 0),
    (CAMERA_IN_USE, 0x22_CFF5, 0),
];

/// Where the displacement at `at` leads whose instruction has `after` bytes more.
pub(super) fn leads(at: usize, displacement: [u8; 4], after: usize) -> usize {
    (at + 4 + after).wrapping_add_signed(i32::from_le_bytes(displacement) as isize)
}

/// Whether the places [`Light`] reads, the lamps and the camera among them, are where the title's code has them: for whoever looks at the light beside this part.
///
/// # Safety
/// The program is mapped at `base`.
pub(super) unsafe fn light_is_there(base: usize) -> Result<(), String> {
    const READ: [usize; 9] = [INDOORS, BUILDING, ROOM, LIGHTNING, CLOCK_STEP, LAMPS, LAMPS_COUNT, CAMERAS, CAMERA_IN_USE];
    // SAFETY: code of the program mapped at `base`, by contract.
    let code = |rva: usize, len: usize| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, len) };
    // (The first four are the questions, which each part compares itself.)
    if let Some((rva, _)) = CODE[4..].iter().find(|(rva, bytes)| code(*rva, bytes.len()) != *bytes) {
        return Err(format!("+{rva:#x} is not the code expected"));
    }
    let named = |&&(place, at, after): &&(usize, usize, usize)| leads(at, code(at, 4).try_into().unwrap_or_default(), after) != place;
    match NAMED_AT.iter().filter(|(place, ..)| READ.contains(place)).find(named) {
        Some((place, at, _)) => Err(format!("the code at +{at:#x} does not name +{place:#x}")),
        None => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// The engine's data.
// ---------------------------------------------------------------------------

/// The program, mapped at its base.
#[derive(Clone, Copy)]
pub(super) struct Title(pub(super) usize);

impl Title {
    /// # Safety
    /// There is a `T` of the title's at `rva`, and the thread may read it.
    pub(super) unsafe fn read<T: Copy>(self, rva: usize) -> T {
        // SAFETY: by contract.
        unsafe { ((self.0 + rva) as *const T).read_volatile() }
    }

    /// # Safety
    /// As [`Title::read`], and the thread may write it.
    pub(super) unsafe fn write<T>(self, rva: usize, value: T) {
        // SAFETY: by contract.
        unsafe { ((self.0 + rva) as *mut T).write_volatile(value) };
    }

    /// # Safety
    /// `rva` is one of [`RAYS`], [`CUT`] and [`TIME_JUMPS`], and the thread is the update's.
    pub(super) unsafe fn says(self, rva: usize) -> bool {
        // SAFETY: a function of the title's without arguments that answers in al; its code was compared.
        unsafe { std::mem::transmute::<usize, unsafe extern "system" fn() -> u8>(self.0 + rva)() != 0 }
    }
}

/// What the places in [`ASKED_BY`] and [`SIDE_READ_BY`] read instead of the title's own.
#[repr(C, align(8))]
struct Own {
    at_work: AtomicU8,
    side: AtomicU32,
}

#[derive(Clone, Copy)]
struct Caches {
    title: Title,
    own: &'static Own,
}

// (All of it on the thread of the update, which alone writes these: SAFETY of every read and write here.)
impl Caches {
    fn list(self, side: u32) -> usize {
        LISTS + (side & 1) as usize * LIST
    }

    fn count(self, list: usize) -> usize {
        (unsafe { self.title.read::<u32>(list + COUNT) } as usize).min(MOST_LIGHTS)
    }

    /// The last run was one that begins anew, or there was none.
    fn begins_anew(self) -> bool {
        let said = |rva: usize| unsafe { self.title.read::<u8>(rva) } != 0;
        ANEW.into_iter().any(said) || !said(AT_WORK)
    }

    /// Everything is wanted at once, or a light with a place of its own has come.
    fn wanted_now(self) -> bool {
        let all = ALL_AT_ONCE.into_iter().any(|share| unsafe { self.title.read::<f32>(share) } >= 1.0);
        let side = self.own.side.load(Acquire);
        let (now, before) = (self.list(side), self.list(side ^ 1));
        let lit = |list: usize, light: usize| light < self.count(list) && unsafe { self.title.read::<u32>(list + light * LIGHT + LIGHT_KIND) } != NO_LIGHT;
        all || (0..FIXED_LIGHTS).any(|light| lit(now, light) && !lit(before, light))
    }

    /// The title's update, and what it could not know of the frames that rested: where the boxes lay when the caches were last made, and this frame's lights.
    fn runs(self, update: unsafe extern "system" fn()) {
        let count = self.count(self.list(self.own.side.load(Acquire)));
        let corners = BOXES.map(|at| unsafe { self.title.read::<Corners>(at) });
        // SAFETY: the function we stand in for, which has no arguments.
        unsafe { update() };
        let at_work = unsafe { self.title.read::<u8>(AT_WORK) };
        self.own.at_work.store(at_work, Release);
        if at_work != 0 {
            BOXES.into_iter().zip(corners).for_each(|(at, corners)| unsafe { self.title.write(at + BEFORE, corners) });
            self.hands_over(count);
        }
    }

    /// A frame without the update: its lights, and what goes on in every frame.
    fn rests(self) {
        self.own.at_work.store(0, Release);
        self.hands_over(self.count(self.list(self.own.side.load(Acquire))));
        unsafe {
            self.title.write(SMOKE_SIDE, 1u32.wrapping_sub(self.title.read(SMOKE_SIDE)));
            self.title.write(FRAMES_SEEN, self.title.read::<u32>(FRAMES_SEEN).wrapping_add(1) & 0xFFFF);
        }
    }

    /// The frame's `count` lights are the ones that are drawn, and the other side begins empty.
    fn hands_over(self, count: usize) {
        let side = self.own.side.load(Acquire) & 1;
        let (now, next) = (self.list(side), self.list(side ^ 1));
        unsafe {
            self.title.write(now + COUNT, count as u32);
            std::ptr::copy_nonoverlapping((self.title.0 + now) as *const u8, (self.title.0 + DRAWN) as *mut u8, count * LIGHT);
            self.title.write(DRAWN_COUNT, count as u32);
            self.title.write(next + COUNT, 0u32);
        }
        self.own.side.store(side ^ 1, Release);
    }
}

// ---------------------------------------------------------------------------
// The light of the place.
// ---------------------------------------------------------------------------

/// The clock goes so many seconds in a frame: somebody sleeps, or it was set.
const HURRIED: u32 = 5;
/// A lamp that comes or goes counts so near to the camera (metres). They are looked at a little farther, so that none seems new that only came nearer.
const NEAR: f32 = 40.0;
const LOOKED_AT: f32 = 50.0;
/// Two lamps of two frames are one if they are as near as this: headlights at 90 m/s.
pub(super) const SAME: f32 = 1.5;

pub(super) type Place = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    Nothing,
    Lamp,
    Whole,
}

/// What the light was in the frame before.
pub(super) struct Light {
    room: (u32, usize, u32),
    looked: bool,
    before: Vec<(Place, bool)>,
    now: Vec<(Place, bool)>,
}

pub(super) fn within(a: Place, b: Place, reach: f32) -> bool {
    a.into_iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum::<f32>() <= reach * reach
}

/// Whether one of `lamps` that is near is none of `known`. (They mostly stand in one order, so the look goes on behind the last one found.)
fn one_is_new(lamps: &[(Place, bool)], known: &[(Place, bool)]) -> bool {
    let (mut met, mut next) = ([false; MOST_LAMPS], 0);
    lamps.iter().any(|&(place, near)| {
        let found = (0..known.len()).map(|n| (next + n) % known.len()).find(|&n| !met[n] && within(known[n].0, place, SAME));
        if let Some(n) = found {
            met[n] = true;
            next = n + 1;
        }
        near && found.is_none()
    })
}

impl Light {
    pub(super) const fn new() -> Light {
        Light { room: (0, 0, 0), looked: false, before: Vec::new(), now: Vec::new() }
    }

    /// How the light differs from that of the frame before. Lamps are compared only between two frames that were both looked at.
    ///
    /// # Safety
    /// On the thread of the update.
    pub(super) unsafe fn changes(&mut self, title: Title, look: bool) -> Change {
        // SAFETY: by contract; places the title's code reads the same way ([`NAMED_AT`]).
        let (room, lightning, step) = unsafe { ((title.read(INDOORS), title.read(BUILDING), title.read(ROOM)), title.read::<u32>(LIGHTNING), title.read::<i32>(CLOCK_STEP)) };
        let moved = std::mem::replace(&mut self.room, room) != room;
        // SAFETY: by contract.
        let lamp = unsafe { self.lamps_change(title, look) };
        if moved || lightning != 0 || step.unsigned_abs() >= HURRIED {
            Change::Whole
        } else if lamp {
            Change::Lamp
        } else {
            Change::Nothing
        }
    }

    /// # Safety
    /// As [`Light::changes`].
    unsafe fn lamps_change(&mut self, title: Title, look: bool) -> bool {
        std::mem::swap(&mut self.before, &mut self.now);
        self.now.clear();
        let looked = std::mem::replace(&mut self.looked, look);
        // SAFETY: by contract.
        let (lamps, count) = unsafe { (title.read::<usize>(LAMPS), title.read::<u32>(LAMPS_COUNT) as usize) };
        if !look || lamps == 0 {
            return false;
        }
        // SAFETY: by contract; one of the two cameras.
        let camera: Place = unsafe { title.read(CAMERAS + (title.read::<u32>(CAMERA_IN_USE) & 1) as usize * CAMERA + CAMERA_PLACE) };
        for lamp in (0..count.min(MOST_LAMPS)).map(|n| lamps + n * LAMP) {
            // SAFETY: a lamp of the title's list, which has room for so many.
            let (place, came_off, fixture) = unsafe {
                ((lamp as *const Place).read_volatile(), ((lamp + LAMP_CAME_OFF) as *const u8).read_volatile(), ((lamp + LAMP_FIXTURE) as *const usize).read_volatile())
            };
            let of_a_building = came_off == 0 && fixture != 0;
            if !of_a_building && within(place, camera, LOOKED_AT) {
                self.now.push((place, within(place, camera, NEAR)));
            }
        }
        looked && (one_is_new(&self.now, &self.before) || one_is_new(&self.before, &self.now))
    }
}

// ---------------------------------------------------------------------------
// When it runs.
// ---------------------------------------------------------------------------

/// So long nothing rests after a pause, a cut or a change of the whole light; a frame as long as this is a pause; and after a frame as long as this (under 40
/// a second) nothing rests, for the console's pace is near (microseconds).
const CALM_US: u64 = 2_000_000;
const PAUSE_US: u64 = 100_000;
const SLOW_US: u64 = 25_500;

/// Why it ran in a frame, or that it did not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Due,
    /// It was held off, or a cutscene played.
    Held,
    Calm,
    /// A lamp near by, or whatever else it is wanted for just now.
    Lamp,
    Rests,
}
pub(super) const STEPS: usize = Step::Rests as usize + 1;

pub(super) struct Beat {
    turn: Turn,
    /// So much later than a period after a frame that had to run is the next one's turn: two with half a period between them take turns.
    behind_us: u64,
    /// Where in the common period its turns lie, when all go by one ([`Beat::choose_in`]).
    place_us: u64,
    last_us: Option<u64>,
    took_us: u64,
    calm_until_us: u64,
}

impl Beat {
    pub(super) const fn new(behind_us: u64) -> Beat {
        Beat::placed(behind_us, behind_us)
    }

    /// As [`Beat::new`], with another place in the common period than it has behind a frame that had to run.
    pub(super) const fn placed(behind_us: u64, place_us: u64) -> Beat {
        Beat { turn: Turn { due_us: 0 }, behind_us, place_us, last_us: None, took_us: 0, calm_until_us: 0 }
    }

    /// A frame begins; `anew`: with a cut, or behind one.
    pub(super) fn frame(&mut self, now_us: u64, anew: bool) {
        self.took_us = self.last_us.replace(now_us).map_or(u64::MAX, |last| now_us.saturating_sub(last));
        if anew || self.took_us >= PAUSE_US {
            self.calm_until_us = now_us + CALM_US;
        }
    }

    /// Whether nothing of the pace and of what lies behind speaks against a rest.
    pub(super) fn may_rest(&self, now_us: u64) -> bool {
        !self.is_calm(now_us) && self.took_us <= SLOW_US
    }

    /// Whether it is still so soon behind a pause, a cut or another light that nothing rests.
    pub(super) fn is_calm(&self, now_us: u64) -> bool {
        now_us < self.calm_until_us
    }

    /// As [`Beat::choose_in`], going by its own last run alone.
    #[cfg(test)]
    pub(super) fn choose(&mut self, now_us: u64, works: bool, change: Change, wanted: bool) -> Step {
        self.choose_in(now_us, works, change, wanted, false)
    }

    /// `common`: its turns lie at its own place in a period that is the same for all who go by one ([`super::beats`]), whenever each of them last had to run.
    /// (`now_us` has to be of one clock for all then: [`beats::now_us`].)
    pub(super) fn choose_in(&mut self, now_us: u64, works: bool, change: Change, wanted: bool, common: bool) -> Step {
        if change == Change::Whole {
            self.calm_until_us = now_us + CALM_US;
        }
        let must = if !works {
            Some(Step::Held)
        } else if !self.may_rest(now_us) {
            Some(Step::Calm)
        } else {
            (wanted || change == Change::Lamp).then_some(Step::Lamp)
        };
        let runs = self.turn.runs(must.is_some(), now_us);
        if must.is_some() {
            self.turn.due_us += self.behind_us;
        }
        if runs && common && self.turn.due_us % PERIOD_US != self.place_us % PERIOD_US {
            self.turn.due_us = beats::next_place(now_us, self.place_us);
        }
        if runs { must.unwrap_or(Step::Due) } else { Step::Rests }
    }
}

static UPDATE_BODY: AtomicUsize = AtomicUsize::new(0);
static TABLES_BODY: AtomicUsize = AtomicUsize::new(0);
static PLACED: OnceLock<Caches> = OnceLock::new();
static STATE: Mutex<(Beat, Light)> = Mutex::new((Beat::new(0), Light::new()));
/// Frames since the last line, by [`Step`].
static FRAMES: [AtomicU64; STEPS] = [const { AtomicU64::new(0) }; STEPS];

unsafe extern "system" fn update() {
    // SAFETY: what the detour left of the function this stands in for.
    let original = unsafe { std::mem::transmute::<usize, unsafe extern "system" fn()>(UPDATE_BODY.load(Acquire)) };
    let Some(&caches) = PLACED.get() else {
        // SAFETY: as the title calls it.
        return unsafe { original() };
    };
    let now_us = beats::now_us();
    let step = {
        let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
        let (beat, light) = &mut *state;
        let title = caches.title;
        // SAFETY: we are on the thread of the update, which asks the same.
        let jumped = unsafe { title.says(CUT) || title.says(TIME_JUMPS) };
        // SAFETY: the same.
        let anew = jumped || unsafe { !title.says(RAYS) } || caches.begins_anew();
        beat.frame(now_us, anew);
        let works = PROBE_REST.works() && !crate::script_watch::cutscene_plays();
        // SAFETY: the same.
        let change = unsafe { light.changes(title, works && beat.may_rest(now_us)) };
        // SAFETY: the same.
        unsafe { super::sky_rest::told(title, now_us, jumped || change == Change::Whole) };
        beat.choose_in(now_us, works, change, caches.wanted_now(), beats::common())
    };
    beats::chose(Who::Caches, step);
    FRAMES[step as usize].fetch_add(1, Relaxed);
    if step == Step::Rests { caches.rests() } else { caches.runs(original) }
}

unsafe extern "system" fn tables() {
    let at_rest = PLACED.get().filter(|caches| {
        // SAFETY: a byte the title reads in the function we stand in for.
        caches.own.at_work.load(Acquire) == 0 && unsafe { caches.title.read::<u8>(AT_WORK) } != 0
    });
    let at = at_rest.map_or_else(|| TABLES_BODY.load(Acquire), |caches| caches.title.0 + CONSTANTS);
    // SAFETY: the function we stand in for, or the one it calls first; neither has arguments.
    unsafe { std::mem::transmute::<usize, unsafe extern "system" fn()>(at)() };
}

/// Whether it sets the caches' pace just now: `render/gi_pace.rs` then leaves them alone, for together they would be slower than the console's.
pub(crate) fn paces() -> bool {
    PROBE_REST.is_in_place() && PROBE_REST.works()
}

/// For the log: in how many frames since the last time the caches were made anew, and why.
pub(crate) fn line() -> Option<String> {
    let [due, held, calm, lamp, rests] = [0, 1, 2, 3, 4].map(|n: usize| FRAMES[n].swap(0, Relaxed));
    let ran = due + held + calm + lamp;
    (PLACED.get().is_some() && ran + rests > 0).then(|| {
        format!(
            "the light caches: made anew in {ran} of {} frames ({due} at their turn, {calm} without rays, in a slow frame or within two seconds of a load, a cut or \
             another light, {lamp} for a lamp near by, {held} held off or in a cutscene), and left as they were in {rests}",
            ran + rests
        )
    })
}

// ---------------------------------------------------------------------------
// Putting it in place.
// ---------------------------------------------------------------------------

struct Edit {
    rva: usize,
    old: Vec<u8>,
    new: Vec<u8>,
}

/// An instruction at `rva` of two bytes, a displacement that leads to `target`, and the byte it is compared with, if it is.
fn instruction(base: usize, rva: usize, code: [u8; 2], compared: Option<u8>, target: usize) -> Option<Vec<u8>> {
    let next = base + rva + 6 + usize::from(compared.is_some());
    let displacement = i32::try_from(target as i64 - next as i64).ok()?;
    Some(code.into_iter().chain(displacement.to_le_bytes()).chain(compared).collect())
}

fn edits(base: usize, own: &Own) -> Option<Vec<Edit>> {
    let asked = ASKED_BY.map(|rva| (rva, [0x80, 0x3D], Some(1), AT_WORK, own.at_work.as_ptr() as usize));
    let read = SIDE_READ_BY.map(|(rva, code)| (rva, code, None, SIDE, own.side.as_ptr() as usize));
    let edit = |(rva, code, compared, title, ours)| {
        Some(Edit { rva, old: instruction(base, rva, code, compared, base + title)?, new: instruction(base, rva, code, compared, ours)? })
    };
    asked.into_iter().chain(read).map(edit).collect()
}

/// # Safety
/// As [`super::install`].
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: code of the program mapped at `base`, by contract.
    let code = |rva: usize, len: usize| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, len) };
    if let Some((rva, _)) = CODE.iter().find(|(rva, bytes)| code(*rva, bytes.len()) != *bytes) {
        return Err(format!("+{rva:#x} is not the code expected"));
    }
    if let Some((place, at, _)) = NAMED_AT.iter().find(|&&(place, at, after)| leads(at, code(at, 4).try_into().unwrap_or_default(), after) != place) {
        return Err(format!("the code at +{at:#x} does not name +{place:#x}"));
    }
    let own = xiaohu_native_loader::near_data(base + TABLES.rva, size_of::<Own>()).map_err(|e| e.to_string())? as *mut Own;
    // SAFETY: room of ours for it, page-aligned, that stays and that nobody else knows yet.
    let own: &'static Own = unsafe {
        own.write(Own { at_work: AtomicU8::new(0), side: AtomicU32::new(0) });
        &*own
    };
    let edits = edits(base, own).ok_or("no memory in reach of the engine's code")?;
    if let Some(edit) = edits.iter().find(|edit| code(edit.rva, edit.old.len()) != edit.old) {
        return Err(format!("+{:#x} is not the code expected", edit.rva));
    }
    // (Until `PLACED` is set, both do only what the engine's own do: if a later step fails, the caches are made in every frame as before.)
    // SAFETY: by contract; the bytes are compared, and neither function has arguments.
    unsafe {
        super::before(base, &TABLES, tables as *const () as usize, &TABLES_BODY, "the light caches' tables")?;
        super::before(base, &UPDATE, update as *const () as usize, &UPDATE_BODY, "the light caches")?;
    }
    for (n, edit) in edits.iter().enumerate() {
        // SAFETY: by contract; one instruction for another of the same length that reads a byte or a word of ours.
        if let Err(e) = unsafe { super::change(base, edit.rva, &edit.old, &edit.new, "the light caches") } {
            // (All of them or none: half of the work at rest would be a picture nobody has seen.)
            for done in &edits[..n] {
                // SAFETY: the same.
                unsafe { super::change(base, done.rva, &done.new, &done.old, "the light caches, back") }?;
            }
            return Err(e);
        }
    }
    let _ = PLACED.set(Caches { title: Title(base), own });
    Ok(())
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    if !PROBE_REST.wanted() {
        return;
    }
    // SAFETY: by contract.
    match unsafe { place(base) } {
        Ok(()) => PROBE_REST.is_there("the two caches of bounced light are made anew 30 times a second, not in every frame"),
        Err(e) => PROBE_REST.is_not(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Settled frames of `fps`, and what happens in `frames` more of them.
    fn settled(fps: u64) -> (Beat, u64) {
        let (mut beat, frame_us) = (Beat::new(0), 1_000_000 / fps);
        let mut now = 0;
        while now < 3 * CALM_US / 2 {
            now += frame_us;
            beat.frame(now, false);
            beat.choose(now, true, Change::Nothing, false);
        }
        (beat, now)
    }

    fn plays(beat: &mut Beat, now: &mut u64, fps: u64, frames: u64) -> Vec<Step> {
        (0..frames)
            .map(|_| {
                *now += 1_000_000 / fps;
                beat.frame(*now, false);
                beat.choose(*now, true, Change::Nothing, false)
            })
            .collect()
    }

    #[test]
    fn thirty_runs_a_second_and_nothing_rests_under_forty_frames() {
        for fps in [44, 50, 55, 60, 72, 90, 120, 144, 240] {
            let (mut beat, mut now) = settled(fps);
            let steps = plays(&mut beat, &mut now, fps, 20 * fps);
            let ran = steps.iter().filter(|step| **step != Step::Rests).count();
            assert!((590..=620).contains(&ran), "{fps}: {ran}");
            // No longer without a run than the console's frame and one of ours.
            let longest = steps.split(|step| *step != Step::Rests).map(<[_]>::len).max().unwrap() as u64 + 1;
            assert!((longest - 1) * 1_000_000 / fps <= 33_333, "{fps}: {longest}");
        }
        for fps in [20, 30, 36, 39] {
            let (mut beat, mut now) = settled(fps);
            assert!(plays(&mut beat, &mut now, fps, 300).iter().all(|step| *step == Step::Calm), "{fps}");
        }
    }

    /// At 60 frames a second the one rests in the frames in which the other runs.
    #[test]
    fn two_with_half_a_period_between_them_take_turns() {
        let mut both = [Beat::new(0), Beat::new(16_667)];
        let mut rested = [0; 3];
        for n in 1..1200u64 {
            let now = n * 16_667;
            let steps = both.each_mut().map(|beat| {
                beat.frame(now, false);
                beat.choose(now, true, Change::Nothing, false)
            });
            if n > 200 {
                rested[steps.iter().filter(|step| **step == Step::Rests).count()] += 1;
            }
        }
        assert!(rested[1] > 980, "{rested:?}");
    }

    #[test]
    fn a_load_a_cut_and_another_light_are_followed_by_two_calm_seconds() {
        let first_rest = |beat: &mut Beat, now: &mut u64| plays(beat, now, 100, 400).iter().position(|step| *step == Step::Rests).unwrap();
        let (mut beat, mut now) = settled(100);
        assert!(first_rest(&mut beat, &mut now) < 4);
        now += 400_000;
        beat.frame(now, false);
        assert_eq!(beat.choose(now, true, Change::Nothing, false), Step::Calm, "a load");
        assert!((198..204).contains(&first_rest(&mut beat, &mut now)));
        now += 10_000;
        beat.frame(now, true);
        assert_eq!(beat.choose(now, true, Change::Nothing, false), Step::Calm, "a cut");
        assert!((198..204).contains(&first_rest(&mut beat, &mut now)));
        now += 10_000;
        beat.frame(now, false);
        assert_eq!(beat.choose(now, true, Change::Whole, false), Step::Calm, "a door");
        assert!((198..204).contains(&first_rest(&mut beat, &mut now)));
    }

    #[test]
    fn a_lamp_is_not_waited_for_and_held_off_every_frame_runs() {
        let (mut beat, mut now) = settled(120);
        for n in 0..40 {
            now += 8_333;
            beat.frame(now, false);
            let (change, wanted) = if n % 2 == 0 { (Change::Lamp, false) } else { (Change::Nothing, true) };
            assert_eq!(beat.choose(now, true, change, wanted), Step::Lamp);
        }
        for _ in 0..40 {
            now += 8_333;
            beat.frame(now, false);
            assert_eq!(beat.choose(now, false, Change::Nothing, false), Step::Held);
        }
        assert!(plays(&mut beat, &mut now, 120, 8).contains(&Step::Rests), "and rests again without a calm time");
    }

    /// Room for the title's data at the places it has it; only the pages named are there.
    fn title(pages: &[usize]) -> Title {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        // SAFETY: memory of our own, which stays.
        unsafe {
            let base = VirtualAlloc(std::ptr::null(), 0xAB4_D000, MEM_RESERVE, PAGE_READWRITE) as usize;
            assert_ne!(base, 0);
            for page in pages {
                assert!(!VirtualAlloc((base + page) as *const _, 0x1000, MEM_COMMIT, PAGE_READWRITE).is_null());
            }
            Title(base)
        }
    }

    fn caches() -> Caches {
        let title = title(&[0x876_A000, 0x876_B000, 0x876_C000, 0x876_D000, 0x876_E000, 0xAB4_8000]);
        Caches { title, own: Box::leak(Box::new(Own { at_work: AtomicU8::new(1), side: AtomicU32::new(0) })) }
    }

    /// The frame's lights as the title pushes them: the two with places of their own, and `lights` behind them.
    fn push(caches: Caches, fixed: [u32; FIXED_LIGHTS], lights: &[f32]) {
        let list = caches.list(caches.own.side.load(Relaxed));
        unsafe {
            fixed.iter().enumerate().for_each(|(n, kind)| caches.title.write(list + n * LIGHT + LIGHT_KIND, *kind));
            lights.iter().enumerate().for_each(|(n, x)| caches.title.write(list + (n + FIXED_LIGHTS) * LIGHT, *x));
            caches.title.write(list + COUNT, (lights.len() + FIXED_LIGHTS) as u32);
        }
    }

    fn drawn(caches: Caches) -> Vec<f32> {
        let count = unsafe { caches.title.read::<u32>(DRAWN_COUNT) } as usize;
        (FIXED_LIGHTS..count).map(|n| unsafe { caches.title.read::<f32>(DRAWN + n * LIGHT) }).collect()
    }

    static UPDATED: Mutex<usize> = Mutex::new(0);

    /// The end of the title's update: it hands over the side the tables have, empties the other one, and turns; and the boxes have moved.
    unsafe extern "system" fn as_the_title() {
        let caches = Caches { title: Title(*UPDATED.lock().unwrap()), own: Box::leak(Box::new(Own { at_work: AtomicU8::new(0), side: AtomicU32::new(0) })) };
        unsafe {
            let side = caches.title.read::<u32>(SIDE);
            caches.title.write(DRAWN_COUNT, caches.title.read::<u32>(caches.list(side) + COUNT));
            caches.title.write(caches.list(side ^ 1) + COUNT, 0u32);
            caches.title.write(SIDE, side ^ 1);
            caches.title.write(AT_WORK, 1u8);
            for at in BOXES {
                caches.title.write(at + BEFORE, [[-1.0f32; 4]; 5]);
                caches.title.write(at, caches.title.read::<Corners>(at).map(|corner| corner.map(|x| x + 1.0)));
            }
        }
    }

    #[test]
    fn every_frame_draws_its_own_lights_whether_the_caches_rest_or_not() {
        let caches = caches();
        *UPDATED.lock().unwrap() = caches.title.0;
        unsafe { caches.title.write(FRAMES_SEEN, 0xFFFEu32) };
        for (n, rests) in [false, true, false, false, true, true, true, false].into_iter().enumerate() {
            push(caches, [NO_LIGHT; 2], &[n as f32, 7.0]);
            let (tables, smoke) = unsafe { (caches.title.read::<u32>(SIDE), caches.title.read::<u32>(SMOKE_SIDE)) };
            let boxes = unsafe { caches.title.read::<Corners>(BOXES[0]) };
            if rests { caches.rests() } else { caches.runs(as_the_title) }
            assert_eq!(drawn(caches), [n as f32, 7.0], "frame {n}");
            assert_eq!(caches.own.at_work.load(Relaxed), u8::from(!rests));
            assert_eq!(unsafe { caches.title.read::<u32>(SIDE) } != tables, !rests, "the tables turn only when they are made");
            assert_eq!(caches.count(caches.list(caches.own.side.load(Relaxed))), 0, "the next frame's list begins empty");
            if rests {
                assert_eq!(unsafe { caches.title.read::<u32>(SMOKE_SIDE) }, 1 - smoke);
            } else {
                assert_eq!(unsafe { caches.title.read::<Corners>(BOXES[0] + BEFORE) }, boxes, "where the boxes lay at the last run");
            }
        }
        assert_eq!(unsafe { caches.title.read::<u32>(FRAMES_SEEN) }, 2, "it counts the frames that rested, in 16 bits");
    }

    #[test]
    fn a_light_with_a_place_of_its_own_is_wanted_when_it_comes() {
        let caches = caches();
        let wanted = |fixed: [u32; 2], lights: &[f32]| {
            push(caches, fixed, lights);
            let wanted = caches.wanted_now();
            caches.rests();
            wanted
        };
        assert!(!wanted([NO_LIGHT; 2], &[1.0]) && !wanted([NO_LIGHT; 2], &[1.0, 2.0]));
        assert_eq!([wanted([2, NO_LIGHT], &[]), wanted([2, NO_LIGHT], &[]), wanted([2, 4], &[]), wanted([NO_LIGHT, 4], &[])], [true, false, true, false]);
        unsafe { caches.title.write(ALL_AT_ONCE[1], 1.0f32) };
        assert!(wanted([NO_LIGHT; 2], &[]));
    }

    #[test]
    fn a_shot_near_by_changes_the_light_and_what_lies_far_off_or_only_moves_does_not() {
        let lamp = |x: f32, near: bool| ([x, 0.0, 0.0], near);
        let street = [lamp(5.0, true), lamp(20.0, true)];
        assert!(!one_is_new(&street, &street));
        assert!(!one_is_new(&[lamp(20.9, true), lamp(5.9, true)], &street), "moved, and in another order");
        assert!(one_is_new(&[street[0], lamp(12.0, true), street[1]], &street));
        assert!(!one_is_new(&[street[0], lamp(45.0, false), street[1]], &street));
        assert!(one_is_new(&[lamp(5.0, true), lamp(5.2, true)], &street[..1]), "two in one place are two");
        assert!(!one_is_new(&[], &street) && one_is_new(&street, &[]));
    }

    #[test]
    fn a_room_and_a_flash_are_another_light_and_lamps_are_compared_only_with_what_was_looked_at() {
        let title = title(&[0x6B5_2000, 0x88C_D000, 0x8D7_A000, 0x9AA_C000, 0x9E5_8000, 0x9F1_4000, 0xA21_0000, 0xA94_B000, 0xA94_C000, 0xAB4_B000]);
        let lamps: &'static mut [u64] = Box::leak(vec![0u64; LAMP / 8].into_boxed_slice());
        let mut light = Light::new();
        let mut changes = |look: bool| unsafe { light.changes(title, look) };
        unsafe {
            title.write(LAMPS, lamps.as_ptr() as usize);
            assert_eq!([changes(true), changes(true)], [Change::Nothing; 2]);
            title.write(LAMPS_COUNT, 1u32);
            assert_eq!([changes(true), changes(true)], [Change::Lamp, Change::Nothing]);
            title.write(LAMPS_COUNT, 0u32);
            assert_eq!([changes(false), changes(true), changes(true)], [Change::Nothing; 3]);
            title.write(ROOM, 3u32);
            assert_eq!([changes(true), changes(true)], [Change::Whole, Change::Nothing]);
            title.write(LIGHTNING, 1u32);
            assert_eq!([changes(true), changes(true)], [Change::Whole; 2]);
            title.write(LIGHTNING, 0u32);
            title.write(CLOCK_STEP, -3600i32);
            assert_eq!(changes(true), Change::Whole);
        }
    }

    #[test]
    fn the_changed_code_reads_ours_and_nothing_else_of_it_changes() {
        let own = Own { at_work: AtomicU8::new(0), side: AtomicU32::new(0) };
        let base = (&raw const own as usize) - 0x1000_0000;
        let all = edits(base, &own).expect("in reach");
        assert_eq!(all.len(), ASKED_BY.len() + SIDE_READ_BY.len());
        for edit in &all {
            assert_eq!((edit.old.len(), &edit.old[..2], edit.old.get(6)), (edit.new.len(), &edit.new[..2], edit.new.get(6)));
            let to = |code: &[u8]| leads(base + edit.rva + 2, code[2..6].try_into().unwrap(), code.len() - 6);
            let (title, ours) = if edit.new.len() == 7 { (AT_WORK, own.at_work.as_ptr() as usize) } else { (SIDE, own.side.as_ptr() as usize) };
            assert_eq!((to(&edit.old), to(&edit.new)), (base + title, ours));
        }
        assert!(edits(base + (1 << 33), &own).is_none(), "out of reach");
    }
}
