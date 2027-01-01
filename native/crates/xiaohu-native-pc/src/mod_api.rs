//! Minimal VISE-free host Mod API for Xiaohu Native (`xiaohu_get_mod_api` v1..v3
//! and `xiaohu_get_native_title_api` v1).
//!
//! Zero per-frame overhead when no mod has subscribed: every hook point checks a
//! single relaxed [`AtomicBool`] before touching any subscriber list.
//!
//! Standard GTA VI 1.0.2.1 script natives are resolved directly from the mapped
//! title image's `.pdata` + `.text` argument-count guard stubs (reusing
//! [`crate::scripthook::stub_hash`]) — requiring zero VISE binaries or proxies.
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use xiaohu_native_loader::callhook::{self, Regs};
use xiaohu_native_pe::ImageInfo;

use crate::scripthook;

const MAX_SUBSCRIBERS: usize = 16;

/// `XiaohuModApi` v1..v3 ABI constants (must match `xiaohu_mod_api*.h`).
pub const MOD_API_V1: u32 = 1;
pub const MOD_API_V2: u32 = 2;
pub const MOD_API_V3: u32 = 3;
pub const NATIVE_TITLE_API_V1: u32 = 1;

const KIND_PRESENT: u32 = 1;
const KIND_INPUT: u32 = 2;
const KIND_AUDIO: u32 = 3;
const KIND_SUBMITTED: u32 = 4;
const KIND_PRESENT_V2: u32 = 5;
const KIND_RETIRED: u32 = 6;
const KIND_GAME_UPDATE: u32 = 7;
const KIND_PRE_VIEW: u32 = 8;

const PICTURE_CHANGED: u32 = 1 << 0;
const PICTURE_DEPTH: u32 = 1 << 1;
const PICTURE_FILMED: u32 = 1 << 2;
const PICTURE_PASS_HOLDS: u32 = 6;

#[repr(C)]
pub struct XiaohuPresent {
    pub device: *mut c_void,
    pub queue: *mut c_void,
    pub back_buffer: *mut c_void,
    pub command_list: *mut c_void,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub buffer_index: u32,
    pub frame: u64,
    pub timestamp_ns: u64,
}

#[repr(C)]
pub struct XiaohuPresentV2 {
    pub size: u32,
    pub frame: XiaohuPresent,
    pub color_space: u32,
    pub reserved: u32,
    pub depth: *mut c_void,
    pub depth_width: u32,
    pub depth_height: u32,
    pub depth_near: f32,
    pub depth_far: f32,
    pub depth_flags: u32,
    pub vertical_fov: f32,
    pub picture_width: u32,
    pub picture_height: u32,
}

#[repr(C)]
pub struct XiaohuPad {
    pub buttons: u32,
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
}

#[repr(C)]
pub struct XiaohuInput {
    pub kind: u32,
    pub message: u32,
    pub hwnd: usize,
    pub wparam: usize,
    pub lparam: isize,
    pub pad: *const XiaohuPad,
}

#[repr(C)]
pub struct XiaohuAudio {
    pub samples: *const c_void,
    pub frames: u32,
    pub rate: u32,
    pub channels: u16,
    pub block_align: u16,
    pub bits: u16,
    pub format: u16,
    pub timestamp_ns: u64,
}

#[repr(C)]
pub struct XiaohuViewPose {
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub back: [f32; 3],
    pub position: [f32; 3],
    pub vertical_fov_degrees: f32,
}

pub type PresentCallback = unsafe extern "C" fn(*const XiaohuPresent);
pub type PresentV2Callback = unsafe extern "C" fn(*const XiaohuPresentV2);
pub type InputCallback = unsafe extern "C" fn(*const XiaohuInput) -> i32;
pub type AudioCallback = unsafe extern "C" fn(*const XiaohuAudio);
pub type SubmittedCallback = unsafe extern "C" fn(u64, *mut c_void);
pub type RetiredCallback = unsafe extern "C" fn(u64, i32);
pub type GameUpdateCallback = unsafe extern "C" fn(u64, u32, u64);
pub type PreViewCallback = unsafe extern "C" fn(u64, *mut XiaohuViewPose) -> i32;
pub type ScriptTickCallback = unsafe extern "C" fn(*mut c_void);

#[repr(C)]
pub struct XiaohuModApi {
    pub size: u32,
    pub version: u32,
    pub on_present: Option<unsafe extern "C" fn(PresentCallback) -> i32>,
    pub on_input: Option<unsafe extern "C" fn(InputCallback) -> i32>,
    pub on_audio: Option<unsafe extern "C" fn(AudioCallback) -> i32>,
    pub title_address: Option<unsafe extern "C" fn(u32, usize) -> usize>,
    pub read_title: Option<unsafe extern "C" fn(u32, *mut c_void, usize) -> i32>,
    pub write_title: Option<unsafe extern "C" fn(u32, *const c_void, usize) -> i32>,
    pub set_clock: Option<unsafe extern "C" fn(u32, f32) -> i32>,
    pub log: Option<unsafe extern "C" fn(*const u8, usize)>,
    pub on_submitted: Option<unsafe extern "C" fn(SubmittedCallback) -> i32>,
}

#[repr(C)]
pub struct XiaohuModApiV2 {
    pub prefix: XiaohuModApi,
    pub local_epoch: Option<unsafe extern "C" fn() -> u64>,
    pub on_present_v2: Option<unsafe extern "C" fn(PresentV2Callback) -> i32>,
    pub on_retired: Option<unsafe extern "C" fn(RetiredCallback) -> i32>,
    pub unregister_callback: Option<unsafe extern "C" fn(u32, usize) -> i32>,
}

#[repr(C)]
pub struct XiaohuModApiV3 {
    pub prefix: XiaohuModApiV2,
    pub on_game_update: Option<unsafe extern "C" fn(GameUpdateCallback) -> i32>,
    pub on_pre_view: Option<unsafe extern "C" fn(PreViewCallback) -> i32>,
    pub view_capabilities: u32,
    pub present_without_title_ui: Option<unsafe extern "C" fn()>,
}

/// Exact layout of `vise_native_ctx_v1` so Native's VISE-free invoker plugs straight into
/// Replay Editor's shared `NativeInvoker` without any VISE dependency.
#[repr(C)]
pub struct NativeCallCtx {
    pub size: u32,
    pub arg_count: u32,
    pub return_count: u32,
    pub flags: u32,
    pub args: [u64; 32],
    pub returns: [u64; 4],
}

/// Thin Native-specific title bridge: gives Replay Editor direct access to the mapped
/// 1.0.2.1 title image, script-thread ticks, hash-resolved script natives, and save hold.
#[repr(C)]
pub struct XiaohuNativeTitleApiV1 {
    pub size: u32,
    pub version: u32,
    pub game_base: Option<unsafe extern "C" fn() -> u64>,
    pub register_script_tick: Option<unsafe extern "C" fn(ScriptTickCallback, *mut c_void) -> i32>,
    pub invoke_native: Option<unsafe extern "C" fn(u64, *mut NativeCallCtx) -> i32>,
    pub hold_game_saves: Option<unsafe extern "C" fn(i32) -> i32>,
}

const _: () = {
    assert!(size_of::<XiaohuPresent>() == 64);
    assert!(size_of::<XiaohuPresentV2>() == 120);
    assert!(size_of::<NativeCallCtx>() == 16 + 32 * 8 + 4 * 8);
};

// ---- State -----------------------------------------------------------------------------------------------

static ANY_PRESENT: AtomicBool = AtomicBool::new(false);
static ANY_RETIRED: AtomicBool = AtomicBool::new(false);
static ANY_INPUT: AtomicBool = AtomicBool::new(false);
static ANY_SCRIPT: AtomicBool = AtomicBool::new(false);
static GATE_OPEN: AtomicBool = AtomicBool::new(false);
static LOCAL_EPOCH: AtomicU64 = AtomicU64::new(0);
static TITLE_BASE: AtomicUsize = AtomicUsize::new(0);
static TITLE_SIZE: AtomicUsize = AtomicUsize::new(0);
static PDATA_RVA: AtomicU32 = AtomicU32::new(0);
static PDATA_SIZE: AtomicU32 = AtomicU32::new(0);
static UPDATE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// GTA VI 1.0.2.1 `SCRIPT_RUN_CALL` (+0x3DE204F -> `call +0x3DE2540`) hook & TLS offsets
/// (matching `test_drive/mod.rs` and verified in nxiaohu.exe). At +0x3DE204F, `script_call`
/// has already pushed `[thread+0x48]` (`Program*` at `[frame+8]`), set `[thread+0x50]`,
/// incremented `[thread+0x60]` to 1 (outermost), and bound `TLS+0x1478` and `TLS+0xF38`.
const SCRIPT_RUN_CALL_RVA: usize = 0x3de_204f;
const SCRIPT_RUN_RVA: usize = 0x3de_2540;
const FRAME_NUMBER_RVA: usize = 0xa94_37ac;
const GC_ENTER_RVA: usize = 0x67_1590;
const GC_LEAVE_RVA: usize = 0x67_1B00;
const PROGRAM_TABLE_RVA: usize = 0x654_FD08;
/// Persistent scripts that run every frame all through the game (matching `test_drive/mod.rs`).
const PERSISTENT_SCRIPTS: [u32; 6] = [0x08D1_7348, 0xB63F_E7D7, 0xBAB1_B2FB, 0x0E8E_47D1, 0x17CA_1D94, 0xE435_BF6C];
const TLS_VM_READY: usize = 0xf48;
const TLS_SCRIPT_GC: usize = 0x1470;
const TLS_SCRIPT_THREAD: usize = 0x1478;
const THREAD_INSTANCE: usize = 0x8;
const THREAD_FRAME: usize = 0x48;
const THREAD_CALLS: usize = 0x60;
const INSTANCE_STATE: usize = 0x344;
const INSTANCE_HANDLER: usize = 0x378;

