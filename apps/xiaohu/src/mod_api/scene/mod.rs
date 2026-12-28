//! Host-side 3D replay scene runtime (Mod API v4, Stage B1).
//!
//! Entirely gated behind `XIAOHU_MOD_HOST_API=1` AND `XIAOHU_EDITOR_SCENE=1`.
//! When off, zero hooks are installed, zero buffers are allocated, and
//! `xiaohu_get_mod_api(4)` returns NULL.

pub mod anims;
pub mod appearance;
pub mod car_doors;
pub mod car_lights;
pub mod clip_play;
pub mod crowd;
pub mod far_walk;
pub mod hair_time;
pub mod lod_hold;
pub mod look;
pub mod natives;
pub mod paint;
pub mod paint_diff;
pub mod pose;
pub mod pose_dump;
pub mod probe;
pub mod promise_hook;
pub mod props;
pub mod puppets;
pub mod riders;
pub mod save_gate;
pub mod script_camera;
pub mod snapshot;
pub mod theatre;
pub mod wheel_play;

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use xiaohu_core::mod_api::{
    ACTOR_PED, ACTOR_PROP, ACTOR_VEHICLE, ANIM_REFUSED_BAD_REQUEST, ANIM_REFUSED_UNSUPPORTED,
    AnimClipInfo, AnimRequest, AnimStatus, EntityAppearance, INGAME_TICK_COUNT, PuppetDesc,
    PuppetPose, SCENE_CAP_ANIM_CATALOGUE, SCENE_CAP_APPEARANCE, SCENE_CAP_CALENDAR_RESTORE,
    SCENE_CAP_CROWDS_AND_PROPS, SCENE_CAP_DIRECTOR_QUERIES, SCENE_CAP_ENTITY_CAPTURE,
    SCENE_CAP_POSE_CAPTURE, SCENE_CAP_POSE_OVERRIDE, SCENE_CAP_PROP_PUPPETS, SCENE_CAP_PUPPET_ANIM,
    SCENE_CAP_PUPPET_PLAYBACK, SCENE_CAP_THEATRE_ISOLATION, SCENE_CAP_VEHICLE_PAINT_EXT,
    SCENE_CAP_WORLD_THEATRE, SCENE_CAPABILITIES, SCENE_CAPTURE, SCENE_ENABLED,
    SCENE_ENTER_IN_MISSION, SCENE_ENTER_NOT_READY, SCENE_ENTER_OK, SCENE_ENTER_REFUSED,
    SCENE_OWNER_RELEASE, SCENE_POSE_ENABLED, SCENE_PROBE_ENABLED, SCENE_THEATRE_ENABLED,
    SceneCaptureFn, SceneTransform, VehiclePaintExt, current_mod_owner_address, in_mod_callback,
    mod_owner_disabled, timestamp_ns,
};
use xiaohu_loader::callhook::Regs;

use super::view_epoch;

pub const DEFAULT_WORLD_SETTLE_TICKS: u32 = 45;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldNotReadyReason {
    NotInstalled = 0,
    NoLocalEpoch = 1,
    IngameNotTicking = 2,
    LoadingScreenActive = 3,
    ScriptsPaused = 4,
    NoPlayerPed = 5,
    PlayerNotAtWorldCoords = 6,
    NoScriptContext = 7,
    PoolsEmpty = 8,
    Settling = 9,
}

impl WorldNotReadyReason {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::NoLocalEpoch,
            2 => Self::IngameNotTicking,
            3 => Self::LoadingScreenActive,
            4 => Self::ScriptsPaused,
            5 => Self::NoPlayerPed,
            6 => Self::PlayerNotAtWorldCoords,
            7 => Self::NoScriptContext,
            8 => Self::PoolsEmpty,
            9 => Self::Settling,
            _ => Self::NotInstalled,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WorldReadySample {
    pub epoch: u64,
    pub ingame_ticks: u64,
    pub loading_screen_active: bool,
    pub scripts_paused: bool,
    pub player_exists: bool,
    pub player_coords_valid: bool,
    pub script_context_ready: bool,
    pub pools_populated: bool,
}

/// Pure, unit-testable state machine gating `scene_enter`, `puppet_create`, and
/// the diagnostic probe until active single-player gameplay has streamed in and settled.
#[derive(Clone, Debug)]
pub struct WorldReadyGate {
    settle_ticks: u32,
    last_epoch: u64,
    first_ingame_ticks: u64,
    ready_streak: u32,
    settled: bool,
}

impl WorldReadyGate {
    pub fn new(settle_ticks: u32) -> Self {
        Self {
            settle_ticks: settle_ticks.max(1),
            last_epoch: 0,
            first_ingame_ticks: 0,
            ready_streak: 0,
            settled: false,
        }
    }

    pub fn reset(&mut self) {
        self.last_epoch = 0;
        self.first_ingame_ticks = 0;
        self.ready_streak = 0;
        self.settled = false;
    }

    fn reset_streak(&mut self) {
        self.ready_streak = 0;
        self.settled = false;
    }

    #[cfg(test)]
    pub fn is_ready(&self) -> bool {
        self.settled
    }

    #[cfg(test)]
    pub fn ready_streak(&self) -> u32 {
        self.ready_streak
    }

    pub fn update(&mut self, s: WorldReadySample) -> Result<(), WorldNotReadyReason> {
        if s.epoch == 0 {
            self.reset();
            return Err(WorldNotReadyReason::NoLocalEpoch);
        }
        if s.epoch != self.last_epoch {
            self.last_epoch = s.epoch;
            self.first_ingame_ticks = s.ingame_ticks;
            self.reset_streak();
        }
        if s.loading_screen_active {
            self.reset_streak();
            return Err(WorldNotReadyReason::LoadingScreenActive);
        }
        if s.ingame_ticks == 0 {
            self.reset_streak();
            return Err(WorldNotReadyReason::IngameNotTicking);
        }
        if !s.player_exists {
            self.reset_streak();
            return Err(WorldNotReadyReason::NoPlayerPed);
        }
        if !s.player_coords_valid {
            self.reset_streak();
            return Err(WorldNotReadyReason::PlayerNotAtWorldCoords);
        }
        if !s.script_context_ready {
            self.reset_streak();
            return Err(WorldNotReadyReason::NoScriptContext);
        }
        if !s.pools_populated {
            self.reset_streak();
            return Err(WorldNotReadyReason::PoolsEmpty);
        }
        if !self.settled {
            if s.ingame_ticks <= self.first_ingame_ticks {
                self.ready_streak = 0;
                return Err(WorldNotReadyReason::IngameNotTicking);
            }
            if s.scripts_paused {
                self.ready_streak = 0;
                return Err(WorldNotReadyReason::ScriptsPaused);
            }
            self.ready_streak = self.ready_streak.saturating_add(1);
            if self.ready_streak < self.settle_ticks {
                return Err(WorldNotReadyReason::Settling);
            }
            self.settled = true;
        }
        Ok(())
    }
}

static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);
static SCRIPT_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);
/// A loading screen was up while a scene lived or was being put away: whatever world comes after
/// it is another one ([`frame_begins`], [`on_script_tick`]).
static LOADING_SEEN: AtomicBool = AtomicBool::new(false);
/// The same, until the tick of the scene's own script thread has heard of it.
static ANOTHER_WORLD: AtomicBool = AtomicBool::new(false);
/// And that the title has read that world from a save.
static GAME_READ: AtomicBool = AtomicBool::new(false);
static CAPTURE_MAX_HZ: AtomicU32 = AtomicU32::new(0);
static CAPTURE_MAX_POSE_ENTITIES: AtomicU32 = AtomicU32::new(0);
static WORLD_READY: AtomicBool = AtomicBool::new(false);
/// The player is dead: no scene until they are back.
static PLAYER_DEAD: AtomicBool = AtomicBool::new(false);
static WORLD_READY_EPOCH: AtomicU64 = AtomicU64::new(0);
static WORLD_NOT_READY_REASON: AtomicU8 = AtomicU8::new(WorldNotReadyReason::NotInstalled as u8);

/// As the last tick of the scripts saw it.
pub(super) fn player_is_dead() -> bool {
    PLAYER_DEAD.load(Ordering::Acquire)
}

