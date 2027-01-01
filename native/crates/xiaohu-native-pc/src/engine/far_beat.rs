//! Who is far away moves as often a second as the title's own numbers say, not twice as often because the PC makes twice the frames
//! (`XIAOHU_NATIVE_PC_FAR_BEAT=1`; off until it is measured and somebody has looked).
//!
//! Once a frame the title gives everybody who moves a level by how far away they are, and each level but the first has a rate: so many times a second
//! ([`RATES`]). It turns a rate into "every so many frames" with a frame's length that stands fixed in it ([`NOMINAL`], a 30th of a second, while the byte at
//! [`BY_NOMINAL`] is 1). So with 60 frames a second everybody far away moves twice as often as the numbers say, and with 100 frames more than three times.
//!
//! Here the three far levels get the frames between two turns that the real length of a frame gives ([`turn`]), and the title is handed, for its one call, the
//! rates of which its own sum makes just these. The first level, who is near, is never touched: they move in every frame. With frames as long as the title's own
//! or longer nothing is changed at all, and a level never gets fewer frames than the title gives it.
//!
//! **When not.** While something is looked at closely: another camera than that of play has the picture, one of the title's scenes or a cutscene plays, or the
//! lens is a scope's ([`super::fast_sim::close`]). The title's own rates stand then, as without this. In a mission it goes on: the rates by the second are those
//! the scripts were written with.
//!
//! **Beside `XIAOHU_NATIVE_FAR_RATES` and `XIAOHU_NATIVE_FAST_SIM`.** Those stand at the same call with lower rates and nearer distances of their own, and take
//! the frames they hold anything back in. This takes the others, in which they give the call to the title as it is (a mission, a fade, the frames behind a cut,
//! a turn held off): [`title`] is the one way to the title's function for both.
//!
//! **What it does not do.** The title also widens or narrows its distances so that all who move take a certain time a frame (the end of its function). Fewer
//! turns take less time, so it may widen them: the log's line says by how much the distances are multiplied, and one run with and one without tells.
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicUsize, Ordering::Relaxed};

use super::parts::FAR_BEAT;
use crate::title::{get, put};

/// `levels(manager, list)`, and its one call.
const LEVELS: usize = 0x14_12A0;
const CALL: (usize, [u8; 5]) = (0x500_77B1, [0xE8, 0xEA, 0x9A, 0x13, 0xFB]);
/// The last frame's real length (f32, seconds), without slow motion: what `levels` itself measures by.
const STEP: usize = 0xA94_3774;
/// In the manager: the fixed length of a frame (f32), the four rates a second (the first is that of who is near), the byte that says the fixed length counts,
/// how many levels there are after `levels` (those with the same frames are one), where each begins (f32, metres, squared, the first not used), by how much the
/// title multiplies its distances, and the frames between two turns of each.
const NOMINAL: usize = 0x2C;
const RATES: usize = 0x94;
const BY_NOMINAL: usize = 0xF9;
const COUNT: usize = 0xF4;
const BEGINS: usize = 0x120;
const WIDENED: usize = 0x130;
const FRAMES: usize = 0x140;
/// In the list: how many there are, and where; each is [`ITEM`] long, with its distance squared (f32) at [`APART`].
const MANY: usize = 4;
const ITEMS: usize = 8;
const ITEM: usize = 0x18;
const APART: usize = 0x10;

/// Where the program is; nought: this is not in place.
static BASE: AtomicUsize = AtomicUsize::new(0);
/// The mean length of a frame (f32 bits), and the frames between two turns that each far level has now (nought: none yet).
static MEAN: AtomicU32 = AtomicU32::new(0);
static KEPT: [AtomicU8; 3] = [const { AtomicU8::new(0) }; 3];

