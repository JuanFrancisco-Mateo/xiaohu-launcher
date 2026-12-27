//! Opt-in gameplay-only watcher for Direct3D 12's `"D3D Background Thread N"`
//! workers (`XIAOHU_D3D_BG_WATCH` / `VICTORY_D3D_BG_WATCH`, off by default).
//!
//! Without Windows Developer Mode enabled, `ID3D12Device6::SetBackgroundProcessingMode`
//! cannot disable the D3D12 runtime's background shader-recompilation threads.
//! While the player is actively in the world (and never during startup, shader
//! warmup, loading screens, or menus), this watcher walks threads of our own
//! process only via `NtGetNextThread` and holds matched threads at
//! `THREAD_PRIORITY_BELOW_NORMAL` (never `IDLE`, avoiding lock-inversion stalls)
//! with EcoQoS and a soft 2-logical-processor CPU set hint (highest two
//! compute-tile efficiency cores on hybrid CPUs, else the last two allowed
//! logical processors when at least four are available). Whenever a loading
//! screen or menu appears, every held thread is released back to its prior
//! priority and default scheduling.

use std::collections::{BTreeSet, HashMap};
use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, LocalFree};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThreadId, GetExitCodeThread, GetProcessAffinityMask,
    GetThreadDescription, GetThreadId, GetThreadPriority, GetThreadTimes, SetThreadInformation,
    SetThreadPriority, SetThreadSelectedCpuSets, THREAD_POWER_THROTTLING_CURRENT_VERSION,
    THREAD_POWER_THROTTLING_EXECUTION_SPEED, THREAD_POWER_THROTTLING_STATE,
    THREAD_PRIORITY_BELOW_NORMAL, THREAD_QUERY_INFORMATION, THREAD_SET_INFORMATION,
    THREAD_SET_LIMITED_INFORMATION, ThreadPowerThrottling,
};

const VAR_PRIMARY: &str = "XIAOHU_D3D_BG_WATCH";
const VAR_ALIAS: &str = "VICTORY_D3D_BG_WATCH";

/// What D3D12Core.dll names its background shader workers (`"D3D Background Thread %d"`).
const NAME: &str = "D3D Background Thread";
/// Presented frames required before the run counts as past startup.
const PLAY_AFTER_PRESENTS: u64 = 120;
/// Minimum draws per frame for active gameplay (menus and loading screens draw far fewer).
const PLAY_DRAWS: u32 = 3000;
const TICK: Duration = Duration::from_secs(1);
/// Interval between own-process thread scans: first minute, then steady state.
const SCAN_EARLY: Duration = Duration::from_secs(5);
const SCAN_LATER: Duration = Duration::from_secs(15);
const EARLY: Duration = Duration::from_secs(60);
/// Summary log cadence while the watcher is active.
const REPORT: Duration = Duration::from_secs(30);
const STILL_ACTIVE: u32 = 259;
const PRIORITY_UNKNOWN: i32 = i32::MAX;

/// Latest measured draws per frame from the 1 s frame meter in `host.rs`.
static DRAWS_PER_FRAME: AtomicU32 = AtomicU32::new(0);

/// Records the latest draws/frame figure from the frame meter (lock-free).
pub(crate) fn note_draws_per_frame(draws: u32) {
    DRAWS_PER_FRAME.store(draws, Ordering::Relaxed);
}

/// Uncached environment check for `XIAOHU_D3D_BG_WATCH` / `VICTORY_D3D_BG_WATCH`
/// (off by default).
pub(crate) fn enabled_from_env() -> bool {
    xiaohu_core::switch::on_either(VAR_PRIMARY, VAR_ALIAS)
}

/// Latched process-wide switch state (off by default).
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(enabled_from_env)
}

type NtGetNextThreadFn = unsafe extern "system" fn(
    HANDLE,
    HANDLE,
    u32,
    u32,
    u32,
    *mut HANDLE,
) -> i32;

type GetSystemCpuSetInformationFn =
    unsafe extern "system" fn(*mut u8, u32, *mut u32, HANDLE, u32) -> i32;

