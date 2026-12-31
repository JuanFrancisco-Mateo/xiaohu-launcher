//! Committed mirror targets made ahead on a background thread (`XIAOHU_NATIVE_PC_MIRROR_TARGETS_AHEAD=1`, off by default).
//!
//! When a planar mirror first appears, `mirror reflection` (render phase 43) draws into ~16 scene-sized targets that had been described
//! at startup but left unborn, triggering 22-25 `CreateCommittedResource3` calls (~118 MiB net) in one frame. Placing RT/DS targets in
//! shared heaps is unsafe (`D3D12` `#1422` init, compression, residency priority), so targets stay committed.
//!
//! This module records the `(Shape, clear, with_twins)` specs of committed targets born during `mirror reflection` into a small file
//! (`mirror-targets.bin`) beside `drawn.bin`. On the next run, once the world is drawn and settled, a background thread checks which
//! saved specs still have unborn engine objects (naturally skipping mismatches after a resolution/preset change) and pre-creates them
//! one by one as ordinary committed resources only while the card has comfortable headroom (`>= 512 MiB` above detail-loss/budget limit).
//! Pre-made targets sit unbound on a ready shelf — no view or command list references them — so `Textures::of` claims them in
//! microseconds on `mirror reflection`, and any memory pressure (`< 256 MiB` headroom, Windows eviction, low commit) or reset drops the
//! entire unused shelf immediately with zero GPU wait.

use std::collections::HashMap;
use std::fs::File;
use std::hash::Hasher;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use super::fast::Sum;
use super::textures::{Shape, Tex};

pub(super) const SWITCH: &str = "XIAOHU_NATIVE_PC_MIRROR_TARGETS_AHEAD";
pub(super) const FILE: &str = "mirror-targets.bin";

/// Header magic for `mirror-targets.bin`.
const TAG: &[u8; 8] = b"HPCMIR01";
const HEADER_BYTES: usize = 20;
const ENTRY_BYTES: usize = 64;

/// Hard caps so a corrupt file or unusual run cannot pre-allocate unbounded VRAM.
pub(super) const MAX_TARGETS: usize = 32;
pub(super) const MAX_BYTES: u64 = 256 << 20;

/// Headroom gates (against `super::card_memory_left()`): require 512 MiB to pre-make each target, and drop the unused shelf
/// below 256 MiB — still above `textures::BEFORE_DETAIL` (192 MiB) so streamed textures never lose detail on 8 GB cards.
pub(super) const MAKE_ROOM: i64 = 512 << 20;
pub(super) const DROP_ROOM: i64 = 256 << 20;

/// Frames after `frames::world_drawn()` before pre-making starts (lets normal scene targets be born first).
pub(super) const SETTLE_FRAMES: u64 = 180;
/// Delay between individual committed allocations on the background thread.
pub(super) const PACE: Duration = Duration::from_millis(150);
/// Frames after the last new mirror target before writing `mirror-targets.bin` (captures frame N and N+1 together).
const SAVE_SETTLE_FRAMES: u64 = 60;
/// How often `frame_with` checks headroom while unused targets sit on the shelf.
const CHECK_EVERY: u64 = 30;

/// Whether `XIAOHU_NATIVE_PC_MIRROR_TARGETS_AHEAD=1` is enabled (off by default).
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on(SWITCH);
        if on {
            tracing::info!("PC renderer: committed mirror targets are made ahead while the card has room ({SWITCH}=1)");
        }
        on
    })
}

/// What determines a committed target before it is attached to an engine object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct MirrorKey {
    pub(super) shape: Shape,
    pub(super) clear: Option<[u32; 5]>,
}

/// One grouped entry persisted in `mirror-targets.bin`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MirrorEntry {
    pub(super) key: MirrorKey,
    pub(super) with_twins: bool,
    pub(super) count: u32,
}

struct Ready {
    key: MirrorKey,
    tex: Tex,
}

#[derive(Default)]
struct Recorded {
    /// Engine `object` -> `(key, with_twins)` for targets first born during `mirror reflection`.
    by_object: HashMap<usize, (MirrorKey, bool)>,
    /// Frame at which `by_object` last changed (`None`: clean / already queued to save).
    dirty_frame: Option<u64>,
}

