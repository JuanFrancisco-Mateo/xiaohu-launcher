//! `child_part`: skip a missing part of an object where one branch still reads `[rax + 0x58]`.
//!
//! **What goes wrong.** In the loop over an object's parts around `+0xF4E6FD`, the title tests `rax`
//! for null (`test rax, rax; je +0x0F`), skipping one check when null, yet the continuation still
//! dereferences `[rax + 0x58]` at `+0xF4E711` (`0xC0000005` reading `0x58`, seen after teleporting
//! out of combat).
//!
//! **What this does.** Verifies the exact 5-byte `test rax, rax; je +0x0F` at `+0xF4E6FD` and when
//! `rax` is null advances the return address by `+0x185` to `+0xF4E887` (the loop's own next-part
//! continuation when the part's entity is gone). Non-null parts execute unchanged. On by default;
//! `XIAOHU_NATIVE_CHILD_PART_GUARD=0` or `XIAOHU_NATIVE_TITLE_ENDS=0` opts out.
//!
//! Credits are in `native/NOTICE.md` and `CREDITS.md`.

use xiaohu_native_loader::DetourError;

use super::{Guard, Site, left_out};

const SWITCH: &str = "XIAOHU_NATIVE_CHILD_PART_GUARD";
const PART: usize = 0x00F4_E6FD;
const PART_OLD: [u8; 5] = [0x48, 0x85, 0xC0, 0x74, 0x0F];
const PART_NEXT: usize = 0x00F4_E887;
const SKIP_DELTA: i32 = (PART_NEXT as i32) - ((PART + PART_OLD.len()) as i32);
const _: () = assert!(SKIP_DELTA == 0x185);

/// Stand-in stub:
/// ```text
/// test rax, rax; je skip; ret
/// skip: add qword ptr [rsp], 0x185; ret
/// ```
const PART_STUB: [u8; 15] = [
    0x48, 0x85, 0xC0, 0x74, 0x01, 0xC3,
    0x48, 0x81, 0x04, 0x24, 0x85, 0x01, 0x00, 0x00, 0xC3,
];

static SITES: [Site; 1] = [Site { at: PART, code: &PART_OLD }];

pub(super) const GUARD: Guard = Guard {
    name: "child_part",
    ends: "a missing child part of an object can end the game",
    sites: &SITES,
    place,
};

/// # Safety
/// [`Guard::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    if left_out(SWITCH) {
        tracing::info!("title ends: child_part is left as the title has it ({SWITCH}=0)");
        return Ok(());
    }
    // SAFETY: exact 5-byte site verified before entering `place`.
    unsafe { xiaohu_native_loader::call_stub(base.wrapping_add(PART), &PART_OLD, &PART_STUB) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_skips_to_next_part_on_null() {
        assert_eq!(5 + PART_STUB[4] as usize, 6);
        assert_eq!((PART_STUB[5], PART_STUB[14]), (0xC3, 0xC3));
        let delta = i32::from_le_bytes(PART_STUB[10..14].try_into().unwrap());
        assert_eq!((PART + PART_OLD.len()).wrapping_add_signed(delta as isize), PART_NEXT);
    }

    #[cfg(windows)]
    #[test]
    fn null_part_skips_and_present_part_continues() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, MEM_RELEASE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};
        let mut code = vec![0xCCu8; 0x300];
        // mov rax, rcx; call stub (+0x200)
        code[0..3].copy_from_slice(&[0x48, 0x89, 0xC8]);
        code[3] = 0xE8;
        code[4..8].copy_from_slice(&(0x200i32 - 8).to_le_bytes());
        // Normal path at +8: mov eax, 1; ret
        code[8..14].copy_from_slice(&[0xB8, 0x01, 0, 0, 0, 0xC3]);
        // Skipped path at +8 + 0x185 = +0x18D: mov eax, 2; ret
        code[8 + 0x185..8 + 0x185 + 6].copy_from_slice(&[0xB8, 0x02, 0, 0, 0, 0xC3]);
        code[0x200..0x200 + PART_STUB.len()].copy_from_slice(&PART_STUB);

        // SAFETY: local RWX test page adhering to Windows x64 ABI.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), code.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            assert!(!page.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len());
            let f: unsafe extern "system" fn(usize) -> u32 = std::mem::transmute(page);
            assert_eq!(f(0x1234), 1);
            assert_eq!(f(0), 2);
            VirtualFree(page, 0, MEM_RELEASE);
        }
    }
}
