//! Thread-local batching for per-frame instance index allocation (`+0x4E4_62A0`),
//! behind `XIAOHU_NATIVE_PC_INSTANCE_BATCH=1` (off by default).
//!
//! Recording threads allocate instance indices one at a time via a `lock xadd`
//! on `+0x840_6478`. This detour claims blocks of 16 indices per thread while
//! plenty of room remains below the table limit (`+0x840_643C`), invalidating
//! cached blocks whenever the title resets the counter (`+0x30_71D0`) and
//! falling back to the title's original allocator near the limit.

use std::cell::Cell;
use std::sync::atomic::{AtomicU16, AtomicU32, AtomicUsize, Ordering};

const SWITCH: &str = "XIAOHU_NATIVE_PC_INSTANCE_BATCH";

const NEXT_AT: usize = 0x4E4_62A0;
const NEXT_END: usize = 0x4E4_62C1;
const NEXT_BLAKE3: &str = "cfa25e41a39b8c925b43f3afad56db763e2ddfcb13fbec9115d05ef731c82238";
/// `mov ax, 1; lock xadd word ptr [rip + 0x035C01CB], ax` (13 bytes, RIP-rel at +9 -> `+0x840_6478`).
const NEXT_ENTRY: [u8; 13] = [
    0x66, 0xB8, 0x01, 0x00, 0x66, 0xF0, 0x0F, 0xC1, 0x05, 0xCB, 0x01, 0x5C, 0x03,
];

const RESET_AT: usize = 0x30_71D0;
const RESET_END: usize = 0x30_71EF;
const RESET_BLAKE3: &str = "d783680ded7a14e5c20bf3cec21e1155469931435ec1cde7590a9bb11d61357f";
/// `xor eax, eax; mov word ptr [rip + 0x080FF2A5], ax` (9 bytes, RIP-rel at +5 -> `+0x840_647E`).
const RESET_ENTRY: [u8; 9] = [0x31, 0xC0, 0x66, 0x89, 0x05, 0xA5, 0xF2, 0x0F, 0x08];

const USED: usize = 0x840_6478;
const LIMIT: usize = 0x840_643C;
const BLOCK: u16 = 16;
const SPARE: u32 = 64 * BLOCK as u32;
const NONE: u32 = 0xFFFF;

static BASE: AtomicUsize = AtomicUsize::new(0);
static NEXT: AtomicUsize = AtomicUsize::new(0);
static RESET: AtomicUsize = AtomicUsize::new(0);
static EPOCH: AtomicU32 = AtomicU32::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Held {
    epoch: u32,
    next: u16,
    end: u16,
}

impl Held {
    #[inline(always)]
    fn take(&mut self, epoch: u32) -> Option<u32> {
        if self.epoch == epoch && self.next != self.end {
            let index = self.next;
            self.next += 1;
            Some(u32::from(index))
        } else {
            None
        }
    }

    #[inline(always)]
    fn refill(&mut self, epoch: u32, used: &AtomicU16, limit: u32) -> Option<u32> {
        let cap = limit.min(NONE);
        if u32::from(used.load(Ordering::Relaxed)) + SPARE < cap {
            let first = used.fetch_add(BLOCK, Ordering::SeqCst);
            *self = Held {
                epoch,
                next: first + 1,
                end: first + BLOCK,
            };
            Some(u32::from(first))
        } else {
            None
        }
    }
}

thread_local! {
    static HELD: Cell<Held> = const { Cell::new(Held { epoch: 0, next: 0, end: 0 }) };
}

type Next = unsafe extern "win64" fn() -> u32;
type Reset = unsafe extern "win64" fn();

unsafe extern "win64" fn next() -> u32 {
    let epoch = EPOCH.load(Ordering::Acquire);
    let mut held = HELD.get();
    if let Some(index) = held.take(epoch) {
        HELD.set(held);
        return index;
    }
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: `USED` and `LIMIT` belong to the mapped retail image verified at install time.
    let (used, limit) = unsafe {
        let used = AtomicU16::from_ptr((base + USED) as *mut u16);
        let limit = ((base + LIMIT) as *const u32).read();
        (used, limit)
    };
    if let Some(index) = held.refill(epoch, used, limit) {
        HELD.set(held);
        return index;
    }
    // SAFETY: `detour` published the relocated entry before this hook could run.
    unsafe { std::mem::transmute::<usize, Next>(NEXT.load(Ordering::Acquire))() }
}

