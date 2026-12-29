//! Memory of the card's that the processor writes in place, by NVIDIA's driver: for its cards of which Windows says they have none.
//!
//! Windows offers such heaps (`GPU_UPLOAD`) from Windows 11 24H2 on, and not for every card, however much of the card's memory the processor can
//! reach. NVIDIA's driver makes them where Windows does not (`NvAPI_D3D12_CreateHeap2`), and says how much there is
//! (`NvAPI_D3D12_QueryCpuVisibleVidmem`). It is asked if the player says so (`nvapi_cvv = on`), and only where Windows has none: without either what
//! the processor writes goes to the card by copies (`carry.rs`). With Resizable BAR off a card shows up to 256 MiB, which is not enough. From Xiaohu Native's `nvapi.rs` (GPL-3.0-or-later).
//!
//! Before 24H2 Windows can have them too, where its developer mode is on, if it is asked before the first device ([`ask_windows`]).
//!
//! What a card shows without Resizable BAR is not enough for all of it, but it is for what the engine writes all the time and never says it is done with: the
//! constants, and the heap in which the card counts what is to be drawn. `XIAOHU_NATIVE_PC_NOREBAR_WINDOW=1` puts that there ([`window`]). Off until measured.
//!
//! `XIAOHU_NATIVE_PC_RENDER_GPU_UPLOAD=0` does as if Windows had none, to try this on a card that has both.
use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::*};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{GUID, Interface};

use super::driver_profile::{Driver, NVIDIA};

const QUERY: u32 = 0x2632_2bc3;
const CREATE_HEAP: u32 = 0x924b_e9d6;
/// `NV_D3D12_HEAP_FLAG_CPUVISIBLE_VIDMEM`.
const SEEN: u32 = 1;
/// `NVAPI_OUT_OF_MEMORY` from `nvapi_lite_common.h`.
const OUT_OF_MEMORY: i32 = -130;
/// A card shows as much without Resizable BAR.
const LITTLE: u64 = 256 << 20;

/// `XIAOHU_NATIVE_CVV_OOM_RETRY=0`: do not mark `NVAPI_OUT_OF_MEMORY` (`-130`) with `0x8007000E` so `promise::again_in_words` retries it.
fn marks_oom() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::system::ram::on("XIAOHU_NATIVE_CVV_OOM_RETRY"))
}

/// `NV_HEAP_PARAMS_V1`.
#[repr(C)]
struct Params {
    version: u32,
    flags: u32,
}

const VERSION: u32 = size_of::<Params>() as u32 | 1 << 16;
const _: () = assert!(VERSION == 0x0001_0008);

/// Ordinary memory, which processor and card both see. (The kind that windows' tiles can be, too.)
pub(super) const ORDINARY: D3D12_HEAP_PROPERTIES = D3D12_HEAP_PROPERTIES {
    Type: D3D12_HEAP_TYPE_CUSTOM,
    CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
    MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
    CreationNodeMask: 0,
    VisibleNodeMask: 0,
};

type Query = unsafe extern "C" fn(*mut c_void, *mut u64, *mut u64) -> i32;
type CreateHeap = unsafe extern "C" fn(*mut c_void, *const D3D12_HEAP_DESC, *const Params, *const GUID, *mut *mut c_void) -> i32;

static ASKED: AtomicBool = AtomicBool::new(false);
/// How heaps are made, once a card gets them this way.
static MAKES: OnceLock<CreateHeap> = OnceLock::new();
/// How much of it there is, asked again while the game runs ([`left`]).
static ASKS: OnceLock<Query> = OnceLock::new();

/// The same two where all goes by copies, for one heap in what the driver shows ([`window`]). (Not [`MAKES`]: who finds that takes all heaps from there.)
static WINDOW: OnceLock<(CreateHeap, Query)> = OnceLock::new();
/// So much of what the driver shows stays free: it has things of its own there, and so have other programs.
const SPARE: u64 = 32 << 20;

#[cfg(test)]
pub(crate) fn asked() -> bool {
    ASKED.load(Relaxed)
}

/// What the setting says. Before the card is chosen.
pub(crate) fn ask(on: bool) {
    ASKED.store(on, Relaxed);
}

