//! What the title leaves out of ray-traced reflections to save time, or has wrong there, put right where
//! a few bytes of its code do it, build 1.0.2.1 only: `XIAOHU_REFLECTED` (alias `VICTORY_REFLECTED`), off
//! by default. `1` is all of it, names with commas between them only those ([`FIXES`]).
//!
//! - `lamps`: most lamps are black in reflections, and signals stand still or show all three lights.
//! - `wheels`: the wheels of cars behind the camera do not turn, the car slides.
//! - `people`: people the picture does not see get a new pose every fifth frame and the crudest model.
//! - `shells`: houses one can enter are black while their inside is loaded.
//! - `cranes`: cranes stand still.
//!
//! None of it changes a shader or needs a cache made again. All of it is more work for the title: poses,
//! wheels, models and structures of things that only a mirror shows.
//!
//! The places and the bytes in [`LAMPS`] to [`CRANES`] are taken over from another project, whose name and
//! licence (GPL-3.0-or-later) are in `CREDITS.md`. Each was compared with the retail image and read there.
//! The rest of this file is our own.

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const SWITCH: &str = "XIAOHU_REFLECTED";
const SWITCH_ALIAS: &str = "VICTORY_REFLECTED";

/// Where, the title's bytes, ours: whole instructions, as many bytes.
type Patch = (usize, &'static [u8], &'static [u8]);

