//! Keeps offset-matrix drawables (such as items on shop shelves) from counting as moving every frame.
//!
//! Each drawable in the ray-traced scene reports how far it moved since the previous frame so indirect-light
//! probes near moving cars or people reset their history. The engine subtracts the drawable's previous-frame
//! matrix (returned via vtable `+0xb8`) from the parent entity's current position (`[rbx + 0x70]`). Drawables
//! with their own offset matrix (`OWN_LAST`) return their offset position from `+0x1e0`, so subtracting from
//! the parent entity reports the static offset (up to ~1 m) every frame, wiping surrounding GI probes and
//! causing shelves and merchandise to flicker on a 32-frame probe cycle.
//!
//! When the vtable entry at `[rdi]->[+0xb8]` equals `OWN_LAST`, this stub loads the drawable's own current
//! position from `[rdi + 0x190]` instead of `[rbx + 0x70]`.
//!
//! Off by default (`XIAOHU_NATIVE_DRAWN_STEPS=1` enables it). Whom it is from stands in `native/NOTICE.md`.

const SWITCH: &str = "XIAOHU_NATIVE_DRAWN_STEPS";

struct Site {
    at: usize,
    bytes: &'static [u8],
}

/// `vmovdqa xmm0, [rbx + 0x70]`: `rbx` = entity, `rdi` = drawable. Following code overwrites `rax`, `rcx`, flags.
const PLACE: Site = Site { at: 0x0008_FAA3, bytes: &[0xc5, 0xf9, 0x6f, 0x43, 0x70] };
/// Immediately following: `vmovsd xmm7, [..]; mov rax, [rdi]; lea rsi, [rsp + 0x50]; mov rcx, rdi`.
const AFTER: Site = Site {
    at: 0x0008_FAA8,
    bytes: &[0xc5, 0xfb, 0x10, 0x3d, 0xe0, 0xa1, 0x0c, 0x06, 0x48, 0x8b, 0x07, 0x48, 0x8d, 0x74, 0x24, 0x50, 0x48, 0x89, 0xf9],
};
/// `call [rax + 0xb8]`: fetches the drawable's previous-frame matrix.
const ASKED: Site = Site { at: 0x0008_FAD5, bytes: &[0xff, 0x90, 0xb8, 0x00, 0x00, 0x00] };
/// Previous-matrix getter for drawables with their own offset matrix: `vmovaps xmm0, [rcx + 0x1f0]; vmovaps xmm1, [rcx + 0x200]`.
const OWN_LAST: Site = Site {
    at: 0x055B_F750,
    bytes: &[0xc5, 0xf8, 0x28, 0x81, 0xf0, 0x01, 0x00, 0x00, 0xc5, 0xf8, 0x28, 0x89, 0x00, 0x02, 0x00, 0x00],
};

const SITES: [&Site; 4] = [&PLACE, &AFTER, &ASKED, &OWN_LAST];

fn enabled_from(raw: Option<&str>) -> bool {
    raw.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

#[rustfmt::skip]
fn stub(own_last: usize) -> Vec<u8> {
    let mut code = vec![
        0xc5, 0xf9, 0x6f, 0x43, 0x70,                         // vmovdqa xmm0, [rbx + 0x70]
        0x48, 0x8b, 0x07,                                     // mov  rax, [rdi]
        0x48, 0xb9,                                           // mov  rcx, own_last
    ];
    code.extend((own_last as u64).to_le_bytes());
    code.extend([
        0x48, 0x39, 0x88, 0xb8, 0x00, 0x00, 0x00,             // cmp  [rax + 0xb8], rcx
        0x75, 0x08,                                           // jne  +8
        0xc5, 0xf9, 0x6f, 0x87, 0x90, 0x01, 0x00, 0x00,       // vmovdqa xmm0, [rdi + 0x190]
        0xc3,                                                 // ret
    ]);
    code
}

/// # Safety
/// The retail image for [`crate::title::BUILD`] is mapped at `base`; no title threads are running.
unsafe fn verify(base: usize) -> Result<(), String> {
    for site in SITES {
        // SAFETY: read-only byte check inside the mapped retail image.
        let actual = unsafe { std::slice::from_raw_parts((base + site.at) as *const u8, site.bytes.len()) };
        if actual != site.bytes {
            return Err(format!("unexpected code at +{:#x}", site.at));
        }
    }
    Ok(())
}

/// # Safety
/// Same as [`verify`].
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: forwarded from caller; stub only clobbers registers overwritten immediately after `PLACE`.
    unsafe {
        verify(base)?;
        xiaohu_native_loader::call_stub(base + PLACE.at, PLACE.bytes, &stub(base + OWN_LAST.at)).map_err(|e| e.to_string())
    }
}

