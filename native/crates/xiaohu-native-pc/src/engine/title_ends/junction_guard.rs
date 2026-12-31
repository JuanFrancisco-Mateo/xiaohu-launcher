//! `junction`: a vehicle whose road junction unloaded goes on without it.
//!
//! **What goes wrong.** The vehicle AI function at `+0x4F4A2F0` looks up a vehicle's road junction
//! entrance via `+0x4F4A770`, which returns null once the junction is unloaded (for instance right
//! after a teleport). Four call sites in that function read `[rax + 0x8C]` without checking for null
//! (`+0x4F4A401`, `+0x4F4A598`, `+0x4F4A5BB`, `+0x4F4A603`), faulting with `0xC0000005` reading `0x8C`.
//!
//! **What this does.** Verifies all four 8-byte AVX read sites before patching any of them, and skips
//! to the title's own no-entrance / false continuation whenever `rax` is null. With a live entrance,
//! the original read runs unchanged. On by default; `XIAOHU_NATIVE_JUNCTION_GUARD=0` or
//! `XIAOHU_NATIVE_TITLE_ENDS=0` opts out.
//!
//! Credits are in `native/NOTICE.md` and `CREDITS.md`.

use xiaohu_native_loader::DetourError;

use super::{Guard, Site, left_out};

const SWITCH: &str = "XIAOHU_NATIVE_JUNCTION_GUARD";

struct JunctionSite {
    at: usize,
    old: [u8; 8],
    without: usize,
}

const JUNCTIONS: [JunctionSite; 4] = [
    // vdivss xmm0, xmm0, [rax+0x8c]: time to junction whose distance is known; leave time as set.
    JunctionSite { at: 0x04F4_A401, old: [0xC5, 0xFA, 0x5E, 0x80, 0x8C, 0, 0, 0], without: 0x04F4_A419 },
    // vsubss xmm6, xmm6, [rax+0x8c]: distance of vehicle not yet entering; return false.
    JunctionSite { at: 0x04F4_A598, old: [0xC5, 0xCA, 0x5C, 0xB0, 0x8C, 0, 0, 0], without: 0x04F4_A4A3 },
    // vdivss xmm0, xmm0, [rax+0x8c]: recomputed time to junction; return false.
    JunctionSite { at: 0x04F4_A5BB, old: [0xC5, 0xFA, 0x5E, 0x80, 0x8C, 0, 0, 0], without: 0x04F4_A4A3 },
    // vmovss xmm0, [rax+0x8c]: vehicle at first route node; behave like no-entrance (true).
    JunctionSite { at: 0x04F4_A603, old: [0xC5, 0xFA, 0x10, 0x80, 0x8C, 0, 0, 0], without: 0x04F4_A742 },
];

static SITES: [Site; 4] = [
    Site { at: JUNCTIONS[0].at, code: &JUNCTIONS[0].old },
    Site { at: JUNCTIONS[1].at, code: &JUNCTIONS[1].old },
    Site { at: JUNCTIONS[2].at, code: &JUNCTIONS[2].old },
    Site { at: JUNCTIONS[3].at, code: &JUNCTIONS[3].old },
];

pub(super) const GUARD: Guard = Guard {
    name: "junction",
    ends: "a vehicle approaching an unloaded road junction can end the game",
    sites: &SITES,
    place,
};

/// Stand-in stub for each `[rax + 0x8C]` read:
/// ```text
/// test rax, rax; jz none
/// <8-byte original read>; ret
/// none: add qword ptr [rsp], without - (at + 5); ret
/// ```
fn stub(site: &JunctionSite) -> [u8; 23] {
    let mut code = [0u8; 23];
    code[..5].copy_from_slice(&[0x48, 0x85, 0xC0, 0x74, 0x09]);
    code[5..13].copy_from_slice(&site.old);
    code[13] = 0xC3;
    code[14..18].copy_from_slice(&[0x48, 0x81, 0x04, 0x24]);
    code[18..22].copy_from_slice(&(site.without as i32 - (site.at as i32 + 5)).to_le_bytes());
    code[22] = 0xC3;
    code
}

/// # Safety
/// [`Guard::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    if left_out(SWITCH) {
        tracing::info!("title ends: junction is left as the title has it ({SWITCH}=0)");
        return Ok(());
    }
    for site in &JUNCTIONS {
        // SAFETY: all four sites were verified before entering `place`; each is a single 8-byte AVX read.
        unsafe { xiaohu_native_loader::call_stub(base.wrapping_add(site.at), &site.old, &stub(site)) }?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stubs_encode_original_read_and_exact_fallback_skip() {
        for site in &JUNCTIONS {
            let code = stub(site);
            assert_eq!(5 + code[4] as usize, 14);
            assert_eq!(code[5..13], site.old);
            assert_eq!((code[13], code[22]), (0xC3, 0xC3));
            let skip = i32::from_le_bytes(code[18..22].try_into().unwrap());
            assert_eq!((site.at + 5).wrapping_add_signed(skip as isize), site.without);
            assert_eq!(site.old[4..], [0x8C, 0, 0, 0]);
        }
    }

    #[cfg(windows)]
    #[test]
    fn null_entrance_branches_to_fallback_and_valid_entrance_reads_field() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree, MEM_RELEASE};
        // Harness: rcx = entrance pointer (0 or valid), rdx = out [way, bits].
        // Moves rcx -> rax, sets xmm0 = 10.0f, calls stub at +0x100 (for vmovss xmm0, [rax+0x8c]).
        let mut code = vec![0xCCu8; 0x200];
        // mov rax, rcx; call +0x100 (rdx holds out pointer and is untouched by the stub)
        let head = [0x48u8, 0x89, 0xC8];
        code[..head.len()].copy_from_slice(&head);
        let call = head.len();
        code[call] = 0xE8;
        code[call + 1..call + 5].copy_from_slice(&(0x100i32 - (call as i32 + 5)).to_le_bytes());
        // Normal return at call+5: mov qword [rdx], 1; vmovd [rdx+8], xmm0; ret
        let normal = [0x48u8, 0xC7, 0x02, 0x01, 0, 0, 0, 0xC5, 0xF9, 0x7E, 0x42, 0x08, 0xC3];
        code[call + 5..call + 5 + normal.len()].copy_from_slice(&normal);
        // Fallback at +0x80: mov qword [rdx], 2; ret
        let fallback = [0x48u8, 0xC7, 0x02, 0x02, 0, 0, 0, 0xC3];
        code[0x80..0x80 + fallback.len()].copy_from_slice(&fallback);

        let mut s = stub(&JUNCTIONS[3]);
        s[18..22].copy_from_slice(&(0x80i32 - (call as i32 + 5)).to_le_bytes());
        code[0x100..0x100 + s.len()].copy_from_slice(&s);

        let mut entrance = [0u32; 0x40];
        entrance[0x8C / 4] = 42.5f32.to_bits();
        let mut out = [0u64; 2];
        // SAFETY: local RWX test page following Windows x64 ABI.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), code.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            assert!(!page.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len());
            let f: unsafe extern "system" fn(usize, *mut u64) = std::mem::transmute(page);
            f(entrance.as_ptr() as usize, out.as_mut_ptr());
            assert_eq!(out[0], 1);
            assert_eq!(out[1] as u32, 42.5f32.to_bits());
            out = [0; 2];
            f(0, out.as_mut_ptr());
            assert_eq!(out[0], 2);
            VirtualFree(page, 0, MEM_RELEASE);
        }
    }
}