#[rustfmt::skip]
static LAMPS: [Patch; 3] = [
    // A lamp has a place in the table of lights, or none: 0x7FFFxxxx, for which the title looks for 0xFFFFxxxx.
    (0x2A_4BE9, &[0x81, 0xFF, 0x00, 0x00, 0xFF, 0xFF], &[0x81, 0xFF, 0x00, 0x00, 0xFF, 0x7F]),
    // How near a lamp is kept up to date where the picture does not see it, in metres: 1, now 300.
    (0x203_4103, &[0xBA, 0x01, 0x00, 0x00, 0x00], &[0xBA, 0x2C, 0x01, 0x00, 0x00]),
    // Lamps without one attribute were kept from the rays as they are put in the world.
    (0x26_3F93, &[0x80, 0xA6, 0x98, 0x00, 0x00, 0x00, 0x7F], &[0x0F, 0x1F, 0x80, 0x00, 0x00, 0x00, 0x00]),
];
#[rustfmt::skip]
static WHEELS: [Patch; 2] = [
    // The third condition of the job for a wheel's turning (does the picture see it) is not counted.
    (0x3D8_5DC9, &[0x41, 0x89, 0x8F, 0x98, 0x00, 0x00, 0x00], &[0x0F, 0x1F, 0x80, 0x00, 0x00, 0x00, 0x00]),
    // Room for a car's bones is made whether or not the picture has seen it.
    (0x3D1_5D59, &[0x44, 0x08, 0xE0], &[0xB0, 0x01, 0x90]),
];
#[rustfmt::skip]
static PEOPLE: [Patch; 5] = [
    // `test esi, 0FBh`, who sees a person: 4 is the rays.
    (0x14_11E0, &[0xF7, 0xC6, 0xFB, 0x00, 0x00, 0x00], &[0xF7, 0xC6, 0xFF, 0x00, 0x00, 0x00]),
    // The model asked for was the one they hold, now the one their distance wants.
    (0x329_B580, &[0x8A, 0x4E, 0x08, 0x88, 0x88, 0xA6, 0x00, 0x00, 0x00, 0x80, 0x88, 0xE2, 0x00, 0x00, 0x00, 0x10], &[0x48, 0x83, 0xE8, 0x80, 0x8A, 0x48, 0x1A, 0x88, 0x48, 0x26, 0x80, 0x48, 0x62, 0x10, 0x90, 0x90]),
    // `setne cl` and `je`: for those with the crudest model too.
    (0x329_B465, &[0x0F, 0x95, 0xC1], &[0xB1, 0x01, 0x90]),
    (0x329_B47B, &[0x74, 0x4C], &[0x90, 0x90]),
    // What the camera or the sun's shadows see is brought up to date every frame, now what the rays see too.
    (0x4F2_AC43, &[
        0x41, 0xBB, 0x08, 0x00, 0x00, 0x00, 0xC4, 0x41, 0x28, 0x57, 0xD2, 0x4C, 0x89, 0x6C, 0x24, 0x50,
        0x48, 0x89, 0x7C, 0x24, 0x30, 0x48, 0x89, 0x74, 0x24, 0x28, 0x48, 0x89, 0x44, 0x24, 0x58, 0x4C,
        0x09, 0xF8, 0x48, 0x89, 0x44, 0x24, 0x38,
    ], &[
        0x45, 0x8D, 0x5E, 0x08, 0xC5, 0x48, 0x57, 0xD6, 0x4C, 0x89, 0x6C, 0x24, 0x50, 0x48, 0x89, 0x7C,
        0x24, 0x30, 0x48, 0x89, 0x74, 0x24, 0x28, 0x48, 0x89, 0x44, 0x24, 0x58, 0x4C, 0x09, 0xF8, 0x48,
        0x09, 0xF8, 0x48, 0x89, 0x44, 0x24, 0x38,
    ]),
];
#[rustfmt::skip]
static SHELLS: [Patch; 1] = [
    // A shell belongs to the outdoors for rays, as while its inside is not loaded.
    (0x3_9D2B, &[
        0x0F, 0xB7, 0x87, 0x30, 0x01, 0x00, 0x00, 0x25, 0xFF, 0x1F, 0x00, 0x00, 0x89, 0x46, 0x34, 0x48,
        0xC7, 0x46, 0x38, 0xFF, 0xFF, 0xFF, 0xFF, 0xC7, 0x46, 0x40, 0xFF, 0xFF, 0xFF, 0xFF, 0xC7, 0x46,
        0x30, 0x00, 0x00, 0x00, 0x00, 0x48, 0xC7, 0x46, 0x0C, 0x00, 0x00, 0x00, 0x00, 0xB8, 0x03, 0x01,
        0x00, 0x00, 0x0F, 0xB7, 0x4B, 0x32, 0xC4, 0xE2, 0x78, 0xF7, 0x87, 0x24, 0x01, 0x00, 0x00, 0xC4,
        0xE2, 0x68, 0xF7, 0xC9, 0x8D, 0x04, 0x48, 0x89, 0x46, 0x28,
    ], &[
        0x0F, 0xB7, 0x87, 0x30, 0x01, 0x00, 0x00, 0x31, 0xC9, 0xBA, 0xFF, 0x1F, 0x00, 0x00, 0x21, 0xD0,
        0x66, 0x39, 0x8F, 0xE2, 0x00, 0x00, 0x00, 0x75, 0x08, 0x39, 0xD0, 0x75, 0x04, 0x31, 0xC0, 0x89,
        0x0E, 0x89, 0x46, 0x34, 0x48, 0x83, 0xCA, 0xFF, 0x48, 0x89, 0x56, 0x38, 0x89, 0x56, 0x40, 0x89,
        0x4E, 0x30, 0x48, 0x89, 0x4E, 0x0C, 0x0F, 0xBA, 0x63, 0x30, 0x1E, 0x11, 0xC9, 0x0F, 0xBA, 0xA7,
        0x24, 0x01, 0x00, 0x00, 0x03, 0x11, 0xC9, 0x89, 0x4E, 0x28,
    ]),
];
#[rustfmt::skip]
static CRANES: [Patch; 3] = [
    // Does anybody see it: the picture, now the rays too.
    (0x20E_82B0, &[0x83, 0xE2, 0x01], &[0x83, 0xE2, 0x05]),
    // Does a thing keep still: on to the rest below.
    (0x556_F7B9, &[0x8B, 0x81, 0xB4, 0x00, 0x00, 0x00, 0xC1, 0xE8, 0x1F], &[0x8B, 0x81, 0xB4, 0x00, 0x00, 0x00, 0xEB, 0x5B, 0x90]),
    // The same test, shorter; and a thing with bones and a pose of the last frame does not keep still.
    (0x556_F813, &[
        0xC5, 0xFA, 0x5C, 0xC1, 0xC4, 0xE2, 0x79, 0x18, 0x0D, 0xF0, 0x76, 0xA5, 0x00, 0xC5, 0xF8, 0x57,
        0xC9, 0xC5, 0xF2, 0x5F, 0xC0, 0xC5, 0xF0, 0x57, 0xC9, 0xC5, 0xF8, 0x2E, 0xC1, 0x0F, 0x96, 0xC0,
        0xEB, 0x8D,
    ], &[
        0xC5, 0xF8, 0x2E, 0xC1, 0x0F, 0x94, 0xC0, 0xEB, 0xA6, 0xC1, 0xE8, 0x1F, 0x48, 0x8B, 0x51, 0x28,
        0x80, 0xBA, 0x38, 0x01, 0x00, 0x00, 0x0F, 0x75, 0x96, 0x83, 0xBA, 0xCC, 0x01, 0x00, 0x00, 0xFF,
        0x74, 0x8D,
    ]),
];

struct Fix {
    name: &'static str,
    patches: &'static [Patch],
}

const FIXES: &[Fix] = &[
    Fix { name: "lamps", patches: &LAMPS },
    Fix { name: "wheels", patches: &WHEELS },
    Fix { name: "people", patches: &PEOPLE },
    Fix { name: "shells", patches: &SHELLS },
    Fix { name: "cranes", patches: &CRANES },
];

/// Whether `name` is asked for by the switch's value.
fn wanted(value: &str, name: &str) -> bool {
    let value = xiaohu_core::switch::unquoted(value.trim()).trim();
    match xiaohu_core::switch::on_off(value) {
        Some(on) => on,
        None => value.split(',').any(|word| word.trim().eq_ignore_ascii_case(name)),
    }
}

