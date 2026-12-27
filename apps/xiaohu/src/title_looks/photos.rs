//! `photos`: a photo taken with the phone is copied when its white flash is gone.
//!
//! The title lays a white flash over the phone camera's picture, which fades with time, in about 0.2 seconds.
//! Right behind it, in the same function, it copies the photo out of that picture (`+0x17C1B25` calls
//! `+0x28C04D0`), and when the photo is due it counts in frames from the press. At 30 frames a second the flash is
//! gone by then. At 60 it is not, and the photo keeps a white veil.
//!
//! The copy waits now while a photo is due and the flash drawn in this frame can still be seen, half a second
//! at most. The photo stays due meanwhile: only the copy itself moves that on.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use xiaohu_loader::DetourError;

use super::{Mend, Site};

pub(super) const MEND: Mend = Mend {
    name: "photos",
    does: "a photo with the phone is taken when its flash has faded",
    sites: &SITES,
    place,
};

/// `fn(out, the flash's colour, a factor)`: makes what the flash is drawn with. The call behind which the photo
/// is copied, on the same thread.
const FLASH: usize = 0x28E_D270;
const FLASH_CALL: usize = 0x17C_1AC9;
const FLASH_CALL_CODE: [u8; 5] = [0xE8, 0xA2, 0xB7, 0x12, 0x01];
/// `fn(the picture)`: copies the photo, if one is due, and has it saved.
const COPY: usize = 0x28C_04D0;
const COPY_CALL: usize = 0x17C_1B25;
const COPY_CALL_CODE: [u8; 5] = [0xE8, 0xA6, 0xE9, 0x0F, 0x01];
/// What the photo is at; [`DUE`]: to be copied by the next call.
const PHOTO: usize = 0x78D_545C;
const DUE: u32 = 2;

/// About one level of 255.
const FADED: f32 = 0.004;
const LONGEST: Duration = Duration::from_millis(500);

#[rustfmt::skip]
static SITES: [Site; 6] = [
    (0x17C_1AA2, &[0xC5, 0xF8, 0x28, 0x87, 0xE0, 0x0F, 0x01, 0x00]), // vmovaps xmm0, [the colour]
    (0x17C_1AC5, &[0xC5, 0xF8, 0x29, 0x02]), // vmovaps [rdx], xmm0
    (FLASH_CALL, &FLASH_CALL_CODE),
    (COPY_CALL, &COPY_CALL_CODE),
    (FLASH, &[0xC5, 0xF8, 0x28, 0x02, 0xC4, 0xE3, 0x79, 0x21, 0xC2, 0x30, 0xC5, 0xF8, 0x29, 0x01, 0xC3]),
    (0x262_7810, &[0x83, 0x3D, 0x45, 0xDC, 0x2A, 0x05, 0x02, 0x0F, 0x94, 0xC0, 0xC3]), // is one due
];

static BASE: AtomicUsize = AtomicUsize::new(0);
/// The bits of the flash's alpha in this frame.
static ALPHA: AtomicU32 = AtomicU32::new(0);
/// Since when the copy waits.
static SINCE: Mutex<Option<Instant>> = Mutex::new(None);

extern "system" fn flash(out: *mut u8, colour: *const [f32; 4], factor: f32) -> usize {
    // SAFETY: the function this stands in for, with its arguments; the colour is its caller's.
    unsafe {
        ALPHA.store((*colour)[3].to_bits(), Relaxed);
        std::mem::transmute::<usize, extern "system" fn(*mut u8, *const [f32; 4], f32) -> usize>(
            BASE.load(Relaxed) + FLASH,
        )(out, colour, factor)
    }
}

/// Whether the copy is left out in this frame, `now`.
fn waits(photo: u32, alpha: f32, since: &mut Option<Instant>, now: Instant) -> bool {
    if photo != DUE || alpha.is_nan() || alpha <= FADED {
        *since = None;
        return false;
    }
    let since = *since.get_or_insert(now);
    now.saturating_duration_since(since) < LONGEST
}

extern "system" fn copy(picture: usize) -> usize {
    let base = BASE.load(Relaxed);
    // SAFETY: a number of the title's data that its own function reads at the same moment.
    let photo = unsafe { ((base + PHOTO) as *const u32).read_volatile() };
    if photo == DUE {
        let mut since = SINCE.lock().unwrap_or_else(|e| e.into_inner());
        if waits(photo, f32::from_bits(ALPHA.load(Relaxed)), &mut since, Instant::now()) {
            return 0;
        }
        *since = None;
    }
    // SAFETY: the function this stands in for, with its argument.
    unsafe { std::mem::transmute::<usize, extern "system" fn(usize) -> usize>(base + COPY)(picture) }
}

/// # Safety
/// [`Mend::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    BASE.store(base, Relaxed);
    // SAFETY: two direct calls, just compared, of functions with the signatures of ours. The first alone
    // changes nothing.
    unsafe {
        xiaohu_loader::call_site(base + FLASH_CALL, &FLASH_CALL_CODE, flash as *const () as usize)?;
        xiaohu_loader::call_site(base + COPY_CALL, &COPY_CALL_CODE, copy as *const () as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calls_are_of_the_functions_named() {
        let to = |at: usize, call: [u8; 5]| {
            (at + 5).wrapping_add_signed(i32::from_le_bytes(call[1..].try_into().unwrap()) as isize)
        };
        assert_eq!(to(FLASH_CALL, FLASH_CALL_CODE), FLASH);
        assert_eq!(to(COPY_CALL, COPY_CALL_CODE), COPY);
        let (at, code) = SITES[5];
        assert_eq!(at + 7 + u32::from_le_bytes(code[2..6].try_into().unwrap()) as usize, PHOTO);
        assert_eq!(u32::from(code[6]), DUE);
    }

    #[test]
    fn a_photo_waits_for_its_flash_and_not_for_good() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut since = None;
        // 60 frames a second: due after 133 ms, faded at 200.
        assert!(!waits(1, 0.5, &mut since, at(0)));
        assert!(waits(DUE, 0.17, &mut since, at(133)));
        assert!(waits(DUE, 0.05, &mut since, at(180)));
        assert!(!waits(DUE, 0.004, &mut since, at(201)));
        assert_eq!(since, None);
        // A flash that stays.
        assert!(waits(DUE, 0.5, &mut since, at(1000)));
        assert!(!waits(DUE, 0.5, &mut since, at(1500)));
        assert!(!waits(DUE, f32::NAN, &mut since, at(1501)));
    }
}
