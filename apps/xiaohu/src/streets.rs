//! `XIAOHU_STREET_PEOPLE` and `XIAOHU_STREET_TRAFFIC` (aliases `VICTORY_...`), off by default, title build
//! 1.0.2.1 only: fewer people and cars in the streets, as a share of the title's own number, for processors
//! with few cores. `60` is 60 %, `1` or `on` the same, from `25` up; `100` and an off word leave the title alone.
//!
//! **What the title does.** How full the streets are is a product of factors: the hour, the place, what a
//! script asks for in this frame. Two of the factors for people are set to 1 at the start of every frame
//! (`+0x62F310`) and two of those for cars once as the world is made; nothing else in the title ever writes
//! these four, it only multiplies by them: places its makers left for such a setting.
//!
//! **What this does.** Behind that function, once a frame, the player's share goes into them. All that the
//! title and its scripts work out stays as it is and is multiplied by it: where a script wants nobody, there is
//! nobody. The room for people at once ([`ROOM`]) is a value scripts can set; it is held at the share or at
//! theirs, whichever is lower, and theirs is given back. A place with people (a stall, a bench, a till) has a
//! number of its own, times the factor, rounded (`+0x3B70BB6`): under a half, a place for one would be empty, and
//! whoever is needed there missing. So for places the share is never under a half.
//!
//! **While a mission is on** the title has its own number of both, unless `XIAOHU_STREETS_IN_MISSIONS=1`.
//! Nobody who is there is sent away, the title only brings fewer in: the streets empty and fill over a minute
//! or so. Not touched: whom and what a script makes itself, police that is called, the player's own cars.
//!
//! `XIAOHU_STREETS_SWAP=<seconds>` is for measuring, also [`crate::body_detail`]: the share and the title's own
//! number by turns, with the frame time and the people and cars of both in the log.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

pub(crate) const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// A place in the title and the code that stands there.
pub(crate) struct Site {
    pub at: usize,
    pub code: &'static [u8],
}

impl Site {
    /// # Safety
    /// The retail image is mapped at `base`.
    pub(crate) unsafe fn stands(&self, base: usize) -> bool {
        // SAFETY: inside the image's code, by the caller's promise.
        unsafe { std::slice::from_raw_parts((base + self.at) as *const u8, self.code.len()) == self.code }
    }
}

/// `fn()`: the eight factors of a frame for people are 1 again. All of it.
const RESET: Site = Site {
    at: 0x62_F310,
    code: &[
        0xC4, 0xE2, 0x7D, 0x18, 0x05, 0xBF, 0x7B, 0x99, 0x05, // vbroadcastss ymm0, [1.0]
        0xC5, 0xFC, 0x11, 0x05, 0x5F, 0x65, 0x7A, 0x06, // vmovups [0x6DD5880], ymm0
        0xC5, 0xF8, 0x77, 0xC3, // vzeroupper; ret
    ],
};
/// The first instruction of it is what the detour moves.
const RESET_ENTRY: usize = 9;

/// Factors (`f32`) for people who walk about, and for those at a bench, a stall, a corner.
const WALKERS: usize = 0x6DD_5894;
const AT_PLACES: usize = 0x6DD_5884;
/// The share of the room for people that may be taken at once. A script can set it (`+0x3B6E490`).
const ROOM: usize = 0x6D3_1B58;
/// Factors for cars on the road and for parked ones.
const CARS: usize = 0xA4A_7D40;
const PARKED: usize = 0xA4A_7D3C;

