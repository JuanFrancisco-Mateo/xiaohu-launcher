//! Recording-time snapshotting of hair colour lookup table uploads
//! (`XIAOHU_HAIR_TABLE_SNAPSHOT`, alias `VICTORY_HAIR_TABLE_SNAPSHOT`, default ON; `0` turns it off).
//!
//! Each frame the title populates two small colour-table textures from a staging
//! buffer whose rows can be overwritten before command-list submission (most
//! visible at 30 FPS as grey hair flashes). When enabled, the hair resolve
//! compute dispatches (`CS_ResolveToGBufferTiled_0..7`) record the two bound
//! texture objects at root table 0 offsets `31 * 32` and `32 * 32`, and
//! subsequent buffer-to-texture footprint copies into either texture are
//! snapshotted on the recording thread before the source rows are reused.
//!
//! What it can cost: the programs read a table at column 0..=63 (`v13 & 48 | min(v12, 14)`, and one to the
//! right; `1c8165626a581de4` at 0x810-0x1000) and at a row of eight bits (0xfe4), so a table has at most
//! 64 x 256 texels, 64 KiB at four bytes each, however many people there are. A copy above
//! [`MOST_BYTES`] is not one of these and is read at submission as ever. [`took`] keeps count.

use std::sync::Mutex;
use std::sync::atomic::{
    AtomicU64, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};

use crate::descriptor::View;

/// Compute shader hashes for `CS_ResolveToGBufferTiled_0` through `_7`.
const RESOLVE_HASHES: [&str; 8] = [
    "1c8165626a581de4",
    "0ccc14877cbec21e",
    "a83a0864ccef9b67",
    "738350c1a01b713a",
    "d240837d597ce9d1",
    "f7fecc64e2b98ed5",
    "0c0380d9ec648626",
    "54bcc8478432ba15",
];

/// Byte offsets within compute root descriptor table 0 for the two hair colour
/// lookup table SRVs.
pub(crate) const VIEWS_AT: [u64; 2] = [31 * 32, 32 * 32];

/// Lock-free recording-path lookup paired with a generation counter and mutex
/// so `forget()` from `Resource::drop` can never be overwritten by an older
/// descriptor lookup that started just before the texture was released.
struct TrackedTables {
    slots: [AtomicUsize; 2],
    forgets: AtomicU64,
    lock: Mutex<()>,
}

static TABLES: TrackedTables = TrackedTables::new();
/// A copy of more bytes than this is not a hair colour table's.
pub(crate) const MOST_BYTES: u64 = 1 << 20;

/// Copies taken at the recording, their bytes, the longest one in nanoseconds, and (with
/// `XIAOHU_HAIR_TABLE_CHECK=1`) those whose rows held something else when the list was replayed.
static COPIES: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static LONGEST_NS: AtomicU64 = AtomicU64::new(0);
static CHANGED: AtomicU64 = AtomicU64::new(0);

impl TrackedTables {
    const fn new() -> Self {
        Self {
            slots: [const { AtomicUsize::new(0) }; 2],
            forgets: AtomicU64::new(0),
            lock: Mutex::new(()),
        }
    }

    #[cfg(test)]
    fn note(&self, views: [Option<View>; 2]) {
        self.note_with(|| views.clone());
    }

    fn note_with(&self, mut read_views: impl FnMut() -> [Option<View>; 2]) {
        for _ in 0..2 {
            let before = self.forgets.load(Acquire);
            let views = read_views();
            let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
            if self.forgets.load(Acquire) != before {
                continue;
            }
            for (slot, view) in self.slots.iter().zip(views) {
                if let Some(View::Shader(resource, _)) = view {
                    slot.store(resource, Release);
                }
            }
            return;
        }
    }

    #[inline]
    fn holds(&self, resource: usize) -> bool {
        resource != 0 && self.slots.iter().any(|s| s.load(Relaxed) == resource)
    }

    fn forget(&self, resource: usize) {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.forgets.fetch_add(1, Release);
        for slot in &self.slots {
            if slot.load(Relaxed) == resource {
                slot.store(0, Release);
            }
        }
    }
}

/// Returns `true` if `hash` is one of the eight tiled hair-resolve compute shaders.
pub(crate) fn is_hair_resolve(hash: &str) -> bool {
    RESOLVE_HASHES.iter().any(|&h| h.eq_ignore_ascii_case(hash))
}

/// Updates the tracked hair colour table textures, unless `XIAOHU_HAIR_TABLE_SNAPSHOT=0`.
pub(crate) fn note_with(read_views: impl FnMut() -> [Option<View>; 2]) {
    if !crate::perf_flags::hair_table_snapshot() {
        return;
    }
    TABLES.note_with(read_views);
}

/// Clears `resource` from the tracked slots when the title releases it.
#[inline]
pub(crate) fn forget(resource: usize) {
    if !crate::perf_flags::hair_table_snapshot() {
        return;
    }
    if resource != 0 && TABLES.holds(resource) {
        TABLES.forget(resource);
    }
}