/// The first build of Windows that has such heaps without being asked: 11 24H2.
const WITHOUT_ASKING: u32 = 26100;
/// `D3D12GPUUploadHeapsOnUnsupportedOS`, of the runtimes from 1.615 on.
const ON_OLDER_WINDOWS: GUID = GUID::from_u128(0x45dc51f3_767f_4588_b206_0baa2b16fbae);

/// Whether Windows has to be asked for them. (Wine's Direct3D has nothing to ask.)
fn has_to_be_asked(build: Option<u32>, wine: bool) -> bool {
    !wine && build.is_some_and(|b| b < WITHOUT_ASKING)
}

/// Asks a Windows older than 11 24H2 for such heaps, once, before the first device. It gives them if its developer mode is on, and refuses
/// otherwise, which changes nothing. As Xiaohu Native's own renderer does (`apps/start`'s `agility.rs`, after SergeAx's PR #859).
pub(super) fn ask_windows() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let build = crate::panels::windows_build();
        if !has_to_be_asked(build, crate::panels::on_wine()) {
            return;
        }
        let build = build.unwrap_or(0);
        // SAFETY: one feature, which takes no settings, before any device.
        match unsafe { D3D12EnableExperimentalFeatures(1, &ON_OLDER_WINDOWS, None, None) } {
            Ok(()) => tracing::info!("PC renderer: Windows (build {build}) is asked for memory of the card the processor writes in place"),
            Err(e) => tracing::info!("PC renderer: Windows (build {build}) gives no memory of the card the processor writes in place: its developer mode is off ({:#010x})", e.code().0),
        }
    });
}

/// What Windows says of such heaps on this card.
pub(super) fn by_windows(device: &ID3D12Device) -> bool {
    static TAKEN: OnceLock<bool> = OnceLock::new();
    if *TAKEN.get_or_init(|| std::env::var("XIAOHU_NATIVE_PC_RENDER_GPU_UPLOAD").is_ok_and(|v| matches!(v.trim(), "0" | "off"))) {
        return false;
    }
    if super::crawl::by_copies() {
        return false;
    }
    let mut said = D3D12_FEATURE_DATA_D3D12_OPTIONS16::default();
    // SAFETY: a plain query into our own structure.
    let known = unsafe { device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS16, (&raw mut said).cast(), size_of_val(&said) as u32) };
    known.is_ok() && said.GPUUploadHeapSupported.as_bool()
}

/// Whether the processor can write this card's memory in place: by Windows, or by its driver if it is NVIDIA's.
pub(super) fn there(device: &ID3D12Device, vendor: u32) -> bool {
    if by_windows(device) {
        if ASKED.load(Relaxed) {
            tracing::info!("nvapi_cvv: not needed, Windows has memory of this card the processor writes in place");
        }
        return true;
    }
    // (The driver's own lie in the same memory.)
    if vendor != NVIDIA || !ASKED.load(Relaxed) || super::crawl::by_copies() {
        return false;
    }
    match seen(device) {
        Ok(all) if enough(all) => {
            let left = left(device).map_or(0, |(_, left)| left);
            tracing::info!("nvapi_cvv: on: memory of the card the processor writes in place comes from NVIDIA's driver, which shows {} MiB of it, {} MiB of them free", all >> 20, left >> 20);
            true
        }
        Ok(all) => {
            tracing::warn!("nvapi_cvv: of no use: the processor sees {} MiB of the card's memory (Resizable BAR is off)", all >> 20);
            false
        }
        Err(why) => {
            tracing::warn!("nvapi_cvv: of no use: {why}");
            false
        }
    }
}

/// Whether heaps can be had, by whichever way the card was chosen with.
pub(super) fn has(device: &ID3D12Device) -> bool {
    MAKES.get().is_some() || by_windows(device)
}

/// For tests: with `XIAOHU_NATIVE_PC_RENDER_GPU_UPLOAD=0` all of them try the driver's, with `off` they do without any (copies).
#[cfg(test)]
pub(super) fn tried(device: &ID3D12Device) {
    if !by_windows(device) && !std::env::var("XIAOHU_NATIVE_PC_RENDER_GPU_UPLOAD").is_ok_and(|v| v == "off") {
        let _ = seen(device).inspect_err(|why| println!("nothing of the driver's: {why}"));
    }
}

fn enough(all: u64) -> bool {
    all > LITTLE
}

