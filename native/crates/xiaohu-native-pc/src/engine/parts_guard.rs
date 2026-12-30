//! Guards against a null-dereference race when a vehicle or entity is placed while its parts list is still allocating.
//!
//! A background job sets the part count before allocating and publishing the parts-array pointer (`+0x545_9260`).
//! If a script places the entity in that window (`+0x510_43C0`), `+0x510_4413` loads a null pointer from `[rdi]` and
//! crashes reading `[rcx + 0x94]`. When `rcx` is null, this stub sets `dl = al << 3` so the immediately following
//! bit-3 test sees the flag as already matching and returns cleanly; the worker job applies the flags once ready.
//!
//! Switch: `XIAOHU_NATIVE_PARTS_GUARD=1` (off by default).
//! Whom it is from stands in `native/NOTICE.md`.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

const SWITCH: &str = "XIAOHU_NATIVE_PARTS_GUARD";

/// `mov rcx, [rdi]; mov dl, [rcx + 0x94]` at `+0x0510_4413`.
const SITE_RVA: usize = 0x0510_4413;
const SITE_BYTES: [u8; 9] = [0x48, 0x8B, 0x0F, 0x8A, 0x91, 0x94, 0x00, 0x00, 0x00];

static HITS: AtomicU64 = AtomicU64::new(0);

extern "system" fn log_null_parts() {
    let count = HITS.fetch_add(1, Relaxed) + 1;
    if count.is_power_of_two() {
        tracing::warn!("the engine: entity placed while parts array was null; skipped flag update ({count} times)");
    }
}

/// Builds the null-guarded replacement stub executed via `call_stub`.
fn build_stub(on_null: usize) -> Vec<u8> {
    let mut code = Vec::with_capacity(42);
    // mov rcx, [rdi]
    code.extend_from_slice(&SITE_BYTES[..3]);
    // test rcx, rcx; jz +7 (skips 6-byte mov + 1-byte ret)
    code.extend_from_slice(&[0x48, 0x85, 0xC9, 0x74, 0x07]);
    // mov dl, [rcx + 0x94]; ret
    code.extend_from_slice(&SITE_BYTES[3..]);
    code.push(0xC3);
    // Null path: preserve al (and align stack to 16 B after call_stub's 8 B return address), log, synthesize dl = al << 3.
    code.extend_from_slice(&[
        0x50, // push rax
        0x48, 0x83, 0xEC, 0x20, // sub rsp, 0x20
        0x48, 0xB8, // mov rax, imm64
    ]);
    code.extend_from_slice(&(on_null as u64).to_le_bytes());
    code.extend_from_slice(&[
        0xFF, 0xD0, // call rax
        0x48, 0x83, 0xC4, 0x20, // add rsp, 0x20
        0x58, // pop rax
        0x88, 0xC2, // mov dl, al
        0xC0, 0xE2, 0x03, // shl dl, 3
        0xC3, // ret
    ]);
    code
}

/// Installs the null-parts-array placement guard when `XIAOHU_NATIVE_PARTS_GUARD=1` is set.
///
/// # Safety
/// Retail image for [`crate::title::BUILD`] mapped at `base`; no title threads running.
pub(super) unsafe fn install(base: usize) {
    if !xiaohu_native_core::switch::on(SWITCH) {
        return;
    }
    let stub = build_stub(log_null_parts as *const () as usize);
    // SAFETY: verified two whole instructions at `+0x0510_4413`, idle startup.
    match unsafe { xiaohu_native_loader::call_stub(base + SITE_RVA, &SITE_BYTES, &stub) } {
        Ok(()) => tracing::info!("the engine: null parts-list placement guard installed ({SWITCH}=1)"),
        Err(why) => tracing::warn!("the engine: null parts-list placement guard skipped ({why})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_jz_lands_on_null_handler_and_both_paths_return() {
        let stub = build_stub(0x1122_3344_5566_7788);
        assert_eq!(&stub[..3], &SITE_BYTES[..3]);
        assert_eq!(&stub[3..8], &[0x48, 0x85, 0xC9, 0x74, 0x07]);
        let jz_target = 8 + stub[7] as usize;
        // Normal path ends with `ret` right before the null path.
        assert_eq!(stub[jz_target - 1], 0xC3);
        // Null path begins with `push rax` (0x50) and ends with `shl dl, 3; ret`.
        assert_eq!(stub[jz_target], 0x50);
        assert_eq!(&stub[stub.len() - 4..], &[0xC0, 0xE2, 0x03, 0xC3]);
    }
}
