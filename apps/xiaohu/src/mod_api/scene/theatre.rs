//! World theatre isolation for 3D replay scene leases (`XIAOHU_EDITOR_SCENE_THEATRE=1`).
//!
//! Default OFF: zero hooks installed and zero title globals touched unless
//! `XIAOHU_MOD_HOST_API=1`, `XIAOHU_EDITOR_SCENE=1`, and
//! `XIAOHU_EDITOR_SCENE_THEATRE=1` are all set on the verified retail 1.0.2.1 build.
//!
//! Capabilities (driven by `theatre_flags` in `scene_enter`):
//! 1. **Script pause** (`THEATRE_FLAG_PAUSE_SCRIPTS`): 5-byte `call_site` redirect at
//!    `0x29ed097` (`call 0x3dec110` = `scrThread::UpdateAll`, sole caller in binary).
//!    Sets per-thread hard-pause `[GtaThread + 0x39d] = 1` on every game script thread
//!    EXCEPT the host's own locked puppet thread, while keeping the separate promise
//!    completion drainer (`0x671f60`) running normally. Restores every thread's exact
//!    original `[+0x39d]` byte on exit/unload/epoch loss. Only with
//!    `XIAOHU_EDITOR_PAUSE_SCRIPTS=1`: else the title's scripts run on during a scene.
//! 2. **Spawn suppression** (`THEATRE_FLAG_SUPPRESS_SPAWNS` / `THEATRE_FLAG_ZERO_DENSITY`):
//!    17B/19B clean detours on `CVehPopulation::Process` (`0x3106d20`) and
//!    `CParkedVehiclePopulation::Process` (`0x30f8670`), plus saving/setting/restoring
//!    the parked suppression byte (`0xa210c78`) and persistent ped base density
//!    multiplier (`0x6dd5870`, read by `GetEffectivePedDensity` `0x4ed4f00`), alongside
//!    per-frame zeroing of `0x6dd5880` and the 7 density natives.
//! 3. **Ambient actor & player isolation** (`THEATRE_FLAG_FREEZE_AMBIENT` /
//!    `THEATRE_FLAG_HIDE_PLAYER`): hides, freezes, and disables collision on the live
//!    local player and nearby live ambient peds/vehicles (never puppets), recording each
//!    actor for exact LIFO restoration on `scene_exit`, mod unload/fault, or epoch loss.
//!    Optional `THEATRE_FLAG_CLEAR_AMBIENT` invokes `CLEAR_AREA` (`0x3e82f40`).
//! 4. **Save safety**: never touches saves (existing `save_gate` closes on enter and
//!    reopens strictly last after theatre restoration completes).

use std::cell::UnsafeCell;
use std::sync::{LazyLock, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use xiaohu_core::mod_api::{
    ACTOR_PED, ACTOR_PROP, THEATRE_FLAG_CLEAR_AMBIENT, THEATRE_FLAG_FREEZE_AMBIENT,
    THEATRE_FLAG_HIDE_PLAYER, THEATRE_FLAG_PAUSE_SCRIPTS, THEATRE_FLAG_SUPPRESS_SPAWNS,
    THEATRE_FLAG_ZERO_DENSITY,
};

use super::{crowd, natives, snapshot};

/// Retail 1.0.2.1 `CTheScripts::Process` sole call to `scrThread::UpdateAll(bool paused)`.
const UPDATE_ALL_CALL_SITE_RVA: usize = 0x029E_D097;
const UPDATE_ALL_TARGET_RVA: usize = 0x03DE_C110;
/// Exact stock 5-byte `call 0x3dec110`: `0x29ed09c + 0x013ff074 = 0x3dec110`.
const UPDATE_ALL_CALL_STOCK: [u8; 5] = [0xE8, 0x74, 0xF0, 0x3F, 0x01];

/// Global `scrThread*[]` base pointer and `u16` count read by `scrThread::UpdateAll`.
const SCR_THREAD_ARRAY_PTR_RVA: usize = 0x09DF_7858;
const SCR_THREAD_COUNT_RVA: usize = 0x09DF_7860;
/// Per-`GtaThread` hard-pause flag (`0x29d1786: cmp BYTE [rcx+0x39d], 0; jne ret`).
const GTA_THREAD_HARD_PAUSE_OFF: usize = 0x039D;
/// A `GtaThread`'s number. A thread that has ended keeps its place in the list, with 0 here
/// (`0x3dec17f`).
const GTA_THREAD_ID_OFF: usize = 0x0348;
/// So many frames of the title without a tick of the scene's own script thread, and the others,
/// held, are given back: what it waits for may be one of them.
const OWNER_SILENT_FRAMES: u32 = 90;

/// `XIAOHU_EDITOR_PAUSE_SCRIPTS=1`: the title's scripts are held during a scene that asks for it.
/// Off: until the owner's thread was told right ([`natives::active_script_thread`]) none was ever
/// held, and no scene has been played with it yet.
static PAUSE_SCRIPTS: LazyLock<bool> = LazyLock::new(|| {
    std::env::var("XIAOHU_EDITOR_PAUSE_SCRIPTS").is_ok_and(|v| v.trim() == "1")
});

/// `CVehPopulation::Process()` RVA and clean 17-byte prologue (0 RIP-rel, 0 branches).
const VEH_POP_PROCESS_RVA: usize = 0x0310_6D20;
const VEH_POP_PROLOGUE: [u8; 17] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xC0, 0x02, 0x00,
    0x00,
];

/// `CParkedVehiclePopulation::Process()` RVA and clean 19-byte prologue (0 RIP-rel, 0 branches).
const PARKED_POP_PROCESS_RVA: usize = 0x030F_8670;
const PARKED_POP_PROLOGUE: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xB8,
    0x00, 0x00, 0x00,
];

/// Parked-vehicle global suppression byte read at `0x30f86a2`.
const PARKED_SUPPRESS_BYTE_RVA: usize = 0x0A21_0C78;
/// Persistent base ped density float multiplied in `0x4ed4f00` (`GetEffectivePedDensity`).
const PED_DENSITY_BASE_RVA: usize = 0x06DD_5870;
/// Per-frame ped density float reset to `1.0f` by `0x62f310` and read by `0x4ed4f00`.
const PED_DENSITY_FRAME_RVA: usize = 0x06DD_5880;

pub const MAX_SAVED_THREADS: usize = 512;
/// Living people and vehicles hidden during a scene. In a street in the city there are 294 people
/// and birds and 210 vehicles, most of them within `AMBIENT_FREEZE_RADIUS_M`: with 256 places,
/// people first, parked cars were left standing, and covered the recorded ones on the same spot
/// with their lowest detail (four runs of 27 Dec 2026). The title has room for 600 and 700.
pub const MAX_FROZEN_AMBIENT: usize = 1300;
pub const AMBIENT_FREEZE_RADIUS_M: f32 = 150.0;
/// The places a scene plays at are looked round as well as the player: one for
/// every `PLACES_APART_M` metres, so that their circles leave no gap.
pub const PLACES_APART_M: f32 = 75.0;
pub const MAX_PLACES: usize = 8;
/// A scene this far from the player takes the world with it: the ground under
/// the player may be gone. Afterwards everybody is shown at once, but keeps
/// standing for [`GROUND_COMES_BACK`], until there is something to stand on.
const FAR_FROM_PLAYER_M: f32 = 120.0;
const GROUND_COMES_BACK: std::time::Duration = std::time::Duration::from_secs(3);
/// Room kept above `MAX_FROZEN_AMBIENT` for live doubles of replayed props.
pub const MAX_HIDDEN_PROP_TWINS: usize = 64;
/// Things that ride on hidden cars and people, beside all the others.
pub const MAX_HIDDEN_LOADS: usize = 256;
/// `FrozenActor::actor_kind` of such a thing: only its sight was taken away.
const HIDDEN_LOAD: u32 = 0x100;

