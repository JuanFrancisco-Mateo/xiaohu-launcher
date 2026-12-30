//! Inserts `pause` into the retry paths of the title's 2048-slot MPMC job
//! queue pop (`+0x4D9_DA60`), behind `XIAOHU_NATIVE_PC_MPMC_PAUSE=1` (off by
//! default).
//!
//! When multiple worker threads contend on the pop counter or wait for a slot
//! whose producer has not yet published its sequence number, the retail loop
//! retries back-to-back without `pause`, causing memory-order pipeline clears
//! and cache-line thrashing. Rewriting the body into its own 80-byte span
//! (including trailing `int3` padding up to `+0x4D9_DAB0`) inserts `pause`
//! before both retry jumps while keeping the exact ordering and return values.

const SWITCH: &str = "XIAOHU_NATIVE_PC_MPMC_PAUSE";

const MPMC_POP_AT: usize = 0x4D9_DA60;

/// Original 65-byte body plus 15 bytes of `int3` padding up to `+0x4D9_DAB0`.
#[rustfmt::skip]
const MPMC_POP: [u8; 80] = [
    0x8B, 0x41, 0x04, 0x41, 0x89, 0xC0, 0x89, 0xC2, 0x41, 0x81, 0xE0, 0xFF, 0x07, 0x00, 0x00, 0x8D,
    0x42, 0x01, 0x46, 0x8B, 0x4C, 0x81, 0x08, 0x41, 0x39, 0xC1, 0x75, 0x20, 0x89, 0xD0, 0xF0, 0x44,
    0x0F, 0xB1, 0x49, 0x04, 0x39, 0xC2, 0x75, 0xDB, 0x4A, 0x8B, 0x84, 0xC1, 0x08, 0x20, 0x00, 0x00,
    0x81, 0xC2, 0x00, 0x08, 0x00, 0x00, 0x42, 0x89, 0x54, 0x81, 0x08, 0xC3, 0x79, 0xC2, 0x31, 0xC0,
    0xC3, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC,
];

/// Identical pop logic with `pause` before both retry branches:
/// - `0x00` reload:  `mov eax, [rcx+4]`
/// - `0x03` retry:   `mov r8d, eax; mov edx, eax; and r8d, 7FFh; lea eax, [rdx+1]`
/// - `0x12`:         `mov r9d, [rcx+r8*4+8]; cmp r9d, eax; jne unready (0x3C)`
/// - `0x1C`:         `mov eax, edx; lock cmpxchg [rcx+4], r9d; cmp edx, eax; jne lost (0x42)`
/// - `0x28`:         `mov rax, [rcx+r8*8+2008h]; add edx, 800h; mov [rcx+r8*4+8], edx; ret`
/// - `0x3C` unready: `js empty (0x46); pause; jmp reload (0x00)`
/// - `0x42` lost:    `pause; jmp retry (0x03)`
/// - `0x46` empty:   `xor eax, eax; ret`
#[rustfmt::skip]
const MPMC_POP_PAUSED: [u8; 80] = [
    0x8B, 0x41, 0x04, 0x41, 0x89, 0xC0, 0x89, 0xC2, 0x41, 0x81, 0xE0, 0xFF, 0x07, 0x00, 0x00, 0x8D,
    0x42, 0x01, 0x46, 0x8B, 0x4C, 0x81, 0x08, 0x41, 0x39, 0xC1, 0x75, 0x20, 0x89, 0xD0, 0xF0, 0x44,
    0x0F, 0xB1, 0x49, 0x04, 0x39, 0xC2, 0x75, 0x1A, 0x4A, 0x8B, 0x84, 0xC1, 0x08, 0x20, 0x00, 0x00,
    0x81, 0xC2, 0x00, 0x08, 0x00, 0x00, 0x42, 0x89, 0x54, 0x81, 0x08, 0xC3, 0x78, 0x08, 0xF3, 0x90,
    0xEB, 0xBE, 0xF3, 0x90, 0xEB, 0xBD, 0x31, 0xC0, 0xC3, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC,
];

/// # Safety
/// `base` is the mapped title image and no title thread is running yet.
pub(super) unsafe fn install(base: usize) {
    if !xiaohu_native_core::switch::on(SWITCH) {
        return;
    }
    // SAFETY: by contract; `patch` verifies all 80 bytes before writing.
    match unsafe { xiaohu_native_loader::patch(base + MPMC_POP_AT, &MPMC_POP, &MPMC_POP_PAUSED) } {
        Ok(()) => tracing::info!("the engine: MPMC job queue pop pauses on retry ({SWITCH}=0: not)"),
        Err(e) => tracing::warn!("the engine: without {SWITCH}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree,
    };

    #[repr(C)]
    struct MockQueue {
        head: u32,
        tail: u32,
        seq: [u32; 2048],
        items: [u64; 2048],
    }

    #[test]
    fn branch_targets_in_paused_pop_are_exact() {
        let target = |at: usize| (at + 2).wrapping_add_signed(MPMC_POP_PAUSED[at + 1] as i8 as isize);
        assert_eq!(target(0x1A), 0x3C, "jne unready");
        assert_eq!(target(0x26), 0x42, "jne lost");
        assert_eq!(target(0x3C), 0x46, "js empty");
        assert_eq!(target(0x40), 0x00, "jmp reload");
        assert_eq!(target(0x44), 0x03, "jmp retry");
    }

    #[test]
    fn paused_pop_matches_queue_semantics() {
        let mut q = Box::new(MockQueue {
            head: 0,
            tail: 0,
            seq: core::array::from_fn(|i| i as u32),
            items: [0; 2048],
        });
        // SAFETY: allocate a single RWX page for the 80-byte test function and release it below.
        let mem = unsafe {
            VirtualAlloc(None, 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE)
        };
        assert!(!mem.is_null());
        // SAFETY: `mem` is valid RWX memory of 4096 bytes.
        unsafe {
            std::ptr::copy_nonoverlapping(
                MPMC_POP_PAUSED.as_ptr(),
                mem as *mut u8,
                MPMC_POP_PAUSED.len(),
            );
            let pop: extern "win64" fn(*mut MockQueue) -> u64 = std::mem::transmute(mem);
            assert_eq!(pop(&mut *q), 0, "empty queue returns 0");
            q.items[0] = 0xDEAD_BEEF_1234_5678;
            q.seq[0] = 1;
            assert_eq!(pop(&mut *q), 0xDEAD_BEEF_1234_5678);
            assert_eq!(q.tail, 1);
            assert_eq!(q.seq[0], 0x800);
            assert_eq!(pop(&mut *q), 0, "empty again after single pop");
            let _ = VirtualFree(mem, 0, MEM_RELEASE);
        }
    }
}