/// Where the title multiplies by each: for people who walk about; `fn() -> f32` for those at places; the share of
/// the room, and where a script sets it; `fn() -> f32` for cars on the road and for parked ones. The code names
/// the places above.
const WALKERS_READ: Site = Site { at: 0x4EA_8435, code: &[0xC5, 0xFA, 0x59, 0x35, 0x57, 0xD4, 0xF2, 0x01] };
const AT_PLACES_READ: Site = Site {
    at: 0xE_9F40,
    code: &[0xC5, 0xFA, 0x10, 0x05, 0x3C, 0xB9, 0xCE, 0x06, 0xC5, 0xFA, 0x59, 0x05, 0x28, 0xB9, 0xCE, 0x06, 0xC3],
};
const ROOM_READ: Site = Site { at: 0x4_05C3, code: &[0xC5, 0xFA, 0x10, 0x05, 0x8D, 0x15, 0xCF, 0x06] };
const ROOM_SET: Site = Site { at: 0x3B6_E4A8, code: &[0xC5, 0xFA, 0x11, 0x05, 0xA8, 0x36, 0x1C, 0x03, 0xC3] };
#[rustfmt::skip]
const CARS_READ: Site = Site {
    at: 0x513_F300,
    code: &[
        0xC5, 0xFA, 0x10, 0x05, 0x0C, 0x8A, 0x36, 0x05, 0xC5, 0xFA, 0x59, 0x05, 0x1C, 0x8A, 0x36, 0x05,
        0xC5, 0xFA, 0x59, 0x05, 0x10, 0x8A, 0x36, 0x05, 0xC5, 0xFA, 0x59, 0x05, 0xEC, 0x89, 0x36, 0x05,
        0xC5, 0xFA, 0x59, 0x05, 0xC8, 0x89, 0x36, 0x05, 0xC5, 0xFA, 0x59, 0x05, 0xCC, 0x89, 0x36, 0x05,
        0xC5, 0xFA, 0x59, 0x05, 0xD0, 0x89, 0x36, 0x05, 0xC5, 0xFA, 0x59, 0x05, 0xF8, 0x89, 0x36, 0x05,
        0xC5, 0xFA, 0x59, 0x05, 0xF8, 0x89, 0x36, 0x05, 0xC5, 0xFA, 0x5D, 0x05, 0xCC, 0x89, 0x36, 0x05, 0xC3,
    ],
};
#[rustfmt::skip]
const PARKED_READ: Site = Site {
    at: 0x4F5_66A0,
    code: &[
        0xC5, 0xFA, 0x10, 0x05, 0x78, 0x16, 0x55, 0x05, 0xC5, 0xFA, 0x59, 0x05, 0x80, 0x16, 0x55, 0x05,
        0xC5, 0xFA, 0x59, 0x05, 0x58, 0x16, 0x55, 0x05, 0xC5, 0xFA, 0x5D, 0x05, 0x64, 0x16, 0x55, 0x05,
        0xC5, 0xFA, 0x59, 0x05, 0x74, 0x16, 0x55, 0x05, 0xC3,
    ],
};
const SITES: [&Site; 7] =
    [&RESET, &WALKERS_READ, &AT_PLACES_READ, &ROOM_READ, &ROOM_SET, &CARS_READ, &PARKED_READ];

/// Byte: the title's scripts say that a mission is on (`mod_api::scene::natives::MISSION_FLAG_RVA`).
const MISSION: usize = 0x98F_84A8;
/// The pools of people and of cars; how many are taken stands at `+0x10`, how many places at `+0xC`.
const PEOPLE_POOL: usize = 0xABB_6918;
const CARS_POOL: usize = 0xABB_E8C8;

/// An on word.
const USUAL: f32 = 0.6;
/// Fewer than this is an empty city, and jobs that need somebody there find nobody.
const LEAST: f32 = 0.25;
/// The least for people at places: a place for one keeps its one.
const PLACES_LEAST: f32 = 0.5;
/// The room is held a hair under the share, so that no number a script writes is taken for ours.
const OURS: f32 = 0.999_99;
/// How often the log says how many there are.
const TOLD_FIRST_US: u64 = 90_000_000;
const TOLD_EVERY_US: u64 = 900_000_000;

/// A share out of a setting, `least..1`; none is the title's own.
pub(crate) fn share(value: &str, least: f32) -> Option<f32> {
    let value = xiaohu_core::switch::unquoted(value.trim()).trim();
    match xiaohu_core::switch::on_off(value) {
        Some(on) => on.then_some(USUAL),
        None => {
            let percent: f32 = value.trim_end_matches('%').trim_end().parse().ok()?;
            let share = percent / 100.0;
            (share > 0.0 && share < 1.0).then(|| share.max(least))
        }
    }
}

