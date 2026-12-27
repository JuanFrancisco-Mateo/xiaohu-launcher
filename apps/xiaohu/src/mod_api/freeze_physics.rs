//! The physics stand while a mod holds the title's clock.
//!
//! A frozen shot stops the title's clock: its step (`[0xABBEF4C]`) is 0. The title itself never
//! has a step of 0: in its own pause the step keeps its last value and the physics are not run.
//! With 0 they ran on and divided by it (suspension, couplings, ropes, contacts): bodies lost
//! their speed to values that are no numbers, and the solver fell over them (`title+0x4BAFF01`,
//! see [`super::solver_guard`]).
//!
//! So a freeze takes the title's own way round. Once a picture `0x7CE710` answers whether the
//! physics run (not in a pause), into the byte `[0x6C6FA54]`. Who reads it (build 1.0.2.1):
//! - `0x390DF70`, the one place that steps them: 1 = `0xAC6A20(step)`, 0 = `0x196FAB0`, all its
//!   callbacks and no step;
//! - `0x3910440`, asked by a task graph as it starts: with 0 it leaves out every task that is not
//!   marked as one for a pause too.
//!
//! Three graphs ask: the one before the physics (`[0xA210C48]`: vehicles, objects), that of the
//! physics (`[0x99A9F80]`) and that of people and things (`[0xAB760A0]`). The byte is 0 here only
//! while the first starts and while the physics have their turn, in which the second starts. The
//! third, the scripts and the pictures go on as before: every frozen shot so far was taken so.
//!
//! What goes on may still push a body, or give it a speed that is no number. Nothing takes that up
//! in a freeze, so it would add up, picture for picture, and throw the body at the end. Therefore
//! every body that is awake keeps the speeds and pushes it had when the world stopped ([`Held`]).
//!
//! And one thing more: the last of the callbacks (`0x11F7A0`) says "the physics are at work", so
//! that what comes into the world, leaves it or is moved is put off (`0x4EAFE00`, `0x99759C0`),
//! and a task of the physics takes that back when they are done (`0x39221B0`). In a pause nobody
//! does, and nobody needs it: the rest of the world stands too. In a freeze it goes on, and would
//! put things off that are then forgotten. So it is taken back here.
//!
//! `XIAOHU_FREEZE_PHYSICS=0`: as before, the physics run with a step of 0.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use xiaohu_core::mod_api::mod_clock_command;

const SWITCH: &str = "XIAOHU_FREEZE_PHYSICS";

/// The step of the title's game clock, in seconds.
const STEP: usize = 0x0ABB_EF4C;
/// Whether the physics run in this picture.
const PHYSICS_RUN: usize = 0x06C6_FA54;
/// The world of the physics (`phLevel*`).
const LEVEL: usize = 0x0ABB_F348;

/// `call 0x7CE780` in `0x7CE6D0`, behind the store to [`PHYSICS_RUN`]: starts the graph before the
/// physics.
const EARLY_SITE: usize = 0x007C_E6F9;
const EARLY_CALL: [u8; 5] = [0xE8, 0x82, 0x00, 0x00, 0x00];
const EARLY: usize = 0x007C_E780;
/// `call 0x390DF70` in `0x2671D70`: the turn of the physics.
const TURN_SITE: usize = 0x0267_1D8A;
const TURN_CALL: [u8; 5] = [0xE8, 0xE1, 0xC1, 0x29, 0x01];
const TURN: usize = 0x0390_DF70;
/// `call 0x196FAB0` in `0x390DF70`: the way round.
const ROUND_SITE: usize = 0x0390_E086;
const ROUND_CALL: [u8; 5] = [0xE8, 0x25, 0x1A, 0x06, 0xFE];
const ROUND: usize = 0x0196_FAB0;
/// Gives back the numbers of things that left the world. The title does it where it steps, and not
/// on the way round.
const TIDY: usize = 0x0445_4830;
/// Says whether the physics are at work, and does what was put off meanwhile: together what
/// `0x39221B0` does at their end.
const AT_WORK: usize = 0x04FD_1B00;
const PUT_OFF: usize = 0x0049_46E0;

