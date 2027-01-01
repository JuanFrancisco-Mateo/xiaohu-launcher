//! Placed-heap aliasing for non-overlapping render targets (`XIAOHU_NATIVE_TARGET_ALIASING=1`, off by default).
//!
//! On the console the engine maps the same physical 64 KiB pages of its render-target pool (`system/memory.rs::pool_pages_of`)
//! behind multiple render targets whose lifetimes in a frame do not overlap. On PC each target normally receives its own
//! committed allocation (`CreateCommittedResource3`).
//!
//! When `XIAOHU_NATIVE_TARGET_ALIASING=1` is enabled on a Resource Heap Tier 2 card running single-queue graphics, targets
//! whose console physical pages overlap an existing aliased heap's resident set (and are never concurrently active) can be
//! placed into the same `ID3D12Heap` via `CreatePlacedResource2` with `D3D12_BARRIER_LAYOUT_UNDEFINED`.
//!
//! Switching the active owner of a shared heap emits the D3D12 Enhanced Barriers aliasing sequence:
//! 1. A global synchronization barrier (`SYNC_ALL`, `ACCESS_COMMON -> ACCESS_COMMON`) to drain prior work on the outgoing
//!    aliased resource.
//! 2. A texture barrier with `LayoutBefore = D3D12_BARRIER_LAYOUT_UNDEFINED`, `AccessBefore = D3D12_BARRIER_ACCESS_NO_ACCESS`,
//!    `Flags = D3D12_TEXTURE_BARRIER_FLAG_DISCARD` into the incoming target's layout so hardware compression/fast-clear
//!    metadata is validly initialized.
//!
//! **Not for players yet** (1 Jan 2027). Its one run in the game (an RTX 4070, 3440x1440) shared nothing: such a card has the title's
//! compute on a queue of its own, and then it is not ready ([`AliasPool::is_ready`], which says so now). What is still open:
//!
//! * Who owns a heap is decided while a list is recorded (`layouts.rs`), and the engine records its lists side by side and runs them in
//!   an order of its own. A list that only reads a target may find another as the owner, because a later list was recorded first, and
//!   then discards what it is about to read. The engine's own barriers say where a target begins with nothing (`LayoutBefore` undefined);
//!   going by those would need no order. Whether it says so of every target of its pool is what `=watch` counts.
//! * Nobody calls [`AliasPool::note_conflict`] but a test.
//!
//! What was closed on that day: a heap took every target that shared a page with any of its members, so two that share none, and which
//! the console does have at the same time, could come to lie in one; now a target must share a page with each member
//! ([`shares_with_all`]). And a heap stayed for good after its last target had gone; now it goes with it.
//!
//! `XIAOHU_NATIVE_TARGET_ALIASING=watch` shares nothing and changes no picture. The textures' line says what the targets of the engine's
//! pool would take if they shared by that rule ([`could_share`]), and of how many the engine itself says where they begin and end.
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

use super::card;
use super::layouts::{Layout, Near};
use super::promise;

pub(crate) const SWITCH: &str = "XIAOHU_NATIVE_TARGET_ALIASING";

/// Minimum allocation size eligible for placed-heap aliasing (2 MiB — avoids churn on tiny targets).
const MIN_ALIAS_BYTES: u64 = 2 << 20;
/// Maximum heap size multiplier tolerated when reusing a larger heap for a smaller overlapping target (2x).
const MAX_WASTE_RATIO: u64 = 2;

#[cfg(test)]
thread_local! {
    pub(super) static TEST_ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether placed-heap aliasing of non-overlapping render targets is enabled (`XIAOHU_NATIVE_TARGET_ALIASING=1`, off by default).
pub(crate) fn enabled() -> bool {
    #[cfg(test)]
    if TEST_ON.get() {
        return true;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        // (`watch` is no word for "on": nothing shares then.)
        let on = !watches() && xiaohu_native_core::switch::on(SWITCH);
        if on {
            tracing::info!("PC renderer: placed-heap aliasing for non-overlapping render targets is on ({SWITCH}=1)");
        }
        on
    })
}

fn is_watch(said: Option<&str>) -> bool {
    said.is_some_and(|said| said.trim().eq_ignore_ascii_case("watch"))
}