static MOD_LAST_FRAME: AtomicU32 = AtomicU32::new(0);
static MOD_SCRIPT_BUSY: AtomicBool = AtomicBool::new(false);
static CHOSEN_SCRIPT: Mutex<Option<(usize, Instant)>> = Mutex::new(None);
static FIRST_SCRIPT_SEEN: OnceLock<Instant> = OnceLock::new();

/// GTA VI 1.0.2.1 script-native hashes used solely by the host's own readiness gate.
const HASH_GET_IS_LOADING_SCREEN_ACTIVE: u64 = 0x6F9A_64F3_8E2B_40A7;
const HASH_PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
const HASH_DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
const HASH_IS_ENTITY_DEAD: u64 = 0x18AF_B445_82A4_E077;
const HASH_GET_ENTITY_COORDS: u64 = 0x6C66_0BB2_5792_A0F9;
const HASH_GET_GROUND_Z_AND_NORMAL: u64 = 0x9CE6_1954_D5D6_3565;

/// Minimum continuous wall-clock time the world must be drawn, streaming settled,
/// and player position stable before the gate opens.
const GATE_SETTLE_NS: u64 = 5_000_000_000;
/// Horizontal player jump (metres) that resets the 5 s settling timer (matches `test_drive/course.rs`).
const GATE_MAX_JUMP_M: f32 = 20.0;

/// Detailed SEH fault capture filled by `src/mod_api_seh.c`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SehFaultInfo {
    pub code: u32,
    pub access_type: u32,
    pub rip: u64,
    pub fault_addr: u64,
}

impl SehFaultInfo {
    fn access_str(&self) -> &'static str {
        match self.access_type {
            0 => "read",
            1 => "write",
            8 => "exec",
            _ => "access",
        }
    }

    fn format_rip(&self, base: usize, size: usize) -> String {
        let rip = self.rip as usize;
        if base != 0 && rip >= base && rip < base.saturating_add(size) {
            format!("nxiaohu.exe+{:#x}", rip - base)
        } else {
            format!("{:#x}", self.rip)
        }
    }
}

/// Natives refused explicitly by `XIAOHU_NATIVE_MODS_REFUSE=<hash,hash>`.
static REFUSED_NATIVES: OnceLock<HashSet<u64>> = OnceLock::new();
/// Natives that faulted once during this session and are permanently refused thereafter.
static FAULTED_NATIVES: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

fn parse_hash_list(text: &str) -> HashSet<u64> {
    let mut out = HashSet::new();
    for raw in text.split([',', ';', ' ', '\t', '\r', '\n']) {
        let s = raw.trim();
        if s.is_empty() {
            continue;
        }
        let hex = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
        if let Ok(h) = u64::from_str_radix(hex, 16) {
            out.insert(h);
        }
    }
    out
}

fn refused_natives() -> &'static HashSet<u64> {
    REFUSED_NATIVES.get_or_init(|| {
        let val = std::env::var("XIAOHU_NATIVE_MODS_REFUSE").unwrap_or_default();
        let set = parse_hash_list(&val);
        if !set.is_empty() {
            let mut list: Vec<String> = set.iter().map(|h| format!("0x{h:016x}")).collect();
            list.sort();
            tracing::info!("mod_api: refusing {} native(s) via XIAOHU_NATIVE_MODS_REFUSE: {}", list.len(), list.join(", "));
        }
        set
    })
}

fn is_faulted_native(hash: u64) -> bool {
    FAULTED_NATIVES.lock().unwrap_or_else(PoisonError::into_inner).contains(&hash)
}

/// Marks `hash` as faulted for the rest of the session. Returns `true` on the FIRST fault only.
fn record_faulted_native(hash: u64) -> bool {
    FAULTED_NATIVES.lock().unwrap_or_else(PoisonError::into_inner).insert(hash)
}

/// Whether `SCRIPT_RUN_CALL` (+0x3DE204F) provides a complete live script VM context:
/// VM initialized, GC allocator (`TLS+0x1470`) live, `TLS+0x1478 == thread`, outermost call
/// (`thread+0x60 == 1`, incremented right before `+0x3DE204F`), non-terminated `GtaThread`
/// with a real `CGameScriptHandler*` (`instance+0x378`).
pub(crate) const fn may_mod_tick(
    thread: usize,
    vm_ready: bool,
    tls_gc: usize,
    tls_thread: usize,
    thread_calls: u32,
    instance: usize,
    state: u8,
    handler: usize,
) -> bool {
    thread != 0
        && vm_ready
        && tls_gc != 0
        && tls_thread == thread
        && thread_calls == 1
        && instance != 0
        && state != 7
        && handler != 0
}

/// Inputs that decide whether title script natives are safe to call.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct GateSignals {
    pub now_ns: u64,
    pub world_drawn: bool,
    pub of_the_world: bool,
    pub loading_screen: bool,
    pub save_or_load_busy: bool,
    pub session_ending: bool,
    pub player_exists: bool,
    pub player_alive: bool,
    pub player_pos: Option<[f32; 3]>,
    pub ground_loaded: bool,
}

/// Pure, single-source-of-truth readiness gate for all mod native calls and session epochs.
/// Opens ONLY after continuous wall-clock settling (`GATE_SETTLE_NS` = 5 s) with no non-world
/// frame breaks, no player teleport jump (>= 20 m), and loaded ground collision. Closes at once.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SessionGate {
    open: bool,
    next_epoch: u64,
    current_epoch: u64,
    stable_since_ns: Option<u64>,
    stable_pos: Option<[f32; 3]>,
}

impl SessionGate {
    pub(crate) const fn new() -> Self {
        Self {
            open: false,
            next_epoch: 0,
            current_epoch: 0,
            stable_since_ns: None,
            stable_pos: None,
        }
    }

    /// Conditions required to STAY open once a world session is already active.
    /// Does NOT require `ground_loaded`: flying, swimming, jumping, or 3D scene replay
    /// (which hides/parks the live player ped) can transiently return false from ground probes
    /// without ending the session.
    pub(crate) const fn stay_open_ready(s: GateSignals) -> bool {
        s.world_drawn
            && s.of_the_world
            && !s.loading_screen
            && !s.save_or_load_busy
            && !s.session_ending
            && s.player_exists
            && s.player_alive
    }

    /// Conditions required to OPEN the gate after a load/menu/startup (includes streamed ground).
    pub(crate) const fn raw_ready(s: GateSignals) -> bool {
        Self::stay_open_ready(s) && s.player_pos.is_some() && s.ground_loaded
    }

    pub(crate) const fn closed_reason(s: GateSignals) -> &'static str {
        if s.session_ending {
            "session ending"
        } else if s.save_or_load_busy {
            "save/load in flight"
        } else if !s.world_drawn {
            "world not drawn yet"
        } else if !s.of_the_world {
            "non-world frame (loading/menu)"
        } else if s.loading_screen {
            "loading screen active"
        } else if !s.player_exists {
            "player ped does not exist"
        } else if !s.player_alive {
            "player ped is dead"
        } else if s.player_pos.is_none() {
            "player position unavailable"
        } else if !s.ground_loaded {
            "streaming ground not settled"
        } else {
            "settling (< 5 s continuous)"
        }
    }

    /// Resets the continuous world streak on any non-world / save / ending frame observed on Present.
    /// Returns `(is_open, epoch, closed_now)`.
    pub(crate) fn note_host_break(&mut self) -> (bool, u64, bool) {
        self.stable_since_ns = None;
        self.stable_pos = None;
        if self.open {
            self.open = false;
            self.current_epoch = 0;
            (false, 0, true)
        } else {
            (false, 0, false)
        }
    }

    /// Updates gate state from `s`. Returns `(is_open, epoch, transitioned)`.
    pub(crate) fn update(&mut self, s: GateSignals) -> (bool, u64, bool) {
        if self.open {
            if !Self::stay_open_ready(s) {
                return self.note_host_break();
            }
            if let Some(pos) = s.player_pos {
                self.stable_pos = Some(pos);
            }
            return (true, self.current_epoch, false);
        }
        if !Self::raw_ready(s) {
            return self.note_host_break();
        }
        let pos = s.player_pos.unwrap();
        let jumped = self.stable_pos.is_some_and(|was| {
            let dx = pos[0] - was[0];
            let dy = pos[1] - was[1];
            (dx * dx + dy * dy).sqrt() >= GATE_MAX_JUMP_M
        });
        if jumped || self.stable_since_ns.is_none() {
            self.stable_since_ns = Some(s.now_ns);
        }
        self.stable_pos = Some(pos);
        let since = self.stable_since_ns.unwrap();
        if s.now_ns.saturating_sub(since) >= GATE_SETTLE_NS {
            self.next_epoch = self.next_epoch.saturating_add(1);
            self.current_epoch = self.next_epoch;
            self.open = true;
            (true, self.current_epoch, true)
        } else {
            (false, 0, false)
        }
    }
}

static GATE: Mutex<SessionGate> = Mutex::new(SessionGate::new());

#[cfg(windows)]
unsafe extern "C" {
    fn xiaohu_native_invoke_seh(
        handler: extern "system" fn(*mut NativeVmContext),
        vm: *mut NativeVmContext,
        out_fault: *mut SehFaultInfo,
    ) -> i32;
}

/// Second safety net: invokes a resolved title native handler inside MSVC SEH (`__try/__except`).
/// Returns `Ok(ret_slots)` or `Err(SehFaultInfo)` with code, access type, RIP, and fault address.
unsafe fn invoke_raw_seh(handler: usize, args: &[u64]) -> Result<[u64; 4], SehFaultInfo> {
    let argc = args.len().min(32);
    let mut vm = NativeVmContext {
        args_at: std::ptr::null_mut(),
        ret_at: std::ptr::null_mut(),
        count: argc as i32,
        reserved: 0,
        _pad: 0,
        args: [0; 32],
        ret: [0; 4],
    };
    vm.args[..argc].copy_from_slice(&args[..argc]);
    vm.args_at = vm.args.as_mut_ptr();
    vm.ret_at = vm.ret.as_mut_ptr();
    // SAFETY: caller provides a verified function entry pointer.
    let f: extern "system" fn(*mut NativeVmContext) = unsafe { std::mem::transmute(handler) };
    #[cfg(windows)]
    {
        let mut fault = SehFaultInfo::default();
        // SAFETY: `xiaohu_native_invoke_seh` runs `f(&mut vm)` inside MSVC `__try/__except`.
        let rc = unsafe { xiaohu_native_invoke_seh(f, &mut vm, &mut fault) };
        if rc == 0 {
            Ok(vm.ret)
        } else {
            Err(fault)
        }
    }
    #[cfg(not(windows))]
    {
        f(&mut vm);
        Ok(vm.ret)
    }
}

