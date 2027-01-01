//! The fog, the smoke and the light in the air rest in the frames between the console's (`XIAOHU_NATIVE_PC_FOG_REST=1`; off until it is measured and looked at).
//!
//! With ray tracing the console shows 30 frames a second and marches through its fog as often. Here a frame between two of those takes the fog of the last one,
//! carried over to where everything is now (`render/fog_rest.rs`); so it also rests while the view turns. Under 40 frames a second, for two seconds
//! behind a cut or a load, in cutscenes and without ray tracing (the console shows 60 then) the title makes it in every frame.
//!
//! `XIAOHU_NATIVE_PC_FOG_REST_RAYLESS=1` (a part of its own, off by itself) does the same without ray tracing, where the console makes its fog 60 times a second:
//! for those who play without rays, as nearly everybody with a Radeon does. Each of the two switches is for its own case alone ([`told`]), and a change from
//! rays to none or back counts as a cut. No card has run it so.
//!
//! The way is taken over from another project (`native/NOTICE.md`).
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use super::gather_rest;
use super::parts::{FOG_REST, FOG_REST_RAYLESS, Part};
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
/// Of those at rest, the ones without ray tracing.
static RAYLESS: AtomicU64 = AtomicU64::new(0);
/// Whether the frame before had rays: 0 nobody knows, 1 none, 2 some.
static BEFORE: AtomicU8 = AtomicU8::new(0);

/// What a frame is told: whether it counts as one behind a cut, and whether the fog may rest in it at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Told {
    anew: bool,
    works: bool,
}

/// `rays`: whether the title traces rays in this frame; none: it is a cut, and nobody asked. `before`: the same of the last frame that was asked. `with`:
/// whether the fog rests with rays just now ([`FOG_REST`]). `without`: whether it does without them ([`FOG_REST_RAYLESS`]); none: that part is not in place,
/// and a frame without rays is what it always was, one behind a cut.
fn told(rays: Option<bool>, before: Option<bool>, with: bool, without: Option<bool>) -> Told {
    // (The fog of a frame with rays is not carried into one without: its programs and its pictures may be others.)
    let changed = rays.is_some() && before.is_some() && rays != before;
    match (rays, without) {
        (None, _) => Told { anew: true, works: with || without == Some(true) },
        (Some(true), _) => Told { anew: changed, works: with },
        (Some(false), None) => Told { anew: true, works: with },
        (Some(false), Some(works)) => Told { anew: changed, works },
    }
}

/// Whether a part is in place and not held off just now.
fn works(part: &Part) -> bool {
    part.is_in_place() && part.works()
}

unsafe extern "system" fn update() {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    let now_us = BEGAN.get_or_init(Instant::now).elapsed().as_micros() as u64;
    let title = Title(BASE.load(Acquire));
    // SAFETY: we stand in for the title's own call, on its thread; questions it asks right behind it itself. (Behind a cut it is asked no more than it was.)
    let rays = unsafe { if title.says(CUT) || title.says(TIME_JUMPS) { None } else { Some(title.says(RAYS)) } };
    let before = match rays {
        Some(rays) => BEFORE.swap(1 + u8::from(rays), Relaxed),
        None => BEFORE.load(Relaxed),
    };
    let told = told(rays, (before != 0).then_some(before == 2), works(&FOG_REST), FOG_REST_RAYLESS.is_in_place().then(|| FOG_REST_RAYLESS.works()));
    let step = {
        let mut beat = BEAT.lock().unwrap_or_else(PoisonError::into_inner);
        beat.frame(now_us, told.anew);
        beat.choose(now_us, told.works && !crate::script_watch::cutscene_plays(), Change::Nothing, !passes::ready())
    };
    passes::frame(chosen(step));
    FRAMES[step as usize].fetch_add(1, Relaxed);
    RAYLESS.fetch_add(u64::from(step == Step::Rests && rays == Some(false)), Relaxed);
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
    let rayless = RAYLESS.swap(0, Relaxed);
    (ran + rests > 0).then(|| {
        let mut line = format!(
            "the fog: made in {ran} of {} frames ({due} at their turn, {calm} without rays, in a slow frame or within two seconds of a load or a cut, {unkept} \
             because none was put aside, {held} held off or in a cutscene), and carried over in {rests}",
            ran + rests
        );
        // (Only where that part is in place: everybody else's line is what it was.)
        if FOG_REST_RAYLESS.is_in_place() {
            line.push_str(&format!(", {rayless} of them without ray tracing (XIAOHU_NATIVE_PC_FOG_REST_RAYLESS)"));
        }
        line
    })
}

