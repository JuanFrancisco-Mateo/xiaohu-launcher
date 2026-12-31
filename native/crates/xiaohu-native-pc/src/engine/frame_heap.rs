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
//!
//! Nobody gets it for now, switch or no switch: see [`SOUND`].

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

/// Whether the switch may put this in place. It may not: what is wrong is in the plan, and no small change mends it.
///
/// * A thread keeps what it does not use of its piece, up to [`PIECE`] bytes in each heap and from each end, and the rest of a piece that is too short
///   for what is asked is lost. A heap that just held a frame with the title's own code can run over with ours, and one that runs over stops the game
///   (`int3` at `+0x3_1F50` and `+0x3_202C`). How much is lost goes with what is asked for, so holding some of a heap back is no bound for it.
/// * `render::turns` writes down how much of a heap the card gets, and only then [`turning`] keeps pieces from being taken: one that is taken in between
///   is not copied. To call it earlier is not enough. While a heap turns, who asks goes to the title's code, which takes room all the same: he would
///   have to wait.
/// * Who got his room just before a turn may write into it behind it. [`BUMPING`] knows who takes room, not who still writes, and nobody says when he
///   is done.
const SOUND: bool = false;

type Alloc = extern "win64" fn(u64, u64, u64, u64, u64) -> u64;

static INSTALLED: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static TABLES: [AtomicUsize; 5] = [const { AtomicUsize::new(0) }; 5];
/// Even nonzero = open for allocations; odd = heap turn in progress; 0 = uninitialized.
static EPOCH: AtomicU32 = AtomicU32::new(0);
/// Number of threads currently inside a guarded `bump()` call; `turning()` drains this to 0.
static BUMPING: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy)]
struct Piece {
    epoch: u32,
    base: u64,
    start: u32,
    end: u32,
}

