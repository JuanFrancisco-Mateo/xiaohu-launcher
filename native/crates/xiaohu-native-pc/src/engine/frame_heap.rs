//! Fast path for the title's per-frame bump allocator (`+0x3_1E30`), behind
//! `XIAOHU_NATIVE_PC_FRAME_HEAP_FAST=1` (off by default).
//!
//! The title's allocator runs two 64-bit divisions per call (GCD and alignment)
//! and performs a `lock cmpxchg` on the shared heap state word (`+0x77A_E340`)
//! across every recording thread. This detour computes the alignment LCM without
//! division for power-of-two and `0x30` alignments, serves small allocations
//! (`<= 1024` bytes) out of per-thread 8 KiB pieces with no atomic operations
//! (invalidated whenever the frame heaps turn), and falls back to the title's
//! original allocator when a heap is uninitialized, full, or given an unusual
//! alignment or size.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

const SWITCH: &str = "XIAOHU_NATIVE_PC_FRAME_HEAP_FAST";

const FRAMEHEAP_AT: usize = 0x3_1E30;
/// `push r15..rbx`; `sub rsp, 0x38` (16 bytes, no RIP-relative operands).
const FRAMEHEAP_ENTRY: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x38,
];

/// RIP-relative `lea` instructions inside `+0x3_1E30` naming the per-class
/// alignment table, per-heap bias, base, buffers, and state words.
const FRAMEHEAP_LEAS: [(usize, [u8; 7], usize); 5] = [
    (0x3_1E45, [0x48, 0x8D, 0x15, 0x74, 0x67, 0x1D, 0x06], 0x620_85C0),
    (0x3_1EB2, [0x48, 0x8D, 0x0D, 0xE7, 0xC3, 0x77, 0x07], 0x77A_E2A0),
    (0x3_1EB9, [0x48, 0x8D, 0x35, 0x50, 0xC4, 0x77, 0x07], 0x77A_E310),
    (0x3_1ECE, [0x48, 0x8D, 0x0D, 0xFB, 0xC2, 0x77, 0x07], 0x77A_E1D0),
    (0x3_1EE0, [0x48, 0x8D, 0x05, 0x59, 0xC4, 0x77, 0x07], 0x77A_E340),
];
const FRAMEHEAP_BUFFER_STRIDE: usize = 0x18;
const HEAPS: usize = 6;
const PIECE: u32 = 8192;
const SMALL: u32 = 1024;

type Alloc = extern "win64" fn(u64, u64, u64, u64, u64) -> u64;

static INSTALLED: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static TABLES: [AtomicUsize; 5] = [const { AtomicUsize::new(0) }; 5];
static EPOCH: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy)]
struct Piece {
    epoch: u32,
    start: u32,
    end: u32,
}

thread_local! {
    static PIECES: [[Cell<Piece>; 2]; HEAPS] = const {
        [const { [const { Cell::new(Piece { epoch: 0, start: 0, end: 0 }) }; 2] }; HEAPS]
    };
}

impl Piece {
    #[inline(always)]
    fn take(&mut self, size: u32, reverse: bool, delta: u64, align: u64) -> Option<u32> {
        if reverse {
            let top = self.end.checked_sub(size)? & 0xFFFF_FF80;
            let placed = u32::try_from(align_down(u64::from(top), delta, align)).ok()?;
            if placed > top || placed < self.start {
                return None;
            }
            self.end = placed;
            Some(placed)
        } else {
            let placed = u32::try_from(align_up(u64::from(self.start), delta, align)).ok()?;
            let end = placed.checked_add(size)?;
            if placed < self.start || end > self.end {
                return None;
            }
            self.start = end;
            Some(placed)
        }
    }
}

/// Called right after the title resets its frame heaps so thread-local pieces
/// are invalidated before the next frame's allocations begin.
#[inline]
pub(crate) fn turned() {
    if INSTALLED.load(Ordering::Relaxed) {
        let next = EPOCH.load(Ordering::Relaxed).wrapping_add(1).max(1);
        EPOCH.store(next, Ordering::Release);
    }
}

fn lea_target(at: usize, lea: &[u8; 7]) -> usize {
    let displacement = i32::from_le_bytes([lea[3], lea[4], lea[5], lea[6]]);
    (at + lea.len()).wrapping_add_signed(displacement as isize)
}

fn gcd(mut u: u64, mut v: u64) -> u64 {
    if u == 0 || v == 0 {
        return u | v;
    }
    let shift = (u | v).trailing_zeros();
    u >>= u.trailing_zeros();
    loop {
        v >>= v.trailing_zeros();
        if u > v {
            std::mem::swap(&mut u, &mut v);
        }
        v -= u;
        if v == 0 {
            return u << shift;
        }
    }
}

