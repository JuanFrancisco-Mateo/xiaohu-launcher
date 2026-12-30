//! Optional CPU micro-optimizations for two verified retail engine hotspots, each behind its own switch (off by default).
//!
//! 1. `XIAOHU_NATIVE_HOTSPOT_DIV4=1`: replaces an invariant division by 4 (`table[0x26] == 32`, `>> 3 == 4`, `div rcx`)
//!    at `+0x04D9_F2C9..+0x04D9_F2F8` with a 1-cycle `shr eax, 2` after verifying the helper, table entry, and surrounding
//!    live-register windows.
//! 2. `XIAOHU_NATIVE_HOTSPOT_AVX2_SCAN=1`: detours `+0x04DA_9EC0` after verifying its full 129-byte retail body so the
//!    sparse 2,248-qword (`[0xDB40..0x12180)`) graphics-context sweep skips empty 128-byte blocks via AVX2 `vptest`,
//!    preserving the exact retail order (invoke callback `+0x04DA_9F50` before zeroing each non-zero slot).
//!
//! Whom it is from stands in `native/NOTICE.md`.

use std::sync::atomic::{AtomicUsize, Ordering};

const SWITCH_DIV4: &str = "XIAOHU_NATIVE_HOTSPOT_DIV4";
const SWITCH_AVX2_SCAN: &str = "XIAOHU_NATIVE_HOTSPOT_AVX2_SCAN";

static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);

// ---- 1. Constant div-by-4 -> shr eax, 2 -------------------------------------------------------------------------------

const DIV4_ARG_RVA: usize = 0x04D9_F28E;
const DIV4_ARG_BYTES: [u8; 2] = [0xB1, 0x27]; // mov cl, 0x27

const DIV4_PRE_RVA: usize = 0x04D9_F2DA;
const DIV4_PRE_BYTES: [u8; 30] = [
    0x4C, 0x89, 0xF0, 0x31, 0xD2, 0xC1, 0xE9, 0x03,
    0x4C, 0x89, 0x44, 0x24, 0x20,
    0xC7, 0x44, 0x24, 0x28, 0x88, 0x16, 0x00, 0x00,
    0x48, 0xC7, 0x44, 0x24, 0x30, 0x00, 0x00, 0x00, 0x00,
];

const DIV4_POST_RVA: usize = 0x04D9_F2FB;
const DIV4_POST_BYTES: [u8; 26] = [
    0x48, 0xB9, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x89, 0x44, 0x24, 0x38,
    0x48, 0x8B, 0x05, 0xB0, 0xE7, 0x07, 0x05,
    0x48, 0x89, 0x4C, 0x24, 0x3C,
];

const DIV4_HELPER_RVA: usize = 0x04D9_F3C0;
const DIV4_HELPER_BYTES: [u8; 23] = [
    0x84, 0xC9, 0x7E, 0x10, 0xFE, 0xC9, 0x48, 0x8D, 0x15, 0xEB, 0xE1, 0x44, 0x01,
    0x0F, 0xB6, 0xC1, 0x8B, 0x04, 0x82, 0xC3, 0x31, 0xC0, 0xC3,
];

const DIV4_TABLE_ENTRY_RVA: usize = 0x061E_D5B8 + 0x26 * 4;
const DIV4_TABLE_EXPECTED: u32 = 32;

struct PatchSite {
    rva: usize,
    old: &'static [u8],
    new: &'static [u8],
}

const DIV4_EDITS: [PatchSite; 4] = [
    PatchSite { rva: 0x04D9_F2C9, old: &[0xE8, 0xF2, 0x00, 0x00, 0x00], new: &[0x0F, 0x1F, 0x44, 0x00, 0x00] },
    PatchSite { rva: 0x04D9_F2CE, old: &[0x89, 0xC1], new: &[0x66, 0x90] },
    PatchSite { rva: 0x04D9_F2DF, old: &[0xC1, 0xE9, 0x03], new: &[0x0F, 0x1F, 0x00] },
    PatchSite { rva: 0x04D9_F2F8, old: &[0x48, 0xF7, 0xF1], new: &[0xC1, 0xE8, 0x02] },
];