/// Writes all of `patches`, or none: with other code at one of them nothing is written, and what was
/// written before a failure gets the title's bytes back.
///
/// # Safety
/// The title's image is mapped at `base` and holds every place; no title thread runs yet.
unsafe fn put(base: usize, patches: &[Patch]) -> Result<(), String> {
    for &(rva, old, _) in patches {
        // SAFETY: inside the image, by contract.
        if unsafe { std::slice::from_raw_parts(base.wrapping_add(rva) as *const u8, old.len()) } != old {
            return Err(format!("title+{rva:#x} is not the code expected"));
        }
    }
    for (n, &(rva, old, new)) in patches.iter().enumerate() {
        // SAFETY: whole instructions for whole instructions, just compared.
        if let Err(e) = unsafe { xiaohu_loader::patch(base.wrapping_add(rva), old, new) } {
            for &(rva, old, new) in patches[..n].iter().rev() {
                // SAFETY: as above, the other way round.
                if let Err(e) = unsafe { xiaohu_loader::patch(base.wrapping_add(rva), new, old) } {
                    tracing::warn!("reflected: title+{rva:#x} is still changed: {e}");
                }
            }
            return Err(e.to_string());
        }
    }
    Ok(())
}

/// Puts in what is asked for, when the image (BLAKE3 `blake3_hex` at `base`) is the retail build. A line
/// in the log for each.
///
/// # Safety
/// `base` is the mapped title image, never unmapped; no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    let Ok(value) = std::env::var(SWITCH).or_else(|_| std::env::var(SWITCH_ALIAS)) else { return };
    let known = |word: &str| FIXES.iter().any(|fix| fix.name.eq_ignore_ascii_case(word));
    for word in crate::title_ends::unknown_words(&value, known) {
        tracing::warn!("reflected: {SWITCH} names nothing by \"{word}\"");
    }
    for fix in FIXES.iter().filter(|fix| wanted(&value, fix.name)) {
        if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
            tracing::info!("reflected: not for this build (1.0.2.1 only), nothing changed");
            return;
        }
        // SAFETY: the retail image, by its hash.
        match unsafe { put(base, fix.patches) } {
            Ok(()) => tracing::info!("reflected: {} as on the street", fix.name),
            Err(e) => tracing::warn!("reflected: {} left as the title has them: {e}", fix.name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_put_in_unasked() {
        for off in ["", "0", "off", "nothing"] {
            assert!(FIXES.iter().all(|fix| !wanted(off, fix.name)), "{off:?}");
        }
        assert!(FIXES.iter().all(|fix| wanted(" 1 ", fix.name)));
        let named: Vec<_> =
            FIXES.iter().filter(|fix| wanted("Lamps, cranes", fix.name)).map(|fix| fix.name).collect();
        assert_eq!(named, ["lamps", "cranes"]);
    }

    #[test]
    fn a_patch_is_as_long_as_what_it_replaces_and_lies_over_no_other() {
        let mut places: Vec<_> = FIXES.iter().flat_map(|fix| fix.patches).collect();
        assert!(places.iter().all(|(_, old, new)| old.len() == new.len() && old != new));
        places.sort_by_key(|patch| patch.0);
        assert!(places.windows(2).all(|two| two[0].0 + two[0].1.len() <= two[1].0));
    }

    #[test]
    fn the_jumps_of_the_cranes_meet() {
        // The first goes to the longer test, whose jumps go back to the function's end.
        let [_, (at, _, short), (below, _, long)] = &CRANES;
        let jump = |from: usize, by: u8| (from + 2).wrapping_add_signed(by as i8 as isize);
        assert_eq!(jump(at + 6, short[7]), below + 9);
        let end = 0x556_F7C2;
        for from in [7, 23, 32] {
            assert_eq!(jump(below + from, long[from + 1]), end);
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_fix_is_whole_or_not_there() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree,
        };
        const TWO: &[Patch] = &[(0, &[1, 2], &[3, 4]), (8, &[5], &[6])];
        // SAFETY: a page of this test's own.
        unsafe {
            let page =
                VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE).cast::<u8>();
            assert!(!page.is_null());
            let bytes = || (0..9).map(|n| page.add(n).read_volatile()).collect::<Vec<_>>();
            page.write(1);
            page.add(1).write(2);
            page.add(8).write(9);
            assert!(put(page as usize, TWO).is_err());
            assert_eq!(bytes(), [1, 2, 0, 0, 0, 0, 0, 0, 9]);
            page.add(8).write(5);
            put(page as usize, TWO).unwrap();
            assert_eq!(bytes(), [3, 4, 0, 0, 0, 0, 0, 0, 6]);
            VirtualFree(page.cast(), 0, MEM_RELEASE);
        }
    }
}
