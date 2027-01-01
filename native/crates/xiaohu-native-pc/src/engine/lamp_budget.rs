//! At night fewer lamps draw their shadows anew in a frame (`XIAOHU_NATIVE_PC_FEWER_LAMP_MAPS=1`; off by itself until a run has shown what it is worth).
//!
//! The title keeps a shadow map for each lamp near by, in which what stands still has its shadow, and draws in a frame those in which something may move, or
//! that it has just begun to keep: the most important first, and no more than [`LAMPS`] says. That is 16, or 12 with `local_shadow_quality = low`
//! (title+0x5726940). In a city by night (RTX 4070, 2560x1440, DLSS Quality, 3300 frames) those maps take 0.94 ms of the card a frame, in crowded streets
//! 1.4, where the sun's four take 0.3.
//!
//! **What a lamp too many loses.** Already with the title's 16: the last places before the end fade what moves out of their shadows within two seconds, and
//! behind the end it is gone at once. What stands still keeps its shadow, in the map that is kept. So a lamp cannot be left out now and then: its people
//! would have shadows in one frame and none in the next. It has to be the same lamps for a while, and those where nobody misses it.
//!
//! **Here** the number is another one in each frame, between 12 ([`FEW`]) and the title's. The title sorts its lamps twice: by how much they count (what they
//! reach by how far off they are, so their share of the picture, with more for some kinds), and by who has to be drawn. Both times we read the list behind it, and
//! the number is never less than it takes for the last lamp that [`must`] have its map: one whose light comes as near as [`NEAR`] to the camera, or that
//! is large for its distance, or that has no kept map to fall back on, because it moves itself (headlights) or is new. What is left to do without is the far
//! lamp that stands still, and it keeps the shadows of all that stands still. A lamp that waits for its first map, or for a new one of what stands still,
//! holds the number up for as long as it waits, so it gets it as soon as with the title: every one near by, and of the far ones the first in the list, for
//! [`PATIENCE`].
//! The number rises at once and falls by one in [`FALLS_US`], a little more than the title takes to fade a lamp, so nothing ends with a jerk.
//!
//! **What the title does not say** before it chooses is whether anything does move in a lamp's light just now, only whether the lamp throws shadows of what
//! moves. So each of those counts as if somebody stood in it.
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};

use xiaohu_native_game::hooks::Function;

use super::beats;
use super::parts::FEWER_LAMP_MAPS;
use super::probe_rest::{LAMP, MOST_LAMPS, leads};

/// `lamps() -> how many lamps may draw their maps in a frame` (movzx eax, byte [the number]; ret): asked by the function that chooses them alone
/// (title+0x1518430, and title+0x32817b0, which it calls).
const LAMPS: Function = Function { rva: 0x55B_BFC0, entry: &[0x0F, 0xB6, 0x05, 0x2D, 0x19, 0x52, 0x01], rip_relative: &[3] };
/// What the title does with its Low: `xor cl, 1; shl cl, 2; add cl, 12; mov [the number], cl`.
const LOW: (usize, [u8; 9]) = (0x572_6940, [0x80, 0xF1, 0x01, 0xC0, 0xE1, 0x02, 0x80, 0xC1, 0x0C]);

/// `qsort`, as the title has it from the system's library, and its two calls of it in the function that chooses: `call qword ptr [SORT]`.
const SORT: usize = 0x679_48B8;
const SORTS: [(usize, [u8; 6]); 2] = [(0x151_9006, [0xFF, 0x15, 0xAC, 0xB8, 0x27, 0x05]), (0x151_942C, [0xFF, 0x15, 0x86, 0xB4, 0x27, 0x05])];
/// By what each of them sorts: how much a lamp counts, and then who has to be drawn (`lea r9, [these]`, before each call).
const ORDERS: [usize; 2] = [0x55B_BC50, 0x327_DB30];
/// The lamps the lists speak of, with how far each reaches.
const ALL: usize = 0x887_1F40;
const REACH: usize = 0x40;
/// With the lowest bit of both the title keeps places for lamps of its own (a scene that is lit for a film): then its number stays.
const STAGED: [usize; 2] = [0x849_C034, 0x849_C035];