/// Returns `true` if a copy of `bytes` bytes into `resource` (when `dst_is_footprint == false`)
/// targets a tracked hair colour table, unless `XIAOHU_HAIR_TABLE_SNAPSHOT=0`.
#[inline]
pub(crate) fn should_snapshot(dst_is_footprint: bool, resource: usize, bytes: Option<u64>) -> bool {
    !dst_is_footprint
        && crate::perf_flags::hair_table_snapshot()
        && TABLES.holds(resource)
        && bytes.is_some_and(|n| n <= MOST_BYTES)
}

/// Counts a copy taken at the recording: `bytes` read since `began`. Told at the first, the tenth, the
/// hundredth and so on.
pub(crate) fn took(bytes: u64, began: std::time::Instant) {
    let ns = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
    let longest = LONGEST_NS.fetch_max(ns, Relaxed).max(ns);
    let all = BYTES.fetch_add(bytes, Relaxed) + bytes;
    let copies = COPIES.fetch_add(1, Relaxed) + 1;
    if told(copies) {
        tracing::info!(
            copies,
            bytes,
            all_bytes = all,
            longest_us = longest / 1000,
            changed = CHANGED.load(Relaxed),
            "hair colour tables: uploads read as the title records them (XIAOHU_HAIR_TABLE_SNAPSHOT)"
        );
    }
}

/// `XIAOHU_HAIR_TABLE_CHECK=1`: what was kept against what the rows hold when the list is replayed. Only a
/// table that differs would have flashed.
pub(crate) fn compared(same: bool) {
    if same {
        return;
    }
    let changed = CHANGED.fetch_add(1, Relaxed) + 1;
    if told(changed) {
        tracing::info!(
            changed,
            copies = COPIES.load(Relaxed),
            "hair colour tables: the title had written over the rows before the list was replayed; the right ones were kept"
        );
    }
}

/// 1, 10, 100 and so on.
fn told(n: u64) -> bool {
    n.checked_ilog10().is_some_and(|digits| n == 10u64.pow(digits))
}

/// When the bytes of a footprint copy are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fill {
    /// Those kept when the title made the call.
    Snapshot,
    /// Title memory, now.
    Now,
    /// Title memory, when the list is submitted (every other copy).
    AtSubmission,
}

/// `kept`: the call's bytes were kept as it was made. `tracked`: the copy goes
/// into a hair colour table. `written`: a step before it on its list, or a
/// submission still on the card, may write the source; its bytes are then not
/// there yet, and what was kept is what the title had there before.
pub(crate) fn fill(kept: bool, tracked: impl FnOnce() -> bool, written: impl FnOnce() -> bool) -> Fill {
    if !(kept || tracked()) || written() {
        Fill::AtSubmission
    } else if kept {
        Fill::Snapshot
    } else {
        Fill::Now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_still_to_be_written_is_read_at_submission() {
        assert_eq!(fill(true, || unreachable!(), || false), Fill::Snapshot);
        assert_eq!(fill(false, || true, || false), Fill::Now);
        assert_eq!(fill(true, || unreachable!(), || true), Fill::AtSubmission);
        assert_eq!(fill(false, || true, || true), Fill::AtSubmission);
        // Any other copy asks nothing about its source.
        assert_eq!(fill(false, || false, || unreachable!()), Fill::AtSubmission);
    }

    #[test]
    fn the_count_is_told_ever_more_rarely() {
        let told: Vec<u64> = (0..=1000).filter(|&n| super::told(n)).collect();
        assert_eq!(told, [1, 10, 100, 1000]);
    }

    #[test]
    fn the_largest_table_there_can_be_is_taken() {
        assert!(64 * 256 * 16 <= MOST_BYTES);
        // Off or on, a copy out of a texture and one into anything else are left alone.
        assert!(!should_snapshot(true, 0x100, Some(4096)));
        assert!(!should_snapshot(false, 0, Some(4096)));
    }

    #[test]
    fn resolves_all_eight_hair_hashes_only() {
        for hash in RESOLVE_HASHES {
            assert!(is_hair_resolve(hash), "{hash}");
        }
        assert!(!is_hair_resolve("9a33a94e28209a2f"));
        assert!(!is_hair_resolve("1c81"));
        assert!(!is_hair_resolve(""));
    }

    #[test]
    fn tracked_tables_note_hold_and_forget() {
        let tables = TrackedTables::new();
        assert!(!tables.holds(0) && !tables.holds(0x100));
        tables.note([Some(View::Shader(0x100, None)), Some(View::Shader(0x200, None))]);
        assert!(tables.holds(0x100) && tables.holds(0x200) && !tables.holds(0x300));
        tables.note([None, Some(View::Constant(0x300, 256))]);
        assert!(tables.holds(0x100) && tables.holds(0x200) && !tables.holds(0x300));
        tables.forget(0x100);
        assert!(!tables.holds(0x100) && tables.holds(0x200));
        tables.forget(0x999);
        assert!(tables.holds(0x200));
    }

    #[test]
    fn concurrent_forget_blocks_stale_publication() {
        let tables = TrackedTables::new();
        let mut first = true;
        let mut calls = 0;
        tables.note_with(|| {
            calls += 1;
            if first {
                first = false;
                tables.forget(0x500);
                [Some(View::Shader(0x500, None)), Some(View::Shader(0x600, None))]
            } else {
                [None, Some(View::Shader(0x600, None))]
            }
        });
        assert_eq!(calls, 2);
        assert!(!tables.holds(0x500));
        assert!(tables.holds(0x600));
    }
}
