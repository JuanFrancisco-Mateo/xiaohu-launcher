mod crowd;
mod distant;
mod drivers;
mod effects;
mod parked;
mod parts;
mod passes;
mod pool;
mod seen;
mod textures;
mod whole;

// (As far as `fast_sim` hands it on, to `far_beat`: a name cannot be handed on further than it is seen here.)
pub(in crate::engine) use whole::close;

use crate::engine::fast_sim::{Call, Plan, Rates, same};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

const HERTZ: [f32; 2] = [30.0, 15.0];
const LEVEL_HERTZ: [f32; 3] = [20.0, 12.0, 7.5];
const REACH: [f32; 4] = [0.0, 16.0, 40.0, 100.0];
const UNSEEN: f32 = 40.0;
const NEAR: f32 = 14.0;

const FIGHT_SEEN: f32 = 100.0;
const FIGHT_UNSEEN: f32 = 50.0;
const SEEN: u8 = 0xfb;
const PED: u8 = 3;
const SECTOR: f32 = 32.0;
const TURN: usize = 0xa94_378c;
const VIEWED: usize = 0xab7_5fb0;
const CAMERA: u32 = 1;
/// The camera that has the picture, and in it the angle of its lens (f32, degrees).
const THE_CAMERA: usize = 0xa02_cf00;
const LENS: usize = 0x90;
/// All four views a thing can be marked in.
const ANY_VIEW: u32 = 0xf;
const WIDE: f32 = 50.0;

#[repr(C)]
struct Manager {
    _head: [u8; 0x2c],
    nominal_step: f32,
    _scales: [u8; 0x38],
    slowest: f32,
    _waits: [u8; 0x28],
    rates: [f32; 4],
    _budget: [u8; 0x48],
    growth: f32,
    _shrink: [u8; 0x10],
    distances: [f32; 4],
}

#[repr(C)]
struct List {
    capacity: u32,
    count: u32,
    items: *mut Item,
}

#[repr(C)]
struct Item {
    entity: *const u8,
    cost: f32,
    _reserved: u32,
    score: f32,
    due: u8,
    seen: u8,
    _tail: [u8; 2],
}

const _: () = {
    assert!(std::mem::offset_of!(Manager, nominal_step) == 0x2c);
    assert!(std::mem::offset_of!(Manager, slowest) == 0x68);
    assert!(std::mem::offset_of!(Manager, rates) == 0x94);
    assert!(std::mem::offset_of!(Manager, growth) == 0xec);
    assert!(std::mem::offset_of!(Manager, distances) == 0x100);
    assert!(std::mem::offset_of!(List, items) == 8);
    assert!(std::mem::offset_of!(Item, score) == 0x10);
    assert!(std::mem::offset_of!(Item, seen) == 0x15);
    assert!(size_of::<Item>() == 0x18);
};

type Levels = unsafe extern "win64" fn(*mut Manager, *const List);
type PedData = unsafe extern "win64" fn(u32) -> *const u8;

struct Title {
    base: usize,
    levels: Levels,
    ped_data: PedData,
}

impl Title {
    fn camera(&self) -> *const u8 {
        (self.base + THE_CAMERA) as *const u8
    }

    unsafe fn view(&self) -> f32 {
        unsafe { read(self.camera(), LENS) }
    }
}

static TITLE: OnceLock<Title> = OnceLock::new();
static STEP: AtomicU32 = AtomicU32::new(0);
static PERIODS: [AtomicU8; 2] = [const { AtomicU8::new(1) }; 2];
static LEVEL_PERIODS: [AtomicU8; 3] = [const { AtomicU8::new(1) }; 3];

unsafe fn read<T: Copy>(at: *const u8, offset: usize) -> T {
    unsafe { at.add(offset).cast::<T>().read_unaligned() }
}

fn advance(step: f32) -> f32 {
    let step = step.clamp(0.002, 0.1);
    let held = f32::from_bits(STEP.load(Ordering::Relaxed));
    let smooth = if held > 0.0 {
        held + (step - held) * 0.05
    } else {
        step
    };
    STEP.store(smooth.to_bits(), Ordering::Relaxed);
    smooth
}

fn step() -> f32 {
    f32::from_bits(STEP.load(Ordering::Relaxed))
}

fn zoom(view: f32) -> f32 {
    (WIDE / view).max(1.0)
}

unsafe fn scaled(title: &Title, step: f32) -> f32 {
    let at = |rva: usize| unsafe { ((title.base + rva) as *const f32).read() };
    let (game, real) = (at(0xabb_ef4c), at(0xa94_3774));
    if real > 0.0 {
        step * (game / real).clamp(0.02, 1.0)
    } else {
        step
    }
}