/// Code that is compared before anything is put in place.
const CODE: [(usize, &[u8]); 6] = [
    (0x55B_BFC7, &[0xC3]),
    (LOW.0, &LOW.1),
    // What a lamp of the list is written with: how much it counts, how far off, its number, its map, its flags, its fade, its name.
    (
        0x151_8F48,
        &[
            0xC5, 0xFA, 0x11, 0xB4, 0x0C, 0x28, 0x02, 0, 0, 0xC5, 0xFA, 0x11, 0x84, 0x0C, 0x2C, 0x02, 0, 0, 0x66, 0x44, 0x89, 0xAC, 0x0C, 0x34, 0x02, 0, 0, 0x66, 0x44,
            0x89, 0xBC, 0x0C, 0x36, 0x02, 0, 0, 0x89, 0x84, 0x0C, 0x30, 0x02, 0, 0, 0x44, 0x88, 0xA4, 0x0C, 0x38, 0x02, 0, 0, 0x4C, 0x89, 0x84, 0x0C, 0x40, 0x02, 0, 0,
        ],
    ),
    // How many places before the end begin to fade: add eax, eax; sub eax, ecx; mov ecx, 2; add eax, 3; cmp eax, 3; cmovge ecx, eax.
    (0x151_90A4, &[0x01, 0xC0, 0x29, 0xC8, 0xB9, 0x02, 0, 0, 0, 0x83, 0xC0, 0x03, 0x83, 0xF8, 0x03, 0x0F, 0x4D, 0xC8]),
    // Behind the end: cmp r14d, edi; jl.
    (0x151_9530, &[0x41, 0x39, 0xFE, 0x7C, 0x53]),
    // vmovss xmm0, dword ptr [rsi+40h].
    (0x328_14F0, &[0xC5, 0xFA, 0x10, 0x46, 0x40]),
];
/// What the code names: the place, and where the displacement stands that leads there.
const NAMED_AT: [(usize, usize); 7] = [
    (SORT, SORTS[0].0 + 2),
    (SORT, SORTS[1].0 + 2),
    (ORDERS[0], 0x151_8FE5),
    (ORDERS[1], 0x151_941A),
    (ALL, 0x151_88DA),
    (STAGED[1], 0x2E_E0AE),
    (STAGED[0], 0x2E_E0B4),
];

/// The title's own number for Low, and that for all else.
const FEW: u32 = 12;
const TITLES: u32 = 16;
/// Places of the number that are not for the lamps of the list: up to this many the title keeps for others (title+0x204900, and one more in a staged scene) ...
const KEPT_FREE: u32 = 3;
/// ... and with those that fade before the end it is this many together: the title makes the one less where the other is more.
const BEFORE_THE_END: u32 = 5;

/// What moves must have its shadow where a lamp's light comes so near to the camera (metres): somebody there is some 110 of 1440 points high.
const NEAR: f32 = 25.0;
/// And where the lamp reaches at least this part of its distance.
const LARGE: f32 = 0.5;
/// A far lamp is waited for so many frames in a row; one that has no map then gets none from the title either.
const PATIENCE: u32 = 30;
/// So long until the number falls by one (microseconds). The title fades a lamp within two seconds (+0x6ADD8E4).
const FALLS_US: u64 = 2_200_000;

/// Flags of a lamp in the list: it throws the shadows of what stands still, and of what moves; it moved itself; its kept map is good as it is.
const STANDING: u32 = 2;
const MOVING: u32 = 4;
const MOVED: u32 = 0x40;
const GOOD: u32 = 0x400;

/// A lamp of the title's list.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Listed {
    _counts: f32,
    far: f32,
    flags: u32,
    lamp: i16,
    /// Its kept map; below nought: it has none.
    map: i16,
    _fade: u8,
    _size: u8,
    name: u64,
}
const _: () = assert!(size_of::<Listed>() == 0x20 && std::mem::offset_of!(Listed, name) == 0x18 && std::mem::offset_of!(Listed, map) == 0xE);

