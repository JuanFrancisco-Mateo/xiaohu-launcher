//! Mistakes of the title's own that end nothing but show, or make it slow to answer. Each has a switch of its own
//! ([`Mend::switch`]). Every one compares all the code it goes by first and changes nothing when a byte differs; the game starts
//! without it then.
//!
//! - `script_rate`: without a limit for the frame rate scripts are told 1,000 frames a second, and wait too long.
//! - `first_move` (asked for): a thing just made counts as flown in from the middle of the map, and its shadow is dots.
//! - `hair_sun`: hair with the sun behind it glows through and through at the light quality the title starts with.
//! - `far_corners`: flowers and other small things near the player are gone for single frames, with the camera still too.
//! - `water_glass`: windows are black when they are seen from under water.
//! - `phone_light` (asked for): the eye forgets the dark or the light it had got used to when the phone is opened.
//!
//! The findings are in `CREDITS.md`. Each was read again in the title here; the code is our own.

mod far_corners;
mod first_move;
mod hair_sun;
mod phone_light;
mod script_rate;
mod water_glass;

use xiaohu_native_loader::DetourError;

/// Code of the title's that a mend relies on or changes, and where it stands.
type Site = (usize, &'static [u8]);

struct Mend {
    switch: &'static str,
    /// In unless the switch says no; else only if it says yes.
    by_itself: bool,
    /// For the log.
    does: &'static str,
    sites: &'static [Site],
    /// Changes the title.
    ///
    /// # Safety
    /// The image is mapped at the address given for good, every site was just compared in it, and none of the title's code
    /// runs yet.
    place: unsafe fn(usize) -> Result<(), DetourError>,
}

const MENDS: &[Mend] = &[
    script_rate::MEND,
    first_move::MEND,
    hair_sun::MEND,
    far_corners::MEND,
    water_glass::MEND,
    phone_light::MEND,
];

/// Puts in what is wanted. A line in the log for each.
///
/// # Safety
/// `base` is the mapped title image of the build known here ([`crate::title::BUILD`]), never unmapped; no title thread runs yet.
pub(super) unsafe fn install(base: usize) {
    for mend in MENDS {
        let Mend { switch, does, .. } = mend;
        let wanted = if mend.by_itself { !super::title_ends::left_out(switch) } else { xiaohu_native_core::switch::on(switch) };
        if !wanted {
            tracing::info!("the engine: left as the title has it: {does} ({switch})");
            continue;
        }
        // SAFETY: inside the code of the retail image, by its hash.
        if let Some(at) = unsafe { other_code(base, mend.sites) } {
            tracing::warn!("the engine: title+{at:#x} is not the code expected, so it is not so that {does}");
            continue;
        }
        // SAFETY: the sites were just compared; no title thread runs yet, by contract.
        match unsafe { (mend.place)(base) } {
            Ok(()) => tracing::info!("the engine: {does} ({switch}=0: as the title has it)"),
            Err(e) => tracing::warn!("the engine: it is not so that {does}: {e}"),
        }
    }
}

/// The first of `sites` whose code is another in the image at `base`.
///
/// # Safety
/// The image is mapped at `base` and holds every site.
unsafe fn other_code(base: usize, sites: &[Site]) -> Option<usize> {
    let is = |&&(at, code): &&Site| {
        // SAFETY: inside the image, by contract.
        unsafe { std::slice::from_raw_parts(base.wrapping_add(at) as *const u8, code.len()) == code }
    };
    sites.iter().find(|site| !is(site)).map(|site| site.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_has_a_switch_of_its_own_and_code_to_compare() {
        for (n, mend) in MENDS.iter().enumerate() {
            assert!(mend.switch.starts_with("XIAOHU_NATIVE_") && !mend.sites.is_empty() && mend.sites.iter().all(|site| !site.1.is_empty()));
            assert!(MENDS[..n].iter().all(|other| other.switch != mend.switch));
        }
    }

    #[test]
    fn one_other_byte_anywhere_leaves_the_title_alone() {
        static SITES: [Site; 2] = [(2, &[7, 8]), (9, &[5])];
        let mut image = [0u8; 16];
        image[2..4].copy_from_slice(&[7, 8]);
        image[9] = 5;
        // SAFETY: this test's own memory, which holds both.
        let other = |image: &[u8; 16]| unsafe { other_code(image.as_ptr() as usize, &SITES) };
        assert_eq!(other(&image), None);
        image[9] = 6;
        assert_eq!(other(&image), Some(9));
        image[3] = 0;
        assert_eq!(other(&image), Some(2));
    }
}