/// `table * caller / gcd`, wrapping as the title's `imul`/`div` do; `None` for
/// a zero alignment, which falls back to the title's original code.
#[inline(always)]
fn lcm(table: u64, caller: u64) -> Option<u64> {
    if table == 0 || caller == 0 {
        return None;
    }
    if table.is_power_of_two()
        && caller.is_power_of_two()
        && table.trailing_zeros() + caller.trailing_zeros() < 64
    {
        return Some(table.max(caller));
    }
    if table == 0x30 && caller.is_power_of_two() && caller <= 1 << 57 {
        return Some(if caller <= 16 { 0x30 } else { caller * 3 });
    }
    let value = table.wrapping_mul(caller) / gcd(table, caller);
    (value != 0).then_some(value)
}

#[inline(always)]
fn rem(x: u64, align: u64) -> u64 {
    if align.is_power_of_two() { x & (align - 1) } else { x % align }
}

#[inline(always)]
fn align_up(off: u64, delta: u64, align: u64) -> u64 {
    let sum = delta.wrapping_add(off);
    if rem(sum, align) == 0 {
        off
    } else {
        align
            .wrapping_add(off)
            .wrapping_sub(1)
            .wrapping_sub(rem(align.wrapping_add(sum).wrapping_sub(1), align))
    }
}

#[inline(always)]
fn align_down(off: u64, delta: u64, align: u64) -> u64 {
    off.wrapping_sub(rem(delta.wrapping_add(off), align))
}

fn bump(state: &AtomicU64, size: u32, reverse: bool, delta: u64, align: u64) -> Option<u32> {
    const MAX_OFFSET: u32 = i32::MAX as u32;
    if size > MAX_OFFSET || align == 0 || align > u64::from(MAX_OFFSET) {
        return None;
    }
    let mut seen = state.load(Ordering::Relaxed);
    loop {
        let fwd = seen as u32;
        let rev = (seen >> 32) as u32;
        if fwd > MAX_OFFSET || rev > MAX_OFFSET || fwd > rev {
            return None;
        }
        let (placed, next) = if reverse {
            let top = rev.checked_sub(size)? & 0xFFFF_FF80;
            let aligned = align_down(u64::from(top), delta, align);
            if aligned > u64::from(top) {
                return None;
            }
            let placed = u32::try_from(aligned).ok()?;
            if placed < fwd || placed > rev {
                return None;
            }
            (placed, u64::from(fwd) | (u64::from(placed) << 32))
        } else {
            let aligned = align_up(u64::from(fwd), delta, align);
            if aligned < u64::from(fwd) {
                return None;
            }
            let placed = u32::try_from(aligned).ok()?;
            let end = placed.checked_add(size)?;
            if end > MAX_OFFSET || end > rev {
                return None;
            }
            (placed, u64::from(end) | (u64::from(rev) << 32))
        };
        match state.compare_exchange_weak(seen, next, Ordering::AcqRel, Ordering::Relaxed) {
            Ok(_) => return Some(placed),
            Err(now) => {
                std::hint::spin_loop();
                seen = now;
            }
        }
    }
}

#[inline(always)]
fn small(
    state: &AtomicU64,
    heap: usize,
    size: u32,
    reverse: bool,
    delta: u64,
    align: u64,
) -> Option<u32> {
    if size == 0 || size > SMALL || align > u64::from(SMALL) || heap >= HEAPS {
        return None;
    }
    let epoch = EPOCH.load(Ordering::Acquire);
    if epoch == 0 {
        return None;
    }
    PIECES
        .try_with(|pieces| {
            let slot = &pieces[heap][usize::from(reverse)];
            let mut piece = slot.get();
            if piece.epoch == epoch {
                if let Some(placed) = piece.take(size, reverse, delta, align) {
                    slot.set(piece);
                    return Some(placed);
                }
            }
            let start = bump(state, PIECE, reverse, delta, 128)?;
            let end = start.checked_add(PIECE)?;
            piece = Piece { epoch, start, end };
            let placed = piece.take(size, reverse, delta, align);
            slot.set(piece);
            placed
        })
        .ok()
        .flatten()
}

#[cold]
#[inline(never)]
fn original(size: u64, reverse: u64, class: u64, align: u64, heap: u64) -> u64 {
    // SAFETY: `detour` published the relocated entry before the hook could be reached.
    let f = unsafe { std::mem::transmute::<usize, Alloc>(ORIGINAL.load(Ordering::Acquire)) };
    f(size, reverse, class, align, heap)
}

