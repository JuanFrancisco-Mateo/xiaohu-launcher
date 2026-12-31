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
use std::collections::HashSet;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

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
        let on = xiaohu_native_core::switch::on(SWITCH);
        if on {
            tracing::info!("PC renderer: placed-heap aliasing for non-overlapping render targets is on ({SWITCH}=1)");
        }
        on
    })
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
    slot: Arc<Slot>,
    /// Union of console pool page numbers of textures placed in this heap.
    pages: HashSet<u64>,
    /// Live texture count placed in this heap (for accounting).
    members: u32,
}

/// Pure matching check: returns true if `candidate_pages` shares at least one console physical page with `existing_pages`
/// and `candidate_bytes` fits inside `heap_bytes` without excessive slack.
pub(super) fn pages_overlap_and_fit(existing_pages: &HashSet<u64>, candidate_pages: &[u64], heap_bytes: u64, candidate_bytes: u64) -> bool {
    if candidate_pages.is_empty() || candidate_bytes < MIN_ALIAS_BYTES || candidate_bytes > heap_bytes {
        return false;
    }
    if heap_bytes > candidate_bytes.saturating_mul(MAX_WASTE_RATIO) {
        return false;
    }
    candidate_pages.iter().any(|p| existing_pages.contains(p))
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
        self.tier2 && enabled() && crate::engine::threads::one_queue()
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

        // Try to find an existing heap whose console pages overlap this target and whose size fits.
        let existing = {
            let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            let found = entries
                .iter_mut()
                .find(|e| pages_overlap_and_fit(&e.pages, pages, e.slot.heap_bytes, req_bytes) && e.slot.heap_bytes.is_multiple_of(align));
            found.map(|e| {
                e.pages.extend(pages.iter().copied());
                e.members += 1;
                e.slot.clone()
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
                entries.push(Entry { slot: slot.clone(), pages: pages.iter().copied().collect(), members: 1 });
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
        let switches: u64 = self.entries.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|e| e.slot.switches.load(Relaxed)).sum();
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
        let existing: HashSet<u64> = [10, 11, 12, 13].into_iter().collect();
        // Overlapping pages within 2x heap size match.
        assert!(pages_overlap_and_fit(&existing, &[12, 13, 14], 8 << 20, 6 << 20));
        // Disjoint pages do not match.
        assert!(!pages_overlap_and_fit(&existing, &[20, 21], 8 << 20, 6 << 20));
        // Candidate larger than heap does not fit.
        assert!(!pages_overlap_and_fit(&existing, &[10, 11], 8 << 20, 10 << 20));
        // Candidate smaller than MIN_ALIAS_BYTES or > 2x smaller than heap does not alias.
        assert!(!pages_overlap_and_fit(&existing, &[10], 8 << 20, 1 << 20));
        assert!(!pages_overlap_and_fit(&existing, &[10], 16 << 20, 4 << 20));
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
