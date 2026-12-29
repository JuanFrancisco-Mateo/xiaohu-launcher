//! The game's clock goes by how long a frame took, however short it was: on with `XIAOHU_NATIVE_REAL_GAME_TIME=1` or
//! `XIAOHU_NATIVE_OVER_60=1`. (Classic has the same, on by itself, as `XIAOHU_REAL_GAME_TIME`.)
//!
//! The title steps its timers by a frame's real length, but never by less than one frame of its limit (`max(real, 1 / limit)`,
//! `+0x222605A`). On a console no frame is shorter than that. Here one that follows a late one is, to be in step again: at a limit
//! of 120 a frame of 12 ms and one of 4.7 ms after it move the game on by 20.3 ms in 16.7. The least is nought now, at the timers
//! and at the one that goes on while the game is paused (`+0x2226854`). The title's highest step of 1/15 s stays, and so does the
//! 1/3000 s it never goes below where it divides.

use xiaohu_native_loader::DetourError;

use super::{Mend, Site};

pub(super) const MEND: Mend = Mend {
    switch: "XIAOHU_NATIVE_REAL_GAME_TIME",
    by_itself: false,
    does: "the game's time goes by how long a frame took, also below the limit's own length",
    sites: &SITES,
    place,
};

/// `vmovss xmm4, [the least step]` in the timers' step.
const LEAST: (usize, [u8; 8]) = (0x222_605A, [0xC5, 0xFA, 0x10, 0x25, 0xE2, 0x37, 0x62, 0x04]);
/// `vxorps xmm4, xmm4, xmm4`, and nothing. It leaves the flags alone.
const NONE: [u8; 8] = [0xC5, 0xD8, 0x57, 0xE4, 0x90, 0x90, 0x90, 0x90];
/// `vmovss xmm1, [the least step]` for the timer that goes on in a pause.
const LEAST_PAUSED: (usize, [u8; 8]) = (0x222_6854, [0xC5, 0xFA, 0x10, 0x0D, 0xE8, 0x2F, 0x62, 0x04]);
/// `vxorps xmm1, xmm1, xmm1`, and nothing.
const NONE_PAUSED: [u8; 8] = [0xC5, 0xF0, 0x57, 0xC9, 0x90, 0x90, 0x90, 0x90];

static SITES: [Site; 3] = [
    // cmp byte [whether there is a least step], 0
    (0x222_604D, &[0x80, 0x3D, 0x6C, 0xDC, 0x22, 0x05, 0x00]),
    (LEAST.0, &LEAST.1),
    (LEAST_PAUSED.0, &LEAST_PAUSED.1),
];

/// # Safety
/// [`Mend::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    let (at, paused) = (base.wrapping_add(LEAST.0), base.wrapping_add(LEAST_PAUSED.0));
    // SAFETY: whole instructions, just compared, that nothing runs yet; what takes their place writes the same register alone.
    unsafe {
        xiaohu_native_loader::patch(at, &LEAST.1, &NONE)?;
        xiaohu_native_loader::patch(paused, &LEAST_PAUSED.1, &NONE_PAUSED).inspect_err(|_| {
            // (Both or neither.)
            let _ = xiaohu_native_loader::patch(at, &NONE, &LEAST.1);
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the title keeps the least step: one over the limit.
    const LEAST_STEP: usize = 0x684_9844;

    #[test]
    fn both_reads_are_of_the_least_step() {
        for (at, code) in [LEAST, LEAST_PAUSED] {
            let away = i32::from_le_bytes(code[4..].try_into().unwrap());
            assert_eq!((at + code.len()).wrapping_add_signed(away as isize), LEAST_STEP);
        }
        assert!(!MEND.by_itself);
    }

    /// `max(real, least)` as the title has it, with the title's read before it and with ours.
    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn a_short_frame_counts_as_long_as_it_was() {
        use crate::engine::title_ends::tests::Image;
        if !std::arch::is_x86_feature_detected!("avx") {
            return;
        }
        // vmaxss xmm0, xmm0, xmm4; ret, and the same with xmm1.
        let after = [0xC5u8, 0xFA, 0x5F, 0xC4, 0xC3];
        let after_paused = [0xC5u8, 0xFA, 0x5F, 0xC1, 0xC3];
        let image = Image::of(
            &[],
            &[(LEAST.0, &LEAST.1[..]), (LEAST.0 + 8, &after[..]), (LEAST_PAUSED.0, &LEAST_PAUSED.1[..]), (LEAST_PAUSED.0 + 8, &after_paused[..])],
        );
        // SAFETY: the two instructions stand there, and nothing runs them now.
        unsafe { place(image.base) }.expect("placed");
        for at in [LEAST.0, LEAST_PAUSED.0] {
            // SAFETY: the code just put together: it takes a number and gives one.
            let step = unsafe { std::mem::transmute::<usize, extern "system" fn(f32) -> f32>(image.at(at)) };
            for real in [0.0047, 1.0 / 144.0, 1.0 / 30.0] {
                assert_eq!(step(real), real);
            }
        }
        // SAFETY: as above; it is not the title's code any more, and stays as it is.
        assert!(unsafe { place(image.base) }.is_err());
    }
}