#[derive(Default)]
struct Counts {
    made: AtomicU64,
    used: AtomicU64,
    dropped: AtomicU64,
    bytes_made: AtomicU64,
    bytes_dropped: AtomicU64,
}

pub(super) struct MirrorAhead {
    path: PathBuf,
    wanted: Vec<MirrorEntry>,
    /// Live engine `drawn` texture objects and their keys, populated by `Textures::made_at` and removed by `Textures::let_go`.
    described: Mutex<HashMap<usize, MirrorKey>>,
    /// Unbound pre-made committed textures waiting for `Textures::of` during `mirror reflection`.
    shelf: Mutex<Vec<Ready>>,
    shelf_count: AtomicUsize,
    recorded: Mutex<Recorded>,
    /// Set once `mirror reflection` actually creates a target: stops any in-progress pre-making.
    mirror_seen: AtomicBool,
    /// Set when reset (`make_room`) or VRAM pressure drops the shelf: stops pre-making for this session.
    aborted: AtomicBool,
    counts: Counts,
}

fn checksum(bytes: &[u8]) -> u64 {
    let mut sum = Sum::default();
    sum.write(bytes);
    sum.finish()
}

fn encode(entries: &[MirrorEntry]) -> Vec<u8> {
    let capped = &entries[..entries.len().min(MAX_TARGETS)];
    let mut payload = Vec::with_capacity(capped.len() * ENTRY_BYTES);
    for e in capped {
        let s = e.key.shape;
        payload.extend_from_slice(&s.dimension.to_le_bytes());
        payload.extend_from_slice(&s.width.to_le_bytes());
        payload.extend_from_slice(&s.height.to_le_bytes());
        payload.extend_from_slice(&s.depth.to_le_bytes());
        payload.extend_from_slice(&s.mips.to_le_bytes());
        payload.extend_from_slice(&s.format.to_le_bytes());
        payload.extend_from_slice(&s.samples.to_le_bytes());
        payload.extend_from_slice(&s.flags.to_le_bytes());
        let bits = u8::from(e.key.clear.is_some()) | (u8::from(e.with_twins) << 1);
        payload.extend_from_slice(&[bits, 0, 0, 0]);
        for word in e.key.clear.unwrap_or([0; 5]) {
            payload.extend_from_slice(&word.to_le_bytes());
        }
        payload.extend_from_slice(&e.count.to_le_bytes());
    }
    let mut out = Vec::with_capacity(HEADER_BYTES + payload.len());
    out.extend_from_slice(TAG);
    out.extend_from_slice(&checksum(&payload).to_le_bytes());
    out.extend_from_slice(&(capped.len() as u32).to_le_bytes());
    out.extend_from_slice(&payload);
    out
}

fn decode(bytes: &[u8]) -> Vec<MirrorEntry> {
    if bytes.len() < HEADER_BYTES || &bytes[..8] != TAG {
        return Vec::new();
    }
    let want_sum = u64::from_le_bytes(bytes[8..16].try_into().expect("8 bytes"));
    let len = u32::from_le_bytes(bytes[16..20].try_into().expect("4 bytes")) as usize;
    if len > MAX_TARGETS || bytes.len() != HEADER_BYTES + len * ENTRY_BYTES {
        return Vec::new();
    }
    let payload = &bytes[HEADER_BYTES..];
    if checksum(payload) != want_sum {
        return Vec::new();
    }
    let u32_at = |c: &[u8], at: usize| u32::from_le_bytes(c[at..at + 4].try_into().expect("4 bytes"));
    let u64_at = |c: &[u8], at: usize| u64::from_le_bytes(c[at..at + 8].try_into().expect("8 bytes"));
    let mut out = Vec::with_capacity(len);
    let mut total = 0usize;
    for chunk in payload.chunks_exact(ENTRY_BYTES) {
        let shape = Shape {
            dimension: u32_at(chunk, 0),
            width: u64_at(chunk, 4),
            height: u32_at(chunk, 12),
            depth: u32_at(chunk, 16),
            mips: u32_at(chunk, 20),
            format: u32_at(chunk, 24),
            samples: u32_at(chunk, 28),
            flags: u32_at(chunk, 32),
        };
        let bits = chunk[36];
        let clear = if bits & 1 != 0 {
            Some([u32_at(chunk, 40), u32_at(chunk, 44), u32_at(chunk, 48), u32_at(chunk, 52), u32_at(chunk, 56)])
        } else {
            None
        };
        let with_twins = bits & 2 != 0;
        let count = u32_at(chunk, 60);
        if count == 0 || shape.width == 0 || shape.height == 0 || shape.samples == 0 || !shape.drawn() {
            return Vec::new();
        }
        total = match total.checked_add(count as usize) {
            Some(n) if n <= MAX_TARGETS => n,
            _ => return Vec::new(),
        };
        out.push(MirrorEntry { key: MirrorKey { shape, clear }, with_twins, count });
    }
    out
}