/// What else is relied on, byte for byte.
const CODE: [(usize, &[u8]); 13] = [
    // `call 0x7CE710`, and `mov [0x6C6FA54], al` behind it.
    (0x007C_E6DB, &[0xE8, 0x30, 0x00, 0x00, 0x00]),
    (0x007C_E6E7, &[0x88, 0x05, 0x67, 0x13, 0x4A, 0x06]),
    // `mov bl, [0x6C6FA54]`, and later `cmp bl, 1; jne` to the way round.
    (0x0390_DFCB, &[0x8A, 0x1D, 0x83, 0x1A, 0x36, 0x03]),
    (0x0390_E052, &[0x80, 0xFB, 0x01, 0x75, 0x2F]),
    // `mov al, [0x6C6FA54]; xor al, 1; ret`.
    (
        0x0391_0440,
        &[0x8A, 0x05, 0x0E, 0xF6, 0x35, 0x03, 0x34, 0x01, 0xC3],
    ),
    // `mov cl, 1; call` as the last callback, `xor ecx, ecx; .. jmp` as the task at their end.
    (0x0011_F7A4, &[0xB1, 0x01, 0xE8, 0x55, 0x23, 0xEB, 0x04]),
    (
        0x0086_2370,
        &[
            0x31, 0xC9, 0x48, 0x83, 0xC4, 0x28, 0xE9, 0x85, 0xF7, 0x76, 0x04,
        ],
    ),
    (AT_WORK, &[0x84, 0xC9, 0x88, 0x0D, 0x44, 0xEC, 0x0B, 0x04]),
    (PUT_OFF, &[0xE9, 0xFB, 0x4C, 0xE1, 0x04]),
    (EARLY, &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8D, 0x05]),
    (TURN, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x70]),
    (ROUND, &[0x48, 0x8B, 0x0D, 0x09, 0x0B, 0x72, 0x07, 0xE9]),
    (
        TIDY,
        &[
            0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x8B, 0x41, 0x34,
        ],
    ),
];

// `phLevel`: the bodies that are awake (`0x55D9AB0`, `0x5376790`).
const LEVEL_AWAKE: usize = 0x70;
const LEVEL_AWAKE_COUNT: usize = 0x78;
// `phInst`.
const INST_HANDLE: usize = 0x10;
const INST_COLLIDER: usize = 0x20;
const INST_PLACE: usize = 0x80;
// `phCollider`.
const COLLIDER_INST: usize = 0x08;
const COLLIDER_FLAGS: usize = 0x26E;
const JOINTED: u8 = 2;
const COLLIDER_PARTS_COUNT: usize = 0x30C;
const COLLIDER_PARTS: usize = 0x310;
const SPEED: usize = 0xD0;
const TURNING: usize = 0xE0;
const SPEED_KEPT: usize = 0x150;
const TURNING_KEPT: usize = 0x160;
/// The speeds, then all that the title clears together (`0xB38740`): pushes not yet taken up.
const HELD_AT: [usize; 14] = [
    SPEED,
    TURNING,
    SPEED_KEPT,
    TURNING_KEPT,
    0xF0,
    0x100,
    0x170,
    0x180,
    0x270,
    0x280,
    0x290,
    0x2A0,
    0x2B0,
    0x2C0,
];
/// The most bodies looked at.
const MOST_BODIES: usize = 8192;

static BASE: AtomicUsize = AtomicUsize::new(0);
/// All three calls are taken. Until then each does what the title's does.
static ON: AtomicBool = AtomicBool::new(false);
/// The graph before the physics was started for a picture in which they stand.
static EARLY_STANDS: AtomicBool = AtomicBool::new(false);
static ODD_SAID: AtomicBool = AtomicBool::new(false);
static HELD: Mutex<Option<Held>> = Mutex::new(None);

type Lane = [u32; 4];

/// The fourth value is none of a speed or a push.
fn is_number(lane: Lane) -> bool {
    lane[..3].iter().all(|&b| f32::from_bits(b).is_finite())
}