pub fn is_world_ready() -> bool {
    WORLD_READY.load(Ordering::Acquire)
}

/// Ticks of the scene's script, one a frame.
static SCRIPT_TICKS: AtomicU64 = AtomicU64::new(0);

/// The tick a scene last wrote its hour or weather in, by [`SCRIPT_TICKS`]; 0: none did.
static SKY_WRITTEN: AtomicU64 = AtomicU64::new(0);

fn sky_is_written() {
    SKY_WRITTEN.store(SCRIPT_TICKS.load(Ordering::Relaxed), Ordering::Relaxed);
}

/// Whether a scene has the hour and the weather now: it writes them in every tick of its script.
pub(super) fn holds_sky() -> bool {
    holds_sky_at(SKY_WRITTEN.load(Ordering::Relaxed), SCRIPT_TICKS.load(Ordering::Relaxed))
}

fn holds_sky_at(written: u64, now: u64) -> bool {
    written != 0 && written == now
}

/// How often the scene's script has run; nothing where none does or the title loads.
pub(super) fn script_ticks() -> Option<u64> {
    let ticks = SCRIPT_TICKS.load(Ordering::Relaxed);
    let base = IMAGE_BASE.load(Ordering::Acquire);
    // SAFETY: a global of the verified image; `install` leaves its base.
    (ticks != 0 && base != 0 && !unsafe { natives::is_loading_screen_active(base) }).then_some(ticks)
}

pub fn is_world_ready_for(epoch: u64) -> bool {
    epoch != 0
        && WORLD_READY.load(Ordering::Acquire)
        && WORLD_READY_EPOCH.load(Ordering::Acquire) == epoch
}

pub fn world_not_ready_reason() -> WorldNotReadyReason {
    WorldNotReadyReason::from_u8(WORLD_NOT_READY_REASON.load(Ordering::Acquire))
}

fn publish_world_ready(epoch: u64, status: Result<(), WorldNotReadyReason>) {
    match status {
        Ok(()) => {
            WORLD_READY_EPOCH.store(epoch, Ordering::Release);
            WORLD_READY.store(true, Ordering::Release);
        }
        Err(reason) => {
            WORLD_READY.store(false, Ordering::Release);
            WORLD_READY_EPOCH.store(0, Ordering::Release);
            WORLD_NOT_READY_REASON.store(reason as u8, Ordering::Release);
        }
    }
}

#[cfg(test)]
pub(crate) fn set_world_ready_for_test(epoch: Option<u64>) {
    match epoch {
        Some(e) if e != 0 => publish_world_ready(e, Ok(())),
        _ => publish_world_ready(0, Err(WorldNotReadyReason::LoadingScreenActive)),
    }
}

struct ScriptTickState {
    image_base: usize,
    last_frame_count: Option<i32>,
    /// The picture [`script_camera::step`] was last called for.
    camera_picture: u64,
    owner_prog_hash: u32,
    owner_handler: usize,
    last_owner_seen: Instant,
    /// The title's count of frames as last seen here, and how many it has begun since the owner's
    /// script last ran.
    frame_seen: i32,
    frames_without_owner: u32,
    in_world_frames: u32,
    can_tell_death: bool,
    dead_ticks: u32,
    last_tick: Instant,
    ready_gate: WorldReadyGate,
    /// How many games the title had read from its saves at the tick before.
    games_read: u64,
    last_ready_logged: Option<bool>,
    ring: snapshot::SnapshotRing,
    puppet_ptrs_scratch: Vec<usize>,
    pose_candidates_scratch: Vec<pose::CaptureCandidate>,
    pose_targets_scratch: Vec<pose::CaptureTarget>,
    layout_cache: pose::LayoutHashCache,
    probe: Option<probe::SceneProbeRunner>,
}

/// So long, and so many frames of the title, without the owner's script before another takes its
/// place. The time alone is no sign: in a freeze or a standstill no script runs, and the first one
/// after it would have found the owner gone.
const OWNER_GONE: Duration = Duration::from_secs(3);
const OWNER_GONE_FRAMES: u32 = 30;

/// So many ticks in a row the player has to be dead before it counts.
const DEAD_FOR: u32 = 3;

impl ScriptTickState {
    fn frame_is(&mut self, frame: i32) {
        if self.frame_seen != frame {
            self.frame_seen = frame;
            self.frames_without_owner = self.frames_without_owner.saturating_add(1);
        }
    }

    fn owner_runs(&mut self) {
        self.last_owner_seen = Instant::now();
        self.frames_without_owner = 0;
    }

    fn owner_is_gone(&self) -> bool {
        self.frames_without_owner > OWNER_GONE_FRAMES && self.last_owner_seen.elapsed() > OWNER_GONE
    }
}

static TICK_STATE: OnceLock<Mutex<ScriptTickState>> = OnceLock::new();
static LEASE_MGR: OnceLock<Mutex<puppets::SceneLeaseManager>> = OnceLock::new();

fn lease_mgr() -> &'static Mutex<puppets::SceneLeaseManager> {
    LEASE_MGR.get_or_init(|| Mutex::new(puppets::SceneLeaseManager::new()))
}

/// Installs the Stage B1 scene runtime hooks before title threads start.
/// Does nothing unless `XIAOHU_MOD_HOST_API=1` AND `XIAOHU_EDITOR_SCENE=1`.
///
/// # Safety
/// `base` is the mapped verified retail 1.0.2.1 title image and no title thread is running yet.
pub unsafe fn install(base: usize, size: usize) {
    if !*SCENE_ENABLED {
        return;
    }
    let _ = SCENE_OWNER_RELEASE.set(on_owner_released);
    IMAGE_BASE.store(base, Ordering::Release);

    let gate_ok = unsafe { save_gate::install(base, size) };
    let promise_ok = unsafe { promise_hook::install(base, size) };
    let theatre_on = *SCENE_THEATRE_ENABLED;
    let (theatre_pause_ok, theatre_spawn_ok) = if theatre_on {
        unsafe { theatre::install(base, size) }
    } else {
        (false, false)
    };
    let anims_ok = unsafe { anims::install(base, size) };
    unsafe { clip_play::install(base, size) };
    unsafe { far_walk::install(base, size) };
    if promise_ok && gate_ok {
        unsafe { wheel_play::install(base, size) };
        pose::VEHICLES_POSE_THEMSELVES.store(car_doors::is_on(), Ordering::Relaxed);
    }
    let probe_on = *SCENE_PROBE_ENABLED;
    let pose_on = *SCENE_POSE_ENABLED;
    let pose_ok = if pose_on {
        unsafe { pose::install(base, size) }
    } else {
        false
    };
    if pose_ok {
        let _ = unsafe { lod_hold::install(base, size) };
    }
    if probe_on && !pose_ok {
        let _ = unsafe { probe::install_pose_probe(base, size) };
    }

    publish_world_ready(0, Err(WorldNotReadyReason::LoadingScreenActive));
    let _ = TICK_STATE.set(Mutex::new(ScriptTickState {
        image_base: base,
        last_frame_count: None,
        camera_picture: 0,
        owner_prog_hash: 0,
        owner_handler: 0,
        last_owner_seen: Instant::now(),
        frame_seen: 0,
        frames_without_owner: 0,
        in_world_frames: 0,
        // SAFETY: the caller's image.
        can_tell_death: unsafe { natives::can_tell_death(base) },
        dead_ticks: 0,
        last_tick: Instant::now(),
        ready_gate: WorldReadyGate::new(DEFAULT_WORLD_SETTLE_TICKS),
        games_read: xiaohu_hle::modules::xgamesave::games_read(),
        last_ready_logged: None,
        ring: snapshot::SnapshotRing::new_with_pose(pose_ok),
        puppet_ptrs_scratch: Vec::with_capacity(puppets::MAX_PUPPETS_PER_LEASE),
        pose_candidates_scratch: Vec::with_capacity(if pose_ok { 256 } else { 0 }),
        pose_targets_scratch: Vec::with_capacity(if pose_ok {
            pose::MAX_CAPTURE_ENTITIES
        } else {
            0
        }),
        layout_cache: pose::LayoutHashCache::new(),
        probe: probe_on.then(probe::SceneProbeRunner::new),
    }));
    let _ = lease_mgr();
    script_camera::install(base);

    // The test drive (`XIAOHU_TEST_DRIVE`, `XIAOHU_TEST_SCENE`) is put in before us and may have
    // this call already: ours runs first, then its own, then the title's.
    let script_target =
        crate::test_drive::script_call_target().unwrap_or(base + natives::SCRIPT_TICK_TARGET);
    let script_ok = match unsafe {
        xiaohu_loader::callhook::redirect_call(
            base + natives::SCRIPT_TICK_CALL_SITE,
            script_target,
            on_script_tick,
        )
    } {
        Ok(()) => {
            SCRIPT_HOOK_INSTALLED.store(true, Ordering::Release);
            true
        }
        Err(err) => {
            tracing::warn!("scene: script tick hook (0x3de204f) unavailable: {err}");
            false
        }
    };

    let mut caps = 0u32;
    if script_ok {
        caps |= SCENE_CAP_ENTITY_CAPTURE
            | SCENE_CAP_APPEARANCE
            | SCENE_CAP_VEHICLE_PAINT_EXT
            | SCENE_CAP_CROWDS_AND_PROPS
            | SCENE_CAP_DIRECTOR_QUERIES;
        if anims_ok {
            caps |= SCENE_CAP_ANIM_CATALOGUE;
        }
        if pose_ok {
            caps |= SCENE_CAP_POSE_CAPTURE;
        }
        if promise_ok && gate_ok {
            caps |= SCENE_CAP_PUPPET_PLAYBACK
                | SCENE_CAP_WORLD_THEATRE
                | SCENE_CAP_CALENDAR_RESTORE
                | SCENE_CAP_PROP_PUPPETS;
            if anims_ok {
                caps |= SCENE_CAP_PUPPET_ANIM;
            }
            if pose_ok {
                caps |= SCENE_CAP_POSE_OVERRIDE;
            }
            if theatre_on && theatre_pause_ok && theatre_spawn_ok {
                caps |= SCENE_CAP_THEATRE_ISOLATION;
            }
        }
    }
    super::set_scene_capabilities(caps);
    tracing::info!(
        caps = format_args!("{caps:#x}"),
        script_ok,
        promise_ok,
        gate_ok,
        anims_ok,
        pose_on,
        pose_ok,
        theatre_on,
        theatre_pause_ok,
        theatre_spawn_ok,
        probe_on,
        "scene: host ABI v4 runtime installed"
    );
}