/// From the camera to where the light of a lamp that reaches so far begins.
fn gap(far: f32, reach: f32) -> f32 {
    (far - reach).max(0.0)
}

/// Whether nobody may be without the shadow of what moves in this lamp's light. (What is no number counts as near.)
fn must(lamp: &Listed, reach: f32) -> bool {
    let waits = lamp.map >= 0 && lamp.flags & MOVED == 0 && far_enough(lamp, reach);
    lamp.flags & MOVING != 0 && !waits
}

fn far_enough(lamp: &Listed, reach: f32) -> bool {
    gap(lamp.far, reach) > NEAR && reach < LARGE * lamp.far
}

/// Whether the lamp waits for a map of what stands still: its first one, or a new one.
fn wants_a_map(lamp: &Listed) -> bool {
    lamp.flags & STANDING != 0 && lamp.flags & (MOVING | GOOD) == 0
}

/// The number it takes for the lamp at this place of the list, with so many places that are not for the list.
fn number_for(place: Option<usize>, others: u32) -> u32 {
    place.map_or(0, |n| n as u32 + 1 + others)
}

/// Since the last line.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Counts {
    frames: u64,
    /// Those with a number below the title's, and all numbers added up.
    fewer: u64,
    numbers: u64,
    /// Lamps in the lists, of them those with shadows of what moves, and of these those that must have them.
    lamps: u64,
    moving: u64,
    must: u64,
    /// Lamps that may fade by our number and would not by the title's, and how near the light of one came.
    fade: u64,
    nearest: f32,
}

const NONE: Counts = Counts { frames: 0, fewer: 0, numbers: 0, lamps: 0, moving: 0, must: 0, fade: 0, nearest: f32::INFINITY };

struct Budget {
    number: u32,
    since_us: u64,
    /// The first lamp that waits for a map, and for how many frames it has.
    waits: Option<(u64, u32)>,
    counts: Counts,
}

impl Budget {
    const fn new() -> Budget {
        Budget { number: TITLES, since_us: 0, waits: None, counts: NONE }
    }

    /// The list by how much each lamp counts: the number for the frame.
    fn begins(&mut self, now_us: u64, list: &[Listed], reach: impl Fn(i16) -> f32) -> u32 {
        let last = list.iter().rposition(|lamp| must(lamp, reach(lamp.lamp)));
        let takes = number_for(last, BEFORE_THE_END).clamp(FEW, TITLES);
        if takes >= self.number {
            (self.number, self.since_us) = (takes, now_us);
        } else if now_us.saturating_sub(self.since_us) >= FALLS_US {
            (self.number, self.since_us) = (self.number - 1, now_us);
        }
        let counts = &mut self.counts;
        counts.frames += 1;
        counts.lamps += list.len() as u64;
        for (n, lamp) in list.iter().enumerate().filter(|(_, lamp)| lamp.flags & MOVING != 0) {
            counts.moving += 1;
            let reaches = reach(lamp.lamp);
            if must(lamp, reaches) {
                counts.must += 1;
            } else if (self.number + 1..=TITLES).contains(&number_for(Some(n), BEFORE_THE_END)) {
                counts.fade += 1;
                counts.nearest = counts.nearest.min(gap(lamp.far, reaches));
            }
        }
        self.number
    }