fn periods(step: f32) -> [u8; 2] {
    steady(&PERIODS, HERTZ, step)
}

/// [`Rates::Gentle`].
static GENTLE: AtomicBool = AtomicBool::new(false);

fn gentle() -> bool {
    GENTLE.load(Ordering::Relaxed)
}

/// The periods of what no view shows, near and far: never every frame. ([`HERTZ`] goes by the second, so at 30 frames, all that a full processor makes, it
/// leaves nothing out near by, where at 60 it leaves out every other one.)
fn unseen([near, far]: [u8; 2]) -> [u8; 2] {
    [near.max(2), far.max(3)]
}

/// For the log, since its last line: frames, those of them that were whole, people, those of them asleep, cars, those of them that waited.
static TALLY: [AtomicU32; 6] = [const { AtomicU32::new(0) }; 6];
const FRAMES: usize = 0;
const WHOLE: usize = 1;
const PEOPLE: usize = 2;
const ASLEEP: usize = 3;
const CARS: usize = 4;
const WAITED: usize = 5;
/// So many frames to a line.
const A_LINE: u32 = 2_000;

fn count(what: usize, more: u32) {
    TALLY[what].fetch_add(more, Ordering::Relaxed);
}

/// Once a frame.
unsafe fn tells(manager: *const Manager) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: the title's own, given to the function this stands in for; nothing of it is changed yet.
        let (rates, metres, slowest, step) = unsafe { ((*manager).rates, (*manager).distances, (*manager).slowest, (*manager).nominal_step) };
        tracing::info!("far things: the title's own numbers: {rates:?} times a second from {metres:?} m on, never less than {slowest}, for frames of {step} s");
    });
    if TALLY[FRAMES].fetch_add(1, Ordering::Relaxed) + 1 < A_LINE {
        return;
    }
    let [frames, whole, people, asleep, cars, waited] = std::array::from_fn(|i| TALLY[i].swap(0, Ordering::Relaxed));
    let each = |n: u32| f64::from(n) / f64::from(frames.max(1));
    tracing::info!(
        "far things: {frames} frames, {whole} of them whole (a mission, a cutscene, a fade, a cut, or held off); a frame has {:.1} people, {:.1} of them asleep out of sight, and {:.1} cars \
         that could move their parts, of which {:.1} waited",
        each(people), each(asleep), each(cars), each(waited)
    );
}

fn steady<const N: usize>(held: &[AtomicU8; N], hertz: [f32; N], step: f32) -> [u8; N] {
    std::array::from_fn(|i| {
        let wanted = 1.0 / (step * hertz[i]);
        let kept = held[i].load(Ordering::Relaxed);
        if (wanted - f32::from(kept)).abs() <= 0.65 {
            return kept;
        }
        let period = wanted.round().clamp(1.0, 63.0) as u8;
        held[i].store(period, Ordering::Relaxed);
        period
    })
}

unsafe fn distance_squared(a: *const u8, b: *const u8) -> f32 {
    unsafe {
        let within = [read::<[f32; 3]>(a, 0x70), read::<[f32; 3]>(b, 0x70)];
        let sector = [read::<[i16; 2]>(a, 0x7c), read::<[i16; 2]>(b, 0x7c)];
        let mut apart = 0.0;
        for i in 0..3 {
            let mut along = within[0][i] - within[1][i];
            if i < 2 {
                along += (f32::from(sector[0][i]) - f32::from(sector[1][i])) * SECTOR;
            }
            apart += along * along;
        }
        apart
    }
}

unsafe fn viewed(title: &Title, entity: *const u8, views: u32) -> bool {
    unsafe {
        let kind = usize::from(read::<u8>(entity, 0x30) & 31);
        let marks = ((title.base + VIEWED + kind * 16) as *const *const u32).read_volatile();
        if marks.is_null() {
            return true;
        }
        let index = read::<u32>(entity, 0x9c) as usize & 0x1_ffff;
        marks.add(index / 8).read_volatile() >> (index % 8 * 4) & views != 0
    }
}

unsafe fn fighting(title: &Title, entity: *const u8) -> Option<bool> {
    unsafe {
        if read::<u8>(entity, 0x30) != PED {
            return None;
        }
        let ped = (title.ped_data)(read(entity, 0x9c));
        if ped.is_null() {
            return None;
        }
        let mind: *const u8 = read(ped, 0x1078);
        if mind.is_null() {
            return Some(false);
        }
        let now = ((title.base + 0xa95_5174) as *const u32).read();
        let until: u32 = read(mind, 0x180);
        Some(
            until.wrapping_sub(now) as i32 > 0
                || read::<u32>(mind, 0x1a0).wrapping_add(read(mind, 0x1ac)) != 0,
        )
    }
}

