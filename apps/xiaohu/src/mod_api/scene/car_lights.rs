//! The lights of recorded vehicles: which of them burn, brakes and blinkers too.
//!
//! Until 27 Dec 2026 a recording kept one byte of the `vehiclelights` record, which is 0 also for a
//! car whose lights burn, and the replay took a 0 for "lights off" and forced them off: at night
//! every car of a 3D replay was dark.
//!
//! What the title knows of a vehicle's lights (`[C]` = read in the code of retail 1.0.2.1):
//! - `[C]` the light component is column `0x1c` (`0x4e9dbe0`). `[lights + 0x20]` has one bit for
//!   each group of lights that burns, which bit says `0x6bee0(hash of the group)`: the title asks
//!   it so itself (`0x6bd00` -> `0x4ec39f0`), sets it at `0x6ccaf` and clears it at `0x6cd89`.
//!   `[lights + 0x28]` marks the groups somebody holds as they are (`0x6cc1d`); it was read here
//!   at first and is 0 for every car, so the takes of 3.9.0 say of all cars that nothing burns.
//! - `[C]` `0x19b8910(lights, bits)` lights a vehicle up again from 17 bits, one for each of 17
//!   groups in an order of its own ([`GROUPS`]); it also sets `[lights + 0x61] |= 2`: lights without
//!   an engine that runs (`0x6bd80`).
//! - `[C]` `0x19b8e40(lights, hash*, 4, on, 0, 0, nobody)` asks for one group to be on or off.
//!   `SET_VEHICLE_LIGHTS` does just that with two of them (`0x58e0240`).
//! - `[C]` the group of bit 6 burns while the brakes are pressed (`0x4ec18fc`, `0x4ec1f37`).
//!
//! So the recording keeps those 17 bits, in the number that is a person's outfit and that no
//! vehicle has, and the replay asks for whatever differs, tick by tick, until it is so.
//!
//! `XIAOHU_EDITOR_CAR_LIGHTS=0`: as before, dark.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, Ordering};

use super::{anims, appearance, natives};

const VEH_COL_LIGHTS: u32 = 0x1C;
const LIGHTS_ENTITY_OFF: usize = 0x08;
const LIGHTS_BURN_OFF: usize = 0x20;
const LIGHTS_STATE_OFF: usize = 0x61;
const WITHOUT_ENGINE: u8 = 2;

const FN_BIT_OF_GROUP: usize = 0x0006_BEE0;
const FN_ASK_FOR_GROUP: usize = 0x019B_8E40;
#[rustfmt::skip]
const CODE: [(usize, [u8; 16]); 2] = [
    (FN_BIT_OF_GROUP, [0x56, 0x44, 0x8B, 0x0D, 0x28, 0xF6, 0x5C, 0x07, 0xB8, 0x40, 0x00, 0x00, 0x00, 0x45, 0x85, 0xC9]),
    (FN_ASK_FOR_GROUP, [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xB8]),
];
/// Where the image keeps the hash of each group, in the order of the bits of `0x19b8910`, and the
/// hash itself.
const GROUPS: [(usize, u32); 17] = [
    (0x0654_4B88, 0x557D_F5F6),
    (0x0666_D4A0, 0x115B_320F),
    (0x0654_4B90, 0x6AD8_E078),
    (0x0670_0B84, 0xE91D_4563),
    (0x066C_EA30, 0xF9C8_D7FC),
    (0x0670_0B80, 0x4549_7C0D),
    (0x0670_0B7C, 0x6D5B_C0DC),
    (0x0670_0B8C, 0xE3A0_BAC9),
    (0x066C_EA34, 0x3EDD_8F5C),
    (0x0670_0B88, 0xC6A2_C4F2),
    (0x0670_0B78, 0xBD3F_844B),
    (0x0654_4BA4, 0x4033_CB99),
    (0x0654_4B98, 0xC933_E605),
    (0x0654_4B9C, 0x9A7E_C23C),
    (0x066C_EA00, 0x5D24_F2B3),
    (0x0654_4B94, 0x82C2_0DEF),
    (0x0654_4BA8, 0x3A6B_40DB),
];
/// In a recording: the bits below are what burnt. Without it nothing is known. (Bit 31 was this
/// mark in 3.9.0, whose bits are all 0: taken at its word every car of such a take would be dark.)
pub const KNOWN: u32 = 1 << 30;
/// As a script asks (`SET_VEHICLE_LIGHTS`).
const AS_A_SCRIPT: u8 = 4;
/// Ticks the title gets to do what it was asked for.
const PATIENCE: u8 = 4;

