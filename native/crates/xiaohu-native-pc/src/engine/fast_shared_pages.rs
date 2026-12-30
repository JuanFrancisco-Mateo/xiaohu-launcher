//! Replaces the engine's quadratic render-target aliasing check (`+0x247_423D..+0x247_4288`) with an O(N) bitset lookup.
//!
//! On resolution or upscaler changes the engine rebuilds its transient render-target pool (64 KiB pages) and checks every
//! pair of targets for shared pages. Comparing every page of target A against every page of target B stalls for 1–2+ seconds
//! at 1440p/4K (~65,000 pages). Caching target A's pages in a 65,536-bit table keeps identical aliasing results in ~1 ms.
//!
//! Switch: `XIAOHU_NATIVE_FAST_SHARED_PAGES=1` (off by default).
//! Whom it is from stands in `native/NOTICE.md`.

use std::sync::Mutex;

const SWITCH: &str = "XIAOHU_NATIVE_FAST_SHARED_PAGES";

/// Inner loop range where `rax`/`r9` hold target indices, `r8d`/`r11d` hold page counts, and `r15b` receives the match flag.
const LOOP_START: usize = 0x0247_423D;
const LOOP_END: usize = 0x0247_4288;
const LOOP_LEN: usize = LOOP_END - LOOP_START;

/// Verified instruction context surrounding the loop (`+0x247_4223..+0x247_42B5`) and its BLAKE3 digest.
const CONTEXT_RANGE: std::ops::Range<usize> = 0x0247_4223..0x0247_42B5;
const CONTEXT_BLAKE3: &str = "1373676c01cbc6debea340f08290ed9cda7a9333af0e27d0090a0002aa3e1a96";

/// Bitset capacity in 64 KiB pages (4 GiB addressable pool, ~2x peak transient pool usage).
const MAX_PAGES: usize = 65_536;
const BITSET_WORDS: usize = MAX_PAGES / 64;
/// Product threshold below which a direct scan beats locking the shared bitset.
const DIRECT_SCAN_LIMIT: usize = 64;

struct PageBitset {
    cached: Vec<u64>,
    bits: [u64; BITSET_WORDS],
}

impl PageBitset {
    const fn new() -> Self {
        Self { cached: Vec::new(), bits: [0; BITSET_WORDS] }
    }

    fn load(&mut self, pages: &[u64]) -> bool {
        if self.cached.as_slice() == pages {
            return true;
        }
        if pages.iter().any(|&p| p >= MAX_PAGES as u64) {
            return false;
        }
        for &old in &self.cached {
            self.bits[(old >> 6) as usize] = 0;
        }
        self.cached.clear();
        self.cached.extend_from_slice(pages);
        for &page in pages {
            self.bits[(page >> 6) as usize] |= 1u64 << (page & 63);
        }
        true
    }

    #[inline]
    fn contains(&self, page: u64) -> bool {
        let word = (page >> 6) as usize;
        self.bits.get(word).is_some_and(|&w| (w & (1u64 << (page & 63))) != 0)
    }
}

static BITSET: Mutex<PageBitset> = Mutex::new(PageBitset::new());

fn pages_overlap(lhs: &[u64], rhs: &[u64]) -> bool {
    if lhs.is_empty() || rhs.is_empty() {
        return false;
    }
    if lhs.len().saturating_mul(rhs.len()) > DIRECT_SCAN_LIMIT {
        let mut table = BITSET.lock().unwrap_or_else(|e| e.into_inner());
        if table.load(lhs) {
            return rhs.iter().any(|&p| table.contains(p));
        }
    }
    lhs.iter().any(|p| rhs.contains(p))
}

/// Win64 ABI callback invoked by the patched loop site.
///
/// # Safety
/// `lhs_ptr` and `rhs_ptr` must be valid for `lhs_len` and `rhs_len` `u64` elements respectively.
unsafe extern "system" fn check_overlap(lhs_ptr: *const u64, lhs_len: u32, rhs_ptr: *const u64, rhs_len: u32) -> u32 {
    // SAFETY: guaranteed by the verified engine call site.
    let (lhs, rhs) = unsafe {
        (
            if lhs_len == 0 { &[][..] } else { std::slice::from_raw_parts(lhs_ptr, lhs_len as usize) },
            if rhs_len == 0 { &[][..] } else { std::slice::from_raw_parts(rhs_ptr, rhs_len as usize) },
        )
    };
    u32::from(pages_overlap(lhs, rhs))
}