/// A shorter step is no frame, and a frame counts as no longer than the second.
const SHORTEST: f32 = 0.002;
const LONGEST: f32 = 0.1;
/// How much of the way to a frame's length the mean goes, where that frame is longer than the mean and where it is shorter. To longer frames twice as fast: with
/// them the turns come too seldom until the mean has followed, with shorter ones only more often than they must.
const FOLLOWS: [f32; 2] = [0.1, 0.05];
/// A level gets one frame more as soon as the mean has room for it but for a hundredth (60 frames a second for 10 times are 6, also where they are 59.9), and
/// keeps its frames until its turns come less often than 93 of 100 times the title's rate. Between the two nothing changes, so a frame rate that wanders by a
/// few frames deals nobody's turns anew.
const ROOM: f32 = 1.01;
const KEEPS: f32 = 0.93;
/// No level gets more frames: the title keeps no more than 63 for each who moves.
const MOST: u32 = 60;
/// With a mean frame this near the title's own (as a share of it) or longer, the title's own rates stand.
const SAME: f32 = 0.98;

/// The next mean length, behind a frame of `step`. A step that is none (nought while the game is paused, or no number) leaves the mean as it is.
fn mean_of(mean: f32, step: f32) -> f32 {
    if !(step >= SHORTEST && step.is_finite()) {
        return if mean > 0.0 { mean } else { 0.0 };
    }
    let step = step.min(LONGEST);
    if !(mean > 0.0) {
        return step;
    }
    mean + (step - mean) * FOLLOWS[usize::from(step < mean)]
}

/// The whole frames the title makes of so many: at least one, at most 255.
fn whole(frames: f32) -> u32 {
    (frames as u32).clamp(1, 255)
}

/// The frames between two turns for a level that would have one every `wanted` frames (not a whole number), when it has `kept` now.
fn turn(kept: u8, wanted: f32) -> u8 {
    let now = whole(wanted * ROOM).min(MOST) as u8;
    if now > kept || wanted < f32::from(kept) * KEEPS { now } else { kept }
}

/// The rates to hand to the title in place of its `own`, where a frame takes `mean` and the title goes by `nominal`. None: its own stand. `kept` are the frames
/// of the three far levels, which it brings up to date.
fn ours(kept: &mut [u8; 3], own: [f32; 4], nominal: f32, mean: f32) -> Option<[f32; 4]> {
    if !(nominal > 0.0 && nominal <= LONGEST && mean > 0.0 && mean < nominal * SAME) {
        return None;
    }
    let mut rates = own;
    let mut other = false;
    for (level, kept) in kept.iter_mut().enumerate() {
        let rate = own[level + 1];
        if !(rate > 0.0 && rate.is_finite()) {
            continue;
        }
        *kept = turn(*kept, 1.0 / (rate * mean));
        // (Never fewer than the title's own, and its own number where they are the same. Half a frame beside the whole one, so its sum cannot come out one less.)
        if u32::from(*kept) > whole(1.0 / (rate * nominal)) {
            rates[level + 1] = 1.0 / ((f32::from(*kept) + 0.5) * nominal);
            other = true;
        }
    }
    other.then_some(rates)
}

/// The title's `levels` at its own rates, for whoever stands at its one call: `call` calls it, once, with `manager` and `list`. Where this part is in place
/// and works, the three far levels have the rates by the second for that call, unless something is looked at `close`ly.
///
/// # Safety
/// `manager` and `list` are the arguments the title's call has in this frame, and `call` calls the title's function with them.
pub(super) unsafe fn title(manager: usize, list: usize, close: bool, call: impl FnOnce()) {
    let base = BASE.load(Relaxed);
    if base == 0 {
        return call();
    }
    // SAFETY: by contract; the places in the manager are those the title's function reads and writes, which `install` has compared, and nobody else has them
    // in this call.
    unsafe {
        let (nominal, own): (f32, [f32; 4]) = (get(manager + NOMINAL), get(manager + RATES));
        // (A frame longer than the title's own counts as that: beyond it nothing is changed anyway, and one long frame among short ones says little.)
        let mean = mean_of(f32::from_bits(MEAN.load(Relaxed)), get::<f32>(base + STEP).min(nominal));
        MEAN.store(mean.to_bits(), Relaxed);
        // (Where the byte is not 1 the title goes by the length it measures itself, and nothing is left to do.)
        let works = FAR_BEAT.works() && !close && get::<u8>(manager + BY_NOMINAL) == 1;
        let mut kept = [0, 1, 2].map(|level| KEPT[level].load(Relaxed));
        let rates = if works { ours(&mut kept, own, nominal, mean) } else { None };
        for (level, frames) in kept.into_iter().enumerate() {
            KEPT[level].store(frames, Relaxed);
        }
        match rates {
            Some(rates) => {
                put(manager + RATES, rates);
                call();
                put(manager + RATES, own);
            }
            None => call(),
        }
        tells(manager, list, rates.is_some(), close, mean);
    }
}

