//! `lookup`: a search for a thing of the world in the frame's table ends when the thing is not there.
//!
//! **What goes wrong.** The title looks an entity up in a table it makes for each frame, by a number
//! that holds how often the entity's place was used (`+0x50EB750`). The search goes from group to
//! group until it finds the number (`+0x50EB9D1`: the next group, and round again). It never looks for
//! the empty place that ends such a search; the title's other search of the same kind does
//! (`+0x56C63E1`). A number that is not in the table is looked for without end. It is not there when
//! the entity went, or its place was used again, between the frame that made the table and the work
//! of the frame behind it, as when much is loaded at once. The frame then waits for good, and the
//! title's watchdog ends the run after 30 seconds. With no table at all the search reads address 0.
//!
//! **What this does.** Behind a group without the number the search looks for an empty place, with the
//! instructions of the title's other search, and ends the function as the title does for "nothing to
//! do" (`+0x50EB910`). With no table it ends before it begins. A search that finds its number does what
//! it did.
//!
//! The finding is in `CREDITS.md`. Read again in the title here; the code is our own.

use std::sync::atomic::AtomicU64;

use xiaohu_native_loader::DetourError;

use super::{Guard, Site, jump_to};

pub(super) const GUARD: Guard = Guard {
    name: "lookup",
    ends: "a search for a thing that is gone can stand still for good",
    sites: &SITES,
    place,
};

/// Before the search: `vmovd xmm0, r11d`, with the table's address in `rdx` and its groups less one in
/// `r10d`.
const BEGINS: usize = 0x50E_B805;
const BEGINS_CODE: [u8; 5] = [0xC4, 0xC1, 0x79, 0x6E, 0xC3];
const BEGINS_NEXT: usize = 0x50E_B80A;
/// The round: the group `eax & r10d` of 144 bytes, its 16 bytes compared with the number's own.
const ROUND: usize = 0x50E_B80F;
/// Behind a group without the number: `inc eax`, `jmp` to [`ROUND`].
const NEXT_GROUP: usize = 0x50E_B9D1;
const NEXT_GROUP_CODE: [u8; 7] = [0xFF, 0xC0, 0xE9, 0x37, 0xFE, 0xFF, 0xFF];
/// The function's end. It answers nothing.
const ENDS: usize = 0x50E_B910;

#[rustfmt::skip]
static SITES: [Site; 5] = [
    Site { at: 0x50E_B7F4, code: &[0x48, 0x8B, 0x15, 0x55, 0x44, 0x68, 0x03] }, // mov rdx, [the table]
    Site { at: BEGINS, code: &[
        0xC4, 0xC1, 0x79, 0x6E, 0xC3, 0xC4, 0xE2, 0x79, 0x78, 0xC0, 0x44, 0x21, 0xD0, 0x48, 0x8D, 0x1C, 0xC0,
        0x48, 0xC1, 0xE3, 0x04, 0xC5, 0xF9, 0x74, 0x0C, 0x1A, 0xC5, 0x79, 0xD7, 0xD9, 0x45, 0x85, 0xDB,
        0x0F, 0x84, 0xA5, 0x01, 0x00, 0x00, 0x48, 0x01, 0xD3, 0x45, 0x0F, 0xB7, 0xF3, 0xF3, 0x45, 0x0F, 0xBC, 0xDE,
        0x42, 0x39, 0x4C, 0xDB, 0x10, 0x0F, 0x85, 0x83, 0x01, 0x00, 0x00,
    ] },
    Site { at: 0x50E_B9C6, code: &[
        0xC4, 0xC2, 0x08, 0xF3, 0xCE, 0x0F, 0x85, 0x62, 0xFE, 0xFF, 0xFF, 0xFF, 0xC0, 0xE9, 0x37, 0xFE, 0xFF, 0xFF,
    ] },
    Site { at: ENDS, code: &[
        0x48, 0x83, 0xC4, 0x28, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3,
    ] },
    // The title's other search: `vpsignb`, `vpmovmskb`, out if a place is empty.
    Site { at: 0x56C_63E1, code: &[0xC4, 0xE2, 0x71, 0x08, 0xC9, 0xC5, 0x79, 0xD7, 0xD1, 0x45, 0x85, 0xD2, 0x75, 0xE9] },
];

/// How many searches were ended.
static ENDED: AtomicU64 = AtomicU64::new(0);

/// What to say of `ended` searches when `told` were said last: the 1st, and each time they have doubled.
fn news(ended: u64, told: u64) -> bool {
    ended != 0 && ended >= told.saturating_mul(2)
}