/// Emits the 75-byte replacement body that preserves live registers (`rax`, `rdx`, `r8`, `r9`, `r10`),
/// calls `callee(table[rax], r8d, table[r9], r11d)`, stores the boolean result in `r15d`, and jumps to `LOOP_END`.
fn build_trampoline(callee: usize) -> [u8; LOOP_LEN] {
    let mut buf = Vec::with_capacity(LOOP_LEN);
    // Preserve caller-saved registers live across the loop (6 pushes = 48 B keeps 16 B stack alignment).
    buf.extend_from_slice(&[
        0x50, // push rax
        0x52, // push rdx
        0x41, 0x50, // push r8
        0x41, 0x51, // push r9
        0x41, 0x52, // push r10
        0x41, 0x52, // push r10 (alignment pad)
        0x48, 0x8B, 0x4D, 0x10, // mov rcx, [rbp + 0x10] (per-target page-list table)
        0x44, 0x89, 0xC2, // mov edx, r8d (lhs_len)
        0x4E, 0x8B, 0x04, 0xC9, // mov r8, [rcx + r9*8] (rhs_ptr)
        0x48, 0x8B, 0x0C, 0xC1, // mov rcx, [rcx + rax*8] (lhs_ptr)
        0x45, 0x89, 0xD9, // mov r9d, r11d (rhs_len)
        0x48, 0x83, 0xEC, 0x20, // sub rsp, 0x20 (Win64 shadow space)
        0x48, 0xB8, // mov rax, imm64
    ]);
    buf.extend_from_slice(&(callee as u64).to_le_bytes());
    buf.extend_from_slice(&[
        0xFF, 0xD0, // call rax
        0x48, 0x83, 0xC4, 0x20, // add rsp, 0x20
        0x41, 0x89, 0xC7, // mov r15d, eax
        0x41, 0x5A, // pop r10
        0x41, 0x5A, // pop r10
        0x41, 0x59, // pop r9
        0x41, 0x58, // pop r8
        0x5A, // pop rdx
        0x58, // pop rax
    ]);
    let disp = LOOP_LEN - buf.len() - 2;
    buf.extend_from_slice(&[0xEB, disp as u8]); // jmp short LOOP_END
    buf.resize(LOOP_LEN, 0xCC);
    buf.try_into().expect("trampoline matches LOOP_LEN")
}

/// # Safety
/// The retail image for [`crate::title::BUILD`] must be mapped at `base` with no engine threads running.
unsafe fn apply(base: usize) -> Result<(), String> {
    // SAFETY: mapped read-only code within the verified retail image.
    let context = unsafe { std::slice::from_raw_parts((base + CONTEXT_RANGE.start) as *const u8, CONTEXT_RANGE.len()) };
    if blake3::hash(context).to_hex().as_str() != CONTEXT_BLAKE3 {
        return Err(format!("unexpected bytes in +{:#x}..+{:#x}", CONTEXT_RANGE.start, CONTEXT_RANGE.end));
    }
    let offset = LOOP_START - CONTEXT_RANGE.start;
    let original = &context[offset..offset + LOOP_LEN];
    let replacement = build_trampoline(check_overlap as *const () as usize);
    // SAFETY: caller guarantees the title has not started and bytes were just verified.
    unsafe { super::change(base, LOOP_START, original, &replacement, "O(N) shared render-target page check") }
}

/// Installs the fast shared-page check when `XIAOHU_NATIVE_FAST_SHARED_PAGES=1` is set.
///
/// # Safety
/// Same as [`apply`].
pub(super) unsafe fn install(base: usize) {
    if !xiaohu_native_core::switch::on(SWITCH) {
        return;
    }
    // SAFETY: forwarded from caller.
    match unsafe { apply(base) } {
        Ok(()) => tracing::info!("the engine: O(N) shared render-target page bitset installed ({SWITCH}=1)"),
        Err(why) => tracing::warn!("the engine: fast shared-page bitset skipped ({why})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trampoline_reaches_loop_exit_with_balanced_stack() {
        let bytes = build_trampoline(0x1122_3344_5566_7788);
        assert_eq!(bytes.len(), LOOP_LEN);
        let jmp_idx = bytes.iter().rposition(|&b| b != 0xCC).expect("non-padding") - 1;
        assert_eq!(bytes[jmp_idx], 0xEB);
        assert_eq!(LOOP_START + jmp_idx + 2 + bytes[jmp_idx + 1] as usize, LOOP_END);
        assert!(bytes[jmp_idx + 2..].iter().all(|&b| b == 0xCC));
        // 6 pushes at start, matching 6 pops right before jmp.
        assert_eq!(&bytes[..10], &[0x50, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x52]);
        assert_eq!(&bytes[jmp_idx - 10..jmp_idx], &[0x41, 0x5A, 0x41, 0x5A, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x58]);
    }

    #[test]
    fn bitset_matches_brute_force_including_high_page_fallback() {
        assert!(!pages_overlap(&[], &[1, 2, 3]));
        assert!(!pages_overlap(&[1, 2, 3], &[]));

        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = |bound: u64| -> u64 {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (state >> 32) % bound
        };

        let mut hits = 0u32;
        for case in 0..1000usize {
            let cap = if case % 11 == 0 { MAX_PAGES as u64 + 500 } else { 2048 };
            let a_len = 1 + (case % 64);
            let b_len = 1 + ((case * 7) % 48);
            let a: Vec<u64> = (0..a_len).map(|_| cap - 1 - next(cap.min(2048))).collect();
            let b: Vec<u64> = (0..b_len).map(|_| cap - 1 - next(cap.min(2048))).collect();
            let expected = a.iter().any(|p| b.contains(p));
            hits += u32::from(expected);
            assert_eq!(pages_overlap(&a, &b), expected);
            // Second call with identical `a` exercises the cached bitset fast path.
            assert_eq!(pages_overlap(&a, &b), expected);
            assert_eq!(pages_overlap(&b, &a), expected);
        }
        assert!(hits > 50 && hits < 950, "expected mixed hits/misses, got {hits}");
    }
}
