//! Opt-in skeleton detail-level (LOD) lock for 3D replay capture and playback.
//!
//! Strictly opt-in behind `XIAOHU_EDITOR_POSE_HOLD_LEVEL=recorded|lod0`
//! (default OFF when unset / `0` / `off`: zero detour installed, zero RCU state
//! allocated, zero bytes patched, exact behavior of today preserved).
//!
//! Retail 1.0.2.1 title evidence (`[C]` = verified in PE disassembly & bytes):
//! - Central LOD component `comp_0xabbe8d0` (ctor `0x38dab0`, vtable `0x633ba40`)
//!   registers a `0xe0`-byte slot (`comp + 0x20`) into the 4-bucket global LOD
//!   manager at `0x14983bd10` (stride `0xe8`; peds `[ent+0x30]==3` map to bucket 1
//!   at `0x14983bdf8` via `0x38dc00`/`0x633dff8[3-2]=1`, initialized at `0x5a5fdf9`
//!   with `[bucket1+0x4c]=1` skel writeback and `[bucket1+0x4d]=1` draw writeback).
//! - Per-frame update `0x10e42f0` -> `0x10e4350` -> `0x10e4630`:
//!   1. `0x4eebcb0` -> `0x2b97230` computes raw `skel_lod` (`+0x78`) and `draw_lod`
//!      (`+0x84`) from independent scores and thresholds (`0x9251b80`, defaults
//!      `[10, 20, 60, 60, 120]` m at `0x61662c0`).
//!   2. `0x10e4630` sorts the bucket by distance and applies separate global per-LOD
//!      budgets (`0x9251c90` skeleton vs `0x9251ca4` draw), demoting excess peds
//!      even when per-frame override flags (`comp + 0xe2`) were set.
//!   3. Sole writeback `0x55b53d0(rcx = src_pool_slot, rdx = &bucket+0x44, r8 = dst_comp_slot)`
//!      called ONLY at `0x10e53f6`, copies `skel_lod` (`[src+0x78]` -> `[dst+0x78]` =
//!      `[comp+0x98]`) when `[flags+0x08] == 1` and copies dirty byte `[src+0xc9]`.
//!   4. Immediately after `0x55b53d0` returns (`0x10e5403..0x10e5432`), if
//!      `[bucket+0x4c] == 1` and `[src+0xc9] & 0x02 != 0`, `0x10e4630` calls
//!      `0x5df430([ent+0x9c], [0x9a62ed9])`, scheduling the title's own safe main-thread
//!      appliers (`0x2b97830` case `dl == 8` checking `[comp+0x11c]` vs `[comp+0x98]`,
//!      and `0x3e67eb0..0x3e69110`) to call `0x6f6ad0(skel_comp, [comp+0x98])` ->
//!      `0x53883b0` (skeleton LOD rebuild) + `0x4da4db0` + `0x51e6af0` + `0x21159f0`.
//! - Exact per-LOD mapped joint counts (`[C]` `0x5388850`): each `crSkeletonData`
//!   descriptor stores `u16 mapped_at_lod[5]` at `+0x6e + lod * 2`, so summing across
//!   `0..desc_count` yields exact `M(lod)` for `lod in 0..5` with zero heuristics.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, OnceLock};

use xiaohu_core::mod_api::{PUPPET_POSE_BONES_ACCUM_ONLY, PUPPET_POSE_BONES_DUAL_BANK};

use super::{natives, pose};

/// Retail 1.0.2.1 sole LOD manager writeback function (`[C]`, sole caller `0x10e53f6`).
pub const LOD_WRITEBACK_RVA: usize = 0x055B_53D0;
/// Verified 16-byte clean prologue (`vmovss xmm0,[rcx+0x4c]; vmovss [r8+0x4c],xmm0;
/// vmovaps xmm0,[rcx+0x50]`; 3 whole instructions, zero RIP-relative operands, `[C]`).
pub const LOD_WRITEBACK_PROLOGUE: [u8; 16] = [
    0xC5, 0xFA, 0x10, 0x41, 0x4C, 0xC4, 0xC1, 0x7A, 0x11, 0x40, 0x4C, 0xC5, 0xF8, 0x28, 0x41, 0x50,
];

/// Verified offsets inside `0x55b53d0` / `0x10e4630` / `0x2b97830` (`[C]`).
const POOL_SLOT_ENTITY_HOLDER_OFF: usize = 0x40;
const SLOT_SKEL_LOD_OFF: usize = 0x78;
const SLOT_DIRTY_FLAGS_OFF: usize = 0xC9;
const DIRTY_SKEL_LOD_BIT: u8 = 0x02;
const BUCKET_FLAGS_WRITE_SKEL_OFF: usize = 0x08;
/// `[comp + 0x11c]` viewed from `dst = comp + 0x20` (`[C]` `0x38db03`, `0x2b97876`).
const DST_APPLIED_SKEL_LOD_OFF: usize = 0xFC;
/// Sentinel value (`> 4`) written to `[comp + 0x11c]` only when `[skel + 0x1df]` disagrees
/// with `want_lod` while `[comp + 0x11c]` already matched `want_lod`, forcing `0x2b97830`
/// to re-invoke `0x6f6ad0`.
const APPLIED_LOD_FORCE_REFRESH: u32 = 0xFF;