/// In place of the title's call, once a frame, where no rates of `fast_sim` stand there.
unsafe extern "win64" fn levels(manager: usize, list: usize) {
    let base = BASE.load(Relaxed);
    // SAFETY: the title's function, whose one call this stands in for, with its arguments; the program is the one known (`install`).
    unsafe {
        let titles = std::mem::transmute::<usize, unsafe extern "win64" fn(usize, usize)>(base + LEVELS);
        title(manager, list, super::fast_sim::close(base), || titles(manager, list));
    }
}

/// Every 2,000th frame that came by here: how many of them had the rates by the second, and what the title made of the last one.
///
/// # Safety
/// The arguments of `levels`, behind its call.
unsafe fn tells(manager: usize, list: usize, ours: bool, close: bool, mean: f32) {
    static SEEN: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
    SEEN[1].fetch_add(u32::from(ours), Relaxed);
    SEEN[2].fetch_add(u32::from(close), Relaxed);
    if SEEN[0].fetch_add(1, Relaxed) + 1 < 2_000 {
        return;
    }
    let [all, ours, close] = [0, 1, 2].map(|n| SEEN[n].swap(0, Relaxed));
    // SAFETY: by contract: the title has just written these, and the list has so many.
    unsafe {
        let levels = get::<u32>(manager + COUNT).clamp(1, 4) as usize;
        let (begins, frames): ([f32; 4], [u8; 4]) = (get(manager + BEGINS), get(manager + FRAMES));
        let (many, items): (u32, usize) = (get(list + MANY), get(list + ITEMS));
        let mut there = [0u32; 4];
        for item in 0..many as usize {
            let apart: f32 = get(items + item * ITEM + APART);
            there[begins[1..levels].iter().filter(|begin| apart >= **begin).count()] += 1;
        }
        let metres: Vec<f32> = begins[1..levels].iter().map(|begin| begin.max(0.0).sqrt().round()).collect();
        tracing::info!(
            "the far beat: {all} frames, {ours} of them with the rates by the second, {close} looked at closely (a cutscene, another camera, a scope); in the last \
             one {:?} moved in every frame, and from {metres:?} m on {:?} in every {:?}th; the title multiplies its distances by {:.2}; a frame takes {:.1} ms",
            there[0],
            &there[1..levels],
            &frames[1..levels],
            get::<f32>(manager + WIDENED),
            mean * 1e3
        );
    }
}

/// How this goes into place.
#[derive(Debug, PartialEq)]
enum Way {
    /// Rates of `fast_sim` stand at the title's call: it asks [`title`] in the frames it holds nothing back in, and no call is taken here.
    Theirs,
    /// The call is the title's still, and becomes ours.
    Ours,
    /// The title's code is not the one known: nothing.
    Unknown,
}

/// `theirs`: the call is `fast_sim`'s. `known`: whether the title's code is the one known. That is asked only where the call is the title's still:
/// `fast_sim` has compared the same code before it changed it, and behind that the call's bytes (and those of the one after it) are not the title's any
/// more, so they would never be found the same.
fn way(theirs: bool, known: impl FnOnce() -> bool) -> Way {
    if theirs {
        Way::Theirs
    } else if known() {
        Way::Ours
    } else {
        Way::Unknown
    }
}

