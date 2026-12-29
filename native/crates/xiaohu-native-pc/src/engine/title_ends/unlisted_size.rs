//! `size`: how large an entry of a game file is that stands in none of the title's tables.
//!
//! The title asks two tables in turn (`+0x28CDE50`). It allows for no answer from the first, but reads a byte of the
//! second one's (`+0x28CD220`) without a look whether there was any, at address 0x0F. A damaged or half replaced file
//! can bring that about. No answer is an entry with noughts now, for which the function answers 0, as it does for an
//! entry of either table without a size. (The other reader of that table, the one that asks for an entry's type, is
//! the loader's `entry_type.rs`.)
//!
//! The finding is in `CREDITS.md`. Read again in the title here; the code is our own.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

use xiaohu_native_loader::DetourError;

use super::{Guard, Site};

pub(super) const GUARD: Guard = Guard {
    name: "size",
    ends: "an entry of a game file that is in no table can end the game",
    sites: &SITES,
    place,
};

/// `call` of [`SEARCH`], whose answer is an entry of the second table, or 0.
const ASKS: usize = 0x28C_DEB8;
const ASKS_CODE: [u8; 5] = [0xE8, 0x63, 0xF3, 0xFF, 0xFF];
const SEARCH: usize = 0x28C_D220;
#[rustfmt::skip]
static SITES: [Site; 2] = [
    Site { at: 0x28C_DEB3, code: &[
        0x48, 0x89, 0xF1, 0x89, 0xFA,             // mov rcx, rsi; mov edx, edi
        0xE8, 0x63, 0xF3, 0xFF, 0xFF,             // call the search
        0x80, 0x78, 0x0F, 0x00, 0x75, 0x09,       // cmp byte ptr [rax+0Fh], 0; jne to the size
        0x31, 0xC0,                               // xor eax, eax
        0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xC3, // add rsp, 28h; pop rdi; pop rsi; ret
        0x8B, 0x40, 0x04, 0xEB, 0xAC,             // mov eax, [rax+4]; jmp to what makes bytes of it
    ] },
    // mov r8d, edx; mov rdx, a number; jmp to the search itself.
    Site { at: SEARCH, code: &[
        0x41, 0x89, 0xD0, 0x48, 0xBA, 0xBC, 0x95, 0x99, 0x82, 0xDD, 0x16, 0xAA, 0x4E, 0xE9, 0xCE, 0xB0, 0x76, 0xFD,
    ] },
];

type Search = unsafe extern "system" fn(usize, u32) -> *const u8;

/// An entry without a size.
static NONE: [u8; 16] = [0; 16];
static TITLES: AtomicUsize = AtomicUsize::new(0);

/// # Safety
/// The title's own arguments; [`TITLES`] is its function.
unsafe extern "system" fn search(table: usize, which: u32) -> *const u8 {
    static SAID: AtomicBool = AtomicBool::new(false);
    // SAFETY: the function this stands in for, with its arguments.
    let entry = unsafe { std::mem::transmute::<usize, Search>(TITLES.load(Relaxed))(table, which) };
    if !entry.is_null() {
        return entry;
    }
    if !SAID.swap(true, Relaxed) {
        tracing::warn!("title ends: size: entry {which} of a game file is in none of the title's tables; it counts as empty (said once). The game's files may be damaged");
    }
    NONE.as_ptr()
}

/// # Safety
/// [`Guard::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    TITLES.store(base.wrapping_add(SEARCH), Relaxed);
    // SAFETY: a direct call, just compared, of a function with the signature of ours.
    unsafe { xiaohu_native_loader::call_site(base.wrapping_add(ASKS), &ASKS_CODE, search as *const () as usize) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_call_is_that_of_the_search() {
        let distance = i32::from_le_bytes(ASKS_CODE[1..].try_into().unwrap());
        assert_eq!((ASKS + 5).wrapping_add_signed(distance as isize), SEARCH);
        assert_eq!(SITES[0].code[ASKS - SITES[0].at..][..5], ASKS_CODE);
    }

    #[cfg(windows)]
    #[test]
    fn an_entry_in_no_table_has_no_size() {
        use super::super::tests::Image;
        // (The function from here on: its own beginning, then as the first table had nothing.)
        let before = [0x56u8, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE, 0x89, 0xD7]; // push rsi; push rdi; sub rsp, 28h; mov rsi, rcx; mov edi, edx
        let begins = SITES[0].at - before.len();
        // shl rax, 4; jmp to the end: what the title does with a size.
        let bytes = [0x48u8, 0xC1, 0xE0, 0x04, 0xEB, 0x42];
        // The search answers the table's address for 7, else nothing: xor eax, eax; cmp edx, 7; cmove rax, rcx; ret
        let answers = [0x31u8, 0xC0, 0x83, 0xFA, 0x07, 0x48, 0x0F, 0x44, 0xC1, 0xC3];
        let image = Image::of(&SITES[..1], &[(begins, &before[..]), (0x28C_DE7D, &bytes[..]), (SEARCH, &answers[..])]);
        // SAFETY: the code just put together, for this signature.
        let size = unsafe { std::mem::transmute::<usize, extern "system" fn(*const u32, u32) -> usize>(image.at(begins)) };
        let entry = |size: u32, has: u8| [0, size, 0, u32::from(has) << 24];
        assert_eq!((size(entry(3, 1).as_ptr(), 7), size(entry(3, 0).as_ptr(), 7)), (48, 0));
        // SAFETY: the site stands there, and nothing runs it now.
        unsafe { place(image.base) }.expect("placed");
        assert_eq!((size(entry(3, 1).as_ptr(), 7), size(entry(3, 0).as_ptr(), 7)), (48, 0));
        assert_eq!(size(entry(3, 1).as_ptr(), 8), 0, "read address 0Fh before");
    }
}
