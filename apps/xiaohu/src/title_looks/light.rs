//! `light`: after a change of the picture's settings the title's light cache is cleared.
//!
//! When the render size or a setting changes while playing, the title makes the images of its light cache again
//! (`+0x57097C0`), with what their memory held before, and asks for them to be cleared by a mark
//! (`+0x6B4DED8`). The next frame makes that mark anew before anybody looks at it, out of one thing alone:
//! whether a loading screen was there in the frame before and is not in this one (`+0x22CCDE` to `+0x22CCF2`;
//! `+0x6B4DED9` is the frame before). So the request is lost, and surfaces keep light that never was.
//!
//! The cache asks through the other mark now, as if a loading screen had just gone.

use xiaohu_loader::DetourError;

use super::{Mend, Site};

pub(super) const MEND: Mend = Mend {
    name: "light",
    does: "the light cache is cleared after a change of the picture's settings",
    sites: &SITES,
    place,
};

const ASKS: usize = 0x570_97D1;
/// `mov byte [+0x6B4DED8], 1`.
const ASKS_CODE: [u8; 7] = [0xC6, 0x05, 0x00, 0x47, 0x44, 0x01, 0x01];
/// `mov byte [+0x6B4DED9], 1`.
const ASKS_OURS: [u8; 7] = [0xC6, 0x05, 0x01, 0x47, 0x44, 0x01, 0x01];

#[rustfmt::skip]
static SITES: [Site; 4] = [
    (0x22_CCDE, &[0x38, 0x1D, 0xF5, 0x11, 0x92, 0x06]), // cmp [+0x6B4DED9], bl
    // setne al; xor dil, 1; and dil, al; mov eax, edi; mov [+0x6B4DED8], dil
    (0x22_CCE6, &[
        0x0F, 0x95, 0xC0, 0x40, 0x80, 0xF7, 0x01, 0x40, 0x20, 0xC7, 0x89, 0xF8, 0x40, 0x88, 0x3D, 0xDF, 0x11, 0x92, 0x06,
    ]),
    (0x22_D167, &[0x88, 0x1D]), // mov [+0x6B4DED9], bl
    (ASKS, &ASKS_CODE),
];

/// # Safety
/// [`Mend::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    // SAFETY: one whole instruction for another, just compared: a mark beside the one it set.
    unsafe { xiaohu_loader::patch(base + ASKS, &ASKS_CODE, &ASKS_OURS) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_is_the_one_the_next_frame_compares() {
        let named = |at: usize, code: &[u8], disp: usize, len: usize| {
            at + len + u32::from_le_bytes(code[disp..disp + 4].try_into().unwrap()) as usize
        };
        let (at, compares) = SITES[0];
        assert_eq!(named(at, compares, 2, 6), named(ASKS, &ASKS_OURS, 2, 7));
        let (at, makes) = SITES[1];
        assert_eq!(named(at, makes, 15, 19), named(ASKS, &ASKS_CODE, 2, 7));
    }

    /// `+0x22CCDE` to `+0x22CCF2`: whether a frame clears, from the mark of the one before.
    #[test]
    fn a_frame_clears_when_asked_and_once() {
        let clears = |before: bool, loading: bool| (before != loading) && !loading;
        // A loading screen goes; a change of the settings; and the frame after, whose mark is its own.
        assert!(clears(true, false) && !clears(false, false));
        // During a loading screen nothing is cleared, and at its end once.
        assert!(!clears(true, true) && !clears(false, true));
    }
}
