//! The engine's functions the look asks. All of them only read; what a few of them answer goes by the thread that asks ([`super::helper`]).
//! After EngineHook's (see [`super`]).
use xiaohu_native_ray_gather::fade::fade;
use xiaohu_native_ray_gather::head::Tangent;
use xiaohu_native_ray_gather::mem::Process;
use xiaohu_native_ray_gather::title::Title;

use super::engines;
use super::place::{self, slot};
use crate::title::get;

/// Room the engine fills with whole rows, aligned as it wants them.
#[repr(C, align(16))]
struct Rows([[f32; 4]; 4]);

/// On a thread that is inside a walk, for the things of its scene.
pub(super) struct Asked;

impl Asked {
    /// The function at `slot` of the class of `thing`.
    ///
    /// # Safety
    /// `thing` is one of the engine's that lives, `F` the signature of what its class has there.
    unsafe fn of<F: Copy>(thing: u64, slot: usize) -> F {
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        // SAFETY: by contract; a thing begins with its class's table.
        unsafe { std::mem::transmute_copy(&get::<usize>(get::<usize>(thing as usize) + slot)) }
    }

    fn rows(thing: u64, slot: usize) -> [[f32; 4]; 4] {
        let mut out = Rows([[0.0; 4]; 4]);
        // SAFETY: the look asks for the scene's things alone; what stands in these places writes its answer into the room it is given, one row or four, and
        // nothing else.
        unsafe { Self::of::<unsafe extern "system" fn(u64, *mut Rows) -> usize>(thing, slot)(thing, &mut out) };
        out.0
    }

    fn word(thing: u64, slot: usize) -> u64 {
        // SAFETY: as above; these only answer.
        unsafe { Self::of::<unsafe extern "system" fn(u64) -> u64>(thing, slot)(thing) }
    }
}

impl Tangent for Asked {
    fn tan(&self, radians: f32) -> f32 {
        // SAFETY: the engine's `tanf`.
        unsafe { engines::<unsafe extern "C" fn(f32) -> f32>(place::TAN)(radians) }
    }
}

impl Title for Asked {
    fn centre(&self, thing: u64) -> [f32; 4] {
        Self::rows(thing, slot::CENTRE)[0]
    }
    fn matrix(&self, thing: u64) -> [[f32; 4]; 4] {
        Self::rows(thing, slot::MATRIX)
    }
    fn bounds(&self, thing: u64) -> [[f32; 4]; 4] {
        Self::rows(thing, slot::BOUNDS)
    }
    fn body_picture(&self, id: u32) -> u64 {
        let mut out = [0u64; 3];
        // SAFETY: a search in the engine's tables that fills the room it is given and writes nothing else.
        unsafe { engines::<unsafe extern "system" fn(*mut [u64; 3], u32) -> usize>(place::BODY_PICTURE)(&mut out, id) };
        out[0]
    }
    fn body_frame(&self, rows: &[[f32; 4]; 4], axis: [f32; 4], place: [f32; 4], n: [f32; 5], turn: u32, number: u32) -> [[f32; 4]; 4] {
        type Frame = unsafe extern "system" fn(*mut Rows, *const Rows, *const Rows, *const Rows, f32, f32, f32, u32, u32, f32, f32) -> usize;
        let one = |v: [f32; 4]| Rows([v, [0.0; 4], [0.0; 4], [0.0; 4]]);
        let (mut out, rows, axis, place) = (Rows([[0.0; 4]; 4]), Rows(*rows), one(axis), one(place));
        // SAFETY: it reads what it is given and the engine's constants, and fills the answer; all of it is aligned as it wants it.
        unsafe { engines::<Frame>(place::BODY_FRAME)(&mut out, &rows, &axis, &place, n[0], n[1], n[2], turn, number, n[3], n[4]) };
        out.0
    }
    fn strand_room(&self) -> u32 {
        // SAFETY: a number that stays, by the engine's own function.
        unsafe { engines::<unsafe extern "system" fn() -> u32>(place::STRAND_ROOM)() }
    }
    fn fade(&self, thing: u64) -> [f32; 4] {
        Self::rows(thing, slot::FADE)[0]
    }
    fn fade_of(&self, thing: u64, kind: u32) -> Option<[f32; 4]> {
        // SAFETY: what the engine's function for the same thing reads.
        fade(&unsafe { Process::new() }, &place::fades(), kind, thing)
    }
    fn shape_switch(&self, thing: u64) -> bool {
        Self::word(thing, slot::SHAPE_SWITCH) as u8 != 0
    }
    fn shape_other(&self, thing: u64) -> u64 {
        Self::word(thing, slot::SHAPE_OTHER)
    }
    fn shape(&self, thing: u64) -> u64 {
        Self::word(thing, slot::SHAPE)
    }
    fn kind9_record(&self, id: u32) -> u64 {
        // SAFETY: two functions that only read; the engine's walk asks them the same for the same thing.
        unsafe {
            let record = engines::<unsafe extern "system" fn(u32) -> usize>(place::KIND9_POOL)(id);
            if record == 0 {
                return 0;
            }
            let (key, flags) = (get::<u32>(record + place::KIND9_KEY), get::<u8>(record + place::KIND9_FLAGS));
            engines::<unsafe extern "system" fn(u32, u8) -> u64>(place::KIND9_SECOND)(key, flags)
        }
    }
    fn model_test_a(&self, model: u64, flag: u8) -> bool {
        // SAFETY: it only reads the model.
        unsafe { engines::<unsafe extern "system" fn(u64, u8) -> u8>(place::MODEL_TEST_A)(model, flag) != 0 }
    }
    fn model_test_b(&self, model: u64, flag: u8) -> u8 {
        // SAFETY: as above.
        unsafe { engines::<unsafe extern "system" fn(u64, u8) -> u8>(place::MODEL_TEST_B)(model, flag) }
    }
    fn handle_flag(&self, handle: u32) -> u32 {
        // SAFETY: as above.
        unsafe { engines::<unsafe extern "system" fn(u32) -> u32>(place::HANDLE_FLAG)(handle) }
    }
    fn part_drawn(&self, part: u64) -> bool {
        Self::word(part, slot::PART_DRAWN) as u8 != 0
    }
    fn part_type(&self, part: u64) -> u32 {
        Self::word(part, slot::PART_TYPE) as u32
    }
    fn part_model(&self, part: u64, far: bool) -> u64 {
        // SAFETY: it only reads; the engine's function for composites asks it the same for the same part.
        unsafe { engines::<unsafe extern "system" fn(u64) -> u64>(place::PART_MODEL[usize::from(far)])(part) }
    }
    fn level_for(&self, mask: u32, levels: u64) -> u32 {
        // SAFETY: as above.
        unsafe { engines::<unsafe extern "system" fn(u32, u64) -> u32>(place::LEVEL_FOR)(mask, levels) }
    }
}
