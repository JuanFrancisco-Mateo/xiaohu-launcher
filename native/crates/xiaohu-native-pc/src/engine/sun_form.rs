//! The sun's shadows do not jump between their two forms (`XIAOHU_NATIVE_PC_STEADY_SUN_SHADOWS=1`; off until a run has shown that they do).
//!
//! In every frame the title asks one function whether the sun's four maps are drawn at half their width and filtered for every other pixel by programs of
//! their own ([`HALF`]; `small.rs` has the switch that always says no). The answer comes from marks of the picture's profile and from the profile's level.
//! The title works the level out anew each time (`+0x3281E80`): from the player's settings, from the hour (the hour or two before and behind the sun's rise and
//! fall at 6 and 18, and the night, are cases of their own), and at night also from a map of the world that is read at a place which moves with the player, and
//! cut to a whole number. Nothing in it remembers the frame before. So a number that lies near a step while one drives could change the form from one frame to
//! the next, and with it every shadow in the picture. (The frame's time was not found in it: the form does not say that the card is busy.)
//!
//! Here the whole maps come at once when they are asked for, and the half ones only after the title has asked for them for [`ASKED_FOR`] without a break.
//! That way round nothing is ever drawn coarser than the title wants it, and a place that is coarse for minutes still gets what it saves.
//!
//! The log counts both in one run: how often the title changed its mind, and how often the picture did ([`line`]).
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use xiaohu_native_game::hooks::Function;

use super::parts::STEADY_SUN_SHADOWS;

/// `half(profile) -> al` (push rsi; push rdi; sub rsp, 58h; mov rsi, rcx), called from one place.
const HALF: Function = Function { rva: 0x328_2450, entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x58, 0x48, 0x89, 0xCE], rip_relative: &[] };
/// Of the profile, for the log: its level (u32), and the five marks the function reads before it goes by the level.
const LEVEL: usize = 0x184;
const MARKS: usize = 0x1A4;
/// With one of these the function is not asked.
const ALWAYS_ONE: [&str; 3] = ["XIAOHU_NATIVE_FULL_SUN_SHADOWS", "XIAOHU_NATIVE_HALF_SUN_SHADOWS", "XIAOHU_NATIVE_SHARP_SHADOWS"];

/// So long (microseconds) the half maps are asked for before they come.
const ASKED_FOR: u64 = 5_000_000;
/// So many changes of the title's mind are in the log one by one.
const NAMED: u32 = 40;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static FORM: Mutex<Form> = Mutex::new(Form::new());

/// What the title asked for and what it got, and since the last report how often either changed.
struct Form {
    /// Asked for last, and since when (microseconds).
    asked: Option<(bool, u64)>,
    shown: bool,
    frames: u32,
    half: u32,
    /// The title's, and the picture's.
    changes: [u32; 2],
    /// The shortest time the title stayed with one answer.
    shortest: Option<u64>,
    /// Of the whole run.
    named: u32,
}

impl Form {
    const fn new() -> Form {
        Form { asked: None, shown: false, frames: 0, half: 0, changes: [0; 2], shortest: None, named: 0 }
    }

    /// The title asks for the half maps or not: whether it gets them, and how long it had stayed with the other answer if this is a new one.
    fn one(&mut self, half: bool, now: u64, steady: bool) -> (bool, Option<u64>) {
        self.frames += 1;
        self.half += u32::from(half);
        let Some((before, since)) = self.asked else {
            // (The first frame of all has nothing to jump from.)
            self.asked = Some((half, now));
            self.shown = half;
            return (half, None);
        };
        let stayed = (before != half).then(|| now.saturating_sub(since));
        if let Some(stayed) = stayed {
            self.asked = Some((half, now));
            self.changes[0] += 1;
            self.shortest = Some(self.shortest.map_or(stayed, |shortest| shortest.min(stayed)));
        }
        let since = if stayed.is_some() { now } else { since };
        let shows = half && (!steady || self.shown || now.saturating_sub(since) >= ASKED_FOR);
        self.changes[1] += u32::from(shows != self.shown);
        self.shown = shows;
        (shows, stayed)
    }

    fn line(&mut self) -> Option<String> {
        let (frames, half, [asked, shown], shortest) = (self.frames, self.half, self.changes, self.shortest);
        (self.frames, self.half, self.changes, self.shortest) = (0, 0, [0; 2], None);
        (frames > 0).then(|| {
            let shortest = shortest.map_or(String::new(), |us| format!(" (its shortest stay with one: {:.0} ms)", us as f64 / 1000.0));
            format!("the sun's shadows: the engine wanted the half maps in {half} of {frames} frames and changed its mind {asked} times{shortest}; the picture changed {shown} times")
        })
    }
}