/// `lease_id` has ended. The saves open when the script tick has put the world right (the end of
/// [`on_script_tick`]); without that tick no scene ever touched the world.
fn release_save_gate(lease_id: u64) {
    if SCRIPT_HOOK_INSTALLED.load(Ordering::Acquire) {
        save_gate::begin_release(lease_id);
    } else {
        save_gate::open_for_lease(lease_id);
    }
}

/// Once a frame, from the title's game timer, which also runs while it loads and no script does.
/// One load unless a scene lives.
pub(super) fn frame_begins() {
    if save_gate::is_closed()
        && unsafe { natives::is_loading_screen_active(IMAGE_BASE.load(Ordering::Acquire)) }
    {
        LOADING_SEEN.store(true, Ordering::Release);
    }
}

/// Called from `Attached::drop` when the title detaches or shuts down.
pub fn on_detach() {
    if !*SCENE_ENABLED {
        return;
    }
    publish_world_ready(0, Err(WorldNotReadyReason::NotInstalled));
    super::set_scene_capabilities(0);
    SCRIPT_TICKS.store(0, Ordering::Relaxed);
    SKY_WRITTEN.store(0, Ordering::Relaxed);
    PLAYER_DEAD.store(false, Ordering::Release);
    IMAGE_BASE.store(0, Ordering::Release);
    clip_play::on_detach();
    script_camera::on_detach();
    theatre::set_owner_script_thread(0);
    let mut puppet_count = 0usize;
    if let Some(m) = LEASE_MGR.get() {
        let mut mgr = m.lock().unwrap_or_else(|e| e.into_inner());
        // Under the lock like every other change of the pose table: a last tick may still run.
        pose::on_detach();
        lod_hold::clear_all();
        wheel_play::clear_all();
        puppet_count = mgr.active_puppet_count();
        mgr.teardown_any(|_| {});
    }
    let _ = theatre::on_lease_teardown(None, theatre::TeardownReason::TitleDetach, puppet_count);
    if !SCRIPT_HOOK_INSTALLED.load(Ordering::Acquire) {
        save_gate::force_open("title_detach");
    } else if save_gate::is_closed() {
        // Nothing puts the world right any more, and the title's threads still wind down: what
        // they would save now holds the scene. The save from before it stays.
        tracing::info!("scene-save-gate: the title ends with a scene on; the saves stay closed");
    }
    promise_hook::clear_all();
    crowd::reset_capture_cost_stats();
}

/// Called by `xiaohu_core::mod_api::guard` whenever a mod DLL faults or
/// unregisters its last callback.
pub fn on_owner_released(owner_module: usize) {
    if !*SCENE_ENABLED || owner_module == 0 {
        return;
    }
    if let Some(m) = LEASE_MGR.get() {
        let mut mgr = m.lock().unwrap_or_else(|e| e.into_inner());
        let puppet_count = mgr.active_puppet_count();
        let mut torn_down_id = 0u64;
        if mgr.teardown_for_owner(owner_module, |id| {
            pose::clear_overrides();
            lod_hold::clear_all();
            wheel_play::clear_all();
            torn_down_id = id;
        }) {
            let deferred = theatre::on_lease_teardown(
                Some(torn_down_id),
                theatre::TeardownReason::ModUnloadOrFault,
                puppet_count,
            );
            release_save_gate(torn_down_id);
            tracing::warn!(
                owner_module = format_args!("{owner_module:#x}"),
                deferred,
                "scene: tore down active lease after mod fault or unload"
            );
        }
    }
}

pub fn on_capture_unregistered() {
    if !SCENE_CAPTURE.active() {
        CAPTURE_MAX_HZ.store(0, Ordering::Release);
        CAPTURE_MAX_POSE_ENTITIES.store(0, Ordering::Release);
    }
}

// ---------------------------------------------------------------------------
// ABI v4 C entrypoints
// ---------------------------------------------------------------------------

pub extern "C" fn abi_on_scene_capture(
    cb: Option<SceneCaptureFn>,
    max_hz: u32,
    max_pose_entities: u32,
) -> i32 {
    if !*SCENE_ENABLED || in_mod_callback() {
        return 0;
    }
    // Allow pre-attach registration (matching `pre_view` and `audio`); callbacks stay
    // dormant until `scene::install` hooks `0x3de204f` on a verified retail build.
    let ok = SCENE_CAPTURE.register(cb);
    if ok != 0 {
        // Use the tightest non-zero rate cap requested (0 = uncapped).
        let cur = CAPTURE_MAX_HZ.load(Ordering::Acquire);
        let next = if cur == 0 {
            max_hz
        } else if max_hz == 0 {
            0
        } else {
            cur.max(max_hz)
        };
        CAPTURE_MAX_HZ.store(next, Ordering::Release);
        CAPTURE_MAX_POSE_ENTITIES.fetch_max(max_pose_entities, Ordering::AcqRel);
    }
    ok
}