/// # Safety
/// `at` is readable for `T`.
unsafe fn read<T: Copy>(at: usize) -> T {
    // SAFETY: by contract.
    unsafe { (at as *const T).read_unaligned() }
}

/// # Safety
/// `at` is writable for a [`Lane`].
unsafe fn write(at: usize, lane: Lane) {
    // SAFETY: by contract.
    unsafe { (at as *mut Lane).write_unaligned(lane) }
}

struct Body {
    inst: usize,
    handle: u32,
    /// Where it was at the first look. Only to say whether it moved, never written.
    place: Lane,
    lanes: [Lane; HELD_AT.len()],
    /// Of a jointed one: which part, where it is, its speed and turning.
    parts: Vec<(usize, usize, Lane, Lane)>,
}

/// One freeze.
#[derive(Default)]
struct Held {
    /// By their colliders.
    bodies: HashMap<usize, Body>,
    pictures: u32,
    most: usize,
    /// Values put back: pushes and speeds given while the world stood.
    undone: u64,
    /// Of those, and of the values a body was found with: what was no number.
    no_number: u64,
    farthest: f32,
}

impl Held {
    /// The world stands: keeps what is new, puts back what was changed.
    ///
    /// # Safety
    /// `level` is the title's `phLevel` at the turn of the physics, when nothing else works on its
    /// bodies.
    unsafe fn look(&mut self, level: usize) {
        self.pictures += 1;
        // SAFETY: by contract; the title walks this list in the same way.
        unsafe {
            let count = usize::from(read::<u16>(level + LEVEL_AWAKE_COUNT)).min(MOST_BODIES);
            let list = read::<usize>(level + LEVEL_AWAKE);
            if list == 0 {
                return;
            }
            self.most = self.most.max(count);
            for i in 0..count {
                let inst = read::<usize>(list + i * 8);
                if inst == 0 {
                    continue;
                }
                let collider = read::<usize>(inst + INST_COLLIDER);
                if collider == 0 || read::<usize>(collider + COLLIDER_INST) != inst {
                    continue;
                }
                let handle = read::<u32>(inst + INST_HANDLE);
                let known = self.bodies.get(&collider);
                let Some(body) = known.filter(|b| b.inst == inst && b.handle == handle) else {
                    let body = keep(inst, handle, collider, &mut self.no_number);
                    self.bodies.insert(collider, body);
                    continue;
                };
                self.farthest = self.farthest.max(way(body.place, read(inst + INST_PLACE)));
                let mut put_back = |at: usize, lane: Lane| {
                    let now = read::<Lane>(at);
                    if now != lane {
                        self.undone += 1;
                        self.no_number += u64::from(!is_number(now));
                        write(at, lane);
                    }
                };
                for (&at, &lane) in HELD_AT.iter().zip(&body.lanes) {
                    put_back(collider + at, lane);
                }
                // Something may break apart meanwhile: a part it has no more is another's memory.
                for &(i, part, speed, turning) in &body.parts {
                    if part_of(collider, i) == Some(part) {
                        put_back(part + SPEED, speed);
                        put_back(part + TURNING, turning);
                    }
                }
            }
        }
    }
}

/// How far apart two places are, in metres. In two sectors of the world (the fourth value), or
/// where one is no number: without end.
fn way(a: Lane, b: Lane) -> f32 {
    if a == b {
        return 0.0;
    }
    let square = |i: usize| (f32::from_bits(a[i]) - f32::from_bits(b[i])).powi(2);
    let way = (square(0) + square(1) + square(2)).sqrt();
    if a[3] != b[3] || way.is_nan() {
        f32::INFINITY
    } else {
        way
    }
}

/// Reads a lane. One that is no number becomes that at `instead`, or 0, in the body too.
///
/// # Safety
/// Both are lanes of one living body.
unsafe fn sound(at: usize, instead: Option<usize>, no_number: &mut u64) -> Lane {
    // SAFETY: by contract.
    unsafe {
        let now = read::<Lane>(at);
        if is_number(now) {
            return now;
        }
        *no_number += 1;
        let other = instead
            .map(|at| read::<Lane>(at))
            .filter(|&lane| is_number(lane));
        let [x, y, z, _] = other.unwrap_or_default();
        let lane = [x, y, z, now[3]];
        write(at, lane);
        lane
    }
}

