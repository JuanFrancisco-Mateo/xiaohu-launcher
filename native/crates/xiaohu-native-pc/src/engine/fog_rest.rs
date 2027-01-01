//! The fog, the smoke and the light in the air rest in the frames between the console's (`XIAOHU_NATIVE_PC_FOG_REST=1`; off until it is measured and looked at).
//!
//! With ray tracing the console shows 30 frames a second and marches through its fog as often. Here a frame between two of those takes the fog of the last one,
//! carried over to where everything is now (`render/fog_rest.rs`); so it also rests while the view turns. Under 40 frames a second, for two seconds
//! behind a cut or a load, in cutscenes and without ray tracing (the console shows 60 then) the title makes it in every frame.
//!
//! **Nor where it would trail** ([`super::fog_trails`]): while a lamp near by comes, goes, moves or turns (the player's own headlights, a car that passes, a
//! torch, a shot), and while the view goes on so far in a frame that smoke close by would be somewhere else. Such a frame is the title's own and nothing is put
//! aside in it; the first one behind it is put aside, and the one behind that may rest. Another weather, lightning, another room and a jump of the clock
//! are another light: two seconds in every frame, as behind a cut. The log's line says how many frames each of them took.
//!
//! `XIAOHU_NATIVE_PC_FOG_REST_RAYLESS=1` (a part of its own, off by itself) does the same without ray tracing, where the console makes its fog 60 times a second:
//! for those who play without rays, as nearly everybody with a Radeon does. Each of the two switches is for its own case alone ([`told`]), and a change from
//! rays to none or back counts as a cut. No card has run it so.
//!
//! The way is taken over from another project (`native/NOTICE.md`).
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};

use super::beats::{self, Who};
use super::fog_trails::{self, Trails, WHYS, Why};
use super::gather_rest;
use super::parts::{FOG_REST, FOG_REST_RAYLESS, Part};
use super::probe_rest::{Beat, CUT, Change, RAYS, STEPS, Step, TIME_JUMPS, Title};
use crate::render::fog_rest::{self as passes, Chosen};

/// The title's call of the light caches' update, once a frame before anything of it is recorded, and where it goes.
const CALL: (usize, [u8; 5]) = (0x22_99E6, [0xE8, 0xB5, 0x31, 0, 0]);
const UPDATE: usize = 0x22_CBA0;

/// (Where all go by one period ([`beats`]) the fog is made in the frames in which the light caches rest, beside the gathering. By itself its turns lie a period
/// behind the last frame in which it had to be made, so beside the one or the other as it happens.)
static STATE: Mutex<State> = Mutex::new(State { beat: Beat::placed(0, beats::HALF_US), trails: Trails::new(), kept: false });
static BASE: AtomicUsize = AtomicUsize::new(0);
/// Frames since the last line, by [`Step`].
static FRAMES: [AtomicU64; STEPS] = [const { AtomicU64::new(0) }; STEPS];
/// Frames since the last line in which the fog was made because it would have trailed, by [`Why`]; and those with another light or weather.
static TRAILS: [AtomicU64; WHYS] = [const { AtomicU64::new(0) }; WHYS];
static OTHER_LIGHT: AtomicU64 = AtomicU64::new(0);
/// Of those at rest, the ones without ray tracing.
static RAYLESS: AtomicU64 = AtomicU64::new(0);
/// Whether the frame before had rays: 0 nobody knows, 1 none, 2 some.
static BEFORE: AtomicU8 = AtomicU8::new(0);