fn resolve_nt_get_next_thread() -> Option<NtGetNextThreadFn> {
    static FN: OnceLock<Option<NtGetNextThreadFn>> = OnceLock::new();
    *FN.get_or_init(|| {
        let name: [u16; 10] = [
            b'n' as u16, b't' as u16, b'd' as u16, b'l' as u16, b'l' as u16,
            b'.' as u16, b'd' as u16, b'l' as u16, b'l' as u16, 0,
        ];
        // SAFETY: NUL-terminated UTF-16 module name for permanently loaded `ntdll.dll`.
        let ntdll = unsafe { GetModuleHandleW(name.as_ptr()) };
        if ntdll.is_null() {
            return None;
        }
        // SAFETY: NUL-terminated export name in `ntdll.dll`.
        let proc = unsafe { GetProcAddress(ntdll, c"NtGetNextThread".as_ptr().cast()) }?;
        // SAFETY: `NtGetNextThread` has the exact ABI of `NtGetNextThreadFn`.
        Some(unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, NtGetNextThreadFn>(proc) })
    })
}

fn resolve_get_system_cpu_set_information() -> Option<GetSystemCpuSetInformationFn> {
    static FN: OnceLock<Option<GetSystemCpuSetInformationFn>> = OnceLock::new();
    *FN.get_or_init(|| {
        let name: [u16; 13] = [
            b'k' as u16, b'e' as u16, b'r' as u16, b'n' as u16, b'e' as u16,
            b'l' as u16, b'3' as u16, b'2' as u16, b'.' as u16, b'd' as u16,
            b'l' as u16, b'l' as u16, 0,
        ];
        // SAFETY: NUL-terminated UTF-16 module name for permanently loaded `kernel32.dll`.
        let k32 = unsafe { GetModuleHandleW(name.as_ptr()) };
        if k32.is_null() {
            return None;
        }
        // SAFETY: NUL-terminated export name in `kernel32.dll`.
        let proc = unsafe { GetProcAddress(k32, c"GetSystemCpuSetInformation".as_ptr().cast()) }?;
        // SAFETY: `GetSystemCpuSetInformation` has the exact ABI of `GetSystemCpuSetInformationFn`.
        Some(unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, GetSystemCpuSetInformationFn>(proc)
        })
    })
}

/// Starts the watcher thread once if `XIAOHU_D3D_BG_WATCH=1` and D3D12
/// background work was not already disabled via `XIAOHU_INTEL_NO_BACKGROUND_WORK`.
pub(crate) fn start(intel_no_bg: bool) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if !enabled() {
            return;
        }
        if intel_no_bg {
            tracing::info!(
                "D3D background watcher: skipped because D3D12 background work is already off \
                 (XIAOHU_INTEL_NO_BACKGROUND_WORK=1)"
            );
            return;
        }
        let Some(nt_next) = resolve_nt_get_next_thread() else {
            tracing::warn!("D3D background watcher: NtGetNextThread unavailable, leaving threads as they are");
            return;
        };
        crate::moment::want();
        tracing::info!(
            "D3D background watcher: active in play only, released in loading screens ({VAR_PRIMARY}=1)"
        );
        let spawned = std::thread::Builder::new()
            .name("xiaohu-d3dbg".to_owned())
            .spawn(move || watch(nt_next));
        if let Err(error) = spawned {
            tracing::warn!(%error, "D3D background watcher: failed to spawn watcher thread");
        }
    });
}

/// Windows SDK `SYSTEM_CPU_SET_INFORMATION` layout (32 bytes on x86-64).
#[repr(C)]
struct RawSystemCpuSetInformation {
    size: u32,
    info_type: i32,
    id: u32,
    group: u16,
    logical_processor_index: u8,
    core_index: u8,
    last_level_cache_index: u8,
    numa_node_index: u8,
    efficiency_class: u8,
    all_flags: u8,
    scheduling_class: u32,
    allocation_tag: u64,
}