/// Part `i` of a jointed body, if it has so many now.
///
/// # Safety
/// `collider` is that of a living body.
unsafe fn part_of(collider: usize, i: usize) -> Option<usize> {
    // SAFETY: by contract; the title reads them so (`0x5336410`).
    unsafe {
        let jointed = read::<u8>(collider + COLLIDER_FLAGS) & JOINTED != 0;
        (jointed && i < usize::from(read::<u8>(collider + COLLIDER_PARTS_COUNT)))
            .then(|| read(collider + COLLIDER_PARTS + i * 8))
            .filter(|&part| part != 0)
    }
}

/// # Safety
/// `inst` and `collider` are one living body.
unsafe fn keep(inst: usize, handle: u32, collider: usize, no_number: &mut u64) -> Body {
    // SAFETY: by contract; the places are the title's (`0x55C2500`, `0xB38740`, `0x5336410`).
    unsafe {
        let lanes = HELD_AT.map(|at| {
            let instead = match at {
                SPEED => Some(collider + SPEED_KEPT),
                TURNING => Some(collider + TURNING_KEPT),
                _ => None,
            };
            sound(collider + at, instead, no_number)
        });
        let mut parts = Vec::new();
        for i in 0..usize::from(read::<u8>(collider + COLLIDER_PARTS_COUNT)) {
            if let Some(part) = part_of(collider, i) {
                let speed = sound(part + SPEED, None, no_number);
                let turning = sound(part + TURNING, None, no_number);
                parts.push((i, part, speed, turning));
            }
        }
        let place = read(inst + INST_PLACE);
        Body {
            inst,
            handle,
            place,
            lanes,
            parts,
        }
    }
}

/// Whether this picture stands. Only a mod's freeze makes the title's step 0.
///
/// # Safety
/// `base` is the known build.
unsafe fn stands(base: usize) -> bool {
    // SAFETY: a number in the title's data.
    ON.load(Ordering::Acquire) && unsafe { ((base + STEP) as *const f32).read_volatile() } == 0.0
}

/// Does `work` with the title told that its physics do not run, as in its pause.
///
/// # Safety
/// `flag` is [`PHYSICS_RUN`], and nobody asks it during `work` who should hear something else.
unsafe fn as_in_a_pause(flag: *mut u8, work: impl FnOnce()) {
    // SAFETY: by contract.
    unsafe {
        let before = flag.read_volatile();
        flag.write_volatile(0);
        work();
        flag.write_volatile(before);
    }
}

/// In place of `0x7CE780`.
unsafe extern "system" fn early(graph: *mut u8) {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: placed in the known build alone; `EARLY` is what this call named. The graph takes the
    // answer as it starts, and the third one starts after this call, on this thread.
    unsafe {
        let title: unsafe extern "system" fn(*mut u8) = std::mem::transmute(base + EARLY);
        let still = stands(base);
        EARLY_STANDS.store(still, Ordering::Relaxed);
        if still {
            as_in_a_pause((base + PHYSICS_RUN) as *mut u8, || title(graph));
        } else {
            title(graph);
        }
    }
}

/// In place of `0x390DF70`.
unsafe extern "system" fn turn() {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: as in `early`; `TURN` is what this call named. `AT_WORK` and `PUT_OFF` are called by
    // `TURN` itself in this order on this thread (`0xA61280`).
    unsafe {
        let title: unsafe extern "system" fn() = std::mem::transmute(base + TURN);
        let still = stands(base);
        let early = EARLY_STANDS.load(Ordering::Relaxed);
        if still != early && !ODD_SAID.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                still,
                early,
                "freeze physics: the clock stopped or went on within a picture of the title (said once)"
            );
        }
        if still {
            as_in_a_pause((base + PHYSICS_RUN) as *mut u8, || title());
            let at_work: unsafe extern "system" fn(u8) = std::mem::transmute(base + AT_WORK);
            let put_off: unsafe extern "system" fn() = std::mem::transmute(base + PUT_OFF);
            at_work(0);
            put_off();
        } else {
            goes_on();
            title();
        }
    }
}