pub extern "C" fn abi_scene_enter_from(
    expected_epoch: u64,
    theatre_flags: u32,
    out_lease_id: *mut u64,
    caller: usize,
) -> i32 {
    if !*SCENE_ENABLED || out_lease_id.is_null() {
        return SCENE_ENTER_REFUSED;
    }
    let theatre_flags = if xiaohu_core::mod_api::BENCH_FILM.load(Ordering::Relaxed) {
        // The living player is who is filmed.
        theatre_flags & xiaohu_core::mod_api::THEATRE_FLAG_SAVE_GATE
    } else {
        theatre_flags
    };
    unsafe { *out_lease_id = 0 };
    if (SCENE_CAPABILITIES.load(Ordering::Acquire) & SCENE_CAP_PUPPET_PLAYBACK) == 0 {
        return SCENE_ENTER_REFUSED;
    }
    let owner = current_mod_owner_address(caller);
    if mod_owner_disabled(owner) {
        return SCENE_ENTER_REFUSED;
    }
    if expected_epoch == 0 {
        return SCENE_ENTER_REFUSED;
    }
    let current_epoch = view_epoch();
    if current_epoch != 0 && expected_epoch != current_epoch {
        return SCENE_ENTER_REFUSED;
    }
    if !is_world_ready_for(current_epoch) {
        let reason = world_not_ready_reason();
        tracing::info!(
            expected_epoch,
            current_epoch,
            ?reason,
            "scene: scene_enter deferred (world not ready; retry later)"
        );
        return SCENE_ENTER_NOT_READY;
    }
    // A mission goes by the clock, the weather and who stands where, and what it learns goes into
    // the next save. No scene then.
    if unsafe { natives::is_mission_on(IMAGE_BASE.load(Ordering::Acquire)) } {
        tracing::info!(expected_epoch, "scene: scene_enter refused (a mission is on)");
        return SCENE_ENTER_IN_MISSION;
    }
    if PLAYER_DEAD.load(Ordering::Acquire) {
        tracing::info!(expected_epoch, "scene: scene_enter deferred (the player is dead; retry later)");
        return SCENE_ENTER_NOT_READY;
    }
    let mut mgr = lease_mgr().lock().unwrap_or_else(|e| e.into_inner());
    let mut save_under_way = false;
    match mgr.enter_lease(expected_epoch, current_epoch, theatre_flags, owner, |id| {
        let closed = save_gate::try_close(id);
        save_under_way = matches!(
            closed,
            Err(save_gate::GateRefusal::TitleSaveInFlight | save_gate::GateRefusal::HleSaveInFlight(_))
        );
        closed
    }) {
        Some(lease_id) => {
            let base = IMAGE_BASE.load(Ordering::Acquire);
            if base != 0 {
                let pre_cal = unsafe { snapshot::read_calendar_best_effort(base) };
                let pre_paused = unsafe { snapshot::read_clock_paused(base) };
                mgr.record_initial_clock(lease_id, pre_cal, pre_paused);
            }
            unsafe { *out_lease_id = lease_id };
            theatre::on_lease_entered(lease_id, theatre_flags);
            tracing::info!(
                lease_id,
                epoch = expected_epoch,
                theatre_flags = format_args!("{theatre_flags:#x}"),
                owner = format_args!("{owner:#x}"),
                "scene: scene_enter granted"
            );
            SCENE_ENTER_OK
        }
        None if save_under_way => {
            tracing::info!(
                expected_epoch,
                save_module = ?save_gate::busy_with(),
                "scene: scene_enter deferred (the title saves; retry later)"
            );
            SCENE_ENTER_NOT_READY
        }
        None => SCENE_ENTER_REFUSED,
    }
}

pub extern "C" fn abi_scene_exit(lease_id: u64) -> i32 {
    if !*SCENE_ENABLED || lease_id == 0 {
        return 0;
    }
    let mut mgr = lease_mgr().lock().unwrap_or_else(|e| e.into_inner());
    let puppet_count = mgr.active_puppet_count();
    let mut exited_id = 0u64;
    if mgr.exit_lease(lease_id, |id| {
        pose::clear_overrides();
        lod_hold::clear_all();
        wheel_play::clear_all();
        exited_id = id;
    }) {
        let deferred = theatre::on_lease_teardown(
            Some(exited_id),
            theatre::TeardownReason::SceneExit,
            puppet_count,
        );
        release_save_gate(exited_id);
        tracing::info!(lease_id, deferred, "scene: scene_exit complete");
        1
    } else {
        0
    }
}

pub extern "C" fn abi_puppet_create(
    lease_id: u64,
    desc: *const PuppetDesc,
    out_puppet_id: *mut u64,
) -> i32 {
    if !*SCENE_ENABLED || lease_id == 0 || desc.is_null() || out_puppet_id.is_null() {
        return 0;
    }
    unsafe { *out_puppet_id = 0 };
    if !is_world_ready() {
        return 0;
    }
    let desc = unsafe { desc.read() };
    let mut mgr = lease_mgr().lock().unwrap_or_else(|e| e.into_inner());
    match mgr.puppet_create(lease_id, &desc) {
        Some(id) => {
            unsafe { *out_puppet_id = id };
            1
        }
        None => 0,
    }
}

pub extern "C" fn abi_puppet_status(lease_id: u64, puppet_id: u64) -> i32 {
    if !*SCENE_ENABLED || lease_id == 0 || puppet_id == 0 {
        return -1;
    }
    let mgr = lease_mgr().lock().unwrap_or_else(|e| e.into_inner());
    mgr.puppet_status(lease_id, puppet_id)
}

pub extern "C" fn abi_puppet_destroy(lease_id: u64, puppet_id: u64) -> i32 {
    if !*SCENE_ENABLED || lease_id == 0 || puppet_id == 0 {
        return 0;
    }
    let mut mgr = lease_mgr().lock().unwrap_or_else(|e| e.into_inner());
    // The pose table stays as it is: the script tick clears it before it deletes the actor
    // and publishes the others again. Clearing it here left them without a pose for a frame.
    i32::from(mgr.puppet_destroy(lease_id, puppet_id))
}

pub extern "C" fn abi_scene_apply_frame(
    lease_id: u64,
    sample_serial: u64,
    poses: *const PuppetPose,
    pose_count: u32,
    calendar8: *const i32,
    weather_from: u32,
    weather_to: u32,
    weather_blend: f32,
) -> i32 {
    if !*SCENE_ENABLED || lease_id == 0 {
        return 0;
    }
    if pose_count > 0 && poses.is_null() {
        return 0;
    }
    if (pose_count as usize) > puppets::MAX_PUPPETS_PER_LEASE {
        return 0;
    }
    let pose_slice = if pose_count == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(poses, pose_count as usize) }
    };
    let calendar = if calendar8.is_null() {
        None
    } else {
        let mut cal = [0i32; 8];
        unsafe { std::ptr::copy_nonoverlapping(calendar8, cal.as_mut_ptr(), 8) };
        Some(cal)
    };
    let mut mgr = lease_mgr().lock().unwrap_or_else(|e| e.into_inner());
    i32::from(mgr.stage_frame(
        lease_id,
        sample_serial,
        pose_slice,
        calendar,
        weather_from,
        weather_to,
        weather_blend,
    ))
}

pub extern "C" fn abi_puppet_set_appearance(
    lease_id: u64,
    puppet_id: u64,
    appearance: *const EntityAppearance,
) -> i32 {
    if !*SCENE_ENABLED || lease_id == 0 || puppet_id == 0 || appearance.is_null() {
        return 0;
    }
    if !is_world_ready() {
        return 0;
    }
    let appear = unsafe { appearance.read() };
    let mut mgr = lease_mgr().lock().unwrap_or_else(|e| e.into_inner());
    i32::from(mgr.stage_puppet_appearance(lease_id, puppet_id, &appear))
}

pub extern "C" fn abi_puppet_set_vehicle_paint(
    lease_id: u64,
    puppet_id: u64,
    paint_ext: *const VehiclePaintExt,
) -> i32 {
    if !*SCENE_ENABLED || lease_id == 0 || puppet_id == 0 || paint_ext.is_null() {
        return 0;
    }
    if !is_world_ready() {
        return 0;
    }
    let paint_val = unsafe { paint_ext.read() };
    let mut mgr = lease_mgr().lock().unwrap_or_else(|e| e.into_inner());
    i32::from(mgr.stage_puppet_vehicle_paint(lease_id, puppet_id, &paint_val))
}

/// People the title makes without clothes when a scene asks for a new one (seen in both
/// Director scenes that had this one). They are not offered; a recorded one is still shown.
const BARE_PEOPLE: [u64; 1] = [0xEFF0_471E_CD97_C00E];