fn log_native_fault_once(kind: &str, hash: u64, fault: &SehFaultInfo) {
    if record_faulted_native(hash) {
        let base = TITLE_BASE.load(Ordering::Acquire);
        let size = TITLE_SIZE.load(Ordering::Acquire);
        let loc = fault.format_rip(base, size);
        tracing::error!(
            "mod_api: {kind} native 0x{hash:016x} faulted: code=0x{:08x} ({} 0x{:x}) at {loc}; refusing this native for the rest of the session",
            fault.code,
            fault.access_str(),
            fault.fault_addr,
        );
    }
}

/// Calls one of the host's own read-only readiness probe natives under SEH.
fn probe_native(hash: u64, args: &[u64]) -> Option<[u64; 4]> {
    if is_faulted_native(hash) {
        return None;
    }
    let &handler = native_table().get(&hash)?;
    // SAFETY: `handler` was resolved from `.pdata` + `.text` hash guard.
    match unsafe { invoke_raw_seh(handler, args) } {
        Ok(ret) => Some(ret),
        Err(fault) => {
            log_native_fault_once("gate probe", hash, &fault);
            None
        }
    }
}

/// Whether the last frame was one of the world's. Once the gate is open less is enough: a mod's camera inside a wall sees next to nothing, and with the
/// gate closed the mod could not take it out again (its restoring calls are refused, so the frames stay as empty, until the game is started anew).
/// A load is still noticed at once: its pictures have a handful of draws, and the title's own word for a loading screen is asked at every tick.
fn of_the_world(open: bool) -> bool {
    crate::render::frames::of_the_world() || open && crate::render::frames::still_the_world()
}

fn sample_live_gate_signals() -> GateSignals {
    let mut s = GateSignals {
        now_ns: now_ns(),
        world_drawn: crate::render::frames::world_drawn(),
        of_the_world: of_the_world(GATE_OPEN.load(Ordering::Acquire)),
        loading_screen: true,
        save_or_load_busy: crate::system::saves_busy(),
        session_ending: crate::system::is_ending(),
        player_exists: false,
        player_alive: false,
        player_pos: None,
        ground_loaded: false,
    };
    // Never invoke ANY title native before the world is drawn or while loading/menu/saving/ending.
    if !s.world_drawn || !s.of_the_world || s.save_or_load_busy || s.session_ending {
        return s;
    }
    let Some(loading_ret) = probe_native(HASH_GET_IS_LOADING_SCREEN_ACTIVE, &[]) else {
        return s;
    };
    s.loading_screen = (loading_ret[0] & 0xFF) != 0;
    if s.loading_screen {
        return s;
    }
    let Some(player_ret) = probe_native(HASH_PLAYER_PED_ID, &[]) else {
        return s;
    };
    let player = [player_ret[0], player_ret[1]];
    if player == [0, 0] {
        return s;
    }
    let Some(exists_ret) = probe_native(HASH_DOES_ENTITY_EXIST, &player) else {
        return s;
    };
    s.player_exists = (exists_ret[0] & 0xFF) != 0;
    if !s.player_exists {
        return s;
    }
    let Some(dead_ret) = probe_native(HASH_IS_ENTITY_DEAD, &player) else {
        return s;
    };
    s.player_alive = (dead_ret[0] & 0xFF) == 0;
    if !s.player_alive {
        return s;
    }
    let Some(coords_ret) = probe_native(HASH_GET_ENTITY_COORDS, &[player[0], player[1], 1]) else {
        return s;
    };
    let pos = [
        f32::from_bits(coords_ret[0] as u32),
        f32::from_bits((coords_ret[0] >> 32) as u32),
        f32::from_bits(coords_ret[1] as u32),
    ];
    if !pos.iter().all(|v| v.is_finite() && v.abs() < 16_000.0) {
        return s;
    }
    s.player_pos = Some(pos);
    // Check that ground collision around the player has streamed in (matches test_drive/title.rs GROUND).
    let probe_z = pos[2] + 5.0;
    let vec_lo = u64::from(pos[0].to_bits()) | (u64::from(pos[1].to_bits()) << 32);
    let vec_hi = u64::from(probe_z.to_bits());
    let mut ground_z: f32 = 0.0;
    let mut ground_n: [f32; 4] = [0.0; 4];
    if let Some(g_ret) = probe_native(
        HASH_GET_GROUND_Z_AND_NORMAL,
        &[vec_lo, vec_hi, (&raw mut ground_z) as u64, ground_n.as_mut_ptr() as u64],
    ) {
        s.ground_loaded = (g_ret[0] & 0xFF) != 0 && ground_z.is_finite();
    }
    s
}

fn refresh_live_gate() -> bool {
    let signals = sample_live_gate_signals();
    let (open, epoch, changed) = GATE.lock().unwrap_or_else(PoisonError::into_inner).update(signals);
    GATE_OPEN.store(open, Ordering::Release);
    LOCAL_EPOCH.store(epoch, Ordering::Release);
    if changed {
        if open {
            if let Some(pos) = signals.player_pos {
                tracing::info!(
                    "mod_api: world readiness gate OPEN (epoch={epoch}, settled >= 5 s, pos=({:.1}, {:.1}, {:.1}))",
                    pos[0], pos[1], pos[2]
                );
            } else {
                tracing::info!("mod_api: world readiness gate OPEN (epoch={epoch})");
            }
        } else {
            tracing::info!("mod_api: world readiness gate CLOSED ({})", SessionGate::closed_reason(signals));
        }
    }
    open
}

static PICTURE_CHANGES: AtomicU32 = AtomicU32::new(0);
static PICTURE_DEPTHS: AtomicU32 = AtomicU32::new(0);
static PICTURE_FILMS: AtomicU32 = AtomicU32::new(0);
static HIDE_TITLE_UI: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy)]
struct ScriptSub {
    cb: ScriptTickCallback,
    ctx: usize,
}

struct Subscribers {
    present: Vec<PresentCallback>,
    present_v2: Vec<PresentV2Callback>,
    input: Vec<InputCallback>,
    submitted: Vec<SubmittedCallback>,
    retired: Vec<RetiredCallback>,
    game_update: Vec<GameUpdateCallback>,
    script_ticks: Vec<ScriptSub>,
}

impl Subscribers {
    const fn new() -> Self {
        Self {
            present: Vec::new(),
            present_v2: Vec::new(),
            input: Vec::new(),
            submitted: Vec::new(),
            retired: Vec::new(),
            game_update: Vec::new(),
            script_ticks: Vec::new(),
        }
    }
}

static SUBS: Mutex<Subscribers> = Mutex::new(Subscribers::new());
static NATIVE_TABLE: OnceLock<HashMap<u64, usize>> = OnceLock::new();

fn lock_subs() -> std::sync::MutexGuard<'static, Subscribers> {
    SUBS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now_ns() -> u64 {
    static FREQ: OnceLock<u64> = OnceLock::new();
    let freq = *FREQ.get_or_init(|| {
        let mut f = 0i64;
        // SAFETY: plain QPC frequency query.
        unsafe { QueryPerformanceFrequency(&mut f) };
        f.max(1) as u64
    });
    let mut c = 0i64;
    // SAFETY: plain QPC counter query (matches WASAPI & Replay Editor monotonic QPC origin).
    unsafe { QueryPerformanceCounter(&mut c) };
    let c = c.max(0) as u64;
    let sec = c / freq;
    let rem = c % freq;
    sec.saturating_mul(1_000_000_000).saturating_add((rem.saturating_mul(1_000_000_000)) / freq)
}

/// Fast host-only check called on every Present: resets the 5 s settling streak or closes
/// an open gate IMMEDIATELY on any non-world frame (loading/menu), save/load, or session end.
fn close_gate_if_host_unready() {
    let world_drawn = crate::render::frames::world_drawn();
    let of_the_world = of_the_world(GATE_OPEN.load(Ordering::Acquire));
    let save_busy = crate::system::saves_busy();
    let ending = crate::system::is_ending();
    if world_drawn && of_the_world && !save_busy && !ending {
        return;
    }
    let (open, epoch, closed_now) = GATE.lock().unwrap_or_else(PoisonError::into_inner).note_host_break();
    GATE_OPEN.store(open, Ordering::Release);
    LOCAL_EPOCH.store(epoch, Ordering::Release);
    if closed_now {
        let s = GateSignals {
            world_drawn,
            of_the_world,
            save_or_load_busy: save_busy,
            session_ending: ending,
            ..GateSignals::default()
        };
        tracing::info!("mod_api: world readiness gate CLOSED ({})", SessionGate::closed_reason(s));
    }
}

/// RAII lock against the title's script GC (matches `test_drive/mod.rs` GC_ENTER/GC_LEAVE).
struct GcScopeGuard {
    leave: unsafe extern "system" fn(),
}

impl GcScopeGuard {
    unsafe fn enter(base: usize, size: usize) -> Option<Self> {
        if base == 0 || GC_LEAVE_RVA >= size || GC_ENTER_RVA >= size {
            return None;
        }
        // SAFETY: verified offsets in build b99f876b; re-entrant GC lock.
        unsafe {
            let enter: unsafe extern "system" fn() = std::mem::transmute(base + GC_ENTER_RVA);
            let leave: unsafe extern "system" fn() = std::mem::transmute(base + GC_LEAVE_RVA);
            enter();
            Some(Self { leave })
        }
    }
}

impl Drop for GcScopeGuard {
    fn drop(&mut self) {
        // SAFETY: pairs with `enter()` on the same script thread.
        unsafe { (self.leave)() };
    }
}