    /// The list by who has to be drawn: the number the choice goes by, which may be more than what the frame began with.
    fn goes_on(&mut self, list: &[Listed], reach: impl Fn(i16) -> f32) -> u32 {
        // (Only here it is known which kept maps are good. A lamp near by without one is waited for as long as it takes, whoever stands before it: without a
        // map it shines through walls.)
        let last = list.iter().rposition(|lamp| must(lamp, reach(lamp.lamp)) || (wants_a_map(lamp) && !far_enough(lamp, reach(lamp.lamp))));
        let waits = list.iter().position(wants_a_map);
        self.waits = waits.map(|n| (list[n].name, self.waits.filter(|(name, _)| *name == list[n].name).map_or(1, |(_, frames)| frames.saturating_add(1))));
        let waits = waits.filter(|_| self.waits.is_some_and(|(_, frames)| frames <= PATIENCE));
        let number = self.number.max(number_for(last.max(waits), KEPT_FREE)).min(TITLES);
        self.counts.numbers += u64::from(number);
        self.counts.fewer += u64::from(number < TITLES);
        number
    }
}

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static BASE: AtomicUsize = AtomicUsize::new(0);
static BUDGET: Mutex<Budget> = Mutex::new(Budget::new());
/// The number for the choice that is being made.
static NUMBER: AtomicU32 = AtomicU32::new(u32::MAX);

fn of(titles: u32, works: bool, number: u32) -> u32 {
    if works { titles.min(number) } else { titles }
}

unsafe extern "system" fn lamps() -> u32 {
    // SAFETY: the title's function, which takes nothing.
    let titles = unsafe { std::mem::transmute::<usize, unsafe extern "system" fn() -> u32>(ORIGINAL.load(Acquire))() };
    of(titles, FEWER_LAMP_MAPS.works(), NUMBER.load(Relaxed))
}

/// In the place of `qsort` at the two calls: the same, and then a look at what came of it. (Also while the part is held off: the number falls over seconds,
/// and would never come down in turns.)
unsafe extern "system" fn sorts(list: *mut Listed, count: usize, size: usize, order: usize) {
    let base = BASE.load(Acquire);
    // SAFETY: the system's own function, where the title has it, with what the title gave.
    unsafe {
        let sort = ((base + SORT) as *const usize).read();
        std::mem::transmute::<usize, unsafe extern "C" fn(*mut Listed, usize, usize, usize)>(sort)(list, count, size, order);
    }
    let order = ORDERS.iter().position(|at| base + at == order);
    if list.is_null() || count > MOST_LAMPS || size != size_of::<Listed>() {
        return NUMBER.store(u32::MAX, Relaxed);
    }
    // SAFETY: the title's list, just sorted, on the thread that made it; nobody else knows it. The bytes of the lamps and the two flags are the title's data.
    let (list, staged) = unsafe { (std::slice::from_raw_parts(list, count), STAGED.iter().all(|at| ((base + at) as *const u8).read_volatile() & 1 != 0)) };
    let reach = |lamp: i16| match usize::try_from(lamp) {
        // SAFETY: a lamp of the title's, which has room for so many.
        Ok(n) if n < MOST_LAMPS => unsafe { ((base + ALL + n * LAMP + REACH) as *const f32).read_volatile() },
        _ => f32::NAN,
    };
    let mut budget = BUDGET.lock().unwrap_or_else(PoisonError::into_inner);
    let number = match order {
        Some(0) => budget.begins(beats::now_us(), list, reach),
        Some(1) => budget.goes_on(list, reach),
        _ => u32::MAX,
    };
    NUMBER.store(if staged { u32::MAX } else { number }, Relaxed);
}

/// For the log: what the lamps' number was since the last time, and who did without.
pub(crate) fn line() -> Option<String> {
    let counts = std::mem::replace(&mut BUDGET.lock().unwrap_or_else(PoisonError::into_inner).counts, NONE);
    told(&counts)
}

fn told(counts: &Counts) -> Option<String> {
    (counts.frames > 0).then(|| {
        let each = |n: u64| n as f64 / counts.frames as f64;
        let nearest = if counts.nearest.is_finite() { format!(", the nearest {:.0} m from the camera to its light", counts.nearest) } else { String::new() };
        format!(
            "the lamps' maps: in {} of {} frames fewer lamps than the title's {TITLES} might draw theirs anew, {:.1} on average; of {:.1} lamps in a frame's list {:.1} \
             throw shadows of what moves, and {:.1} of these must (near by, large, moving themselves or without a kept map); by the smaller number {:.2} a frame may fade{nearest}",
            counts.fewer,
            counts.frames,
            each(counts.numbers),
            each(counts.lamps),
            each(counts.moving),
            each(counts.must),
            each(counts.fade)
        )
    })
}