const _: () = assert!(size_of::<RawSystemCpuSetInformation>() == 32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CpuRecord {
    id: u32,
    group: u16,
    lp: u8,
    llc: u8,
    efficiency_class: u8,
}

fn query_cpu_records() -> Vec<CpuRecord> {
    const CPU_SET_INFORMATION: i32 = 0;
    let Some(query) = resolve_get_system_cpu_set_information() else {
        return Vec::new();
    };
    let mut needed = 0u32;
    // SAFETY: size query with null buffer and valid output pointer.
    unsafe { query(std::ptr::null_mut(), 0, &mut needed, std::ptr::null_mut(), 0) };
    if needed == 0 {
        return Vec::new();
    }
    let mut buf = vec![0u8; needed as usize];
    // SAFETY: `buf` has `needed` writable bytes.
    if unsafe { query(buf.as_mut_ptr(), needed, &mut needed, std::ptr::null_mut(), 0) } == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut offset = 0usize;
    let limit = (needed as usize).min(buf.len());
    while offset + size_of::<RawSystemCpuSetInformation>() <= limit {
        // SAFETY: aligned copy via `read_unaligned` inside `buf[..limit]`.
        let raw = unsafe { buf.as_ptr().add(offset).cast::<RawSystemCpuSetInformation>().read_unaligned() };
        let step = raw.size as usize;
        if step < size_of::<RawSystemCpuSetInformation>() || offset + step > limit {
            break;
        }
        if raw.info_type == CPU_SET_INFORMATION {
            out.push(CpuRecord {
                id: raw.id,
                group: raw.group,
                lp: raw.logical_processor_index,
                llc: raw.last_level_cache_index,
                efficiency_class: raw.efficiency_class,
            });
        }
        offset += step;
    }
    out
}

/// Group-0 compute-tile efficiency-core logical processors (strictly excluding
/// SoC LP-E cores on 3-tier and disjoint-LLC hybrid processors).
fn compute_tile_e_lps(records: &[CpuRecord]) -> Vec<u8> {
    let classes: Vec<u8> = records
        .iter()
        .map(|r| r.efficiency_class)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .rev()
        .collect();
    if classes.len() <= 1 {
        return Vec::new();
    }
    let p_class = classes[0];
    let mut lps: Vec<u8> = if classes.len() >= 3 {
        let lpe_class = *classes.last().expect("len >= 3");
        records
            .iter()
            .filter(|r| r.group == 0 && r.efficiency_class < p_class && r.efficiency_class > lpe_class)
            .map(|r| r.lp)
            .collect()
    } else {
        let p_llcs: BTreeSet<(u16, u8)> = records
            .iter()
            .filter(|r| r.efficiency_class == p_class)
            .map(|r| (r.group, r.llc))
            .collect();
        let lower: Vec<&CpuRecord> = records
            .iter()
            .filter(|r| r.group == 0 && r.efficiency_class < p_class)
            .collect();
        let shared: Vec<u8> = lower
            .iter()
            .filter(|r| p_llcs.contains(&(r.group, r.llc)))
            .map(|r| r.lp)
            .collect();
        if !shared.is_empty() && shared.len() < lower.len() {
            shared
        } else {
            lower.into_iter().map(|r| r.lp).collect()
        }
    };
    lps.sort_unstable();
    lps.dedup();
    lps
}

/// Two logical processors for soft background placement: highest two allowed
/// compute-tile efficiency cores when at least two are in `process_mask`, else
/// the highest two allowed processors when at least four are in `process_mask`,
/// else 0 (no CPU-set cap).
fn choose(process_mask: u64, e_lps: &[u8]) -> u64 {
    let e = e_lps
        .iter()
        .filter(|&&lp| lp < 64)
        .fold(0u64, |m, &lp| m | (1u64 << lp))
        & process_mask;
    if e.count_ones() >= 2 {
        highest(e, 2)
    } else if process_mask.count_ones() >= 4 {
        highest(process_mask, 2)
    } else {
        0
    }
}

/// Highest `n` set bits of `mask`.
fn highest(mut mask: u64, n: u32) -> u64 {
    while mask.count_ones() > n {
        mask &= mask - 1;
    }
    mask
}

/// Maps a group-0 LP bitmask to Windows `CpuSet.Id`s for `SetThreadSelectedCpuSets`.
fn cpu_set_ids_for_mask(records: &[CpuRecord], mask: u64) -> Vec<u32> {
    if mask == 0 {
        return Vec::new();
    }
    records
        .iter()
        .filter(|r| r.group == 0 && r.lp < 64 && (mask & (1u64 << r.lp)) != 0)
        .map(|r| r.id)
        .collect()
}

fn current_process_mask() -> u64 {
    let (mut process, mut system) = (0usize, 0usize);
    // SAFETY: current process pseudo-handle and two writable affinity masks.
    if unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut process, &mut system) } == 0 {
        return 0;
    }
    process as u64
}