fn set(name: &str) -> Option<String> {
    let alias = name.replacen("XIAOHU_", "VICTORY_", 1);
    [name, &alias].iter().filter_map(|n| std::env::var(n).ok()).find(|v| !v.trim().is_empty())
}

/// The share `name` asks for.
pub(crate) fn asked(name: &str, least: f32) -> Option<f32> {
    set(name).and_then(|value| share(&value, least))
}

fn on(name: &str) -> bool {
    set(name).is_some_and(|v| xiaohu_core::switch::on_off(xiaohu_core::switch::unquoted(v.trim())) == Some(true))
}

/// A value of the title's that its scripts may write at any time, held at ours or lower.
#[derive(Debug, PartialEq)]
struct Held {
    ours: Option<f32>,
    theirs: f32,
}

impl Held {
    const fn new() -> Held {
        Held { ours: None, theirs: 1.0 }
    }

    /// `now` stands there and `most` is ours, if any: what is to stand there.
    fn frame(&mut self, now: f32, most: Option<f32>) -> f32 {
        if self.ours != Some(now) {
            self.theirs = now;
        }
        // (Theirs also where it is not a number.)
        let ours = most.filter(|most| self.theirs > *most);
        self.ours = ours;
        ours.unwrap_or(self.theirs)
    }
}

/// What was seen in the turns of one side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Side {
    frames: u64,
    sum_us: u64,
    longest_us: u64,
    people: u64,
    cars: u64,
}

/// For measuring: our share for so long, then the title's own number for as long, and again.
#[derive(Debug)]
pub(crate) struct Turns {
    /// 0: always ours, nothing measured.
    every_us: u64,
    last_us: u64,
    turn: u64,
    /// The title's own, and ours.
    sides: [Side; 2],
}

impl Turns {
    /// Behind a change the streets need a while: only the second half of a turn counts.
    pub(crate) const fn new(every_us: u64) -> Turns {
        Turns { every_us, last_us: 0, turn: 0, sides: [Side { frames: 0, sum_us: 0, longest_us: 0, people: 0, cars: 0 }; 2] }
    }

    /// A frame at `now_us`: whether it is ours, whether that changed, and a line after each pair of turns.
    pub(crate) fn frame(&mut self, now_us: u64, counts: impl FnOnce() -> (u32, u32)) -> (bool, bool, Option<String>) {
        let step = now_us.saturating_sub(std::mem::replace(&mut self.last_us, now_us));
        if self.every_us == 0 {
            return (true, false, None);
        }
        let turn = now_us / self.every_us;
        let ours = turn.is_multiple_of(2);
        let changed = turn != self.turn;
        self.turn = turn;
        // (More than a second is a pause or a loading screen, no frame.)
        if !changed && now_us % self.every_us >= self.every_us / 2 && step < 1_000_000 {
            let (people, cars) = counts();
            let side = &mut self.sides[usize::from(ours)];
            side.frames += 1;
            side.sum_us += step;
            side.longest_us = side.longest_us.max(step);
            side.people += u64::from(people);
            side.cars += u64::from(cars);
        }
        (ours, changed, (changed && ours).then(|| self.line()))
    }

    fn line(&self) -> String {
        let one = |s: &Side| {
            let n = s.frames.max(1) as f64;
            format!(
                "{:.2} ms a frame, longest {:.1} ms, {:.0} people, {:.0} cars ({} frames)",
                s.sum_us as f64 / n / 1000.0,
                s.longest_us as f64 / 1000.0,
                s.people as f64 / n,
                s.cars as f64 / n,
                s.frames
            )
        };
        format!("ours {}; the title's own {}", one(&self.sides[1]), one(&self.sides[0]))
    }
}

/// `XIAOHU_STREETS_SWAP`, in microseconds; 0 where it is not asked for.
pub(crate) fn swap_us() -> u64 {
    let seconds = set("XIAOHU_STREETS_SWAP").and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0);
    if seconds == 0 { 0 } else { seconds.clamp(20, 600) * 1_000_000 }
}