fn save_file(path: &Path, entries: &[MirrorEntry]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let bytes = encode(entries);
    let beside = path.with_extension("new");
    let mut file = File::create(&beside)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&beside, path)
}

fn aggregate(by_object: &HashMap<usize, (MirrorKey, bool)>) -> Vec<MirrorEntry> {
    let mut counts: HashMap<(MirrorKey, bool), u32> = HashMap::new();
    for &(key, with_twins) in by_object.values() {
        *counts.entry((key, with_twins)).or_insert(0) += 1;
    }
    let mut out: Vec<MirrorEntry> = counts.into_iter().map(|((key, with_twins), count)| MirrorEntry { key, with_twins, count }).collect();
    out.sort_by_key(|e| (
        e.key.shape.dimension,
        e.key.shape.width,
        e.key.shape.height,
        e.key.shape.depth,
        e.key.shape.mips,
        e.key.shape.format,
        e.key.shape.samples,
        e.key.shape.flags,
        e.key.clear,
        e.with_twins,
    ));
    out
}

fn plan_entries(wanted: &[MirrorEntry], unborn: &HashMap<MirrorKey, usize>) -> Vec<(MirrorKey, bool)> {
    let mut left = unborn.clone();
    let mut out = Vec::new();
    for entry in wanted {
        let avail = left.get_mut(&entry.key).map_or(0, |n| {
            let take = (*n).min(entry.count as usize);
            *n -= take;
            take
        });
        for _ in 0..avail {
            if out.len() >= MAX_TARGETS {
                return out;
            }
            out.push((entry.key, entry.with_twins));
        }
    }
    out
}

/// Whether there is enough headroom to pre-create another committed mirror target.
fn room_to_make(left: Option<i64>, strayed: u64, promise_low: bool, promise_doubt: bool) -> bool {
    !promise_low && !promise_doubt && strayed < super::strayed::WORTH_A_WORD && left.is_some_and(|left| left >= MAKE_ROOM)
}

/// Whether unused pre-made mirror targets must be dropped immediately to protect streamed textures and avoid eviction.
fn must_drop(left: Option<i64>, strayed: u64, promise_low: bool, promise_doubt: bool) -> bool {
    promise_low || promise_doubt || strayed >= super::strayed::WORTH_A_WORD || left.is_some_and(|left| left < DROP_ROOM)
}

pub(super) fn has_room_to_make() -> bool {
    let left = super::card_memory_left().map(|(left, _)| left);
    room_to_make(left, super::strayed::bytes(), super::promise::is_low(), super::promise::is_in_doubt())
}

impl MirrorAhead {
    pub(super) fn open(path: PathBuf) -> MirrorAhead {
        let wanted = std::fs::read(&path).ok().map(|b| decode(&b)).unwrap_or_default();
        MirrorAhead {
            path,
            wanted,
            described: Mutex::default(),
            shelf: Mutex::default(),
            shelf_count: AtomicUsize::new(0),
            recorded: Mutex::default(),
            mirror_seen: AtomicBool::new(false),
            aborted: AtomicBool::new(false),
            counts: Counts::default(),
        }
    }

    pub(super) fn has_wanted(&self) -> bool {
        !self.wanted.is_empty()
    }