/// What the last frame leaves for the next.
struct State {
    beat: Beat,
    trails: Trails,
    /// The last fog that was made was put aside. (A frame that would have trailed is not, and what was put aside before it is too old then.)
    kept: bool,
}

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
    let now_us = beats::now_us();
    let title = Title(BASE.load(Acquire));
    // SAFETY: we stand in for the title's own call, on its thread; questions it asks right behind it itself. (Behind a cut it is asked no more than it was.)
    let rays = unsafe { if title.says(CUT) || title.says(TIME_JUMPS) { None } else { Some(title.says(RAYS)) } };
    let before = match rays {
        Some(rays) => BEFORE.swap(1 + u8::from(rays), Relaxed),
        None => BEFORE.load(Relaxed),
    };
    let told = told(rays, (before != 0).then_some(before == 2), works(&FOG_REST), FOG_REST_RAYLESS.is_in_place().then(|| FOG_REST_RAYLESS.works()));
    let works = told.works && !crate::script_watch::cutscene_plays();
    let (step, chosen) = {
        let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
        let state = &mut *state;
        state.beat.frame(now_us, told.anew);
        // SAFETY: we are on the thread of the update, and all it reads was found in its place (`install`).
        let (change, why) = unsafe { state.trails.look(title, works && state.beat.may_rest(now_us)) };
        if let Some(why) = why {
            TRAILS[why as usize].fetch_add(1, Relaxed);
        }
        OTHER_LIGHT.fetch_add((change == Change::Whole).into(), Relaxed);
        state.chooses(now_us, works, change, passes::ready(), beats::common())
    };
    passes::frame(chosen);
    beats::chose(Who::Fog, step);
    FRAMES[step as usize].fetch_add(1, Relaxed);
    RAYLESS.fetch_add(u64::from(step == Step::Rests && rays == Some(false)), Relaxed);
    // SAFETY: the function the title called, which has no arguments.
    unsafe { std::mem::transmute::<usize, unsafe extern "system" fn()>(title.0 + UPDATE)() };
}

impl State {
    /// What a frame does, behind [`Beat::frame`]. `ready`: what was put aside last is whole and not too old.
    fn chooses(&mut self, now_us: u64, works: bool, change: Change, ready: bool, common: bool) -> (Step, Chosen) {
        let step = self.beat.choose_in(now_us, works, change, !(ready && self.kept), common);
        let chosen = chosen(step, change == Change::Lamp);
        self.kept = chosen != Chosen::Runs;
        (step, chosen)
    }
}

/// A frame that runs at its turn, or because nothing was put aside yet, is put aside for the next one. One that would trail is not: as like as not the next
/// one would too, and to put it aside costs something.
fn chosen(step: Step, trails: bool) -> Chosen {
    match step {
        Step::Rests => Chosen::Rests,
        Step::Lamp if trails => Chosen::Runs,
        Step::Due | Step::Lamp => Chosen::Keeps,
        Step::Held | Step::Calm => Chosen::Runs,
    }
}

/// For the log: in how many frames since the last time the fog was made, and why.
pub(crate) fn line() -> Option<String> {
    let [due, held, calm, lamp, rests] = [0, 1, 2, 3, 4].map(|n: usize| FRAMES[n].swap(0, Relaxed));
    let ran = due + held + calm + lamp;
    let trailed = TRAILS.each_ref().map(|n| n.swap(0, Relaxed));
    let others = OTHER_LIGHT.swap(0, Relaxed);
    // (The two are counted one after the other, so a line that falls between them may be one apart.)
    let unkept = lamp.saturating_sub(trailed.iter().sum());
    let rayless = RAYLESS.swap(0, Relaxed);
    (ran + rests > 0).then(|| {
        let mut line = format!(
            "the fog: made in {ran} of {} frames ({due} at their turn, {calm} without rays, in a slow frame or within two seconds of a load, a cut or another \
             light, {unkept} because none was put aside, {held} held off or in a cutscene, {} because it would have trailed), and carried over in {rests}{}",
            ran + rests,
            trailed.iter().sum::<u64>(),
            trails_said(trailed, others)
        );
        // (Only where that part is in place: everybody else's line is what it was.)
        if FOG_REST_RAYLESS.is_in_place() {
            line.push_str(&format!(", {rayless} of them without ray tracing (XIAOHU_NATIVE_PC_FOG_REST_RAYLESS)"));
        }
        line
    })
}