thread_local! {
    static PIECES: [[Cell<Piece>; 2]; HEAPS] = const {
        [const { [const { Cell::new(Piece { epoch: 0, base: 0, start: 0, end: 0 }) }; 2] }; HEAPS]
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

#[inline]
const fn next_turning_epoch(cur: u32) -> u32 {
    cur.wrapping_add(1) | 1
}

#[inline]
const fn next_turned_epoch(cur: u32) -> u32 {
    let step = if cur & 1 == 0 { 2 } else { 1 };
    let next = cur.wrapping_add(step) & !1;
    if next == 0 { 2 } else { next }
}

#[inline]
const fn epoch_open(epoch: u32) -> bool {
    epoch != 0 && (epoch & 1) == 0
}

struct BumpGuard<'a>(&'a AtomicU32);

impl Drop for BumpGuard<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

fn turning_with(epoch: &AtomicU32, bumping: &AtomicU32) {
    let cur = epoch.load(Ordering::Relaxed);
    epoch.store(next_turning_epoch(cur), Ordering::SeqCst);
    while bumping.load(Ordering::SeqCst) != 0 {
        std::hint::spin_loop();
    }
}

fn turned_with(epoch: &AtomicU32) {
    let cur = epoch.load(Ordering::Relaxed);
    epoch.store(next_turned_epoch(cur), Ordering::Release);
}

/// Called right before the title resets its frame heaps: marks a turn in
/// progress (odd epoch) so no thread reuses a previous-frame piece or enters
/// a bump, and waits for any in-flight bump to finish.
#[inline]
pub(crate) fn turning() {
    if INSTALLED.load(Ordering::Relaxed) {
        turning_with(&EPOCH, &BUMPING);
    }
}

/// Called right after the title resets its frame heaps so thread-local pieces
/// advance to a fresh even epoch before the next frame's allocations begin.
#[inline]
pub(crate) fn turned() {
    if INSTALLED.load(Ordering::Relaxed) {
        turned_with(&EPOCH);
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
#[allow(clippy::too_many_arguments)]
fn bump_guarded_with(
    epoch_word: &AtomicU32,
    bumping_word: &AtomicU32,
    expected_epoch: u32,
    state: &AtomicU64,
    size: u32,
    reverse: bool,
    delta: u64,
    align: u64,
) -> Option<u32> {
    if !epoch_open(expected_epoch) {
        return None;
    }
    bumping_word.fetch_add(1, Ordering::SeqCst);
    let _guard = BumpGuard(bumping_word);
    if epoch_word.load(Ordering::SeqCst) != expected_epoch {
        return None;
    }
    bump(state, size, reverse, delta, align)
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn small_with(
    epoch_word: &AtomicU32,
    bumping_word: &AtomicU32,
    expected_epoch: u32,
    heap_base: u64,
    state: &AtomicU64,
    heap: usize,
    size: u32,
    reverse: bool,
    delta: u64,
    align: u64,
) -> Option<u32> {
    if size == 0 || size > SMALL || align > u64::from(SMALL) || heap >= HEAPS || !epoch_open(expected_epoch) {
        return None;
    }
    PIECES
        .try_with(|pieces| {
            let slot = &pieces[heap][usize::from(reverse)];
            let mut piece = slot.get();
            if piece.epoch == expected_epoch && piece.base == heap_base {
                if let Some(placed) = piece.take(size, reverse, delta, align) {
                    if epoch_word.load(Ordering::Acquire) != expected_epoch {
                        return None;
                    }
                    slot.set(piece);
                    return Some(placed);
                }
            }
            let start = bump_guarded_with(epoch_word, bumping_word, expected_epoch, state, PIECE, reverse, delta, 128)?;
            let end = start.checked_add(PIECE)?;
            let mut fresh = Piece { epoch: expected_epoch, base: heap_base, start, end };
            let placed = fresh.take(size, reverse, delta, align)?;
            if epoch_word.load(Ordering::Acquire) != expected_epoch {
                return None;
            }
            slot.set(fresh);
            Some(placed)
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
    let epoch = EPOCH.load(Ordering::Acquire);
    if !epoch_open(epoch) {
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
        let bias = u64::from(((biases + heap_at * 4) as *const u32).read_volatile());
        let heap_base = ((bases + heap_at * 8) as *const u64).read_volatile();
        let buffer = ((buffers + heap_at * FRAMEHEAP_BUFFER_STRIDE) as *const u64).read_volatile();
        let state = AtomicU64::from_ptr((states + heap_at * 8) as *mut u64);
        (bias.wrapping_add(heap_base).wrapping_sub(buffer), heap_base, state)
    };
    if heap_base == 0 || EPOCH.load(Ordering::Acquire) != epoch {
        return original(size, reverse, class, align, heap);
    }
    let Some(size32) = u32::try_from(size).ok().filter(|&s| s <= i32::MAX as u32) else {
        return original(size, reverse, class, align, heap);
    };
    let reverse_end = reverse as u8 != 0;
    if let Some(offset) = small_with(&EPOCH, &BUMPING, epoch, heap_base, state, heap_at, size32, reverse_end, delta, align_lcm) {
        super::gap::did(super::gap::Did::Room, 1, 1);
        return u64::from(offset).wrapping_add(heap_base);
    }
    super::gap::did(super::gap::Did::Room, 0, 1);
    match bump_guarded_with(&EPOCH, &BUMPING, epoch, state, size32, reverse_end, delta, align_lcm) {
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
    if !SOUND {
        tracing::warn!(
            "the engine: {SWITCH} is asked for and not put in place: with it a frame heap could run over, which stops the game, and the card could miss data of a frame. The game's own code gives out the room"
        );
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

    /// A program with everything [`install`] looks for: it is asked for, and the code stays the title's.
    #[test]
    fn the_switch_changes_nothing_as_long_as_it_is_not_sound() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};
        // SAFETY: memory of the test's own, in which nothing is run; and no other test asks for this variable.
        unsafe {
            let room = VirtualAlloc(std::ptr::null(), 0x3_3000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            assert!(!room.is_null());
            let base = room.cast::<u8>();
            base.add(FRAMEHEAP_AT).cast::<[u8; 16]>().write_unaligned(FRAMEHEAP_ENTRY);
            for (at, lea, _) in FRAMEHEAP_LEAS {
                base.add(at).cast::<[u8; 7]>().write_unaligned(lea);
            }
            std::env::set_var(SWITCH, "1");
            install(base as usize);
            std::env::remove_var(SWITCH);
            assert_eq!(base.add(FRAMEHEAP_AT).cast::<[u8; 16]>().read_unaligned(), FRAMEHEAP_ENTRY);
            assert!(!INSTALLED.load(Ordering::Acquire));
            VirtualFree(room, 0, MEM_RELEASE);
        }
    }

    /// One reason why it is not ([`SOUND`]): eight threads ask for 64 bytes each, and a heap that is all but empty is full. Who mends that turns this around.
    #[test]
    fn pieces_fill_a_heap_that_has_room_enough_one_by_one() {
        const THREADS: u32 = 8;
        let (epoch, bumping) = (AtomicU32::new(2), AtomicU32::new(0));
        let [one_by_one, in_pieces] = [(); 2].map(|()| AtomicU64::new(u64::from(THREADS * PIECE) << 32));
        for _ in 0..THREADS {
            assert!(bump(&one_by_one, 64, false, 0, 64).is_some());
            let small = || small_with(&epoch, &bumping, 2, 0x1000_0000, &in_pieces, 3, 64, false, 0, 64);
            assert!(std::thread::scope(|s| s.spawn(small).join().unwrap()).is_some());
        }
        assert_eq!(bump(&one_by_one, 4096, false, 0, 64), Some(THREADS * 64));
        assert_eq!(bump(&in_pieces, 4096, false, 0, 64), None);
    }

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
        let mut p = Piece { epoch: 2, base: 0x1_0000, start: 0, end: PIECE };
        assert_eq!(p.take(64, false, 0, 256), Some(0));
        assert_eq!(p.take(64, false, 0, 256), Some(256));
        let mut pr = Piece { epoch: 2, base: 0x1_0000, start: 0, end: PIECE };
        assert_eq!(pr.take(128, true, 0, 256), Some(PIECE - 256));
        assert_eq!(pr.take(128, true, 0, 256), Some(PIECE - 512));
    }

    #[test]
    fn epoch_transitions_keep_turning_odd_and_turned_even_nonzero() {
        assert!(!epoch_open(0));
        let mut e = 0u32;
        for _ in 0..4 {
            let odd = next_turning_epoch(e);
            assert!(!epoch_open(odd) && odd & 1 == 1);
            let even = next_turned_epoch(odd);
            assert!(epoch_open(even) && even != e);
            e = even;
        }
        // Direct turned() without turning() also advances to a fresh even epoch.
        assert_eq!(next_turned_epoch(0), 2);
        assert_eq!(next_turned_epoch(2), 4);
        // Wraparound skips 0 so fast-path stays open after turning wraps.
        assert_eq!(next_turning_epoch(u32::MAX - 1), u32::MAX);
        assert_eq!(next_turned_epoch(u32::MAX), 2);
        assert_eq!(next_turned_epoch(u32::MAX - 1), 2);
    }

    #[test]
    fn small_rejects_turn_in_progress_and_base_change() {
        let epoch = AtomicU32::new(0);
        let bumping = AtomicU32::new(0);
        let state = AtomicU64::new(0x0010_0000u64 << 32);
        // Uninitialized (epoch 0) and turning (odd) must reject fast-path allocations.
        assert_eq!(small_with(&epoch, &bumping, 0, 0x10_0000, &state, 1, 64, false, 0, 64), None);
        turning_with(&epoch, &bumping);
        let odd = epoch.load(Ordering::Acquire);
        assert_eq!(small_with(&epoch, &bumping, odd, 0x10_0000, &state, 1, 64, false, 0, 64), None);
        // Open frame 1 at base 0x10_0000: fills a TLS piece and serves a second hit from it.
        turned_with(&epoch);
        let e1 = epoch.load(Ordering::Acquire);
        assert_eq!(small_with(&epoch, &bumping, e1, 0x10_0000, &state, 1, 64, false, 0, 64), Some(0));
        assert_eq!(small_with(&epoch, &bumping, e1, 0x10_0000, &state, 1, 64, false, 0, 64), Some(64));
        // If base changes unexpectedly under the same epoch, the cached piece is NOT reused (refills at PIECE).
        assert_eq!(small_with(&epoch, &bumping, e1, 0x20_0000, &state, 1, 64, false, 0, 64), Some(PIECE));
        // Next turn invalidates the TLS piece and resets the heap cleanly.
        turning_with(&epoch, &bumping);
        state.store(0x0010_0000u64 << 32, Ordering::Release);
        turned_with(&epoch);
        let e2 = epoch.load(Ordering::Acquire);
        assert_eq!(small_with(&epoch, &bumping, e2, 0x30_0000, &state, 1, 64, false, 0, 64), Some(0));
    }

    #[test]
    fn turning_drains_concurrent_bumps_without_stale_offsets() {
        const CAP: u32 = 0x0020_0000;
        let epoch = AtomicU32::new(2);
        let bumping = AtomicU32::new(0);
        let state = AtomicU64::new(u64::from(CAP) << 32);
        let base = AtomicU64::new(0x1000_0000);
        let stop = AtomicBool::new(false);
        std::thread::scope(|s| {
            let workers: Vec<_> = (0..3)
                .map(|_| {
                    s.spawn(|| {
                        while !stop.load(Ordering::Relaxed) {
                            let e = epoch.load(Ordering::Acquire);
                            if !epoch_open(e) {
                                std::hint::spin_loop();
                                continue;
                            }
                            let b = base.load(Ordering::Acquire);
                            if epoch.load(Ordering::Acquire) != e {
                                continue;
                            }
                            if let Some(off) = small_with(&epoch, &bumping, e, b, &state, 2, 128, false, 0, 64) {
                                assert!(off + 128 <= CAP);
                            }
                            if let Some(off) = bump_guarded_with(&epoch, &bumping, e, &state, 2048, false, 0, 64) {
                                assert!(off + 2048 <= CAP);
                            }
                        }
                    })
                })
                .collect();
            for turn in 1u64..=200 {
                turning_with(&epoch, &bumping);
                // (Not asked here whether `bumping` is nought: a worker that comes late counts itself in for a moment, sees the closed epoch and goes. An assert
                // that failed on it left the workers waiting for ever for the next epoch, and the test with them.)
                base.store(0x1000_0000 + turn * 0x100_0000, Ordering::Release);
                state.store(u64::from(CAP) << 32, Ordering::Release);
                turned_with(&epoch);
                std::thread::yield_now();
            }
            stop.store(true, Ordering::Relaxed);
            for w in workers {
                w.join().unwrap();
            }
        });
    }
}
