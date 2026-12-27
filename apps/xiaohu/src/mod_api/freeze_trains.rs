//! Trains keep their speed while a mod holds the title's clock.
//!
//! A frozen shot stops the title's clock: its step (`[0xABBEF4C]`) is 0. [`super::freeze_physics`]
//! makes the vehicles and the physics stand. But two tasks that work out the speed of trains are in
//! the graph of people and things (`[0xAB760A0]`, made in `0x3F599A0` by `0x3835DB0`), which runs
//! on, and both divide by the step (build 1.0.2.1):
//! - `0x830720`, one wagon's throttle and brake: `(wanted - speed) / step`, which is 0/0 for a train
//!   that goes as fast as it should or stands in a station;
//! - `0xA05EE0`, the couplings of a whole train: every one that is too long or too short gives its
//!   wagons `1 / step` times that much speed.
//!
//! What comes of it is kept in the wagon (`+0x1A4`) and is infinite or no number from then on. The
//! first step after that, one of a film's ("World speed") or that of the end of the freeze, takes
//! the train along its track by speed times step (`0xC45A50`), node after node for as long as the
//! way left is not shorter than the next piece of track (`0xC466D8`). For such a number that is for
//! ever. The physics never end, and after 30 s the title's own watch ends the game
//! (`0x390E0C0`, a write to 0).
//!
//! So while the step is 0 both are left out, as in the title's own pause. And as a net a wagon whose
//! speed is no speed all the same gets 0 before it is moved.
//!
//! `XIAOHU_FREEZE_TRAINS=0`: as before.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const SWITCH: &str = "XIAOHU_FREEZE_TRAINS";

/// The step of the title's game clock, in seconds.
const STEP: usize = 0x0ABB_EF4C;
/// `(wagon's train component)`.
const THROTTLE: usize = 0x0083_0720;
/// `(train)`.
const COUPLINGS: usize = 0x00A0_5EE0;
/// `(vehicle, speed, bool, bool)`: along the track.
const ALONG: usize = 0x00C4_5A50;
/// `(handle) -> train component or null`.
const COMPONENT: usize = 0x005E_F460;

type Site = (usize, [u8; 5]);
const THROTTLE_SITES: [Site; 6] = [
    (0x0383_6CB8, [0xE8, 0x63, 0x9A, 0xFF, 0xFC]),
    (0x0383_6D09, [0xE8, 0x12, 0x9A, 0xFF, 0xFC]),
    (0x0383_6E91, [0xE8, 0x8A, 0x98, 0xFF, 0xFC]),
    (0x0383_6EDB, [0xE8, 0x40, 0x98, 0xFF, 0xFC]),
    (0x0383_703A, [0xE8, 0xE1, 0x96, 0xFF, 0xFC]),
    (0x0383_708A, [0xE8, 0x91, 0x96, 0xFF, 0xFC]),
];
const COUPLINGS_SITES: [Site; 6] = [
    (0x0383_6328, [0xE8, 0xB3, 0xFB, 0x1C, 0xFD]),
    (0x0383_6379, [0xE8, 0x62, 0xFB, 0x1C, 0xFD]),
    (0x0383_6501, [0xE8, 0xDA, 0xF9, 0x1C, 0xFD]),
    (0x0383_654B, [0xE8, 0x90, 0xF9, 0x1C, 0xFD]),
    (0x0383_66AA, [0xE8, 0x31, 0xF8, 0x1C, 0xFD]),
    (0x0383_66FA, [0xE8, 0xE1, 0xF7, 0x1C, 0xFD]),
];
const ALONG_SITES: [Site; 2] = [
    (0x03D0_0028, [0xE8, 0x23, 0x5A, 0xF4, 0xFC]),
    (0x03D0_00F2, [0xE8, 0x59, 0x59, 0xF4, 0xFC]),
];

/// What else is relied on, byte for byte.
const CODE: [(usize, &[u8]); 7] = [
    (THROTTLE, &[0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x88]),
    // `vmovss xmm6, [0xABBEF4C]`.
    (0x0083_0767, &[0xC5, 0xFA, 0x10, 0x35, 0xDD, 0xE7, 0x38, 0x0A]),
    (COUPLINGS, &[0x55, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x48]),
    // The same, and later `vmovss [rax+0x1A4], xmm0`.
    (0x00A0_5EFC, &[0xC5, 0xFA, 0x10, 0x35, 0x48, 0x90, 0x1B, 0x0A]),
    (0x00A0_6033, &[0xC5, 0xFA, 0x11, 0x80, 0xA4, 0x01, 0x00, 0x00]),
    (ALONG, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54]),
    (COMPONENT, &[0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00]),
];

