//! Flushes completed graphics command lists early when the next recording job is not ready yet.
//!
//! Whom it is from stands in `native/NOTICE.md`. Gated on `XIAOHU_NATIVE_EARLY_FLUSH=1` (OFF by default).
//!
//! The render thread collects recorded command lists from each job in frame order and appends
//! them to the graphics queue ring (`+0x75E_0E98`). Normally the engine flushes the ring to the
//! submit worker only once 32 entries accumulate. When a later recording job lags behind, ready
//! lists wait in the ring while the GPU sits idle. Flushing the ring via `+0x50B_B280` right
//! before handing the next unfinished job its turn (`+0x43C_3D4F` -> `+0x55A_CF10`) keeps the
//! ring single-threaded (no concurrent worker owns a turn yet) and reduces GPU idle gaps.
//! Only enabled when the title runs on one queue (`threads::one_queue()`).

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

const SWITCH: &str = "XIAOHU_NATIVE_EARLY_FLUSH";

/// Render thread collection loop and the call inside it that grants the next job its turn.
const LOOP_RVA: usize = 0x43C_3D41;
const LOOP_BYTES: [u8; 54] = [
    0x4C, 0x8D, 0x35, 0x40, 0x81, 0x87, 0x05, 0x4C, 0x89, 0xF1, 0x49, 0x8D, 0x6E, 0xD8, 0xE8, 0xBC,
    0x91, 0x1E, 0x01, 0x49, 0x8B, 0x4E, 0xF0, 0xE8, 0x73, 0x47, 0xDB, 0xFB, 0x49, 0x8B, 0x4E, 0xE8,
    0x4C, 0x89, 0x79, 0x18, 0x48, 0x89, 0x69, 0x20, 0xE8, 0x32, 0xC9, 0xDA, 0x00, 0x49, 0x83, 0xC6,
    0x30, 0x49, 0xFF, 0xCC, 0x75, 0xD1,
];
const TURN_CALL_RVA: usize = 0x43C_3D4F;
const TURN_CALL_BYTES: [u8; 5] = [0xE8, 0xBC, 0x91, 0x1E, 0x01];
const GIVE_TURN_RVA: usize = 0x55A_CF10;
const GIVE_TURN_BYTES: [u8; 16] = [
    0xB8, 0x00, 0x00, 0x00, 0x02, 0xF0, 0x0F, 0xC1, 0x01, 0x3D, 0x00, 0x00, 0x00, 0x10, 0x0F, 0x83,
];

/// Job record offsets: `word` passed to `GIVE_TURN_RVA` is at `+0x28`, completion flag at `+0x20`.
const JOB_WORD_OFF: usize = 0x28;
const JOB_DONE_OFF: usize = 0x20;
const CLEAR_DONE: (usize, [u8; 4]) = (0x55C_C04D, [0xC6, 0x41, 0x20, 0x00]);
const SET_DONE: (usize, [u8; 4]) = (0x4DE_B5B6, [0xC6, 0x46, 0x20, 0x01]);
const WAIT_THUNK: (usize, [u8; 8]) = (0x17_84D0, [0xBA, 0xFF, 0xFF, 0xFF, 0xFF, 0x48, 0xFF, 0x25]);
const MAKE_EVENT: (usize, [u8; 13]) = (
    0x19E_CD00,
    [0x31, 0xC9, 0x31, 0xD2, 0x45, 0x31, 0xC0, 0x45, 0x31, 0xC9, 0x48, 0xFF, 0x25],
);

/// Graphics queue ring and its flush helper `(ring, out_fence)`.
const FLUSH_RING_RVA: usize = 0x50B_B280;
const FLUSH_RING_BYTES: [u8; 28] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x58, 0x8B, 0xA9, 0x3C, 0x50,
    0x00, 0x00, 0x8B, 0x81, 0x38, 0x50, 0x00, 0x00, 0x48, 0x89, 0xCE, 0x45,
];
const APPEND_FLUSH_CALL: (usize, [u8; 21]) = (
    0x2A_4576,
    [
        0x84, 0xC0, 0x74, 0x11, 0x48, 0x8D, 0x0D, 0x17, 0xC9, 0x33, 0x07, 0x48, 0x8D, 0x54, 0x24,
        0x30, 0xE8, 0xF5, 0x6C, 0xE1, 0x04,
    ],
);

const RING_RVA: usize = 0x75E_0E98;
const RING_HEAD_OFF: usize = 0x5038;
const RING_TAIL_OFF: usize = 0x503C;
const RING_CAP: u32 = 0x100;

/// Minimum pending entries worth an early flush call.
const MIN_PENDING: u32 = 8;

static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);
static FLUSH_COUNT: AtomicU64 = AtomicU64::new(0);