/// # Safety
/// Retail image mapped at `base`; no title threads running.
unsafe fn verify_div4(base: usize) -> bool {
    // SAFETY: read-only verification within the verified retail image.
    unsafe {
        std::slice::from_raw_parts((base + DIV4_ARG_RVA) as *const u8, DIV4_ARG_BYTES.len()) == DIV4_ARG_BYTES
            && std::slice::from_raw_parts((base + DIV4_PRE_RVA) as *const u8, DIV4_PRE_BYTES.len()) == DIV4_PRE_BYTES
            && std::slice::from_raw_parts((base + DIV4_POST_RVA) as *const u8, DIV4_POST_BYTES.len()) == DIV4_POST_BYTES
            && std::slice::from_raw_parts((base + DIV4_HELPER_RVA) as *const u8, DIV4_HELPER_BYTES.len()) == DIV4_HELPER_BYTES
            && ((base + DIV4_TABLE_ENTRY_RVA) as *const u32).read_unaligned() == DIV4_TABLE_EXPECTED
            && DIV4_EDITS.iter().all(|s| std::slice::from_raw_parts((base + s.rva) as *const u8, s.old.len()) == s.old)
    }
}

/// # Safety
/// Retail image mapped at `base`; no title threads running.
unsafe fn install_div4(base: usize) {
    // SAFETY: forwarded from caller.
    if !unsafe { verify_div4(base) } {
        tracing::warn!("the engine: div-by-4 hotspot skipped (verification mismatch)");
        return;
    }
    let mut done = 0usize;
    for site in &DIV4_EDITS {
        // SAFETY: verified whole instructions; title is idle.
        if let Err(why) = unsafe { super::change(base, site.rva, site.old, site.new, "div-by-4 shift") } {
            tracing::warn!("the engine: div-by-4 hotspot failed ({why}); rolling back {done} sites");
            for prev in DIV4_EDITS[..done].iter().rev() {
                // SAFETY: rolling back bytes written above.
                let _ = unsafe { super::change(base, prev.rva, prev.new, prev.old, "div-by-4 rollback") };
            }
            return;
        }
        done += 1;
    }
    tracing::info!("the engine: constant div-by-4 patched to shr eax, 2 ({SWITCH_DIV4}=1)");
}

// ---- 2. AVX2 sparse qword table scan (+0x04DA_9EC0) -------------------------------------------------------------------

const SCAN_RVA: usize = 0x04DA_9EC0;
const SCAN_SETUP_RVA: usize = 0x04E8_AA10;
const SCAN_CALLBACK_RVA: usize = 0x04DA_9F50;
const SCAN_TABLE_START: usize = 0xDB40;
const SCAN_TABLE_END: usize = 0x12180;
const SCAN_QWORDS: usize = (SCAN_TABLE_END - SCAN_TABLE_START) / size_of::<usize>();
const SCAN_PROLOGUE: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xEC, 0x28];

const SCAN_RETAIL_BODY: [u8; 129] = [
    0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE, 0xE8, 0x42, 0x0B, 0x0E, 0x00, 0xBF, 0x40,
    0xDB, 0x00, 0x00, 0x66, 0x66, 0x66, 0x66, 0x2E, 0x0F, 0x1F, 0x84, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x48, 0x8B, 0x14, 0x3E, 0x48, 0x85, 0xD2, 0x75, 0x0F, 0x48, 0x83, 0xC7, 0x08, 0x48, 0x81, 0xFF,
    0x00, 0xE8, 0x00, 0x00, 0x75, 0xEA, 0xEB, 0x12, 0x48, 0x89, 0xF1, 0xE8, 0x50, 0x00, 0x00, 0x00,
    0x48, 0xC7, 0x04, 0x3E, 0x00, 0x00, 0x00, 0x00, 0xEB, 0xDF, 0xBF, 0x00, 0xE8, 0x00, 0x00, 0x90,
    0x48, 0x8B, 0x14, 0x3E, 0x48, 0x85, 0xD2, 0x75, 0x0F, 0x48, 0x83, 0xC7, 0x08, 0x48, 0x81, 0xFF,
    0x80, 0x21, 0x01, 0x00, 0x75, 0xEA, 0xEB, 0x12, 0x48, 0x89, 0xF1, 0xE8, 0x20, 0x00, 0x00, 0x00,
    0x48, 0xC7, 0x04, 0x3E, 0x00, 0x00, 0x00, 0x00, 0xEB, 0xDF, 0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E,
    0xC3,
];