/// Pure gameplay gate: true only during active world gameplay, never during
/// startup, shader warmup, loading screens, dark stretches, or menus.
fn in_play(
    presented: u64,
    holding_input: bool,
    loading_screen: bool,
    world_drawn: bool,
    is_dark: bool,
    in_menu: bool,
    draws: u32,
) -> bool {
    presented >= PLAY_AFTER_PRESENTS
        && !holding_input
        && !loading_screen
        && world_drawn
        && !is_dark
        && !in_menu
        && draws >= PLAY_DRAWS
}

struct Held {
    handle: HANDLE,
    /// Original priority saved while held (`None` when released).
    prior: Option<i32>,
    /// Last applied CPU-set mask while held (re-applied if process affinity changes).
    applied_mask: u64,
    /// Processor time already accounted for, in 100 ns units.
    counted: u64,
}

fn watch(nt_next: NtGetNextThreadFn) {
    let records = query_cpu_records();
    let e_lps = compute_tile_e_lps(&records);
    // SAFETY: plain Win32 query of current thread ID.
    let self_tid = unsafe { GetCurrentThreadId() };
    let began = Instant::now();
    let mut threads: HashMap<u32, Held> = HashMap::new();
    let (mut scanned, mut reported) = (None::<Instant>, Instant::now());
    let (mut spent, mut held_for, mut releases) = (0u64, Duration::ZERO, 0u64);
    let mut logged_first_hold = false;
    let mut mask = choose(current_process_mask(), &e_lps);
    let mut set_ids = cpu_set_ids_for_mask(&records, mask);

    loop {
        std::thread::sleep(TICK);
        let draws = DRAWS_PER_FRAME.load(Ordering::Relaxed);
        let play = in_play(
            crate::queue::presented(),
            crate::pipeline::holding_input(),
            crate::loading_rest::is_loading_screen(),
            crate::draw::last_heap_pass() > 0,
            crate::loadwatch::is_dark(),
            crate::loadwatch::in_a_menu(),
            draws,
        );
        let every = if began.elapsed() < EARLY { SCAN_EARLY } else { SCAN_LATER };
        if scanned.is_none_or(|at| at.elapsed() >= every) {
            scanned = Some(Instant::now());
            let new_mask = choose(current_process_mask(), &e_lps);
            if new_mask != mask {
                mask = new_mask;
                set_ids = cpu_set_ids_for_mask(&records, mask);
            }
            find(nt_next, self_tid, &mut threads);
        }
        threads.retain(|_, t| {
            let mut code = 0u32;
            // SAFETY: valid owned thread handle and writable exit-code word.
            let alive = unsafe { GetExitCodeThread(t.handle, &mut code) } != 0 && code == STILL_ACTIVE;
            if !alive {
                spent += counted_since(t);
                // SAFETY: owned handle closed once when removed from the map.
                unsafe { CloseHandle(t.handle) };
            }
            alive
        });
        for t in threads.values_mut() {
            if play {
                hold(t, mask, &set_ids);
            } else if release(t) {
                releases += 1;
            }
        }
        if play && !threads.is_empty() {
            held_for += TICK;
            if !logged_first_hold {
                logged_first_hold = true;
                let lps: Vec<u32> = (0..64).filter(|&lp| mask & (1u64 << lp) != 0).collect();
                tracing::info!(
                    found = threads.len(),
                    held_on = ?lps,
                    draws_a_frame = draws,
                    "D3D background watcher: holding matched threads below normal priority with EcoQoS and soft CPU sets"
                );
            }
        }
        if reported.elapsed() >= REPORT {
            reported = Instant::now();
            spent += threads.values_mut().map(counted_since).sum::<u64>();
            let lps: Vec<u32> = (0..64).filter(|&lp| mask & (1u64 << lp) != 0).collect();
            tracing::info!(
                found = threads.len(),
                held_now = play && !threads.is_empty(),
                held_on = ?lps,
                held_seconds = held_for.as_secs(),
                releases,
                processor_seconds = format_args!("{:.1}", spent as f64 / 1e7),
                draws_a_frame = draws,
                "D3D background watcher: summary (below normal priority, EcoQoS, soft CPU sets in play only)"
            );
            (spent, held_for, releases) = (0, Duration::ZERO, 0);
        }
    }
}