unsafe fn player(title: &Title) -> *const u8 {
    unsafe { ((title.base + 0xab5_6e38) as *const *const u8).read() }
}

unsafe fn aimed_at(title: &Title, player: *const u8) -> [*const u8; 2] {
    unsafe {
        let ped = (title.ped_data)(read(player, 0x9c));
        let aim: *const u8 = if ped.is_null() {
            std::ptr::null()
        } else {
            read(ped, 0x10b0)
        };
        if aim.is_null() {
            [std::ptr::null(); 2]
        } else {
            [read(aim, 0x4e0), read(aim, 0xf70)]
        }
    }
}

unsafe fn keep_close(title: &Title, items: &mut [Item], scale: f32) {
    unsafe {
        let player = player(title);
        if player.is_null() {
            return;
        }
        let targets = aimed_at(title, player);
        let unseen = (REACH[1] / UNSEEN) * (REACH[1] / UNSEEN);
        let every = (REACH[1] * scale) * (REACH[1] * scale);
        let often = (REACH[2] * scale) * (REACH[2] * scale) * 0.99;
        let near = NEAR * scale;
        let fight_seen = FIGHT_SEEN * scale;
        for item in items {
            if item.entity.is_null() {
                continue;
            }
            let seen = item.seen & SEEN != 0;
            if !seen {
                item.score *= unseen;
            }
            if item.score < every {
                continue;
            }
            if item.entity == player || targets.contains(&item.entity) {
                item.score = 0.0;
                continue;
            }
            let apart = distance_squared(item.entity, player);
            if seen && apart < near * near {
                item.score = 0.0;
            } else if seen && apart < fight_seen * fight_seen {
                if fighting(title, item.entity) == Some(true) {
                    item.score = 0.0;
                }
            } else if !seen
                && item.score > often
                && apart < FIGHT_UNSEEN * FIGHT_UNSEEN
                && fighting(title, item.entity) == Some(true)
            {
                item.score = often;
            }
        }
    }
}

unsafe fn items<'a>(list: *const List) -> &'a mut [Item] {
    unsafe {
        match (*list).count as usize {
            0 => &mut [],
            count => std::slice::from_raw_parts_mut((*list).items, count),
        }
    }
}

unsafe extern "win64" fn levels(manager: *mut Manager, list: *const List) {
    let title = TITLE.get().unwrap();
    unsafe {
        tells(manager);
        let step = advance(((title.base + 0xa94_3774) as *const f32).read());
        let look = whole::look(title, step);
        if look.whole {
            count(WHOLE, 1);
            crowd::restore(manager);
            // (At the title's own rates; where `far_beat` is in place, at those by the second, unless something is looked at closely.)
            crate::engine::far_beat::title(manager as usize, list as usize, look.close, || (title.levels)(manager, list));
            return;
        }
        let view = title.view();
        let scale = if (1.0..179.0).contains(&view) { zoom(view) } else { 1.0 };
        keep_close(title, items(list), scale);
        let periods = steady(&LEVEL_PERIODS, LEVEL_HERTZ, step);
        let rates = (*manager).rates;
        let distances = (*manager).distances;
        let growth = (*manager).growth;
        let nominal = (*manager).nominal_step;
        for (i, period) in periods.into_iter().enumerate() {
            (*manager).rates[i + 1] = 1.0 / ((f32::from(period) + 0.5) * nominal);
        }
        (*manager).distances = REACH.map(|metres| metres * scale);
        (*manager).growth = 1.0;
        (title.levels)(manager, list);
        (*manager).rates = rates;
        (*manager).distances = distances;
        (*manager).growth = growth;
    }
}

fn call(base: usize, name: &'static str, at: usize, target: usize, with: usize) -> Call {
    let [a, b, c, d] = (target as i32 - at as i32 - 5).to_le_bytes();
    Call {
        name,
        at: base + at,
        expected: [0xe8, a, b, c, d],
        with,
    }
}

unsafe fn rate_of(title: &Title, director: *const u8) -> *mut u8 {
    unsafe {
        let kind = ((title.base + 0xabb_e8d0) as *const u8).read();
        let first = director.add(0x18 + usize::from(kind) * 6);
        for i in 0..6 {
            let slot = first.add(i).read();
            if slot != 0x1e {
                return read(director, 0xa0 + usize::from(slot) * 8);
            }
        }
        std::ptr::null_mut()
    }
}

