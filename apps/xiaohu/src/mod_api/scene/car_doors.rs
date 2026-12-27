//! The doors of recorded vehicles stand as far open as they did.
//!
//! A recording knows how far each door was open, but the replay only told the title "open" from a
//! half on and "shut" below: a door that somebody opens jumped from shut to wide open.
//!
//! The title (`[C]` = read in the code of retail 1.0.2.1): the doors are column 15, `[doors + 0x24]`
//! records of 0xc0 bytes at `[doors + 0x30]`, `+0x60` which door it is, `+0x08` its state with how far
//! it is open at `+0x08` and "gone" in bit 0 of `+0x18`. Opening at once is (`0x5d2e20`):
//! `0x5d2e80(door)` lets go of the lock, `0x5d4210(door, 1.0)` sets how far, `0x5d2e60(door)` has the
//! skeleton follow, unless `[door + 0x18] == 1`. Here the same with the recorded number, and again
//! whenever the title has moved the door meanwhile.
//!
//! `XIAOHU_EDITOR_CAR_DOORS`: 0 (default until it has been seen) = they jump, 1 = on.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, Ordering};

use xiaohu_core::mod_api::{APPEAR_FLAG_HAS_DOORS, EntityAppearance};

use super::{anims, appearance, natives};

const VEH_COL_DOORS: u32 = 15;
const DOORS_ENTITY_OFF: usize = 0x08;
const DOORS_COUNT_OFF: usize = 0x24;
const DOORS_LIST_OFF: usize = 0x30;
const DOOR_BYTES: usize = 0xC0;
const DOOR_STATE_OFF: usize = 0x08;
const DOOR_KIND_OFF: usize = 0x18;
const DOOR_FLAGS_OFF: usize = 0x58;
const DOOR_NUMBER_OFF: usize = 0x60;
/// `[C]` `0x19b84c5`: the title leaves such a door alone.
const DOOR_LEFT_ALONE: u32 = 0x4_0000;
const STATE_OPEN_OFF: usize = 0x08;
const STATE_FLAGS_OFF: usize = 0x18;
const STATE_GONE: u8 = 1;

const FN_UNLOCK: usize = 0x005D_2E80;
const FN_SET_OPEN: usize = 0x005D_4210;
const FN_FOLLOW: usize = 0x005D_2E60;
#[rustfmt::skip]
const CODE: [(usize, [u8; 16]); 3] = [
    (FN_UNLOCK, [0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE, 0x48, 0x8B, 0x49, 0x08, 0xF6, 0x41, 0x18, 0x01]),
    (FN_SET_OPEN, [0x56, 0x48, 0x83, 0xEC, 0x30, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x20, 0xC7, 0x41, 0x48, 0x00, 0x00]),
    (FN_FOLLOW, [0x8B, 0x41, 0x58, 0x0F, 0xBA, 0xE0, 0x11, 0x72, 0x08, 0x0D, 0x00, 0x00, 0x01, 0x00, 0x89, 0x41]),
];
/// Less open than this is shut, and a difference smaller than this is none.
const SHUT: f32 = 0.01;
const NEAR: f32 = 0.004;

static ON: LazyLock<bool> = LazyLock::new(|| {
    matches!(
        std::env::var("XIAOHU_EDITOR_CAR_DOORS").as_deref().map(str::trim),
        Ok("1" | "on" | "ON" | "true" | "TRUE")
    )
});
static SET_ALL: AtomicU32 = AtomicU32::new(0);

pub fn is_on() -> bool {
    *ON
}

unsafe fn is_known(base: usize) -> bool {
    static SAME: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SAME.get_or_init(|| {
        let same = CODE
            .iter()
            .all(|&(at, code)| unsafe { ((base + at) as *const [u8; 16]).read_unaligned() } == code);
        tracing::info!(same, "scene-doors: the doors of recorded vehicles stand as far open as they did");
        same
    })
}

/// What a door that stands at `now` needs to stand at `wanted`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Need {
    Nothing,
    Shut,
    Open(f32),
}