extern "win64" fn alloc(size: u64, reverse: u64, class: u64, align: u64, heap: u64) -> u64 {
    let heap_at = heap as u32 as usize;
    if heap_at >= HEAPS {
        return original(size, reverse, class, align, heap);
    }
    let table_addr = |i: usize| TABLES[i].load(Ordering::Relaxed);
    let (aligns, biases, bases, buffers, states) =
        (table_addr(0), table_addr(1), table_addr(2), table_addr(3), table_addr(4));
    // SAFETY: the title's alignment table, indexed by the class it passes.
    let class_align = unsafe { *((aligns + (class as u32 as usize) * 8) as *const u64) };
    let Some(align_lcm) = lcm(class_align, align) else {
        return original(size, reverse, class, align, heap);
    };
    // SAFETY: the title's per-heap arrays verified at install time, bounded by `HEAPS`.
    let (delta, heap_base, state) = unsafe {
        let bias = u64::from(*((biases + heap_at * 4) as *const u32));
        let heap_base = *((bases + heap_at * 8) as *const u64);
        let buffer = *((buffers + heap_at * FRAMEHEAP_BUFFER_STRIDE) as *const u64);
        let state = AtomicU64::from_ptr((states + heap_at * 8) as *mut u64);
        (bias.wrapping_add(heap_base).wrapping_sub(buffer), heap_base, state)
    };
    if heap_base == 0 {
        return original(size, reverse, class, align, heap);
    }
    let Some(size32) = u32::try_from(size).ok().filter(|&s| s <= i32::MAX as u32) else {
        return original(size, reverse, class, align, heap);
    };
    let reverse_end = reverse as u8 != 0;
    if let Some(offset) = small(state, heap_at, size32, reverse_end, delta, align_lcm) {
        super::gap::did(super::gap::Did::Room, 1, 1);
        return u64::from(offset).wrapping_add(heap_base);
    }
    super::gap::did(super::gap::Did::Room, 0, 1);
    match bump(state, size32, reverse_end, delta, align_lcm) {
        Some(offset) => u64::from(offset).wrapping_add(heap_base),
        None => original(size, reverse, class, align, heap),
    }
}

/// # Safety
/// `base` is the mapped title image and no title thread is running yet.
pub(super) unsafe fn install(base: usize) {
    if !xiaohu_native_core::switch::on(SWITCH) {
        return;
    }
    let leas_match = FRAMEHEAP_LEAS.iter().all(|&(at, expected, target)| {
        // SAFETY: by contract, `base` is the mapped retail image.
        let bytes = unsafe { std::slice::from_raw_parts((base + at) as *const u8, expected.len()) };
        bytes == expected && lea_target(at, &expected) == target
    });
    if !leas_match {
        tracing::warn!("the engine: {SWITCH}: frame heap instructions differ, left as it is");
        return;
    }
    for (slot, &(_, _, rva)) in TABLES.iter().zip(&FRAMEHEAP_LEAS) {
        slot.store(base + rva, Ordering::Relaxed);
    }
    // SAFETY: prologue verified by `detour`, no RIP-relative operands, matching signature.
    match unsafe {
        xiaohu_native_loader::detour(
            base + FRAMEHEAP_AT,
            &FRAMEHEAP_ENTRY,
            &[],
            alloc as *const () as usize,
            &ORIGINAL,
        )
    } {
        Ok(()) => {
            INSTALLED.store(true, Ordering::Release);
            tracing::info!("the engine: fast frame heap with per-thread pieces ({SWITCH}=0: not)");
        }
        Err(e) => tracing::warn!("the engine: without {SWITCH}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lea_targets_match_tables() {
        for &(at, lea, target) in &FRAMEHEAP_LEAS {
            assert_eq!(lea_target(at, &lea), target, "at {at:#x}");
        }
    }

    #[test]
    fn lcm_fast_and_general() {
        assert_eq!(lcm(0, 16), None);
        assert_eq!(lcm(16, 0), None);
        assert_eq!(lcm(16, 256), Some(256));
        assert_eq!(lcm(256, 16), Some(256));
        assert_eq!(lcm(0x30, 16), Some(0x30));
        assert_eq!(lcm(0x30, 32), Some(96));
        assert_eq!(lcm(0x30, 256), Some(768));
        assert_eq!(lcm(12, 18), Some(36));
    }

    #[test]
    fn align_up_and_down_match_offsets() {
        assert_eq!(align_up(0, 0, 256), 0);
        assert_eq!(align_up(1, 0, 256), 256);
        assert_eq!(align_up(16, 0x20, 0x30), 0x10);
        assert_eq!(align_down(0x180, 0, 256), 0x100);
        assert_eq!(align_down(0x100, 0x20, 0x30), 0x100);
    }

    #[test]
    fn bump_forward_and_reverse_respect_bounds() {
        let state = AtomicU64::new(0x0001_0000u64 << 32);
        let a = bump(&state, 64, false, 0, 256).unwrap();
        assert_eq!(a, 0);
        let b = bump(&state, 64, false, 0, 256).unwrap();
        assert_eq!(b, 256);
        let r = bump(&state, 128, true, 0, 256).unwrap();
        assert_eq!(r, 0xFF00);
        assert_eq!(bump(&state, 0x1_0000, false, 0, 16), None);
    }

    #[test]
    fn piece_suballocates_and_respects_epoch() {
        let mut p = Piece { epoch: 1, start: 0, end: PIECE };
        assert_eq!(p.take(64, false, 0, 256), Some(0));
        assert_eq!(p.take(64, false, 0, 256), Some(256));
        let mut pr = Piece { epoch: 1, start: 0, end: PIECE };
        assert_eq!(pr.take(128, true, 0, 256), Some(PIECE - 256));
        assert_eq!(pr.take(128, true, 0, 256), Some(PIECE - 512));
    }
}