unsafe extern "system" fn half(profile: usize) -> u8 {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    // SAFETY: the function this stands in for, with its argument.
    let asked = unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(usize) -> u8>(ORIGINAL.load(Acquire))(profile) } != 0;
    let now = BEGAN.get_or_init(Instant::now).elapsed().as_micros() as u64;
    let (shows, new) = {
        let mut form = FORM.lock().unwrap_or_else(PoisonError::into_inner);
        let (shows, stayed) = form.one(asked, now, STEADY_SUN_SHADOWS.works());
        form.named = form.named.saturating_add(u32::from(stayed.is_some()));
        (shows, stayed.filter(|_| form.named <= NAMED))
    };
    if let Some(stayed) = new {
        // SAFETY: the title's own profile, of which the function just read the same.
        let (level, marks) = unsafe { (((profile + LEVEL) as *const u32).read_unaligned(), ((profile + MARKS) as *const [u8; 5]).read()) };
        let to = if asked { "half" } else { "whole" };
        tracing::info!("the sun's shadows: the engine wants the {to} maps, after {:.0} ms with the others (level {level}, marks {marks:?})", stayed as f64 / 1000.0);
    }
    u8::from(shows)
}

/// For the log: how often the title and the picture changed since the last time.
pub(crate) fn line() -> Option<String> {
    FORM.lock().unwrap_or_else(PoisonError::into_inner).line()
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    if !STEADY_SUN_SHADOWS.wanted() {
        return;
    }
    if let Some(switch) = ALWAYS_ONE.into_iter().find(|switch| xiaohu_native_core::switch::on(switch)) {
        STEADY_SUN_SHADOWS.is_not(&format!("with {switch} they have one form always"));
        return;
    }
    if super::crisp_shadows::wants_full_sun_shadows() {
        STEADY_SUN_SHADOWS.is_not(&format!("with {} they have one form always", super::crisp_shadows::SWITCH));
        return;
    }
    // SAFETY: by contract; the bytes are compared, and ours takes and gives what the engine's does.
    match unsafe { super::before(base, &HALF, half as *const () as usize, &ORIGINAL, "the sun's shadows") } {
        Ok(()) => STEADY_SUN_SHADOWS.is_there("the sun's shadows go to maps of half the width only after five seconds"),
        Err(e) => STEADY_SUN_SHADOWS.is_not(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: u64 = 16_667;

    /// What the picture has, frame by frame.
    fn shown(asked: impl Iterator<Item = bool>, steady: bool) -> (Vec<bool>, Form) {
        let mut form = Form::new();
        let shown = asked.enumerate().map(|(n, half)| form.one(half, n as u64 * FRAME, steady).0).collect();
        (shown, form)
    }

    #[test]
    fn a_title_that_cannot_decide_keeps_the_whole_maps() {
        let (seen, mut form) = shown((0..600).map(|n| n % 2 == 1), true);
        assert!(seen.iter().all(|half| !half));
        assert_eq!((form.changes, form.half, form.shortest), ([599, 0], 300, Some(FRAME)));
        let line = form.line().unwrap();
        assert!(line.contains("in 300 of 600 frames and changed its mind 599 times (its shortest stay with one: 17 ms)"), "{line}");
        assert!(line.ends_with("the picture changed 0 times"), "{line}");
        // The next report begins anew, and with no frame there is none.
        assert_eq!(form.line(), None);
    }

    #[test]
    fn held_off_the_title_has_its_way() {
        let asked = || (0..600).map(|n| n % 7 < 3);
        let (seen, form) = shown(asked(), false);
        assert!(seen.into_iter().eq(asked()));
        assert_eq!(form.changes[0], form.changes[1]);
    }

    #[test]
    fn the_half_maps_come_late_and_the_whole_ones_at_once() {
        // Whole for a second, half for ten, then whole.
        let (seen, form) = shown((0..720).map(|n| (60..660).contains(&n)), true);
        let first = seen.iter().position(|half| *half).unwrap();
        assert_eq!(first as u64, 60 + ASKED_FOR.div_ceil(FRAME));
        assert!(seen[first..660].iter().all(|half| *half) && seen[660..].iter().all(|half| !half));
        assert_eq!(form.changes, [2, 2]);
    }

    #[test]
    fn never_coarser_than_asked_and_no_jump_at_the_start() {
        let asked: Vec<bool> = (0..3000u32).map(|n| n % 900 > 400 || n % 13 == 0).collect();
        let (seen, _) = shown(asked.iter().copied(), true);
        assert!(seen.iter().zip(&asked).all(|(seen, asked)| *asked || !seen));
        // A world that begins with the half maps has them from its first frame.
        assert!(shown([true; 5].into_iter(), true).0.iter().all(|half| *half));
    }

    #[test]
    fn the_place_is_the_one_the_switch_for_whole_maps_knows() {
        // The one call, as `small.rs` compares it.
        assert_eq!((0x146_E483usize + 5).wrapping_add_signed(i32::from_le_bytes([0xC8, 0x3F, 0xE1, 0x01]) as isize), HALF.rva);
    }
}