/// What the line says of the frames in which it would have trailed, and of another light. Nothing, where there was neither.
fn trails_said(trailed: [u64; WHYS], others: u64) -> String {
    let of = |why: Why| trailed[why as usize];
    let mut said = String::new();
    if trailed.iter().any(|n| *n > 0) {
        let (comes, moves, view) = (of(Why::Comes), of(Why::Moves), of(Why::View));
        said = format!("; it would have trailed in {comes} for a lamp that came or went near by, in {moves} for one that moved or turned, in {view} because the view went on");
    }
    if others > 0 {
        said.push_str(&format!("; another light or weather in {others}"));
    }
    said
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
    // SAFETY: by contract.
    if let Err(why) = unsafe { fog_trails::is_there(base) } {
        return is_not(&format!("where it would trail cannot be told: {why}"));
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
                let next = chosen(beat.choose(now, told.works, Change::Nothing, last == Chosen::Runs), false);
                assert!(next != Chosen::Rests || last != Chosen::Runs, "{n}");
                rested += u32::from(next == Chosen::Rests);
                last = next;
            }
            rested
        };
        assert!((225..245).contains(&rested(Some(true))), "{}", rested(Some(true)));
        assert_eq!((rested(None), rested(Some(false))), (0, 0));
    }

    /// Frames of 60 a second behind a calm start, each with what `change` says of it: what each of them does.
    fn played(frames: u64, change: impl Fn(u64) -> Change) -> Vec<Chosen> {
        let mut state = State { beat: Beat::new(0), trails: Trails::new(), kept: false };
        (1..=150 + frames)
            .map(|n| {
                let now = n * 16_667;
                state.beat.frame(now, false);
                state.chooses(now, true, n.checked_sub(151).map_or(Change::Nothing, &change), true, false).1
            })
            .skip(150)
            .collect()
    }

    #[test]
    fn while_it_would_trail_every_frame_is_the_titles_and_none_is_put_aside() {
        // A car passes for 20 frames.
        let all = played(60, |n| if (10..30).contains(&n) { Change::Lamp } else { Change::Nothing });
        assert!(all[..10].contains(&Chosen::Rests));
        assert!(all[10..30].iter().all(|chosen| *chosen == Chosen::Runs), "{all:?}");
        // The first behind it is put aside though what was put aside before the car is still there, and only then one rests.
        assert_eq!(all[30], Chosen::Keeps, "{all:?}");
        let rests = all[30..].iter().position(|chosen| *chosen == Chosen::Rests).unwrap();
        assert!((1..4).contains(&rests), "{all:?}");
        assert!(all[30..].iter().filter(|chosen| **chosen == Chosen::Rests).count() >= 12);
    }

    #[test]
    fn nothing_rests_on_a_fog_older_than_the_last_one_that_was_made() {
        // A lamp that comes and goes in every third frame.
        let all = played(300, |n| if n % 3 == 0 { Change::Lamp } else { Change::Nothing });
        assert!(all.windows(2).all(|two| two[1] != Chosen::Rests || two[0] != Chosen::Runs), "{all:?}");
    }

    #[test]
    fn another_weather_is_followed_by_two_seconds_in_every_frame() {
        let all = played(200, |n| if n == 20 { Change::Whole } else { Change::Nothing });
        assert!(all[20..138].iter().all(|chosen| *chosen == Chosen::Runs) && all[145..].contains(&Chosen::Rests), "{all:?}");
    }

    #[test]
    fn the_line_says_why_it_would_have_trailed_only_where_it_would() {
        assert_eq!(trails_said([0; WHYS], 0), "");
        assert_eq!(trails_said([0; WHYS], 2), "; another light or weather in 2");
        let said = trails_said([1, 2, 3], 0);
        assert!(said.contains("in 1 for a lamp that came or went") && said.contains("in 2 for one that moved") && said.contains("in 3 because the view"), "{said}");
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
            let next = chosen(beat.choose(now, true, Change::Nothing, !ready), false);
            assert!(next != Chosen::Rests || last != Chosen::Runs, "{n}");
            rested += u32::from(next == Chosen::Rests);
            last = next;
        }
        assert!((225..245).contains(&rested), "{rested}");
    }
}