/// One clock for all that takes turns, so that they do it together.
pub(crate) fn now_us() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_micros() as u64
}

/// # Safety
/// The retail image is mapped at `base`, and the title runs.
pub(crate) unsafe fn counts(base: usize) -> (u32, u32) {
    let taken = |pool: usize| {
        // SAFETY: a pointer of the title's data; it makes its pools once and keeps them.
        let pool = unsafe { ((base + pool) as *const usize).read_volatile() };
        if pool < 0x1_0000 || pool & 7 != 0 {
            return 0;
        }
        // SAFETY: the head of the pool, as above.
        let (places, taken) =
            unsafe { (((pool + 0xC) as *const u32).read_volatile(), ((pool + 0x10) as *const u32).read_volatile()) };
        if places <= 0x4000 && taken <= places { taken } else { 0 }
    };
    (taken(PEOPLE_POOL), taken(CARS_POOL))
}

#[derive(Debug)]
struct Streets {
    people: Option<f32>,
    traffic: Option<f32>,
    in_missions: bool,
    turns: Turns,
    room: Held,
    cars: Held,
    parked: Held,
    told_us: u64,
}

impl Streets {
    const fn new() -> Streets {
        Streets {
            people: None,
            traffic: None,
            in_missions: false,
            turns: Turns::new(0),
            room: Held::new(),
            cars: Held::new(),
            parked: Held::new(),
            told_us: 0,
        }
    }