    pub(super) fn stop_now(&self) -> bool {
        self.mirror_seen.load(Relaxed) || self.aborted.load(Relaxed)
    }

    pub(super) fn note_described(&self, object: usize, key: MirrorKey) {
        self.described.lock().unwrap_or_else(PoisonError::into_inner).insert(object, key);
    }

    pub(super) fn forgot_described(&self, object: usize) {
        self.described.lock().unwrap_or_else(PoisonError::into_inner).remove(&object);
    }

    /// Returns the `(key, with_twins)` specs from the previous run that still match unborn engine objects in this run.
    pub(super) fn plan(&self, is_born: impl Fn(usize) -> bool) -> Vec<(MirrorKey, bool)> {
        let all: Vec<(usize, MirrorKey)> = self.described.lock().unwrap_or_else(PoisonError::into_inner).iter().map(|(&o, &k)| (o, k)).collect();
        let mut unborn: HashMap<MirrorKey, usize> = HashMap::new();
        for (object, key) in all {
            if !is_born(object) {
                *unborn.entry(key).or_insert(0) += 1;
            }
        }
        plan_entries(&self.wanted, &unborn)
    }

    /// Places a freshly made, unbound committed target on the ready shelf. Returns `false` if pre-making was stopped meanwhile.
    pub(super) fn push(&self, key: MirrorKey, tex: Tex) -> bool {
        let bytes = tex.all_bytes();
        let kept = {
            let mut shelf = self.shelf.lock().unwrap_or_else(PoisonError::into_inner);
            if self.stop_now() || shelf.len() >= MAX_TARGETS {
                Some(tex)
            } else {
                shelf.push(Ready { key, tex });
                self.shelf_count.store(shelf.len(), Relaxed);
                None
            }
        };
        if let Some(unused) = kept {
            drop(unused);
            return false;
        }
        self.counts.made.fetch_add(1, Relaxed);
        self.counts.bytes_made.fetch_add(bytes, Relaxed);
        true
    }

    /// Claims a matching unbound committed target from the ready shelf, if one is waiting.
    pub(super) fn take(&self, key: MirrorKey) -> Option<Tex> {
        if self.shelf_count.load(Relaxed) == 0 {
            return None;
        }
        let found = {
            let mut shelf = self.shelf.lock().unwrap_or_else(PoisonError::into_inner);
            shelf.iter().position(|r| r.key == key).map(|i| {
                let r = shelf.swap_remove(i);
                self.shelf_count.store(shelf.len(), Relaxed);
                r.tex
            })
        };
        if found.is_some() {
            self.counts.used.fetch_add(1, Relaxed);
        }
        found
    }

    /// Returns a shelved target that lost a `by_object` insertion race without discarding its GPU resource.
    pub(super) fn put_back(&self, key: MirrorKey, tex: Tex) {
        self.counts.used.fetch_sub(1, Relaxed);
        let bytes = tex.all_bytes();
        let overflow = {
            let mut shelf = self.shelf.lock().unwrap_or_else(PoisonError::into_inner);
            if self.aborted.load(Relaxed) || shelf.len() >= MAX_TARGETS {
                Some(tex)
            } else {
                shelf.push(Ready { key, tex });
                self.shelf_count.store(shelf.len(), Relaxed);
                None
            }
        };
        if let Some(unused) = overflow {
            drop(unused);
            self.counts.dropped.fetch_add(1, Relaxed);
            self.counts.bytes_dropped.fetch_add(bytes, Relaxed);
        }
    }

    /// Immediately frees all unused pre-made targets outside locks (safe with zero GPU wait because none was ever bound or viewed).
    pub(super) fn drop_shelf(&self, why: &str) {
        self.aborted.store(true, Relaxed);
        if self.shelf_count.load(Relaxed) == 0 {
            return;
        }
        let gone = {
            let mut shelf = self.shelf.lock().unwrap_or_else(PoisonError::into_inner);
            self.shelf_count.store(0, Relaxed);
            std::mem::take(&mut *shelf)
        };
        let (n, bytes) = (gone.len(), gone.iter().map(|r| r.tex.all_bytes()).sum::<u64>());
        drop(gone);
        if n > 0 {
            self.counts.dropped.fetch_add(n as u64, Relaxed);
            self.counts.bytes_dropped.fetch_add(bytes, Relaxed);
            tracing::info!("PC renderer: dropped {n} unused pre-made mirror targets ({} MiB): {why}", bytes >> 20);
        }
    }