/// Walks threads of this process only via `NtGetNextThread` and records any
/// new thread matching [`is_background`].
fn find(nt_next: NtGetNextThreadFn, self_tid: u32, threads: &mut HashMap<u32, Held>) {
    let access = THREAD_QUERY_INFORMATION | THREAD_SET_INFORMATION | THREAD_SET_LIMITED_INFORMATION;
    let mut at: HANDLE = std::ptr::null_mut();
    let mut kept = false;
    loop {
        let mut next: HANDLE = std::ptr::null_mut();
        // SAFETY: current process pseudo-handle, previous handle from this walk (or null),
        // and writable output handle.
        let status = unsafe { nt_next(GetCurrentProcess(), at, access, 0, 0, &mut next) };
        if !at.is_null() && !kept {
            // SAFETY: handle returned by the previous step, not retained in `threads`.
            unsafe { CloseHandle(at) };
        }
        if status < 0 || next.is_null() {
            return;
        }
        at = next;
        // SAFETY: valid thread handle from `NtGetNextThread`.
        let id = unsafe { GetThreadId(at) };
        kept = id != 0 && id != self_tid && !threads.contains_key(&id) && named(at);
        if kept {
            let mut held = Held { handle: at, prior: None, applied_mask: 0, counted: 0 };
            counted_since(&mut held);
            threads.insert(id, held);
        }
    }
}

fn named(thread: HANDLE) -> bool {
    let mut text: *mut u16 = std::ptr::null_mut();
    // SAFETY: system allocates NUL-terminated UTF-16 string freed via `LocalFree` below.
    if unsafe { GetThreadDescription(thread, &mut text) } < 0 || text.is_null() {
        return false;
    }
    // SAFETY: NUL-terminated UTF-16 string allocated by `GetThreadDescription`.
    let matched = is_background((0..).map(|i| unsafe { *text.add(i) }).take_while(|&c| c != 0));
    // SAFETY: frees the string returned by `GetThreadDescription`.
    let _ = unsafe { LocalFree(text.cast::<c_void>()) };
    matched
}

/// True for `"D3D Background Thread"` or `"D3D Background Thread <ascii digits>"`.
fn is_background(mut name: impl Iterator<Item = u16>) -> bool {
    if !NAME.encode_utf16().all(|c| name.next() == Some(c)) {
        return false;
    }
    match name.next() {
        None => true,
        Some(c) if c == u16::from(b' ') => {
            let mut digits = 0usize;
            name.all(|c| {
                digits += 1;
                (u16::from(b'0')..=u16::from(b'9')).contains(&c)
            }) && digits > 0
        }
        Some(_) => false,
    }
}

