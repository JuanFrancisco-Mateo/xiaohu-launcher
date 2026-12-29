//! `part`: two questions about a part of an entity that may not have it.
//!
//! An entity's parts are looked up when they are needed, and the lookup answers 0 for one the entity does not have,
//! or not any more. Two short functions read from the answer without a look at it: is the part inactive
//! (`+0x69AF10`, byte 0x20), and is a person writhing on the ground (`+0x44F4190`, byte 0xE5D). Without the part the
//! answers are yes and no now, what holds for an entity that has nothing to do there; the second is also what that
//! function itself says when it is asked about nobody. With the part nothing changes.
//!
//! The finding is in `CREDITS.md`. Read again in the title here; the code is our own.

use xiaohu_native_loader::DetourError;

use super::{Guard, Site};

pub(super) const GUARD: Guard = Guard {
    name: "part",
    ends: "a question about a part an entity does not have can end the game",
    sites: &SITES,
    place,
};

/// `test byte ptr [rax+20h], 1`; `sete al`.
const INACTIVE: usize = 0x69_AF23;
const INACTIVE_CODE: [u8; 7] = [0xF6, 0x40, 0x20, 0x01, 0x0F, 0x94, 0xC0];
/// `mov al, [rax+0E5Dh]`; `and al, 40h`; `shr al, 6`.
const WRITHES: usize = 0x44F_41A4;
const WRITHES_CODE: [u8; 11] = [0x8A, 0x80, 0x5D, 0x0E, 0x00, 0x00, 0x24, 0x40, 0xC0, 0xE8, 0x06];
/// Each with the length of its first instruction, the one that reads the part.
const ASKS: [(usize, &[u8], u8); 2] = [(INACTIVE, &INACTIVE_CODE, 4), (WRITHES, &WRITHES_CODE, 6)];

/// Both functions from their beginning to their end.
#[rustfmt::skip]
static SITES: [Site; 2] = [
    Site { at: 0x69_AF10, code: &[
        0x48, 0x83, 0xEC, 0x28,                   // sub rsp, 28h
        0x48, 0x83, 0xE1, 0xF0,                   // and rcx, -16
        0x8B, 0x89, 0x9C, 0x00, 0x00, 0x00,       // mov ecx, [rcx+9Ch]
        0xE8, 0xCD, 0xFC, 0xCC, 0x04,             // call the lookup
        0xF6, 0x40, 0x20, 0x01, 0x0F, 0x94, 0xC0,
        0x48, 0x83, 0xC4, 0x28, 0xC3,             // add rsp, 28h; ret
    ] },
    Site { at: 0x44F_4190, code: &[
        0x48, 0x83, 0xEC, 0x28,                   // sub rsp, 28h
        0x48, 0x85, 0xC9, 0x74, 0x1B,             // test rcx, rcx; je to "no"
        0x8B, 0x89, 0x9C, 0x00, 0x00, 0x00,       // mov ecx, [rcx+9Ch]
        0xE8, 0xBC, 0xD6, 0xAA, 0x00,             // call the lookup
        0x8A, 0x80, 0x5D, 0x0E, 0x00, 0x00, 0x24, 0x40, 0xC0, 0xE8, 0x06,
        0x48, 0x83, 0xC4, 0x28, 0xC3,             // add rsp, 28h; ret
        0x31, 0xC0, 0xEB, 0xF7,                   // xor eax, eax; jmp to the end
    ] },
];

/// The title's instructions, without the first (`read` bytes long) where there is no part. `rax` is 0 then and the
/// zero flag set: `sete al` makes it 1, and `and` and `shr` leave it 0. What it changes, `rax` and the flags, they
/// change too.
fn asks(code: &[u8], read: u8) -> Vec<u8> {
    let mut ours = vec![0x48, 0x85, 0xC0, 0x74, read]; // test rax, rax; je behind the read
    ours.extend(code);
    ours.push(0xC3); // ret
    ours
}

/// # Safety
/// [`Guard::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    for (at, code, read) in ASKS {
        // SAFETY: whole instructions, just compared, entered at the first alone. Each is right without the other.
        unsafe { xiaohu_native_loader::call_stub(base.wrapping_add(at), code, &asks(code, read)) }?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_changed_is_what_was_compared() {
        for ((at, code, read), site) in ASKS.iter().zip(&SITES) {
            assert_eq!(&site.code[at - site.at..][..code.len()], *code);
            // What is left out is the read alone, and what is left names no memory.
            assert_eq!(asks(code, *read)[5 + usize::from(*read)..], [&code[usize::from(*read)..], &[0xC3]].concat());
        }
        assert_eq!((&INACTIVE_CODE[4..], &WRITHES_CODE[6..]), (&[0x0F, 0x94, 0xC0][..], &[0x24, 0x40, 0xC0, 0xE8, 0x06][..]));
    }

    /// The title's own functions, with a lookup that answers what it is asked with.
    #[cfg(windows)]
    #[test]
    fn a_part_answers_as_before_and_none_is_inactive_and_does_not_writhe() {
        use super::super::tests::Image;
        // mov eax, ecx; ret: the part's address in 32 bits.
        const LOOKUPS: [usize; 2] = [0x536_ABF0, 0x4FA_1860];
        let image = Image::of(&SITES, &LOOKUPS.map(|at| (at, &[0x89u8, 0xC8, 0xC3][..])));
        // SAFETY: a page of the test's own below 4 GB, where the lookup can name it.
        let part = unsafe {
            use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
            (0x10..0x7FFF).map(|n| VirtualAlloc((n << 16) as *const _, 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE)).find(|p| !p.is_null())
        }
        .expect("a page") as *mut u8;
        #[repr(C, align(16))]
        struct Entity([u32; 48]);
        let mut entity = Entity([0; 48]);
        let entity_at = entity.0.as_mut_ptr();
        // SAFETY: the two functions put together above, for this signature.
        let [inactive, writhes] = SITES.each_ref().map(|site| unsafe { std::mem::transmute::<usize, extern "system" fn(*const u32) -> u8>(image.at(site.at)) });
        let every = || {
            for flags in 0..=u8::MAX {
                // SAFETY: the test's own page and entity.
                unsafe {
                    std::ptr::write_bytes(part, !flags, 0x1000);
                    part.add(0x20).write(flags);
                    part.add(0xE5D).write(flags);
                    entity_at.add(0x9C / 4).write_volatile(part as u32);
                }
                assert_eq!((inactive(entity_at), writhes(entity_at)), (u8::from(flags & 1 == 0), flags >> 6 & 1), "{flags:#x}");
            }
        };
        every();
        // SAFETY: the sites stand there, and nothing runs them now.
        unsafe { place(image.base) }.expect("placed");
        every();
        // SAFETY: as above: the entity has no such part.
        unsafe { entity_at.add(0x9C / 4).write_volatile(0) };
        assert_eq!((inactive(entity_at), writhes(entity_at), writhes(std::ptr::null())), (1, 0, 0));
    }
}