/// `[C]` Synchronous read-only model validity query backed by retail 1.0.2.1
/// `CModelInfo::ByHash64` (`0x000B_F810`) and `[mi + 0x99] & 7`
/// (`ACTOR_PED => 6`, `ACTOR_VEHICLE => 5`; verified in `0x1420f31c0` and `0x145e523c0`;
/// `ACTOR_PROP` => what `props::is_prop_model_kind` lets through).
/// Returns `1` if valid, `0` if unknown/wrong kind/zero hash, `-1` if world/image not ready.
pub extern "C" fn abi_query_model_valid(model_hash: u64, kind: u32) -> i32 {
    if !*SCENE_ENABLED || !is_world_ready() {
        return -1;
    }
    let base = IMAGE_BASE.load(Ordering::Acquire);
    if base == 0 {
        return -1;
    }
    if model_hash == 0 {
        return 0;
    }
    if !matches!(kind, ACTOR_PED | ACTOR_VEHICLE | ACTOR_PROP)
        || (kind == ACTOR_PED && BARE_PEOPLE.contains(&model_hash))
    {
        return 0;
    }
    let Some(raw_kind) = (unsafe { natives::model_info_kind_byte_by_hash(base, model_hash) })
    else {
        return 0;
    };
    i32::from(match kind {
        ACTOR_PED => natives::model_kind_matches_actor(raw_kind, natives::MODEL_KIND_PED),
        ACTOR_VEHICLE => natives::model_kind_matches_actor(raw_kind, natives::MODEL_KIND_VEHICLE),
        _ => props::is_prop_model_kind(raw_kind),
    })
}

/// Asks for a prop to be set down on what is below it (at most 10 m) on the next
/// script tick. Returns 1 when noted, 0 when it is no ready, free-standing prop.
pub extern "C" fn abi_puppet_snap_to_ground(lease_id: u64, puppet_id: u64) -> i32 {
    if !*SCENE_ENABLED || lease_id == 0 || puppet_id == 0 {
        return 0;
    }
    let mut mgr = lease_mgr().lock().unwrap_or_else(|e| e.into_inner());
    i32::from(mgr.request_prop_snap(lease_id, puppet_id))
}

/// Answer to `puppet_snap_to_ground`: 0 = not yet, 1 = done (`out` is the new
/// place; the caller must stage it from now on), -1 = no ground found or no such prop.
/// An answer is given once.
pub extern "C" fn abi_puppet_snap_result(
    lease_id: u64,
    puppet_id: u64,
    out: *mut SceneTransform,
) -> i32 {
    if !*SCENE_ENABLED || lease_id == 0 || puppet_id == 0 || out.is_null() {
        return -1;
    }
    let mut mgr = lease_mgr().lock().unwrap_or_else(|e| e.into_inner());
    match mgr.take_prop_snap(lease_id, puppet_id) {
        props::SnapState::Requested => 0,
        props::SnapState::Done(tf) => {
            // SAFETY: the mod gives a place for one transform (checked for null above).
            unsafe { out.write(tf) };
            1
        }
        props::SnapState::Idle | props::SnapState::NoGround => -1,
    }
}

/// `[C]` Read-only weather hash catalogue query backed by retail 1.0.2.1
/// `WEATHER_COUNT_RVA` (`0x0AB4_5E80`, `u32`) and `WEATHER_TABLE_RVA`
/// (`0x0AB4_5EB8`, `QWORD` pointer to stride-`0x38` entries; verified in `0x141cd5210`).
/// Copies up to `capacity` nonzero `u32` hashes into `out_hashes` and returns the
/// total available nonzero count (0 if world/image not ready).
pub extern "C" fn abi_list_weather_hashes(out_hashes: *mut u32, capacity: u32) -> u32 {
    if !*SCENE_ENABLED || !is_world_ready() {
        return 0;
    }
    let base = IMAGE_BASE.load(Ordering::Acquire);
    if base == 0 {
        return 0;
    }
    unsafe { snapshot::list_weather_hashes(base, out_hashes, capacity) }
}

/// Short form of [`abi_puppet_play_clip`]: blends of 0.25 s, from the start.
/// 1 = taken, 0 = not.
pub extern "C" fn abi_puppet_play_anim(
    lease_id: u64,
    puppet_id: u64,
    anim_dict_hash: u64,
    anim_clip_hash: u64,
    anim_flags: u32,
    rate: f32,
) -> i32 {
    let (Ok(dict_hash), Ok(clip_hash)) =
        (u32::try_from(anim_dict_hash), u32::try_from(anim_clip_hash))
    else {
        return 0;
    };
    let req = AnimRequest {
        size: size_of::<AnimRequest>() as u32,
        dict_hash,
        clip_hash,
        flags: anim_flags,
        blend_in_s: 0.25,
        blend_out_s: 0.25,
        rate,
        start_phase: 0.0,
    };
    i32::from(abi_puppet_play_clip(lease_id, puppet_id, &req) == 1)
}

/// Plays a clip of the title on a person of the scene ([`anims`]).
/// 1 = taken, below 0 = `-ANIM_REFUSED_..`.
pub extern "C" fn abi_puppet_play_clip(
    lease_id: u64,
    puppet_id: u64,
    request: *const AnimRequest,
) -> i32 {
    if !*SCENE_ENABLED || !anims::is_available() {
        return -(ANIM_REFUSED_UNSUPPORTED as i32);
    }
    if lease_id == 0 || puppet_id == 0 || request.is_null() || !request.is_aligned() {
        return -(ANIM_REFUSED_BAD_REQUEST as i32);
    }
    // SAFETY: the mod gives one request (checked above); its size is checked in `play`.
    let request = unsafe { request.read() };
    let mut mgr = lease_mgr().lock().unwrap_or_else(|e| e.into_inner());
    mgr.puppet_play_anim(lease_id, puppet_id, &request)
}

pub extern "C" fn abi_puppet_stop_clip(lease_id: u64, puppet_id: u64, blend_out_s: f32) -> i32 {
    if !*SCENE_ENABLED || lease_id == 0 || puppet_id == 0 {
        return 0;
    }
    let mut mgr = lease_mgr().lock().unwrap_or_else(|e| e.into_inner());
    i32::from(mgr.anims.stop(lease_id, puppet_id, blend_out_s))
}

pub extern "C" fn abi_puppet_clip_status(
    lease_id: u64,
    puppet_id: u64,
    out: *mut AnimStatus,
) -> i32 {
    if !*SCENE_ENABLED || lease_id == 0 || puppet_id == 0 {
        return 0;
    }
    let mgr = lease_mgr().lock().unwrap_or_else(|e| e.into_inner());
    let status = mgr.anims.status(lease_id, puppet_id);
    if !out.is_null() && out.is_aligned() {
        // SAFETY: the mod gives a place for one status.
        unsafe { out.write(status) };
    }
    status.state
}

pub extern "C" fn abi_anim_dict_exists(dict_hash: u32) -> i32 {
    if !*SCENE_ENABLED || !anims::is_available() {
        return -1;
    }
    anims::dict_known(dict_hash)
}

pub extern "C" fn abi_anim_list_dicts(out_hashes: *mut u32, capacity: u32) -> u32 {
    if !*SCENE_ENABLED || !anims::is_available() {
        return 0;
    }
    if out_hashes.is_null() || capacity == 0 {
        return anims::list_dicts(&mut []);
    }
    // SAFETY: the mod gives a place for `capacity` hashes.
    anims::list_dicts(unsafe { std::slice::from_raw_parts_mut(out_hashes, capacity as usize) })
}

pub extern "C" fn abi_anim_list_clips(
    dict_hash: u32,
    out: *mut AnimClipInfo,
    capacity: u32,
    out_total: *mut u32,
) -> i32 {
    if !*SCENE_ENABLED || !anims::is_available() {
        return -(ANIM_REFUSED_UNSUPPORTED as i32);
    }
    let mut total = 0;
    let state = if out.is_null() || capacity == 0 {
        anims::list_clips(dict_hash, &mut [], &mut total)
    } else {
        // SAFETY: the mod gives a place for `capacity` clips.
        let out = unsafe { std::slice::from_raw_parts_mut(out, capacity as usize) };
        anims::list_clips(dict_hash, out, &mut total)
    };
    if !out_total.is_null() {
        // SAFETY: the mod gives a place for one number.
        unsafe { out_total.write(total) };
    }
    state
}

// ---------------------------------------------------------------------------
// Script tick driver (`0x3de204f -> 0x3de2540`)
// ---------------------------------------------------------------------------