/// # Safety
/// See [`super::install`].
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: code of the program mapped at `base`, by contract.
    let code = |rva: usize, len: usize| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, len) };
    if let Some((rva, _)) = CODE.iter().find(|(rva, bytes)| code(*rva, bytes.len()) != *bytes) {
        return Err(format!("+{rva:#x} is not the code expected"));
    }
    if let Some((place, at)) = NAMED_AT.iter().find(|&&(place, at)| leads(at, code(at, 4).try_into().unwrap_or_default(), 0) != place) {
        return Err(format!("the code at +{at:#x} does not name +{place:#x}"));
    }
    BASE.store(base, Release);
    let cell = xiaohu_native_loader::near_data(base + SORTS[0].0, size_of::<usize>()).map_err(|e| e.to_string())?;
    // SAFETY: room of ours for it, page-aligned, that stays and that nobody else knows yet.
    unsafe { (cell as *mut usize).write(sorts as *const () as usize) };
    for (at, old) in &SORTS {
        let new = call_through(base + at, cell).ok_or("no memory in reach of the engine's code")?;
        // (With one of the two alone nothing is different: the number is asked for by `lamps`, which comes last.)
        // SAFETY: by contract; one call for another of the same length, of a function with the same arguments.
        unsafe { super::change(base, *at, old, &new, "how the lamps are sorted") }?;
    }
    // SAFETY: by contract; the bytes are compared, and ours has the function's signature.
    unsafe { super::before(base, &LAMPS, lamps as *const () as usize, &ORIGINAL, "how many lamps draw their shadows in a frame") }
}