/// `XIAOHU_NATIVE_TARGET_ALIASING=watch`: nothing shares memory and no picture changes. The engine's barriers are counted ([`said`]), and the textures' line
/// says what sharing would come to ([`watch_line`]).
pub(crate) fn watches() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = is_watch(std::env::var(SWITCH).ok().as_deref());
        if on {
            tracing::info!("PC renderer: what the targets of the engine's pool could share is watched, and nothing shares any memory ({SWITCH}=watch)");
        }
        on
    })
}

/// What the engine's own barriers said of each of its textures while watched: how many there were, in how many what was in it before is nothing
/// (`LayoutBefore` undefined: it begins there), in how many what is in it from there on is nothing (`LayoutAfter` undefined: it ends there), whether the last
/// of them was such an end, and the frame of the last.
static SAID: OnceLock<Mutex<HashMap<usize, [u32; 5]>>> = OnceLock::new();

/// So many frames after the engine ended a target, with nothing done to it since, it is counted as holding nothing by the engine's own word.
const ENDED_FOR: u32 = 300;

/// A barrier of the engine's for the texture of `object` in frame `now`, while [`watches`].
pub(crate) fn said(object: usize, begins: bool, ends: bool, now: u32) {
    let mut all = SAID.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    let of = all.entry(object).or_default();
    *of = [of[0].saturating_add(1), of[1].saturating_add(u32::from(begins)), of[2].saturating_add(u32::from(ends)), u32::from(ends), now];
}

/// One of the engine's targets for [`watch_line`].
pub(crate) struct Watched {
    pub(crate) object: usize,
    /// Its bytes on the card.
    pub(crate) bytes: u64,
    /// The frame in which something was last done with it.
    pub(crate) last: u32,
    /// It may share where sharing is on: one level, one slice, one plane, nothing beside it.
    pub(crate) may: bool,
    /// The pages of the engine's pool behind it, rising.
    pub(crate) pages: Box<[u64]>,
}

/// Whether two rising lists of pages have one in common.
fn share_a_page(a: &[u64], b: &[u64]) -> bool {
    let (Some(&a_last), Some(&b_last)) = (a.last(), b.last()) else { return false };
    if a[0] > b_last || b[0] > a_last {
        return false;
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Equal => return true,
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
        }
    }
    false
}

/// Whether a target with these pages of the engine's pool (rising) shares one with each of `members`: the console has none of them at the same time as it.
/// Sharing one with some of them is not enough: two that share none may both hold a picture there.
pub(super) fn shares_with_all(members: &[Box<[u64]>], pages: &[u64]) -> bool {
    !members.is_empty() && members.iter().all(|member| share_a_page(member, pages))
}

/// Whether a target of `candidate_bytes` may lie in a heap of `heap_bytes`: large enough to be worth it, no larger than the heap, and the heap no more than
/// [`MAX_WASTE_RATIO`] times its size.
pub(super) fn fits(heap_bytes: u64, candidate_bytes: u64) -> bool {
    candidate_bytes >= MIN_ALIAS_BYTES && candidate_bytes <= heap_bytes && heap_bytes <= candidate_bytes.saturating_mul(MAX_WASTE_RATIO)
}

/// What sharing would come to. `all`: targets, each with its bytes on the card and the pages of the engine's pool behind it, rising. The largest first, each
/// goes into the first heap it [`fits`] and with all of whose members it shares a page ([`shares_with_all`]), else it has a heap of its own. How many found a
/// heap that was there, the bytes of all that were looked at, and the bytes of the heaps.
pub(super) fn could_share(all: &[(u64, &[u64])]) -> [u64; 3] {
    let mut order: Vec<usize> = (0..all.len()).filter(|&n| all[n].0 >= MIN_ALIAS_BYTES && !all[n].1.is_empty()).collect();
    order.sort_by_key(|&n| std::cmp::Reverse(all[n].0));
    let mut heaps: Vec<(u64, Vec<usize>)> = Vec::new();
    let mut joined = 0u64;
    for &n in &order {
        let (bytes, pages) = all[n];
        match heaps.iter().position(|(heap, members)| fits(*heap, bytes) && members.iter().all(|&m| share_a_page(all[m].1, pages))) {
            Some(at) => {
                heaps[at].1.push(n);
                joined += 1;
            }
            None => heaps.push((bytes, vec![n])),
        }
    }
    [joined, order.iter().map(|&n| all[n].0).sum(), heaps.iter().map(|(heap, _)| *heap).sum()]
}

