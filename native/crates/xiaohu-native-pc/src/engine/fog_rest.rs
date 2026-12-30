//! The fog, the smoke and the light in the air rest in the frames between the console's (`XIAOHU_NATIVE_PC_FOG_REST=1`; off until it is measured and looked at).
//!
//! With ray tracing the console shows 30 frames a second and marches through its fog as often. Here a frame between two of those takes the fog of the last one,
//! carried over to where everything is now (`render/fog_rest.rs`); so it also rests while the view turns. Under 40 frames a second, for two seconds
//! behind a cut or a load, in cutscenes and without ray tracing (the console shows 60 then) the title makes it in every frame.
//!
//! The way is taken over from another project (`native/NOTICE.md`).
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use super::gather_rest;
use super::parts::FOG_REST;
use super::probe_rest::{Beat, CUT, Change, RAYS, STEPS, Step, TIME_JUMPS, Title};
use crate::render::fog_rest::{self as passes, Chosen};

/// The title's call of the light caches' update, once a frame before anything of it is recorded, and where it goes.
const CALL: (usize, [u8; 5]) = (0x22_99E6, [0xE8, 0xB5, 0x31, 0, 0]);
const UPDATE: usize = 0x22_CBA0;

/// (In the frames in which the light caches rest: at 60 frames a second the gathering has the others.)
static BEAT: Mutex<Beat> = Mutex::new(Beat::new(0));
static BASE: AtomicUsize = AtomicUsize::new(0);
/// Frames since the last line, by [`Step`].
static FRAMES: [AtomicU64; STEPS] = [const { AtomicU64::new(0) }; STEPS];

unsafe extern "system" fn update() {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    let now_us = BEGAN.get_or_init(Instant::now).elapsed().as_micros() as u64;
    let title = Title(BASE.load(Acquire));
    // SAFETY: we stand in for the title's own call, on its thread; questions it asks right behind it itself.
    let anew = unsafe { title.says(CUT) || title.says(TIME_JUMPS) || !title.says(RAYS) };
    let step = {
        let mut beat = BEAT.lock().unwrap_or_else(PoisonError::into_inner);
        beat.frame(now_us, anew);
        beat.choose(now_us, FOG_REST.works() && !crate::script_watch::cutscene_plays(), Change::Nothing, !passes::ready())
    };
    passes::frame(chosen(step));
    FRAMES[step as usize].fetch_add(1, Relaxed);
    // SAFETY: the function the title called, which has no arguments.
    unsafe { std::mem::transmute::<usize, unsafe extern "system" fn()>(title.0 + UPDATE)() };
}

/// A frame that runs at its turn, or because nothing was put aside yet, is put aside for the next one.
fn chosen(step: Step) -> Chosen {
    match step {
        Step::Rests => Chosen::Rests,
        Step::Due | Step::Lamp => Chosen::Keeps,
        Step::Held | Step::Calm => Chosen::Runs,
    }
}

/// For the log: in how many frames since the last time the fog was made, and why.
pub(crate) fn line() -> Option<String> {
    let [due, held, calm, unkept, rests] = [0, 1, 2, 3, 4].map(|n: usize| FRAMES[n].swap(0, Relaxed));
    let ran = due + held + calm + unkept;
    (ran + rests > 0).then(|| {
        format!(
            "the fog: made in {ran} of {} frames ({due} at their turn, {calm} without rays, in a slow frame or within two seconds of a load or a cut, {unkept} \
             because none was put aside, {held} held off or in a cutscene), and carried over in {rests}",
            ran + rests
        )
    })
}

/// # Safety
/// See [`super::install`]; behind [`super::probe_rest`]'s, which looks at the call as it is.
pub(super) unsafe fn install(base: usize) {
    if !FOG_REST.wanted() {
        return;
    }
    // SAFETY: code of the program mapped at `base`, by contract.
    let code = |rva: usize, len: usize| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, len) };
    if let Some((rva, _)) = gather_rest::shared_code().into_iter().find(|(rva, bytes)| code(*rva, bytes.len()) != *bytes) {
        return FOG_REST.is_not(&format!("+{rva:#x} is not the code expected"));
    }
    BASE.store(base, Release);
    // SAFETY: by contract; a direct call, compared, of a function without arguments.
    match unsafe { xiaohu_native_loader::call_site(base + CALL.0, &CALL.1, update as *const () as usize) } {
        Ok(()) => {
            passes::asks();
            FOG_REST.is_there("the fog is made 30 times a second with ray tracing, and carried over in the frames between");
        }
        Err(e) => FOG_REST.is_not(&format!("+{:#x}: {e}", CALL.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_call_is_the_one_of_the_update() {
        let to = i32::from_le_bytes(CALL.1[1..].try_into().unwrap());
        assert_eq!((CALL.0 + 5).wrapping_add_signed(to as isize), UPDATE);
    }

    #[test]
    fn a_frame_is_put_aside_before_the_first_that_rests() {
        let mut beat = Beat::new(0);
        let mut last = Chosen::Runs;
        let mut rested = 0;
        for n in 1..600u64 {
            let now = n * 16_667;
            beat.frame(now, false);
            let ready = last != Chosen::Runs;
            let next = chosen(beat.choose(now, true, Change::Nothing, !ready));
            assert!(next != Chosen::Rests || last != Chosen::Runs, "{n}");
            rested += u32::from(next == Chosen::Rests);
            last = next;
        }
        assert!((225..245).contains(&rested), "{rested}");
    }
}