/// Whoever shows the pictures, once for each. The guard is the title's own instructions and cannot say itself that it
/// ended a search, which without it is a picture that stands still for good.
pub(super) fn tell() {
    use std::sync::atomic::Ordering::Relaxed;
    static TOLD: AtomicU64 = AtomicU64::new(0);
    let ended = ENDED.load(Relaxed);
    if news(ended, TOLD.load(Relaxed)) {
        TOLD.store(ended, Relaxed);
        tracing::info!(ended, "title ends: lookup: a search for a thing that is gone was ended (said when the number has doubled)");
    }
}

/// Counts and ends the function, which takes `rbx` from the stack there.
fn way_out(base: usize) -> Vec<u8> {
    let mut code = vec![0x48, 0xBB]; // mov rbx, the count
    code.extend((ENDED.as_ptr() as u64).to_le_bytes());
    code.extend([0xF0, 0x48, 0xFF, 0x03]); // lock inc qword ptr [rbx]
    code.extend(jump_to(base.wrapping_add(ENDS)));
    code
}

/// In the place of [`NEXT_GROUP_CODE`]. `rbx`, `r11`, `r14` and `xmm1` are made anew in each round, and
/// `eax` is the group just looked through ([`ROUND`] has cut it to the table).
fn next_group(base: usize) -> Vec<u8> {
    #[rustfmt::skip]
    let mut code = vec![
        0x48, 0x8D, 0x1C, 0xC0,       // lea rbx, [rax+rax*8]
        0x48, 0xC1, 0xE3, 0x04,       // shl rbx, 4
        0xC5, 0xFA, 0x6F, 0x0C, 0x1A, // vmovdqu xmm1, [rdx+rbx]
        0xC4, 0xE2, 0x71, 0x08, 0xC9, // vpsignb xmm1, xmm1, xmm1
        0xC5, 0xF9, 0xD7, 0xD9,       // vpmovmskb ebx, xmm1
        0x85, 0xDB,                   // test ebx, ebx
        0x75, 0x10,                   // jne over the next two
        0xFF, 0xC0,                   // inc eax
    ];
    code.extend(jump_to(base.wrapping_add(ROUND)));
    code.extend(way_out(base));
    code
}

/// In the place of [`BEGINS_CODE`]: the same, unless there is no table.
fn begins(base: usize) -> Vec<u8> {
    let mut code = BEGINS_CODE.to_vec();
    #[rustfmt::skip]
    code.extend([
        0x48, 0x85, 0xD2,       // test rdx, rdx
        0x74, 0x14,             // je over the next three
        0x41, 0x83, 0xFA, 0xFF, // cmp r10d, -1
        0x74, 0x0E,             // je over the next
    ]);
    code.extend(jump_to(base.wrapping_add(BEGINS_NEXT)));
    code.extend(way_out(base));
    code
}