// ---------------------------------------------------------------------------
// Pure, unit-testable theatre state machine & restore-ordering plan
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeardownReason {
    SceneExit,
    ModUnloadOrFault,
    EpochLoss,
    TitleDetach,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TheatrePhase {
    Idle,
    Active,
    Restoring,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedThreadFlag {
    pub thread_ptr: usize,
    pub orig_hard_pause: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrozenActor {
    pub stable_id: u64,
    pub actor_kind: u32,
    pub entity_ptr: usize,
    pub handle: natives::EntityHandle,
}

/// Ordered restoration actions produced when tearing down a theatre lease.
/// Unit tests assert the exact invariant ordering across all teardown reasons:
/// puppets -> ambient actors (LIFO) -> player -> weather/clock -> spawn funnels
/// -> paused script threads (LIFO) -> save gate (ALWAYS LAST).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RestoreAction {
    DeletePuppets { count: usize },
    RestoreAmbientActor {
        stable_id: u64,
        actor_kind: u32,
        handle: natives::EntityHandle,
    },
    RestorePlayer { handle: natives::EntityHandle },
    RestoreWeather,
    RestoreClock,
    RestoreParkedSuppressByte(u8),
    RestorePedBaseDensity(f32),
    ResumeSpawnFunnels,
    RestoreScriptThread {
        thread_ptr: usize,
        orig_hard_pause: u8,
    },
    ResumeScripts,
    ReopenSaveGate { lease_id: u64 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TheatreStats {
    pub hooks_installed: bool,
    pub script_pause_hook: bool,
    pub spawn_hooks: bool,
    pub active: bool,
    pub script_pause_active: bool,
    pub spawn_suppress_active: bool,
    pub paused_thread_count: u32,
    pub paused_script_ticks: u64,
    pub script_pause_restores: u64,
    pub traffic_spawns_suppressed: u64,
    pub parked_spawns_suppressed: u64,
    pub frozen_ambient_count: u32,
    pub player_isolated: bool,
}

/// Deterministic world-theatre state machine (independent of title memory).
#[derive(Debug)]
pub struct TheatreMachine {
    phase: TheatrePhase,
    lease_id: u64,
    flags: u32,
    owner_thread_ptr: usize,
    script_pause_active: bool,
    spawn_suppress_active: bool,
    saved_parked_suppress: Option<u8>,
    saved_ped_density: Option<f32>,
    saved_threads: Vec<SavedThreadFlag>,
    player_frozen: Option<FrozenActor>,
    frozen_ambient: Vec<FrozenActor>,
    ambient_cleared_once: bool,
    weather_overridden: bool,
    clock_paused: bool,
    last_reason: Option<TeardownReason>,
}

impl TheatreMachine {
    pub fn new() -> Self {
        Self {
            phase: TheatrePhase::Idle,
            lease_id: 0,
            flags: 0,
            owner_thread_ptr: 0,
            script_pause_active: false,
            spawn_suppress_active: false,
            saved_parked_suppress: None,
            saved_ped_density: None,
            saved_threads: Vec::with_capacity(64),
            player_frozen: None,
            frozen_ambient: Vec::with_capacity(MAX_FROZEN_AMBIENT),
            ambient_cleared_once: false,
            weather_overridden: false,
            clock_paused: false,
            last_reason: None,
        }
    }

    #[cfg(test)]
    pub fn phase(&self) -> TheatrePhase {
        self.phase
    }

    #[cfg(test)]
    pub fn lease_id(&self) -> u64 {
        self.lease_id
    }

    #[cfg(test)]
    pub fn flags(&self) -> u32 {
        self.flags
    }

    pub fn is_active(&self) -> bool {
        self.phase == TheatrePhase::Active
    }

    pub fn wants_script_pause(&self) -> bool {
        self.is_active() && (self.flags & THEATRE_FLAG_PAUSE_SCRIPTS) != 0
    }

    pub fn wants_spawn_suppression(&self) -> bool {
        self.is_active()
            && (self.flags & (THEATRE_FLAG_SUPPRESS_SPAWNS | THEATRE_FLAG_ZERO_DENSITY)) != 0
    }

    pub fn wants_player_hide(&self) -> bool {
        self.is_active() && (self.flags & THEATRE_FLAG_HIDE_PLAYER) != 0
    }

    pub fn wants_ambient_freeze(&self) -> bool {
        self.is_active() && (self.flags & THEATRE_FLAG_FREEZE_AMBIENT) != 0
    }

    pub fn wants_ambient_clear(&self) -> bool {
        self.is_active()
            && (self.flags & THEATRE_FLAG_CLEAR_AMBIENT) != 0
            && !self.ambient_cleared_once
    }

    pub fn mark_ambient_cleared(&mut self) {
        self.ambient_cleared_once = true;
    }

    pub fn set_owner_thread(&mut self, thread_ptr: usize) {
        self.owner_thread_ptr = thread_ptr;
    }

    #[cfg(test)]
    pub fn owner_thread(&self) -> usize {
        self.owner_thread_ptr
    }

    #[cfg(test)]
    pub fn saved_threads(&self) -> &[SavedThreadFlag] {
        &self.saved_threads
    }

    pub fn frozen_ambient(&self) -> &[FrozenActor] {
        &self.frozen_ambient
    }

    pub fn player_frozen(&self) -> Option<FrozenActor> {
        self.player_frozen
    }

    #[cfg(test)]
    pub fn last_reason(&self) -> Option<TeardownReason> {
        self.last_reason
    }

    /// Enters theatre isolation for `lease_id`. Refuses if a lease is already active
    /// or restoring, or if `lease_id == 0`.
    pub fn enter(&mut self, lease_id: u64, flags: u32) -> bool {
        if lease_id == 0 || self.phase != TheatrePhase::Idle {
            return false;
        }
        self.phase = TheatrePhase::Active;
        self.lease_id = lease_id;
        self.flags = flags;
        self.script_pause_active = (flags & THEATRE_FLAG_PAUSE_SCRIPTS) != 0;
        self.spawn_suppress_active =
            (flags & (THEATRE_FLAG_SUPPRESS_SPAWNS | THEATRE_FLAG_ZERO_DENSITY)) != 0;
        self.saved_parked_suppress = None;
        self.saved_ped_density = None;
        self.saved_threads.clear();
        self.player_frozen = None;
        self.frozen_ambient.clear();
        self.ambient_cleared_once = false;
        self.weather_overridden = false;
        self.clock_paused = false;
        self.last_reason = None;
        true
    }

    /// Records the original parked-vehicle suppression byte once before mutating it.
    pub fn record_parked_suppress_orig(&mut self, orig: u8) -> bool {
        if !self.is_active() || self.saved_parked_suppress.is_some() {
            return false;
        }
        self.saved_parked_suppress = Some(orig);
        true
    }

    /// Records the original persistent ped base density once before zeroing it.
    pub fn record_ped_density_orig(&mut self, orig: f32) -> bool {
        if !self.is_active() || self.saved_ped_density.is_some() {
            return false;
        }
        self.saved_ped_density = Some(orig);
        true
    }

    /// Records a script thread's original `[+0x39d]` hard-pause byte once.
    /// Never pauses `owner_thread_ptr` (the host's puppet thread).
    /// Returns `true` if the caller should set `[thr + 0x39d] = 1`.
    #[cfg(test)]
    pub fn plan_pause_thread(&mut self, thread_ptr: usize, orig_hard_pause: u8) -> bool {
        if !self.wants_script_pause() || thread_ptr == 0 || thread_ptr == self.owner_thread_ptr {
            return false;
        }
        if self.saved_threads.iter().any(|t| t.thread_ptr == thread_ptr) {
            return true;
        }
        if self.saved_threads.len() >= MAX_SAVED_THREADS {
            return false;
        }
        self.saved_threads.push(SavedThreadFlag {
            thread_ptr,
            orig_hard_pause,
        });
        true
    }

    /// Records the isolated local player once.
    pub fn record_player_frozen(&mut self, actor: FrozenActor) -> bool {
        if !self.wants_player_hide() || self.player_frozen.is_some() {
            return false;
        }
        self.player_frozen = Some(actor);
        true
    }

    /// Records a frozen/hidden ambient actor once (never duplicates, never exceeds cap).
    pub fn record_ambient_frozen(&mut self, actor: FrozenActor) -> bool {
        if !self.wants_ambient_freeze()
            || self.frozen_ambient.iter().any(|a| a.stable_id == actor.stable_id)
        {
            return false;
        }
        // Another one at the same address: the one before is gone from the world,
        // and there is nothing of it to put back.
        self.frozen_ambient.retain(|a| a.entity_ptr != actor.entity_ptr);
        if self.actors_frozen() >= MAX_FROZEN_AMBIENT {
            return false;
        }
        self.frozen_ambient.push(actor);
        true
    }

    /// All but the loads, which must not take a car's place in the list.
    fn actors_frozen(&self) -> usize {
        self.frozen_ambient
            .iter()
            .filter(|a| a.actor_kind != HIDDEN_LOAD)
            .count()
    }

    /// Records a thing that rides on a hidden car or person; it is seen again with them.
    pub fn record_load_hidden(
        &mut self,
        stable_id: u64,
        entity_ptr: usize,
        handle: natives::EntityHandle,
    ) -> bool {
        if !self.wants_ambient_freeze()
            || self.frozen_ambient.len() - self.actors_frozen() >= MAX_HIDDEN_LOADS
            || self
                .frozen_ambient
                .iter()
                .any(|a| a.entity_ptr == entity_ptr || a.stable_id == stable_id)
        {
            return false;
        }
        self.frozen_ambient.push(FrozenActor {
            stable_id,
            actor_kind: HIDDEN_LOAD,
            entity_ptr,
            handle,
        });
        true
    }

    /// Records the hidden live double of a replayed prop once, whatever the ambient flags
    /// say; it comes back in the same list as the frozen actors.
    pub fn record_prop_twin_hidden(&mut self, actor: FrozenActor) -> bool {
        if !self.is_active()
            || self.frozen_ambient.len() >= MAX_FROZEN_AMBIENT + MAX_HIDDEN_PROP_TWINS
            || self
                .frozen_ambient
                .iter()
                .any(|a| a.entity_ptr == actor.entity_ptr || a.stable_id == actor.stable_id)
        {
            return false;
        }
        self.frozen_ambient.push(actor);
        true
    }

    #[cfg(test)]
    pub fn mark_weather_overridden(&mut self) {
        if self.is_active() {
            self.weather_overridden = true;
        }
    }

    #[cfg(test)]
    pub fn mark_clock_paused(&mut self) {
        if self.is_active() {
            self.clock_paused = true;
        }
    }

    /// Transitions `Active -> Restoring -> Idle` and emits the exact ordered restoration
    /// plan. Guarantees that puppets are deleted first, live actors & player are restored
    /// before spawn funnels and game scripts resume, and the save gate reopens strictly last.
    pub fn begin_restore(
        &mut self,
        lease_id: Option<u64>,
        reason: TeardownReason,
        active_puppet_count: usize,
    ) -> Option<Vec<RestoreAction>> {
        if self.phase != TheatrePhase::Active {
            return None;
        }
        if let Some(req) = lease_id
            && req != self.lease_id
        {
            return None;
        }
        self.phase = TheatrePhase::Restoring;
        self.last_reason = Some(reason);
        let exiting_lease = self.lease_id;
        let mut plan = Vec::with_capacity(
            self.frozen_ambient.len() + self.saved_threads.len() + 8,
        );

        // 1. Delete all host-owned puppets first so restored live actors cannot collide with them.
        if active_puppet_count > 0 {
            plan.push(RestoreAction::DeletePuppets {
                count: active_puppet_count,
            });
        }

        // 2. Restore frozen/hidden live ambient actors in exact LIFO reverse order.
        for actor in self.frozen_ambient.drain(..).rev() {
            plan.push(RestoreAction::RestoreAmbientActor {
                stable_id: actor.stable_id,
                actor_kind: actor.actor_kind,
                handle: actor.handle,
            });
        }

        // 3. Restore live local player.
        if let Some(player) = self.player_frozen.take() {
            plan.push(RestoreAction::RestorePlayer {
                handle: player.handle,
            });
        }

        // 4. Restore weather and game clock overrides.
        if self.weather_overridden {
            self.weather_overridden = false;
            plan.push(RestoreAction::RestoreWeather);
        }
        if self.clock_paused {
            self.clock_paused = false;
            plan.push(RestoreAction::RestoreClock);
        }

        // 5. Restore population suppression globals and resume spawn funnels.
        if let Some(orig_byte) = self.saved_parked_suppress.take() {
            plan.push(RestoreAction::RestoreParkedSuppressByte(orig_byte));
        }
        if let Some(orig_density) = self.saved_ped_density.take() {
            plan.push(RestoreAction::RestorePedBaseDensity(orig_density));
        }
        if self.spawn_suppress_active {
            self.spawn_suppress_active = false;
            plan.push(RestoreAction::ResumeSpawnFunnels);
        }

        // 6. Restore every paused script thread's exact original `[+0x39d]` byte (LIFO),
        //    then re-enable normal script scheduling.
        for thr in self.saved_threads.drain(..).rev() {
            plan.push(RestoreAction::RestoreScriptThread {
                thread_ptr: thr.thread_ptr,
                orig_hard_pause: thr.orig_hard_pause,
            });
        }
        if self.script_pause_active {
            self.script_pause_active = false;
            plan.push(RestoreAction::ResumeScripts);
        }

        // 7. Reopen save gate STRICTLY LAST (never allow saves while theatre state is dirty).
        plan.push(RestoreAction::ReopenSaveGate {
            lease_id: exiting_lease,
        });

        self.lease_id = 0;
        self.flags = 0;
        self.ambient_cleared_once = false;
        self.phase = TheatrePhase::Idle;
        Some(plan)
    }
}

// ---------------------------------------------------------------------------
// Allocation-free script-thread pause table (for `0x29ed097` hook on main thread)
// ---------------------------------------------------------------------------

struct PauseTable {
    len: usize,
    entries: [SavedThreadFlag; MAX_SAVED_THREADS],
}

impl PauseTable {
    const fn new() -> Self {
        Self {
            len: 0,
            entries: [SavedThreadFlag {
                thread_ptr: 0,
                orig_hard_pause: 0,
            }; MAX_SAVED_THREADS],
        }
    }

    fn record_if_missing(&mut self, thread_ptr: usize, orig_hard_pause: u8) -> bool {
        for i in 0..self.len {
            if self.entries[i].thread_ptr == thread_ptr {
                return true;
            }
        }
        if self.len >= MAX_SAVED_THREADS {
            return false;
        }
        self.entries[self.len] = SavedThreadFlag {
            thread_ptr,
            orig_hard_pause,
        };
        self.len += 1;
        true
    }

    fn clear(&mut self) {
        self.len = 0;
    }
}

struct SpinPauseTable {
    locked: AtomicBool,
    inner: UnsafeCell<PauseTable>,
}

// SAFETY: Access to `inner` is serialized by `locked`.
unsafe impl Sync for SpinPauseTable {}

impl SpinPauseTable {
    const fn new() -> Self {
        Self {
            locked: AtomicBool::new(false),
            inner: UnsafeCell::new(PauseTable::new()),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut PauseTable) -> R) -> R {
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            std::hint::spin_loop();
        }
        // SAFETY: exclusive access guaranteed by `locked`.
        let out = f(unsafe { &mut *self.inner.get() });
        self.locked.store(false, Ordering::Release);
        out
    }
}

static PAUSE_TABLE: SpinPauseTable = SpinPauseTable::new();

// ---------------------------------------------------------------------------
// Live hook state & atomics (zero cost when XIAOHU_EDITOR_SCENE_THEATRE != 1)
// ---------------------------------------------------------------------------

static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);
static SCRIPT_PAUSE_HOOK_OK: AtomicBool = AtomicBool::new(false);
static SPAWN_HOOKS_OK: AtomicBool = AtomicBool::new(false);

static UPDATE_ALL_ORIG: AtomicUsize = AtomicUsize::new(0);
static VEH_POP_ORIG: AtomicUsize = AtomicUsize::new(0);
static PARKED_POP_ORIG: AtomicUsize = AtomicUsize::new(0);

static OWNER_THREAD_PTR: AtomicUsize = AtomicUsize::new(0);
static OWNER_THREAD_ID: AtomicU32 = AtomicU32::new(0);
/// The title's count of frames at the last pass over its scripts, and the frames it has begun
/// since the owner's thread last ran.
static PASS_FRAME: AtomicU32 = AtomicU32::new(0);
static FRAMES_WITHOUT_OWNER: AtomicU32 = AtomicU32::new(0);
static SCRIPT_PAUSE_ACTIVE: AtomicBool = AtomicBool::new(false);
static RESTORE_SCRIPTS_PENDING: AtomicBool = AtomicBool::new(false);
static SPAWN_SUPPRESS_ACTIVE: AtomicBool = AtomicBool::new(false);

static PAUSED_THREAD_COUNT: AtomicU32 = AtomicU32::new(0);
static PAUSED_SCRIPT_TICKS: AtomicU64 = AtomicU64::new(0);
static SCRIPT_PAUSE_RESTORES: AtomicU64 = AtomicU64::new(0);
static TRAFFIC_SUPPRESSED: AtomicU64 = AtomicU64::new(0);
static PARKED_SUPPRESSED: AtomicU64 = AtomicU64::new(0);

struct LiveTheatreRuntime {
    machine: TheatreMachine,
    pending_restore_actors: Vec<FrozenActor>,
    pending_restore_player: Option<natives::EntityHandle>,
    pending_restore_parked_byte: Option<u8>,
    pending_restore_ped_density: Option<f32>,
    pending_reopen_save_gate: Option<u64>,
    /// The scene played far from the player at some time of its lease.
    far: bool,
    /// After such a scene: until when the restored bodies are held.
    hold: Option<std::time::Instant>,
    /// The hold of the scene before this one, which began while the ground was still coming back.
    held_before: Option<std::time::Instant>,
    shown_ahead: bool,
    /// Where those who are hidden stood then.
    stood: std::collections::HashMap<u64, [f32; 3]>,
}

impl LiveTheatreRuntime {
    fn new() -> Self {
        Self {
            machine: TheatreMachine::new(),
            pending_restore_actors: Vec::new(),
            pending_restore_player: None,
            pending_restore_parked_byte: None,
            pending_restore_ped_density: None,
            pending_reopen_save_gate: None,
            far: false,
            hold: None,
            held_before: None,
            shown_ahead: false,
            stood: std::collections::HashMap::new(),
        }
    }

    fn handoff_hold_on_enter(&mut self, theatre_flags: u32) {
        self.far = false;
        self.stood.clear();
        if (theatre_flags & THEATRE_FLAG_HIDE_PLAYER) != 0
            && (theatre_flags & THEATRE_FLAG_FREEZE_AMBIENT) != 0
        {
            self.held_before = self.hold.take();
        }
    }

    fn carry_hold_on_teardown(&mut self, now: std::time::Instant) {
        let prev_hold = self.hold.take();
        let before = match (self.held_before.take(), prev_hold) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        self.hold = std::mem::take(&mut self.far)
            .then(|| now + GROUND_COMES_BACK)
            .or(before.filter(|&until| now < until));
    }

    fn active_hold_deadline(&self, world_ready: bool) -> Option<std::time::Instant> {
        self.hold
            .or_else(|| (!world_ready).then_some(self.held_before).flatten())
    }
}

static RUNTIME: Mutex<Option<LiveTheatreRuntime>> = Mutex::new(None);

fn with_runtime<R>(f: impl FnOnce(&mut LiveTheatreRuntime) -> R) -> R {
    let mut guard = RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    let rt = guard.get_or_insert_with(LiveTheatreRuntime::new);
    f(rt)
}

/// Helper: reads the live `scrThread*[]` slice from `0x9df7858` / `0x9df7860`.
unsafe fn read_live_thread_list(base: usize) -> Option<(&'static [usize], usize)> {
    if base == 0 {
        return None;
    }
    let list_ptr = unsafe { natives::read_u64(base + SCR_THREAD_ARRAY_PTR_RVA) as usize };
    let count = unsafe { *((base + SCR_THREAD_COUNT_RVA) as *const u16) as usize };
    if !natives::plausible_ptr(list_ptr) || count == 0 || count > 2048 {
        return None;
    }
    // SAFETY: `list_ptr` is the live `scrThread*[]` array owned by the main script thread.
    let slice = unsafe { std::slice::from_raw_parts(list_ptr as *const usize, count) };
    Some((slice, count))
}

/// `None` while the title's list of threads cannot be read, as while it loads: what was held is
/// kept in mind and given back at a later pass, or those scripts would stand for good.
unsafe fn restore_saved_threads_in_place(base: usize) -> Option<u32> {
    let Some((live_threads, _)) = (unsafe { read_live_thread_list(base) }) else {
        if PAUSE_TABLE.with(|table| table.len) != 0 {
            RESTORE_SCRIPTS_PENDING.store(true, Ordering::Release);
        }
        return None;
    };
    let mut restored = 0u32;
    PAUSE_TABLE.with(|table| {
        for i in (0..table.len).rev() {
            let entry = table.entries[i];
            // Only write back if this thread pointer is still live in `0x9df7858`.
            if live_threads.contains(&entry.thread_ptr) {
                // SAFETY: `entry.thread_ptr` is verified live in the script thread table.
                unsafe {
                    *((entry.thread_ptr + GTA_THREAD_HARD_PAUSE_OFF) as *mut u8) =
                        entry.orig_hard_pause;
                }
                restored += 1;
            }
        }
        table.clear();
    });
    PAUSED_THREAD_COUNT.store(0, Ordering::Release);
    SCRIPT_PAUSE_RESTORES.fetch_add(1, Ordering::Relaxed);
    Some(restored)
}

/// 5-byte `call_site` redirect at `0x29ed097` (`call 0x3dec110` = `scrThread::UpdateAll`).
///
/// When `SCRIPT_PAUSE_ACTIVE` is set and our host puppet thread is present in
/// `0x9df7858`, hard-pauses every other `GtaThread` via `[thr + 0x39d] = 1` and
/// invokes `scrThread::UpdateAll(0)` so ONLY our puppet thread runs (while the
/// separate promise drainer `0x671f60` continues running unaffected).
unsafe extern "system" fn update_all_call_hook(paused: u8) {
    let orig: unsafe extern "system" fn(u8) =
        unsafe { std::mem::transmute(UPDATE_ALL_ORIG.load(Ordering::Acquire)) };
    let base = IMAGE_BASE.load(Ordering::Acquire);

    if RESTORE_SCRIPTS_PENDING.swap(false, Ordering::AcqRel)
        && let Some(restored) = unsafe { restore_saved_threads_in_place(base) }
    {
        tracing::info!(
            restored_threads = restored,
            "scene-theatre: restored paused game script threads"
        );
    }

    if !super::is_world_ready() {
        if PAUSED_THREAD_COUNT.load(Ordering::Acquire) != 0 {
            let _ = unsafe { restore_saved_threads_in_place(base) };
        }
        unsafe { orig(paused) };
        return;
    }

    if !SCRIPT_PAUSE_ACTIVE.load(Ordering::Acquire) {
        unsafe { orig(paused) };
        return;
    }

    let owner_thr = OWNER_THREAD_PTR.load(Ordering::Acquire);
    let Some((live_threads, _)) = (unsafe { read_live_thread_list(base) }) else {
        unsafe { orig(paused) };
        return;
    };

    // SAFETY: a global of the verified image.
    let frame = unsafe { natives::read_u32(base + natives::FRAME_COUNT_RVA) };
    if PASS_FRAME.swap(frame, Ordering::Relaxed) != frame {
        FRAMES_WITHOUT_OWNER.fetch_add(1, Ordering::Relaxed);
    }
    let owner_id = OWNER_THREAD_ID.load(Ordering::Acquire);
    let owner_lives = owner_thr != 0
        && owner_id != 0
        && live_threads.contains(&owner_thr)
        // SAFETY: a thread of the title's own list.
        && unsafe { natives::read_u32(owner_thr + GTA_THREAD_ID_OFF) } == owner_id;
    let silent = FRAMES_WITHOUT_OWNER.load(Ordering::Relaxed) > OWNER_SILENT_FRAMES;

    // Never pause scripts unless our locked host puppet thread is verified alive in the
    // live table and runs, otherwise `on_script_tick` could stall.
    if !owner_lives || silent {
        // That thread has ended, or waits. The others are given back: with all of them held no
        // script would ever run again, none could take its place, and nobody would end the scene.
        if PAUSED_THREAD_COUNT.load(Ordering::Acquire) != 0 {
            let restored = unsafe { restore_saved_threads_in_place(base) };
            tracing::warn!(
                ?restored,
                owner_lives,
                "scene-theatre: the script thread the scene runs on is gone or stands; the title's scripts run again"
            );
            if silent {
                // Not held again in this scene.
                SCRIPT_PAUSE_ACTIVE.store(false, Ordering::Release);
            }
        }
        unsafe { orig(paused) };
        return;
    }

    let mut paused_now = 0u32;
    PAUSE_TABLE.with(|table| {
        for &thr in live_threads {
            if !natives::plausible_ptr(thr) {
                continue;
            }
            if thr == owner_thr {
                // Ensure the host's own puppet thread is NOT hard-paused.
                let flag_ptr = (thr + GTA_THREAD_HARD_PAUSE_OFF) as *mut u8;
                let cur = unsafe { flag_ptr.read() };
                if cur != 0 && table.record_if_missing(thr, cur) {
                    unsafe { flag_ptr.write(0) };
                }
                continue;
            }
            let flag_ptr = (thr + GTA_THREAD_HARD_PAUSE_OFF) as *mut u8;
            let cur = unsafe { flag_ptr.read() };
            if table.record_if_missing(thr, cur) {
                if cur == 0 {
                    unsafe { flag_ptr.write(1) };
                }
                paused_now += 1;
            }
        }
    });

    PAUSED_THREAD_COUNT.store(paused_now, Ordering::Release);
    PAUSED_SCRIPT_TICKS.fetch_add(1, Ordering::Relaxed);
    // Pass `paused = 0` so our owner puppet thread ticks even if frontend pause is set;
    // every other game script thread exits immediately at `0x29d1786` (`[rcx+0x39d] != 0`).
    unsafe { orig(0) };
}

unsafe extern "system" fn veh_pop_process_detour() {
    if super::is_world_ready() && SPAWN_SUPPRESS_ACTIVE.load(Ordering::Acquire) {
        TRAFFIC_SUPPRESSED.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let orig: unsafe extern "system" fn() =
        unsafe { std::mem::transmute(VEH_POP_ORIG.load(Ordering::Acquire)) };
    unsafe { orig() };
}

unsafe extern "system" fn parked_pop_process_detour() {
    if super::is_world_ready() && SPAWN_SUPPRESS_ACTIVE.load(Ordering::Acquire) {
        PARKED_SUPPRESSED.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let orig: unsafe extern "system" fn() =
        unsafe { std::mem::transmute(PARKED_POP_ORIG.load(Ordering::Acquire)) };
    unsafe { orig() };
}

/// Installs world-theatre hooks before title threads start.
/// Only called when `XIAOHU_EDITOR_SCENE=1` AND `XIAOHU_EDITOR_SCENE_THEATRE=1`.
///
/// # Safety
/// `base` is the mapped verified retail 1.0.2.1 title image and no title thread is running yet.
pub unsafe fn install(base: usize, size: usize) -> (bool, bool) {
    if size <= SCR_THREAD_COUNT_RVA + 2 || size <= PARKED_SUPPRESS_BYTE_RVA + 1 {
        tracing::warn!("scene-theatre: image too small for retail theatre hooks");
        return (false, false);
    }
    IMAGE_BASE.store(base, Ordering::Release);
    UPDATE_ALL_ORIG.store(base + UPDATE_ALL_TARGET_RVA, Ordering::Release);

    let pause_ok = match unsafe {
        xiaohu_loader::call_site(
            base + UPDATE_ALL_CALL_SITE_RVA,
            &UPDATE_ALL_CALL_STOCK,
            update_all_call_hook as *const () as usize,
        )
    } {
        Ok(()) => {
            SCRIPT_PAUSE_HOOK_OK.store(true, Ordering::Release);
            tracing::info!(
                held = *PAUSE_SCRIPTS,
                "scene-theatre: whether the title's scripts are held during a scene (XIAOHU_EDITOR_PAUSE_SCRIPTS)"
            );
            true
        }
        Err(err) => {
            tracing::warn!("scene-theatre: 0x29ed097 script-pause hook unavailable: {err}");
            false
        }
    };

    let veh_ok = match unsafe {
        xiaohu_loader::detour(
            base + VEH_POP_PROCESS_RVA,
            &VEH_POP_PROLOGUE,
            &[],
            veh_pop_process_detour as *const () as usize,
            &VEH_POP_ORIG,
        )
    } {
        Ok(()) => true,
        Err(err) => {
            tracing::warn!("scene-theatre: 0x3106d20 CVehPopulation detour unavailable: {err}");
            false
        }
    };

    let parked_ok = match unsafe {
        xiaohu_loader::detour(
            base + PARKED_POP_PROCESS_RVA,
            &PARKED_POP_PROLOGUE,
            &[],
            parked_pop_process_detour as *const () as usize,
            &PARKED_POP_ORIG,
        )
    } {
        Ok(()) => true,
        Err(err) => {
            tracing::warn!(
                "scene-theatre: 0x30f8670 CParkedVehiclePopulation detour unavailable: {err}"
            );
            false
        }
    };

    let spawn_ok = veh_ok && parked_ok;
    SPAWN_HOOKS_OK.store(spawn_ok, Ordering::Release);
    tracing::info!(
        script_pause_ok = pause_ok,
        veh_pop_ok = veh_ok,
        parked_pop_ok = parked_ok,
        "scene-theatre: installed world-theatre hooks"
    );
    (pause_ok, spawn_ok)
}

pub fn hooks_installed() -> bool {
    SCRIPT_PAUSE_HOOK_OK.load(Ordering::Acquire) || SPAWN_HOOKS_OK.load(Ordering::Acquire)
}

/// At every tick of the scene's script thread, with its `GtaThread`
/// ([`natives::active_script_thread`]); 0 when it is lost.
pub fn set_owner_script_thread(thread_ptr: usize) {
    let id = if thread_ptr == 0 {
        0
    } else {
        // SAFETY: the thread that runs now.
        unsafe { natives::read_u32(thread_ptr + GTA_THREAD_ID_OFF) }
    };
    OWNER_THREAD_PTR.store(thread_ptr, Ordering::Release);
    OWNER_THREAD_ID.store(id, Ordering::Release);
    FRAMES_WITHOUT_OWNER.store(0, Ordering::Relaxed);
    with_runtime(|rt| rt.machine.set_owner_thread(thread_ptr));
}

/// Activates world-theatre tracking when `scene_enter` grants a lease.
pub fn on_lease_entered(lease_id: u64, theatre_flags: u32) {
    if !*xiaohu_core::mod_api::SCENE_THEATRE_ENABLED || !super::is_world_ready() {
        return;
    }
    let pause = (theatre_flags & THEATRE_FLAG_PAUSE_SCRIPTS) != 0
        && *PAUSE_SCRIPTS
        && SCRIPT_PAUSE_HOOK_OK.load(Ordering::Acquire);
    let suppress = (theatre_flags & (THEATRE_FLAG_SUPPRESS_SPAWNS | THEATRE_FLAG_ZERO_DENSITY))
        != 0
        && SPAWN_HOOKS_OK.load(Ordering::Acquire);
    // With the state held: the script tick may be putting back what the scene before this one
    // changed, and leaves these two alone once this lease is in.
    let entered = with_runtime(|rt| {
        if !rt.machine.enter(lease_id, theatre_flags) {
            return false;
        }
        // What waits from the scene before is put back at the next tick, ahead of
        // what this one hides — unless this scene won't re-freeze both player and
        // ambient actors, in which case the ground-streaming hold stays active.
        rt.handoff_hold_on_enter(theatre_flags);
        if suppress {
            SPAWN_SUPPRESS_ACTIVE.store(true, Ordering::Release);
        }
        if pause {
            RESTORE_SCRIPTS_PENDING.store(false, Ordering::Release);
            FRAMES_WITHOUT_OWNER.store(0, Ordering::Relaxed);
            SCRIPT_PAUSE_ACTIVE.store(true, Ordering::Release);
        }
        true
    });
    if !entered {
        return;
    }
    tracing::info!(
        lease_id,
        theatre_flags = format_args!("{theatre_flags:#x}"),
        script_pause = pause,
        spawn_suppress = suppress,
        freeze_ambient = (theatre_flags & THEATRE_FLAG_FREEZE_AMBIENT) != 0,
        hide_player = (theatre_flags & THEATRE_FLAG_HIDE_PLAYER) != 0,
        "scene-theatre: entered world theatre"
    );
}

/// Schedules ordered restoration when a lease exits or tears down.
/// Returns `true` if live script-thread restoration is queued (caller should let the
/// script tick reopen the save gate strictly last), or `false` if restoration finished
/// immediately (e.g., theatre disabled or no live hooks installed).
pub fn on_lease_teardown(
    lease_id: Option<u64>,
    reason: TeardownReason,
    active_puppet_count: usize,
) -> bool {
    if !*xiaohu_core::mod_api::SCENE_THEATRE_ENABLED {
        return false;
    }
    let plan_opt = with_runtime(|rt| {
        let plan = rt.machine.begin_restore(lease_id, reason, active_puppet_count)?;
        rt.shown_ahead = false;
        rt.carry_hold_on_teardown(std::time::Instant::now());
        let mut needs_script_tick = false;
        for action in &plan {
            match *action {
                RestoreAction::RestoreAmbientActor {
                    stable_id,
                    actor_kind,
                    handle,
                } => {
                    rt.pending_restore_actors.push(FrozenActor {
                        stable_id,
                        actor_kind,
                        entity_ptr: 0,
                        handle,
                    });
                    needs_script_tick = true;
                }
                RestoreAction::RestorePlayer { handle } => {
                    rt.pending_restore_player = Some(handle);
                    needs_script_tick = true;
                }
                RestoreAction::RestoreParkedSuppressByte(b) => {
                    rt.pending_restore_parked_byte = Some(b);
                }
                RestoreAction::RestorePedBaseDensity(d) => {
                    rt.pending_restore_ped_density = Some(d);
                }
                RestoreAction::ReopenSaveGate { lease_id } => {
                    if needs_script_tick && reason != TeardownReason::TitleDetach {
                        rt.pending_reopen_save_gate = Some(lease_id);
                    }
                }
                _ => {}
            }
        }
        Some((plan.len(), needs_script_tick))
    });

    let Some((steps, needs_script_tick)) = plan_opt else {
        return false;
    };

    if reason == TeardownReason::TitleDetach {
        // Title is shutting down: disarm hooks & clear tables immediately.
        SCRIPT_PAUSE_ACTIVE.store(false, Ordering::Release);
        RESTORE_SCRIPTS_PENDING.store(false, Ordering::Release);
        SPAWN_SUPPRESS_ACTIVE.store(false, Ordering::Release);
        PAUSED_THREAD_COUNT.store(0, Ordering::Release);
        PAUSE_TABLE.with(|t| t.clear());
        with_runtime(|rt| {
            rt.pending_restore_actors.clear();
            rt.pending_restore_player = None;
            rt.pending_restore_parked_byte = None;
            rt.pending_restore_ped_density = None;
            rt.pending_reopen_save_gate = None;
        });
        return false;
    }

    if !needs_script_tick || !hooks_installed() {
        // Restore non-native memory state synchronously and disarm hooks now.
        let base = IMAGE_BASE.load(Ordering::Acquire);
        unsafe { apply_pending_memory_restores(base) };
        SPAWN_SUPPRESS_ACTIVE.store(false, Ordering::Release);
        if SCRIPT_PAUSE_ACTIVE.swap(false, Ordering::AcqRel) {
            RESTORE_SCRIPTS_PENDING.store(true, Ordering::Release);
        }
        tracing::info!(?reason, steps, "scene-theatre: disarmed world theatre");
        return false;
    }

    tracing::info!(
        ?reason,
        steps,
        "scene-theatre: queued ordered script-thread restoration"
    );
    true
}

unsafe fn apply_pending_memory_restores(base: usize) {
    // With the state held: the script tick writes these two as well (`suppress_spawns`), and
    // must not do it behind this.
    with_runtime(|rt| {
        let parked_byte = rt.pending_restore_parked_byte.take();
        let ped_density = rt.pending_restore_ped_density.take();
        if base == 0 {
            return;
        }
        if let Some(orig_b) = parked_byte {
            // SAFETY: verified retail 1.0.2.1 global parked-vehicle suppression byte `0xa210c78`.
            unsafe { ((base + PARKED_SUPPRESS_BYTE_RVA) as *mut u8).write_volatile(orig_b) };
        }
        if let Some(orig_d) = ped_density {
            // SAFETY: verified retail 1.0.2.1 persistent ped base density `0x6dd5870`.
            unsafe { ((base + PED_DENSITY_BASE_RVA) as *mut f32).write_volatile(orig_d) };
        }
    });
}

/// Holds the title's own traffic and people back, and keeps what was there before.
/// False if the scene ended meanwhile (the mod's thread may end it at any time):
/// then nothing is written, for nothing would put it back.
unsafe fn suppress_spawns(base: usize) -> bool {
    with_runtime(|rt| {
        if !rt.machine.wants_spawn_suppression() {
            return false;
        }
        let parked = (base + PARKED_SUPPRESS_BYTE_RVA) as *mut u8;
        let density = (base + PED_DENSITY_BASE_RVA) as *mut f32;
        // SAFETY: verified retail 1.0.2.1 globals.
        unsafe {
            if rt.machine.saved_parked_suppress.is_none() {
                rt.machine.record_parked_suppress_orig(parked.read_volatile());
            }
            parked.write_volatile(1);
            if rt.machine.saved_ped_density.is_none() {
                rt.machine.record_ped_density_orig(density.read_volatile());
            }
            density.write_volatile(0.0);
            ((base + PED_DENSITY_FRAME_RVA) as *mut f32).write_volatile(0.0);
        }
        true
    })
}

unsafe fn show_entity(base: usize, handle: natives::EntityHandle) {
    let exists = !natives::is_null_handle(handle)
        && unsafe {
            natives::call_native(base, natives::NATIVE_DOES_ENTITY_EXIST, &handle, 1)[0] != 0
        };
    if exists {
        unsafe {
            natives::call_native(
                base,
                natives::NATIVE_SET_ENTITY_VISIBLE,
                &[handle[0], handle[1], 1],
                0,
            );
        }
    }
}

unsafe fn restore_entity_visibility_and_freeze(base: usize, handle: natives::EntityHandle) {
    if natives::is_null_handle(handle) {
        return;
    }
    let exists = unsafe {
        natives::call_native(base, natives::NATIVE_DOES_ENTITY_EXIST, &handle, 1)[0] != 0
    };
    if !exists {
        return;
    }
    unsafe {
        natives::call_native(
            base,
            natives::NATIVE_SET_ENTITY_COLLISION,
            &[handle[0], handle[1], 1, 1, 0],
            0,
        );
        natives::call_native(
            base,
            natives::NATIVE_FREEZE_ENTITY_POSITION,
            &[handle[0], handle[1], 0],
            0,
        );
        natives::call_native(
            base,
            natives::NATIVE_SET_ENTITY_VISIBLE,
            &[handle[0], handle[1], 1],
            0,
        );
    }
}

unsafe fn show_prop(base: usize, handle: natives::EntityHandle, show: bool) {
    let exists = !natives::is_null_handle(handle)
        && unsafe {
            natives::call_native(base, natives::NATIVE_DOES_ENTITY_EXIST, &handle, 1)[0] != 0
        };
    if !exists {
        return;
    }
    let on = u64::from(show);
    unsafe {
        natives::call_native(
            base,
            natives::NATIVE_SET_ENTITY_VISIBLE,
            &[handle[0], handle[1], on],
            0,
        );
        natives::call_native(
            base,
            natives::NATIVE_SET_ENTITY_COLLISION,
            &[handle[0], handle[1], on, on, 0],
            0,
        );
    }
}

/// Hides the live object a replayed prop stands for, until the lease ends.
/// Needs `XIAOHU_EDITOR_SCENE_THEATRE=1`, which owns the giving back.
///
/// # Safety
/// Script thread, inside `GcMutatorGuard`.
pub unsafe fn hide_live_prop_twin(
    base: usize,
    model_hash: u64,
    near: [f32; 3],
    radius_m: f32,
    puppet_ptrs: &[usize],
) -> bool {
    if !*xiaohu_core::mod_api::SCENE_THEATRE_ENABLED {
        return false;
    }
    // Of two equal things side by side the second replayed one must find the second live one.
    let mut skip = puppet_ptrs.to_vec();
    with_runtime(|rt| skip.extend(rt.machine.frozen_ambient().iter().map(|a| a.entity_ptr)));
    let Some((stable_id, ent)) =
        (unsafe { crowd::find_live_prop(base, model_hash, near, radius_m, &skip) })
    else {
        return false;
    };
    let handle = unsafe {
        natives::entity_to_handle_readonly(base, ent)
            .or_else(|| natives::entity_to_handle_for_theatre(base, ent))
    };
    // What the map put up has no handle until it is asked for one: such a cone stayed in sight
    // beside its replayed double. It only goes out of sight; what it touches stays as it is.
    let (handle, actor_kind) = match handle {
        Some(h) => (h, ACTOR_PROP),
        None => match unsafe { natives::entity_to_handle_made(base, ent) } {
            Some(h) => {
                tracing::info!(stable_id, "scene-props: the living double had no handle; one is made");
                (h, HIDDEN_LOAD)
            }
            None => {
                tracing::info!(stable_id, "scene-props: the living double is there, but gets no handle");
                return false;
            }
        },
    };
    let recorded = with_runtime(|rt| {
        rt.machine.record_prop_twin_hidden(FrozenActor { stable_id, actor_kind, entity_ptr: ent, handle })
    });
    if recorded && actor_kind == ACTOR_PROP {
        unsafe { show_prop(base, handle, false) };
    } else if recorded {
        unsafe {
            natives::call_native(
                base,
                natives::NATIVE_SET_ENTITY_VISIBLE,
                &[handle[0], handle[1], 0],
                0,
            );
        }
    }
    recorded
}

/// The title keeps the luggage of a hidden car in sight: it hangs in the air. Out of sight
/// with it, until the scene ends.
unsafe fn hide_loads_of(
    base: usize,
    hidden: &[(u32, xiaohu_core::mod_api::SceneTransform)],
    puppet_ptrs: &[usize],
) {
    let mut loads = 0u32;
    for (stable_id, ent_ptr) in unsafe { crowd::live_loads_of(base, hidden, puppet_ptrs) } {
        let handle = unsafe {
            natives::entity_to_handle_readonly(base, ent_ptr)
                .or_else(|| natives::entity_to_handle_for_theatre(base, ent_ptr))
                .or_else(|| natives::entity_to_handle_made(base, ent_ptr))
        };
        let Some(handle) = handle.filter(|&h| !natives::is_null_handle(h)) else {
            continue;
        };
        if !with_runtime(|rt| rt.machine.record_load_hidden(stable_id, ent_ptr, handle)) {
            continue;
        }
        loads += 1;
        unsafe {
            natives::call_native(
                base,
                natives::NATIVE_SET_ENTITY_VISIBLE,
                &[handle[0], handle[1], 0],
                0,
            );
        }
    }
    if loads != 0 {
        tracing::info!(
            hidden = hidden.len(),
            loads,
            "scene-theatre: what rides on hidden cars and people is hidden with them"
        );
    }
}

unsafe fn isolate_entity_visibility_and_freeze(base: usize, handle: natives::EntityHandle) {
    if natives::is_null_handle(handle) {
        return;
    }
    unsafe {
        natives::call_native(
            base,
            natives::NATIVE_SET_ENTITY_VISIBLE,
            &[handle[0], handle[1], 0],
            0,
        );
        natives::call_native(
            base,
            natives::NATIVE_FREEZE_ENTITY_POSITION,
            &[handle[0], handle[1], 1],
            0,
        );
        natives::call_native(
            base,
            natives::NATIVE_SET_ENTITY_COLLISION,
            &[handle[0], handle[1], 0, 0, 0],
            0,
        );
    }
}

/// So far one that is hidden may stray before it counts as let loose.
const STANDS_WITHIN_M: f32 = 0.1;
static HIDDEN_AGAIN: AtomicU64 = AtomicU64::new(0);

/// Whether one that was hidden, and held where it stood, goes about again. The title gives some
/// their sight and their legs back during a scene; on 27 Dec 2026 two passers-by who were not in
/// the recording walked through a film so.
fn walked_on(
    stood: &mut std::collections::HashMap<u64, [f32; 3]>,
    stable_id: u64,
    now: [f32; 3],
) -> bool {
    let before = stood.entry(stable_id).or_insert(now);
    let gone = natives::dist3(*before, now) > STANDS_WITHIN_M;
    if gone {
        *before = now;
    }
    gone
}

/// Runs once per frame on the host's locked persistent script thread (inside `GcMutatorGuard`),
/// AFTER `puppets::SceneLeaseManager::tick_on_script_thread` has drained any pending puppet
/// deletions so step 1 (puppet delete) strictly precedes steps 2..7 (actor/player/spawn/script/save).
pub unsafe fn tick_on_script_thread(
    base: usize,
    world_ready: bool,
    player_ped: natives::EntityHandle,
    player_ped_ptr: usize,
    puppet_ptrs: &[usize],
    places: &[[f32; 3]],
    mut open_save_gate: impl FnMut(u64),
) {
    if !*xiaohu_core::mod_api::SCENE_THEATRE_ENABLED {
        return;
    }

    // 0. Behind a scene far away: seen again at once, let go once the ground is there. Not in a
    // world without the body that was hidden (a load ended the scene): nobody waits for ground
    // there, and the saves would stay shut and the streets empty meanwhile.
    let waits = with_runtime(|rt| {
        rt.active_hold_deadline(world_ready)
            .and(rt.pending_restore_player)
    });
    if let Some(body) = waits
        && unsafe { natives::call_native(base, natives::NATIVE_DOES_ENTITY_EXIST, &body, 1)[0] == 0 }
    {
        with_runtime(|rt| {
            rt.hold = None;
            rt.held_before = None;
        });
    }
    let held: Option<Vec<natives::EntityHandle>> = with_runtime(|rt| {
        let now = std::time::Instant::now();
        let wait_until = rt.active_hold_deadline(world_ready);
        if wait_until.is_none_or(|until| now >= until) {
            if rt.hold.is_some_and(|until| now >= until) {
                rt.hold = None;
            }
            if !world_ready && rt.held_before.is_some_and(|until| now >= until) {
                rt.held_before = None;
            }
            return None;
        }
        let first = !std::mem::replace(&mut rt.shown_ahead, true);
        let bodies = rt.pending_restore_actors.iter().map(|a| a.handle);
        Some(if first { bodies.chain(rt.pending_restore_player).collect() } else { Vec::new() })
    });
    if let Some(bodies) = held {
        for handle in bodies {
            unsafe { show_entity(base, handle) };
        }
        return;
    }

    // 1. Drain any pending ordered restoration (LIFO ambient -> player -> memory -> spawns -> scripts -> save gate).
    //    Always runs even if `world_ready` just dropped so teardown completes cleanly.
    let (actors_to_restore, player_to_restore, gate_to_reopen) = with_runtime(|rt| {
        let actors = std::mem::take(&mut rt.pending_restore_actors);
        let player = rt.pending_restore_player.take();
        let gate = rt.pending_reopen_save_gate.take();
        (actors, player, gate)
    });

    let did_restore = !actors_to_restore.is_empty()
        || player_to_restore.is_some()
        || gate_to_reopen.is_some();

    if did_restore {
        let restored_ambient = actors_to_restore.len();
        for actor in actors_to_restore {
            if actor.actor_kind == HIDDEN_LOAD {
                unsafe { show_entity(base, actor.handle) };
            } else if actor.actor_kind == ACTOR_PROP {
                // A street object was only hidden, never frozen: letting it go could
                // set something loose that the title holds still.
                unsafe { show_prop(base, actor.handle, true) };
            } else {
                unsafe { restore_entity_visibility_and_freeze(base, actor.handle) };
            }
        }
        if let Some(p_handle) = player_to_restore {
            unsafe { restore_entity_visibility_and_freeze(base, p_handle) };
        }
        unsafe { apply_pending_memory_restores(base) };
        with_runtime(|rt| {
            if !rt.machine.wants_spawn_suppression() {
                SPAWN_SUPPRESS_ACTIVE.store(false, Ordering::Release);
            }
            if !rt.machine.wants_script_pause() && SCRIPT_PAUSE_ACTIVE.swap(false, Ordering::AcqRel) {
                RESTORE_SCRIPTS_PENDING.store(true, Ordering::Release);
            }
        });
        if let Some(lease_id) = gate_to_reopen {
            open_save_gate(lease_id);
        }
        tracing::info!(
            restored_ambient,
            restored_player = player_to_restore.is_some(),
            reopened_save_gate = gate_to_reopen.unwrap_or(0),
            "scene-theatre: completed ordered script-thread restoration"
        );
    }

    // 2. Apply active theatre isolation controls ONLY while world is ready and a lease is active.
    if !world_ready {
        return;
    }
    let (
        active,
        wants_spawns,
        wants_player,
        wants_ambient,
        wants_clear,
        player_already_frozen,
    ) = with_runtime(|rt| {
        let m = &rt.machine;
        (
            m.is_active(),
            m.wants_spawn_suppression(),
            m.wants_player_hide(),
            m.wants_ambient_freeze(),
            m.wants_ambient_clear(),
            m.player_frozen.is_some(),
        )
    });

    if !active {
        return;
    }

    // 2a. Spawn suppression memory gates (`0xa210c78` + `0x6dd5870` + `0x6dd5880`).
    if wants_spawns && unsafe { suppress_spawns(base) } {
        // Also zero all 7 per-frame density natives every tick.
        let zero = u64::from(0.0f32.to_bits());
        unsafe {
            for rva in [
                natives::NATIVE_SET_VEHICLE_DENSITY,
                natives::NATIVE_SET_RANDOM_VEHICLE_DENSITY,
                natives::NATIVE_SET_AMBIENT_VEHICLE_DENSITY,
                natives::NATIVE_SET_PARKED_VEHICLE_DENSITY,
                natives::NATIVE_SET_PED_DENSITY_A,
                natives::NATIVE_SET_PED_DENSITY_B,
                natives::NATIVE_SET_PED_DENSITY_C,
            ] {
                natives::call_native(base, rva, &[zero], 0);
            }
        }
    }

    // 2b. Live local player isolation (hide + freeze + collision off).
    if wants_player && !player_already_frozen && !natives::is_null_handle(player_ped) {
        // Written down first: the mod's thread may end the scene at any time, and a player
        // hidden without a note would stay hidden.
        let recorded = with_runtime(|rt| {
            rt.machine.record_player_frozen(FrozenActor {
                stable_id: 0,
                actor_kind: ACTOR_PED,
                entity_ptr: player_ped_ptr,
                handle: player_ped,
            })
        });
        if recorded {
            unsafe { isolate_entity_visibility_and_freeze(base, player_ped) };
        }
    }

    // 2c. Optional CLEAR_AREA (`0x3e82f40`) if explicitly requested.
    if wants_clear && !natives::is_null_handle(player_ped) {
        let c_ret = unsafe {
            natives::call_native(
                base,
                natives::NATIVE_GET_ENTITY_COORDS,
                &[player_ped[0], player_ped[1], 1],
                2,
            )
        };
        let pos = natives::unpack_vec3(c_ret);
        if pos.iter().all(|v| v.is_finite()) {
            let p = natives::pack_vec3(pos);
            unsafe {
                natives::call_native(
                    base,
                    natives::NATIVE_CLEAR_AREA,
                    &[p[0], p[1], u64::from(AMBIENT_FREEZE_RADIUS_M.to_bits()), 1],
                    0,
                );
            }
            with_runtime(|rt| rt.machine.mark_ambient_cleared());
        }
    }

    // 2d. Hide & freeze nearby live ambient peds and vehicles (never puppets, never player).
    if wants_ambient && !natives::is_null_handle(player_ped) {
        let c_ret = unsafe {
            natives::call_native(
                base,
                natives::NATIVE_GET_ENTITY_COORDS,
                &[player_ped[0], player_ped[1], 1],
                2,
            )
        };
        let anchor = natives::unpack_vec3(c_ret);
        if anchor.iter().all(|v| v.is_finite()) {
            if places.iter().any(|&p| natives::dist3(p, anchor) > FAR_FROM_PLAYER_M) {
                with_runtime(|rt| rt.far = true);
            }
            let mut anchors = vec![anchor];
            anchors.extend_from_slice(places);
            let candidates = unsafe {
                snapshot::collect_nearby_ambient_entities(
                    base,
                    &anchors,
                    AMBIENT_FREEZE_RADIUS_M,
                    player_ped_ptr,
                    puppet_ptrs,
                    MAX_FROZEN_AMBIENT,
                )
            };
            let mut newly_hidden: Vec<(u32, xiaohu_core::mod_api::SceneTransform)> = Vec::new();
            // Nearly all of them are hidden already, tick for tick: looked up once for all.
            let known_ids: std::collections::HashMap<u64, natives::EntityHandle> =
                with_runtime(|rt| {
                    rt.machine.frozen_ambient().iter().map(|a| (a.stable_id, a.handle)).collect()
                });
            for (stable_id, kind, ent_ptr) in candidates {
                if let Some(&handle) = known_ids.get(&stable_id) {
                    let now = unsafe { crowd::entity_transform(ent_ptr) }.map(|t| t.pos);
                    if now.is_some_and(|now| with_runtime(|rt| walked_on(&mut rt.stood, stable_id, now))) {
                        unsafe { isolate_entity_visibility_and_freeze(base, handle) };
                        if HIDDEN_AGAIN.fetch_add(1, Ordering::Relaxed) == 0 {
                            tracing::info!(kind, "scene-theatre: one that was hidden walks on; hidden again");
                        }
                    }
                    continue;
                }
                let already = with_runtime(|rt| {
                    let known = rt.machine.frozen_ambient();
                    known.iter().any(|a| a.stable_id == stable_id)
                        || (rt.machine.actors_frozen() >= MAX_FROZEN_AMBIENT
                            && known.iter().all(|a| a.entity_ptr != ent_ptr))
                });
                if already {
                    continue;
                }
                // Prefer read-only handle lookup; only allocate a GUID for nearby ambient
                // actors being isolated during an active theatre lease.
                let handle_opt = unsafe {
                    natives::entity_to_handle_readonly(base, ent_ptr)
                        .or_else(|| natives::entity_to_handle_for_theatre(base, ent_ptr))
                };
                let Some(handle) = handle_opt else {
                    continue;
                };
                if handle == player_ped {
                    continue;
                }
                // Out of sight already, and by the title's own wish: they are in nobody's way, and at
                // the end we would show them and set them loose. Should a script show them meanwhile,
                // the next tick hides them.
                if unsafe { natives::a_script_hides(base, handle) } {
                    continue;
                }
                let recorded = with_runtime(|rt| {
                    rt.machine.record_ambient_frozen(FrozenActor {
                        stable_id,
                        actor_kind: kind,
                        entity_ptr: ent_ptr,
                        handle,
                    })
                });
                if recorded {
                    if let Some(place) = unsafe { crowd::entity_transform(ent_ptr) } {
                        with_runtime(|rt| rt.stood.insert(stable_id, place.pos));
                        newly_hidden.push((kind, place));
                    }
                    unsafe { isolate_entity_visibility_and_freeze(base, handle) };
                }
            }
            if *super::riders::THEATRE_LOADS && !newly_hidden.is_empty() {
                unsafe { hide_loads_of(base, &newly_hidden, puppet_ptrs) };
            }
        }
    }
}

/// Lets go the scripts that are held, at the title's next pass over them, whatever the scene
/// wants. False if none are.
pub fn let_scripts_run() -> bool {
    let held = SCRIPT_PAUSE_ACTIVE.swap(false, Ordering::AcqRel)
        || PAUSED_THREAD_COUNT.load(Ordering::Acquire) != 0;
    if held {
        RESTORE_SCRIPTS_PENDING.store(true, Ordering::Release);
    }
    held
}

/// Whether a script held for a scene that is over has not been let go yet.
fn scripts_wait() -> bool {
    !SCRIPT_PAUSE_ACTIVE.load(Ordering::Acquire)
        && (RESTORE_SCRIPTS_PENDING.load(Ordering::Acquire)
            || PAUSED_THREAD_COUNT.load(Ordering::Acquire) != 0)
}

/// Whether something a scene changed still waits for the script tick to put it back.
pub fn restore_pending() -> bool {
    *xiaohu_core::mod_api::SCENE_THEATRE_ENABLED
        && (scripts_wait() || with_runtime(|rt| {
            !rt.pending_restore_actors.is_empty()
                || rt.pending_restore_player.is_some()
                || rt.pending_restore_parked_byte.is_some()
                || rt.pending_restore_ped_density.is_some()
                || rt.pending_reopen_save_gate.is_some()
        }))
}

pub fn stats() -> TheatreStats {
    let (active, frozen_ambient_count, player_isolated) = with_runtime(|rt| {
        (
            rt.machine.is_active(),
            rt.machine.frozen_ambient().len() as u32,
            rt.machine.player_frozen().is_some(),
        )
    });
    TheatreStats {
        hooks_installed: hooks_installed(),
        script_pause_hook: SCRIPT_PAUSE_HOOK_OK.load(Ordering::Acquire),
        spawn_hooks: SPAWN_HOOKS_OK.load(Ordering::Acquire),
        active,
        script_pause_active: SCRIPT_PAUSE_ACTIVE.load(Ordering::Acquire),
        spawn_suppress_active: SPAWN_SUPPRESS_ACTIVE.load(Ordering::Acquire),
        paused_thread_count: PAUSED_THREAD_COUNT.load(Ordering::Acquire),
        paused_script_ticks: PAUSED_SCRIPT_TICKS.load(Ordering::Relaxed),
        script_pause_restores: SCRIPT_PAUSE_RESTORES.load(Ordering::Relaxed),
        traffic_spawns_suppressed: TRAFFIC_SUPPRESSED.load(Ordering::Relaxed),
        parked_spawns_suppressed: PARKED_SUPPRESSED.load(Ordering::Relaxed),
        frozen_ambient_count,
        player_isolated,
    }
}

pub fn reset_counters_for_probe() {
    PAUSED_SCRIPT_TICKS.store(0, Ordering::Relaxed);
    TRAFFIC_SUPPRESSED.store(0, Ordering::Relaxed);
    PARKED_SUPPRESSED.store(0, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use xiaohu_core::mod_api::ACTOR_VEHICLE;

    #[test]
    fn theatre_state_machine_enforces_single_lease_and_exempts_host_puppet_thread() {
        let mut tm = TheatreMachine::new();
        assert_eq!(tm.phase(), TheatrePhase::Idle);
        assert!(!tm.enter(0, THEATRE_FLAG_PAUSE_SCRIPTS));

        let flags = THEATRE_FLAG_PAUSE_SCRIPTS
            | THEATRE_FLAG_SUPPRESS_SPAWNS
            | THEATRE_FLAG_HIDE_PLAYER
            | THEATRE_FLAG_FREEZE_AMBIENT;
        assert!(tm.enter(7, flags));
        assert_eq!(tm.phase(), TheatrePhase::Active);
        assert_eq!(tm.lease_id(), 7);
        assert_eq!(tm.flags(), flags);
        assert!(tm.wants_script_pause());
        assert!(tm.wants_spawn_suppression());
        assert!(tm.wants_player_hide());
        assert!(tm.wants_ambient_freeze());

        // Second concurrent enter refused while active.
        assert!(!tm.enter(8, flags));

        // Set host puppet thread; pausing it is strictly refused, other threads are recorded once.
        tm.set_owner_thread(0x1000_0000);
        assert_eq!(tm.owner_thread(), 0x1000_0000);
        assert!(!tm.plan_pause_thread(0x1000_0000, 0));
        assert!(tm.plan_pause_thread(0x2000_0000, 0));
        assert!(tm.plan_pause_thread(0x2000_0000, 1)); // idempotent; keeps original byte 0
        assert!(tm.plan_pause_thread(0x3000_0000, 1));
        assert_eq!(
            tm.saved_threads(),
            &[
                SavedThreadFlag {
                    thread_ptr: 0x2000_0000,
                    orig_hard_pause: 0,
                },
                SavedThreadFlag {
                    thread_ptr: 0x3000_0000,
                    orig_hard_pause: 1,
                },
            ]
        );

        // Wrong lease id cannot trigger restore.
        assert!(tm.begin_restore(Some(99), TeardownReason::SceneExit, 2).is_none());
        assert_eq!(tm.phase(), TheatrePhase::Active);
    }

    #[test]
    fn theatre_restore_ordering_is_exact_and_reopens_save_gate_strictly_last() {
        let mut tm = TheatreMachine::new();
        let flags = THEATRE_FLAG_PAUSE_SCRIPTS
            | THEATRE_FLAG_SUPPRESS_SPAWNS
            | THEATRE_FLAG_HIDE_PLAYER
            | THEATRE_FLAG_FREEZE_AMBIENT;
        assert!(tm.enter(42, flags));
        tm.set_owner_thread(0x1000);

        // Record original globals (only first capture sticks).
        assert!(tm.record_parked_suppress_orig(0));
        assert!(!tm.record_parked_suppress_orig(1));
        assert!(tm.record_ped_density_orig(1.0));
        assert!(!tm.record_ped_density_orig(0.25));

        // Pause two game threads.
        assert!(tm.plan_pause_thread(0x2000, 0));
        assert!(tm.plan_pause_thread(0x3000, 1));

        // Hide player and two ambient actors (duplicate rejected).
        assert!(tm.record_player_frozen(FrozenActor {
            stable_id: 1,
            actor_kind: ACTOR_PED,
            entity_ptr: 0xAAAA,
            handle: [0x11, 0x22],
        }));
        assert!(tm.record_ambient_frozen(FrozenActor {
            stable_id: 100,
            actor_kind: ACTOR_PED,
            entity_ptr: 0xBBBB,
            handle: [0x33, 0x44],
        }));
        assert!(!tm.record_ambient_frozen(FrozenActor {
            stable_id: 100,
            actor_kind: ACTOR_PED,
            entity_ptr: 0xBBBB,
            handle: [0x33, 0x44],
        }));
        assert!(tm.record_ambient_frozen(FrozenActor {
            stable_id: 200,
            actor_kind: ACTOR_VEHICLE,
            entity_ptr: 0xCCCC,
            handle: [0x55, 0x66],
        }));
        // The vehicle left the world, and another one came to its address.
        assert!(tm.record_ambient_frozen(FrozenActor {
            stable_id: 201,
            actor_kind: ACTOR_VEHICLE,
            entity_ptr: 0xCCCC,
            handle: [0x77, 0x88],
        }));
        assert_eq!(tm.frozen_ambient().len(), 2);
        assert!(!tm.frozen_ambient().iter().any(|a| a.stable_id == 200));
        tm.mark_weather_overridden();
        tm.mark_clock_paused();

        let plan = tm
            .begin_restore(Some(42), TeardownReason::SceneExit, 3)
            .expect("restore plan");
        assert_eq!(tm.phase(), TheatrePhase::Idle);
        assert_eq!(tm.last_reason(), Some(TeardownReason::SceneExit));

        // Exact 7-stage restore order:
        // 1. DeletePuppets
        // 2. RestoreAmbientActor (LIFO: 200 then 100)
        // 3. RestorePlayer
        // 4. RestoreWeather, RestoreClock
        // 5. RestoreParkedSuppressByte(0), RestorePedBaseDensity(1.0), ResumeSpawnFunnels
        // 6. RestoreScriptThread (LIFO: 0x3000 orig=1 then 0x2000 orig=0), ResumeScripts
        // 7. ReopenSaveGate(42) -- strictly last!
        assert_eq!(
            plan,
            vec![
                RestoreAction::DeletePuppets { count: 3 },
                RestoreAction::RestoreAmbientActor {
                    stable_id: 201,
                    actor_kind: ACTOR_VEHICLE,
                    handle: [0x77, 0x88],
                },
                RestoreAction::RestoreAmbientActor {
                    stable_id: 100,
                    actor_kind: ACTOR_PED,
                    handle: [0x33, 0x44],
                },
                RestoreAction::RestorePlayer {
                    handle: [0x11, 0x22],
                },
                RestoreAction::RestoreWeather,
                RestoreAction::RestoreClock,
                RestoreAction::RestoreParkedSuppressByte(0),
                RestoreAction::RestorePedBaseDensity(1.0),
                RestoreAction::ResumeSpawnFunnels,
                RestoreAction::RestoreScriptThread {
                    thread_ptr: 0x3000,
                    orig_hard_pause: 1,
                },
                RestoreAction::RestoreScriptThread {
                    thread_ptr: 0x2000,
                    orig_hard_pause: 0,
                },
                RestoreAction::ResumeScripts,
                RestoreAction::ReopenSaveGate { lease_id: 42 },
            ]
        );
    }

    #[test]
    fn theatre_teardown_works_for_unload_epoch_loss_and_detach_and_allows_reentry() {
        let mut tm = TheatreMachine::new();
        for (i, reason) in [
            TeardownReason::ModUnloadOrFault,
            TeardownReason::EpochLoss,
            TeardownReason::TitleDetach,
        ]
        .into_iter()
        .enumerate()
        {
            let id = (i as u64) + 10;
            assert!(tm.enter(id, THEATRE_FLAG_PAUSE_SCRIPTS | THEATRE_FLAG_ZERO_DENSITY));
            tm.set_owner_thread(0x100);
            assert!(tm.plan_pause_thread(0x200, 0));
            let plan = tm.begin_restore(None, reason, 1).expect("plan");
            assert_eq!(plan.first(), Some(&RestoreAction::DeletePuppets { count: 1 }));
            assert_eq!(plan.last(), Some(&RestoreAction::ReopenSaveGate { lease_id: id }));
            assert_eq!(tm.phase(), TheatrePhase::Idle);
            assert_eq!(tm.last_reason(), Some(reason));
            assert!(tm.saved_threads().is_empty());
        }
    }

    #[test]
    fn theatre_respects_capacity_bounds_on_threads_and_ambient_actors() {
        let mut tm = TheatreMachine::new();
        assert!(tm.enter(
            1,
            THEATRE_FLAG_PAUSE_SCRIPTS | THEATRE_FLAG_FREEZE_AMBIENT
        ));
        tm.set_owner_thread(0x10);
        for i in 0..MAX_SAVED_THREADS {
            assert!(tm.plan_pause_thread(0x1000 + i * 8, 0));
        }
        assert!(!tm.plan_pause_thread(0x9999_0000, 0));

        for i in 0..MAX_FROZEN_AMBIENT {
            assert!(tm.record_ambient_frozen(FrozenActor {
                stable_id: (i as u64) + 1,
                actor_kind: ACTOR_PED,
                entity_ptr: 0x5000 + i * 0x100,
                handle: [i as u64 + 1, 1],
            }));
        }
        assert!(!tm.record_ambient_frozen(FrozenActor {
            stable_id: 9999,
            actor_kind: ACTOR_PED,
            entity_ptr: 0x9999_0000,
            handle: [9999, 1],
        }));
    }

    #[test]
    fn who_walks_on_is_noticed_at_every_step_and_who_stands_is_not() {
        let mut stood = std::collections::HashMap::new();
        assert!(!walked_on(&mut stood, 7, [1.0, 2.0, 3.0]), "seen for the first time");
        assert!(!walked_on(&mut stood, 7, [1.05, 2.0, 3.0]));
        assert!(walked_on(&mut stood, 7, [1.15, 2.0, 3.0]));
        assert!(!walked_on(&mut stood, 7, [1.2, 2.0, 3.0]), "held again there");
        assert!(walked_on(&mut stood, 7, [1.4, 2.0, 3.0]));
        assert!(!walked_on(&mut stood, 8, [9.0, 9.0, 9.0]), "another one");
    }

    #[test]
    fn loads_take_no_cars_place_and_come_back() {
        let mut tm = TheatreMachine::new();
        assert!(!tm.record_load_hidden(1, 0x10, [1, 1]), "no lease, no hiding");
        assert!(tm.enter(1, THEATRE_FLAG_FREEZE_AMBIENT));
        for n in 0..MAX_HIDDEN_LOADS {
            assert!(tm.record_load_hidden(n as u64 + 1, 0x10_0000 + n * 0x110, [n as u64 + 1, 7]));
        }
        assert!(!tm.record_load_hidden(1, 0x10_0000, [1, 7]));
        assert!(!tm.record_load_hidden(9999, 0x20, [9999, 7]));
        let car = FrozenActor {
            stable_id: 0x2_0000_0000_0001,
            actor_kind: ACTOR_VEHICLE,
            entity_ptr: 0x5000,
            handle: [5, 5],
        };
        assert!(tm.record_ambient_frozen(car), "a full list of loads keeps no car in sight");
        let plan = tm
            .begin_restore(Some(1), TeardownReason::SceneExit, 0)
            .unwrap();
        let back = |kind: u32| {
            plan.iter()
                .filter(|a| {
                    matches!(a, RestoreAction::RestoreAmbientActor { actor_kind, .. } if *actor_kind == kind)
                })
                .count()
        };
        assert_eq!((back(HIDDEN_LOAD), back(ACTOR_VEHICLE)), (MAX_HIDDEN_LOADS, 1));
    }

    #[test]
    fn a_double_that_only_went_out_of_sight_comes_back_as_such() {
        let mut m = TheatreMachine::new();
        assert!(m.enter(7, THEATRE_FLAG_PAUSE_SCRIPTS));
        let cone = FrozenActor { stable_id: 9, actor_kind: HIDDEN_LOAD, entity_ptr: 0x9000, handle: [9, 9] };
        assert!(m.record_prop_twin_hidden(cone) && !m.record_prop_twin_hidden(cone));
        assert_eq!(m.frozen_ambient(), &[cone]);
        assert_eq!(m.actors_frozen(), 0, "it takes no car's place");
    }

    #[test]
    fn prop_twins_are_recorded_without_the_ambient_flag_and_come_back() {
        let twin = |n: usize| FrozenActor {
            stable_id: 0x3_0000_0000_0000 + n as u64,
            actor_kind: ACTOR_PROP,
            entity_ptr: 0x10_0000 + n * 0x110,
            handle: [n as u64 + 1, 7],
        };
        let mut tm = TheatreMachine::new();
        assert!(!tm.record_prop_twin_hidden(twin(0)), "no lease, no hiding");
        assert!(tm.enter(5, 0));
        assert!(tm.record_prop_twin_hidden(twin(0)));
        assert!(!tm.record_prop_twin_hidden(twin(0)));
        for n in 1..MAX_FROZEN_AMBIENT + MAX_HIDDEN_PROP_TWINS {
            assert!(tm.record_prop_twin_hidden(twin(n)));
        }
        assert!(!tm.record_prop_twin_hidden(twin(9999)));
        assert_eq!(
            tm.frozen_ambient().len(),
            MAX_FROZEN_AMBIENT + MAX_HIDDEN_PROP_TWINS
        );
    }

    #[test]
    fn ground_hold_survives_back_to_back_scene_without_full_refreeze_or_world_ready() {
        let t0 = std::time::Instant::now();
        let mut rt = LiveTheatreRuntime::new();
        rt.far = true;
        rt.carry_hold_on_teardown(t0);
        let deadline = rt.hold.expect("far teardown sets 3 s ground hold");
        assert_eq!(deadline, t0 + GROUND_COMES_BACK);

        // Scene 2 enters without HIDE_PLAYER: hold stays active so Step 1 cannot unfreeze early.
        rt.handoff_hold_on_enter(THEATRE_FLAG_FREEZE_AMBIENT);
        assert_eq!(rt.hold, Some(deadline));
        assert_eq!(rt.active_hold_deadline(true), Some(deadline));
        // If Scene 2 exits before the hold expires, the remaining hold is preserved.
        rt.carry_hold_on_teardown(t0 + std::time::Duration::from_secs(1));
        assert_eq!(rt.hold, Some(deadline));

        // Scene 3 enters with both HIDE_PLAYER and FREEZE_AMBIENT: moves hold to held_before.
        rt.handoff_hold_on_enter(THEATRE_FLAG_HIDE_PLAYER | THEATRE_FLAG_FREEZE_AMBIENT);
        assert_eq!(rt.hold, None);
        assert_eq!(rt.held_before, Some(deadline));
        // With world_ready=true, Step 1 + Step 2 re-freeze in the same tick.
        assert_eq!(rt.active_hold_deadline(true), None);
        // With world_ready=false, Step 2 would be skipped so Step 0 keeps waiting until deadline.
        assert_eq!(rt.active_hold_deadline(false), Some(deadline));
        // Early teardown carries the unexpired hold back into rt.hold.
        rt.carry_hold_on_teardown(t0 + std::time::Duration::from_secs(2));
        assert_eq!(rt.hold, Some(deadline));
        // After the hold expires, teardown drops it.
        rt.carry_hold_on_teardown(t0 + GROUND_COMES_BACK + std::time::Duration::from_millis(1));
        assert_eq!(rt.hold, None);
    }
}