const VEHICLE_HANDLE: usize = 0x9C;
/// Of the train component: the speed, what the title sets together with it (`0x830990`), and how
/// far its two couplings are from their length (`0xA0603B`).
const SPEEDS: [usize; 6] = [0x1A4, 0x1A8, 0x1B0, 0x1B4, 0x1B8, 0x1BC];
/// Metres a second. No train of the title's comes near it.
const FASTEST: f32 = 1000.0;

static BASE: AtomicUsize = AtomicUsize::new(0);
/// All calls are taken. Until then each does what the title's does.
static ON: AtomicBool = AtomicBool::new(false);
static STOOD_SAID: AtomicBool = AtomicBool::new(false);
static NO_SPEED_SAID: AtomicBool = AtomicBool::new(false);

/// Whether this picture stands. Only a mod's freeze makes the title's step 0.
fn stands(on: bool, step: f32) -> bool {
    on && step == 0.0
}

fn is_speed(speed: f32) -> bool {
    speed.abs() < FASTEST
}

/// Whether the task that asks is to be left out.
fn left_out(base: usize) -> bool {
    // SAFETY: a number in the title's data; `base` is the known build.
    let step = unsafe { ((base + STEP) as *const f32).read_volatile() };
    let out = stands(ON.load(Ordering::Acquire), step);
    if out && !STOOD_SAID.swap(true, Ordering::Relaxed) {
        tracing::info!("freeze trains: trains are near, and keep their speed while the world stands (said once)");
    }
    out
}

/// In place of `0x830720`.
unsafe extern "system" fn throttle(wagon: *mut u8) {
    let base = BASE.load(Ordering::Acquire);
    if !left_out(base) {
        // SAFETY: placed in the known build alone; `THROTTLE` is what this call named.
        unsafe {
            let title: unsafe extern "system" fn(*mut u8) = std::mem::transmute(base + THROTTLE);
            title(wagon);
        }
    }
}

/// In place of `0xA05EE0`.
unsafe extern "system" fn couplings(train: *mut u8) {
    let base = BASE.load(Ordering::Acquire);
    if !left_out(base) {
        // SAFETY: as in `throttle`.
        unsafe {
            let title: unsafe extern "system" fn(*mut u8) = std::mem::transmute(base + COUPLINGS);
            title(train);
        }
    }
}

/// In place of `0xC45A50`.
unsafe extern "system" fn along(vehicle: *mut u8, speed: f32, a: u32, b: u32) {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: as in `throttle`; the vehicle is the one the title moves right now, on this thread,
    // and it asks for the component by the same number (`0x3CFF8D9`).
    unsafe {
        let title: unsafe extern "system" fn(*mut u8, f32, u32, u32) = std::mem::transmute(base + ALONG);
        if is_speed(speed) || !ON.load(Ordering::Acquire) {
            return title(vehicle, speed, a, b);
        }
        let component: unsafe extern "system" fn(u32) -> *mut u8 = std::mem::transmute(base + COMPONENT);
        let wagon = component((vehicle.add(VEHICLE_HANDLE) as *const u32).read_unaligned());
        if !wagon.is_null() {
            stop(wagon);
        }
        if !NO_SPEED_SAID.swap(true, Ordering::Relaxed) {
            tracing::warn!(speed, "freeze trains: a train's speed was no speed; it begins anew from 0 (said once)");
        }
        title(vehicle, 0.0, a, b);
    }
}

/// # Safety
/// `wagon` is a train component, and nobody else works on it.
unsafe fn stop(wagon: *mut u8) {
    for at in SPEEDS {
        // SAFETY: by contract.
        unsafe { (wagon.add(at) as *mut f32).write_unaligned(0.0) };
    }
}