/// Reads the script program hash at `SCRIPT_RUN_CALL` (+0x3DE204F), where `[thread + 0x48]`
/// already holds the active pushed frame with `[frame + 8] = Program*` (matching `test_drive/mod.rs::script_of`).
unsafe fn script_program_hash(base: usize, thread: usize) -> Option<u32> {
    let valid_ptr = |p: usize| (p >= 0x1_0000 && p < 0x8000_0000_0000 && p.is_multiple_of(8)).then_some(p);
    // SAFETY: `thread` (rcx at +0x3DE204F) is the title's live script thread with its frame already pushed.
    unsafe {
        let frame = valid_ptr(((valid_ptr(thread)? + THREAD_FRAME) as *const usize).read())?;
        let program = valid_ptr(((frame + 8) as *const usize).read())?;
        ((program as *const usize).read() == base + PROGRAM_TABLE_RVA)
            .then(|| ((program + 0x10) as *const u32).read())
    }
}

/// Prefers one persistent script handler (from `PERSISTENT_SCRIPTS`) and sticks to it across
/// frames so `PAUSE_CLOCK` and other handler-scoped natives stay owned by a long-lived script.
fn accept_script_handler(handler: usize, is_persistent: bool) -> bool {
    if handler == 0 {
        return false;
    }
    let now = Instant::now();
    let first = *FIRST_SCRIPT_SEEN.get_or_init(|| now);
    let mut chosen = CHOSEN_SCRIPT.lock().unwrap_or_else(PoisonError::into_inner);
    match &mut *chosen {
        Some((own, seen)) if *own == handler => {
            *seen = now;
            true
        }
        Some((_, seen)) if now.duration_since(*seen) < Duration::from_secs(3) => false,
        other => {
            if is_persistent || now.duration_since(first) >= Duration::from_secs(3) {
                *other = Some((handler, now));
                true
            } else {
                false
            }
        }
    }
}

/// Invoked from `SCRIPT_RUN_CALL` (+0x3DE204F) either directly or via `test_drive::run_script`.
/// At +0x3DE204F, `script_call` has already pushed `[thread+0x48]` (`Program*`), set `[thread+0x50]`,
/// incremented `[thread+0x60]` to 1, and bound `TLS+0x1478` and `TLS+0xF38` — so both regular
/// natives (`PAUSE_CLOCK`, `GET_MOD_ITEMS_ON_VEHICLE`) and `GtaThread::GetProgram()` (used by
/// GTA VI's async entity spawner `VI_CREATE_*_ASYNC`) see a 100% live script frame.
pub(crate) fn on_script_run_call(thread: usize) {
    if !ANY_SCRIPT.load(Ordering::Relaxed) && !ANY_PRESENT.load(Ordering::Relaxed) {
        return;
    }
    let base = TITLE_BASE.load(Ordering::Acquire);
    let size = TITLE_SIZE.load(Ordering::Acquire);
    if base == 0 || FRAME_NUMBER_RVA + 4 > size {
        return;
    }
    // SAFETY: `FRAME_NUMBER_RVA` lies inside the mapped title image.
    let frame = unsafe { ((base + FRAME_NUMBER_RVA) as *const u32).read_volatile() };
    if frame == MOD_LAST_FRAME.load(Ordering::Relaxed) {
        return;
    }
    if MOD_SCRIPT_BUSY.swap(true, Ordering::Acquire) {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let block = crate::engine::thread_block();
        if block == 0 {
            return;
        }
        // SAFETY: reads of this thread's title TLS block and `rcx` (`thread`) at +0x3DE204F.
        unsafe {
            let vm_ready = ((block + TLS_VM_READY) as *const u8).read() != 0;
            let tls_gc = ((block + TLS_SCRIPT_GC) as *const usize).read();
            let tls_thread = ((block + TLS_SCRIPT_THREAD) as *const usize).read();
            let calls = if thread != 0 { ((thread + THREAD_CALLS) as *const u32).read() } else { 0 };
            let instance = if thread != 0 { ((thread + THREAD_INSTANCE) as *const usize).read() } else { 0 };
            let (state, handler) = if instance != 0 {
                (
                    ((instance + INSTANCE_STATE) as *const u8).read(),
                    ((instance + INSTANCE_HANDLER) as *const usize).read(),
                )
            } else {
                (7, 0)
            };
            if !may_mod_tick(thread, vm_ready, tls_gc, tls_thread, calls, instance, state, handler) {
                return;
            }
            let is_persistent = script_program_hash(base, thread).is_some_and(|h| PERSISTENT_SCRIPTS.contains(&h));
            if !accept_script_handler(handler, is_persistent) {
                return;
            }
            let _gc = GcScopeGuard::enter(base, size);
            MOD_LAST_FRAME.store(frame, Ordering::Relaxed);
            run_mod_script_tick();
        }
    }));
    MOD_SCRIPT_BUSY.store(false, Ordering::Release);
}

unsafe extern "C" fn mod_script_run_hook(regs: *mut Regs) {
    // SAFETY: `regs` is the register frame saved by `callhook::redirect_call` at +0x3DE204F (`rcx = thread`).
    on_script_run_call(unsafe { (*regs).rcx as usize });
}

/// Called once from `mods::begin`, before the first mod is loaded and only where plain mods are on: behind `scene::install`, `test_drive::install` and `scripthook::install`.
pub(crate) fn install(base: usize, info: &ImageInfo) {
    TITLE_BASE.store(base, Ordering::Release);
    TITLE_SIZE.store(info.size_of_image as usize, Ordering::Release);
    if let Some(pdata) = info.sections.iter().find(|s| s.name == ".pdata") {
        PDATA_RVA.store(pdata.rva, Ordering::Release);
        PDATA_SIZE.store(pdata.virtual_size, Ordering::Release);
    }
    let _ = refused_natives();
    GATE_OPEN.store(false, Ordering::Release);
    LOCAL_EPOCH.store(0, Ordering::Release);

    // Run mod script ticks at `SCRIPT_RUN_CALL` (+0x3DE204F -> `call +0x3DE2540`) so `[thread+0x48]`
    // (`Program*`), `TLS+0x1470` (GC heap), and `TLS+0x1478` (GtaThread) are all 100% live.
    if crate::test_drive::is_hooked() {
        tracing::info!("mod_api: sharing SCRIPT_RUN_CALL (+{SCRIPT_RUN_CALL_RVA:#x}) hook with test_drive");
        return;
    }
    let size = info.size_of_image as usize;
    if base != 0 && SCRIPT_RUN_CALL_RVA + 5 <= size && SCRIPT_RUN_RVA < size {
        // SAFETY: `[base, base + size)` is the mapped title image; no title threads run yet.
        match unsafe { callhook::redirect_call(base + SCRIPT_RUN_CALL_RVA, base + SCRIPT_RUN_RVA, mod_script_run_hook) } {
            Ok(()) => tracing::info!("mod_api: SCRIPT_RUN_CALL (+{SCRIPT_RUN_CALL_RVA:#x}) hooked for mod ticks (pushed script frame + live VM TLS)"),
            Err(e) => tracing::warn!("mod_api: failed to hook SCRIPT_RUN_CALL (+{SCRIPT_RUN_CALL_RVA:#x}): {e}"),
        }
    }
}

// ---- Native hash table resolution (ZERO VISE) ------------------------------------------------------------

/// Scans `.pdata` function starts against [`scripthook::stub_hash`] to map every 64-bit
/// GTA VI script native hash to its handler virtual address.
unsafe fn scan_native_table(base: usize, size: usize, pdata_rva: u32, pdata_size: u32) -> HashMap<u64, usize> {
    let mut table = HashMap::with_capacity(6144);
    if base == 0 || size == 0 || pdata_rva == 0 || pdata_size < 12 {
        return table;
    }
    let count = (pdata_size as usize) / 12;
    let pdata_end = (pdata_rva as usize).saturating_add(count * 12);
    if pdata_end > size {
        return table;
    }
    // SAFETY: `.pdata` lies inside `[base, base + size)` of the mapped image.
    let words = unsafe { std::slice::from_raw_parts((base + pdata_rva as usize) as *const u32, count * 3) };
    for entry in words.chunks_exact(3) {
        let begin = entry[0] as usize;
        let end = entry[1] as usize;
        if begin == 0 || end <= begin || end > size {
            continue;
        }
        // SAFETY: `[base, base + size)` is the mapped image.
        if let Some(hash) = unsafe { scripthook::stub_hash(base, size, base + begin) } {
            table.entry(hash).or_insert(base + begin);
        }
    }
    table
}

fn native_table() -> &'static HashMap<u64, usize> {
    NATIVE_TABLE.get_or_init(|| {
        let base = TITLE_BASE.load(Ordering::Acquire);
        let size = TITLE_SIZE.load(Ordering::Acquire);
        let pdata_rva = PDATA_RVA.load(Ordering::Acquire);
        let pdata_size = PDATA_SIZE.load(Ordering::Acquire);
        // SAFETY: `install` recorded the mapped title image's bounds and `.pdata` section.
        let map = unsafe { scan_native_table(base, size, pdata_rva, pdata_size) };
        tracing::info!("mod_api: resolved {} GTA VI script natives in-process (no VISE)", map.len());
        map
    })
}

/// Exact GTA VI script native call context (`+0x10` = arg count, `+0x20` = args, `+0x120` = ret).
#[repr(C, align(16))]
struct NativeVmContext {
    args_at: *mut u64,
    ret_at: *mut u64,
    count: i32,
    reserved: u32,
    _pad: u64,
    args: [u64; 32],
    ret: [u64; 4],
}

const _: () = {
    assert!(std::mem::offset_of!(NativeVmContext, count) == 0x10);
    assert!(std::mem::offset_of!(NativeVmContext, args) == 0x20);
    assert!(std::mem::offset_of!(NativeVmContext, ret) == 0x120);
};

// ---- Host hook dispatchers -------------------------------------------------------------------------------

