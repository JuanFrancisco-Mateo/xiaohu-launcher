//! Room for the things of the world that are there in full. Far away a thing is
//! a short entry of its map; coming nearer it is made in full, in a pool the
//! title makes once at its start for 1,500. Nothing asks for room there: at the
//! next take from an empty pool the title stops itself (0x80000003 at
//! +0x515566B). A crowded place with a longer draw distance or more traffic can
//! bring that about.
//!
//! The one call that makes it is given twice the count. All that hangs on the
//! count is made from it there or read from the pool: the records of 0x730
//! bytes, the list of the free ones, the table beside it (+0x5BB1017), and the
//! lists of those who go over all of it (+0x134EE00 takes 20 bytes of stack for
//! each place). An index has 17 bits, and the two highest are marks.
//!
//! The finding is in `CREDITS.md`. Read again in the title here; the code is
//! our own.

use xiaohu_loader::callhook::Regs;

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const SWITCH: &str = "XIAOHU_OBJECT_ROOM";
const SWITCH_ALIAS: &str = "VICTORY_OBJECT_ROOM";

/// The call that makes the pool, `maker(pool, count: u32, size: u32)`, with
/// the size of a record just before it.
const MADE: usize = 0x5BB_1122;
const MAKER: usize = 0x16C_BE00;
const SIZE_AT: usize = 0x5BB_1114;
const SIZE_CODE: [u8; 6] = [0x41, 0xB8, 0x30, 0x07, 0x00, 0x00]; // mov r8d, 730h
/// The take that stops the title: cmp eax, 1FFFEh; je to its int3.
const TAKE: usize = 0x515_536D;
const TAKE_CODE: [u8; 11] = [0x3D, 0xFE, 0xFF, 0x01, 0x00, 0x0F, 0x84, 0xF3, 0x02, 0x00, 0x00];

/// How many there are now, at least.
const PLACES: u32 = 3_000;

/// The count the pool is made with where the title asks for `asked`. One that
/// is larger already is the title's own business, and none stays none.
fn room(asked: u32) -> u32 {
    if asked == 0 { 0 } else { asked.max(PLACES) }
}

/// Before the maker runs, with its registers: RDX is the count, R8 the size
/// of a record, both u32.
unsafe extern "C" fn making(regs: *mut Regs) {
    // SAFETY: the thunk's saved registers, ours until it goes on.
    let regs = unsafe { &mut *regs };
    let asked = regs.rdx as u32;
    let given = room(asked);
    if given == asked {
        tracing::info!("things of the world: the title's pool keeps its count of {asked}");
        return;
    }
    regs.rdx = u64::from(given);
    let more = u64::from(given - asked) * u64::from(regs.r8 as u32);
    tracing::info!(
        "things of the world: the title's pool holds {given} instead of {asked} ({} KB more, {SWITCH}=0 leaves it)",
        more >> 10
    );
}

/// Has the pool made with more room where the image (BLAKE3 `blake3_hex` at
/// `base`) is the retail build.
///
/// # Safety
/// `base` is the mapped title image, never unmapped; no title thread runs yet.
pub(crate) unsafe fn install(blake3_hex: &str, base: usize) {
    if xiaohu_core::switch::asked_either(SWITCH, SWITCH_ALIAS) == Some(false) {
        tracing::info!("things of the world: the title's pool as the title makes it ({SWITCH})");
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        tracing::info!("things of the world: not for this build (1.0.2.1 only), the title's pool stays as it is");
        return;
    }
    for (at, code) in [(SIZE_AT, &SIZE_CODE[..]), (TAKE, &TAKE_CODE[..])] {
        // SAFETY: inside the retail image, by its hash.
        if unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) != code } {
            tracing::warn!("things of the world: title+{at:#x} is not the code expected, the pool stays as it is");
            return;
        }
    }
    // SAFETY: by contract; the call is compared with the maker's address first.
    if let Err(e) = unsafe { xiaohu_loader::callhook::redirect_call(base + MADE, base + MAKER, making) } {
        tracing::warn!("things of the world: the title's pool stays as it is: {e:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::{MADE, MAKER, PLACES, SIZE_AT, SIZE_CODE, TAKE, TAKE_CODE, making, room};
    use xiaohu_loader::callhook::Regs;

    #[test]
    fn a_smaller_count_is_raised_and_no_count_is_lowered() {
        for asked in [1, 1_500, 2_999] {
            assert_eq!(room(asked), PLACES);
        }
        for kept in [0, PLACES, 4_000, u32::MAX] {
            assert_eq!(room(kept), kept);
        }
        // An index has 17 bits: 0x1FFFF is nothing, 0x1FFFE ends the list of the free ones.
        const { assert!(PLACES < 0x1_FFFE) };
    }

    /// The registers of the title's call: the count is changed, all of its
    /// register, and nothing else.
    #[test]
    fn the_maker_is_given_the_larger_count() {
        let mut regs =
            Regs { r11: 1, r10: 2, r9: 3, r8: 0x730, rdx: 0xAB_0000_05DC, rcx: 5, rax: 6, flags: 7, ret: 8 };
        // SAFETY: registers of the test's own.
        unsafe { making(&mut regs) };
        assert_eq!(regs.rdx, u64::from(PLACES));
        assert_eq!((regs.r11, regs.r10, regs.r9, regs.r8), (1, 2, 3, 0x730));
        assert_eq!((regs.rcx, regs.rax, regs.flags, regs.ret), (5, 6, 7, 8));
    }

    #[test]
    fn the_places_are_those_of_the_titles_bytes() {
        // E8 D9 AC B1 FB at +0x5BB1122.
        assert!(xiaohu_loader::callhook::is_call_to(&[0xE8, 0xD9, 0xAC, 0xB1, 0xFB], MADE, MAKER));
        assert!(SIZE_AT + SIZE_CODE.len() <= MADE);
        // The jump of a take from an empty pool ends where the crash reports say.
        let by = i32::from_le_bytes(TAKE_CODE[7..].try_into().unwrap());
        assert_eq!((TAKE + TAKE_CODE.len()).wrapping_add_signed(by as isize), 0x515_566B);
    }
}
