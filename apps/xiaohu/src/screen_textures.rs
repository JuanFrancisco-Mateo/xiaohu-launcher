//! `XIAOHU_TEXTURES_FOR_SCREEN=1` (alias `VICTORY_TEXTURES_FOR_SCREEN`), title build 1.0.2.1 only, off by
//! default: two numbers the title's texture streaming reads are ours from the start on. What they are and
//! when they are the title's own again is in `xiaohu_gpu::finer_textures`.
//!
//! - [`FACTOR`]: once a frame the title takes 1 for the factor by which textures are to be finer than the
//!   picture it draws asks for. (Its other way, `exp2(-mip bias)`, is there and no quality of its texture
//!   streaming takes it.) It is squared right after ([`KEPT`]) and multiplied into the scale that the
//!   distances of the levels are made of ([`USED`]).
//! - [`SPEED`]: a texture that would become finer is held back once the player is faster than a number of
//!   the title's. The number has other readers, so it stays, and only this comparison reads ours.
//!
//! Both instructions stay what they are; only the place they read is another. Off, not one byte changes.
//! The finds are another project's (`CREDITS.md`, GPL-3.0-or-later).

use std::sync::atomic::AtomicU32;

use xiaohu_loader::DetourError;

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const SWITCH: &str = "XIAOHU_TEXTURES_FOR_SCREEN";
const SWITCH_ALIAS: &str = "VICTORY_TEXTURES_FOR_SCREEN";

/// An instruction of eight bytes that ends in the way to the number it reads.
type Reads = [u8; 8];

/// `vmovss xmm0, [1.0]`.
const FACTOR: usize = 0xB1_8F8C;
const FACTOR_CODE: Reads = [0xC5, 0xFA, 0x10, 0x05, 0x44, 0xDF, 0x4A, 0x05];
/// `vucomiss xmm0, [the speed]`.
const SPEED: usize = 0x4FC_AB68;
const SPEED_CODE: Reads = [0xC5, 0xF8, 0x2E, 0x05, 0xC0, 0xCC, 0x90, 0x04];
/// Where the title keeps that speed, in metres a second; it writes it at its start.
const ITS_SPEED: usize = 0x98D_7830;

/// The factor is kept and squared: `vmovss [s], xmm0; vmulss xmm0, xmm0, xmm0; vmovss [s2], xmm0`.
const KEPT: usize = 0xB1_8FB5;
/// `vmulss xmm0, xmm0, [s2]`: into the scale of a view.
const USED: usize = 0x77_0C6D;
/// What stands round the two: another build, or another change there, and nothing is done.
#[rustfmt::skip]
static ROUND: [(usize, &[u8]); 6] = [
    (0xB1_8F83, &[0x80, 0x3D, 0x66, 0xF8, 0x60, 0x06, 0x00, 0x74, 0x0A]), // is the title's own way on? else:
    (0xB1_8F94, &[0xEB, 0x17]),                                           // to KEPT
    (KEPT, &[0xC5, 0xFA, 0x11, 0x05, 0x7F, 0xF8, 0x60, 0x06, 0xC5, 0xFA, 0x59, 0xC0, 0xC5, 0xFA, 0x11, 0x05, 0x77, 0xF8, 0x60, 0x06]),
    (USED, &[0xC5, 0xFA, 0x59, 0x05, 0xCB, 0x7B, 0x9B, 0x06]),
    (0x4FC_AB50, &[
        0x38, 0xD1, 0x77, 0x03, 0x89, 0xC8, 0xC3,       // not finer than it is: as asked
        0x80, 0x3D, 0xBF, 0xCC, 0x90, 0x04, 0x01, 0x75, 0xF4,
        0xC5, 0xFA, 0x10, 0x05, 0xA8, 0xCC, 0x90, 0x04, // the player's speed
    ]),
    (0x4FC_AB70, &[0x72, 0xE2, 0x4D, 0x85, 0xC0]),      // slower: as asked
];

/// `code`, which stands at `at`, with the way to `number`; `None` where that is out of its reach.
fn aimed(code: &Reads, at: usize, number: usize) -> Option<Reads> {
    let way = i32::try_from(number as i64 - (at + code.len()) as i64).ok()?;
    let mut new = *code;
    new[4..].copy_from_slice(&way.to_le_bytes());
    Some(new)
}

/// Has both instructions read ours, or neither.
///
/// # Safety
/// Both places are mapped code that nothing runs yet; each number is four readable bytes for good.
unsafe fn aim(places: [(usize, &Reads, usize); 2]) -> Result<(), DetourError> {
    let [a, b] = places;
    let new = |(at, code, number): (usize, &Reads, usize)| aimed(code, at, number).ok_or(DetourError::Reach(at));
    let (new_a, new_b) = (new(a)?, new(b)?);
    // SAFETY: by contract; the loader compares the bytes, and an instruction of the same length and kind takes their place.
    unsafe {
        xiaohu_loader::patch(a.0, a.1, &new_a)?;
        if let Err(e) = xiaohu_loader::patch(b.0, b.1, &new_b) {
            if let Err(kept) = xiaohu_loader::patch(a.0, &new_a, a.1) {
                // Harmless: our number is the title's own 1 and nobody changes it.
                tracing::warn!("textures for the screen: title+{FACTOR:#x} not put back: {kept}");
            }
            return Err(e);
        }
    }
    Ok(())
}