/// Scene depth attachment supplied to `XiaohuPresentV2` when a mod requests `XIAOHU_PICTURE_DEPTH`.
#[derive(Clone, Copy)]
pub(crate) struct PresentDepth {
    pub(crate) resource: *mut c_void,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) near: f32,
    pub(crate) far: f32,
    pub(crate) flags: u32,
    pub(crate) vertical_fov: f32,
}

/// Invoked from `render/screen.rs` right after `barrier(buffer -> PRESENT)` and before closing the list.
#[allow(clippy::too_many_arguments)]
pub(crate) fn on_present(
    device: *mut c_void,
    queue: *mut c_void,
    back_buffer: *mut c_void,
    command_list: *mut c_void,
    width: u32,
    height: u32,
    format: u32,
    buffer_index: u32,
    frame: u64,
    color_space: u32,
    picture_width: u32,
    picture_height: u32,
    depth: Option<PresentDepth>,
) {
    if !ANY_PRESENT.load(Ordering::Relaxed) {
        return;
    }
    close_gate_if_host_unready();
    let (v1, v2) = {
        let s = lock_subs();
        (s.present.clone(), s.present_v2.clone())
    };
    let ts = now_ns();
    if !v1.is_empty() {
        let p = XiaohuPresent {
            device,
            queue,
            back_buffer,
            command_list,
            width,
            height,
            format,
            buffer_index,
            frame,
            timestamp_ns: ts,
        };
        for cb in v1 {
            // SAFETY: mod-registered callback; panic-isolated by contract.
            let _ = std::panic::catch_unwind(|| unsafe { cb(&p) });
        }
    }
    if !v2.is_empty() {
        let p2 = XiaohuPresentV2 {
            size: size_of::<XiaohuPresentV2>() as u32,
            frame: XiaohuPresent {
                device,
                queue,
                back_buffer,
                command_list,
                width,
                height,
                format,
                buffer_index,
                frame,
                timestamp_ns: ts,
            },
            color_space,
            reserved: 0,
            depth: depth.map_or(std::ptr::null_mut(), |d| d.resource),
            depth_width: depth.map_or(0, |d| d.width),
            depth_height: depth.map_or(0, |d| d.height),
            depth_near: depth.map_or(0.0, |d| d.near),
            depth_far: depth.map_or(0.0, |d| d.far),
            depth_flags: depth.map_or(0, |d| d.flags),
            vertical_fov: depth.map_or(0.0, |d| d.vertical_fov),
            picture_width,
            picture_height,
        };
        for cb in v2 {
            // SAFETY: mod-registered callback; panic-isolated by contract.
            let _ = std::panic::catch_unwind(|| unsafe { cb(&p2) });
        }
    }
    picture_pass_presented();
}

/// Invoked from `render/screen.rs` right after submitting the present command list.
pub(crate) fn on_submitted(frame: u64, queue: *mut c_void) {
    if !ANY_PRESENT.load(Ordering::Relaxed) {
        return;
    }
    close_gate_if_host_unready();
    let cbs = lock_subs().submitted.clone();
    for cb in cbs {
        // SAFETY: mod-registered callback with borrowed queue pointer.
        let _ = std::panic::catch_unwind(|| unsafe { cb(frame, queue) });
    }
}

/// Invoked from `render/screen.rs` right after submitting (or failing to submit) the present
/// command list so `XiaohuModApiV2::on_retired` consumers (still capture, video export,
/// rolling picture ring) receive the exact frame number they recorded into.
pub(crate) fn on_retired(frame: u64, success: bool) {
    if !ANY_RETIRED.load(Ordering::Relaxed) {
        return;
    }
    let cbs = lock_subs().retired.clone();
    let ok = i32::from(success);
    for cb in cbs {
        // SAFETY: mod-registered callback; panic-isolated by contract.
        let _ = std::panic::catch_unwind(|| unsafe { cb(frame, ok) });
    }
}

/// Invoked from `system/window.rs` before the game's own input consumes a Win32 message.
/// Returns `Some(0)` if a mod consumed the message.
pub(crate) fn on_window_message(hwnd: *mut c_void, message: u32, wparam: usize, lparam: isize) -> Option<isize> {
    if !ANY_INPUT.load(Ordering::Relaxed) {
        return None;
    }
    let cbs = lock_subs().input.clone();
    if cbs.is_empty() {
        return None;
    }
    let ev = XiaohuInput { kind: 1, message, hwnd: hwnd as usize, wparam, lparam, pad: std::ptr::null() };
    for cb in cbs {
        // SAFETY: mod-registered input callback.
        let ans = std::panic::catch_unwind(|| unsafe { cb(&ev) }).unwrap_or(0);
        if ans != 0 {
            return Some(0);
        }
    }
    None
}

/// Whether a mod asked Native to hold back frame generation for its picture pass.
pub(crate) fn picture_changed() -> bool {
    PICTURE_CHANGES.load(Ordering::Relaxed) != 0
}

/// Whether a mod asked Native to film the clean picture without host overlays/counters.
pub(crate) fn picture_filmed() -> bool {
    PICTURE_FILMS.load(Ordering::Relaxed) != 0
}

/// Whether any mod is subscribed to `on_present` / `on_present_v2` / `on_submitted` / `on_retired`.
pub(crate) fn has_present_subscribers() -> bool {
    ANY_PRESENT.load(Ordering::Relaxed) || ANY_RETIRED.load(Ordering::Relaxed)
}

/// Whether a mod requested scene depth for depth-of-field (`XIAOHU_PICTURE_DEPTH`).
pub(crate) fn wants_depth() -> bool {
    PICTURE_DEPTHS.load(Ordering::Relaxed) != 0
}

/// Whether a mod requested clean presentation without the title's UI plane (`present_without_title_ui`).
pub(crate) fn hides_title_ui() -> bool {
    HIDE_TITLE_UI.load(Ordering::Relaxed) != 0
}

fn picture_pass_presented() {
    for left in [&PICTURE_CHANGES, &PICTURE_DEPTHS, &PICTURE_FILMS, &HIDE_TITLE_UI] {
        if left.load(Ordering::Relaxed) != 0 {
            let _ = left.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
        }
    }
}

fn dispatch_script_tick_callbacks() {
    if !ANY_SCRIPT.load(Ordering::Relaxed) {
        return;
    }
    let (updates, ticks) = {
        let s = lock_subs();
        (s.game_update.clone(), s.script_ticks.clone())
    };
    let id = UPDATE_COUNTER.fetch_add(1, Ordering::Relaxed) + 1;
    let ts = now_ns();
    for cb in &updates {
        let _ = std::panic::catch_unwind(|| unsafe { cb(id, 1, ts) });
    }
    for sub in &ticks {
        let _ = std::panic::catch_unwind(|| unsafe { (sub.cb)(sub.ctx as *mut c_void) });
    }
    for cb in &updates {
        let _ = std::panic::catch_unwind(|| unsafe { cb(id, 2, now_ns()) });
    }
}

fn run_mod_script_tick() {
    if !refresh_live_gate() {
        return;
    }
    dispatch_script_tick_callbacks();
}

// ---- C ABI Export Implementations ------------------------------------------------------------------------

unsafe extern "C" fn reg_present(cb: PresentCallback) -> i32 {
    let mut s = lock_subs();
    if s.present.len() >= MAX_SUBSCRIBERS {
        return 0;
    }
    s.present.push(cb);
    ANY_PRESENT.store(true, Ordering::Release);
    1
}

unsafe extern "C" fn reg_present_v2(cb: PresentV2Callback) -> i32 {
    let mut s = lock_subs();
    if s.present_v2.len() >= MAX_SUBSCRIBERS {
        return 0;
    }
    s.present_v2.push(cb);
    ANY_PRESENT.store(true, Ordering::Release);
    1
}

unsafe extern "C" fn reg_input(cb: InputCallback) -> i32 {
    let mut s = lock_subs();
    if s.input.len() >= MAX_SUBSCRIBERS {
        return 0;
    }
    s.input.push(cb);
    ANY_INPUT.store(true, Ordering::Release);
    1
}

unsafe extern "C" fn reg_submitted(cb: SubmittedCallback) -> i32 {
    let mut s = lock_subs();
    if s.submitted.len() >= MAX_SUBSCRIBERS {
        return 0;
    }
    s.submitted.push(cb);
    ANY_PRESENT.store(true, Ordering::Release);
    1
}

unsafe extern "C" fn reg_retired(cb: RetiredCallback) -> i32 {
    let mut s = lock_subs();
    if s.retired.len() >= MAX_SUBSCRIBERS {
        return 0;
    }
    s.retired.push(cb);
    ANY_RETIRED.store(true, Ordering::Release);
    1
}

unsafe extern "C" fn reg_game_update(cb: GameUpdateCallback) -> i32 {
    let mut s = lock_subs();
    if s.game_update.len() >= MAX_SUBSCRIBERS {
        return 0;
    }
    s.game_update.push(cb);
    ANY_SCRIPT.store(true, Ordering::Release);
    1
}

unsafe extern "C" fn title_address(rva: u32, bytes: usize) -> usize {
    let base = TITLE_BASE.load(Ordering::Acquire);
    let size = TITLE_SIZE.load(Ordering::Acquire);
    if base == 0 || (rva as usize).checked_add(bytes).is_none_or(|end| end > size) {
        return 0;
    }
    base + rva as usize
}

unsafe extern "C" fn read_title(rva: u32, dst: *mut c_void, bytes: usize) -> i32 {
    if dst.is_null() {
        return 0;
    }
    let addr = unsafe { title_address(rva, bytes) };
    if addr == 0 {
        return 0;
    }
    // SAFETY: bounds checked against `[base, base + size)`.
    unsafe { std::ptr::copy_nonoverlapping(addr as *const u8, dst as *mut u8, bytes) };
    1
}

unsafe extern "C" fn write_title(rva: u32, src: *const c_void, bytes: usize) -> i32 {
    if src.is_null() {
        return 0;
    }
    let addr = unsafe { title_address(rva, bytes) };
    if addr == 0 {
        return 0;
    }
    // SAFETY: bounds checked against `[base, base + size)`.
    unsafe { std::ptr::copy_nonoverlapping(src as *const u8, addr as *mut u8, bytes) };
    1
}