static ON: LazyLock<bool> = LazyLock::new(|| {
    !matches!(
        std::env::var("XIAOHU_EDITOR_CAR_LIGHTS").as_deref().map(str::trim),
        Ok("0" | "off" | "OFF" | "false" | "FALSE")
    )
});
static TOLD: AtomicU32 = AtomicU32::new(0);
static ASKED: AtomicU32 = AtomicU32::new(0);
static DONE: AtomicU32 = AtomicU32::new(0);

pub fn is_on() -> bool {
    *ON
}

/// The code this is written for, looked at once.
unsafe fn is_known(base: usize) -> bool {
    static SAME: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SAME.get_or_init(|| {
        let same = CODE
            .iter()
            .all(|&(at, code)| unsafe { ((base + at) as *const [u8; 16]).read_unaligned() } == code)
            && GROUPS.iter().all(|&(at, hash)| unsafe { natives::read_u32(base + at) } == hash);
        tracing::info!(same, "scene-lights: which lights of a vehicle burn is recorded and played");
        same
    })
}

/// The bit of each group in `[lights + 0x20]`, as soon as the title has its table; a group this
/// title's data does not know has none.
unsafe fn bits(base: usize) -> Option<[Option<u8>; 17]> {
    static FOUND: std::sync::OnceLock<[Option<u8>; 17]> = std::sync::OnceLock::new();
    if let Some(found) = FOUND.get() {
        return Some(*found);
    }
    type BitOf = unsafe extern "system" fn(u32) -> u32;
    let bit_of: BitOf = unsafe { std::mem::transmute(base + FN_BIT_OF_GROUP) };
    let found = GROUPS.map(|(_, hash)| u8::try_from(unsafe { bit_of(hash) }).ok().filter(|&b| b < 64));
    if found.iter().all(Option::is_none) {
        return None;
    }
    tracing::info!(groups = ?found, "scene-lights: the title's bits for its groups of lights");
    Some(*FOUND.get_or_init(|| found))
}

unsafe fn component(base: usize, ent: usize) -> Option<usize> {
    if !unsafe { is_known(base) } {
        return None;
    }
    unsafe { appearance::lookup_veh_component(base, ent, VEH_COL_LIGHTS, 0xD0) }
        .filter(|&c| (unsafe { natives::read_u64(c + LIGHTS_ENTITY_OFF) }) as usize & !15 == ent)
}

fn pack(burn: u64, bits: &[Option<u8>; 17]) -> u32 {
    bits.iter().enumerate().fold(KNOWN, |all, (i, bit)| {
        all | u32::from(bit.is_some_and(|b| burn >> b & 1 != 0)) << i
    })
}

/// Which groups of lights of the vehicle `ent` burn, for a recording; 0: not known.
///
/// # Safety
/// Script thread, retail 1.0.2.1 at `base`; `ent` is a vehicle of now.
pub unsafe fn burning(base: usize, ent: usize) -> u32 {
    if !*ON {
        return 0;
    }
    let Some(lights) = (unsafe { component(base, ent) }) else {
        return 0;
    };
    let Some(bits) = (unsafe { bits(base) }) else {
        return 0;
    };
    pack(unsafe { natives::read_u64(lights + LIGHTS_BURN_OFF) }, &bits)
}

