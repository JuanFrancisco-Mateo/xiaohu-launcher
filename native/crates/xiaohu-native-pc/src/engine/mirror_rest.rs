//! The rays of the reflections on solid things rest in the frames between the console's (`XIAOHU_NATIVE_PC_MIRROR_REST=1`; off until it is measured and
//! looked at).
//!
//! In a frame that rests, only one corner of the picture is put on the list of what mirrors, so everything the title does with that list (rays, their
//! sorting, what they hit, the smoothing) has next to nothing to do; and in the place of the mixing with the frames before, a program of ours shows what the last
//! frame mirrored, where it is now (`render/mirror_rest.rs`). Water and glass have lists of their own and are left alone.
//!
//! When nothing rests is what [`super::gather_rest`] says, for the same reasons: a view that turns, cuts, cutscenes, slow frames, Ray Reconstruction; it
//! keeps the strict turn rule ([`super::gather_rest::STRICT`]) and does not take `XIAOHU_NATIVE_PC_REST_DRIVE`. At a walk (`XIAOHU_NATIVE_PC_REST_WALK=1`, off by
//! itself, and seen) it takes that part's rule for reflections ([`super::gather_rest::walk`]).
//! The title's count of these frames is kept in the same way.
//!
//! The places in the engine and the way are taken over from another project (`native/NOTICE.md`).
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};

use xiaohu_native_game::hooks::Function;

use super::gather_rest::{self, Rule, STRICT, State};
use super::parts::MIRROR_REST;
use super::probe_rest::{STEPS, Step, Title, leads};
use crate::render::mirror_rest as passes;

/// `mirrors()`: what a frame's reflections go by (push rsi; push rbx; sub rsp, 28h), called once a frame right behind the gathering's.
const MIRRORS: Function = Function { rva: 0x22_AEE0, entry: &[0x56, 0x53, 0x48, 0x83, 0xEC, 0x28], rip_relative: &[] };
/// The frames before are not to be used; and how far they are trusted (1: wholly).
const REFUSED: usize = 0x6B4_E038;
const TRUSTED: usize = 0x876_E200;
/// The count, 6 bits of it or 16; the function adds one. And how far off a frame at rest is.
const COUNT: usize = 0x876_E1A0;
const APART: u32 = 32;

/// mov r8d, 0FFFFh; mov edx, 3Fh.
const CODE: (usize, &[u8]) = (0x22_AF8A, &[0x41, 0xB8, 0xFF, 0xFF, 0, 0, 0xBA, 0x3F, 0, 0, 0]);
const NAMED_AT: [(usize, usize, usize); 5] =
    [(MIRRORS.rva, 0x22_99F1, 0), (REFUSED, 0x22_AF04, 1), (COUNT, 0x22_AF86, 0), (COUNT, 0x22_AFAC, 0), (TRUSTED, 0x22_B007, 0)];

/// Reflections keep the strict turn rule (see [`gather_rest::STRICT`]), but for the walk's where that part works.
const RULE: Rule = STRICT;
/// Frames since the last line that rested by the walk's rule alone.
static WIDER: AtomicU64 = AtomicU64::new(0);
/// (In the frames in which the light caches rest, so that not all of it falls into the same ones as the gathering's.)
static STATE: Mutex<State> = Mutex::new(State::new(0));
static BODY: AtomicUsize = AtomicUsize::new(0);
static PLACED: OnceLock<Title> = OnceLock::new();
/// Frames since the last line, by [`Step`].
static FRAMES: [AtomicU64; STEPS] = [const { AtomicU64::new(0) }; STEPS];
/// And those in which the title does not trust the frame before, and those in which nothing of ours could show it again ([`passes::ready`]).
static WHY: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