/// # Safety
/// `base` is where the known program is mapped, and it does not run yet. Behind `fast_sim::install`, whose rates stand at the same call.
pub(super) unsafe fn install(base: usize) {
    if !FAR_BEAT.wanted() {
        return;
    }
    let there = "who is far away moves as often a second as the title's numbers say, not more often with shorter frames";
    // SAFETY: code of the program mapped at `base`, by contract.
    match way(super::fast_sim::has_the_call(), || unsafe { super::fast_sim::levels_known(base) }) {
        Way::Theirs => {
            BASE.store(base, Relaxed);
            FAR_BEAT.is_there(&format!("{there}, in the frames that XIAOHU_NATIVE_FAR_RATES or XIAOHU_NATIVE_FAST_SIM leaves to the title"));
        }
        Way::Unknown => FAR_BEAT.is_not("the title's code that gives everybody a level is not the one expected"),
        // SAFETY: by contract; the call's bytes are compared, and ours takes what the title's does.
        Way::Ours => match unsafe { xiaohu_native_loader::call_site(base + CALL.0, &CALL.1, levels as *const () as usize) } {
            Ok(()) => {
                BASE.store(base, Relaxed);
                FAR_BEAT.is_there(there);
            }
            Err(e) => FAR_BEAT.is_not(&e.to_string()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The title's own frame.
    const A_30TH: f32 = 1.0 / 30.0;
    /// Who is near (any number that gives every frame), and three far levels.
    const OWN: [f32; 4] = [1000.0, 14.0, 10.0, 5.0];

    /// What the title makes of the rates it is handed: the frames between two turns of each level.
    fn titles(rates: [f32; 4]) -> [u32; 4] {
        rates.map(|rate| whole(1.0 / (rate * A_30TH)))
    }

    /// The frames of all four levels behind `frames` frames of `fps`, from what was kept.
    fn settled(kept: &mut [u8; 3], fps: f32, frames: usize) -> [u32; 4] {
        let mut rates = None;
        for _ in 0..frames {
            rates = ours(kept, OWN, A_30TH, 1.0 / fps);
        }
        titles(rates.unwrap_or(OWN))
    }

    #[test]
    fn the_turns_go_by_the_second_and_who_is_near_moves_in_every_frame() {
        assert_eq!(titles(OWN), [1, 2, 3, 6], "the title's own, for its 30 frames");
        for (fps, frames) in [(10.0, [1, 2, 3, 6]), (30.0, [1, 2, 3, 6]), (30.5, [1, 2, 3, 6]), (45.0, [1, 3, 4, 9]), (60.0, [1, 4, 6, 12]), (120.0, [1, 8, 12, 24])] {
            assert_eq!(settled(&mut [0; 3], fps, 1), frames, "{fps}");
        }
        // (The title keeps no more than 63 frames for each who moves.)
        assert_eq!(settled(&mut [0; 3], 500.0, 1), [1, 36, 50, 60]);
        // With a first rate that is the title's 30 frames, not more: still every frame at 120.
        let rates = ours(&mut [0; 3], [30.0, 14.0, 10.0, 5.0], A_30TH, 1.0 / 120.0).unwrap();
        assert_eq!(rates[0], 30.0);
    }

    #[test]
    fn a_steady_frame_rate_has_the_same_turns_wherever_it_came_from() {
        for from in [30.0, 45.0, 57.0, 63.0, 90.0, 144.0] {
            let mut kept = [0; 3];
            settled(&mut kept, from, 1);
            assert_eq!(settled(&mut kept, 60.0, 1), [1, 4, 6, 12], "from {from}");
        }
    }

    #[test]
    fn a_frame_rate_that_wanders_deals_nothing_anew_and_no_rate_falls_far_under_the_titles() {
        let mut kept = [0; 3];
        assert_eq!(settled(&mut kept, 60.0, 1), [1, 4, 6, 12]);
        for fps in [59.0, 61.0, 57.0, 60.0, 62.0, 56.5] {
            assert_eq!(settled(&mut kept, fps, 1), [1, 4, 6, 12], "{fps}");
        }
        assert_eq!(settled(&mut kept, 52.0, 1), [1, 3, 5, 10]);
        // Up and down through every rate: each level's turns come at least 93 of 100 times as often as the title says, and never more often than in the
        // title's own frames.
        let mut kept = [0; 3];
        for fps in (31..=200).chain((31..=200).rev()) {
            let frames = settled(&mut kept, fps as f32, 1);
            for level in 1..4 {
                let a_second = fps as f32 / frames[level] as f32;
                assert!(a_second >= OWN[level] * 0.929, "{fps}: {a_second} for {}", OWN[level]);
                assert!(frames[level] >= titles(OWN)[level], "{fps}");
            }
        }
    }

    #[test]
    fn numbers_that_say_nothing_change_nothing() {
        for (nominal, mean) in [(0.0, 0.01), (f32::NAN, 0.01), (A_30TH, 0.0), (A_30TH, f32::NAN), (A_30TH, A_30TH), (A_30TH, 0.05), (0.5, 0.01)] {
            assert_eq!(ours(&mut [0; 3], OWN, nominal, mean), None, "{nominal} {mean}");
        }
        let rates = ours(&mut [0; 3], [1000.0, f32::NAN, 0.0, 5.0], A_30TH, 1.0 / 60.0).unwrap();
        assert!(rates[1].is_nan() && rates[2] == 0.0 && titles(rates)[3] == 12);
    }

    #[test]
    fn where_the_call_is_fast_sims_the_titles_code_is_not_compared_again() {
        assert_eq!(way(true, || unreachable!("the call's bytes are fast_sim's by now")), Way::Theirs);
        assert_eq!([way(false, || true), way(false, || false)], [Way::Ours, Way::Unknown]);
        // The call both stand at, and the one to `levels`.
        assert!(xiaohu_native_loader::callhook::is_call_to(&CALL.1, CALL.0, LEVELS));
    }

    #[test]
    fn the_mean_follows_longer_frames_faster() {
        assert_eq!(mean_of(0.0, 1.0 / 60.0), 1.0 / 60.0);
        assert_eq!(mean_of(0.0, 5.0), LONGEST, "a loading screen");
        assert_eq!([mean_of(f32::NAN, f32::NAN), mean_of(0.02, f32::NAN), mean_of(0.02, f32::INFINITY)], [0.0, 0.02, 0.02]);
        assert_eq!([mean_of(0.02, 0.0), mean_of(0.02, -1.0), mean_of(0.0, 0.0)], [0.02, 0.02, 0.0], "a paused game");
        let run = |from: f32, to: f32, frames: usize| (0..frames).fold(1.0 / from, |mean, _| mean_of(mean, 1.0 / to));
        // From 60 frames a second to 30: behind eight frames the mean is past 40, and the level of 5 times a second has 7 frames, not 12.
        let down = run(60.0, 30.0, 8);
        assert!(1.0 / down < 40.0);
        assert_eq!(turn(12, 1.0 / (5.0 * down)), 7);
        // From 30 to 60 the mean has gone less of the way behind eight frames, and is there behind forty.
        assert!(1.0 / run(30.0, 60.0, 8) < 40.0 && 1.0 / run(30.0, 60.0, 40) > 50.0);
        // One long frame among short ones counts as one of the title's: a level of 6 frames has 5 for a while, and 6 again.
        let behind = mean_of(1.0 / 60.0, A_30TH);
        assert_eq!(turn(6, 1.0 / (10.0 * behind)), 5);
        let later = (0..80).fold(behind, |mean, _| mean_of(mean, 1.0 / 60.0));
        assert_eq!(turn(5, 1.0 / (10.0 * later)), 6);
    }
}