fn need(now: f32, wanted: f32) -> Need {
    if !now.is_finite() || !wanted.is_finite() {
        Need::Nothing
    } else if wanted < SHUT {
        if now < SHUT { Need::Nothing } else { Need::Shut }
    } else if (now - wanted).abs() < NEAR {
        Need::Nothing
    } else {
        Need::Open(wanted.min(1.0))
    }
}

/// The doors of the vehicle `ent` are to stand as `worn` says.
///
/// # Safety
/// Script thread, GC mutator held, retail 1.0.2.1 at `base`; `ent`, `handle` are a vehicle of ours of
/// now.
pub unsafe fn step(base: usize, handle: natives::EntityHandle, ent: usize, worn: &EntityAppearance) {
    if !*ON
        || worn.appear_flags & APPEAR_FLAG_HAS_DOORS == 0
        || !anims::is_available()
        || !unsafe { is_known(base) }
    {
        return;
    }
    let Some(doors) = (unsafe { appearance::lookup_veh_component(base, ent, VEH_COL_DOORS, 0x38) })
        .filter(|&c| (unsafe { natives::read_u64(c + DOORS_ENTITY_OFF) }) as usize & !15 == ent)
    else {
        return;
    };
    let count = unsafe { natives::read_u32(doors + DOORS_COUNT_OFF) } as usize;
    let list = unsafe { natives::read_u64(doors + DOORS_LIST_OFF) } as usize;
    if !(1..=64).contains(&count) || !natives::plausible_ptr(list) {
        return;
    }
    for door in (0..count).map(|i| list + i * DOOR_BYTES) {
        let number = unsafe { natives::read_u32(door + DOOR_NUMBER_OFF) } as usize;
        if number >= appearance::MAX_DOORS || worn.door_present_mask >> number & 1 == 0 {
            continue;
        }
        let state = unsafe { natives::read_u64(door + DOOR_STATE_OFF) } as usize;
        if !natives::plausible_ptr(state)
            || unsafe { natives::read_u8(state + STATE_FLAGS_OFF) } & STATE_GONE != 0
            || unsafe { natives::read_u32(door + DOOR_FLAGS_OFF) } & DOOR_LEFT_ALONE != 0
        {
            continue;
        }
        let now = f32::from_bits(unsafe { natives::read_u32(state + STATE_OPEN_OFF) });
        let need = need(now, worn.door_open_ratios[number]);
        match need {
            Need::Nothing => continue,
            Need::Shut => unsafe {
                natives::call_native(
                    base,
                    natives::NATIVE_SET_VEHICLE_DOOR_SHUT,
                    &[handle[0], handle[1], number as u64, 1],
                    0,
                );
            },
            Need::Open(far) => {
                type Door = unsafe extern "system" fn(usize);
                type SetOpen = unsafe extern "system" fn(usize, f32);
                let _title = unsafe { anims::LiveTitle::new(base) };
                unsafe {
                    if now < SHUT {
                        std::mem::transmute::<usize, Door>(base + FN_UNLOCK)(door);
                    }
                    std::mem::transmute::<usize, SetOpen>(base + FN_SET_OPEN)(door, far);
                    if natives::read_u32(door + DOOR_KIND_OFF) != 1 {
                        std::mem::transmute::<usize, Door>(base + FN_FOLLOW)(door);
                    }
                }
            }
        }
        let set = SET_ALL.fetch_add(1, Ordering::Relaxed);
        if set < 6 || set % 1_000 == 0 && set < 5_000 {
            let after = f32::from_bits(unsafe { natives::read_u32(state + STATE_OPEN_OFF) });
            tracing::info!(number, now, ?need, after, set, "scene-doors: a door is put where it stood");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_door_is_moved_only_when_it_stands_elsewhere() {
        assert_eq!(need(0.0, 0.0), Need::Nothing);
        assert_eq!(need(0.005, 0.0), Need::Nothing);
        assert_eq!(need(0.4, 0.0), Need::Shut);
        assert_eq!(need(0.0, 0.31), Need::Open(0.31));
        assert_eq!(need(0.312, 0.31), Need::Nothing);
        assert_eq!(need(1.0, 0.97), Need::Open(0.97));
        assert_eq!(need(f32::NAN, 0.5), Need::Nothing);
    }
}