/// Processor time consumed by `t` since the last sample, in 100 ns units.
fn counted_since(t: &mut Held) -> u64 {
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: valid owned thread handle and four writable `FILETIME` outputs.
    if unsafe { GetThreadTimes(t.handle, &mut created, &mut exited, &mut kernel, &mut user) } == 0 {
        return 0;
    }
    let to_u64 = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
    let total = to_u64(kernel) + to_u64(user);
    let delta = total.saturating_sub(t.counted);
    t.counted = total;
    delta
}

fn set_eco_qos(thread: HANDLE, on: bool) {
    let bit = if on { THREAD_POWER_THROTTLING_EXECUTION_SPEED } else { 0 };
    let state = THREAD_POWER_THROTTLING_STATE {
        Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: bit,
        StateMask: bit,
    };
    // SAFETY: `state` is initialized and valid for the duration of the call.
    let _ = unsafe {
        SetThreadInformation(
            thread,
            ThreadPowerThrottling,
            (&raw const state).cast(),
            size_of_val(&state) as u32,
        )
    };
}

fn hold(t: &mut Held, mask: u64, set_ids: &[u32]) {
    // SAFETY: valid owned thread handle.
    let now = unsafe { GetThreadPriority(t.handle) };
    if t.prior.is_some() && now == THREAD_PRIORITY_BELOW_NORMAL && t.applied_mask == mask {
        return;
    }
    if t.prior.is_none() {
        t.prior = Some(now);
    }
    // SAFETY: valid owned thread handle.
    let _ = unsafe { SetThreadPriority(t.handle, THREAD_PRIORITY_BELOW_NORMAL) };
    set_eco_qos(t.handle, true);
    if !set_ids.is_empty() {
        // SAFETY: valid owned thread handle and live slice of Windows CPU-set IDs.
        let _ = unsafe { SetThreadSelectedCpuSets(t.handle, set_ids.as_ptr(), set_ids.len() as u32) };
    } else if t.applied_mask != 0 {
        // SAFETY: clearing selected CPU sets when fewer than 4 LPs are available.
        let _ = unsafe { SetThreadSelectedCpuSets(t.handle, std::ptr::null(), 0) };
    }
    t.applied_mask = mask;
}