static SCAN_ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// Sweeps `[gctx + 0xDB40 .. gctx + 0x12180)` (2,248 qwords = 140 * 16 + 8) using 128-byte AVX2 `vptest` chunks.
///
/// # Safety
/// Caller must ensure CPU supports AVX2 and `gctx` points to a valid graphics context covering `[0xDB40..0x12180)`.
#[target_feature(enable = "avx2")]
unsafe fn sweep_sparse_table_avx2(gctx: *mut u8, callback: unsafe extern "system" fn(*mut u8, usize)) {
    use std::arch::x86_64::{__m256i, _mm256_loadu_si256, _mm256_or_si256, _mm256_testz_si256};

    const FULL_CHUNKS: usize = SCAN_QWORDS / 16;
    const TAIL_QWORDS: usize = SCAN_QWORDS % 16;

    // SAFETY: caller guarantees `gctx` spans `[SCAN_TABLE_START..SCAN_TABLE_END)`.
    let mut cur = unsafe { gctx.add(SCAN_TABLE_START).cast::<usize>() };
    for _ in 0..FULL_CHUNKS {
        // SAFETY: 16 qwords (128 bytes) are within the verified table range.
        let (v0, v1, v2, v3) = unsafe {
            (
                _mm256_loadu_si256(cur.cast::<__m256i>()),
                _mm256_loadu_si256(cur.add(4).cast::<__m256i>()),
                _mm256_loadu_si256(cur.add(8).cast::<__m256i>()),
                _mm256_loadu_si256(cur.add(12).cast::<__m256i>()),
            )
        };
        let combined = _mm256_or_si256(_mm256_or_si256(v0, v1), _mm256_or_si256(v2, v3));
        if _mm256_testz_si256(combined, combined) == 0 {
            for idx in 0..16usize {
                // SAFETY: slot lies inside the 16-qword chunk.
                unsafe {
                    let slot = cur.add(idx);
                    let value = slot.read_unaligned();
                    if value != 0 {
                        callback(gctx, value);
                        slot.write_unaligned(0);
                    }
                }
            }
        }
        // SAFETY: advances by 16 qwords within table bounds.
        cur = unsafe { cur.add(16) };
    }

    // Remaining 8 qwords (64 bytes).
    debug_assert_eq!(TAIL_QWORDS, 8);
    // SAFETY: final 8 qwords (64 bytes) lie inside `[SCAN_TABLE_START..SCAN_TABLE_END)`.
    let (t0, t1) = unsafe {
        (
            _mm256_loadu_si256(cur.cast::<__m256i>()),
            _mm256_loadu_si256(cur.add(4).cast::<__m256i>()),
        )
    };
    let tail_any = _mm256_or_si256(t0, t1);
    if _mm256_testz_si256(tail_any, tail_any) == 0 {
        for idx in 0..TAIL_QWORDS {
            // SAFETY: slot lies inside the final 8-qword tail.
            unsafe {
                let slot = cur.add(idx);
                let value = slot.read_unaligned();
                if value != 0 {
                    callback(gctx, value);
                    slot.write_unaligned(0);
                }
            }
        }
    }
}

unsafe extern "system" fn detour_scan_4da9ec0(gctx: *mut u8) {
    let base = IMAGE_BASE.load(Ordering::Acquire);
    // SAFETY: verified retail helper RVAs with exact Win64 signatures; AVX2 was verified before installing the detour.
    unsafe {
        let setup: unsafe extern "system" fn(*mut u8) = std::mem::transmute(base + SCAN_SETUP_RVA);
        let cb: unsafe extern "system" fn(*mut u8, usize) = std::mem::transmute(base + SCAN_CALLBACK_RVA);
        setup(gctx);
        sweep_sparse_table_avx2(gctx, cb);
    }
}

