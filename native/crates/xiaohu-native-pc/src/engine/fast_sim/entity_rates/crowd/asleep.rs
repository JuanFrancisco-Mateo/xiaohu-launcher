use super::{FIGHT_UNSEEN, Manager, SLOTS, gentle, read};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

const NEAR: f32 = 25.0;
const MIDDLE: f32 = 60.0;
const FAR: f32 = 120.0;
const NEAR_SECONDS: f32 = 0.2;
const MIDDLE_SECONDS: f32 = 0.4;
const FAR_SECONDS: f32 = 0.8;
const LONGEST: u32 = 100;
const AHEAD: usize = 128;

static WAKE: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
static LOAD: [AtomicU32; AHEAD] = [const { AtomicU32::new(0) }; AHEAD];
static LAST: AtomicU32 = AtomicU32::new(0);
/// The least often the title itself moves anybody (a float; 0: not looked at yet).
static TITLES: AtomicU32 = AtomicU32::new(0);

const _: () = assert!(LONGEST < AHEAD as u32);

/// Whoever is asleep moves so often at the least, with a little to spare: a script that waits for a moment in what somebody far away does looks for one that is
/// longer than that.
fn slowest(gentle: bool) -> f32 {
    0.9 / if gentle { NEAR_SECONDS } else { FAR_SECONDS }
}

fn load(frame: u32) -> &'static AtomicU32 {
    &LOAD[frame as usize % AHEAD]
}

pub(super) unsafe fn begin(manager: *mut Manager, frame: u32) -> bool {
    let last = LAST.swap(frame, Ordering::Relaxed);
    for past in 0..frame.wrapping_sub(last).min(AHEAD as u32) {
        load(last.wrapping_add(past)).store(0, Ordering::Relaxed);
    }
    unsafe {
        let (hertz, slowest) = ((*manager).slowest, slowest(gentle()));
        if !(hertz > 0.0 && hertz <= 60.0) {
            return false;
        }
        if hertz > slowest {
            TITLES.store(hertz.to_bits(), Ordering::Relaxed);
        }
        (*manager).slowest = hertz.min(slowest);
    }
    true
}

/// Gives the title its own number back.
pub(super) unsafe fn restore(manager: *mut Manager) {
    let titles = TITLES.load(Ordering::Relaxed);
    if titles != 0 {
        unsafe { (*manager).slowest = f32::from_bits(titles) };
    }
}

/// Whether [`keep`] had this one asleep. From now on it has not.
pub(super) fn wakes(id: u32) -> bool {
    let slot = &WAKE[id as usize % SLOTS];
    let slept = (slot.load(Ordering::Relaxed) >> 32) as u32 == id && id != 0;
    if slept {
        slot.store(0, Ordering::Relaxed);
    }
    slept
}

fn next(frame: u32, frames: u32) -> u32 {
    let wait = (frames - frames / 4..=frames)
        .min_by_key(|&wait| {
            let load = load(frame.wrapping_add(wait)).load(Ordering::Relaxed);
            (load, frames - wait)
        })
        .unwrap();
    load(frame.wrapping_add(wait)).fetch_add(1, Ordering::Relaxed);
    wait
}

pub(super) fn rest(apart: f32, fights: bool, gentle: bool) -> Option<f32> {
    let within = |metres: f32| apart <= metres * metres;
    match fights {
        true if within(FIGHT_UNSEEN) => None,
        true => Some(NEAR_SECONDS),
        false if within(NEAR) => None,
        false if gentle => Some(NEAR_SECONDS),
        false if within(MIDDLE) => Some(NEAR_SECONDS),
        false if within(FAR) => Some(MIDDLE_SECONDS),
        false => Some(FAR_SECONDS),
    }
}

pub(super) unsafe fn keep(rate: *mut u8, id: u32, frame: u32, seconds: f32, step: f32) {
    let frames = (seconds / step).clamp(1.0, LONGEST as f32) as u32;
    let slot = &WAKE[id as usize % SLOTS];
    let held = slot.load(Ordering::Relaxed);
    let waited: f32 = unsafe { read(rate, 0x10c) };
    let left = if waited + step > 1.0 / slowest(gentle()) {
        0
    } else if (held >> 32) as u32 == id {
        (held as u32).wrapping_sub(frame) as i32
    } else {
        i32::from(unsafe { read::<u8>(rate, 0x116) })
    }
    .clamp(0, frames as i32) as u32;
    let wait = if left == 0 { next(frame, frames) } else { left };
    slot.store(
        u64::from(id) << 32 | u64::from(frame.wrapping_add(wait)),
        Ordering::Relaxed,
    );
    unsafe { rate.add(0x116).write(left as u8) };
}

#[cfg(test)]
mod tests {
    use super::{NEAR_SECONDS, Ordering, SLOTS, WAKE, rest, slowest, wakes};

    #[test]
    fn whoever_slept_is_woken_once_and_nobody_else_is() {
        let id = 0x6_0007u32;
        WAKE[id as usize % SLOTS].store(u64::from(id) << 32 | 99, Ordering::Relaxed);
        assert!(!wakes(id + SLOTS as u32), "another one in the same place");
        assert_eq!([wakes(id), wakes(id)], [true, false]);
    }

    #[test]
    fn gently_nobody_sleeps_longer_than_a_fifth_of_a_second() {
        for metres in [25.1f32, 60.1, 120.1, 900.0] {
            assert_eq!([false, true].map(|fights| rest(metres * metres, fights, true)), [if metres > 25.0 { Some(NEAR_SECONDS) } else { None }, if metres > 50.0 { Some(NEAR_SECONDS) } else { None }]);
        }
        assert_eq!(rest(24.0 * 24.0, false, true), None);
        // (The title's own limit has to let six frames of 30 a second pass, and not twice as many.)
        assert!(1.0 / slowest(true) > 6.0 / 30.0 && 1.0 / slowest(true) < 12.0 / 30.0 && slowest(false) < slowest(true));
    }

    #[test]
    fn unseen_combatants_stay_active_longer() {
        let wait = |metres: f32, fights| rest(metres * metres, fights, false);
        assert_eq!(wait(25.0, false), None);
        assert_eq!(wait(25.1, false), Some(0.2));
        assert_eq!(wait(60.0, false), Some(0.2));
        assert_eq!(wait(60.1, false), Some(0.4));
        assert_eq!(wait(120.0, false), Some(0.4));
        assert_eq!(wait(120.1, false), Some(0.8));
        assert_eq!(wait(50.0, true), None);
        assert_eq!(wait(120.1, true), Some(0.2));
    }
}