/// For the textures' line while [`watches`]: `all` are the targets in the engine's pool that are drawn into, `now` is the frame.
///
/// * What those that may share would take by [`could_share`].
/// * Of how many of all of them the engine's barriers say where they begin with nothing and where they end: where it says so of every one, a target can be
///   given its heap exactly where the engine begins it, in whatever order lists are recorded.
/// * How many the engine ended at last, [`ENDED_FOR`] frames ago or more, with nothing done to them since: by its own word they hold nothing, which is more
///   than an address written over or a page taken says.
pub(crate) fn watch_line(all: &[Watched], now: u32) -> String {
    let worth: Vec<&Watched> = all.iter().filter(|w| w.bytes >= MIN_ALIAS_BYTES && !w.pages.is_empty()).collect();
    let may: Vec<(u64, &[u64])> = worth.iter().filter(|w| w.may).map(|w| (w.bytes, &w.pages[..])).collect();
    let [joined, card, heaps] = could_share(&may);
    let heard = SAID.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    let (mut begun, mut ended, mut over, mut counts) = ([0u64; 2], [0u64; 2], [0u64; 2], [0u64; 3]);
    for w in &worth {
        let Some(of) = heard.get(&w.object) else { continue };
        counts.iter_mut().zip(of).for_each(|(sum, n)| *sum += u64::from(*n));
        if of[1] != 0 {
            begun = [begun[0] + 1, begun[1] + w.bytes];
        }
        if of[2] != 0 {
            ended = [ended[0] + 1, ended[1] + w.bytes];
        }
        if is_over(of[3] != 0, of[4], w.last, now) {
            over = [over[0] + 1, over[1] + w.bytes];
        }
    }
    format!(
        "; sharing watched: {} targets of the engine's pool with {} MiB on the card could lie in {} MiB, {joined} of them in the heap of others that share pages of the pool with it one and all ({} MiB less); of {} targets there with {} MiB the engine's barriers say of {} ({} MiB) where they begin with nothing and of {} ({} MiB) where they end, {} and {} times in {} barriers; {} with {} MiB it ended {ENDED_FOR} frames ago or more and nothing was done with them since ({SWITCH}=watch)",
        may.len(),
        card >> 20,
        heaps >> 20,
        card.saturating_sub(heaps) >> 20,
        worth.len(),
        worth.iter().map(|w| w.bytes).sum::<u64>() >> 20,
        begun[0],
        begun[1] >> 20,
        ended[0],
        ended[1] >> 20,
        counts[1],
        counts[2],
        counts[0],
        over[0],
        over[1] >> 20,
    )
}

/// Whether a target holds nothing by the engine's own word: the last it said of it, in frame `said`, was that it ends (`ended`); nothing was done with it
/// since (`last`: when something was at last); and that is [`ENDED_FOR`] frames ago.
fn is_over(ended: bool, said: u32, last: u32, now: u32) -> bool {
    ended && last <= said && now.saturating_sub(said) >= ENDED_FOR
}

/// Whether `device` supports `D3D12_RESOURCE_HEAP_TIER_2` (required to freely alias RT/DS and UAV textures in one heap).
pub(super) fn supports_tier2(device: &ID3D12Device10) -> bool {
    let mut opts = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    // SAFETY: plain feature query into our stack struct.
    unsafe { device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS, (&raw mut opts).cast(), size_of_val(&opts) as u32) }.is_ok()
        && opts.ResourceHeapTier == D3D12_RESOURCE_HEAP_TIER_2
}

/// Shared state for one physical `ID3D12Heap` backing one or more aliased render targets.
pub(crate) struct Slot {
    /// Physical heap kept alive as long as any placed resource or slot references it.
    _heap: ID3D12Heap,
    /// Size of the heap in bytes.
    pub(crate) heap_bytes: u64,
    /// `Tex::id` currently owning the physical memory on the GPU (`0` before first activation).
    active_id: AtomicU32,
    /// Number of switches emitted on this heap.
    switches: AtomicU64,
}

// SAFETY: `ID3D12Heap` is free-threaded; remaining fields are atomics / immutable.
unsafe impl Send for Slot {}
// SAFETY: as above.
unsafe impl Sync for Slot {}

impl Slot {
    /// Activates `tex_id` as the active owner of this aliased heap.
    /// Returns `true` if the owner changed and an Enhanced Barriers aliasing discard transition must be emitted.
    #[inline]
    pub(crate) fn activate(&self, tex_id: u32) -> bool {
        let prev = self.active_id.swap(tex_id, Relaxed);
        if prev != tex_id {
            self.switches.fetch_add(1, Relaxed);
            true
        } else {
            false
        }
    }