/// Puts the numbers in, if the switch asks for it and the image (BLAKE3 `blake3_hex` at `base`) is the retail
/// build. One line in the log where it is asked for.
///
/// # Safety
/// `base` is the mapped title image, never unmapped; no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    if !xiaohu_core::switch::asked_either(SWITCH, SWITCH_ALIAS).unwrap_or(xiaohu_core::menu_defaults::SCREEN_TEXTURES) {
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        tracing::info!("textures for the screen: not for this build (1.0.2.1 only), nothing changed");
        return;
    }
    for (at, code) in ROUND.into_iter().chain([(FACTOR, &FACTOR_CODE[..]), (SPEED, &SPEED_CODE[..])]) {
        // SAFETY: inside the retail image, by its hash.
        if unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) } != code {
            tracing::warn!("textures for the screen: title+{at:#x} is not the code expected, nothing changed");
            return;
        }
    }
    let numbers = match xiaohu_loader::near_data(base + FACTOR, 8) {
        Ok(numbers) => numbers,
        Err(e) => {
            tracing::warn!("textures for the screen: nothing changed: {e}");
            return;
        }
    };
    // SAFETY: eight bytes of ours for good, which nobody else has yet, on a page's start; and four of the title's data.
    let [factor, speed, its_speed] =
        [numbers, numbers + 4, base + ITS_SPEED].map(|at| unsafe { &*(at as *const AtomicU32) });
    let relaxed = std::sync::atomic::Ordering::Relaxed;
    factor.store(1.0f32.to_bits(), relaxed);
    speed.store(its_speed.load(relaxed), relaxed);
    // SAFETY: compared above, and nothing runs yet, by contract.
    match unsafe { aim([(base + FACTOR, &FACTOR_CODE, numbers), (base + SPEED, &SPEED_CODE, numbers + 4)]) } {
        Ok(()) => {
            xiaohu_gpu::finer_textures::placed(factor, speed, its_speed);
            tracing::info!("textures for the screen: on ({SWITCH}), as far as the card has room for them");
        }
        Err(e) => tracing::warn!("textures for the screen: nothing changed: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number_of(code: &Reads, at: usize) -> usize {
        let way = i32::from_le_bytes(code[4..].try_into().unwrap());
        (at + 8).wrapping_add_signed(way as isize)
    }

    /// The two instructions read what this module says they do.
    #[test]
    fn the_numbers_are_the_titles_one_and_its_speed() {
        // (The title's 1.0, as its bytes in the image say.)
        assert_eq!(number_of(&FACTOR_CODE, FACTOR), 0x5FC_6ED8);
        assert_eq!(number_of(&SPEED_CODE, SPEED), ITS_SPEED);
        assert_eq!(ITS_SPEED % 4, 0);
        // KEPT writes s and s2 side by side, and USED reads s2.
        let kept = ROUND.iter().find(|(at, _)| *at == KEPT).unwrap().1;
        let s2 = number_of(kept[12..].try_into().unwrap(), KEPT + 12);
        assert_eq!(number_of(kept[..8].try_into().unwrap(), KEPT) + 4, s2);
        let used = ROUND.iter().find(|(at, _)| *at == USED).unwrap().1;
        assert_eq!(number_of(used.try_into().unwrap(), USED), s2);
        // The jump behind the 1 goes to where it is kept (behind the comparison of 8 bytes).
        assert_eq!(0xB1_8F94 + 2 + 0x17, 0xB1_8FAD);
    }

    #[test]
    fn an_instruction_keeps_its_kind_and_reads_our_number() {
        for (code, at) in [(FACTOR_CODE, 0x1_4000_0000 + FACTOR), (SPEED_CODE, 0x1_4000_0000 + SPEED)] {
            for number in [0x1_3FF0_0000, 0x1_4D00_0004] {
                let new = aimed(&code, at, number).unwrap();
                assert_eq!(new[..4], code[..4]);
                assert_eq!(number_of(&new, at), number);
            }
            assert_eq!(aimed(&code, at, at + (3 << 30)), None, "out of reach");
        }
    }

    /// On a page of the test's own: both or neither.
    #[cfg(windows)]
    #[test]
    fn both_read_ours_or_neither() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        // SAFETY: a page of the test's own, which nobody runs.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
            assert_ne!(page, 0);
            let read = |at: usize| (at as *const Reads).read_volatile();
            let (a, b, numbers) = (page, page + 16, page + 64);
            (a as *mut Reads).write(FACTOR_CODE);
            (b as *mut Reads).write([0; 8]);
            let both = [(a, &FACTOR_CODE, numbers), (b, &SPEED_CODE, numbers + 4)];
            assert!(aim(both).is_err(), "the second is another instruction");
            assert_eq!((read(a), read(b)), (FACTOR_CODE, [0; 8]), "the first is as it was");
            (b as *mut Reads).write(SPEED_CODE);
            aim(both).unwrap();
            assert_eq!((number_of(&read(a), a), number_of(&read(b), b)), (numbers, numbers + 4));
            assert!(aim(both).is_err(), "they are others now");
            VirtualFree(page as *mut _, 0, MEM_RELEASE);
        }
    }
}