unsafe extern "C" fn host_log(utf8: *const u8, len: usize) {
    if utf8.is_null() || len == 0 {
        return;
    }
    let capped = len.min(4096);
    // SAFETY: borrowed UTF-8 bytes from the mod.
    let slice = unsafe { std::slice::from_raw_parts(utf8, capped) };
    let msg = String::from_utf8_lossy(slice);
    tracing::info!("[Mod] {msg}");
}

unsafe extern "C" fn local_epoch() -> u64 {
    LOCAL_EPOCH.load(Ordering::Acquire)
}

unsafe extern "C" fn unregister_cb(kind: u32, fn_addr: usize) -> i32 {
    let mut s = lock_subs();
    let before = match kind {
        KIND_PRESENT => { let n = s.present.len(); s.present.retain(|&f| f as usize != fn_addr); n - s.present.len() }
        KIND_PRESENT_V2 => { let n = s.present_v2.len(); s.present_v2.retain(|&f| f as usize != fn_addr); n - s.present_v2.len() }
        KIND_INPUT => { let n = s.input.len(); s.input.retain(|&f| f as usize != fn_addr); n - s.input.len() }
        KIND_AUDIO => 0,
        KIND_SUBMITTED => { let n = s.submitted.len(); s.submitted.retain(|&f| f as usize != fn_addr); n - s.submitted.len() }
        KIND_RETIRED => { let n = s.retired.len(); s.retired.retain(|&f| f as usize != fn_addr); n - s.retired.len() }
        KIND_GAME_UPDATE => { let n = s.game_update.len(); s.game_update.retain(|&f| f as usize != fn_addr); n - s.game_update.len() }
        KIND_PRE_VIEW => 0,
        _ => 0,
    };
    ANY_PRESENT.store(!s.present.is_empty() || !s.present_v2.is_empty() || !s.submitted.is_empty(), Ordering::Release);
    ANY_RETIRED.store(!s.retired.is_empty(), Ordering::Release);
    ANY_INPUT.store(!s.input.is_empty(), Ordering::Release);
    ANY_SCRIPT.store(!s.game_update.is_empty() || !s.script_ticks.is_empty(), Ordering::Release);
    i32::from(before > 0)
}

unsafe extern "C" fn present_without_title_ui() {
    HIDE_TITLE_UI.store(PICTURE_PASS_HOLDS, Ordering::Relaxed);
}

unsafe extern "C" fn native_game_base() -> u64 {
    let b = scripthook::base();
    if b != 0 { b as u64 } else { TITLE_BASE.load(Ordering::Acquire) as u64 }
}

unsafe extern "C" fn native_register_script_tick(cb: ScriptTickCallback, ctx: *mut c_void) -> i32 {
    let mut s = lock_subs();
    if s.script_ticks.len() >= MAX_SUBSCRIBERS {
        return 0;
    }
    s.script_ticks.push(ScriptSub { cb, ctx: ctx as usize });
    ANY_SCRIPT.store(true, Ordering::Release);
    1
}

unsafe extern "C" fn native_invoke(hash: u64, nctx: *mut NativeCallCtx) -> i32 {
    if nctx.is_null() {
        return -1;
    }
    // Single host readiness gate: refuse ALL mod native calls whenever the world/player gate is closed.
    if !GATE_OPEN.load(Ordering::Acquire) {
        return -3;
    }
    // Explicit A/B test switch: XIAOHU_NATIVE_MODS_REFUSE=<hash,hash> answers -2.
    if refused_natives().contains(&hash) {
        return -2;
    }
    // Never re-invoke a native that already faulted in this session (prevents lock leaks & log floods).
    if is_faulted_native(hash) {
        return -4;
    }
    let Some(&handler) = native_table().get(&hash) else {
        return -2;
    };
    // SAFETY: caller passed a valid mutable NativeCallCtx on the title's script thread.
    let nctx = unsafe { &mut *nctx };
    let argc = (nctx.arg_count as usize).min(32);
    // SAFETY: `handler` was verified against its hash guard in `.text`; SEH catches any unexpected fault.
    match unsafe { invoke_raw_seh(handler, &nctx.args[..argc]) } {
        Ok(ret) => {
            nctx.return_count = 4;
            nctx.returns = ret;
            0
        }
        Err(fault) => {
            log_native_fault_once("mod", hash, &fault);
            nctx.return_count = 0;
            nctx.returns = [0; 4];
            -4
        }
    }
}

unsafe extern "C" fn native_hold_game_saves(hold: i32) -> i32 {
    crate::system::hold_saves(hold != 0);
    1
}

static API_V3: XiaohuModApiV3 = XiaohuModApiV3 {
    prefix: XiaohuModApiV2 {
        prefix: XiaohuModApi {
            size: size_of::<XiaohuModApi>() as u32,
            version: MOD_API_V1,
            on_present: Some(reg_present),
            on_input: Some(reg_input),
            on_audio: None,
            title_address: Some(title_address),
            read_title: Some(read_title),
            write_title: Some(write_title),
            set_clock: None,
            log: Some(host_log),
            on_submitted: Some(reg_submitted),
        },
        local_epoch: Some(local_epoch),
        on_present_v2: Some(reg_present_v2),
        on_retired: Some(reg_retired),
        unregister_callback: Some(unregister_cb),
    },
    on_game_update: Some(reg_game_update),
    on_pre_view: None,
    view_capabilities: 0,
    present_without_title_ui: Some(present_without_title_ui),
};

static API_V2: XiaohuModApiV2 = XiaohuModApiV2 {
    prefix: XiaohuModApi {
        size: size_of::<XiaohuModApiV2>() as u32,
        version: MOD_API_V2,
        on_present: Some(reg_present),
        on_input: Some(reg_input),
        on_audio: None,
        title_address: Some(title_address),
        read_title: Some(read_title),
        write_title: Some(write_title),
        set_clock: None,
        log: Some(host_log),
        on_submitted: Some(reg_submitted),
    },
    local_epoch: Some(local_epoch),
    on_present_v2: Some(reg_present_v2),
    on_retired: Some(reg_retired),
    unregister_callback: Some(unregister_cb),
};

static API_V3_EXPORT: XiaohuModApiV3 = XiaohuModApiV3 {
    prefix: XiaohuModApiV2 {
        prefix: XiaohuModApi {
            size: size_of::<XiaohuModApiV3>() as u32,
            version: MOD_API_V3,
            on_present: Some(reg_present),
            on_input: Some(reg_input),
            on_audio: None,
            title_address: Some(title_address),
            read_title: Some(read_title),
            write_title: Some(write_title),
            set_clock: None,
            log: Some(host_log),
            on_submitted: Some(reg_submitted),
        },
        local_epoch: Some(local_epoch),
        on_present_v2: Some(reg_present_v2),
        on_retired: Some(reg_retired),
        unregister_callback: Some(unregister_cb),
    },
    on_game_update: Some(reg_game_update),
    on_pre_view: None,
    view_capabilities: 0,
    present_without_title_ui: Some(present_without_title_ui),
};

static NATIVE_TITLE_V1: XiaohuNativeTitleApiV1 = XiaohuNativeTitleApiV1 {
    size: size_of::<XiaohuNativeTitleApiV1>() as u32,
    version: NATIVE_TITLE_API_V1,
    game_base: Some(native_game_base),
    register_script_tick: Some(native_register_script_tick),
    invoke_native: Some(native_invoke),
    hold_game_saves: Some(native_hold_game_saves),
};

/// Export target for `xiaohu_get_mod_api(version)`.
pub fn get(version: u32) -> *const c_void {
    match version {
        MOD_API_V1 => (&raw const API_V3.prefix.prefix).cast(),
        MOD_API_V2 => (&raw const API_V2).cast(),
        MOD_API_V3 => (&raw const API_V3_EXPORT).cast(),
        _ => std::ptr::null(),
    }
}

/// Export target for `xiaohu_get_native_title_api(version)`.
pub fn get_native_title(version: u32) -> *const c_void {
    match version {
        NATIVE_TITLE_API_V1 => (&raw const NATIVE_TITLE_V1).cast(),
        _ => std::ptr::null(),
    }
}

/// Export target for `xiaohu_local_recording_epoch_v1()`.
pub fn local_recording_epoch() -> u64 {
    LOCAL_EPOCH.load(Ordering::Acquire)
}

/// Export target for `xiaohu_on_present_v2(cb)`.
pub fn on_present_v2_export(cb: PresentV2Callback) -> i32 {
    unsafe { reg_present_v2(cb) }
}

