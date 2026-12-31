//! `wheel_ground`: a wheel whose ground surface unloaded stands on still ground.
//!
//! **What goes wrong.** The vehicle wheel physics pass (`+0x2C6290`) reloads the ground-surface
//! entry into `rdx` at `+0x2C7B38` and passes it straight to `+0x26E850` at `+0x2C7B4C` without
//! testing for null (unlike the earlier lookups at `+0x2C7604`, `+0x2C76FA`, `+0x2C7759`). When
//! another thread unloads the surface in between, `+0x26E850` faults reading `[r14 + 0x38]` at
//! `+0x26EA7A` (`0xC0000005`).
//!
//! **What this does.** Verifies all four surrounding sites (load, zero-vector setup, call, and
//! zero-contact target) before patching `+0x2C7B4C`. If `rdx` is null, skips the sampler call and
//! jumps to the title's own zero-contact path at `+0x2C7808`; otherwise calls `+0x26E850` as normal.
//! On by default; `XIAOHU_NATIVE_WHEEL_GUARD=0` or `XIAOHU_NATIVE_TITLE_ENDS=0` opts out.
//!
//! Credits are in `native/NOTICE.md` and `CREDITS.md`.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use xiaohu_native_loader::{DetourError, call_stub_sized};

use super::{Guard, Site, jump_to, left_out};

const SWITCH: &str = "XIAOHU_NATIVE_WHEEL_GUARD";
const CONTACT_AT: usize = 0x2C_7B4C;
const CONTACT_CALL: [u8; 5] = [0xE8, 0xFF, 0x6C, 0xFA, 0xFF];
const CONTACT_SAMPLER: usize = 0x26_E850;
const CONTACT_EMPTY: usize = 0x2C_7808;

static SITES: [Site; 4] = [
    Site {
        at: 0x2C_7B38,
        code: &[
            0x48, 0x8B, 0x14, 0x08, 0x8B, 0x4C, 0x24, 0x30, 0x89, 0x4C, 0x24, 0x20,
            0x48, 0x8D, 0x8C, 0x24, 0xC0, 0x00, 0x00, 0x00,
        ],
    },
    Site { at: 0x2C_75AE, code: &[0xC5, 0xC8, 0x57, 0xF6] },
    Site {
        at: CONTACT_AT,
        code: &[0xE8, 0xFF, 0x6C, 0xFA, 0xFF, 0xC5, 0xF8, 0x28, 0x84, 0x24, 0xC0, 0x00, 0x00, 0x00],
    },
    Site {
        at: CONTACT_EMPTY,
        code: &[
            0xC4, 0xC1, 0x78, 0x29, 0xB4, 0x3E, 0x50, 0x24, 0x00, 0x00,
            0x4D, 0x8D, 0x8C, 0x3E, 0x10, 0x1C, 0x00, 0x00,
        ],
    },
];

pub(super) const GUARD: Guard = Guard {
    name: "wheel_ground",
    ends: "a wheel whose ground surface unloaded can end the game",
    sites: &SITES,
    place,
};

static PLACED: AtomicBool = AtomicBool::new(false);

/// Whether this guard already patched `+0x2C_7B4C`, so `extra_guards` skips its duplicate entry.
pub(crate) fn is_placed() -> bool {
    PLACED.load(Relaxed)
}

/// Indirect call preserving caller stack alignment and shadow space:
/// `call [rip+2]; jmp +8; <u64 target>`.
fn call_abs(target: usize) -> [u8; 16] {
    let mut code = [0xFF, 0x15, 0x02, 0x00, 0x00, 0x00, 0xEB, 0x08, 0, 0, 0, 0, 0, 0, 0, 0];
    code[8..].copy_from_slice(&(target as u64).to_le_bytes());
    code
}

fn stub(base: usize) -> Vec<u8> {
    let mut code = vec![0x48, 0x85, 0xD2, 0x74, 30]; // test rdx, rdx; jz empty
    code.extend_from_slice(&call_abs(base.wrapping_add(CONTACT_SAMPLER)));
    code.extend_from_slice(&jump_to(base.wrapping_add(CONTACT_AT + CONTACT_CALL.len())));
    code.extend_from_slice(&jump_to(base.wrapping_add(CONTACT_EMPTY)));
    code
}

/// # Safety
/// [`Guard::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    if left_out(SWITCH) {
        tracing::info!("title ends: wheel_ground is left as the title has it ({SWITCH}=0)");
        return Ok(());
    }
    let code = stub(base);
    // SAFETY: all four sites were verified before entering `place`; displaced 5-byte call is replaced cleanly.
    unsafe { call_stub_sized(base.wrapping_add(CONTACT_AT), &CONTACT_CALL, &code, true) }?;
    PLACED.store(true, Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_branches_to_exact_targets() {
        const BASE: usize = 0x1_4000_0000;
        let s = stub(BASE);
        assert_eq!(5 + usize::from(s[4]), 35);
        assert_eq!(&s[35..], &jump_to(BASE + CONTACT_EMPTY));
        assert_eq!(&s[21..35], &jump_to(BASE + CONTACT_AT + CONTACT_CALL.len()));
    }

    #[cfg(windows)]
    #[test]
    fn valid_surface_calls_sampler_and_null_surface_takes_empty_path() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, MEM_RELEASE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};
        extern "system" fn fake_sampler(_: usize, surface: usize) -> usize {
            surface.wrapping_add(1)
        }
        // Build a synthetic page with normal continuation (+0x60) and empty fallback (+0x90).
        let mut page_buf = vec![0xCCu8; 0x200];
        // Entry at +0x00: rcx = unused, rdx = surface pointer.
        // sub rsp, 0x28; jmp stub (+0x100)
        let entry = [0x48u8, 0x83, 0xEC, 0x28, 0xE9, 0xF7, 0x00, 0x00, 0x00];
        page_buf[..entry.len()].copy_from_slice(&entry);
        // Normal continuation (+0x60): add rsp, 0x28; ret (rax holds fake_sampler result)
        page_buf[0x60..0x65].copy_from_slice(&[0x48, 0x83, 0xC4, 0x28, 0xC3]);
        // Empty fallback (+0x90): mov eax, 0xDEAD; add rsp, 0x28; ret
        page_buf[0x90..0x9A].copy_from_slice(&[0xB8, 0xAD, 0xDE, 0, 0, 0x48, 0x83, 0xC4, 0x28, 0xC3]);

        // SAFETY: local RWX test page adhering to Windows x64 ABI.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), page_buf.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as usize;
            assert_ne!(page, 0);
            let mut s = vec![0x48u8, 0x85, 0xD2, 0x74, 30];
            s.extend_from_slice(&call_abs(fake_sampler as *const () as usize));
            s.extend_from_slice(&jump_to(page + 0x60));
            s.extend_from_slice(&jump_to(page + 0x90));
            page_buf[0x100..0x100 + s.len()].copy_from_slice(&s);
            std::ptr::copy_nonoverlapping(page_buf.as_ptr(), page as *mut u8, page_buf.len());
            let f: unsafe extern "system" fn(usize, usize) -> usize = std::mem::transmute(page);
            assert_eq!(f(0, 0x5678), 0x5679);
            assert_eq!(f(0, 0), 0xDEAD);
            VirtualFree(page as *mut _, 0, MEM_RELEASE);
        }
    }
}