unsafe extern "system" fn mirrors() {
    if let Some(&title) = PLACED.get() {
        // SAFETY: we stand in for a function of the update's, on its thread; its own data.
        let step = unsafe {
            let (refused, ready) = (title.read::<u8>(REFUSED) != 0 || title.read::<f32>(TRUSTED) < 1.0, passes::ready());
            WHY[0].fetch_add(refused.into(), Relaxed);
            WHY[1].fetch_add((!ready).into(), Relaxed);
            let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
            let step = state.frame(title, MIRROR_REST.works(), refused || !ready, (COUNT, APART), gather_rest::walk(true).unwrap_or(RULE), [false; 2]);
            WIDER.fetch_add(state.rested_wider().into(), Relaxed);
            step
        };
        passes::frame(step == Step::Rests);
        FRAMES[step as usize].fetch_add(1, Relaxed);
    }
    // SAFETY: what the detour left of the function this stands in for, which has no arguments.
    unsafe { std::mem::transmute::<usize, unsafe extern "system" fn()>(BODY.load(Acquire))() };
}

/// For the log: in how many frames since the last time the reflections were traced, and why.
pub(crate) fn line() -> Option<String> {
    let [due, held, calm, turned, rests] = [0, 1, 2, 3, 4].map(|n: usize| FRAMES[n].swap(0, Relaxed));
    let ran = due + held + calm + turned;
    let [untrusted, unready] = WHY.each_ref().map(|n| n.swap(0, Relaxed));
    (PLACED.get().is_some() && ran + rests > 0).then(|| {
        format!(
            "the reflections: traced in {ran} of {} frames ({due} at their turn, {calm} in a slow frame, within two seconds of a load or a cut, or where they \
             cannot rest, {turned} while the view turned, {held} held off or in a cutscene), and shown again in {rests}; the title did not trust the frame before in \
             {untrusted}, and nothing was there to show it with in {unready}; {} rested by a wider rule alone",
            ran + rests,
            WIDER.swap(0, Relaxed)
        )
    })
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    if !MIRROR_REST.wanted() {
        return;
    }
    // SAFETY: code of the program mapped at `base`, by contract.
    let code = |rva: usize, len: usize| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, len) };
    let other = gather_rest::shared_code().into_iter().chain([CODE]).find(|(rva, bytes)| code(*rva, bytes.len()) != *bytes);
    if let Some((rva, _)) = other {
        return MIRROR_REST.is_not(&format!("+{rva:#x} is not the code expected"));
    }
    let other = gather_rest::shared_names().into_iter().chain(NAMED_AT).find(|&(place, at, after)| leads(at, code(at, 4).try_into().unwrap_or_default(), after) != place);
    if let Some((place, at, _)) = other {
        return MIRROR_REST.is_not(&format!("the code at +{at:#x} does not name +{place:#x}"));
    }
    // SAFETY: by contract; the bytes are compared, and neither function has arguments.
    match unsafe { super::before(base, &MIRRORS, mirrors as *const () as usize, &BODY, "the reflections") } {
        Ok(()) => {
            passes::asks();
            let _ = PLACED.set(Title(base));
            MIRROR_REST.is_there("the rays of the reflections on solid things are traced 30 times a second, not in every frame, while the view does not turn");
        }
        Err(e) => MIRROR_REST.is_not(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_at_rest_has_a_number_the_title_can_hold_and_no_traced_one_near() {
        // (Its step is one more, in 6 bits or in 16.)
        assert!(APART < 0x40 && APART >= 0x40 / 2);
        // The first piece compared lies behind what our jump takes.
        assert!(NAMED_AT.iter().all(|&(_, at, _)| !(MIRRORS.rva..MIRRORS.rva + MIRRORS.entry.len()).contains(&at)));
    }

    #[test]
    fn reflections_keep_the_strict_turn_rule_and_at_a_walk_a_tighter_one_than_the_light() {
        assert_eq!(RULE, gather_rest::STRICT);
        let (light, mirrors) = (gather_rest::walk_rule(None, false), gather_rest::walk_rule(None, true));
        assert!(mirrors != RULE && mirrors != light);
    }
}