/// `call qword ptr [cell]` at `at`.
fn call_through(at: usize, cell: usize) -> Option<[u8; 6]> {
    let to = i32::try_from(cell as i64 - (at + 6) as i64).ok()?.to_le_bytes();
    Some([0xFF, 0x15, to[0], to[1], to[2], to[3]])
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    if !FEWER_LAMP_MAPS.wanted() {
        return;
    }
    // SAFETY: by contract.
    match unsafe { place(base) } {
        Ok(()) => FEWER_LAMP_MAPS.is_there(&format!(
            "{FEW} to {TITLES} lamps draw their shadows anew in a frame, as many as it takes for all that are near by or without a kept map; the log's line \"the lamps' maps:\" counts them"
        )),
        Err(e) => FEWER_LAMP_MAPS.is_not(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every lamp of these reaches as far as its number says (metres).
    fn reach(lamp: i16) -> f32 {
        f32::from(lamp)
    }

    /// A street lamp that stands still, reaches 15 m and has a kept map.
    fn street(name: u64, far: f32) -> Listed {
        Listed { _counts: 15.0 / far, far, flags: STANDING | MOVING, lamp: 15, map: 3, _fade: 255, _size: 1, name }
    }

    /// Lamps in a row, each 10 m further off than the one before, as the title sorts them.
    fn row(first: f32, count: u64) -> Vec<Listed> {
        (0..count).map(|n| street(n, first + 10.0 * n as f32)).collect()
    }

    /// The number once it has come down, with this list in every frame.
    fn settled(list: &[Listed]) -> u32 {
        let mut budget = Budget::new();
        (1..1200).map(|n| budget.begins(n * 16_667, list, reach)).last().unwrap()
    }

    /// Whether the title would fade or drop the lamp at `place` with this number, whatever it keeps free.
    fn is_whole(place: usize, number: u32) -> bool {
        (0..=KEPT_FREE).all(|free| {
            let fades = [3 - free as i32, 5 - free as i32].map(|n| if n >= 3 { n } else { 2 }).into_iter().max().unwrap() as u32;
            place as u32 + 1 + free + fades <= number
        })
    }

    #[test]
    fn it_lies_between_the_titles_low_and_what_the_title_wants() {
        // The title's own sum, for its Low (1) and all else (0).
        let titles = |low: u32| ((low ^ 1) << 2) + u32::from(LOW.1[8]);
        assert_eq!((titles(1), titles(0)), (FEW, TITLES));
        assert_eq!([0, 5, 12, 16].map(|n| of(n, true, 13)), [0, 5, 12, 13]);
        assert_eq!([0, 5, 12, 16].map(|n| of(n, false, 12)), [0, 5, 12, 16]);
        assert_eq!(of(16, true, u32::MAX), 16);
        assert_eq!((settled(&[]), settled(&row(60.0, 40))), (FEW, FEW));
    }

    #[test]
    fn a_lamp_near_by_always_has_its_map_whole() {
        for near in 0..=11usize {
            // So many near ones first, and far ones behind them.
            let list: Vec<Listed> = (0..near as u64).map(|n| street(n, 20.0 + n as f32)).chain(row(70.0, 20)).collect();
            let number = settled(&list);
            assert!((0..near).all(|place| is_whole(place, number)), "{near}: {number}");
            assert_eq!(number, (near as u32 + BEFORE_THE_END).max(FEW), "{near}");
        }
        // Wherever it stands: a near one that counts for little, behind far ones.
        let mut list = row(70.0, 9);
        list.push(street(99, 30.0));
        assert_eq!(settled(&list), 15);
        // More than the title has room for: the title's own number, never more.
        assert_eq!(settled(&(0..30).map(|n| street(n, 20.0)).collect::<Vec<_>>()), TITLES);
    }

    #[test]
    fn only_a_far_lamp_that_stands_still_and_has_a_map_may_do_without() {
        let far = street(1, 60.0);
        assert!(!must(&far, 15.0));
        assert!(must(&street(1, 39.0), 15.0), "its light begins 24 m off");
        assert!(must(&far, 31.0), "a floodlight");
        assert!(must(&Listed { map: -1, ..far }, 15.0), "it has no map to fall back on");
        assert!(must(&Listed { flags: far.flags | MOVED, ..far }, 15.0), "headlights");
        assert!(must(&far, f32::NAN) && must(&Listed { far: f32::NAN, ..far }, 15.0), "what is no number is near");
        assert!(!must(&Listed { flags: STANDING, ..street(1, 5.0) }, 15.0), "nothing that moves has a shadow in it, by the title's word");
    }

    #[test]
    fn the_number_rises_at_once_and_falls_slower_than_a_lamp_fades() {
        let (near, far) = ((0..11).map(|n| street(n, 20.0)).collect::<Vec<_>>(), row(70.0, 20));
        let mut budget = Budget::new();
        let mut now = 0;
        let mut frame = |budget: &mut Budget, list: &[Listed]| {
            now += 16_667;
            (now, budget.begins(now, list, reach))
        };
        assert_eq!(frame(&mut budget, &near).1, TITLES);
        let mut falls = vec![0];
        let mut before = TITLES;
        for _ in 0..700 {
            let (at, number) = frame(&mut budget, &far);
            assert!(before - number <= 1);
            if number < before {
                falls.push(at);
            }
            before = number;
        }
        assert_eq!((before, falls.len()), (FEW, 5));
        assert!(falls.windows(2).all(|two| two[1] - two[0] >= 2_000_000), "{falls:?}");
        assert_eq!(frame(&mut budget, &near).1, TITLES, "and is back in one frame");
    }

    #[test]
    fn a_lamp_that_waits_for_its_map_holds_the_number_up_but_not_for_ever() {
        let mut budget = Budget { number: FEW, ..Budget::new() };
        let far = row(70.0, 13);
        assert_eq!(budget.goes_on(&far, reach), FEW);
        // Behind 12 that move: the 13th place, and what is kept free.
        let new = Listed { flags: STANDING, map: -1, ..street(500, 80.0) };
        let list: Vec<Listed> = far[..12].iter().copied().chain([new]).collect();
        let numbers: Vec<u32> = (0..PATIENCE + 5).map(|_| budget.goes_on(&list, reach)).collect();
        assert!(numbers[..PATIENCE as usize].iter().all(|number| *number == TITLES) && numbers[PATIENCE as usize..].iter().all(|number| *number == FEW), "{numbers:?}");
        // The next one is waited for anew, and one whose map is good waits for nothing.
        let next: Vec<Listed> = far[..12].iter().copied().chain([Listed { name: 501, ..new }]).collect();
        assert_eq!(budget.goes_on(&next, reach), TITLES);
        let good: Vec<Listed> = far[..12].iter().copied().chain([Listed { flags: STANDING | GOOD, map: 4, ..new }]).collect();
        assert_eq!(budget.goes_on(&good, reach), FEW);
    }

    #[test]
    fn a_near_lamp_gets_its_map_though_one_before_it_never_does() {
        let (far, waiting) = (row(70.0, 11), |name: u64, off: f32| Listed { flags: STANDING, map: -1, ..street(name, off) });
        // Behind 11 that move one far off that the title never gives a map, and behind that one near by: the 13th place, and what is kept free.
        let list = |near: Listed| far.iter().copied().chain([waiting(500, 80.0), near]).collect::<Vec<_>>();
        let last = |near: Listed| {
            let mut budget = Budget { number: FEW, ..Budget::new() };
            (0..10 * PATIENCE).map(|_| budget.goes_on(&list(near), reach)).last().unwrap()
        };
        assert_eq!(last(waiting(501, 20.0)), TITLES);
        // One whose map is good waits for nothing, and a far one behind the other does without for as long.
        assert_eq!(last(Listed { flags: STANDING | GOOD, map: 4, ..waiting(501, 20.0) }), FEW);
        assert_eq!(last(waiting(501, 90.0)), FEW);
    }

    #[test]
    fn the_second_order_cannot_push_a_near_lamp_behind_the_end() {
        let mut budget = Budget { number: FEW, ..Budget::new() };
        // Far ones with larger maps come first there.
        let list: Vec<Listed> = row(70.0, 11).into_iter().chain([street(77, 20.0)]).collect();
        let number = budget.goes_on(&list, reach);
        assert!(11 + KEPT_FREE < number, "{number}");
    }

    #[test]
    fn the_line_counts_who_may_fade_and_how_near() {
        let mut budget = Budget { number: FEW, ..Budget::new() };
        assert!(told(&budget.counts).is_none());
        let list = row(60.0, 14);
        budget.begins(1, &list, reach);
        budget.goes_on(&list, reach);
        // Places 8 to 11 of them: whole with the title's 16, not with 12. The nearest is 60 + 7 * 10 m off and reaches 15.
        assert_eq!((budget.counts.fade, budget.counts.nearest, budget.counts.fewer, budget.counts.numbers), (4, 115.0, 1, 12));
        let line = told(&budget.counts).unwrap();
        assert!(line.starts_with("the lamps' maps: in 1 of 1 frames") && line.contains("the nearest 115 m"), "{line}");
    }

    #[test]
    fn the_calls_lead_to_the_systems_sort_and_ours_to_the_cell() {
        for (at, code) in SORTS {
            assert_eq!(leads(at + 2, code[2..].try_into().unwrap(), 0), SORT);
            let new = call_through(at + 0x1_4000_0000, 0x1_3FF0_0000).unwrap();
            assert_eq!((new[..2].to_vec(), leads(at + 0x1_4000_0000 + 2, new[2..].try_into().unwrap(), 0)), (vec![0xFF, 0x15], 0x1_3FF0_0000));
        }
        assert!(call_through(0x1000, 1 << 33).is_none());
        assert_eq!(LAMPS.rva + LAMPS.entry.len(), CODE[0].0);
    }
}