    /// Returns whether `tex_id` is currently the active owner of this heap.
    #[inline]
    pub(crate) fn is_active(&self, tex_id: u32) -> bool {
        self.active_id.load(Relaxed) == tex_id
    }
}

/// Builds the Enhanced Barriers aliasing transition (`UNDEFINED -> target` with `DISCARD` and `SYNC_ALL`)
/// required by Microsoft's Direct3D 12 Enhanced Barriers specification when activating an aliased texture.
pub(crate) fn activation_barriers(resource: usize, near: Near, to: Layout) -> (D3D12_GLOBAL_BARRIER, D3D12_TEXTURE_BARRIER) {
    let (_, (after_sync, after_access)) = (Layout::Home.uses(), to.uses());
    let global = D3D12_GLOBAL_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC_ALL,
        SyncAfter: D3D12_BARRIER_SYNC_ALL,
        AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
        AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
    };
    let texture = D3D12_TEXTURE_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC_ALL,
        SyncAfter: after_sync,
        AccessBefore: D3D12_BARRIER_ACCESS_NO_ACCESS,
        AccessAfter: after_access,
        LayoutBefore: D3D12_BARRIER_LAYOUT_UNDEFINED,
        LayoutAfter: to.api(near),
        // SAFETY: caller ensures `resource` is a live `ID3D12Resource` raw pointer for the duration of the barrier call.
        pResource: unsafe { std::mem::transmute::<usize, std::mem::ManuallyDrop<Option<ID3D12Resource>>>(resource) },
        Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() },
        Flags: D3D12_TEXTURE_BARRIER_FLAG_DISCARD,
    };
    (global, texture)
}

struct Entry {
    /// The heap, for as long as a texture placed in it is there: it goes with the last of them.
    slot: Weak<Slot>,
    heap_bytes: u64,
    /// The console pool page numbers of each texture that was ever placed in this heap, rising. (One that went stays in the list: it only keeps others out.)
    members: Vec<Box<[u64]>>,
}

/// Pool of placed aliasing heaps for non-overlapping render targets.
pub(crate) struct AliasPool {
    tier2: bool,
    entries: Mutex<Vec<Entry>>,
    /// Total virtual bytes of placed textures placed into shared heaps (counting only the 2nd+ member per heap).
    saved_bytes: AtomicU64,
    aliased_targets: AtomicU64,
    heaps_created: AtomicU64,
    conflicts: AtomicU64,
    /// Resource sizes/hashes that hit a live conflict and must not be aliased again.
    blocked_objects: Mutex<HashSet<usize>>,
}

impl AliasPool {
    pub(crate) fn new(device: &ID3D12Device10) -> Self {
        Self {
            tier2: supports_tier2(device),
            entries: Mutex::new(Vec::new()),
            saved_bytes: AtomicU64::new(0),
            aliased_targets: AtomicU64::new(0),
            heaps_created: AtomicU64::new(0),
            conflicts: AtomicU64::new(0),
            blocked_objects: Mutex::new(HashSet::new()),
        }
    }

    pub(crate) fn is_ready(&self) -> bool {
        if !enabled() {
            return false;
        }
        let one = crate::engine::threads::one_queue();
        if !(self.tier2 && one) {
            // (Asked when a texture is made, so behind the start, where the queues are chosen. Without this word a run shows "0 aliased" and no reason.)
            static TOLD: std::sync::Once = std::sync::Once::new();
            TOLD.call_once(|| {
                tracing::warn!(
                    "PC renderer: {SWITCH}=1 shares nothing here: heaps of tier 2: {}, the title's compute beside its draws on one queue: {one} (XIAOHU_NATIVE_SECOND_QUEUE=0 has it so)",
                    self.tier2
                );
            });
        }
        self.tier2 && one
    }

    /// Marks `object` as non-aliasable after a runtime overlap conflict.
    pub(crate) fn note_conflict(&self, object: usize) {
        let n = self.conflicts.fetch_add(1, Relaxed) + 1;
        self.blocked_objects.lock().unwrap_or_else(|e| e.into_inner()).insert(object);
        if n <= 8 {
            tracing::warn!("PC renderer: target aliasing detected live overlap on object {object:#x}; future allocations stay dedicated ({SWITCH}=1)");
        }
    }