/// Releases a held thread back to its saved priority and OS default scheduling.
/// Returns `true` if the thread was held and is now released.
fn release(t: &mut Held) -> bool {
    let Some(prior) = t.prior.take() else {
        return false;
    };
    t.applied_mask = 0;
    // SAFETY: valid owned thread handle; restoring original priority and clearing CPU sets.
    unsafe {
        if prior != PRIORITY_UNKNOWN {
            let _ = SetThreadPriority(t.handle, prior);
        }
        let _ = SetThreadSelectedCpuSets(t.handle, std::ptr::null(), 0);
    }
    set_eco_qos(t.handle, false);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbered_d3d_background_thread_names_match() {
        let matches = |s: &str| is_background(s.encode_utf16());
        for good in [
            "D3D Background Thread",
            "D3D Background Thread 0",
            "D3D Background Thread 7",
            "D3D Background Thread 15",
        ] {
            assert!(matches(good), "{good}");
        }
        for bad in [
            "",
            "D3D Background",
            "D3D Background Thread ",
            "D3D Background Thread x",
            "D3D Background Threads",
            "xiaohu-d3dbg",
        ] {
            assert!(!matches(bad), "{bad}");
        }
    }

    #[test]
    fn nt_get_next_thread_finds_own_process_d3d_background_thread() {
        let Some(nt_next) = resolve_nt_get_next_thread() else {
            return;
        };
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let (tid_tx, tid_rx) = std::sync::mpsc::channel::<u32>();
        let handle = std::thread::Builder::new()
            .name(format!("{NAME} 4"))
            .spawn(move || {
                // SAFETY: plain Win32 query of current thread ID.
                let tid = unsafe { GetCurrentThreadId() };
                tid_tx.send(tid).unwrap();
                let _ = done_rx.recv();
            })
            .unwrap();
        let tid = tid_rx.recv().unwrap();
        // SAFETY: plain Win32 query of current thread ID.
        let self_tid = unsafe { GetCurrentThreadId() };
        let mut found = HashMap::new();
        find(nt_next, self_tid, &mut found);
        assert!(found.contains_key(&tid), "expected tid {tid} among {} matches", found.len());
        drop(done_tx);
        handle.join().unwrap();
        for t in found.into_values() {
            // SAFETY: closing owned handles acquired by `find`.
            unsafe { CloseHandle(t.handle) };
        }
    }

    #[test]
    fn choose_picks_two_e_cores_or_last_two_lps_or_none_under_four() {
        let e: Vec<u8> = (16..24).collect();
        assert_eq!(choose(0xff_ffff, &e), 0xc0_0000);
        assert_eq!(choose(0x3fff, &[12, 13]), 0x3000);
        // E-cores outside process mask fall back to last 2 allowed LPs.
        assert_eq!(choose(0xffff, &e), 0xc000);
        assert_eq!(choose(0x1_ffff, &[16]), 0x1_8000);
        // Homogeneous 8C/16T, 6C/12T, 4C/8T, 2C/4T.
        assert_eq!(choose(0xffff, &[]), 0xc000);
        assert_eq!(choose(0x0fff, &[]), 0x0c00);
        assert_eq!(choose(0x00ff, &[]), 0x00c0);
        assert_eq!(choose(0x000f, &[]), 0x000c);
        // Under 4 logical processors: no CPU-set cap.
        assert_eq!(choose(0b111, &[]), 0);
        assert_eq!(choose(0, &[]), 0);
    }

    #[test]
    fn compute_tile_e_lps_excludes_soc_lpe_cores() {
        let rec = |id, lp, llc, eff| CpuRecord { id, group: 0, lp, llc, efficiency_class: eff };
        // 3-tier hybrid (P=2, E=1, LP-E=0): only E-cores returned.
        let three_tier = [rec(1, 0, 0, 2), rec(2, 1, 0, 2), rec(3, 2, 0, 1), rec(4, 3, 0, 1), rec(5, 4, 1, 0)];
        assert_eq!(compute_tile_e_lps(&three_tier), vec![2, 3]);
        // 2-tier with disjoint LLC LP-E: only shared-LLC E-cores returned.
        let two_tier_lpe = [rec(1, 0, 0, 1), rec(2, 1, 0, 0), rec(3, 2, 0, 0), rec(4, 3, 1, 0)];
        assert_eq!(compute_tile_e_lps(&two_tier_lpe), vec![1, 2]);
        // Homogeneous CPU: empty.
        let homogeneous = [rec(1, 0, 0, 0), rec(2, 1, 0, 0)];
        assert!(compute_tile_e_lps(&homogeneous).is_empty());
    }

    #[test]
    fn play_gate_never_holds_in_loading_screens_menus_or_startup() {
        assert!(in_play(120, false, false, true, false, false, 3000));
        assert!(!in_play(119, false, false, true, false, false, 3000), "startup");
        assert!(!in_play(500, true, false, true, false, false, 3000), "holding input / warmup");
        assert!(!in_play(500, false, true, true, false, false, 3000), "loading screen byte");
        assert!(!in_play(500, false, false, false, false, false, 3000), "before first world pass");
        assert!(!in_play(500, false, false, true, true, false, 3000), "dark / loading stretch");
        assert!(!in_play(500, false, false, true, false, true, 3000), "pause / menu");
        assert!(!in_play(500, false, false, true, false, false, 2999), "too few draws");
    }

    #[test]
    fn switch_defaults_off_and_honors_both_names() {
        use std::ffi::OsStr;
        let eval = |p: Option<&str>, a: Option<&str>| {
            xiaohu_core::switch::on_either_in(VAR_PRIMARY, p.map(OsStr::new), VAR_ALIAS, a.map(OsStr::new))
        };
        assert!(!eval(None, None));
        assert!(eval(Some("1"), None));
        assert!(eval(None, Some("on")));
        assert!(!eval(Some("0"), Some("1")));
        assert!(!eval(Some("off"), None));
    }
}