/// # Safety
/// Retail image mapped at `base`; no title threads running.
unsafe fn install_avx2_scan(base: usize) {
    if !std::arch::is_x86_feature_detected!("avx2") {
        tracing::warn!("the engine: AVX2 sparse scan skipped (CPU lacks AVX2)");
        return;
    }
    let target = base + SCAN_RVA;
    // SAFETY: read-only check of the 129-byte retail function body.
    let body = unsafe { std::slice::from_raw_parts(target as *const u8, SCAN_RETAIL_BODY.len()) };
    if body != SCAN_RETAIL_BODY {
        tracing::warn!("the engine: AVX2 sparse scan skipped (129-byte retail body mismatch)");
        return;
    }
    // SAFETY: verified prologue with no RIP-relative operands; title is idle.
    match unsafe {
        xiaohu_native_loader::detour(
            target,
            &SCAN_PROLOGUE,
            &[],
            detour_scan_4da9ec0 as *const () as usize,
            &SCAN_ORIGINAL,
        )
    } {
        Ok(()) => tracing::info!("the engine: AVX2 128B vptest sparse scan installed at +{SCAN_RVA:#x} ({SWITCH_AVX2_SCAN}=1)"),
        Err(why) => tracing::warn!("the engine: AVX2 sparse scan skipped ({why})"),
    }
}

/// Installs enabled CPU hotspot optimizations (each switch is off by default).
///
/// # Safety
/// Retail image for [`crate::title::BUILD`] mapped at `base`; no title threads running.
pub(super) unsafe fn install(base: usize) {
    IMAGE_BASE.store(base, Ordering::Release);
    if xiaohu_native_core::switch::on(SWITCH_DIV4) {
        // SAFETY: forwarded from caller.
        unsafe { install_div4(base) };
    }
    if xiaohu_native_core::switch::on(SWITCH_AVX2_SCAN) {
        // SAFETY: forwarded from caller.
        unsafe { install_avx2_scan(base) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static RECORDED: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    }

    unsafe extern "system" fn record_cb(_gctx: *mut u8, value: usize) {
        RECORDED.with(|r| r.borrow_mut().push(value));
    }

    #[test]
    fn div4_patch_sites_preserve_exact_instruction_lengths() {
        for site in &DIV4_EDITS {
            assert_eq!(site.old.len(), site.new.len(), "site +{:#x}", site.rva);
        }
        assert_eq!(DIV4_TABLE_EXPECTED >> 3, 4);
        assert_eq!(SCAN_QWORDS, 2248);
    }

    #[test]
    fn avx2_sparse_sweep_matches_scalar_order_and_zeroes_slots() {
        if !std::arch::is_x86_feature_detected!("avx2") {
            return;
        }
        let mut gctx = vec![0u8; SCAN_TABLE_END + 64];
        // Place sentinel values in first chunk, middle chunk, boundary between chunks, and final 8-qword tail.
        let expected_slots: &[(usize, usize)] = &[
            (0, 0x101),
            (15, 0x202),
            (16, 0x303),
            (1024, 0x404),
            (2239, 0x505),
            (2240, 0x606),
            (2247, 0x707),
        ];
        for &(slot, val) in expected_slots {
            let off = SCAN_TABLE_START + slot * size_of::<usize>();
            gctx[off..off + size_of::<usize>()].copy_from_slice(&val.to_ne_bytes());
        }

        RECORDED.with(|r| r.borrow_mut().clear());
        // SAFETY: AVX2 checked above; `gctx` covers `[0..SCAN_TABLE_END)`.
        unsafe { sweep_sparse_table_avx2(gctx.as_mut_ptr(), record_cb) };

        let got = RECORDED.with(|r| r.borrow().clone());
        let want: Vec<usize> = expected_slots.iter().map(|&(_, v)| v).collect();
        assert_eq!(got, want);
        // Every slot in `[SCAN_TABLE_START..SCAN_TABLE_END)` must now be zero.
        assert!(gctx[SCAN_TABLE_START..SCAN_TABLE_END].iter().all(|&b| b == 0));
    }
}