/// What a player whose card has none of it could do.
pub(super) fn advice(vendor: u32) -> &'static str {
    if vendor == NVIDIA && !ASKED.load(Relaxed) { "; if it is on, `nvapi_cvv = on` in settings.ini gets it from NVIDIA's driver" } else { "" }
}

/// How much of the card's memory the driver shows the processor. From here on it can make heaps of it, if that is [`enough`].
fn seen(device: &ID3D12Device) -> Result<u64, String> {
    let driver = Driver::load().map_err(|e| e.0)?;
    // SAFETY: the functions' numbers and types from NVIDIA's header; a live device and two places for the answers.
    unsafe {
        let query: Query = driver.get(QUERY).map_err(|e| e.0)?;
        let makes: CreateHeap = driver.get(CREATE_HEAP).map_err(|e| e.0)?;
        let (mut all, mut free) = (0, 0);
        match query(device.as_raw(), &mut all, &mut free) {
            0 => {
                // (With too little of it none may be made: [`heap`] goes by this, and the game crawled in heaps that found no room there.)
                if enough(all) {
                    let _ = (MAKES.set(makes), ASKS.set(query));
                }
                Ok(all)
            }
            said => Err(format!("NvAPI_D3D12_QueryCpuVisibleVidmem: {said}")),
        }
    }
}

/// How much of the card's memory the driver shows the processor, and how much of that is free now. `None`: its heaps are not used. (A card may show
/// less than it has, and what finds no room there can only lie somewhere else.)
pub(super) fn left(device: &ID3D12Device) -> Option<(u64, u64)> {
    let (mut all, mut free) = (0, 0);
    // SAFETY: as in [`seen`].
    (unsafe { ASKS.get()?(device.as_raw(), &mut all, &mut free) } == 0).then_some((all, free))
}

/// `XIAOHU_NATIVE_PC_NOREBAR_WINDOW=1`, on a card that is not known to crawl over what the processor wrote in place.
pub(super) fn window_wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_PC_NOREBAR_WINDOW")) && !super::crawl::by_copies()
}

fn finds_room(free: u64, bytes: u64) -> bool {
    free >= bytes.saturating_add(SPARE)
}

/// Whether the driver shows only a small non-Resizable-BAR window (256 MiB or less).
pub(super) fn is_small_window(all: u64) -> bool {
    !enough(all)
}

/// Whether `bytes` find room in what NVIDIA's driver shows the processor, however little that is: how much it shows, and how much of it is free. From here on
/// [`in_window`] makes heaps there.
pub(super) fn window(device: &ID3D12Device, bytes: u64) -> Result<(u64, u64), String> {
    if super::card::maker().is_some_and(|maker| maker != NVIDIA) {
        return Err("the card is not NVIDIA's".into());
    }
    let driver = Driver::load().map_err(|e| e.0)?;
    // SAFETY: as in [`seen`].
    let both: (CreateHeap, Query) = unsafe { (driver.get(CREATE_HEAP).map_err(|e| e.0)?, driver.get(QUERY).map_err(|e| e.0)?) };
    let _ = WINDOW.set(both);
    let (all, free) = window_left(device).ok_or("the driver does not say how much it shows")?;
    if !finds_room(free, bytes) {
        return Err(format!("{} MiB of {} are free, and {} and {} to spare are needed", free >> 20, all >> 20, bytes >> 20, SPARE >> 20));
    }
    Ok((all, free))
}

/// As [`left`], for [`window`].
pub(super) fn window_left(device: &ID3D12Device) -> Option<(u64, u64)> {
    let &(_, query) = WINDOW.get()?;
    let (mut all, mut free) = (0, 0);
    // SAFETY: as in [`seen`].
    (unsafe { query(device.as_raw(), &mut all, &mut free) } == 0).then_some((all, free))
}

/// A heap there. (Behind [`window`].)
pub(super) fn in_window(device: &ID3D12Device, desc: &D3D12_HEAP_DESC) -> Result<ID3D12Heap, String> {
    let &(makes, _) = WINDOW.get().ok_or("nobody asked the driver for it")?;
    by_driver(device, desc, makes)
}