/// # Safety
/// See [`super::install`]; behind [`super::probe_rest`]'s, which looks at the call as it is.
pub(super) unsafe fn install(base: usize) {
    // (Each is asked once, and only what is wanted is spoken of: with neither nothing is looked at or changed.)
    let wanted: Vec<&Part> = [&FOG_REST, &FOG_REST_RAYLESS].into_iter().filter(|part| part.wanted()).collect();
    if wanted.is_empty() {
        return;
    }
    let is_not = |why: &str| wanted.iter().for_each(|part| part.is_not(why));
    // SAFETY: code of the program mapped at `base`, by contract.
    let code = |rva: usize, len: usize| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, len) };
    if let Some((rva, _)) = gather_rest::shared_code().into_iter().find(|(rva, bytes)| code(*rva, bytes.len()) != *bytes) {
        return is_not(&format!("+{rva:#x} is not the code expected"));
    }
    BASE.store(base, Release);
    // SAFETY: by contract; a direct call, compared, of a function without arguments.
    match unsafe { xiaohu_native_loader::call_site(base + CALL.0, &CALL.1, update as *const () as usize) } {
        Ok(()) => {
            passes::asks();
            for part in &wanted {
                if std::ptr::eq(*part, &FOG_REST) {
                    part.is_there("the fog is made 30 times a second with ray tracing, and carried over in the frames between");
                } else {
                    part.is_there("without ray tracing too the fog is made 30 times a second, and carried over in the frames between; the log's line \"the fog:\" says in how many");
                }
            }
        }
        Err(e) => is_not(&format!("+{:#x}: {e}", CALL.0)),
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
    fn each_switch_is_for_its_own_case_alone() {
        let (rays, none) = (Some(true), Some(false));
        // Without the part for frames without rays everything is what it was: such a frame is one behind a cut, whatever the other part does.
        for with in [false, true] {
            assert_eq!(told(none, none, with, None), Told { anew: true, works: with });
            assert_eq!(told(rays, rays, with, None), Told { anew: false, works: with });
            assert_eq!(told(None, rays, with, None), Told { anew: true, works: with });
        }
        // With it a frame without rays may rest, and one with rays goes by the other switch alone.
        assert_eq!(told(none, none, false, Some(true)), Told { anew: false, works: true });
        assert_eq!(told(rays, rays, false, Some(true)), Told { anew: false, works: false });
        assert_eq!(told(rays, rays, true, Some(true)), Told { anew: false, works: true });
        // Held off in its turn, the title makes the fog in every frame, and no cut is made up.
        assert_eq!(told(none, none, true, Some(false)), Told { anew: false, works: false });
        // A change from rays to none or back is a cut, in both directions; the first frame of a run is none, and a cut stays one.
        assert!(told(none, rays, true, Some(true)).anew && told(rays, none, true, Some(true)).anew && told(rays, none, true, None).anew);
        assert!(!told(none, None, true, Some(true)).anew && !told(rays, None, true, Some(true)).anew);
        assert!(told(None, none, false, Some(true)).anew && told(None, None, false, Some(true)).works);
    }

    #[test]
    fn without_rays_the_fog_rests_in_the_frames_between_as_with_them() {
        // Sixty frames a second without rays: with the part about half of them rest once the two seconds behind the start are over, without it none.
        let rested = |without: Option<bool>| {
            let (mut beat, mut last, mut rested) = (Beat::new(0), Chosen::Runs, 0);
            for n in 1..600u64 {
                let (now, told) = (n * 16_667, told(Some(false), (n > 1).then_some(false), false, without));
                beat.frame(now, told.anew);
                let next = chosen(beat.choose(now, told.works, Change::Nothing, last == Chosen::Runs));
                assert!(next != Chosen::Rests || last != Chosen::Runs, "{n}");
                rested += u32::from(next == Chosen::Rests);
                last = next;
            }
            rested
        };
        assert!((225..245).contains(&rested(Some(true))), "{}", rested(Some(true)));
        assert_eq!((rested(None), rested(Some(false))), (0, 0));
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