fn pending_entries(head: u32, tail: u32) -> u32 {
    tail.wrapping_sub(head) % RING_CAP
}

fn should_flush(next_done: bool, pending: u32) -> bool {
    !next_done && pending >= MIN_PENDING
}

extern "system" fn before_give_turn(word_addr: usize) {
    let base = IMAGE_BASE.load(Relaxed);
    let record = word_addr - JOB_WORD_OFF;
    let ring = base + RING_RVA;
    // SAFETY: `record` is the title's job descriptor and `ring` is the graphics queue ring;
    // between the previous job completing and giving this job its turn, only the render thread
    // accesses the ring when running on one queue.
    let (next_done, pending) = unsafe {
        let done = ((record + JOB_DONE_OFF) as *const u8).read_volatile() != 0;
        let head = ((ring + RING_HEAD_OFF) as *const u32).read_volatile();
        let tail = ((ring + RING_TAIL_OFF) as *const u32).read_volatile();
        (done, pending_entries(head, tail))
    };
    if should_flush(next_done, pending) {
        // (How much the engine writes there is not known from its code: a number, or an address and a number. There is room for more than either.)
        let mut fence = [0u64; 8];
        // SAFETY: title's own queue-ring flush routine called from the render thread.
        let flush: extern "system" fn(usize, *mut u64) =
            unsafe { std::mem::transmute(base + FLUSH_RING_RVA) };
        flush(ring, fence.as_mut_ptr());
        let n = FLUSH_COUNT.fetch_add(1, Relaxed) + 1;
        if n == 1 || n == 1000 {
            tracing::info!("the engine: early command-list flush fired ({n} times so far; {SWITCH}=1)");
        }
    }
    // SAFETY: original `give_turn` routine with its untouched argument.
    let give_turn: extern "system" fn(usize) = unsafe { std::mem::transmute(base + GIVE_TURN_RVA) };
    give_turn(word_addr);
}

/// Installs the early command-list flush hook when `XIAOHU_NATIVE_EARLY_FLUSH=1` and the title runs on one queue.
///
/// # Safety
/// The retail image is mapped at `base`, no title threads are running yet, and `threads::recording_threads` has run.
pub(super) unsafe fn install(base: usize) {
    if !xiaohu_native_core::switch::on(SWITCH) {
        return;
    }
    if !super::threads::one_queue() {
        tracing::info!("the engine: early list flush ({SWITCH}=1) skipped because async compute queues are active");
        return;
    }
    let checks: [(usize, &[u8]); 8] = [
        (LOOP_RVA, &LOOP_BYTES),
        (GIVE_TURN_RVA, &GIVE_TURN_BYTES),
        (CLEAR_DONE.0, &CLEAR_DONE.1),
        (SET_DONE.0, &SET_DONE.1),
        (WAIT_THUNK.0, &WAIT_THUNK.1),
        (MAKE_EVENT.0, &MAKE_EVENT.1),
        (FLUSH_RING_RVA, &FLUSH_RING_BYTES),
        (APPEND_FLUSH_CALL.0, &APPEND_FLUSH_CALL.1),
    ];
    for (rva, expected) in checks {
        // SAFETY: verified offsets inside the mapped retail image.
        let actual = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) };
        if actual != expected {
            tracing::warn!("the engine: early list flush ({SWITCH}=1) skipped: byte mismatch at +{rva:#x}");
            return;
        }
    }
    IMAGE_BASE.store(base, Relaxed);
    // SAFETY: call site verified above; no title code runs yet.
    match unsafe { xiaohu_native_loader::call_site(base + TURN_CALL_RVA, &TURN_CALL_BYTES, before_give_turn as *const () as usize) } {
        Ok(()) => tracing::info!("the engine: early command-list flush active ({SWITCH}=1, threshold={MIN_PENDING})"),
        Err(e) => tracing::warn!("the engine: early list flush ({SWITCH}=1) failed: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_wrap_and_flush_policy() {
        assert_eq!(pending_entries(0, 0), 0);
        assert_eq!(pending_entries(10, 18), 8);
        assert_eq!(pending_entries(250, 4), 10);
        assert_eq!(pending_entries(0, 255), 255);
        assert!(should_flush(false, 8));
        assert!(should_flush(false, 31));
        assert!(!should_flush(false, 7));
        assert!(!should_flush(true, 20));
    }

    #[test]
    fn turn_call_offset_matches_loop_and_target() {
        assert_eq!(&LOOP_BYTES[TURN_CALL_RVA - LOOP_RVA..][..5], &TURN_CALL_BYTES);
        let rel = i32::from_le_bytes(TURN_CALL_BYTES[1..].try_into().unwrap()) as isize;
        assert_eq!((TURN_CALL_RVA + 5).wrapping_add_signed(rel), GIVE_TURN_RVA);
    }
}