unsafe extern "C" fn on_script_tick(regs: *mut Regs) {
    let Some(tick_mutex) = TICK_STATE.get() else {
        return;
    };
    let Ok(mut st) = tick_mutex.try_lock() else {
        return;
    };
    let base = st.image_base;
    if base == 0 {
        return;
    }
    let native_base = unsafe { natives::read_u64(base + natives::G_NATIVE_BASE_RVA) as usize };
    if native_base == 0 {
        return;
    }

    // This runs for every script thread of every frame, also while nobody records: once the
    // frame's work is done, or while another script than ours runs, one call and two loads.
    let frame_count = unsafe { natives::read_u32(base + natives::FRAME_COUNT_RVA) } as i32;
    st.frame_is(frame_count);
    if st.owner_handler != 0 && st.last_frame_count == Some(frame_count) {
        // In a freeze the title's count of frames stands with its clock, and nothing below runs.
        // The editor's camera moves on, and the title's follows it once a picture.
        let picture = xiaohu_gpu::editor_view_frame();
        if script_camera::wanted()
            && st.camera_picture != picture
            && unsafe { natives::get_cur_script_handler(base) } == st.owner_handler
        {
            let script = st.owner_handler;
            st.camera_picture = picture;
            st.owner_runs();
            // SAFETY: the title's script thread, as for every native below.
            unsafe {
                let _gc = natives::GcMutatorGuard::enter(base);
                script_camera::step(base, script, is_world_ready(), true);
            }
        }
        return;
    }
    let cur_handler = unsafe { natives::get_cur_script_handler(base) };
    if st.owner_handler != 0 && cur_handler != st.owner_handler && !st.owner_is_gone() {
        return;
    }

    // Resolve the currently executing `scrProgram*` and its live `Promise<Ped>`/`Promise<Vehicle>`
    // type IDs fresh on EVERY tick (never cached across frames, because multiple programs can
    // share one `CGameScriptHandler*` while having different `deps` bases for `0x48391b87`).
    let thread = unsafe { (*regs).rcx as usize };
    let Some((prog_hash, live_types)) = (unsafe { natives::inspect_script_thread(base, thread) })
    else {
        return;
    };

    if st.owner_handler == 0 {
        let preferred = natives::PREFERRED_SCRIPTS.contains(&prog_hash);
        if cur_handler != 0 && live_types.is_some() && (preferred || st.in_world_frames > 30) {
            let lt = live_types.unwrap();
            st.owner_prog_hash = prog_hash;
            st.owner_handler = cur_handler;
            st.owner_runs();
            tracing::info!(
                prog_hash = format_args!("{prog_hash:#010x}"),
                script_handler = format_args!("{cur_handler:#x}"),
                ped_type_id = lt.ped_type_id,
                veh_type_id = lt.veh_type_id,
                preferred,
                "scene: locked persistent script handler (live per-tick Promise type_ids)"
            );
        }
    } else if cur_handler == st.owner_handler {
        st.owner_runs();
    } else if st.owner_is_gone() {
        st.owner_handler = 0;
        st.owner_prog_hash = 0;
        theatre::set_owner_script_thread(0);
    }

    // Once a frame.
    if st.last_frame_count == Some(frame_count) {
        return;
    }
    if st.owner_handler != 0 {
        if cur_handler != st.owner_handler || live_types.is_none() {
            return;
        }
    } else if !natives::PREFERRED_SCRIPTS.contains(&prog_hash) {
        return;
    }
    st.last_frame_count = Some(frame_count);
    SCRIPT_TICKS.fetch_add(1, Ordering::Relaxed);

    // Enter GC mutator lock for all native calls & GC root ops on this tick.
    let _gc = unsafe { natives::GcMutatorGuard::enter(base) };
    let epoch = view_epoch();
    let ingame_ticks = INGAME_TICK_COUNT.load(Ordering::Relaxed);
    let loading_screen_active = unsafe { natives::is_loading_screen_active(base) };
    let scripts_paused = unsafe { natives::are_scripts_paused(base) };

    let ped_ret = unsafe { natives::call_native(base, natives::NATIVE_PLAYER_PED_ID, &[], 2) };
    let player_ped: natives::EntityHandle = [ped_ret[0], ped_ret[1]];
    let player_exists = !natives::is_null_handle(player_ped)
        && unsafe {
            natives::call_native(base, natives::NATIVE_DOES_ENTITY_EXIST, &player_ped, 1)[0] != 0
        };
    let player_ped_ptr = if player_exists {
        unsafe { natives::handle_to_entity(base, player_ped) }
    } else {
        0
    };
    let player_pos = if player_exists {
        let c_ret = unsafe {
            natives::call_native(
                base,
                natives::NATIVE_GET_ENTITY_COORDS,
                &[player_ped[0], player_ped[1], 1],
                2,
            )
        };
        natives::unpack_vec3(c_ret)
    } else {
        [0.0; 3]
    };
    let player_coords_valid = player_exists
        && player_ped_ptr != 0
        && player_pos.iter().all(|v| v.is_finite())
        && (player_pos[0].abs() >= 1.0 || player_pos[1].abs() >= 1.0);

    if player_ped_ptr != 0 {
        st.in_world_frames = st.in_world_frames.saturating_add(1);
    }

    let pools = unsafe { snapshot::sample_pool_counts(base) };
    let script_context_ready =
        st.owner_handler != 0 && cur_handler == st.owner_handler && live_types.is_some();
    if script_context_ready {
        let active_thread = unsafe { natives::active_script_thread(thread) };
        theatre::set_owner_script_thread(active_thread);
    }
    // Another world: the title has read a game, or a loading screen was up while a scene lived.
    // The scripts of the old one may be gone without a tick that saw it.
    let games_read = xiaohu_hle::modules::xgamesave::games_read();
    let another_game = std::mem::replace(&mut st.games_read, games_read) != games_read;
    let another_world = LOADING_SEEN.swap(false, Ordering::AcqRel) || another_game;
    if another_game {
        save_gate::game_read();
    }
    if another_world {
        st.ready_gate.reset();
        GAME_READ.fetch_or(another_game, Ordering::AcqRel);
        ANOTHER_WORLD.store(true, Ordering::Release);
    }
    let ready_status = st.ready_gate.update(WorldReadySample {
        epoch,
        ingame_ticks,
        loading_screen_active,
        scripts_paused,
        player_exists: player_exists && player_ped_ptr != 0,
        player_coords_valid,
        script_context_ready,
        pools_populated: pools.peds_occupied >= 1
            && (pools.objs_occupied > 0 || pools.vehs_occupied > 0),
    });
    publish_world_ready(epoch, ready_status);
    let world_ready = ready_status.is_ok();
    if st.last_ready_logged != Some(world_ready) {
        st.last_ready_logged = Some(world_ready);
        tracing::info!(
            frame = frame_count,
            world_ready,
            reason = ?ready_status.err(),
            epoch,
            ingame_ticks,
            loading_screen_active,
            scripts_paused,
            peds = pools.peds_occupied,
            vehs = pools.vehs_occupied,
            objs = pools.objs_occupied,
            "scene: world ready state changed"
        );
    }

    // 1. Advance host-owned puppets & probe (under lease manager lock), and publish
    //    Stage B3 lock-free RCU watch/override table when `XIAOHU_EDITOR_SCENE_POSE=1`
    //    and `world_ready` is true.
    let mission_on = unsafe { natives::is_mission_on(base) };
    let dead = st.can_tell_death && player_exists && save_gate::guard() && unsafe { natives::is_dead(base, player_ped) };
    st.dead_ticks = if dead { st.dead_ticks.saturating_add(1) } else { 0 };
    let player_dead = st.dead_ticks >= DEAD_FOR;
    PLAYER_DEAD.store(player_dead, Ordering::Release);
    let since_last_tick = std::mem::replace(&mut st.last_tick, Instant::now()).elapsed();
    let pose_active = pose::is_installed();
    let st_mut = &mut *st;
    let scene_places;
    let send_idle_camera_away;
    {
        let mut mgr = lease_mgr().lock().unwrap_or_else(|e| e.into_inner());
        let mut shown_serial = None;
        if st_mut.owner_handler != 0 && cur_handler == st_mut.owner_handler {
            if let Some(probe) = st_mut.probe.as_mut() {
                unsafe {
                    probe.tick(
                        base,
                        frame_count,
                        epoch,
                        world_ready,
                        ready_status.err(),
                        pools,
                        player_ped,
                        player_ped_ptr,
                        player_pos,
                        &mut mgr,
                    );
                }
            }
            if mission_on && mgr.has_lease() {
                tracing::warn!("scene: a mission begins; the scene ends");
            }
            if player_dead && mgr.has_lease() {
                tracing::warn!("scene: the player has died; the scene ends");
            }
            let forgotten = mgr.is_forgotten(since_last_tick) && save_gate::guard();
            if forgotten {
                tracing::warn!("scene: its mod has given it no frame for an hour; the scene ends");
            }
            // A scene goes on in a world that is there, in no mission, and round a living player:
            // the title's scripts are to bring a dead one back with a body nobody holds, set the
            // clock on, and save.
            let may_stay = world_ready && !mission_on && !player_dead && !forgotten;
            let another_world = ANOTHER_WORLD.swap(false, Ordering::AcqRel);
            let game_read = GAME_READ.swap(false, Ordering::AcqRel);
            unsafe {
                shown_serial = mgr.tick_on_script_thread(
                    base,
                    player_ped,
                    live_types,
                    epoch,
                    may_stay,
                    another_world,
                    game_read,
                );
                anims::catalogue_tick(base, world_ready);
            }
        }
        send_idle_camera_away = world_ready
            && mgr.has_lease()
            && st_mut.owner_handler != 0
            && cur_handler == st_mut.owner_handler
            && xiaohu_gpu::editor_camera_keep();
        mgr.active_puppet_entity_ptrs(&mut st_mut.puppet_ptrs_scratch);
        scene_places = mgr.places(theatre::PLACES_APART_M, theatre::MAX_PLACES);

        if pose_active {
            if !world_ready {
                pose::clear_all();
                lod_hold::clear_all();
                wheel_play::clear_all();
            } else {
                let hold_lod = lod_hold::is_active();
                let hold_mode = lod_hold::mode();
                let mut hold_entries = Vec::with_capacity(if hold_lod {
                    lod_hold::MAX_HOLD_ENTITIES
                } else {
                    0
                });
                // Refresh capture watch targets (player + nearest N non-puppet peds).
                let req_pose_entities = CAPTURE_MAX_POSE_ENTITIES.load(Ordering::Acquire);
                let effective_pose_entities = if SCENE_CAPTURE.active() {
                    req_pose_entities
                } else if *SCENE_PROBE_ENABLED {
                    8
                } else {
                    0
                };
                st_mut.pose_targets_scratch.clear();
                let mut player_skel = 0usize;
                if effective_pose_entities > 0 {
                    unsafe {
                        snapshot::collect_ped_pose_candidates(
                            base,
                            player_ped_ptr,
                            &st_mut.puppet_ptrs_scratch,
                            &mut st_mut.pose_candidates_scratch,
                        );
                    }
                    let limit = (effective_pose_entities as usize).min(pose::MAX_CAPTURE_ENTITIES);
                    let ordered = pose::order_capture_candidates(&st_mut.pose_candidates_scratch);
                    for c in ordered {
                        if st_mut.pose_targets_scratch.len() >= limit {
                            break;
                        }
                        if let Some(hdr) =
                            unsafe { pose::resolve_entity_skeleton(base, c.entity_ptr) }
                        {
                            if st_mut
                                .pose_targets_scratch
                                .iter()
                                .any(|t| t.skel_ptr == hdr.skel_ptr)
                            {
                                continue;
                            }
                            if c.is_player {
                                player_skel = hdr.skel_ptr;
                            }
                            let layout_hash =
                                unsafe { st_mut.layout_cache.get_or_compute(&hdr, c.entity_ptr) };
                            st_mut.pose_targets_scratch.push(pose::CaptureTarget {
                                stable_id: c.stable_id,
                                skel_ptr: hdr.skel_ptr,
                                layout_hash,
                                is_player: c.is_player,
                            });
                            if hold_lod
                                && hold_mode == lod_hold::LodHoldMode::Lod0
                                && hold_entries.len() < lod_hold::MAX_HOLD_ENTITIES
                                && unsafe { natives::read_u8(c.entity_ptr + 0x30) } == 3
                            {
                                hold_entries.push(lod_hold::HoldEntry {
                                    ent: c.entity_ptr,
                                    skel: hdr.skel_ptr,
                                    want_lod: 0,
                                });
                            }
                        }
                    }
                } else if player_ped_ptr != 0 {
                    player_skel = unsafe { natives::entity_skeleton_ptr(base, player_ped_ptr) };
                }

                // Collect strictly host-owned ready puppet bone overrides.
                let mut raw_overrides = Vec::with_capacity(pose::MAX_OVERRIDE_PUPPETS);
                mgr.ready_puppet_bone_overrides(&mut raw_overrides);
                let mut override_targets = Vec::with_capacity(raw_overrides.len());
                let mut first_puppet_skel = 0usize;
                for (pid, ent_ptr, pose_flags, bones) in raw_overrides {
                    if let Some(hdr) = unsafe { pose::resolve_entity_skeleton(base, ent_ptr) } {
                        if first_puppet_skel == 0 {
                            first_puppet_skel = hdr.skel_ptr;
                        }
                        // `[entity + 0x30]`: 3 = a person (`[C]` `0x3b17ee`).
                        let is_person = unsafe { natives::read_u8(ent_ptr + 0x30) } == 3;
                        if hold_lod
                            && is_person
                            && hold_entries.len() < lod_hold::MAX_HOLD_ENTITIES
                            && !hold_entries.iter().any(|h| h.ent == ent_ptr)
                            && let Some(want_lod) = unsafe {
                                lod_hold::target_lod_for_override(
                                    &hdr,
                                    ent_ptr,
                                    bones.len(),
                                    pose_flags,
                                )
                            }
                        {
                            hold_entries.push(lod_hold::HoldEntry {
                                ent: ent_ptr,
                                skel: hdr.skel_ptr,
                                want_lod,
                            });
                        }
                        let pieces = unsafe {
                            let pieces = natives::pieces_skeleton_ptr(ent_ptr);
                            pose::note_pieces_skeleton(&hdr, pieces, is_person)
                        };
                        override_targets.push(pose::OverrideTarget {
                            puppet_id: pid,
                            skel_ptr: hdr.skel_ptr,
                            pieces_skel_ptr: pieces,
                            pose_flags,
                            bones,
                            is_probe_puppet: *SCENE_PROBE_ENABLED,
                        });
                    }
                }
                // In `lod0` mode while capturing (including Director takes whose actors are
                // host-owned non-overridden puppets), hold filmed ped puppets at LOD 0 too.
                if hold_lod
                    && hold_mode == lod_hold::LodHoldMode::Lod0
                    && (SCENE_CAPTURE.active() || *SCENE_PROBE_ENABLED)
                {
                    for &ent_ptr in &st_mut.puppet_ptrs_scratch {
                        if hold_entries.len() >= lod_hold::MAX_HOLD_ENTITIES {
                            break;
                        }
                        if hold_entries.iter().any(|h| h.ent == ent_ptr)
                            || !natives::plausible_ptr(ent_ptr)
                            || unsafe { natives::read_u8(ent_ptr + 0x30) } != 3
                        {
                            continue;
                        }
                        if let Some(hdr) = unsafe { pose::resolve_entity_skeleton(base, ent_ptr) } {
                            hold_entries.push(lod_hold::HoldEntry {
                                ent: ent_ptr,
                                skel: hdr.skel_ptr,
                                want_lod: 0,
                            });
                        }
                    }
                }
                if !*SCENE_PROBE_ENABLED {
                    pose::note_main_thread_and_targets(player_skel, first_puppet_skel);
                }
                let _ = pose::publish(&st_mut.pose_targets_scratch, &override_targets);
                if pose_dump::on() {
                    let people = unsafe { mgr.people_to_dump(base) };
                    pose_dump::tick(&people, SCENE_CAPTURE.active());
                }
                if hold_lod {
                    lod_hold::publish(&hold_entries);
                }
            }
        }
        if let Some(serial) = shown_serial {
            puppets::SHOWN_SERIAL.store(serial, Ordering::Release);
        }
    }

    // Nobody is at the pad while the editor shows a scene: after a while the title would
    // send its own camera wandering, cut by cut, behind the editor's, and what still goes
    // by its place would change with it. Not for a frozen shot, where the title's camera
    // stands: the first tick after it would be the only one. With no lock of ours held.
    if send_idle_camera_away {
        unsafe {
            // The call turns the film camera over (`0x4168026`): only once it is on. That it does
            // not start at all is the script camera's part.
            if natives::call_native(base, natives::NATIVE_IS_IDLE_CAMERA_ON, &[], 1)[0] as u8 != 0 {
                natives::call_native(base, natives::NATIVE_END_IDLE_CAMERA, &[], 0);
            }
        }
    }

    // 1a. The title's own script camera goes where the editor's is. Under no lock of the scene's.
    if st_mut.owner_handler != 0
        && cur_handler == st_mut.owner_handler
        && script_camera::wanted()
    {
        st_mut.camera_picture = xiaohu_gpu::editor_view_frame();
        unsafe { script_camera::step(base, cur_handler, world_ready, false) };
    }

    // 1b. Advance world theatre isolation / ordered restoration (strictly after puppet deletes).
    if st_mut.owner_handler != 0 && cur_handler == st_mut.owner_handler {
        unsafe {
            theatre::tick_on_script_thread(
                base,
                world_ready,
                player_ped,
                player_ped_ptr,
                &st_mut.puppet_ptrs_scratch,
                &scene_places,
                release_save_gate,
            );
        }
    }

    // 1c. After a scene, once nothing of it is left: the saves open. Not while a save is under way,
    // whose data the title may have gathered while the scene still lived.
    if save_gate::releasing()
        && !theatre::restore_pending()
        && lease_mgr().lock().unwrap_or_else(|e| e.into_inner()).world_is_put_right()
    {
        let saving = unsafe {
            natives::call_native(base, natives::NATIVE_IS_SAVE_IN_PROGRESS, &[], 1)[0] != 0
        };
        save_gate::release_tick(saving);
    }

    // 2. Coherent read-only snapshot capture for subscribed mods (and during probe so
    //    `scene-probe-crowd` measures real per-tick capture cost + parked/prop/wheel counts).
    let capture_subscribed = SCENE_CAPTURE.active();
    let probe_capture = !capture_subscribed && *SCENE_PROBE_ENABLED && world_ready;
    let maybe_snap = if epoch != 0 && (capture_subscribed || probe_capture) {
        let now_ns = timestamp_ns();
        let max_hz = if capture_subscribed {
            CAPTURE_MAX_HZ.load(Ordering::Acquire)
        } else {
            30
        };
        if st_mut.ring.should_emit(now_ns, max_hz) {
            Some(unsafe {
                snapshot::gather_snapshot(
                    &mut st_mut.ring,
                    base,
                    epoch,
                    now_ns,
                    player_ped_ptr,
                    &st_mut.puppet_ptrs_scratch,
                )
            })
        } else {
            None
        }
    } else {
        None
    };

    // Release the GC mutator lock before invoking any external mod callback.
    drop(_gc);
    if capture_subscribed && let Some(snap) = maybe_snap {
        SCENE_CAPTURE.dispatch(&snap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_has_the_sky_in_the_ticks_it_writes_it_and_no_longer() {
        assert!(!holds_sky_at(0, 0), "no script ran yet");
        assert!(!holds_sky_at(0, 7), "no scene wrote");
        assert!(holds_sky_at(7, 7));
        assert!(!holds_sky_at(7, 8), "the scene is over");
    }

    fn good_sample(epoch: u64, ingame_ticks: u64) -> WorldReadySample {
        WorldReadySample {
            epoch,
            ingame_ticks,
            loading_screen_active: false,
            scripts_paused: false,
            player_exists: true,
            player_coords_valid: true,
            script_context_ready: true,
            pools_populated: true,
        }
    }

    #[test]
    fn world_ready_gate_blocks_loading_and_requires_settle_streak() {
        let mut gate = WorldReadyGate::new(3);
        assert!(!gate.is_ready());

        // Missing epoch.
        assert_eq!(
            gate.update(good_sample(0, 10)),
            Err(WorldNotReadyReason::NoLocalEpoch)
        );
        // Loading screen active -> blocked even when pools & player exist.
        let mut loading = good_sample(1, 10);
        loading.loading_screen_active = true;
        assert_eq!(
            gate.update(loading),
            Err(WorldNotReadyReason::LoadingScreenActive)
        );
        // Zero ingame ticks -> blocked.
        assert_eq!(
            gate.update(good_sample(1, 0)),
            Err(WorldNotReadyReason::IngameNotTicking)
        );
        // First sample in epoch=2 records baseline ingame_ticks=100; must advance.
        assert_eq!(
            gate.update(good_sample(2, 100)),
            Err(WorldNotReadyReason::IngameNotTicking)
        );
        // Scripts paused during settle -> blocked and streak stays 0.
        let mut paused = good_sample(2, 101);
        paused.scripts_paused = true;
        assert_eq!(
            gate.update(paused),
            Err(WorldNotReadyReason::ScriptsPaused)
        );
        // Missing player / invalid coords / missing script context / empty pools.
        let mut s = good_sample(2, 102);
        s.player_exists = false;
        assert_eq!(gate.update(s), Err(WorldNotReadyReason::NoPlayerPed));
        let mut s = good_sample(2, 103);
        s.player_coords_valid = false;
        assert_eq!(
            gate.update(s),
            Err(WorldNotReadyReason::PlayerNotAtWorldCoords)
        );
        let mut s = good_sample(2, 104);
        s.script_context_ready = false;
        assert_eq!(gate.update(s), Err(WorldNotReadyReason::NoScriptContext));
        let mut s = good_sample(2, 105);
        s.pools_populated = false;
        assert_eq!(gate.update(s), Err(WorldNotReadyReason::PoolsEmpty));

        // 3 consecutive all-green ticks with advancing ingame_ticks settle the gate.
        assert_eq!(
            gate.update(good_sample(2, 106)),
            Err(WorldNotReadyReason::Settling)
        );
        assert_eq!(gate.ready_streak(), 1);
        assert_eq!(
            gate.update(good_sample(2, 107)),
            Err(WorldNotReadyReason::Settling)
        );
        assert_eq!(gate.ready_streak(), 2);
        assert_eq!(gate.update(good_sample(2, 108)), Ok(()));
        assert!(gate.is_ready());

        // Once settled, mod UI pausing scripts does not falsely drop readiness.
        let mut after_pause = good_sample(2, 108);
        after_pause.scripts_paused = true;
        assert_eq!(gate.update(after_pause), Ok(()));
    }

    #[test]
    fn world_ready_gate_resets_on_loading_screen_or_epoch_change() {
        let mut gate = WorldReadyGate::new(2);
        assert_eq!(
            gate.update(good_sample(5, 10)),
            Err(WorldNotReadyReason::IngameNotTicking)
        );
        assert_eq!(
            gate.update(good_sample(5, 11)),
            Err(WorldNotReadyReason::Settling)
        );
        assert_eq!(gate.update(good_sample(5, 12)), Ok(()));
        assert!(gate.is_ready());

        // Re-entering a loading screen immediately revokes readiness and clears streak.
        let mut reload = good_sample(5, 13);
        reload.loading_screen_active = true;
        assert_eq!(
            gate.update(reload),
            Err(WorldNotReadyReason::LoadingScreenActive)
        );
        assert!(!gate.is_ready());
        assert_eq!(gate.ready_streak(), 0);

        // Must re-settle for 2 full ticks after loading finishes.
        assert_eq!(
            gate.update(good_sample(5, 14)),
            Err(WorldNotReadyReason::Settling)
        );
        assert_eq!(gate.update(good_sample(5, 15)), Ok(()));

        // Epoch change revokes readiness until new epoch ticks & settles.
        assert_eq!(
            gate.update(good_sample(6, 15)),
            Err(WorldNotReadyReason::IngameNotTicking)
        );
        assert!(!gate.is_ready());
        assert_eq!(
            gate.update(good_sample(6, 16)),
            Err(WorldNotReadyReason::Settling)
        );
        assert_eq!(gate.update(good_sample(6, 17)), Ok(()));
    }
}