    /// Attempts to place a resource described by `desc` into a shared aliasing heap (or start a new aliasable heap for it)
    /// using its console render-target pool `pages`.
    /// Returns `Ok(Some((resource, slot, saved_bytes)))` on placed creation (`saved_bytes > 0` when sharing an existing heap).
    pub(crate) fn try_place(
        &self,
        device: &ID3D12Device10,
        object: usize,
        desc: &D3D12_RESOURCE_DESC1,
        clear: Option<&D3D12_CLEAR_VALUE>,
        casts: &[DXGI_FORMAT],
        pages: &[u64],
    ) -> Result<Option<(ID3D12Resource, Arc<Slot>, u64)>, String> {
        if !self.tier2 || pages.is_empty() {
            return Ok(None);
        }
        if self.blocked_objects.lock().unwrap_or_else(|e| e.into_inner()).contains(&object) {
            return Ok(None);
        }
        // SAFETY: plain allocation info query.
        let info = unsafe { device.GetResourceAllocationInfo2(0, 1, desc, None) };
        let req_bytes = info.SizeInBytes;
        if req_bytes < MIN_ALIAS_BYTES || req_bytes == u64::MAX {
            return Ok(None);
        }
        let align = info.Alignment.max(D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT as u64);

        // Try to find an existing heap whose size fits and each of whose members shares console pages with this target.
        let existing = {
            let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            // (A heap whose last texture went is gone with it.)
            entries.retain(|e| e.slot.strong_count() != 0);
            entries.iter_mut().find_map(|e| {
                if !(fits(e.heap_bytes, req_bytes) && e.heap_bytes.is_multiple_of(align) && shares_with_all(&e.members, pages)) {
                    return None;
                }
                // (None: its last texture goes just now.)
                let slot = e.slot.upgrade()?;
                e.members.push(pages.into());
                Some(slot)
            })
        };

        let (slot, shared) = match existing {
            Some(slot) => (slot, true),
            None => {
                // Allocate a new Tier-2 default heap sized for this target (rounded up to alignment).
                let heap_bytes = req_bytes.next_multiple_of(align);
                let heap_desc = D3D12_HEAP_DESC {
                    SizeInBytes: heap_bytes,
                    Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                    Alignment: align,
                    Flags: D3D12_HEAP_FLAG_CREATE_NOT_ZEROED,
                };
                let made = promise::again(|| {
                    let mut h: Option<ID3D12Heap> = None;
                    // SAFETY: plain D3D12 heap creation.
                    unsafe { device.CreateHeap(&heap_desc, &mut h) }.map(|()| h)
                });
                let Ok(Some(heap)) = made else {
                    return Ok(None);
                };
                card::stays(device, &heap, false);
                let slot = Arc::new(Slot { _heap: heap, heap_bytes, active_id: AtomicU32::new(0), switches: AtomicU64::new(0) });
                let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
                entries.push(Entry { slot: Arc::downgrade(&slot), heap_bytes, members: vec![pages.into()] });
                self.heaps_created.fetch_add(1, Relaxed);
                (slot, false)
            }
        };

        let cast_opt = if casts.is_empty() { None } else { Some(casts) };
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: placed resource at offset 0 inside our Tier-2 default heap with initial layout UNDEFINED per D3D12 Enhanced Barriers aliasing rules.
        let created = unsafe {
            device.CreatePlacedResource2(
                &slot._heap,
                0,
                desc,
                D3D12_BARRIER_LAYOUT_UNDEFINED,
                clear.map(std::ptr::from_ref),
                cast_opt,
                &mut resource,
            )
        };
        let Ok(()) = created else {
            return Ok(None);
        };
        let Some(resource) = resource else {
            return Ok(None);
        };
        let saved = if shared {
            self.saved_bytes.fetch_add(req_bytes, Relaxed);
            self.aliased_targets.fetch_add(1, Relaxed);
            req_bytes
        } else {
            0
        };
        Ok(Some((resource, slot, saved)))
    }

    pub(crate) fn saved_bytes(&self) -> u64 {
        self.saved_bytes.load(Relaxed)
    }