/// # Safety
/// [`Guard::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    // SAFETY: whole instructions, just compared. The first is entered from before it alone, the second
    // pair at its first from the two branches in `SITES`. Each piece goes on where the title does.
    unsafe {
        let at = |at: usize| base.wrapping_add(at);
        xiaohu_native_loader::call_stub_sized(at(NEXT_GROUP), &NEXT_GROUP_CODE, &next_group(base), true)?;
        xiaohu_native_loader::call_stub_sized(at(BEGINS), &BEGINS_CODE, &begins(base), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where a branch whose last four bytes end at `code[end]` goes.
    fn goes_to(at: usize, code: &[u8], end: usize) -> usize {
        let to = i32::from_le_bytes(code[end - 4..end].try_into().unwrap());
        (at + end).wrapping_add_signed(to as isize)
    }

    #[test]
    fn the_titles_search_goes_round_where_we_come_in() {
        let round = &SITES[1];
        assert_eq!(goes_to(round.at, round.code, 39), NEXT_GROUP);
        assert_eq!(goes_to(round.at, round.code, 62), SITES[2].at);
        assert_eq!(SITES[2].at + 11, NEXT_GROUP);
        assert_eq!(SITES[2].code[11..], NEXT_GROUP_CODE);
        assert_eq!(goes_to(NEXT_GROUP, &NEXT_GROUP_CODE, 7), ROUND);
        assert_eq!(BEGINS + BEGINS_CODE.len(), BEGINS_NEXT);
        assert_eq!(round.code[..5], BEGINS_CODE);
    }

    #[test]
    fn the_short_jumps_land_on_the_way_out() {
        for (code, jumps) in [(next_group(0), &[24usize][..]), (begins(0), &[8, 14][..])] {
            let out = code.len() - way_out(0).len();
            for &at in jumps {
                assert_eq!(at + 2 + code[at + 1] as usize, out, "{at} of {code:x?}");
            }
        }
    }

    #[test]
    fn an_ended_search_is_said_at_once_and_then_seldom() {
        let mut told = 0;
        let said: Vec<u64> = (0..=20).filter(|&n| news(n, told).then(|| told = n).is_some()).collect();
        assert_eq!(said, [1, 2, 4, 8, 16]);
    }

    /// The title's own instructions, with the guard in them.
    #[cfg(windows)]
    #[test]
    fn the_titles_own_search_finds_what_is_there_and_ends_for_what_is_not() {
        if !std::arch::is_x86_feature_detected!("avx2") || !std::arch::is_x86_feature_detected!("bmi1") {
            return;
        }
        // search(the table, its groups less one, the group to begin with, the number, the number's byte)
        #[rustfmt::skip]
        let before = [
            &[0x41u8, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54][..],   // push r15, r14, r13, r12
            &[0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28],         // push rsi, rdi, rbp, rbx; sub rsp, 28h
            &[0x44, 0x8B, 0x9C, 0x24, 0x90, 0x00, 0x00, 0x00],         // mov r11d, [rsp+90h] (the fifth)
            &[0x41, 0x89, 0xD2],                                       // mov r10d, edx
            &[0x48, 0x89, 0xCA],                                       // mov rdx, rcx
            &[0x44, 0x89, 0xC0],                                       // mov eax, r8d
            &[0x44, 0x89, 0xC9],                                       // mov ecx, r9d
            &[0x31, 0xF6],                                             // xor esi, esi (found nothing)
        ].concat();
        // Behind the title's comparison: found. The place goes back in rax, past the title's end.
        #[rustfmt::skip]
        let found = [0x4Au8, 0x8D, 0x44, 0xDB, 0x10, 0x48, 0x83, 0xC4, 0x28, 0x5B, 0x5D, 0x5F, 0x5E,
            0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3]; // lea rax, [rbx+r11*8+10h]; the title's end
        let more = [(BEGINS - before.len(), &before[..]), (BEGINS + SITES[1].code.len(), &found[..])];
        let image = super::super::tests::Image::of(&SITES[1..4], &more);
        // SAFETY: the sites stand there, and nothing runs them yet.
        unsafe { place(image.base) }.expect("placed");
        // SAFETY: the code just put together, for this signature.
        let search: extern "system" fn(*const Group, u32, u32, u32, u32) -> usize =
            unsafe { std::mem::transmute(image.at(BEGINS - before.len())) };

        const EMPTY: u8 = 0x80;
        const GONE: u8 = 0xFE;
        #[repr(C, align(16))]
        #[derive(Clone, Copy)]
        struct Group {
            bytes: [u8; 16],
            places: [(u32, u32); 16],
        }
        assert_eq!(size_of::<Group>(), 144);
        let full = |byte: u8, first: u32| Group {
            bytes: [byte; 16],
            places: std::array::from_fn(|n| (first + n as u32, 0)),
        };
        let mut table = [full(0x11, 100), full(0x11, 200), full(0x11, 300), full(0x22, 400)];
        table[2].bytes[15] = EMPTY;
        table[3].bytes[..15].fill(GONE);
        let ended = || ENDED.load(std::sync::atomic::Ordering::Relaxed);
        let at = |group: usize, place: usize| &raw const table[group].places[place] as usize;
        let ask = |first: u32, number: u32, byte: u32| search(table.as_ptr(), 3, first, number, byte);
        let start = ended();
        // There, in the first group, behind a full one, and round the table's end over places that went.
        assert_eq!(ask(0, 107, 0x11), at(0, 7));
        assert_eq!(ask(0, 305, 0x11), at(2, 5));
        assert_eq!(ask(3, 100, 0x11), at(0, 0));
        assert_eq!(ended(), start);
        // Not there: an empty place ends it, whether or not the group has the number's byte.
        let not_there = |first, number, byte| {
            let before = ended();
            let answer = ask(first, number, byte);
            assert_eq!(ended(), before + 1);
            answer
        };
        not_there(0, 999, 0x11);
        not_there(0, 999, 0x33);
        not_there(3, 999, 0x22);
        // No table.
        let before = ended();
        search(std::ptr::null(), 3, 0, 1, 0x11);
        search(table.as_ptr(), u32::MAX, 0, 1, 0x11);
        assert_eq!(ended(), before + 2);
    }
}