/// In place of `0x196FAB0`, taken in a freeze and in a pause of the title's.
unsafe extern "system" fn round() {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: as in `early`; `ROUND` is what this call named. `TIDY` is called where the title
    // calls it in a picture with a step: before the callbacks, with the same argument.
    unsafe {
        if stands(base) {
            let level = read::<usize>(base + LEVEL);
            if level != 0 {
                let tidy: unsafe extern "system" fn(usize) = std::mem::transmute(base + TIDY);
                tidy(level);
                let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
                held.get_or_insert_default().look(level);
            }
        }
        let title: unsafe extern "system" fn() = std::mem::transmute(base + ROUND);
        title();
    }
}

/// The clock goes on, and the bodies with what they were left with.
fn goes_on() {
    let mut slot = HELD.lock().unwrap_or_else(|e| e.into_inner());
    let Some(held) = slot.as_mut() else { return };
    if mod_clock_command() >> 32 == 1 {
        // One step within a freeze (`super::creep`).
        held.bodies.clear();
        return;
    }
    tracing::info!(
        pictures = held.pictures,
        awake = held.most,
        undone = held.undone,
        no_number = held.no_number,
        farthest_m = held.farthest,
        "freeze physics: the physics stood and go on"
    );
    *slot = None;
}

/// Before any of the title's threads runs.
pub(super) fn install(base: usize, size: usize) {
    if !xiaohu_core::switch::default_on_value(SWITCH, std::env::var_os(SWITCH).as_deref()) {
        tracing::info!("freeze physics: off ({SWITCH}=0): in a freeze they run with a step of 0");
        return;
    }
    let sites: [(usize, [u8; 5], usize); 3] = [
        (EARLY_SITE, EARLY_CALL, early as *const () as usize),
        (TURN_SITE, TURN_CALL, turn as *const () as usize),
        (ROUND_SITE, ROUND_CALL, round as *const () as usize),
    ];
    // SAFETY: `same` reads inside the mapped image alone.
    let same = |rva: usize, bytes: &[u8]| {
        rva + bytes.len() <= size
            && unsafe { std::slice::from_raw_parts((base + rva) as *const u8, bytes.len()) }
                == bytes
    };
    if LEVEL + 8 > size
        || !CODE.iter().all(|&(rva, bytes)| same(rva, bytes))
        || !sites.iter().all(|(rva, bytes, _)| same(*rva, bytes))
    {
        tracing::warn!(
            "freeze physics: other code than known; in a freeze they run with a step of 0"
        );
        return;
    }
    BASE.store(base, Ordering::Release);
    for (rva, bytes, hook) in sites {
        // SAFETY: a direct call whose bytes were just compared, before a thread of the title runs.
        // Each hook has the signature of what the call named, and does only that until `ON`.
        if let Err(err) = unsafe { xiaohu_loader::call_site(base + rva, &bytes, hook) } {
            tracing::warn!(
                "freeze physics: title+{rva:#x} not taken, they run with a step of 0: {err}"
            );
            return;
        }
    }
    ON.store(true, Ordering::Release);
    tracing::info!("freeze physics: they stand while a mod holds the clock ({SWITCH})");
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: u32 = 0xFFC0_0000;

    #[repr(C, align(16))]
    struct Memory([u8; 0x400]);

    impl Memory {
        fn new() -> Box<Self> {
            Box::new(Self([0; 0x400]))
        }
        fn at(&self) -> usize {
            self.0.as_ptr() as usize
        }
        fn put<T: Copy>(&mut self, at: usize, value: T) {
            assert!(at + size_of::<T>() <= self.0.len());
            // SAFETY: inside the buffer.
            unsafe { (self.0.as_mut_ptr().add(at) as *mut T).write_unaligned(value) }
        }
        fn lane(&self, at: usize) -> Lane {
            assert!(at + 16 <= self.0.len());
            // SAFETY: inside the buffer.
            unsafe { read(self.at() + at) }
        }
    }

    fn lane(x: f32, y: f32, z: f32, w: u32) -> Lane {
        [x.to_bits(), y.to_bits(), z.to_bits(), w]
    }

    struct World {
        level: Box<Memory>,
        list: Vec<usize>,
        insts: Vec<Box<Memory>>,
        colliders: Vec<Box<Memory>>,
    }

    fn world(bodies: usize) -> World {
        let mut w = World {
            level: Memory::new(),
            list: Vec::new(),
            insts: Vec::new(),
            colliders: Vec::new(),
        };
        for i in 0..bodies {
            let (mut inst, mut collider) = (Memory::new(), Memory::new());
            inst.put(INST_HANDLE, 7 + i as u32);
            inst.put(INST_COLLIDER, collider.at());
            collider.put(COLLIDER_INST, inst.at());
            w.list.push(inst.at());
            w.insts.push(inst);
            w.colliders.push(collider);
        }
        w.level.put(LEVEL_AWAKE, w.list.as_ptr() as usize);
        w.level.put(LEVEL_AWAKE_COUNT, bodies as u16);
        w
    }

    #[test]
    fn the_calls_lead_where_they_are_said_to() {
        for (site, call, to) in [
            (EARLY_SITE, EARLY_CALL, EARLY),
            (TURN_SITE, TURN_CALL, TURN),
            (ROUND_SITE, ROUND_CALL, ROUND),
            (CODE[0].0, CODE[0].1.try_into().unwrap(), 0x007C_E710),
        ] {
            assert_eq!(call[0], 0xE8);
            let way = i32::from_le_bytes(call[1..].try_into().unwrap());
            assert_eq!((site + 5).wrapping_add_signed(way as isize), to);
        }
        // The store and both readers name the same byte.
        for (at, before) in [(1, 2), (2, 2), (4, 2)] {
            let (rva, bytes) = CODE[at];
            let way = i32::from_le_bytes(bytes[before..before + 4].try_into().unwrap());
            assert_eq!(
                (rva + before + 4).wrapping_add_signed(way as isize),
                PHYSICS_RUN
            );
        }
        // `jne` over 0x2F bytes ends at the call that is taken.
        assert_eq!(CODE[3].0 + 5 + 0x2F, ROUND_SITE);
    }

    #[test]
    fn a_body_leaves_a_freeze_as_it_went_into_it() {
        let mut w = world(2);
        let falls = lane(3.0, -4.0, -20.0, 0x1234);
        w.colliders[0].put(SPEED, falls);
        w.colliders[1].put(0x270, lane(0.0, 0.0, 9.0, 0));
        let mut held = Held::default();
        // SAFETY: the world above.
        unsafe { held.look(w.level.at()) };
        assert_eq!((held.bodies.len(), held.undone, held.no_number), (2, 0, 0));
        for _ in 0..100 {
            // Pushed again in every picture, and once to a speed that is no number.
            let push = f32::from_bits(w.colliders[1].lane(0x270)[2]) + 9.0;
            w.colliders[1].put(0x270, lane(0.0, 0.0, push, 0));
            w.colliders[0].put(SPEED, [NONE, NONE, NONE, 0x1234]);
            // SAFETY: as above.
            unsafe { held.look(w.level.at()) };
            assert_eq!(w.colliders[0].lane(SPEED), falls);
            assert_eq!(w.colliders[1].lane(0x270), lane(0.0, 0.0, 9.0, 0));
        }
        assert_eq!(
            (held.pictures, held.undone, held.no_number),
            (101, 200, 100)
        );
        assert_eq!(held.farthest, 0.0);
    }

    #[test]
    fn what_is_no_number_at_first_becomes_the_kept_speed_or_rest() {
        let mut w = world(1);
        w.colliders[0].put(SPEED, [NONE, 0, 0, 5]);
        w.colliders[0].put(SPEED_KEPT, lane(1.0, 2.0, 3.0, 6));
        w.colliders[0].put(TURNING, [f32::INFINITY.to_bits(), 0, 0, 0]);
        w.colliders[0].put(TURNING_KEPT, [NONE; 4]);
        w.colliders[0].put(0x280, [0, 0, NONE, 0]);
        let mut held = Held::default();
        // SAFETY: the world above.
        unsafe { held.look(w.level.at()) };
        assert_eq!(w.colliders[0].lane(SPEED), lane(1.0, 2.0, 3.0, 5));
        assert_eq!(w.colliders[0].lane(TURNING), [0; 4]);
        assert_eq!(w.colliders[0].lane(TURNING_KEPT), [0, 0, 0, NONE]);
        assert_eq!(w.colliders[0].lane(0x280), [0; 4]);
        assert_eq!(held.no_number, 4);
    }

    #[test]
    fn parts_are_held_and_another_body_at_the_same_place_is_a_new_one() {
        let mut w = world(1);
        let mut part = Memory::new();
        part.put(TURNING, lane(0.5, 0.0, 0.0, 0));
        w.colliders[0].put(COLLIDER_FLAGS, JOINTED);
        w.colliders[0].put(COLLIDER_PARTS_COUNT, 2u8);
        w.colliders[0].put(COLLIDER_PARTS + 8, part.at());
        let mut held = Held::default();
        // SAFETY: the world above.
        unsafe { held.look(w.level.at()) };
        part.put(TURNING, lane(8.0, 0.0, 0.0, 0));
        // SAFETY: as above.
        unsafe { held.look(w.level.at()) };
        assert_eq!(part.lane(TURNING), lane(0.5, 0.0, 0.0, 0));
        assert_eq!(held.undone, 1);

        // The part broke off, and its memory is another's now.
        part.put(TURNING, lane(8.0, 0.0, 0.0, 0));
        w.colliders[0].put(COLLIDER_PARTS_COUNT, 1u8);
        // SAFETY: as above.
        unsafe { held.look(w.level.at()) };
        assert_eq!(part.lane(TURNING), lane(8.0, 0.0, 0.0, 0));
        assert_eq!(held.undone, 1);

        w.insts[0].put(INST_HANDLE, 0x1_0007u32);
        w.colliders[0].put(SPEED, lane(2.0, 0.0, 0.0, 0));
        // SAFETY: as above.
        unsafe { held.look(w.level.at()) };
        assert_eq!(w.colliders[0].lane(SPEED), lane(2.0, 0.0, 0.0, 0));
        // One that sleeps by now is not touched; an entry that does not fit neither.
        w.colliders[0].put(COLLIDER_INST, 0usize);
        w.colliders[0].put(SPEED, lane(5.0, 0.0, 0.0, 0));
        // SAFETY: as above.
        unsafe { held.look(w.level.at()) };
        assert_eq!(w.colliders[0].lane(SPEED), lane(5.0, 0.0, 0.0, 0));
        assert_eq!(held.undone, 1);
    }

    #[test]
    fn a_way_is_measured_and_a_sector_or_no_number_is_far() {
        assert_eq!(way(lane(1.0, 2.0, 3.0, 9), lane(1.0, 2.0, 3.0, 9)), 0.0);
        assert_eq!(way(lane(1.0, 2.0, 3.0, 9), lane(1.0, 5.0, 7.0, 9)), 5.0);
        assert_eq!(
            way(lane(1.0, 2.0, 3.0, 9), lane(1.0, 2.0, 3.0, 8)),
            f32::INFINITY
        );
        assert_eq!(way(lane(1.0, 2.0, 3.0, 9), [NONE, 0, 0, 9]), f32::INFINITY);
    }

    #[test]
    fn the_title_is_told_only_for_as_long_as_the_work_lasts() {
        let mut flag = 1u8;
        let at = &raw mut flag;
        let mut seen = 9;
        // SAFETY: a byte of this test.
        unsafe { as_in_a_pause(at, || seen = at.read_volatile()) };
        assert_eq!((seen, flag), (0, 1));
    }

    #[test]
    fn other_code_is_left_alone() {
        install(0, 0);
        assert!(!ON.load(Ordering::Acquire));
    }
}