/// Export target for `xiaohu_picture_pass_v1(flags)`.
pub fn picture_pass(flags: u32) -> u32 {
    if flags & PICTURE_CHANGED != 0 {
        PICTURE_CHANGES.store(PICTURE_PASS_HOLDS, Ordering::Relaxed);
    }
    if flags & PICTURE_DEPTH != 0 {
        PICTURE_DEPTHS.store(PICTURE_PASS_HOLDS, Ordering::Relaxed);
    }
    if flags & PICTURE_FILMED != 0 {
        PICTURE_FILMS.store(PICTURE_PASS_HOLDS, Ordering::Relaxed);
    }
    flags & (PICTURE_CHANGED | PICTURE_DEPTH | PICTURE_FILMED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_versions_and_struct_layouts_match_c_headers() {
        assert!(!get(MOD_API_V1).is_null());
        assert!(!get(MOD_API_V2).is_null());
        assert!(!get(MOD_API_V3).is_null());
        assert!(get(4).is_null());
        assert!(!get_native_title(NATIVE_TITLE_API_V1).is_null());
        assert!(get_native_title(2).is_null());

        let v1 = unsafe { &*get(MOD_API_V1).cast::<XiaohuModApi>() };
        assert_eq!(v1.version, MOD_API_V1);
        assert_eq!(v1.size as usize, size_of::<XiaohuModApi>());

        let v3 = unsafe { &*get(MOD_API_V3).cast::<XiaohuModApiV3>() };
        assert_eq!(v3.prefix.prefix.version, MOD_API_V3);
        assert_eq!(v3.prefix.prefix.size as usize, size_of::<XiaohuModApiV3>());
    }

    #[test]
    fn native_table_scanner_resolves_hash_from_synthetic_pdata_and_text() {
        // Synthetic mapped image: .text stub at RVA 0x1000, .pdata at RVA 0x2000.
        let mut image = vec![0u8; 0x3000];
        let hash: u64 = 0x6471_F11F_F69D_8A77;
        // cmp dword [rcx+0x10], 0; js +2; ret; ret; mov rcx, hash
        let mut stub = vec![0x83, 0x79, 0x10, 0x00, 0x78, 0x02, 0xC3, 0xC3, 0x48, 0xB9];
        stub.extend_from_slice(&hash.to_le_bytes());
        image[0x1000..0x1000 + stub.len()].copy_from_slice(&stub);
        // .pdata entry: begin=0x1000, end=0x1040, unwind=0
        image[0x2000..0x2004].copy_from_slice(&0x1000u32.to_le_bytes());
        image[0x2004..0x2008].copy_from_slice(&0x1040u32.to_le_bytes());

        let base = image.as_ptr() as usize;
        let table = unsafe { scan_native_table(base, image.len(), 0x2000, 12) };
        assert_eq!(table.get(&hash).copied(), Some(base + 0x1000));
    }

    #[test]
    fn picture_pass_decays_over_presents() {
        assert_eq!(picture_pass(PICTURE_CHANGED | PICTURE_FILMED | (1 << 9)), PICTURE_CHANGED | PICTURE_FILMED);
        assert!(picture_changed());
        assert!(picture_filmed());
        for _ in 0..PICTURE_PASS_HOLDS {
            picture_pass_presented();
        }
        assert!(!picture_changed());
        assert!(!picture_filmed());
    }

    #[test]
    fn on_submitted_and_on_retired_dispatch_matching_frame_and_unregister() {
        static SUB_EVENTS: LazyLock<Mutex<Vec<(u64, usize)>>> = LazyLock::new(|| Mutex::new(Vec::new()));
        static RET_EVENTS: LazyLock<Mutex<Vec<(u64, i32)>>> = LazyLock::new(|| Mutex::new(Vec::new()));
        unsafe extern "C" fn on_sub(frame: u64, queue: *mut c_void) {
            SUB_EVENTS.lock().unwrap().push((frame, queue as usize));
        }
        unsafe extern "C" fn on_ret(frame: u64, ok: i32) {
            RET_EVENTS.lock().unwrap().push((frame, ok));
        }

        let v2 = unsafe { &*get(MOD_API_V2).cast::<XiaohuModApiV2>() };
        assert_eq!(unsafe { (v2.prefix.on_submitted.unwrap())(on_sub) }, 1);
        assert_eq!(unsafe { (v2.on_retired.unwrap())(on_ret) }, 1);
        assert!(has_present_subscribers());

        let fake_queue = 0x1234_5678usize as *mut c_void;
        on_submitted(777, fake_queue);
        on_retired(777, true);
        on_retired(778, false);

        assert_eq!(*SUB_EVENTS.lock().unwrap(), vec![(777, 0x1234_5678usize)]);
        assert_eq!(*RET_EVENTS.lock().unwrap(), vec![(777, 1), (778, 0)]);

        assert_eq!(unsafe { (v2.unregister_callback.unwrap())(KIND_SUBMITTED, on_sub as *const () as usize) }, 1);
        assert_eq!(unsafe { (v2.unregister_callback.unwrap())(KIND_RETIRED, on_ret as *const () as usize) }, 1);
        on_submitted(779, fake_queue);
        on_retired(779, true);
        assert_eq!(SUB_EVENTS.lock().unwrap().len(), 1);
        assert_eq!(RET_EVENTS.lock().unwrap().len(), 2);
    }

    #[test]
    fn session_gate_requires_5s_continuous_settling_no_jump_and_closes_at_once() {
        let mut gate = SessionGate::new();
        let sec = |s: u64| s * 1_000_000_000;
        let ready = |t_s: u64, x: f32| GateSignals {
            now_ns: sec(t_s),
            world_drawn: true,
            of_the_world: true,
            loading_screen: false,
            save_or_load_busy: false,
            session_ending: false,
            player_exists: true,
            player_alive: true,
            player_pos: Some([x, 0.0, 2.0]),
            ground_loaded: true,
        };
        // Every individual prerequisite blocks opening the gate even after 10 s.
        let r10 = ready(10, 0.0);
        let blocked_cases = [
            GateSignals { world_drawn: false, ..r10 },
            GateSignals { of_the_world: false, ..r10 },
            GateSignals { loading_screen: true, ..r10 },
            GateSignals { save_or_load_busy: true, ..r10 },
            GateSignals { session_ending: true, ..r10 },
            GateSignals { player_exists: false, ..r10 },
            GateSignals { player_alive: false, ..r10 },
            GateSignals { player_pos: None, ..r10 },
            GateSignals { ground_loaded: false, ..r10 },
        ];
        for s in blocked_cases {
            assert_eq!(gate.update(s), (false, 0, false), "expected closed for {s:?}");
        }
        // Starts settling at t=10s; still closed at t=14s (only 4s elapsed).
        assert_eq!(gate.update(ready(10, 0.0)), (false, 0, false));
        assert_eq!(gate.update(ready(14, 5.0)), (false, 0, false));
        // A save teleport jump (>= 20m) at t=14s resets the 5 s timer!
        assert_eq!(gate.update(ready(14, 100.0)), (false, 0, false));
        assert_eq!(gate.update(ready(18, 102.0)), (false, 0, false));
        // A single non-world frame break at t=18s also resets the 5 s timer!
        assert_eq!(gate.note_host_break(), (false, 0, false));
        assert_eq!(gate.update(ready(19, 102.0)), (false, 0, false));
        assert_eq!(gate.update(ready(23, 105.0)), (false, 0, false));
        // Continuous 5 s with ground loaded and no jump (19s -> 24s) -> OPENS with epoch 1!
        assert_eq!(gate.update(ready(24, 106.0)), (true, 1, true));
        assert_eq!(gate.update(ready(25, 107.0)), (true, 1, false));
        // Once open, transient ground_loaded=false (e.g. flying/swimming/3D replay) MUST NOT close the gate!
        assert_eq!(gate.update(GateSignals { ground_loaded: false, ..ready(25, 107.0) }), (true, 1, false));
        // Closes AT ONCE on reload/loading screen -> epoch drops to 0.
        assert_eq!(gate.update(GateSignals { loading_screen: true, ..ready(26, 107.0) }), (false, 0, true));
        // Re-opening requires a full fresh 5 s settle -> epoch bumps to 2!
        assert_eq!(gate.update(ready(27, 200.0)), (false, 0, false));
        assert_eq!(gate.update(ready(31, 201.0)), (false, 0, false));
        assert_eq!(gate.update(ready(32, 201.0)), (true, 2, true));
        // Closes AT ONCE on main menu (non-world frame).
        assert_eq!(gate.update(GateSignals { of_the_world: false, ..ready(33, 201.0) }), (false, 0, true));
        // Re-opens after 5 s -> epoch bumps to 3.
        assert_eq!(gate.update(ready(34, 201.0)), (false, 0, false));
        assert_eq!(gate.update(ready(39, 201.0)), (true, 3, true));
        // Closes AT ONCE during save/load I/O and at session end.
        assert_eq!(gate.update(GateSignals { save_or_load_busy: true, ..ready(40, 201.0) }), (false, 0, true));
        assert_eq!(gate.update(ready(41, 201.0)), (false, 0, false));
        assert_eq!(gate.update(ready(46, 201.0)), (true, 4, true));
        assert_eq!(gate.update(GateSignals { session_ending: true, ..ready(47, 201.0) }), (false, 0, true));
    }

    #[test]
    fn native_invoke_is_refused_when_gate_closed() {
        GATE_OPEN.store(false, Ordering::Release);
        let mut ctx = NativeCallCtx {
            size: size_of::<NativeCallCtx>() as u32,
            arg_count: 0,
            return_count: 0,
            flags: 0,
            args: [0; 32],
            returns: [0; 4],
        };
        let rc = unsafe { native_invoke(0x6D40_C881_B2E5_A6F3, &mut ctx) };
        assert_eq!(rc, -3, "native_invoke must refuse all mod calls while world gate is closed");
    }

    #[cfg(windows)]
    #[test]
    fn seh_second_net_records_fault_info_and_blocks_native_for_session() {
        extern "system" fn ok_handler(vm: *mut NativeVmContext) {
            unsafe { (*vm).ret[0] = 0xCAFE_BABEu64 };
        }
        extern "system" fn faulting_handler(_vm: *mut NativeVmContext) {
            unsafe {
                let bad = 0x123usize as *const u8;
                std::ptr::read_volatile(bad);
            }
        }
        let ok = unsafe { invoke_raw_seh(ok_handler as *const () as usize, &[]) };
        assert_eq!(ok.map(|r| r[0]), Ok(0xCAFE_BABEu64));

        let err = unsafe { invoke_raw_seh(faulting_handler as *const () as usize, &[]) }.unwrap_err();
        assert_eq!(err.code, 0xC000_0005, "SEH must record access violation code");
        assert_eq!(err.access_type, 0, "SEH must record read access type");
        assert_eq!(err.fault_addr, 0x123, "SEH must record faulting address");
        assert_ne!(err.rip, 0, "SEH must record faulting instruction pointer");

        // After first fault, the native is permanently refused for the rest of the session.
        let test_hash = 0xDEAD_BEEF_1234_5678u64;
        assert!(!is_faulted_native(test_hash));
        assert!(record_faulted_native(test_hash), "first fault must report true");
        assert!(!record_faulted_native(test_hash), "repeat fault must not re-log");
        assert!(is_faulted_native(test_hash));
    }

    #[test]
    fn refused_env_list_parses_hex_hashes() {
        let parsed = parse_hash_list("0x6d40c881b2e5a6f3, A94B764BC661FD57 ; not_hex ");
        assert!(parsed.contains(&0x6d40c881b2e5a6f3));
        assert!(parsed.contains(&0xa94b764bc661fd57));
        assert_eq!(parsed.len(), 2);
    }

    #[test]
    fn script_call_context_requires_gc_and_handler() {
        assert!(may_mod_tick(0x1000, true, 0x2000, 0x1000, 1, 0x3000, 1, 0x4000));
        assert!(!may_mod_tick(0x1000, true, 0, 0x1000, 1, 0x3000, 1, 0x4000), "missing TLS+0x1470 GC allocator");
        assert!(!may_mod_tick(0x1000, true, 0x2000, 0, 1, 0x3000, 1, 0x4000), "unbound TLS+0x1478");
        assert!(!may_mod_tick(0x1000, true, 0x2000, 0x1000, 1, 0x3000, 1, 0), "missing CGameScriptHandler*");
        assert!(!may_mod_tick(0x1000, true, 0x2000, 0x1000, 1, 0x3000, 7, 0x4000), "terminated script state");
        assert!(!may_mod_tick(0x1000, false, 0x2000, 0x1000, 1, 0x3000, 1, 0x4000), "VM not ready");
        assert!(!may_mod_tick(0x1000, true, 0x2000, 0x1000, 2, 0x3000, 1, 0x4000), "nested call");
        assert!(!may_mod_tick(0x1000, true, 0x2000, 0x1000, 0, 0x3000, 1, 0x4000), "unpushed frame");
    }

    #[test]
    fn api_never_advertises_unimplemented_callbacks() {
        let v1 = unsafe { &*get(MOD_API_V1).cast::<XiaohuModApi>() };
        let v2 = unsafe { &*get(MOD_API_V2).cast::<XiaohuModApiV2>() };
        let v3 = unsafe { &*get(MOD_API_V3).cast::<XiaohuModApiV3>() };
        assert!(v1.on_audio.is_none(), "raw host must not advertise stub on_audio");
        assert!(v1.set_clock.is_none(), "raw host must not advertise dead set_clock stub");
        assert!(v2.prefix.set_clock.is_none());
        assert!(v3.prefix.prefix.set_clock.is_none());
        assert!(v3.on_pre_view.is_none(), "raw host must not advertise uncalled on_pre_view");
        assert_eq!(v3.view_capabilities, 0);
        // Every advertised callback has a real host dispatch point tested below.
        assert!(v1.on_present.is_some());
        assert!(v1.on_input.is_some());
        assert!(v1.on_submitted.is_some());
        assert!(v2.on_present_v2.is_some());
        assert!(v2.on_retired.is_some());
        assert!(v2.unregister_callback.is_some());
        assert!(v3.on_game_update.is_some());
        assert!(v3.present_without_title_ui.is_some());
    }

    #[test]
    fn on_present_and_on_present_v2_dispatch_all_fields_and_unregister() {
        static V1_SEEN: LazyLock<Mutex<Vec<(u64, u32, u32, u32)>>> = LazyLock::new(|| Mutex::new(Vec::new()));
        static V2_SEEN: LazyLock<Mutex<Vec<(u64, u32, u32, u32, u32, usize, u32, u32)>>> =
            LazyLock::new(|| Mutex::new(Vec::new()));
        unsafe extern "C" fn cb1(p: *const XiaohuPresent) {
            let p = unsafe { &*p };
            V1_SEEN.lock().unwrap().push((p.frame, p.width, p.height, p.format));
        }
        unsafe extern "C" fn cb2(p: *const XiaohuPresentV2) {
            let p = unsafe { &*p };
            V2_SEEN.lock().unwrap().push((
                p.frame.frame,
                p.color_space,
                p.picture_width,
                p.picture_height,
                p.depth_flags,
                p.depth as usize,
                p.depth_width,
                p.depth_height,
            ));
        }
        let v2 = unsafe { &*get(MOD_API_V2).cast::<XiaohuModApiV2>() };
        assert_eq!(unsafe { (v2.prefix.on_present.unwrap())(cb1) }, 1);
        assert_eq!(unsafe { (v2.on_present_v2.unwrap())(cb2) }, 1);

        on_present(
            0x10 as *mut c_void,
            0x20 as *mut c_void,
            0x30 as *mut c_void,
            0x40 as *mut c_void,
            2580,
            1080,
            28,
            1,
            42,
            0,
            1920,
            1080,
            Some(PresentDepth {
                resource: 0x50 as *mut c_void,
                width: 1920,
                height: 1080,
                near: 0.15,
                far: 10000.0,
                flags: 1,
                vertical_fov: 1.0,
            }),
        );
        assert_eq!(*V1_SEEN.lock().unwrap(), vec![(42, 2580, 1080, 28)]);
        assert_eq!(*V2_SEEN.lock().unwrap(), vec![(42, 0, 1920, 1080, 1, 0x50, 1920, 1080)]);

        assert_eq!(unsafe { (v2.unregister_callback.unwrap())(KIND_PRESENT, cb1 as *const () as usize) }, 1);
        assert_eq!(unsafe { (v2.unregister_callback.unwrap())(KIND_PRESENT_V2, cb2 as *const () as usize) }, 1);
        on_present(
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            1920,
            1080,
            28,
            0,
            43,
            0,
            1920,
            1080,
            None,
        );
        assert_eq!(V1_SEEN.lock().unwrap().len(), 1);
        assert_eq!(V2_SEEN.lock().unwrap().len(), 1);
    }

    #[test]
    fn on_input_dispatches_consumes_and_unregisters() {
        static MESSAGES: LazyLock<Mutex<Vec<u32>>> = LazyLock::new(|| Mutex::new(Vec::new()));
        unsafe extern "C" fn cb_input(ev: *const XiaohuInput) -> i32 {
            let ev = unsafe { &*ev };
            MESSAGES.lock().unwrap().push(ev.message);
            i32::from(ev.message == 0x0100)
        }
        let v2 = unsafe { &*get(MOD_API_V2).cast::<XiaohuModApiV2>() };
        assert_eq!(unsafe { (v2.prefix.on_input.unwrap())(cb_input) }, 1);
        assert_eq!(on_window_message(0x99 as *mut c_void, 0x0200, 0, 0), None);
        assert_eq!(on_window_message(0x99 as *mut c_void, 0x0100, 0x41, 0), Some(0));
        assert_eq!(*MESSAGES.lock().unwrap(), vec![0x0200, 0x0100]);
        assert_eq!(unsafe { (v2.unregister_callback.unwrap())(KIND_INPUT, cb_input as *const () as usize) }, 1);
        assert_eq!(on_window_message(0x99 as *mut c_void, 0x0100, 0x41, 0), None);
    }

    #[test]
    fn on_game_update_and_script_tick_dispatch_in_order() {
        static ORDER: LazyLock<Mutex<Vec<u32>>> = LazyLock::new(|| Mutex::new(Vec::new()));
        unsafe extern "C" fn cb_update(_id: u64, phase: u32, _ts: u64) {
            ORDER.lock().unwrap().push(phase);
        }
        unsafe extern "C" fn cb_tick(ctx: *mut c_void) {
            ORDER.lock().unwrap().push(ctx as usize as u32);
        }
        let v3 = unsafe { &*get(MOD_API_V3).cast::<XiaohuModApiV3>() };
        let nt = unsafe { &*get_native_title(NATIVE_TITLE_API_V1).cast::<XiaohuNativeTitleApiV1>() };
        assert_eq!(unsafe { (v3.on_game_update.unwrap())(cb_update) }, 1);
        assert_eq!(unsafe { (nt.register_script_tick.unwrap())(cb_tick, 99usize as *mut c_void) }, 1);

        dispatch_script_tick_callbacks();
        assert_eq!(*ORDER.lock().unwrap(), vec![1, 99, 2]);

        assert_eq!(
            unsafe { (v3.prefix.unregister_callback.unwrap())(KIND_GAME_UPDATE, cb_update as *const () as usize) },
            1
        );
        // Clean up test script tick subscriber so other tests stay isolated.
        lock_subs().script_ticks.retain(|s| s.cb as usize != cb_tick as *const () as usize);
    }

    #[test]
    fn present_without_title_ui_hides_and_decays() {
        let v3 = unsafe { &*get(MOD_API_V3).cast::<XiaohuModApiV3>() };
        unsafe { (v3.present_without_title_ui.unwrap())() };
        assert!(hides_title_ui());
        for _ in 0..PICTURE_PASS_HOLDS {
            picture_pass_presented();
        }
        assert!(!hides_title_ui());
    }

    #[test]
    fn title_memory_helpers_enforce_bounds() {
        let mut buf = [0x11u8, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
        let prev_base = TITLE_BASE.swap(buf.as_mut_ptr() as usize, Ordering::AcqRel);
        let prev_size = TITLE_SIZE.swap(buf.len(), Ordering::AcqRel);

        let v1 = unsafe { &*get(MOD_API_V1).cast::<XiaohuModApi>() };
        let mut out = [0u8; 4];
        assert_eq!(unsafe { (v1.read_title.unwrap())(2, out.as_mut_ptr().cast(), 4) }, 1);
        assert_eq!(out, [0x33, 0x44, 0x55, 0x66]);
        let patch = [0xAAu8, 0xBB];
        assert_eq!(unsafe { (v1.write_title.unwrap())(1, patch.as_ptr().cast(), 2) }, 1);
        assert_eq!(buf[1..3], [0xAA, 0xBB]);
        // Out-of-bounds read/write must be refused.
        assert_eq!(unsafe { (v1.read_title.unwrap())(6, out.as_mut_ptr().cast(), 4) }, 0);
        assert_eq!(unsafe { (v1.write_title.unwrap())(7, patch.as_ptr().cast(), 2) }, 0);

        TITLE_BASE.store(prev_base, Ordering::Release);
        TITLE_SIZE.store(prev_size, Ordering::Release);
    }
}