unsafe extern "win64" fn reset() {
    // SAFETY: `detour` published the relocated entry before this hook could run.
    unsafe { std::mem::transmute::<usize, Reset>(RESET.load(Ordering::Acquire))() };
    EPOCH.fetch_add(1, Ordering::AcqRel);
}

/// # Safety
/// `base..base + end` is mapped readable code.
unsafe fn matches_hash(base: usize, start: usize, end: usize, expected: &str) -> bool {
    // SAFETY: caller guarantees the range is mapped.
    let code = unsafe { std::slice::from_raw_parts((base + start) as *const u8, end - start) };
    blake3::hash(code).to_hex().as_str() == expected
}

/// # Safety
/// `base` is the mapped title image and no title thread is running yet.
pub(super) unsafe fn install(base: usize) {
    if !xiaohu_native_core::switch::on(SWITCH) {
        return;
    }
    // SAFETY: by contract, `base` is the mapped retail image.
    let ok = unsafe {
        matches_hash(base, NEXT_AT, NEXT_END, NEXT_BLAKE3)
            && matches_hash(base, RESET_AT, RESET_END, RESET_BLAKE3)
    };
    if !ok {
        tracing::warn!("the engine: {SWITCH}: instance index code differs, left as it is");
        return;
    }
    BASE.store(base, Ordering::Relaxed);
    // SAFETY: prologues and RIP-relative offsets verified above and checked again by `detour`.
    if let Err(e) = unsafe {
        xiaohu_native_loader::detour(
            base + RESET_AT,
            &RESET_ENTRY,
            &[5],
            reset as *const () as usize,
            &RESET,
        )
    } {
        tracing::warn!("the engine: without {SWITCH}: reset detour: {e}");
        return;
    }
    // SAFETY: as above.
    match unsafe {
        xiaohu_native_loader::detour(
            base + NEXT_AT,
            &NEXT_ENTRY,
            &[9],
            next as *const () as usize,
            &NEXT,
        )
    } {
        Ok(()) => {
            tracing::info!("the engine: instance indices batched in blocks of {BLOCK} ({SWITCH}=0: not)");
        }
        Err(e) => tracing::warn!("the engine: without {SWITCH}: next detour: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rip_relative_targets_match_globals() {
        let next_disp = i32::from_le_bytes(NEXT_ENTRY[9..13].try_into().unwrap());
        assert_eq!((NEXT_AT + NEXT_ENTRY.len()).wrapping_add_signed(next_disp as isize), USED);
        let reset_disp = i32::from_le_bytes(RESET_ENTRY[5..9].try_into().unwrap());
        assert_eq!(
            (RESET_AT + RESET_ENTRY.len()).wrapping_add_signed(reset_disp as isize),
            0x840_647E,
        );
    }

    #[test]
    fn held_batches_rolls_epoch_and_stops_near_limit() {
        let used = AtomicU16::new(0);
        let mut held = Held { epoch: 0, next: 0, end: 0 };
        assert_eq!(held.refill(1, &used, 4096), Some(0));
        assert_eq!(used.load(Ordering::Relaxed), BLOCK);
        for expected in 1..u32::from(BLOCK) {
            assert_eq!(held.take(1), Some(expected));
        }
        assert_eq!(held.take(1), None);
        // Epoch rollover invalidates any remaining cached indices.
        assert_eq!(held.refill(1, &used, 4096), Some(u32::from(BLOCK)));
        assert_eq!(held.take(2), None);
        // Near limit: refuses batching so caller falls back to the title's atomic increment.
        used.store(4000, Ordering::Relaxed);
        assert_eq!(held.refill(2, &used, 4096), None);
    }
}