/// Nobody is told when a light is on (three pointers of a callback the title takes along).
#[repr(C, align(16))]
struct Nobody([u64; 14]);

/// What one vehicle was asked for last.
#[derive(Clone, Copy, Debug, Default)]
pub struct Asked {
    wait: u8,
    /// How often in a row it did not do it.
    in_vain: u8,
}

impl Asked {
    /// The lights of the vehicle `ent` are to be as `recorded` says.
    ///
    /// # Safety
    /// Script thread, GC mutator held, retail 1.0.2.1 at `base`; `ent` is a vehicle of ours of now.
    pub unsafe fn step(&mut self, base: usize, ent: usize, recorded: u32) {
        if !*ON || recorded & KNOWN == 0 || !anims::is_available() {
            return;
        }
        if self.wait > 0 {
            self.wait -= 1;
            return;
        }
        let Some(lights) = (unsafe { component(base, ent) }) else {
            return;
        };
        let Some(bits) = (unsafe { bits(base) }) else {
            return;
        };
        let now = pack(unsafe { natives::read_u64(lights + LIGHTS_BURN_OFF) }, &bits);
        let differs = (now ^ recorded) & !KNOWN;
        if differs == 0 {
            if self.in_vain > 0 {
                self.in_vain = 0;
                DONE.fetch_add(1, Ordering::Relaxed);
            }
            return;
        }
        // The title's own thoughts of this vehicle go on; one that wins every time is let win.
        self.in_vain = self.in_vain.saturating_add(1);
        self.wait = if self.in_vain < 20 { PATIENCE } else { 60 };
        let asked = ASKED.fetch_add(1, Ordering::Relaxed);
        if asked < 4 || asked % 2_000 == 0 {
            let told = TOLD.fetch_add(1, Ordering::Relaxed);
            if told < 12 {
                tracing::info!(
                    burn = format_args!("{:#07x}", now & !KNOWN),
                    recorded = format_args!("{:#07x}", recorded & !KNOWN),
                    asked,
                    done = DONE.load(Ordering::Relaxed),
                    "scene-lights: a recorded vehicle's lights are put right"
                );
            }
        }
        type Ask = unsafe extern "system" fn(usize, usize, u8, u8, u32, u32, *const Nobody);
        let ask: Ask = unsafe { std::mem::transmute(base + FN_ASK_FOR_GROUP) };
        let nobody = Nobody([0; 14]);
        let _title = unsafe { anims::LiveTitle::new(base) };
        if recorded & !KNOWN != 0 {
            unsafe { *((lights + LIGHTS_STATE_OFF) as *mut u8) |= WITHOUT_ENGINE };
        }
        for (i, &(hash, _)) in GROUPS.iter().enumerate() {
            if differs >> i & 1 != 0 {
                let on = (recorded >> i & 1) as u8;
                unsafe { ask(lights, base + hash, AS_A_SCRIPT, on, 0, 0, &nobody) };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_take_of_3_9_0_darkens_no_car() {
        assert_eq!((1u32 << 31) & KNOWN, 0, "its mark counts as: not known");
        assert_eq!(KNOWN & 0x1_FFFF, 0, "the mark is none of the 17 groups");
    }

    #[test]
    fn what_burns_is_told_in_the_titles_order() {
        let mut bits = [None; 17];
        bits[0] = Some(5);
        bits[6] = Some(63);
        bits[16] = Some(0);
        assert_eq!(pack(0, &bits), KNOWN);
        assert_eq!(pack(1 << 63 | 1 << 4, &bits), KNOWN | 1 << 6);
        assert_eq!(pack(1 | 1 << 5, &bits), KNOWN | 1 | 1 << 16);
        assert_eq!(pack(u64::MAX, &bits), KNOWN | 1 | 1 << 6 | 1 << 16);
    }
}