/// Before any of the title's threads runs.
pub(super) fn install(base: usize, size: usize) {
    if !xiaohu_core::switch::default_on_value(SWITCH, std::env::var_os(SWITCH).as_deref()) {
        tracing::info!("freeze trains: off ({SWITCH}=0): in a freeze their speeds are worked out with a step of 0");
        return;
    }
    // SAFETY: `same` reads inside the mapped image alone.
    let same = |rva: usize, bytes: &[u8]| {
        rva + bytes.len() <= size
            && unsafe { std::slice::from_raw_parts((base + rva) as *const u8, bytes.len()) } == bytes
    };
    let sites = || {
        let hooks: [(&[Site], usize); 3] = [
            (&THROTTLE_SITES, throttle as *const () as usize),
            (&COUPLINGS_SITES, couplings as *const () as usize),
            (&ALONG_SITES, along as *const () as usize),
        ];
        hooks.into_iter().flat_map(|(sites, hook)| sites.iter().map(move |&(rva, call)| (rva, call, hook)))
    };
    if STEP + 4 > size
        || !CODE.iter().all(|&(rva, bytes)| same(rva, bytes))
        || !sites().all(|(rva, call, _)| same(rva, &call))
    {
        tracing::warn!("freeze trains: other code than known; in a freeze their speeds are worked out with a step of 0");
        return;
    }
    BASE.store(base, Ordering::Release);
    for (rva, call, hook) in sites() {
        // SAFETY: a direct call whose bytes were just compared, before a thread of the title runs.
        // Each hook has the signature of what the call named, and does only that until `ON`.
        if let Err(err) = unsafe { xiaohu_loader::call_site(base + rva, &call, hook) } {
            tracing::warn!("freeze trains: title+{rva:#x} not taken, their speeds are worked out with a step of 0: {err}");
            return;
        }
    }
    ON.store(true, Ordering::Release);
    tracing::info!("freeze trains: they keep their speed while a mod holds the clock ({SWITCH})");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calls_lead_where_they_are_said_to() {
        for (sites, to) in [
            (&THROTTLE_SITES[..], THROTTLE),
            (&COUPLINGS_SITES[..], COUPLINGS),
            (&ALONG_SITES[..], ALONG),
        ] {
            for &(site, call) in sites {
                assert_eq!(call[0], 0xE8);
                let way = i32::from_le_bytes(call[1..].try_into().unwrap());
                assert_eq!((site + 5).wrapping_add_signed(way as isize), to, "{site:#x}");
            }
        }
        // Both tasks read the step that stands at 0.
        for i in [1, 3] {
            let (rva, bytes) = CODE[i];
            let way = i32::from_le_bytes(bytes[4..8].try_into().unwrap());
            assert_eq!((rva + 8).wrapping_add_signed(way as isize), STEP);
        }
    }

    #[test]
    fn they_are_left_out_at_a_step_of_nothing_alone() {
        assert!(stands(true, 0.0) && stands(true, -0.0));
        for step in [1.0 / 3000.0, 0.25 / 60.0, 1.0 / 30.0, f32::NAN] {
            assert!(!stands(true, step), "{step}");
        }
        assert!(!stands(false, 0.0));
    }

    /// The title's own sums, with its step of 0: what the mend is for.
    #[test]
    fn a_step_of_nothing_makes_speeds_that_are_none() {
        let step = std::hint::black_box(0.0f32);
        let throttle = (12.0f32 - 12.0) / step;
        let coupling = 0.02f32 * (1.0 / step);
        assert!(throttle.is_nan() && coupling.is_infinite());
        // The way left is never shorter than the next piece of track.
        for speed in [throttle, coupling, -coupling + coupling] {
            let mut left = speed * 0.0042;
            for _ in 0..1000 {
                assert!(!matches!(left.partial_cmp(&6.0), Some(std::cmp::Ordering::Less)));
                left -= 6.0;
            }
            assert!(!is_speed(speed));
        }
        for speed in [0.0, -3.5, 40.0, 200.0] {
            assert!(is_speed(speed));
        }
    }

    #[test]
    fn a_wagon_without_a_speed_begins_from_nothing() {
        let mut wagon = [0xFFu8; 0x1F0];
        // SAFETY: the places lie in the buffer.
        unsafe { stop(wagon.as_mut_ptr()) };
        for (at, &byte) in wagon.iter().enumerate() {
            let speed = SPEEDS.iter().any(|&s| (s..s + 4).contains(&at));
            assert_eq!(byte, if speed { 0 } else { 0xFF }, "{at:#x}");
        }
    }
}