    /// Once a frame, behind the title's own function.
    ///
    /// # Safety
    /// The retail image is mapped at `base`, its data can be written, and the title's thread that has just run
    /// [`RESET`] calls.
    unsafe fn frame(&mut self, base: usize, now_us: u64) -> Option<String> {
        // SAFETY (all three): floats and a byte of the title's data, by the caller's promise.
        let at = |place: usize| unsafe { &*((base + place) as *const AtomicU32) };
        let counted = || unsafe { counts(base) };
        let mission = unsafe { ((base + MISSION) as *const u8).read_volatile() } != 0;
        let (turn, _, line) = self.turns.frame(now_us, counted);
        let ours = turn && (self.in_missions || !mission);

        let people = self.people.filter(|_| ours);
        if let Some(share) = people {
            // The title's function has just set both to 1.
            at(WALKERS).store(share.to_bits(), Ordering::Relaxed);
            at(AT_PLACES).store(share.max(PLACES_LEAST).to_bits(), Ordering::Relaxed);
        }
        let traffic = self.traffic.filter(|_| ours);
        for (held, place, most) in [
            (&mut self.room, ROOM, people.map(|share| share * OURS)),
            (&mut self.cars, CARS, traffic),
            (&mut self.parked, PARKED, traffic),
        ] {
            let now = f32::from_bits(at(place).load(Ordering::Relaxed));
            let want = held.frame(now, most);
            if want.to_bits() != now.to_bits() {
                at(place).store(want.to_bits(), Ordering::Relaxed);
            }
        }

        if let Some(line) = line {
            return Some(format!("streets by turns: {line}"));
        }
        if self.turns.every_us == 0 && now_us >= self.told_us {
            let first = self.told_us == 0;
            self.told_us = now_us + if first { TOLD_FIRST_US } else { TOLD_EVERY_US };
            if !first {
                let (people, cars) = counted();
                return Some(format!("streets: {people} people and {cars} cars there now (mission: {mission})"));
            }
        }
        None
    }
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static STREETS: Mutex<Streets> = Mutex::new(Streets::new());

/// In place of the title's function: that, then ours.
extern "system" fn reset() {
    // SAFETY: the function as it was; it takes nothing and answers nothing.
    let original: extern "system" fn() = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    original();
    // SAFETY: put in place for the image mapped there; this is the title's thread behind that function.
    let line = unsafe {
        STREETS.lock().unwrap_or_else(|e| e.into_inner()).frame(BASE.load(Ordering::Acquire), now_us())
    };
    if let Some(line) = line {
        tracing::info!("{line}");
    }
}

/// Puts it in place when asked for and the image (BLAKE3 `blake3_hex` at `base`) is the retail build.
///
/// # Safety
/// `base` is the mapped title image, never unmapped; no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    let (people, traffic) = (asked("XIAOHU_STREET_PEOPLE", LEAST), asked("XIAOHU_STREET_TRAFFIC", LEAST));
    if people.is_none() && traffic.is_none() {
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        tracing::info!("streets: not for this build (1.0.2.1 only), nothing changed");
        return;
    }
    // SAFETY: the retail image, by its hash.
    if let Some(other) = SITES.iter().find(|site| !unsafe { site.stands(base) }) {
        tracing::warn!("streets: title+{:#x} is not the code expected, nothing changed", other.at);
        return;
    }
    let in_missions = on("XIAOHU_STREETS_IN_MISSIONS");
    let turns = Turns::new(swap_us());
    let every_s = turns.every_us / 1_000_000;
    *STREETS.lock().unwrap_or_else(|e| e.into_inner()) =
        Streets { people, traffic, in_missions, turns, ..Streets::new() };
    BASE.store(base, Ordering::Release);
    // SAFETY: the start of a function whose bytes are compared, one whole instruction of it that no branch goes
    // to, with its displacement at 5; `reset` has its signature.
    let placed = unsafe {
        xiaohu_loader::detour(base + RESET.at, &RESET.code[..RESET_ENTRY], &[5], reset as *const () as usize, &ORIGINAL)
    };
    let percent = |share: Option<f32>| (share.unwrap_or(1.0) * 100.0).round();
    match placed {
        Ok(()) => tracing::info!(
            in_missions,
            swap_s = every_s,
            "streets: {} % of the title's people and {} % of its cars",
            percent(people),
            percent(traffic)
        ),
        Err(e) => tracing::warn!("streets: left as the title has them: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_is_a_percentage_or_a_switch_word() {
        for (value, want) in [
            ("", None),
            ("0", None),
            ("off", None),
            ("100", None),
            ("150", None),
            ("-20", None),
            ("many", None),
            ("NaN", None),
            ("1", Some(0.6)),
            (" on ", Some(0.6)),
            ("60", Some(0.6)),
            ("75 %", Some(0.75)),
            ("\"50\"", Some(0.5)),
            ("5", Some(0.25)),
        ] {
            assert_eq!(share(value, LEAST), want, "{value:?}");
        }
    }

    #[test]
    fn the_code_compared_names_the_places() {
        let named = |site: &Site, field: usize| {
            let rel = i32::from_le_bytes(site.code[field..field + 4].try_into().unwrap());
            (site.at + field + 4).wrapping_add_signed(rel as isize)
        };
        for (site, field, place) in [
            (&WALKERS_READ, 4, WALKERS),
            (&AT_PLACES_READ, 4, AT_PLACES),
            (&ROOM_READ, 4, ROOM),
            (&ROOM_SET, 4, ROOM),
            (&CARS_READ, 68, CARS),
            (&PARKED_READ, 36, PARKED),
        ] {
            assert_eq!(named(site, field), place, "title+{:#x}", site.at);
        }
        // The eight floats that are set to 1, and both of ours are among them.
        let eight = named(&RESET, RESET_ENTRY + 4);
        assert_eq!(eight, 0x6DD_5880);
        assert!([WALKERS, AT_PLACES].iter().all(|p| (eight..eight + 32).contains(p)));
    }

    #[test]
    fn a_held_value_gives_way_to_a_lower_one_and_comes_back() {
        let mut held = Held::new();
        let ours = 0.6 * OURS;
        assert_eq!(held.frame(1.0, Some(ours)), ours);
        assert_eq!(held.frame(ours, Some(ours)), ours);
        // A script wants fewer, then all again; then a mission or a turn of the title's own.
        assert_eq!(held.frame(0.2, Some(ours)), 0.2);
        assert_eq!(held.frame(0.2, Some(ours)), 0.2);
        assert_eq!(held.frame(1.0, Some(ours)), ours);
        assert_eq!(held.frame(ours, None), 1.0);
        assert_eq!(held.frame(1.0, None), 1.0);
        // The very number of the share, written by a script, is the script's.
        assert_eq!(held.frame(1.0, Some(ours)), ours);
        assert_eq!(held.frame(0.6, Some(ours)), ours);
        assert_eq!(held.frame(ours, None), 0.6);
        assert!(held.frame(f32::NAN, Some(ours)).is_nan());
    }

    #[test]
    fn turns_measure_the_second_half_of_each() {
        let mut turns = Turns::new(20_000_000);
        let mut line = None;
        let mut sides = 0;
        for ms in (0..80_500).step_by(10) {
            let ours_now = (ms / 20_000) % 2 == 0;
            let counted = if ours_now { (100, 50) } else { (200, 90) };
            let (ours, changed, said) = turns.frame(ms * 1000, || counted);
            assert_eq!(ours, ours_now, "{ms}");
            assert_eq!(changed, ms != 0 && ms % 20_000 == 0, "{ms}");
            sides += u32::from(changed);
            line = said.or(line);
        }
        assert_eq!(sides, 4);
        let line = line.unwrap();
        assert!(line.contains("ours 10.00 ms a frame, longest 10.0 ms, 100 people, 50 cars (2000 frames)"), "{line}");
        assert!(line.contains("own 10.00 ms a frame, longest 10.0 ms, 200 people, 90 cars (2000 frames)"), "{line}");
        // Without turns it is always ours and nothing is counted.
        let mut always = Turns::new(0);
        assert_eq!(always.frame(5, || panic!("counted")), (true, false, None));
    }

    /// The title's own functions, run by the processor at the title's own distances from their data.
    #[test]
    fn the_titles_own_functions_answer_with_the_share() {
        if !std::arch::is_x86_feature_detected!("avx2") {
            return;
        }
        // (1.0 where the title's function reads it, the factors, and the byte of a mission.)
        let stage = Stage::new(&SITES, &[ONE, 0x6DD_5870, ROOM, 0xA4A_7CF0, MISSION]);
        let base = stage.base;
        let float = |place: usize| unsafe { &*((base + place) as *const AtomicU32) };
        let get = |place: usize| f32::from_bits(float(place).load(Ordering::Relaxed));
        let put = |place: usize, v: f32| float(place).store(v.to_bits(), Ordering::Relaxed);
        // What stands there once the world is made: ones (`+0x5B4CB20` for cars).
        for place in (0x6DD_5870..0x6DD_5880).chain(0xA4A_7CF0..0xA4A_7D44).step_by(4) {
            put(place, 1.0);
        }
        put(ONE, 1.0);
        put(ROOM, 1.0);
        // SAFETY: leaves of the title without arguments, whole in the stage.
        let title_reset: extern "system" fn() = unsafe { std::mem::transmute(base + RESET.at) };
        let answer = |site: &Site| {
            let title: extern "system" fn() -> f32 = unsafe { std::mem::transmute(base + site.at) };
            title()
        };
        let all = || (answer(&AT_PLACES_READ), answer(&CARS_READ), answer(&PARKED_READ), get(WALKERS));
        let mission = |on: u8| unsafe { ((base + MISSION) as *mut u8).write_volatile(on) };
        let mut streets = Streets { people: Some(0.6), traffic: Some(0.5), ..Streets::new() };
        let mut frame = |us: u64| {
            title_reset();
            assert_eq!((get(WALKERS), get(AT_PLACES)), (1.0, 1.0));
            unsafe { streets.frame(base, us) };
        };
        frame(0);
        assert_eq!((all(), get(ROOM)), ((0.6, 0.5, 0.5, 0.6), 0.6 * OURS));
        // With the least of all shares a place for one still has one, by the title's rounding.
        streets.people = Some(LEAST);
        title_reset();
        unsafe { streets.frame(base, 0) };
        assert_eq!((all().0, all().3), (0.5, 0.25));
        let there = |places: f32| (places * all().0 + 0.5) as i32;
        assert_eq!([1.0, 2.0, 3.0, 8.0].map(there), [1, 1, 2, 4]);
        streets.people = Some(0.6);
        let mut frame = |us: u64| {
            title_reset();
            unsafe { streets.frame(base, us) };
        };
        // Many frames do not make it less and less.
        (1..500).for_each(|i| frame(i * 16_000));
        assert_eq!((all(), get(ROOM)), ((0.6, 0.5, 0.5, 0.6), 0.6 * OURS));
        // A script wants no cars in this frame (its native writes here), and few people at once.
        put(0xA4A_7D14, 0.0);
        put(ROOM, 0.1);
        frame(9_000_000);
        assert_eq!((all(), get(ROOM)), ((0.6, 0.0, 0.5, 0.6), 0.1));
        put(0xA4A_7D14, 1.0);
        put(ROOM, 1.0);
        // A mission has the title's own; behind it, it is ours again.
        mission(1);
        frame(9_100_000);
        assert_eq!((all(), get(ROOM)), ((1.0, 1.0, 1.0, 1.0), 1.0));
        mission(0);
        frame(9_200_000);
        assert_eq!((all(), get(ROOM)), ((0.6, 0.5, 0.5, 0.6), 0.6 * OURS));
        // The world is made once more.
        put(CARS, 1.0);
        put(PARKED, 1.0);
        frame(9_300_000);
        assert_eq!(all(), (0.6, 0.5, 0.5, 0.6));
    }

    /// Placed as in the game: the detour on the title's bytes, called by their address.
    #[test]
    fn the_detour_runs_the_titles_function_first() {
        if !std::arch::is_x86_feature_detected!("avx2") {
            return;
        }
        static BEHIND: AtomicUsize = AtomicUsize::new(0);
        static SEEN: AtomicU32 = AtomicU32::new(0);
        static AT: AtomicUsize = AtomicUsize::new(0);
        extern "system" fn ours() {
            let title: extern "system" fn() = unsafe { std::mem::transmute(BEHIND.load(Ordering::Acquire)) };
            title();
            SEEN.store(unsafe { (AT.load(Ordering::Acquire) as *const u32).read_volatile() }, Ordering::Release);
        }
        let stage = Stage::new(&SITES, &[ONE, 0x6DD_5870]);
        AT.store(stage.base + WALKERS, Ordering::Release);
        // SAFETY: the stage holds the function whole, and its data.
        unsafe {
            ((stage.base + ONE) as *mut f32).write_volatile(1.0);
            let hook = ours as *const () as usize;
            xiaohu_loader::detour(stage.base + RESET.at, &RESET.code[..RESET_ENTRY], &[5], hook, &BEHIND).unwrap();
            let title: extern "system" fn() = std::mem::transmute(stage.base + RESET.at);
            title();
        }
        assert_eq!(f32::from_bits(SEEN.load(Ordering::Acquire)), 1.0);
    }

    /// A one of the title's constants, which its function reads.
    const ONE: usize = 0x5FC_6ED8;
}

/// Pieces of the title at the title's own distances from one another, with nothing in between.
#[cfg(test)]
pub(crate) struct Stage {
    pub base: usize,
}

#[cfg(test)]
impl Stage {
    const SIZE: usize = 0xAC0_0000;

    pub(crate) fn new(sites: &[&Site], data: &[usize]) -> Stage {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
        // SAFETY: a range of our own; only pages of it are given memory, and only they are written.
        unsafe {
            let base = VirtualAlloc(std::ptr::null(), Self::SIZE, MEM_RESERVE, PAGE_EXECUTE_READWRITE) as usize;
            assert_ne!(base, 0);
            let give = |at: usize, len: usize| {
                let page = (base + at) & !0xFFF;
                let len = base + at + len - page;
                assert!(!VirtualAlloc(page as *const _, len, MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
            };
            data.iter().for_each(|&at| give(at, 0x140));
            for site in sites {
                give(site.at, site.code.len() + 0x10);
                std::ptr::copy_nonoverlapping(site.code.as_ptr(), (base + site.at) as *mut u8, site.code.len());
            }
            Stage { base }
        }
    }
}

#[cfg(test)]
impl Drop for Stage {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Memory::{MEM_RELEASE, VirtualFree};
        // SAFETY: the range made above.
        unsafe { VirtualFree(self.base as *mut _, 0, MEM_RELEASE) };
    }
}