    /// Records a target first created during `mirror reflection` for the next run.
    pub(super) fn record_of(&self, object: usize, key: MirrorKey, with_twins: bool, frame: u64) {
        self.mirror_seen.store(true, Relaxed);
        let mut rec = self.recorded.lock().unwrap_or_else(PoisonError::into_inner);
        let room = rec.by_object.len() < MAX_TARGETS;
        let changed = match rec.by_object.get_mut(&object) {
            Some(entry) => {
                let c = entry.0 != key || (with_twins && !entry.1);
                entry.0 = key;
                entry.1 |= with_twins;
                c
            }
            None if room => {
                rec.by_object.insert(object, (key, with_twins));
                true
            }
            None => false,
        };
        if changed {
            rec.dirty_frame = Some(frame);
        }
    }

    /// Marks a previously recorded mirror target as also needing its depth UAV twins.
    pub(super) fn record_twin(&self, object: usize, frame: u64) {
        if !self.mirror_seen.load(Relaxed) {
            return;
        }
        let mut rec = self.recorded.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, with_twins)) = rec.by_object.get_mut(&object)
            && !*with_twins
        {
            *with_twins = true;
            rec.dirty_frame = Some(frame);
        }
    }

    /// End-of-frame maintenance: drops unused shelf under memory pressure, and asynchronously saves newly learned mirror targets once settled.
    pub(super) fn frame(&self, now: u64) {
        if self.shelf_count.load(Relaxed) > 0 && now.is_multiple_of(CHECK_EVERY) {
            let left = super::card_memory_left().map(|(left, _)| left);
            if must_drop(left, super::strayed::bytes(), super::promise::is_low(), super::promise::is_in_doubt()) {
                self.drop_shelf("memory pressure");
            }
        }
        if self.mirror_seen.load(Relaxed) {
            let to_save = {
                let mut rec = self.recorded.lock().unwrap_or_else(PoisonError::into_inner);
                if rec.dirty_frame.is_some_and(|at| now >= at.saturating_add(SAVE_SETTLE_FRAMES)) {
                    rec.dirty_frame = None;
                    Some(aggregate(&rec.by_object))
                } else {
                    None
                }
            };
            if let Some(entries) = to_save {
                let path = self.path.clone();
                let _ = std::thread::Builder::new().name("pc-mirror-save".into()).spawn(move || {
                    if let Err(why) = save_file(&path, &entries) {
                        tracing::warn!("PC renderer: could not save {}: {why}", path.display());
                    } else {
                        let total: u32 = entries.iter().map(|e| e.count).sum();
                        tracing::info!("PC renderer: remembered {total} mirror targets in {}", path.display());
                    }
                });
            }
        }
    }

    #[cfg(test)]
    pub(super) fn save_now(&self) -> std::io::Result<()> {
        let entries = aggregate(&self.recorded.lock().unwrap_or_else(PoisonError::into_inner).by_object);
        save_file(&self.path, &entries)
    }

    #[cfg(test)]
    pub(super) fn stats(&self) -> [u64; 4] {
        [
            self.counts.made.load(Relaxed),
            self.counts.used.load(Relaxed),
            self.shelf_count.load(Relaxed) as u64,
            self.counts.dropped.load(Relaxed),
        ]
    }

    pub(super) fn line(&self) -> String {
        let shelf = self.shelf_count.load(Relaxed);
        let [made, used, dropped, bytes_made, bytes_dropped] =
            [&self.counts.made, &self.counts.used, &self.counts.dropped, &self.counts.bytes_made, &self.counts.bytes_dropped].map(|v| v.load(Relaxed));
        format!(
            "; mirror ahead: {made} made ({} MiB), {used} used, {shelf} waiting, {dropped} dropped ({} MiB)",
            bytes_made >> 20,
            bytes_dropped >> 20
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::textures::{DEPTH, TARGET, UNORDERED};

    fn key(width: u64, height: u32, format: u32, flags: u32, clear: Option<[u32; 5]>) -> MirrorKey {
        MirrorKey { shape: Shape { dimension: 3, width, height, depth: 1, mips: 1, format, samples: 1, flags }, clear }
    }

    #[test]
    fn mirror_ahead_is_off_by_default_and_guards_headroom() {
        if std::env::var_os(SWITCH).is_none() {
            assert!(!on());
        }
        const MIB: i64 = 1 << 20;
        // Making requires >= 512 MiB headroom, no strayed VRAM, and healthy commit.
        assert!(room_to_make(Some(512 * MIB), 0, false, false));
        assert!(!room_to_make(Some(511 * MIB), 0, false, false));
        assert!(!room_to_make(None, 0, false, false));
        assert!(!room_to_make(Some(2048 * MIB), super::super::strayed::WORTH_A_WORD, false, false));
        assert!(!room_to_make(Some(2048 * MIB), 0, true, false));
        assert!(!room_to_make(Some(2048 * MIB), 0, false, true));
        // Dropping triggers below 256 MiB (above BEFORE_DETAIL=192 MiB) or on eviction/commit pressure, with 256 MiB hysteresis.
        assert!(!must_drop(Some(256 * MIB), 0, false, false));
        assert!(must_drop(Some(255 * MIB), 0, false, false));
        assert!(must_drop(Some(2048 * MIB), super::super::strayed::WORTH_A_WORD, false, false));
        assert!(must_drop(Some(2048 * MIB), 0, true, false));
        assert!(must_drop(Some(2048 * MIB), 0, false, true));
        assert!(!must_drop(None, 0, false, false));
    }

    #[test]
    fn mirror_file_round_trips_and_rejects_corruption() {
        let clear = [28, 0, 0, 0, 1f32.to_bits()];
        let entries = vec![
            MirrorEntry { key: key(1704, 960, 28, TARGET | UNORDERED, Some(clear)), with_twins: false, count: 4 },
            MirrorEntry { key: key(1704, 960, 10, TARGET | UNORDERED, None), with_twins: false, count: 2 },
            MirrorEntry { key: key(1704, 960, 20, DEPTH | UNORDERED, None), with_twins: true, count: 1 },
        ];
        let encoded = encode(&entries);
        assert_eq!(decode(&encoded), entries);
        // Truncation, bad magic, flipped byte, or non-drawn flags are rejected cleanly.
        assert!(decode(&encoded[..encoded.len() - 1]).is_empty());
        let mut bad_tag = encoded.clone();
        bad_tag[0] ^= 1;
        assert!(decode(&bad_tag).is_empty());
        let mut bad_sum = encoded.clone();
        *bad_sum.last_mut().unwrap() ^= 0xff;
        assert!(decode(&bad_sum).is_empty());
        let non_drawn = encode(&[MirrorEntry { key: key(64, 64, 28, 0, None), with_twins: false, count: 1 }]);
        assert!(decode(&non_drawn).is_empty());
    }

    #[test]
    fn plan_matches_only_unborn_objects_and_skips_resolution_changes() {
        let rt = key(1704, 960, 28, TARGET | UNORDERED, None);
        let ds = key(1704, 960, 20, DEPTH | UNORDERED, None);
        let wanted = vec![
            MirrorEntry { key: rt, with_twins: false, count: 3 },
            MirrorEntry { key: ds, with_twins: true, count: 1 },
        ];
        // Only 2 unborn RTs and 1 unborn DS exist -> caps RT count at 2.
        let unborn = HashMap::from([(rt, 2usize), (ds, 1usize)]);
        assert_eq!(plan_entries(&wanted, &unborn), vec![(rt, false), (rt, false), (ds, true)]);
        // After resolution change to 2560x1440, nothing matches -> zero wasted allocations.
        let other_res = HashMap::from([(key(2560, 1440, 28, TARGET | UNORDERED, None), 10usize)]);
        assert!(plan_entries(&wanted, &other_res).is_empty());
    }
}
