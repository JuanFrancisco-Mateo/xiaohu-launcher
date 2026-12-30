//! Trees go over from their flat picture to the real tree more slowly: only with `XIAOHU_NATIVE_TREE_FADE=1`.
//!
//! **What is seen.** Far away a tree is a flat picture. Coming nearer, picture and tree are mixed dot by dot over a few metres,
//! and in a fast car these are over in a quarter of a second: the trees beside the road jump.
//!
//! **What the title does.** Where it writes what a thing needs to be drawn (`+0x35A3B80`), it puts the length of that mix in: two
//! kinds of things (6 and 27) have one of their own at `+0x334`, all others 5 m ([`FIVE`]).
//!
//! **What this does.** For those two kinds it is their own and 5 m more. (Tequila, who found the place, writes 10 m there whatever
//! the thing's own is, which can be shorter than before.) While both are drawn a tree costs twice, so a wood costs a little more.

use xiaohu_native_loader::DetourError;

use super::{Mend, Site};

pub(super) const MEND: Mend = Mend {
    switch: "XIAOHU_NATIVE_TREE_FADE",
    by_itself: false,
    does: "trees go over from their flat picture to the real one within 5 m more",
    sites: &SITES,
    place,
};

/// Where the length is chosen, the thing's kind in `eax`. It is entered at its first byte alone, and what follows needs `xmm0` of it only.
const CHOICE: usize = 0x35A_40CE;
#[rustfmt::skip]
const CHOICE_CODE: [u8; 29] = [
    0x83, 0xF8, 0x06,                                     // cmp eax, 6
    0x74, 0x05,                                           // je to its own
    0x83, 0xF8, 0x1B,                                     // cmp eax, 27
    0x75, 0x0B,                                           // jne to the 5 m
    0xC4, 0xC1, 0x7A, 0x10, 0x87, 0x34, 0x03, 0x00, 0x00, // vmovss xmm0, [r15+334h]
    0xEB, 0x08,                                           // jmp to the end
    0xC5, 0xFA, 0x10, 0x05, 0xD9, 0x61, 0xBB, 0x02,       // vmovss xmm0, [5 m]
];
/// The title's 5.0 that the last line reads.
const FIVE: usize = 0x615_A2C4;
static SITES: [Site; 3] = [
    // movzx eax, byte [r15+138h]: the kind, just before.
    (0x35A_40C6, &[0x41, 0x0F, 0xB6, 0x87, 0x38, 0x01, 0x00, 0x00]),
    (CHOICE, &CHOICE_CODE),
    (FIVE, &[0x00, 0x00, 0xA0, 0x40]),
];
#[rustfmt::skip]
const LONGER: [u8; 29] = [
    0xC5, 0xFA, 0x10, 0x05, 0xEE, 0x61, 0xBB, 0x02,       // vmovss xmm0, [5 m]
    0x83, 0xF8, 0x06,                                     // cmp eax, 6
    0x74, 0x05,                                           // je to the sum
    0x83, 0xF8, 0x1B,                                     // cmp eax, 27
    0x75, 0x09,                                           // jne to the end
    0xC4, 0xC1, 0x7A, 0x58, 0x87, 0x34, 0x03, 0x00, 0x00, // vaddss xmm0, xmm0, [r15+334h]
    0x66, 0x90,                                           // nop
];

/// # Safety
/// [`Mend::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    // SAFETY: by contract; as many bytes for as many, whole instructions for whole ones, and `eax` stays as it was.
    unsafe { xiaohu_native_loader::patch(base.wrapping_add(CHOICE), &CHOICE_CODE, &LONGER) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to(code: &[u8], ends: usize) -> usize {
        (CHOICE + ends).wrapping_add_signed(i32::from_le_bytes(code[ends - 4..ends].try_into().unwrap()) as isize)
    }

    #[test]
    fn both_read_the_titles_five_metres() {
        assert_eq!(to(&CHOICE_CODE, 29), FIVE);
        assert_eq!(to(&LONGER, 8), FIVE);
    }

    #[test]
    fn its_jumps_go_to_the_sum_and_to_the_end() {
        // (A short jump counts from its own end.)
        assert_eq!((LONGER[11], 13 + usize::from(LONGER[12])), (0x74, 18));
        assert_eq!((LONGER[16], 18 + usize::from(LONGER[17])), (0x75, 27));
        // The sum reads what the title read: the same place, `vaddss` for `vmovss`.
        assert_eq!((LONGER[21], CHOICE_CODE[13]), (0x58, 0x10));
        assert_eq!((&LONGER[18..21], &LONGER[22..27]), (&CHOICE_CODE[10..13], &CHOICE_CODE[14..19]));
    }

    #[test]
    fn it_is_only_there_if_asked_for() {
        assert!(!MEND.by_itself);
    }
}