/// Installs the offset-drawable displacement fix when `XIAOHU_NATIVE_DRAWN_STEPS=1` (off by default).
///
/// # Safety
/// The retail image for [`crate::title::BUILD`] is mapped at `base`; no title threads are running.
pub(super) unsafe fn install(base: usize) {
    if !enabled_from(std::env::var(SWITCH).ok().as_deref()) {
        return;
    }
    // SAFETY: forwarded from caller.
    match unsafe { place(base) } {
        Ok(()) => tracing::info!("ray tracing: offset-matrix drawables report their own current position ({SWITCH}=1)"),
        Err(why) => tracing::warn!("ray tracing: offset-matrix drawable position fix skipped ({why})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_NOACCESS, VirtualAlloc, VirtualFree};

    #[repr(align(16))]
    struct Aligned([u8; 0x200]);

    fn run_stub(answers: usize) -> u8 {
        const OWN: usize = 0x1_4000_1230;
        #[rustfmt::skip]
        let mut code = vec![
            0x57, 0x53,                   // push rdi; push rbx
            0x48, 0x89, 0xcf,             // mov rdi, rcx
            0x48, 0x89, 0xd3,             // mov rbx, rdx
            0xe8, 0x07, 0x00, 0x00, 0x00, // call stub
            0x66, 0x0f, 0x7e, 0xc0,       // movd eax, xmm0
            0x5b, 0x5f, 0xc3,             // pop rbx; pop rdi; ret
        ];
        code.extend(stub(OWN));
        let mut vtable = [0usize; 0x20];
        vtable[0xb8 / 8] = if answers == 0 { OWN } else { answers };
        let (mut drawable, mut entity) = (Aligned([0; 0x200]), Aligned([0; 0x200]));
        drawable.0[..8].copy_from_slice(&(vtable.as_ptr() as usize).to_le_bytes());
        drawable.0[0x190] = 1;
        entity.0[0x70] = 2;
        // SAFETY: isolated executable test buffer released after the call.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), 4096, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE) as *mut u8;
            assert!(!at.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), at, code.len());
            let run: extern "system" fn(*const u8, *const u8) -> u32 = std::mem::transmute(at);
            let out = run(drawable.0.as_ptr(), entity.0.as_ptr()) as u8;
            VirtualFree(at.cast(), 0, MEM_RELEASE);
            out
        }
    }

    #[test]
    fn default_is_off_and_opt_in_enables_it() {
        for off in [None, Some(""), Some("0"), Some("off"), Some("false"), Some("no")] {
            assert!(!enabled_from(off), "{off:?}");
        }
        for on in [Some("1"), Some("on"), Some(" ON "), Some("true"), Some("yes")] {
            assert!(enabled_from(on), "{on:?}");
        }
    }

    #[test]
    fn stub_picks_offset_matrix_position_only_for_offset_drawables() {
        assert_eq!(run_stub(0), 1, "drawable with its own offset matrix");
        assert_eq!(run_stub(0x1_4000_5550), 2, "ordinary drawable keeps entity position");
    }

    #[test]
    fn strict_byte_check_rejects_any_mismatch_and_installs_call() {
        // SAFETY: isolated test-only reserved address range.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 0x0560_0000, MEM_RESERVE, PAGE_NOACCESS) } as usize;
        assert_ne!(base, 0);
        for site in SITES {
            // SAFETY: commit pages inside our reserved range and copy expected retail bytes.
            unsafe {
                let page = (base + (site.at & !0xFFF)) as *mut u8;
                assert!(!VirtualAlloc(page.cast(), 0x2000, MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
                std::ptr::copy_nonoverlapping(site.bytes.as_ptr(), (base + site.at) as *mut u8, site.bytes.len());
            }
        }
        // SAFETY: all checked sites are populated.
        for site in SITES {
            unsafe {
                let p = (base + site.at + site.bytes.len() - 1) as *mut u8;
                *p ^= 1;
                assert!(place(base).is_err(), "mismatch at +{:#x} must fail", site.at);
                *p ^= 1;
            }
        }
        // SAFETY: verified mock image, nothing executes it.
        unsafe { place(base) }.unwrap();
        // SAFETY: read back patched bytes inside our test image.
        unsafe {
            assert_eq!(*((base + PLACE.at) as *const u8), 0xe8);
            assert_eq!(std::slice::from_raw_parts((base + AFTER.at) as *const u8, AFTER.bytes.len()), AFTER.bytes);
            VirtualFree(base as *mut _, 0, MEM_RELEASE);
        }
    }
}