/// Verified `crSkeleton` / `crSkeletonData` offsets (`[C]` `0x5388850`, `0x6f6ad0`).
const SKEL_LEVELS: usize = 5;
const SKEL_DESC_COUNT_OFF: usize = 0x14;
const SKEL_DESCS_OFF: usize = 0x18;
const SKEL_MAX_DESCS: usize = (0x1D4 - 0x18) / 8; // 55
const SKEL_FLAGS_OFF: usize = 0x1DE;
const SKEL_FLAG_HAS_LODS: u8 = 0x01;
const SKEL_LOD_OFF: usize = 0x1DF;
const DESC_LEVEL_COUNTS_OFF: usize = 0x6E;

/// Maximum simultaneous entities held in the lock-free RCU table (32 capture + 32 puppets).
pub const MAX_HOLD_ENTITIES: usize = 64;
const RCU_GENS: usize = 4;
const MAX_HOLD_LOGS: u64 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LodHoldMode {
    /// Default: zero hook installed, zero overhead, exact behavior of today.
    Off,
    /// Hold each played-back double at the exact skeleton LOD its recording was taken at.
    Recorded,
    /// Hold both recorded live/Director people (during capture) and doubles at skeleton LOD 0.
    Lod0,
}

impl LodHoldMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Recorded => "recorded",
            Self::Lod0 => "lod0",
        }
    }
}

/// Parses `XIAOHU_EDITOR_POSE_HOLD_LEVEL`.
/// `0` / `off` / empty / unset -> `Off`; `recorded` -> `Recorded`; `lod0` / `high` -> `Lod0`.
pub fn parse_mode(raw: Option<&str>) -> LodHoldMode {
    match raw.map(str::trim).unwrap_or("") {
        s if s.eq_ignore_ascii_case("recorded") => LodHoldMode::Recorded,
        s if s.eq_ignore_ascii_case("lod0") || s.eq_ignore_ascii_case("high") => LodHoldMode::Lod0,
        _ => LodHoldMode::Off,
    }
}

static MODE: LazyLock<LodHoldMode> = LazyLock::new(|| {
    let val = std::env::var("XIAOHU_EDITOR_POSE_HOLD_LEVEL").ok();
    parse_mode(val.as_deref())
});

static INSTALLED: AtomicBool = AtomicBool::new(false);
static WRITEBACK_ORIG: AtomicUsize = AtomicUsize::new(0);
static HELD_HITS_ALL: AtomicU64 = AtomicU64::new(0);
static FORCED_CHANGES_ALL: AtomicU64 = AtomicU64::new(0);
static LOGGED_COUNT: AtomicU64 = AtomicU64::new(0);

#[inline]
pub fn mode() -> LodHoldMode {
    *MODE
}