/// Whether the title's code that gives everybody a level is the one known: what calls for it once a frame, `levels` itself, and what `levels` ends in.
///
/// # Safety
/// The title's program is mapped at `base`.
pub(super) unsafe fn levels_known(base: usize) -> bool {
    let same = |start, end, expected| unsafe { same(base, start, end, expected) };
    same(
        0x500_7760,
        0x500_7875,
        "426c465d876f13ef0887d91b1f7c25ff33ccb1b4cbf487217aae6f3025e46059",
    ) && same(
        0x14_12a0,
        0x14_16b7,
        "4508f7f6c587e329ae8a1595bd988568cd7efb83abb06690c1e9672ae68469da",
    ) && same(
        0x54a_67a0,
        0x54a_6db9,
        "618892912bbcbf85aa1b49469af80ee91d92c6493592b4841e67550a0e9de1cb",
    )
}

/// (The two passes for sound and for what is to be loaded only with all of them.)
pub(super) unsafe fn prepare(base: usize, plan: &mut Plan, rates: Rates) -> Result<(), String> {
    GENTLE.store(rates == Rates::Gentle, Ordering::Relaxed);
    let same = |start, end, expected| unsafe { same(base, start, end, expected) };
    let known = unsafe { levels_known(base) }
        && same(
            0x500_7880,
            0x500_7aa7,
            "91e9bc05a7a0227079a806c9378a5479f66f7ed594044ecb27ac77c3edc79947",
        )
        && same(
            0x4da_6540,
            0x4da_658b,
            "bc7112e28a700645c1f575a9e0a076650def43900f16fad7897e014ae489f2f2",
        );
    if !known {
        return Err("entity rates: code differs".into());
    }
    let title = unsafe {
        Title {
            base,
            levels: std::mem::transmute::<usize, Levels>(base + 0x14_12a0),
            ped_data: std::mem::transmute::<usize, PedData>(base + 0x4da_6540),
        }
    };
    if TITLE.set(title).is_err() {
        return Err("fast simulation already prepared".into());
    }
    let call = Call {
        name: "entity_rates",
        at: base + 0x500_77b1,
        expected: [0xe8, 0xea, 0x9a, 0x13, 0xfb],
        with: levels as *const () as usize,
    };
    plan.calls.push(call);
    unsafe {
        crowd::prepare(base, plan)?;
        drivers::prepare(base, plan)?;
        parts::prepare(base, plan)?;
        if rates == Rates::All {
            passes::prepare(base, plan)?;
        }
        distant::prepare(base, plan)?;
        textures::prepare(base, plan)?;
        // (Not gently: what a car's effects count down is told no step, so three frames of four left out may run four times too slowly, and no distance is
        // asked there. A burning car or a siren right behind the player counts as not seen, though what it lights is.)
        if rates != Rates::Gentle {
            effects::prepare(base, plan)?;
        }
        seen::prepare(base, plan)?;
        parked::prepare(base, plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_follow_frame_time_with_hysteresis_and_a_limit() {
        let held = [AtomicU8::new(1), AtomicU8::new(1)];
        assert_eq!(steady(&held, HERTZ, 1.0 / 60.0), [2, 4]);
        assert_eq!(steady(&held, HERTZ, 1.0 / 78.0), [2, 5]);
        assert_eq!(steady(&held, HERTZ, 1.0 / 81.0), [3, 5]);
        assert_eq!(steady(&held, HERTZ, 0.0001), [63, 63]);
        assert_eq!(steady(&held, HERTZ, 0.1), [1, 1]);
        let levels = [const { AtomicU8::new(1) }; 3];
        assert_eq!(steady(&levels, LEVEL_HERTZ, 1.0 / 60.0), [3, 5, 8]);
    }

    #[test]
    fn at_30_frames_only_what_no_view_shows_waits() {
        let held = [AtomicU8::new(1), AtomicU8::new(1)];
        let at_30 = steady(&held, HERTZ, 1.0 / 30.0);
        assert_eq!((at_30, unseen(at_30)), ([1, 2], [2, 3]));
        assert_eq!(unseen([3, 5]), [3, 5], "what waits longer already stays");
    }

    #[test]
    fn distance_includes_signed_sectors_and_vertical_separation() {
        let mut a = [0u8; 128];
        let b = [0u8; 128];
        a[0x70..0x74].copy_from_slice(&29f32.to_ne_bytes());
        a[0x78..0x7c].copy_from_slice(&4f32.to_ne_bytes());
        a[0x7c..0x7e].copy_from_slice(&(-1i16).to_ne_bytes());
        // SAFETY: synthetic coordinates and sectors fill the last sixteen bytes.
        assert_eq!(unsafe { distance_squared(a.as_ptr(), b.as_ptr()) }, 25.0);
        assert_eq!(zoom(25.0), 2.0);
        assert_eq!(zoom(90.0), 1.0);
    }
}