/// A heap for buffers in memory of the card's that the processor writes in place: `desc` is one of Windows' own kind. Where there is none it is ordinary
/// memory, which the card reads over the bus.
pub(super) fn heap(device: &ID3D12Device, desc: &D3D12_HEAP_DESC) -> Result<ID3D12Heap, String> {
    if by_windows(device) {
        let mut heap = None;
        // SAFETY: a plain creation.
        unsafe { device.CreateHeap(desc, &mut heap) }.map_err(crate::d3d::err("a heap"))?;
        return heap.ok_or_else(|| "no heap".into());
    }
    let Some(makes) = MAKES.get() else {
        let desc = D3D12_HEAP_DESC { Properties: ORDINARY, ..*desc };
        let mut heap = None;
        // SAFETY: a plain creation.
        unsafe { device.CreateHeap(&desc, &mut heap) }.map_err(crate::d3d::err("a heap of ordinary memory"))?;
        return heap.ok_or_else(|| "no heap of ordinary memory".into());
    };
    by_driver(device, desc, *makes)
}

fn by_driver(device: &ID3D12Device, desc: &D3D12_HEAP_DESC, makes: CreateHeap) -> Result<ID3D12Heap, String> {
    let properties = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_CUSTOM,
        CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_COMBINE,
        MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
        ..Default::default()
    };
    let desc = D3D12_HEAP_DESC { Properties: properties, ..*desc };
    let params = Params { version: VERSION, flags: SEEN };
    let mut made = std::ptr::null_mut();
    // SAFETY: a live device and descriptions that live for the call; what comes back is a heap that is ours.
    unsafe {
        match makes(device.as_raw(), &desc, &params, &ID3D12Heap::IID, &mut made) {
            0 if !made.is_null() => Ok(ID3D12Heap::from_raw(made)),
            OUT_OF_MEMORY if marks_oom() => Err(format!("a heap by NvAPI_D3D12_CreateHeap2: {OUT_OF_MEMORY} (0x8007000E)")),
            said => Err(format!("a heap by NvAPI_D3D12_CreateHeap2: {said}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testgpu::Gpu;
    use super::*;

    #[test]
    fn only_a_windows_before_24h2_has_to_be_asked() {
        for (build, wine, ask) in [(Some(19045), false, true), (Some(22631), false, true), (Some(26099), false, true), (Some(26100), false, false), (Some(26300), false, false), (Some(19045), true, false), (None, false, false)] {
            assert_eq!(has_to_be_asked(build, wine), ask, "{build:?} {wine}");
        }
    }

    #[test]
    fn as_much_as_without_resizable_bar_is_too_little() {
        assert_eq!([0, 256 << 20, (256 << 20) + 1, 12 << 30].map(enough), [false, false, true, true]);
    }

    #[test]
    fn the_window_of_an_old_bar_has_room_for_what_the_engine_only_writes() {
        // (120 MiB of the frames' data; a card without Resizable BAR shows some 200 to 256.)
        assert_eq!([256, 214, 152, 151, 0].map(|free| finds_room(free << 20, 120 << 20)), [true, true, true, false, false]);
        assert_eq!([0, 256 << 20, (256 << 20) + 1].map(is_small_window), [true, true, false]);
    }

    /// (Passes by on a card without it.)
    #[test]
    fn the_drivers_heaps_are_written_by_the_processor_and_read_by_the_card() {
        let Some(gpu) = Gpu::get() else { return };
        let all = match seen(&gpu.device) {
            Ok(all) => all,
            Err(why) => return println!("none here: {why}"),
        };
        println!("the driver shows {} MiB", all >> 20);
        if !enough(all) {
            assert!(left(&gpu.device).is_none() && has(&gpu.device) == by_windows(&gpu.device), "too little of it is used all the same");
            return;
        }
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: 4 << 20,
            Alignment: D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT.into(),
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS | D3D12_HEAP_FLAG_CREATE_NOT_ZEROED,
            ..Default::default()
        };
        if by_windows(&gpu.device) {
            // (`heap` would go to Windows: the driver's own way is what is tried here.)
            println!("Windows has it too; XIAOHU_NATIVE_PC_RENDER_GPU_UPLOAD=0 tries the driver's");
            return;
        }
        let heap = heap(&gpu.device, &desc).expect("a heap");
        // SAFETY: a plain question.
        assert_eq!(unsafe { heap.GetDesc() }.SizeInBytes, desc.SizeInBytes);
        let (shown, free) = left(&gpu.device).expect("the driver says how much is free");
        println!("{} MiB of {} are free", free >> 20, shown >> 20);
        assert!(shown == all && free <= all);
    }
}