#[inline]
pub fn is_active() -> bool {
    INSTALLED.load(Ordering::Acquire)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HoldEntry {
    pub ent: usize,
    pub skel: usize,
    pub want_lod: u8,
}

struct GenSlot {
    readers: AtomicUsize,
    count: AtomicUsize,
    entries: UnsafeCell<[HoldEntry; MAX_HOLD_ENTITIES]>,
}

// SAFETY: `entries` is written exclusively by the single publisher while `readers == 0`
// on an inactive generation before publishing `active_gen` with Release semantics.
unsafe impl Sync for GenSlot {}

impl GenSlot {
    fn new() -> Self {
        Self {
            readers: AtomicUsize::new(0),
            count: AtomicUsize::new(0),
            entries: UnsafeCell::new([HoldEntry::default(); MAX_HOLD_ENTITIES]),
        }
    }
}

/// 4-generation lock-free RCU table mapping `entity_ptr -> (skel_ptr, want_lod)`.
pub struct HoldRcu {
    active_gen: AtomicUsize,
    active_count: AtomicUsize,
    gens: [GenSlot; RCU_GENS],
}

impl HoldRcu {
    pub fn new() -> Self {
        Self {
            active_gen: AtomicUsize::new(0),
            active_count: AtomicUsize::new(0),
            gens: std::array::from_fn(|_| GenSlot::new()),
        }
    }

    #[inline]
    pub fn active_count(&self) -> usize {
        self.active_count.load(Ordering::Acquire)
    }

    /// Wait-free reader lookup. Calls `f` while holding a generation reader pin.
    #[inline]
    pub fn lookup(&self, ent: usize) -> Option<HoldEntry> {
        if ent == 0 || self.active_count.load(Ordering::Acquire) == 0 {
            return None;
        }
        // Counted in first, then asked again whether it is still the one: a reader held up in
        // between could have counted itself into a table that is being written by now.
        let slot = loop {
            let g = self.active_gen.load(Ordering::SeqCst) % RCU_GENS;
            let slot = &self.gens[g];
            slot.readers.fetch_add(1, Ordering::SeqCst);
            if self.active_gen.load(Ordering::SeqCst) % RCU_GENS == g {
                break slot;
            }
            slot.readers.fetch_sub(1, Ordering::Release);
        };
        let n = slot.count.load(Ordering::Acquire).min(MAX_HOLD_ENTITIES);
        // SAFETY: `readers > 0` pins this generation immutable for the duration of the scan.
        let entries = unsafe { &*slot.entries.get() };
        let mut found = None;
        for entry in &entries[..n] {
            if entry.ent == ent {
                found = Some(*entry);
                break;
            }
        }
        slot.readers.fetch_sub(1, Ordering::Release);
        found
    }

    /// Single-writer publish on the script thread.
    pub fn publish(&self, items: &[HoldEntry]) {
        let cur = self.active_gen.load(Ordering::SeqCst) % RCU_GENS;
        let spare = || {
            (1..RCU_GENS)
                .map(|step| (cur + step) % RCU_GENS)
                .find(|&g| self.gens[g].readers.load(Ordering::SeqCst) == 0)
        };
        let Some(next) = (0..10_000).find_map(|_| {
            std::hint::spin_loop();
            spare()
        }) else {
            // Nobody is held by a table that cannot be renewed.
            self.active_count.store(0, Ordering::Release);
            return;
        };
        let slot = &self.gens[next];
        let n = items.len().min(MAX_HOLD_ENTITIES);
        // SAFETY: `next` is inactive and has zero readers.
        let dst = unsafe { &mut *slot.entries.get() };
        for (i, item) in items.iter().take(n).enumerate() {
            dst[i] = *item;
        }
        slot.count.store(n, Ordering::Release);
        self.active_gen.store(next, Ordering::SeqCst);
        self.active_count.store(n, Ordering::Release);
    }

    /// Publishes an empty table and waits briefly for any in-flight `0x55b53d0` readers
    /// on previous generations to finish before entities are deleted or torn down.
    pub fn clear_and_sync(&self) {
        if self.active_count.load(Ordering::Acquire) == 0 {
            return;
        }
        self.active_count.store(0, Ordering::Release);
        self.publish(&[]);
        for slot in &self.gens {
            for _ in 0..10_000 {
                if slot.readers.load(Ordering::Acquire) == 0 {
                    break;
                }
                std::hint::spin_loop();
            }
        }
    }
}

static HOLD_RCU: OnceLock<Box<HoldRcu>> = OnceLock::new();

#[inline]
fn plausible_user_addr(p: usize) -> bool {
    (0x0001_0000..0x0000_8000_0000_0000).contains(&p)
}

/// Resolves exact mapped joint counts `[M(0)..M(4)]` directly from `crSkeletonData::+0x6e[lod]`
/// (`[C]` `0x5388850`), verifying that `counts[hdr.lod_level] == hdr.mapped_m`.
///
/// # Safety
/// `hdr` was just validated on the script thread for live entity `ent`.
pub unsafe fn read_level_counts(hdr: &pose::SkeletonHeader, ent: usize) -> Option<[usize; SKEL_LEVELS]> {
    let (holder, groups) = if hdr.desc_count > 0 && (hdr.desc_count as usize) <= SKEL_MAX_DESCS {
        (hdr.skel_ptr, hdr.desc_count as usize)
    } else {
        if !natives::plausible_ptr(ent) {
            return None;
        }
        let creature = unsafe { natives::read_u64(ent + 0xD8) as usize };
        if !natives::plausible_ptr(creature) {
            return None;
        }
        let visual = unsafe { natives::read_u64(creature + 0x80) as usize };
        if !natives::plausible_ptr(visual) {
            return None;
        }
        let skel = unsafe { natives::read_u64(visual + 0x40) as usize };
        if !natives::plausible_ptr(skel) {
            return None;
        }
        let count = unsafe { natives::read_u32(skel + SKEL_DESC_COUNT_OFF) as usize };
        if count == 0 || count > SKEL_MAX_DESCS {
            return None;
        }
        (skel, count)
    };

    let mut counts = [0usize; SKEL_LEVELS];
    for g in 0..groups {
        let desc = unsafe { natives::read_u64(holder + SKEL_DESCS_OFF + g * 8) as usize };
        if !natives::plausible_ptr(desc) {
            return None;
        }
        for (lod, acc) in counts.iter_mut().enumerate() {
            let c = unsafe { *((desc + DESC_LEVEL_COUNTS_OFF + lod * 2) as *const u16) };
            *acc = acc.saturating_add(usize::from(c));
        }
    }
    let cur = usize::from(hdr.lod_level);
    if cur >= SKEL_LEVELS || counts[0] == 0 || counts[cur] != hdr.mapped_m as usize {
        return None;
    }
    Some(counts)
}

/// Computes the single-bank mapped bone count represented by a recorded pose payload.
pub fn recorded_mapped_count(
    recorded_len: usize,
    pose_flags: u32,
    live_m: usize,
    max_level_m: usize,
) -> usize {
    if recorded_len == 0 {
        return 0;
    }
    if (pose_flags & PUPPET_POSE_BONES_DUAL_BANK) != 0 {
        if recorded_len >= 3 && recorded_len % 2 == 1 {
            return (recorded_len - 1) / 2;
        }
        return 0;
    }
    if (pose_flags & PUPPET_POSE_BONES_ACCUM_ONLY) != 0 {
        return recorded_len;
    }
    if live_m > 0 && recorded_len == 2 * live_m + 1 {
        return live_m;
    }
    if recorded_len > max_level_m && recorded_len >= 3 && recorded_len % 2 == 1 {
        return (recorded_len - 1) / 2;
    }
    recorded_len
}

/// Picks the exact skeleton LOD (`0..=4`) whose mapped joint count equals the recorded pose's
/// joint count, preferring `live_lod` on ties. Returns `None` if no LOD matches exactly (e.g.,
/// when a double wears a different outfit whose joint count differs).
pub fn match_exact_level(
    counts: &[usize; SKEL_LEVELS],
    live_lod: u8,
    live_m: u32,
    recorded_len: usize,
    pose_flags: u32,
) -> Option<u8> {
    let cur = usize::from(live_lod);
    if cur >= SKEL_LEVELS || counts[0] == 0 || counts[cur] != live_m as usize {
        return None;
    }
    let rec_m = recorded_mapped_count(recorded_len, pose_flags, live_m as usize, counts[0]);
    if rec_m == 0 {
        return None;
    }
    if counts[cur] == rec_m {
        return Some(live_lod);
    }
    counts
        .iter()
        .position(|&c| c == rec_m)
        .map(|lod| lod as u8)
}

/// Resolves the target LOD for a played-back double under the active `LodHoldMode`.
///
/// # Safety
/// `hdr` was just validated on the script thread for live entity `ent`.
pub unsafe fn target_lod_for_override(
    hdr: &pose::SkeletonHeader,
    ent: usize,
    recorded_len: usize,
    pose_flags: u32,
) -> Option<u8> {
    match mode() {
        LodHoldMode::Off => None,
        LodHoldMode::Lod0 => Some(0),
        LodHoldMode::Recorded => {
            let counts = unsafe { read_level_counts(hdr, ent) }?;
            match_exact_level(&counts, hdr.lod_level, hdr.mapped_m, recorded_len, pose_flags)
        }
    }
}

/// Core testable handler for `0x55b53d0(src, flags, dst)`.
/// Returns `true` if the entity was in the hold table and its skeleton LOD writeback was guided.
///
/// # Safety
/// `src`, `flags`, and `dst` are valid pointers from `0x10e53f6` (or synthetic unit-test buffers).
pub unsafe fn handle_lod_writeback<F>(
    rcu: &HoldRcu,
    src: usize,
    flags: usize,
    dst: usize,
    call_original: F,
) -> bool
where
    F: FnOnce(usize, usize, usize),
{
    if rcu.active_count() == 0
        || !natives::plausible_ptr(src)
        || !natives::plausible_ptr(dst)
        || !plausible_user_addr(flags)
    {
        call_original(src, flags, dst);
        return false;
    }
    // `[flags + 0x08] == 1` (`[bucket + 0x4c]`) enables skeleton LOD writeback (`0x55b53fc`,
    // `0x10e5403`). Note `flags = &bucket + 0x44` is 4-byte aligned, not 8-byte aligned.
    if unsafe { natives::read_u8(flags + BUCKET_FLAGS_WRITE_SKEL_OFF) } != 1 {
        call_original(src, flags, dst);
        return false;
    }
    let holder = unsafe { natives::read_u64(src + POOL_SLOT_ENTITY_HOLDER_OFF) as usize };
    if !natives::plausible_ptr(holder) {
        call_original(src, flags, dst);
        return false;
    }
    let ent = unsafe { natives::read_u64(holder) as usize };
    let Some(entry) = rcu.lookup(ent) else {
        call_original(src, flags, dst);
        return false;
    };
    let want = entry.want_lod;
    if usize::from(want) >= SKEL_LEVELS {
        call_original(src, flags, dst);
        return false;
    }

    let engine_lod = unsafe { natives::read_u8(src + SLOT_SKEL_LOD_OFF) };
    let prev_dst = unsafe { natives::read_u8(dst + SLOT_SKEL_LOD_OFF) };
    let applied = unsafe { natives::read_u32(dst + DST_APPLIED_SKEL_LOD_OFF) };
    // The entity is the title's own of this moment; the skeleton is of the last script tick, and
    // gone if the person was dressed anew since.
    let still_theirs = unsafe { natives::pieces_skeleton_ptr(ent) } == entry.skel;
    let (has_lods, actual_lod) = if still_theirs && natives::plausible_ptr(entry.skel) {
        let skel_flags = unsafe { natives::read_u8(entry.skel + SKEL_FLAGS_OFF) };
        let cur_lod = unsafe { natives::read_u8(entry.skel + SKEL_LOD_OFF) };
        ((skel_flags & SKEL_FLAG_HAS_LODS) != 0, cur_lod)
    } else {
        (false, want)
    };

    // Override the single skeleton-LOD byte in the pool record before `0x55b53d0` copies it
    // to `[dst + 0x78]` (`[comp + 0x98]`).
    unsafe { *((src + SLOT_SKEL_LOD_OFF) as *mut u8) = want };

    let skel_mismatch = has_lods && actual_lod != want;
    let need_apply = prev_dst != want || applied != u32::from(want) || skel_mismatch;
    let dirty_ptr = (src + SLOT_DIRTY_FLAGS_OFF) as *mut u8;
    let dirty = unsafe { *dirty_ptr };
    if need_apply {
        // Ensure `0x10e540a` sees dirty bit 2 and invokes `0x5df430` -> `0x2b97830` -> `0x6f6ad0`.
        unsafe { *dirty_ptr = dirty | DIRTY_SKEL_LOD_BIT };
        if skel_mismatch && applied == u32::from(want) {
            unsafe { *((dst + DST_APPLIED_SKEL_LOD_OFF) as *mut u32) = APPLIED_LOD_FORCE_REFRESH };
        }
    } else {
        // Clear any spurious dirty bit set at `0x10e53e2` when `engine_lod != prev_dst == want`.
        unsafe { *dirty_ptr = dirty & !DIRTY_SKEL_LOD_BIT };
    }

    let total_held = HELD_HITS_ALL.fetch_add(1, Ordering::Relaxed) + 1;
    if engine_lod != want || need_apply {
        FORCED_CHANGES_ALL.fetch_add(1, Ordering::Relaxed);
        let n = LOGGED_COUNT.fetch_add(1, Ordering::Relaxed);
        if n < MAX_HOLD_LOGS {
            tracing::info!(
                mode = mode().as_str(),
                want_lod = want,
                engine_lod,
                prev_lod = prev_dst,
                skel_lod = actual_lod,
                applied_lod = applied,
                dirty_set = need_apply,
                total_held,
                "scene-lod-hold: skeleton detail level held"
            );
        }
    }

    call_original(src, flags, dst);
    true
}

unsafe extern "system" fn lod_writeback_detour(src: usize, flags: usize, dst: usize) {
    let orig: unsafe extern "system" fn(usize, usize, usize) =
        unsafe { std::mem::transmute(WRITEBACK_ORIG.load(Ordering::Acquire)) };
    if !super::is_world_ready() {
        unsafe { orig(src, flags, dst) };
        return;
    }
    let Some(rcu) = HOLD_RCU.get() else {
        unsafe { orig(src, flags, dst) };
        return;
    };
    unsafe {
        handle_lod_writeback(rcu, src, flags, dst, |s, f, d| orig(s, f, d));
    }
}

/// Installs the `0x55b53d0` writeback detour before title threads start.
/// Does NOTHING when `XIAOHU_EDITOR_POSE_HOLD_LEVEL` is unset / `0` / `off`.
///
/// # Safety
/// `base` is the mapped verified retail 1.0.2.1 title image and no title thread is running yet.
pub unsafe fn install(base: usize, size: usize) -> bool {
    let m = mode();
    if m == LodHoldMode::Off {
        return false;
    }
    if size <= LOD_WRITEBACK_RVA + LOD_WRITEBACK_PROLOGUE.len() {
        tracing::warn!("scene-lod-hold: image too small for 0x55b53d0 detour");
        return false;
    }
    let _ = HOLD_RCU.get_or_init(|| Box::new(HoldRcu::new()));
    match unsafe {
        xiaohu_loader::detour(
            base + LOD_WRITEBACK_RVA,
            &LOD_WRITEBACK_PROLOGUE,
            &[],
            lod_writeback_detour as *const () as usize,
            &WRITEBACK_ORIG,
        )
    } {
        Ok(()) => {
            INSTALLED.store(true, Ordering::Release);
            tracing::info!(
                mode = m.as_str(),
                rva = format_args!("{LOD_WRITEBACK_RVA:#x}"),
                "scene-lod-hold: installed 0x55b53d0 skeleton LOD writeback detour"
            );
            true
        }
        Err(err) => {
            tracing::warn!(
                mode = m.as_str(),
                "scene-lod-hold: 0x55b53d0 detour unavailable: {err}"
            );
            false
        }
    }
}

/// Publishes the active list of held `(ent, skel, want_lod)` entries on the script thread.
pub fn publish(entries: &[HoldEntry]) {
    if !is_active() {
        return;
    }
    if let Some(rcu) = HOLD_RCU.get() {
        rcu.publish(entries);
    }
}

/// Clears all held entities and waits for any in-flight `0x55b53d0` readers to finish.
pub fn clear_all() {
    if !is_active() {
        return;
    }
    if let Some(rcu) = HOLD_RCU.get() {
        rcu.clear_and_sync();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_u8(buf: &mut [u64], byte_off: usize, val: u8) {
        let p = (buf.as_mut_ptr() as *mut u8).wrapping_add(byte_off);
        unsafe { *p = val };
    }

    fn read_u8(buf: &[u64], byte_off: usize) -> u8 {
        let p = (buf.as_ptr() as *const u8).wrapping_add(byte_off);
        unsafe { *p }
    }

    fn write_u16(buf: &mut [u64], byte_off: usize, val: u16) {
        let p = (buf.as_mut_ptr() as *mut u8).wrapping_add(byte_off) as *mut u16;
        unsafe { p.write_unaligned(val) };
    }

    fn write_u32(buf: &mut [u64], byte_off: usize, val: u32) {
        let p = (buf.as_mut_ptr() as *mut u8).wrapping_add(byte_off) as *mut u32;
        unsafe { p.write_unaligned(val) };
    }

    fn read_u32(buf: &[u64], byte_off: usize) -> u32 {
        let p = (buf.as_ptr() as *const u8).wrapping_add(byte_off) as *const u32;
        unsafe { p.read_unaligned() }
    }

    fn write_u64(buf: &mut [u64], byte_off: usize, val: u64) {
        let p = (buf.as_mut_ptr() as *mut u8).wrapping_add(byte_off) as *mut u64;
        unsafe { p.write_unaligned(val) };
    }

    /// Mimics retail `0x55b53d0`: copies `skel_lod` (`+0x78`) and `dirty_flags` (`+0xc9`)
    /// from `src` to `dst` when `[flags + 0x08] == 1`.
    unsafe fn fake_orig_writeback(src: usize, flags: usize, dst: usize) {
        if unsafe { *((flags + BUCKET_FLAGS_WRITE_SKEL_OFF) as *const u8) } == 1 {
            let lod = unsafe { *((src + SLOT_SKEL_LOD_OFF) as *const u8) };
            unsafe { *((dst + SLOT_SKEL_LOD_OFF) as *mut u8) = lod };
        }
        let dirty = unsafe { *((src + SLOT_DIRTY_FLAGS_OFF) as *const u8) };
        unsafe { *((dst + SLOT_DIRTY_FLAGS_OFF) as *mut u8) = dirty };
    }

    #[test]
    fn parse_mode_defaults_off_and_rejects_zero() {
        assert_eq!(parse_mode(None), LodHoldMode::Off);
        assert_eq!(parse_mode(Some("")), LodHoldMode::Off);
        assert_eq!(parse_mode(Some("0")), LodHoldMode::Off);
        assert_eq!(parse_mode(Some("off")), LodHoldMode::Off);
        assert_eq!(parse_mode(Some("false")), LodHoldMode::Off);
        assert_eq!(parse_mode(Some("recorded")), LodHoldMode::Recorded);
        assert_eq!(parse_mode(Some(" RECORDED ")), LodHoldMode::Recorded);
        assert_eq!(parse_mode(Some("lod0")), LodHoldMode::Lod0);
        assert_eq!(parse_mode(Some("LOD0")), LodHoldMode::Lod0);
        assert_eq!(parse_mode(Some("high")), LodHoldMode::Lod0);
        assert_eq!(parse_mode(Some("unknown")), LodHoldMode::Off);
    }

    #[test]
    fn match_exact_level_handles_director_clip_and_outfit_mismatch() {
        // Man 1 from opus-film39-233509: LOD 0 = 860, LOD 1 = 846 (recorded at LOD 1).
        let counts = [860, 846, 512, 256, 128];
        assert_eq!(
            match_exact_level(&counts, 0, 860, 846, PUPPET_POSE_BONES_ACCUM_ONLY),
            Some(1)
        );
        // Man 3 already at LOD 1 = 808.
        let counts3 = [822, 808, 500, 240, 120];
        assert_eq!(
            match_exact_level(&counts3, 1, 808, 808, PUPPET_POSE_BONES_ACCUM_ONLY),
            Some(1)
        );
        // Dual-bank payload (`2*846 + 1 = 1693`).
        assert_eq!(
            match_exact_level(&counts, 0, 860, 1693, PUPPET_POSE_BONES_DUAL_BANK),
            Some(1)
        );
        // Tie prefers current live LOD.
        let tied = [860, 860, 500, 250, 120];
        assert_eq!(
            match_exact_level(&tied, 1, 860, 860, PUPPET_POSE_BONES_ACCUM_ONLY),
            Some(1)
        );
        // Different outfit (830 joints matches none of [860, 846, ...]) -> None (leave unheld).
        assert_eq!(
            match_exact_level(&counts, 0, 860, 830, PUPPET_POSE_BONES_ACCUM_ONLY),
            None
        );
        // Header mismatch (`counts[0] != live_m`) -> rejected.
        assert_eq!(
            match_exact_level(&counts, 0, 859, 846, PUPPET_POSE_BONES_ACCUM_ONLY),
            None
        );
    }

    #[test]
    fn read_level_counts_sums_descriptors_like_0x5388850() {
        let mut desc_body = vec![0u64; 16]; // 128 B (>= 0x78)
        let mut desc_shirt = vec![0u64; 16];
        for (lod, &(b, w)) in [(560u16, 300u16), (554, 292), (350, 162), (180, 76), (90, 38)]
            .iter()
            .enumerate()
        {
            write_u16(&mut desc_body, DESC_LEVEL_COUNTS_OFF + lod * 2, b);
            write_u16(&mut desc_shirt, DESC_LEVEL_COUNTS_OFF + lod * 2, w);
        }
        let mut skel = vec![0u64; 0x1E8 / 8 + 1];
        write_u32(&mut skel, SKEL_DESC_COUNT_OFF, 2);
        write_u64(&mut skel, SKEL_DESCS_OFF, desc_body.as_ptr() as u64);
        write_u64(&mut skel, SKEL_DESCS_OFF + 8, desc_shirt.as_ptr() as u64);

        let hdr = pose::SkeletonHeader {
            skel_ptr: skel.as_ptr() as usize,
            data_ptr: 0x1000_0000,
            total_n: 860,
            mapped_m: 846,
            desc_count: 2,
            flags: SKEL_FLAG_HAS_LODS,
            lod_level: 1,
        };
        let counts = unsafe { read_level_counts(&hdr, 0) }.expect("valid counts");
        assert_eq!(counts, [860, 846, 512, 256, 128]);
    }

    #[test]
    fn writeback_handler_holds_lod_sets_dirty_clears_churn_and_recovers_skel_mismatch() {
        let rcu = HoldRcu::new();
        let mut ent_box = vec![0u64; 32];
        let ent_ptr = ent_box.as_mut_ptr() as usize;
        let mut holder = vec![ent_ptr as u64; 2];
        let mut skel = vec![0u64; 0x1E8 / 8 + 1];
        let mut skel_holder = vec![0u64; 9];
        write_u64(&mut skel_holder, 0x40, skel.as_ptr() as u64);
        let mut creature = vec![0u64; 17];
        write_u64(&mut creature, 0x80, skel_holder.as_ptr() as u64);
        write_u64(&mut ent_box, 0xD8, creature.as_ptr() as u64);
        write_u8(&mut skel, SKEL_FLAGS_OFF, SKEL_FLAG_HAS_LODS);
        write_u8(&mut skel, SKEL_LOD_OFF, 0);

        let mut src = vec![0u64; 0xE0 / 8];
        let mut dst = vec![0u64; 0x120 / 8];
        // Test 4-byte-aligned `flags` matching retail `&bucket + 0x44`!
        let mut bucket = vec![0u64; 16];
        let flags_addr = (bucket.as_mut_ptr() as usize) + 4;
        unsafe { *((flags_addr + BUCKET_FLAGS_WRITE_SKEL_OFF) as *mut u8) = 1 };

        write_u64(&mut src, POOL_SLOT_ENTITY_HOLDER_OFF, holder.as_mut_ptr() as u64);

        // 1. Unheld entity passes straight through untouched.
        write_u8(&mut src, SLOT_SKEL_LOD_OFF, 2);
        write_u8(&mut dst, SLOT_SKEL_LOD_OFF, 0);
        write_u8(&mut src, SLOT_DIRTY_FLAGS_OFF, DIRTY_SKEL_LOD_BIT);
        let held = unsafe {
            handle_lod_writeback(
                &rcu,
                src.as_mut_ptr() as usize,
                flags_addr,
                dst.as_mut_ptr() as usize,
                |s, f, d| fake_orig_writeback(s, f, d),
            )
        };
        assert!(!held);
        assert_eq!(read_u8(&dst, SLOT_SKEL_LOD_OFF), 2);
        assert_eq!(read_u8(&src, SLOT_DIRTY_FLAGS_OFF), DIRTY_SKEL_LOD_BIT);

        // 2. Hold entity at recorded LOD 1 while engine wanted LOD 0 (`prev_dst == 0`):
        //    even though `0x10e53dc` saw `engine(0) == prev_dst(0)` and did not set dirty bit 2,
        //    our handler overrides `src+0x78 = 1` AND sets dirty bit 2 so `0x10e540a -> 0x5df430` fires.
        rcu.publish(&[HoldEntry {
            ent: ent_ptr,
            skel: skel.as_ptr() as usize,
            want_lod: 1,
        }]);
        write_u8(&mut src, SLOT_SKEL_LOD_OFF, 0);
        write_u8(&mut dst, SLOT_SKEL_LOD_OFF, 0);
        write_u32(&mut dst, DST_APPLIED_SKEL_LOD_OFF, 0);
        write_u8(&mut src, SLOT_DIRTY_FLAGS_OFF, 0);
        let held = unsafe {
            handle_lod_writeback(
                &rcu,
                src.as_mut_ptr() as usize,
                flags_addr,
                dst.as_mut_ptr() as usize,
                |s, f, d| fake_orig_writeback(s, f, d),
            )
        };
        assert!(held);
        assert_eq!(read_u8(&src, SLOT_SKEL_LOD_OFF), 1);
        assert_eq!(read_u8(&dst, SLOT_SKEL_LOD_OFF), 1);
        assert_eq!(read_u8(&src, SLOT_DIRTY_FLAGS_OFF) & DIRTY_SKEL_LOD_BIT, DIRTY_SKEL_LOD_BIT);

        // 3. Steady state after engine applied LOD 1 (`prev_dst==1, applied==1, skel_lod==1`),
        //    engine budget tries to push back to 0 and set dirty bit 2 at `0x10e53e2`:
        //    handler holds at 1 and clears spurious dirty bit 2 (zero churn).
        write_u8(&mut skel, SKEL_LOD_OFF, 1);
        write_u32(&mut dst, DST_APPLIED_SKEL_LOD_OFF, 1);
        write_u8(&mut src, SLOT_SKEL_LOD_OFF, 0);
        write_u8(&mut src, SLOT_DIRTY_FLAGS_OFF, DIRTY_SKEL_LOD_BIT | 0x04);
        let held = unsafe {
            handle_lod_writeback(
                &rcu,
                src.as_mut_ptr() as usize,
                flags_addr,
                dst.as_mut_ptr() as usize,
                |s, f, d| fake_orig_writeback(s, f, d),
            )
        };
        assert!(held);
        assert_eq!(read_u8(&dst, SLOT_SKEL_LOD_OFF), 1);
        assert_eq!(read_u8(&src, SLOT_DIRTY_FLAGS_OFF), 0x04);

        // 4. Desync recovery: `prev_dst == 1 && applied == 1` but skeleton was rebuilt at LOD 0
        //    with `HAS_LODS`: handler sets dirty bit 2 AND resets `applied = 0xFF` so `0x2b97830`
        //    re-calls `0x6f6ad0`.
        write_u8(&mut skel, SKEL_LOD_OFF, 0);
        write_u8(&mut src, SLOT_SKEL_LOD_OFF, 1);
        write_u8(&mut src, SLOT_DIRTY_FLAGS_OFF, 0);
        let held = unsafe {
            handle_lod_writeback(
                &rcu,
                src.as_mut_ptr() as usize,
                flags_addr,
                dst.as_mut_ptr() as usize,
                |s, f, d| fake_orig_writeback(s, f, d),
            )
        };
        assert!(held);
        assert_eq!(read_u32(&dst, DST_APPLIED_SKEL_LOD_OFF), APPLIED_LOD_FORCE_REFRESH);
        assert_eq!(read_u8(&src, SLOT_DIRTY_FLAGS_OFF) & DIRTY_SKEL_LOD_BIT, DIRTY_SKEL_LOD_BIT);

        // 5. Non-LOD skeleton (`HAS_LODS == 0`) must NOT trigger infinite refresh.
        write_u8(&mut skel, SKEL_FLAGS_OFF, 0);
        write_u32(&mut dst, DST_APPLIED_SKEL_LOD_OFF, 1);
        write_u8(&mut src, SLOT_DIRTY_FLAGS_OFF, 0);
        let held = unsafe {
            handle_lod_writeback(
                &rcu,
                src.as_mut_ptr() as usize,
                flags_addr,
                dst.as_mut_ptr() as usize,
                |s, f, d| fake_orig_writeback(s, f, d),
            )
        };
        assert!(held);
        assert_eq!(read_u32(&dst, DST_APPLIED_SKEL_LOD_OFF), 1);
        assert_eq!(read_u8(&src, SLOT_DIRTY_FLAGS_OFF) & DIRTY_SKEL_LOD_BIT, 0);

        // 6. Bucket with `flags + 0x08 == 0` (skeleton LOD writeback disabled) leaves src/dst untouched.
        unsafe { *((flags_addr + BUCKET_FLAGS_WRITE_SKEL_OFF) as *mut u8) = 0 };
        write_u8(&mut src, SLOT_SKEL_LOD_OFF, 3);
        write_u8(&mut dst, SLOT_SKEL_LOD_OFF, 2);
        write_u8(&mut src, SLOT_DIRTY_FLAGS_OFF, 0);
        let held = unsafe {
            handle_lod_writeback(
                &rcu,
                src.as_mut_ptr() as usize,
                flags_addr,
                dst.as_mut_ptr() as usize,
                |s, f, d| fake_orig_writeback(s, f, d),
            )
        };
        assert!(!held);
        assert_eq!(read_u8(&src, SLOT_SKEL_LOD_OFF), 3);
        assert_eq!(read_u8(&dst, SLOT_SKEL_LOD_OFF), 2);
        unsafe { *((flags_addr + BUCKET_FLAGS_WRITE_SKEL_OFF) as *mut u8) = 1 };

        // 7. Teardown clears all entries cleanly across generations.
        for g in 0..8usize {
            rcu.publish(&[HoldEntry {
                ent: ent_ptr + g * 8,
                skel: skel.as_ptr() as usize,
                want_lod: (g % 5) as u8,
            }]);
        }
        assert_eq!(rcu.active_count(), 1);
        rcu.clear_and_sync();
        assert_eq!(rcu.active_count(), 0);
        assert!(rcu.lookup(ent_ptr).is_none());
    }

    #[test]
    fn rcu_concurrent_publish_and_lookup_is_consistent() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;

        let rcu = Arc::new(HoldRcu::new());
        let done = Arc::new(AtomicBool::new(false));
        let mut readers = Vec::new();
        for _ in 0..2 {
            let r = Arc::clone(&rcu);
            let d = Arc::clone(&done);
            readers.push(std::thread::spawn(move || {
                let mut hits = 0usize;
                while !d.load(Ordering::Relaxed) {
                    if let Some(e) = r.lookup(0x1000_0040) {
                        assert_eq!(e.ent, 0x1000_0040);
                        assert!(e.want_lod < SKEL_LEVELS as u8);
                        hits += 1;
                    }
                }
                hits
            }));
        }
        for i in 0..2_000usize {
            rcu.publish(&[
                HoldEntry {
                    ent: 0x1000_0040,
                    skel: 0x2000_0000,
                    want_lod: (i % 2) as u8,
                },
                HoldEntry {
                    ent: 0x1000_0080,
                    skel: 0x2000_0100,
                    want_lod: 1,
                },
            ]);
        }
        rcu.clear_and_sync();
        done.store(true, Ordering::Relaxed);
        for h in readers {
            let _ = h.join().expect("reader thread clean");
        }
        assert_eq!(rcu.active_count(), 0);
    }
}