    pub(crate) fn line(&self) -> String {
        if !enabled() {
            return String::new();
        }
        let heaps = self.heaps_created.load(Relaxed);
        let aliased = self.aliased_targets.load(Relaxed);
        let saved = self.saved_bytes.load(Relaxed);
        let conflicts = self.conflicts.load(Relaxed);
        let switches: u64 = self.entries.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(|e| e.slot.upgrade()).map(|slot| slot.switches.load(Relaxed)).sum();
        format!(
            "; target aliasing: {aliased} aliased into {heaps} heaps ({} MiB saved, {switches} switches, {conflicts} conflicts; {SWITCH}=1)",
            saved >> 20
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
    };
    use windows::core::Interface;

    #[test]
    fn aliasing_switch_is_off_by_default_and_overlap_matcher_works() {
        if std::env::var_os(SWITCH).is_none() {
            assert!(!enabled());
        }
        let existing: Vec<Box<[u64]>> = vec![[10, 11, 12, 13].into()];
        // Overlapping pages within 2x heap size match.
        assert!(shares_with_all(&existing, &[12, 13, 14]) && fits(8 << 20, 6 << 20));
        // Disjoint pages do not match, nor do none, nor does a heap without a member.
        assert!(!shares_with_all(&existing, &[20, 21]) && !shares_with_all(&existing, &[]) && !shares_with_all(&[], &[10]));
        // Candidate larger than heap does not fit.
        assert!(!fits(8 << 20, 10 << 20));
        // Candidate smaller than MIN_ALIAS_BYTES or > 2x smaller than heap does not alias.
        assert!(!fits(8 << 20, 1 << 20) && !fits(16 << 20, 4 << 20));
    }

    /// A target goes into a heap only if the console has it at the same time as none of those in it: it shares a page with each of them, and not with
    /// some of them alone.
    #[test]
    fn a_heap_takes_only_what_shares_a_page_with_each_member() {
        // The first has pages 1 to 100, the second 50 to 150: they share. A third with 120 to 200 shares with the second alone.
        let (first, second, third): (Box<[u64]>, Box<[u64]>, Box<[u64]>) = ((1..=100).collect(), (50..=150).collect(), (120..=200).collect());
        assert!(share_a_page(&first, &second) && share_a_page(&second, &third) && !share_a_page(&first, &third));
        assert!(shares_with_all(&[first.clone()], &second));
        assert!(!shares_with_all(&[first.clone(), second.clone()], &third), "the first and the third may both hold a picture");
        assert!(shares_with_all(&[second.clone()], &third));
        // Pages that only touch at their ends, and lists that lie in one another's range without a page in common.
        assert!(share_a_page(&[1, 5, 9], &[9, 12]) && !share_a_page(&[1, 5, 9], &[2, 6, 8]) && !share_a_page(&[], &[1]));
    }

    /// What `=watch` reckons: the largest first, each into the first heap it fits and shares a page with every member of.
    #[test]
    fn what_could_share_is_reckoned_two_by_two() {
        const MIB: u64 = 1 << 20;
        let (first, second, third): (Vec<u64>, Vec<u64>, Vec<u64>) = ((1..=100).collect(), (50..=150).collect(), (120..=200).collect());
        // 8, 6 and 5 MiB: the second lies in the first's heap, the third cannot (it shares no page with the first) and has its own: 13 of 19 MiB.
        let (first, second, third) = (first.as_slice(), second.as_slice(), third.as_slice());
        assert_eq!(could_share(&[(8 * MIB, first), (6 * MIB, second), (5 * MIB, third)]), [1, 19 * MIB, 13 * MIB]);
        // In another order the same: the largest is looked at first.
        assert_eq!(could_share(&[(5 * MIB, third), (6 * MIB, second), (8 * MIB, first)]), [1, 19 * MIB, 13 * MIB]);
        // All on the same pages: one heap, as large as the largest. One of less than half the heap's size has its own, a small one and one without pages are not looked at.
        let same: Vec<u64> = (10..40).collect();
        let (pages, none): (&[u64], &[u64]) = (same.as_slice(), &[]);
        assert_eq!(could_share(&[(8 * MIB, pages), (8 * MIB, pages), (4 * MIB, pages)]), [2, 20 * MIB, 8 * MIB]);
        assert_eq!(could_share(&[(8 * MIB, pages), (3 * MIB, pages), (MIB, pages), (8 * MIB, none)]), [0, 11 * MIB, 11 * MIB]);
        assert_eq!(could_share(&[]), [0, 0, 0]);
        // The word that watches is no word for "on".
        assert!(is_watch(Some(" Watch ")) && !is_watch(Some("1")) && !is_watch(None));
        // The line for the log: two of 8 MiB on the same pages that may share and one with levels that may not. Of the first the engine said twice where
        // it begins and, in frame 40, where it ends.
        let pages: Box<[u64]> = same.clone().into();
        // (Objects no other test names: the count is one for the whole process.)
        let (one, other, third) = (usize::MAX - 7, usize::MAX - 8, usize::MAX - 9);
        said(one, true, false, 10);
        said(one, true, false, 30);
        said(one, false, true, 40);
        let watched = |object, last, may| Watched { object, bytes: 8 * MIB, last, may, pages: pages.clone() };
        let all = [watched(one, 40, true), watched(other, 0, true), watched(third, 0, false)];
        let line = watch_line(&all, 40 + ENDED_FOR);
        assert!(line.contains("2 targets of the engine's pool with 16 MiB on the card could lie in 8 MiB, 1 of them") && line.contains("(8 MiB less)"), "{line}");
        assert!(line.contains("of 3 targets there with 24 MiB the engine's barriers say of 1 (8 MiB) where they begin with nothing and of 1 (8 MiB) where they end, 2 and 1 times in 3 barriers"), "{line}");
        assert!(line.contains("; 1 with 8 MiB it ended 300 frames ago or more and nothing was done with them since"), "{line}");
        // Not yet that long ago, or something was done with it behind the engine's word, or the last word was another: it is not over.
        assert!(is_over(true, 40, 40, 40 + ENDED_FOR) && !is_over(true, 40, 40, 39 + ENDED_FOR) && !is_over(true, 40, 41, 999) && !is_over(false, 40, 40, 999));
        assert!(watch_line(&all, 39 + ENDED_FOR).contains("; 0 with 0 MiB it ended"));
    }

    /// Real GPU D3D12 Debug Layer test: aliases two color render targets (RGBA8 and RGBA16F) and a D32_FLOAT depth target
    /// at offset 0 of a single `ID3D12Heap` via `CreatePlacedResource2`, transitions each with Enhanced Barriers
    /// (`SYNC_ALL` + `UNDEFINED -> target` + `DISCARD`), clears/reads them, verifies pixel values, and asserts zero debug complaints.
    #[test]
    fn placed_aliasing_with_enhanced_barriers_passes_d3d12_debug_layer() {
        let Some(gpu) = Gpu::get() else { return };
        let device10: ID3D12Device10 = gpu.device.cast().expect("ID3D12Device10");
        if !supports_tier2(&device10) {
            return;
        }
        let pool = AliasPool::new(&device10);
        let mk_desc = |format: DXGI_FORMAT, flags: D3D12_RESOURCE_FLAGS| D3D12_RESOURCE_DESC1 {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Alignment: 0,
            Width: 1024,
            Height: 1024,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: flags,
            ..Default::default()
        };
        let desc_a = mk_desc(DXGI_FORMAT_R16G16B16A16_FLOAT, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET);
        let desc_b = mk_desc(DXGI_FORMAT_R8G8B8A8_UNORM, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET);
        let desc_c = mk_desc(DXGI_FORMAT_D32_FLOAT, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL);
        let pages: Vec<u64> = (100..132).collect();

        let (res_a, slot_a, saved_a) = pool.try_place(&device10, 0x10000, &desc_a, None, &[], &pages).unwrap().expect("placed A");
        let (res_b, slot_b, saved_b) = pool.try_place(&device10, 0x20000, &desc_b, None, &[], &pages).unwrap().expect("placed B");
        let (res_c, slot_c, saved_c) = pool.try_place(&device10, 0x30000, &desc_c, None, &[], &pages).unwrap().expect("placed C");

        assert!(Arc::ptr_eq(&slot_a, &slot_b) && Arc::ptr_eq(&slot_a, &slot_c), "all three share one heap");
        assert_eq!(saved_a, 0);
        assert!(saved_b >= MIN_ALIAS_BYTES && saved_c >= MIN_ALIAS_BYTES);
        assert_eq!(pool.saved_bytes(), saved_b + saved_c);

        // Create RTVs for A and B, DSV for C, and a readback buffer for B's first row.
        let rtv_heap: ID3D12DescriptorHeap = unsafe {
            gpu.device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                NumDescriptors: 2,
                ..Default::default()
            })
        }
        .unwrap();
        let dsv_heap: ID3D12DescriptorHeap = unsafe {
            gpu.device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_DSV,
                NumDescriptors: 1,
                ..Default::default()
            })
        }
        .unwrap();
        let rtv_step = unsafe { gpu.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) } as usize;
        let rtv_a = unsafe { rtv_heap.GetCPUDescriptorHandleForHeapStart() };
        let rtv_b = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: rtv_a.ptr + rtv_step };
        let dsv_c = unsafe { dsv_heap.GetCPUDescriptorHandleForHeapStart() };
        unsafe {
            gpu.device.CreateRenderTargetView(&res_a, None, rtv_a);
            gpu.device.CreateRenderTargetView(&res_b, None, rtv_b);
            gpu.device.CreateDepthStencilView(&res_c, None, dsv_c);
        }

        let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let mut total_bytes = 0u64;
        unsafe { gpu.device.GetCopyableFootprints(&res_b.GetDesc(), 0, 1, 0, Some(&mut footprint), None, None, Some(&mut total_bytes)) };
        let mut readback: Option<ID3D12Resource> = None;
        let rb_heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        let rb_desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: total_bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        unsafe {
            gpu.device
                .CreateCommittedResource(&rb_heap, D3D12_HEAP_FLAG_NONE, &rb_desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut readback)
        }
        .expect("readback buffer");
        let readback = readback.unwrap();

        gpu.run(|list| unsafe {
            // 1. Activate A (UNDEFINED -> RENDER_TARGET + DISCARD) and clear to red.
            assert!(slot_a.activate(1));
            let (g, t) = activation_barriers(res_a.as_raw() as usize, Near::No, Layout::Target);
            list.Barrier(&[
                D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &g } },
                D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_TEXTURE, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: &t } },
            ]);
            list.ClearRenderTargetView(rtv_a, &[1.0, 0.0, 0.0, 1.0], None);

            // 2. Switch heap to B (SYNC_ALL + UNDEFINED -> RENDER_TARGET + DISCARD), clear to blue, copy to readback.
            assert!(slot_b.activate(2));
            let (g, t) = activation_barriers(res_b.as_raw() as usize, Near::No, Layout::Target);
            list.Barrier(&[
                D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &g } },
                D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_TEXTURE, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: &t } },
            ]);
            list.ClearRenderTargetView(rtv_b, &[0.0, 0.25, 1.0, 1.0], None);

            let to_copy = D3D12_TEXTURE_BARRIER {
                SyncBefore: D3D12_BARRIER_SYNC_RENDER_TARGET,
                SyncAfter: D3D12_BARRIER_SYNC_COPY,
                AccessBefore: D3D12_BARRIER_ACCESS_RENDER_TARGET,
                AccessAfter: D3D12_BARRIER_ACCESS_COPY_SOURCE,
                LayoutBefore: D3D12_BARRIER_LAYOUT_RENDER_TARGET,
                LayoutAfter: D3D12_BARRIER_LAYOUT_COPY_SOURCE,
                pResource: std::mem::transmute::<usize, std::mem::ManuallyDrop<Option<ID3D12Resource>>>(res_b.as_raw() as usize),
                Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() },
                Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
            };
            list.Barrier(&[D3D12_BARRIER_GROUP {
                Type: D3D12_BARRIER_TYPE_TEXTURE,
                NumBarriers: 1,
                Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: &to_copy },
            }]);
            let dst = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::ManuallyDrop::new(Some(readback.clone())),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
            };
            let src = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::ManuallyDrop::new(Some(res_b.clone())),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            list.CopyTextureRegion(&dst, 0, 0, 0, &src, None);

            // 3. Switch heap to depth C (SYNC_ALL + UNDEFINED -> DEPTH_STENCIL_WRITE + DISCARD) and clear depth.
            assert!(slot_c.activate(3));
            let (g, t) = activation_barriers(res_c.as_raw() as usize, Near::No, Layout::Depth);
            list.Barrier(&[
                D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &g } },
                D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_TEXTURE, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: &t } },
            ]);
            list.ClearDepthStencilView(dsv_c, D3D12_CLEAR_FLAG_DEPTH, 1.0, 0, None);
        });

        let mut ptr = std::ptr::null_mut();
        unsafe { readback.Map(0, None, Some(&mut ptr)) }.unwrap();
        let pixel = unsafe { std::slice::from_raw_parts(ptr as *const u8, 4) }.to_vec();
        unsafe { readback.Unmap(0, None) };
        assert_eq!(pixel, [0, 64, 255, 255], "aliased target B must read back its blue clear");
        // Verify conflict blocking prevents future aliasing on that object.
        pool.note_conflict(0x40000);
        assert!(pool.try_place(&device10, 0x40000, &desc_b, None, &[], &pages).unwrap().is_none());
        let complaints = gpu.complaints();
        assert!(complaints.is_empty(), "D3D12 debug layer complaints: {complaints:?}");
    }
}
