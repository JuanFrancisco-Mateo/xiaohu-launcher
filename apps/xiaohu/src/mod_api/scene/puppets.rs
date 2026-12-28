//! Host-owned scene lease and async puppet manager.
//!
//! Pure state management (`SceneLeaseManager`) is separated from title native
//! execution (`tick_puppets`) so lease lifetime, capacity bounds, frame staging,
//! and teardown on `scene_exit`, mod fault/unregister, or epoch loss are fully
//! unit-testable without running the game.

use xiaohu_core::mod_api::{
    ACTOR_PED, ACTOR_PROP, ACTOR_VEHICLE, APPEAR_FLAG_HAS_PAINT, BoneQts, EntityAppearance,
    PUPPET_DESC_APPLY_OUTFIT, PUPPET_DESC_CLONE_PLAYER, PUPPET_DESC_HIDE_LIVE_TWIN, PUPPET_POSE_WHEEL_RATES,
    PUPPET_POSE_WHEELS, PuppetDesc, PuppetPose, SCENE_THEATRE_ENABLED, SceneTransform,
    THEATRE_FLAG_HIDE_PLAYER, THEATRE_FLAG_ZERO_DENSITY, VehiclePaintExt,
};

use super::{
    anims, appearance, clip_play, far_walk, hair_time, look, natives, paint, paint_diff, pose, pose_dump, promise_hook, props,
    riders, save_gate, snapshot, theatre,
};

pub const MAX_PUPPETS_PER_LEASE: usize = 128;
/// The staged frame the script tick put into the world last (`xiaohu_scene_shown_serial_v1`).
pub static SHOWN_SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Ticks to keep `SET_ENTITY_INVINCIBLE(0)` after queuing a deferred
/// `SET_VEHICLE_TYRE_BURST` (`0x2e5b80 -> 0x24f73a0`) before re-arming invincibility.
pub const TYRE_BURST_INVINCIBLE_REARM_TICKS: u8 = 3;
const MODEL_LOAD_TIMEOUT_FRAMES: u32 = 180;
const PROMISE_TIMEOUT_FRAMES: u32 = 240;
/// The seats a clip may put somebody on: any free one, the driver's, and what the longest bus has.
const SEATS: std::ops::RangeInclusive<i32> = -2..=31;
/// An actor that was asked for and is no longer wanted: the title cannot be told, so it is waited
/// for this many ticks and deleted as it appears. The saves stay shut for the first of them only:
/// nearly all come by then, and one more person or car in the street is in no save.
const LATE_ACTOR_TICKS: u32 = 900;
const LATE_ACTOR_SHUTS_SAVES_TICKS: u32 = 120;
/// A scene nobody has given a frame for so long is one its mod has lost: while it is on the player
/// is held and hidden and the game saves nothing. (A paused clip is given in every picture. In a
/// film a clip without a scene of its own gives none, for as long as it takes to write that clip:
/// ten minutes of it can take half an hour.)
const FORGOTTEN_AFTER: std::time::Duration = std::time::Duration::from_secs(3600);
/// More than this between two ticks is not counted: the title, or the whole PC, stood meanwhile.
const FORGOTTEN_STEP: std::time::Duration = std::time::Duration::from_millis(500);

/// Advances a puppet's deferred invincibility re-arm countdown by one script tick.
/// Returns `true` on the tick the countdown transitions `1 -> 0` (caller re-arms
/// `SET_ENTITY_INVINCIBLE(handle, 1)`).
#[inline]
pub fn tick_rearm_invincible(counter: &mut u8) -> bool {
    if *counter == 0 {
        return false;
    }
    *counter -= 1;
    *counter == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PuppetSpawnKind {
    ClonePlayerPed,
    CreatePed { model_hash: u64 },
    CreateVehicle { model_hash: u64 },
    CreateObject { model_hash: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PuppetPhase {
    QueuedModelLoad {
        requested: bool,
        frames_waited: u32,
    },
    QueuedSpawn,
    WaitingPromise {
        promise_ptr: usize,
        gc_root: i32,
        capture_ticket: u64,
        frames_waited: u32,
    },
    WaitingVehicleHandleReq {
        req_id: i32,
        frames_waited: u32,
    },
    Ready {
        handle: natives::EntityHandle,
        entity_ptr: usize,
        inert_applied: bool,
        outfit_applied: bool,
        visible: bool,
        seated_parent: u64,
        seated_slot: i32,
        captured_via_hook: bool,
    },
    Failed,
}

#[derive(Clone, Copy, Debug)]
pub struct PuppetRecord {
    pub puppet_id: u64,
    pub actor_kind: u32,
    pub spawn_kind: PuppetSpawnKind,
    pub outfit_or_flags: u32,
    pub desc_flags: u32,
    pub initial: SceneTransform,
    pub requested_model: Option<u64>,
    pub pending_appearance: Option<EntityAppearance>,
    pub applied_appearance: Option<EntityAppearance>,
    pub pending_paint: Option<VehiclePaintExt>,
    pub applied_paint: Option<VehiclePaintExt>,
    pub rearm_invincible_ticks: u8,
    /// How often the title took it away and it was made anew.
    pub made_anew: u8,
    pub prop: props::PropState,
    /// Where a person with recorded joints was put last, while nothing else moves it.
    pub last_root: Option<SceneTransform>,
    /// Something of the title moved this vehicle back: it is teleported from then on.
    pub pulled_back: bool,
    /// Of a vehicle: how its wheels stand.
    pub wheels: super::wheel_play::Motion,
    /// Of a vehicle: what its lights were asked for.
    pub lights: super::car_lights::Asked,
    /// Of a person without recorded joints: how it walks.
    pub walker: super::far_walk::Walker,
    /// Script ticks the player's copy is there, up to `LOOK_AFTER_TICKS`.
    pub look_ticks: u8,
    pub phase: PuppetPhase,
}

/// What the title still owes of an actor nobody wants any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LateActor {
    /// Nothing: the handle is known, or nothing was asked for.
    None,
    Promise { promise_ptr: usize },
    VehicleRequest { req_id: i32 },
}

#[derive(Clone, Copy, Debug)]
pub struct PendingDestroy {
    pub puppet_id: u64,
    pub actor_kind: u32,
    pub handle: natives::EntityHandle,
    pub gc_root: i32,
    pub capture_ticket: u64,
    pub requested_model: Option<u64>,
    pub late: LateActor,
    pub ticks_waited: u32,
}

/// So long the player's copy stands before its look is built once more: the title puts its
/// clothes on over some frames.
const LOOK_AFTER_TICKS: u8 = 20;

/// The title takes some of our vehicles away again (seen with those that have no wheels, one
/// to eighty seconds after they came). More often than this it is left at that.
const MADE_ANEW_AT_MOST: u8 = 8;

impl PuppetRecord {
    /// The title has deleted it: a vehicle is made once more, where it stood last and as it
    /// looked. `false`: it stays away.
    fn make_anew(&mut self) -> bool {
        if self.actor_kind != ACTOR_VEHICLE || self.made_anew >= MADE_ANEW_AT_MOST {
            return false;
        }
        self.made_anew += 1;
        self.pending_appearance = self.pending_appearance.or(self.applied_appearance.take());
        self.pending_paint = self.pending_paint.or(self.applied_paint.take());
        self.rearm_invincible_ticks = 0;
        self.last_root = None;
        self.pulled_back = false;
        self.walker = super::far_walk::Walker::default();
        self.phase = PuppetPhase::QueuedModelLoad {
            requested: false,
            frames_waited: 0,
        };
        true
    }
}

impl PendingDestroy {
    /// What is left to do for `puppet`, if anything.
    fn of(puppet: &PuppetRecord) -> Option<Self> {
        let (handle, gc_root, capture_ticket, late) = match puppet.phase {
            PuppetPhase::Ready { handle, .. } => (handle, -1, 0, LateActor::None),
            PuppetPhase::WaitingPromise {
                promise_ptr,
                gc_root,
                capture_ticket,
                ..
            } => ([0, 0], gc_root, capture_ticket, LateActor::Promise { promise_ptr }),
            PuppetPhase::WaitingVehicleHandleReq { req_id, .. } => {
                ([0, 0], -1, 0, LateActor::VehicleRequest { req_id })
            }
            PuppetPhase::QueuedModelLoad { .. }
            | PuppetPhase::QueuedSpawn
            | PuppetPhase::Failed => ([0, 0], -1, 0, LateActor::None),
        };
        (!natives::is_null_handle(handle)
            || late != LateActor::None
            || puppet.requested_model.is_some())
        .then_some(Self {
            puppet_id: puppet.puppet_id,
            actor_kind: puppet.actor_kind,
            handle,
            gc_root,
            capture_ticket,
            requested_model: puppet.requested_model,
            late,
            ticks_waited: 0,
        })
    }

    /// The world it was asked for is gone, and the scripts' memory with it: the promise is no
    /// longer looked at, nor its root let go, which may be somebody else's by now.
    fn forget_promise(&mut self) {
        if self.late != LateActor::None {
            promise_hook::cancel(self.capture_ticket);
            (self.capture_ticket, self.gc_root, self.late) = (0, -1, LateActor::None);
        }
    }

    /// Looks for the actor the title still owes. `true`: it is here (its handle is set), or it
    /// will not come. On the script thread.
    unsafe fn arrived(&mut self, base: usize) -> bool {
        self.ticks_waited = self.ticks_waited.saturating_add(1);
        let late = self.ticks_waited >= LATE_ACTOR_TICKS;
        match self.late {
            LateActor::None => return true,
            LateActor::Promise { promise_ptr } => {
                let live = unsafe { natives::resolve_gc_root(base, self.gc_root) };
                if let Some(cap) = promise_hook::take_captured(self.capture_ticket, live) {
                    self.handle = cap.handle;
                    self.capture_ticket = 0;
                    self.late = LateActor::None;
                    return true;
                }
                let promise = live.unwrap_or(promise_ptr);
                self.late = LateActor::Promise { promise_ptr: promise };
                // Without a live root there is no telling where the promise is now.
                let state = match live {
                    Some(p) => unsafe { natives::read_u8(p + natives::PROMISE_STATE_OFF) },
                    None => 0,
                };
                if state == natives::PROMISE_STATE_COMPLETE {
                    self.handle = unsafe {
                        [natives::read_u64(promise + 0x28), natives::read_u64(promise + 0x30)]
                    };
                    return true;
                }
                if state == natives::PROMISE_STATE_CANCELLED || state == natives::PROMISE_STATE_FAILED {
                    return true;
                }
            }
            LateActor::VehicleRequest { req_id } => {
                let req = [req_id as i64 as u64];
                let there = unsafe {
                    natives::call_native(base, natives::NATIVE_DOES_VEH_OBJ_REQUEST_EXIST, &req, 1)[0]
                };
                if there == 0 {
                    return true;
                }
                let r = unsafe {
                    natives::call_native(base, natives::NATIVE_GET_VEHICLE_FROM_REQUEST, &req, 2)
                };
                if !natives::is_null_handle([r[0], r[1]]) {
                    self.handle = [r[0], r[1]];
                    return true;
                }
            }
        }
        if late {
            tracing::warn!(
                puppet_id = self.puppet_id,
                kind = self.actor_kind,
                "scene-puppets: an actor that was asked for never came; no longer waited for"
            );
        }
        late
    }
}

#[derive(Clone, Debug)]
pub struct StagedPuppetPose {
    pub puppet_id: u64,
    pub visible: bool,
    pub transform: SceneTransform,
    pub parent_puppet_id: u64,
    pub seat_or_slot: i32,
    pub pose_flags: u32,
    /// Since when it has been this pose.
    pub stands_since: hair_time::Since,
    pub bones: Vec<BoneQts>,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct StagedFrame {
    pub sample_serial: u64,
    pub poses: Vec<StagedPuppetPose>,
    pub calendar: Option<[i32; 8]>,
    pub weather: Option<(u32, u32, f32)>,
}

#[derive(Clone, Debug)]
pub struct ActiveLease {
    pub lease_id: u64,
    pub session_epoch: u64,
    pub owner_module: usize,
    pub theatre_flags: u32,
    /// The player's own body, once the scene has hidden and held it.
    pub player_hidden: Option<natives::EntityHandle>,
    /// What ruled the weather once the scene had set it last (`snapshot::read_weather_rule`).
    pub written_weather: Option<[u32; 3]>,
    pub saved_weather: snapshot::WeatherHold,
    pub clock_paused: bool,
    pub calendar_overridden: bool,
    /// The clock as the scene wrote it last.
    pub written_calendar: Option<[i32; 8]>,
    pub saved_calendar: Option<[i32; 8]>,
    pub saved_clock_paused: Option<bool>,
    pub puppets: Vec<PuppetRecord>,
    pub staged: Option<StagedFrame>,
    /// How long its mod has given it no frame.
    pub without_frame: std::time::Duration,
    /// The scene's own time, counted on frame by frame, where the mod tells it.
    pub scene_s: Option<f64>,
    /// When the last script tick was.
    pub ticked: Option<std::time::Instant>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CleanupFlags {
    pub restore_player: Option<natives::EntityHandle>,
    /// What the scene set, and the weather before it.
    pub restore_weather: Option<([u32; 3], snapshot::WeatherHold)>,
    pub restore_clock_paused: Option<bool>,
    pub restore_calendar: Option<[i32; 8]>,
    /// What the scene wrote; the clock is put back only while it still is this one.
    pub written_calendar: Option<[i32; 8]>,
}

/// Core lease + puppet state machine (host-owned).
#[derive(Debug, Default)]
pub struct SceneLeaseManager {
    next_lease_id: u64,
    next_puppet_id: u64,
    active: Option<ActiveLease>,
    pending_destroy: Vec<PendingDestroy>,
    pending_cleanup: CleanupFlags,
    /// The title's own animations on people of the running scene.
    pub anims: anims::AnimBook,
    /// Title-driven clip/locomotion playback (`XIAOHU_EDITOR_POSE_BY_CLIP`, off by default).
    pub clip_play: clip_play::ClipPlayer,
}

impl SceneLeaseManager {
    pub fn new() -> Self {
        Self {
            next_lease_id: 1,
            next_puppet_id: 1,
            active: None,
            pending_destroy: Vec::with_capacity(MAX_PUPPETS_PER_LEASE),
            pending_cleanup: CleanupFlags::default(),
            anims: anims::AnimBook::default(),
            clip_play: clip_play::ClipPlayer::default(),
        }
    }

    #[cfg(test)]
    pub fn active_lease(&self) -> Option<&ActiveLease> {
        self.active.as_ref()
    }

    #[cfg(test)]
    pub fn active_lease_mut(&mut self) -> Option<&mut ActiveLease> {
        self.active.as_mut()
    }

    #[cfg(test)]
    pub fn pending_cleanup(&self) -> CleanupFlags {
        self.pending_cleanup
    }

    pub fn pending_destroy_len(&self) -> usize {
        self.pending_destroy.len()
    }

    pub fn has_lease(&self) -> bool {
        self.active.is_some()
    }

    /// At a script tick `gap` after the last one: whether the scene is one its mod has lost.
    pub fn is_forgotten(&mut self, gap: std::time::Duration) -> bool {
        self.active.as_mut().is_some_and(|lease| {
            lease.without_frame += gap.min(FORGOTTEN_STEP);
            lease.without_frame >= FORGOTTEN_AFTER
        })
    }

    /// Nothing of any scene is left in the world: no lease, no actor of ours or on its way to us
    /// (but for one that is long overdue), and clock, weather and player are as they were.
    pub fn world_is_put_right(&self) -> bool {
        self.active.is_none()
            && self.pending_destroy.iter().all(|d| {
                d.late != LateActor::None && d.ticks_waited >= LATE_ACTOR_SHUTS_SAVES_TICKS
            })
            && self.pending_cleanup == CleanupFlags::default()
    }

    pub fn active_puppet_count(&self) -> usize {
        self.active.as_ref().map_or(0, |l| l.puppets.len())
    }

    /// Allocates and activates a new scene lease after validating epoch & save gate.
    pub fn enter_lease<F>(
        &mut self,
        expected_epoch: u64,
        current_epoch: u64,
        theatre_flags: u32,
        owner_module: usize,
        close_save_gate: F,
    ) -> Option<u64>
    where
        F: FnOnce(u64) -> Result<(), save_gate::GateRefusal>,
    {
        if expected_epoch == 0 || current_epoch == 0 || expected_epoch != current_epoch {
            return None;
        }
        if self.active.is_some() {
            return None;
        }
        let lease_id = self.next_lease_id.max(1);
        if close_save_gate(lease_id).is_err() {
            return None;
        }
        self.next_lease_id = lease_id.wrapping_add(1).max(1);
        pose::next_clothes_try();
        self.active = Some(ActiveLease {
            lease_id,
            session_epoch: expected_epoch,
            owner_module,
            theatre_flags,
            player_hidden: None,
            written_weather: None,
            saved_weather: snapshot::WeatherHold::default(),
            clock_paused: false,
            calendar_overridden: false,
            written_calendar: None,
            saved_calendar: None,
            saved_clock_paused: None,
            puppets: Vec::with_capacity(16),
            staged: None,
            without_frame: std::time::Duration::ZERO,
            scene_s: None,
            ticked: None,
        });
        Some(lease_id)
    }

    /// Records the exact pre-lease game clock (`CALENDAR_RVA`) and `PAUSE_CLOCK` state
    /// (`CLOCK_PAUSED_RVA`) captured at the moment `lease_id` began. Only writes once so
    /// subsequent calls cannot overwrite the lease-start timestamp.
    ///
    /// Right after another scene the clock may still be that scene's: then the one that waits to
    /// be put back is the player's.
    pub fn record_initial_clock(&mut self, lease_id: u64, calendar: [i32; 8], clock_paused: bool) {
        let calendar = self.pending_cleanup.restore_calendar.unwrap_or(calendar);
        let clock_paused = self.pending_cleanup.restore_clock_paused.unwrap_or(clock_paused);
        if let Some(lease) = self.active.as_mut().filter(|l| l.lease_id == lease_id) {
            if lease.saved_calendar.is_none() {
                lease.saved_calendar = Some(calendar);
            }
            if lease.saved_clock_paused.is_none() {
                lease.saved_clock_paused = Some(clock_paused);
            }
        }
    }

    /// Exits `lease_id`, moving all puppets into the teardown queue. `open_save_gate` is told the
    /// lease; the saves may open only once [`Self::world_is_put_right`].
    pub fn exit_lease<F>(&mut self, lease_id: u64, open_save_gate: F) -> bool
    where
        F: FnOnce(u64),
    {
        let Some(lease) = self.active.as_ref() else {
            return false;
        };
        if lease.lease_id != lease_id {
            return false;
        }
        self.teardown_active(open_save_gate);
        true
    }

    /// Tears down the active lease if owned by `owner_module` (mod fault or unregister).
    pub fn teardown_for_owner<F>(&mut self, owner_module: usize, open_save_gate: F) -> bool
    where
        F: FnOnce(u64),
    {
        if owner_module == 0 {
            return false;
        }
        if self
            .active
            .as_ref()
            .is_some_and(|l| l.owner_module == owner_module)
        {
            self.teardown_active(open_save_gate);
            true
        } else {
            false
        }
    }

    /// Tears down the active lease unconditionally (detach or epoch loss).
    pub fn teardown_any<F>(&mut self, open_save_gate: F) -> bool
    where
        F: FnOnce(u64),
    {
        if self.active.is_some() {
            self.teardown_active(open_save_gate);
            true
        } else {
            false
        }
    }

    fn teardown_active<F>(&mut self, open_save_gate: F)
    where
        F: FnOnce(u64),
    {
        let Some(lease) = self.active.take() else {
            return;
        };
        if lease.player_hidden.is_some() {
            self.pending_cleanup.restore_player = lease.player_hidden;
        }
        if let Some(written) = lease.written_weather {
            self.pending_cleanup.restore_weather = Some((written, lease.saved_weather));
        }
        if lease.calendar_overridden || lease.clock_paused {
            self.pending_cleanup.written_calendar = lease.written_calendar;
            if let Some(saved_cal) = lease.saved_calendar {
                self.pending_cleanup.restore_calendar = Some(saved_cal);
            }
            self.pending_cleanup.restore_clock_paused =
                Some(lease.saved_clock_paused.unwrap_or(false));
        }
        for puppet in lease.puppets {
            self.enqueue_puppet_destroy(puppet);
        }
        open_save_gate(lease.lease_id);
    }

    fn enqueue_puppet_destroy(&mut self, puppet: PuppetRecord) {
        self.pending_destroy.extend(PendingDestroy::of(&puppet));
    }

    pub fn puppet_create(&mut self, lease_id: u64, desc: &PuppetDesc) -> Option<u64> {
        let Some(lease) = self.active.as_mut().filter(|l| l.lease_id == lease_id) else {
            tracing::warn!(
                lease_id,
                kind = desc.kind,
                model_hash = format_args!("{:#018x}", desc.model_hash),
                "scene-puppets: puppet_create refused (inactive or mismatched lease)"
            );
            return None;
        };
        if desc.size as usize != size_of::<PuppetDesc>() {
            tracing::warn!(
                lease_id,
                size = desc.size,
                expected = size_of::<PuppetDesc>(),
                kind = desc.kind,
                model_hash = format_args!("{:#018x}", desc.model_hash),
                "scene-puppets: puppet_create refused (desc.size mismatch)"
            );
            return None;
        }
        if lease.puppets.len() >= MAX_PUPPETS_PER_LEASE {
            tracing::warn!(
                lease_id,
                cap = MAX_PUPPETS_PER_LEASE,
                kind = desc.kind,
                model_hash = format_args!("{:#018x}", desc.model_hash),
                "scene-puppets: puppet_create refused (puppet cap reached)"
            );
            return None;
        }
        if !natives::transform_is_valid(&desc.initial) {
            tracing::warn!(
                lease_id,
                kind = desc.kind,
                model_hash = format_args!("{:#018x}", desc.model_hash),
                pos = ?desc.initial.pos,
                "scene-puppets: puppet_create refused (invalid initial transform)"
            );
            return None;
        }
        let (spawn_kind, phase) = match desc.kind {
            ACTOR_PED => {
                // A recorded player (clone flag and a model) may have been the other
                // main character: the script tick compares it with who is played now.
                if desc.model_hash == 0 {
                    (PuppetSpawnKind::ClonePlayerPed, PuppetPhase::QueuedSpawn)
                } else {
                    (
                        PuppetSpawnKind::CreatePed {
                            model_hash: desc.model_hash,
                        },
                        PuppetPhase::QueuedModelLoad {
                            requested: false,
                            frames_waited: 0,
                        },
                    )
                }
            }
            ACTOR_VEHICLE => {
                if desc.model_hash == 0 {
                    tracing::warn!(
                        lease_id,
                        kind = desc.kind,
                        "scene-puppets: puppet_create refused (vehicle model_hash == 0)"
                    );
                    return None;
                }
                (
                    PuppetSpawnKind::CreateVehicle {
                        model_hash: desc.model_hash,
                    },
                    PuppetPhase::QueuedModelLoad {
                        requested: false,
                        frames_waited: 0,
                    },
                )
            }
            ACTOR_PROP => {
                if desc.model_hash == 0 {
                    tracing::warn!(
                        lease_id,
                        "scene-puppets: puppet_create refused (prop model_hash == 0)"
                    );
                    return None;
                }
                let props_now = lease
                    .puppets
                    .iter()
                    .filter(|p| p.actor_kind == ACTOR_PROP)
                    .count();
                if props_now >= props::MAX_PROP_PUPPETS_PER_LEASE {
                    tracing::warn!(
                        lease_id,
                        cap = props::MAX_PROP_PUPPETS_PER_LEASE,
                        model_hash = format_args!("{:#018x}", desc.model_hash),
                        "scene-puppets: puppet_create refused (prop cap reached)"
                    );
                    return None;
                }
                (
                    PuppetSpawnKind::CreateObject {
                        model_hash: desc.model_hash,
                    },
                    PuppetPhase::QueuedModelLoad {
                        requested: false,
                        frames_waited: 0,
                    },
                )
            }
            other => {
                tracing::warn!(
                    lease_id,
                    kind = other,
                    model_hash = format_args!("{:#018x}", desc.model_hash),
                    "scene-puppets: puppet_create refused (unsupported actor kind)"
                );
                return None;
            }
        };
        let puppet_id = self.next_puppet_id.max(1);
        self.next_puppet_id = puppet_id.wrapping_add(1).max(1);
        lease.puppets.push(PuppetRecord {
            puppet_id,
            actor_kind: desc.kind,
            spawn_kind,
            outfit_or_flags: desc.outfit_or_flags,
            desc_flags: desc.desc_flags,
            initial: desc.initial,
            requested_model: None,
            pending_appearance: None,
            applied_appearance: None,
            pending_paint: None,
            applied_paint: None,
            rearm_invincible_ticks: 0,
            made_anew: 0,
            prop: props::PropState::default(),
            last_root: None,
            pulled_back: false,
            wheels: super::wheel_play::Motion::default(),
            lights: super::car_lights::Asked::default(),
            walker: super::far_walk::Walker::default(),
            look_ticks: 0,
            phase,
        });
        Some(puppet_id)
    }

    /// Stages appearance (paint/dirt/doors/lights/tyres or ped outfit) for a puppet.
    pub fn stage_puppet_appearance(
        &mut self,
        lease_id: u64,
        puppet_id: u64,
        appear: &EntityAppearance,
    ) -> bool {
        if !appearance::validate_appearance(appear) {
            return false;
        }
        let Some(lease) = self.active.as_mut().filter(|l| l.lease_id == lease_id) else {
            return false;
        };
        let Some(puppet) = lease.puppets.iter_mut().find(|p| p.puppet_id == puppet_id) else {
            return false;
        };
        puppet.pending_appearance = Some(*appear);
        true
    }

    /// Stages lossless retail `comp30` vehicle paint/tint/livery/preset/mods for a puppet.
    pub fn stage_puppet_vehicle_paint(
        &mut self,
        lease_id: u64,
        puppet_id: u64,
        paint_ext: &VehiclePaintExt,
    ) -> bool {
        if !paint::validate_vehicle_paint(paint_ext) {
            return false;
        }
        let Some(lease) = self.active.as_mut().filter(|l| l.lease_id == lease_id) else {
            return false;
        };
        let Some(puppet) = lease.puppets.iter_mut().find(|p| p.puppet_id == puppet_id) else {
            return false;
        };
        puppet.pending_paint = Some(*paint_ext);
        true
    }

    /// Notes a wish to set a ready, free-standing prop down on the ground.
    pub fn request_prop_snap(&mut self, lease_id: u64, puppet_id: u64) -> bool {
        let Some(p) = self.find_prop_mut(lease_id, puppet_id) else {
            return false;
        };
        if p.prop.attached.is_some() || !matches!(p.phase, PuppetPhase::Ready { .. }) {
            return false;
        }
        p.prop.snap = props::SnapState::Requested;
        true
    }

    /// Answer to `request_prop_snap`; a finished one is given once.
    pub fn take_prop_snap(&mut self, lease_id: u64, puppet_id: u64) -> props::SnapState {
        let Some(p) = self.find_prop_mut(lease_id, puppet_id) else {
            return props::SnapState::Idle;
        };
        if p.prop.snap == props::SnapState::Requested {
            if matches!(p.phase, PuppetPhase::Ready { .. }) {
                return props::SnapState::Requested;
            }
            // It died while waiting: an answer, not an endless wait.
            p.prop.snap = props::SnapState::NoGround;
        }
        std::mem::take(&mut p.prop.snap)
    }

    fn find_prop_mut(&mut self, lease_id: u64, puppet_id: u64) -> Option<&mut PuppetRecord> {
        self.active
            .as_mut()
            .filter(|l| l.lease_id == lease_id)?
            .puppets
            .iter_mut()
            .find(|p| p.puppet_id == puppet_id && p.actor_kind == ACTOR_PROP)
    }

    /// A clip of the title on a person: 1 = taken, below 0 = `-ANIM_REFUSED_..`.
    pub fn puppet_play_anim(
        &mut self,
        lease_id: u64,
        puppet_id: u64,
        req: &xiaohu_core::mod_api::AnimRequest,
    ) -> i32 {
        use xiaohu_core::mod_api::{
            ANIM_REFUSED_ACTOR_GONE, ANIM_REFUSED_IN_VEHICLE, ANIM_REFUSED_NOT_A_PERSON,
        };
        let person = self
            .active
            .as_ref()
            .filter(|l| l.lease_id == lease_id)
            .and_then(|l| l.puppets.iter().find(|p| p.puppet_id == puppet_id));
        let why = match person {
            None => ANIM_REFUSED_ACTOR_GONE,
            Some(p) if p.actor_kind != ACTOR_PED => ANIM_REFUSED_NOT_A_PERSON,
            Some(_) => match presence(self.active.as_ref(), lease_id, puppet_id) {
                anims::Presence::Gone => ANIM_REFUSED_ACTOR_GONE,
                anims::Presence::InVehicle => ANIM_REFUSED_IN_VEHICLE,
                _ => return self.anims.play(lease_id, puppet_id, req),
            },
        };
        -(why as i32)
    }

    /// 0 = pending, 1 = ready, -1 = failed/invalid/destroyed.
    pub fn puppet_status(&self, lease_id: u64, puppet_id: u64) -> i32 {
        let Some(lease) = self.active.as_ref().filter(|l| l.lease_id == lease_id) else {
            return -1;
        };
        let Some(p) = lease.puppets.iter().find(|p| p.puppet_id == puppet_id) else {
            return -1;
        };
        match p.phase {
            PuppetPhase::Ready { .. } => 1,
            PuppetPhase::Failed => -1,
            PuppetPhase::QueuedModelLoad { .. }
            | PuppetPhase::QueuedSpawn
            | PuppetPhase::WaitingPromise { .. }
            | PuppetPhase::WaitingVehicleHandleReq { .. } => 0,
        }
    }

    pub fn puppet_destroy(&mut self, lease_id: u64, puppet_id: u64) -> bool {
        let Some(lease) = self.active.as_mut().filter(|l| l.lease_id == lease_id) else {
            return false;
        };
        let Some(pos) = lease.puppets.iter().position(|p| p.puppet_id == puppet_id) else {
            return false;
        };
        let removed = lease.puppets.swap_remove(pos);
        self.enqueue_puppet_destroy(removed);
        true
    }

    pub fn stage_frame(
        &mut self,
        lease_id: u64,
        sample_serial: u64,
        poses: &[PuppetPose],
        calendar: Option<[i32; 8]>,
        weather_from: u32,
        weather_to: u32,
        weather_blend: f32,
    ) -> bool {
        let Some(lease) = self.active.as_mut().filter(|l| l.lease_id == lease_id) else {
            return false;
        };
        if poses.len() > MAX_PUPPETS_PER_LEASE {
            return false;
        }
        // One that is no time of day is left out; the frame's actors are none the worse for it.
        let calendar = calendar.filter(snapshot::calendar_fits_title);
        let weather = if weather_from == 0 && weather_to == 0 {
            None
        } else if !weather_blend.is_finite() {
            return false;
        } else {
            Some((weather_from, weather_to, weather_blend.clamp(0.0, 1.0)))
        };
        let mut owned = Vec::with_capacity(poses.len());
        let now = std::time::Instant::now();
        for p in poses {
            if p.puppet_id == 0 || !natives::transform_is_valid(&p.transform) {
                return false;
            }
            let bones = if p.bone_count == 0 {
                Vec::new()
            } else {
                let count = p.bone_count as usize;
                if p.bones.is_null() || count > pose::MAX_QTS_PER_ENTITY {
                    return false;
                }
                let raw = unsafe { std::slice::from_raw_parts(p.bones, count) };
                let mut copied = raw.to_vec();
                if !pose::sanitize_qts_slice(&mut copied) {
                    return false;
                }
                copied
            };
            let before = lease.staged.iter().flat_map(|s| &s.poses).find(|s| {
                s.puppet_id == p.puppet_id && s.transform == p.transform && s.bones == bones
            });
            let (stands_since, stands) =
                hair_time::Since::next(before.map(|s| s.stands_since), now);
            if !bones.is_empty() {
                hair_time::staged(p.puppet_id, p.pose_flags, stands);
            }
            // How the wheels were, in the place of the parent no vehicle has.
            let car = lease
                .puppets
                .iter_mut()
                .find(|v| v.puppet_id == p.puppet_id && v.actor_kind == ACTOR_VEHICLE);
            let wheels = (p.pose_flags & PUPPET_POSE_WHEELS) != 0;
            let is_car = car.is_some();
            if let Some(car) = car {
                if wheels {
                    let rates = (p.pose_flags & PUPPET_POSE_WHEEL_RATES) != 0;
                    let seconds = hair_time::said(p.pose_flags).filter(|_| rates);
                    car.wheels.tell(p.parent_puppet_id, seconds);
                } else {
                    car.wheels.tell_nothing();
                }
            }
            owned.push(StagedPuppetPose {
                puppet_id: p.puppet_id,
                visible: p.visible != 0,
                transform: p.transform,
                parent_puppet_id: if is_car && wheels { 0 } else { p.parent_puppet_id },
                seat_or_slot: p.seat_or_slot,
                pose_flags: p.pose_flags,
                stands_since,
                bones,
            });
        }
        let went = poses.iter().filter_map(|p| hair_time::said(p.pose_flags)).reduce(f32::max);
        lease.scene_s = went.map(|went| lease.scene_s.unwrap_or(0.0) + f64::from(went));
        super::super::scene_pace::told(went);
        hair_time::keep(|id| owned.iter().any(|p| p.puppet_id == id));
        lease.without_frame = std::time::Duration::ZERO;
        lease.staged = Some(StagedFrame {
            sample_serial,
            poses: owned,
            calendar,
            weather,
        });
        true
    }

    /// Where the scene plays: its actors' places in the latest frame, or where they
    /// begin, thinned to one within `apart` metres and `most` at the most. A clip may
    /// play far from where the player stands.
    pub fn places(&self, apart: f32, most: usize) -> Vec<[f32; 3]> {
        let mut out: Vec<[f32; 3]> = Vec::new();
        let Some(lease) = &self.active else {
            return out;
        };
        let now = lease.staged.iter().flat_map(|s| s.poses.iter().map(|p| p.transform.pos));
        for pos in now.chain(lease.puppets.iter().map(|p| p.initial.pos)) {
            if out.len() >= most {
                break;
            }
            if out.iter().all(|&o| natives::dist3(o, pos) > apart) {
                out.push(pos);
            }
        }
        out
    }

    pub fn active_puppet_entity_ptrs(&self, out: &mut Vec<usize>) {
        out.clear();
        if let Some(lease) = &self.active {
            for p in &lease.puppets {
                if let PuppetPhase::Ready { entity_ptr, .. } = p.phase
                    && entity_ptr != 0
                {
                    out.push(entity_ptr);
                }
            }
        }
    }

    /// Collects `(puppet_id, entity_ptr, pose_flags, &[BoneQts])` strictly for
    /// ready, host-owned puppets that currently have a staged bone override.
    pub fn ready_puppet_bone_overrides<'a>(
        &'a self,
        out: &mut Vec<(u64, usize, u32, &'a [BoneQts])>,
    ) {
        out.clear();
        let Some(lease) = self.active.as_ref() else {
            return;
        };
        let Some(staged) = lease.staged.as_ref() else {
            return;
        };
        for sp in &staged.poses {
            if sp.bones.is_empty()
                || self.anims.owns_pose(sp.puppet_id)
                || self.clip_play.owns_pose(sp.puppet_id)
            {
                continue;
            }
            if let Some(p) = lease.puppets.iter().find(|p| p.puppet_id == sp.puppet_id)
                && let PuppetPhase::Ready { entity_ptr, .. } = p.phase
                && entity_ptr != 0
            {
                out.push((
                    p.puppet_id,
                    entity_ptr,
                    (sp.pose_flags & hair_time::FLAGS & !pose::POSE_OF_A_VEHICLE)
                        | if p.actor_kind == ACTOR_VEHICLE { pose::POSE_OF_A_VEHICLE } else { 0 },
                    sp.bones.as_slice(),
                ));
            }
        }
    }

    /// The people of the scene for `pose_dump`: those an animation of the title moves are live,
    /// those with recorded joints are doubles, all others are left out.
    ///
    /// # Safety
    /// Script thread; the actors are those of now.
    pub unsafe fn people_to_dump(&self, base: usize) -> Vec<pose_dump::Person<'_>> {
        let Some(lease) = self.active.as_ref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for p in &lease.puppets {
            let PuppetPhase::Ready { entity_ptr, .. } = p.phase else {
                continue;
            };
            if p.actor_kind != ACTOR_PED || entity_ptr == 0 {
                continue;
            }
            let live = self.anims.owns_pose(p.puppet_id);
            let recorded = lease
                .staged
                .iter()
                .flat_map(|s| &s.poses)
                .find(|sp| sp.puppet_id == p.puppet_id && !live)
                .map_or(&[][..], |sp| sp.bones.as_slice());
            if !live && recorded.is_empty() {
                continue;
            }
            let Some(hdr) = (unsafe { pose::resolve_entity_skeleton(base, entity_ptr) }) else {
                continue;
            };
            out.push(pose_dump::Person {
                puppet: p.puppet_id,
                ent: entity_ptr,
                skel: hdr.skel_ptr,
                pieces: unsafe { natives::pieces_skeleton_ptr(entity_ptr) },
                outfit: p.outfit_or_flags,
                recorded,
                live,
            });
        }
        out
    }

    pub fn first_ready_puppet_info(&self, kind: u32) -> Option<(u64, natives::EntityHandle, usize, bool)> {
        let lease = self.active.as_ref()?;
        lease.puppets.iter().find_map(|p| {
            if p.actor_kind == kind
                && let PuppetPhase::Ready {
                    handle,
                    entity_ptr,
                    captured_via_hook,
                    ..
                } = p.phase
            {
                Some((p.puppet_id, handle, entity_ptr, captured_via_hook))
            } else {
                None
            }
        })
    }

    /// Runs once per frame on the locked persistent script thread inside `GcMutatorGuard`.
    ///
    /// `world_ready`: a scene may stay. `another_world`: the title has loaded since the last tick;
    /// `game_read`: from one of its saves.
    pub unsafe fn tick_on_script_thread(
        &mut self,
        base: usize,
        player_ped: natives::EntityHandle,
        live_types: Option<natives::LivePromiseTypes>,
        current_epoch: u64,
        world_ready: bool,
        another_world: bool,
        game_read: bool,
    ) -> Option<u64> {
        // 1. Epoch-loss / world-not-ready safety check: tear down lease immediately.
        if let Some(lease) = &self.active
            && (current_epoch == 0 || current_epoch != lease.session_epoch || !world_ready)
        {
            let lost_id = lease.lease_id;
            let puppet_count = lease.puppets.len();
            tracing::warn!(
                lease_id = lost_id,
                expected_epoch = lease.session_epoch,
                current_epoch,
                world_ready,
                "scene-puppets: epoch lost or world not ready, tearing down active lease"
            );
            pose::clear_overrides();
            super::lod_hold::clear_all();
            super::wheel_play::clear_all();
            let deferred_gate = theatre::on_lease_teardown(
                Some(lost_id),
                theatre::TeardownReason::EpochLoss,
                puppet_count,
            );
            self.teardown_active(super::release_save_gate);
            tracing::info!(deferred_gate, "scene-puppets: the world is put right before the saves open");
        }

        // 2. Drain any pending cleanup flags (restore hidden player, weather, clock).
        let cleanup = std::mem::take(&mut self.pending_cleanup);
        // The body the scene hid, not whoever the player is now: a load that ended the scene may
        // hold a new one in the air until the ground is there.
        if let Some(body) = cleanup.restore_player
            && unsafe { natives::call_native(base, natives::NATIVE_DOES_ENTITY_EXIST, &body, 1)[0] != 0 }
        {
            unsafe {
                natives::call_native(
                    base,
                    natives::NATIVE_SET_ENTITY_VISIBLE,
                    &[body[0], body[1], 1],
                    0,
                );
                natives::call_native(
                    base,
                    natives::NATIVE_FREEZE_ENTITY_POSITION,
                    &[body[0], body[1], 0],
                    0,
                );
            }
        }
        let clock_is_ours = clock_is_ours(cleanup.written_calendar, game_read, || unsafe {
            snapshot::read_calendar_best_effort(base)
        });
        // The game that was read is in: its clock, weather and streaming are its own, and nothing
        // from before the scene goes into them. Only what the scene held is let go.
        let anothers_game = game_read && !clock_is_ours;
        if let Some((written, before)) = cleanup.restore_weather {
            unsafe {
                if !anothers_game {
                    restore_weather(base, written, before, clock_is_ours);
                } else if snapshot::read_weather_rule(base) == written {
                    snapshot::free_weather(base);
                    tracing::info!("scene-puppets: another save is in; the scene's weather is taken off it");
                }
            }
        }
        if !clock_is_ours && cleanup.written_calendar.is_some() {
            tracing::info!("scene-puppets: another save's clock is running; the one from before the scene is dropped");
        }
        if let Some(orig_cal) = cleanup.restore_calendar.filter(|_| clock_is_ours) {
            unsafe {
                std::ptr::copy_nonoverlapping(
                    orig_cal.as_ptr(),
                    (base + snapshot::CALENDAR_RVA) as *mut i32,
                    8,
                );
            }
            tracing::info!(
                calendar = ?orig_cal,
                clock_paused = ?cleanup.restore_clock_paused,
                "scene-puppets: restored pre-lease calendar on teardown"
            );
        }
        if let Some(was_paused) = cleanup.restore_clock_paused {
            // The title does not start a stopped clock itself when it reads a game (it does so
            // with a new map only, `0x30136e0`): the scene's stop must go in any case.
            let was_paused = was_paused && !anothers_game;
            unsafe {
                natives::call_native(
                    base,
                    natives::NATIVE_PAUSE_CLOCK,
                    &[u64::from(was_paused), 0],
                    0,
                );
            }
        }

        // 3. Drain all pending puppet deletions on the owning script thread.
        if another_world {
            self.pending_destroy.iter_mut().for_each(PendingDestroy::forget_promise);
        }
        let destroys: Vec<PendingDestroy> = self.pending_destroy.drain(..).collect();
        let leaving: Vec<u64> = destroys.iter().map(|item| item.puppet_id).collect();
        let mut overrides_cleared = false;
        for mut item in destroys {
            if !unsafe { item.arrived(base) } {
                self.pending_destroy.push(item);
                continue;
            }
            if item.capture_ticket != 0 {
                promise_hook::cancel(item.capture_ticket);
            }
            if item.gc_root >= 0 {
                unsafe { natives::rel_gc_root(base, item.gc_root) };
            }
            // (Asked for by a script of the game before, which is gone, and its claim with it.)
            if let Some(model_hash) = item.requested_model.filter(|_| !anothers_game) {
                unsafe {
                    natives::call_native(
                        base,
                        natives::NATIVE_SET_MODEL_AS_NO_LONGER_NEEDED,
                        &[model_hash],
                        0,
                    );
                }
            }
            if !natives::is_null_handle(item.handle) {
                if !overrides_cleared {
                    // No worker thread in `0x4da4db0` / `0x4da4e20` may touch a dying skeleton.
                    pose::drop_overrides(|id| leaving.contains(&id));
                    super::lod_hold::clear_all();
                    super::wheel_play::clear_all();
                    overrides_cleared = true;
                }
                unsafe { delete_entity_handle(base, item.actor_kind, &mut item.handle) };
            }
        }

        // 3b. Animations of people who are gone (scene over, person removed): their
        // dictionaries go back in the same tick as the people.
        if !self.anims.is_empty() {
            let scene = self.active.as_ref();
            let mut title = unsafe { anims::LiveTitle::new(base) };
            self.anims
                .tick(&mut title, |lease_id, id| presence(scene, lease_id, id));
        }
        if clip_play::enabled() && !self.clip_play.is_empty() {
            let scene = self.active.as_ref();
            unsafe {
                self.clip_play
                    .prune_gone_live(base, |lease_id, id| presence(scene, lease_id, id));
            }
        }

        let Some(lease) = self.active.as_mut() else {
            SHOWN_SERIAL.store(0, std::sync::atomic::Ordering::Release);
            hair_time::forget();
            super::super::scene_pace::forget();
            return None;
        };

        // Fallback: if the lease entered without an immediate clock snapshot, capture the
        // calendar and `PAUSE_CLOCK` state on the very first script tick of the lease so
        // teardown always restores to the moment the lease began.
        if lease.saved_calendar.is_none() {
            lease.saved_calendar = Some(unsafe { snapshot::read_calendar_best_effort(base) });
        }
        if lease.saved_clock_paused.is_none() {
            lease.saved_clock_paused = Some(unsafe { snapshot::read_clock_paused(base) });
        }

        // 4. Theatre world controls (handled by `theatre.rs` when `XIAOHU_EDITOR_SCENE_THEATRE=1`).
        if !*SCENE_THEATRE_ENABLED {
            if (lease.theatre_flags & THEATRE_FLAG_ZERO_DENSITY) != 0 {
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
            if (lease.theatre_flags & THEATRE_FLAG_HIDE_PLAYER) != 0
                && lease.player_hidden.is_none()
                && !natives::is_null_handle(player_ped)
            {
                unsafe {
                    natives::call_native(
                        base,
                        natives::NATIVE_SET_ENTITY_VISIBLE,
                        &[player_ped[0], player_ped[1], 0],
                        0,
                    );
                    natives::call_native(
                        base,
                        natives::NATIVE_FREEZE_ENTITY_POSITION,
                        &[player_ped[0], player_ped[1], 1],
                        0,
                    );
                }
                lease.player_hidden = Some(player_ped);
            }
        }

        // 5. Advance each puppet's spawn/promise/inert state machine & apply staged appearance.
        let mut to_compare = Vec::new();
        for puppet in &mut lease.puppets {
            // One that took too long counts as failed; if it still comes, it is deleted.
            if let Some(late) = unsafe { advance_puppet(base, player_ped, live_types, puppet) } {
                self.pending_destroy.push(late);
            }
            if let PuppetPhase::Ready {
                handle, entity_ptr, ..
            } = puppet.phase
            {
                if tick_rearm_invincible(&mut puppet.rearm_invincible_ticks) {
                    unsafe {
                        natives::call_native(
                            base,
                            natives::NATIVE_SET_ENTITY_INVINCIBLE,
                            &[handle[0], handle[1], 1],
                            0,
                        );
                    }
                }
                if let Some(mut appear) = puppet.pending_appearance.take() {
                    let has_full_paint = puppet.pending_paint.is_some() || puppet.applied_paint.is_some();
                    if puppet.actor_kind == ACTOR_VEHICLE && has_full_paint {
                        // Avoid applying legacy packed paint twice when full `VehiclePaintExt`
                        // is also staged on the same tick.
                        appear.appear_flags &= !APPEAR_FLAG_HAS_PAINT;
                    }
                    match puppet.actor_kind {
                        // The same clothes again would undo the player's own pieces.
                        ACTOR_PED
                            if puppet.applied_appearance.is_some_and(|worn| {
                                copy_wears_recorded_outfit(
                                    appear.ped_outfit_id,
                                    Some(worn.ped_outfit_id),
                                )
                            }) => {}
                        ACTOR_PED => unsafe {
                            appearance::apply_ped_appearance(base, handle, &appear);
                        },
                        ACTOR_VEHICLE => unsafe {
                            let burst_queued = appearance::apply_vehicle_appearance(
                                base,
                                handle,
                                entity_ptr,
                                &appear,
                                puppet.applied_appearance.as_ref(),
                            );
                            if burst_queued {
                                puppet.rearm_invincible_ticks = TYRE_BURST_INVINCIBLE_REARM_TICKS;
                            }
                        },
                        _ => {}
                    }
                    puppet.applied_appearance = Some(appear);
                }
                if puppet.spawn_kind == PuppetSpawnKind::ClonePlayerPed
                    && puppet.look_ticks < LOOK_AFTER_TICKS
                    && pose::clothes_arm() & pose::CLOTHES_LOOK != 0
                {
                    puppet.look_ticks += 1;
                    if puppet.look_ticks == LOOK_AFTER_TICKS {
                        let refused = unsafe { look::build_again(base, handle) }.err();
                        tracing::info!(
                            puppet_id = puppet.puppet_id,
                            refused = refused.unwrap_or("no"),
                            "scene-puppets: the look of the player's copy is built once more"
                        );
                    }
                }
                if let Some(paint_ext) = puppet.pending_paint.take()
                    && puppet.actor_kind == ACTOR_VEHICLE
                {
                    unsafe {
                        paint::apply_vehicle_paint(base, handle, entity_ptr, &paint_ext);
                    }
                    puppet.applied_paint = Some(paint_ext);
                }
                if paint_diff::is_on()
                    && puppet.actor_kind == ACTOR_VEHICLE
                    && let Some(seed) = puppet.applied_paint.as_ref().map(|p| p.entity_seed)
                    && paint_diff::is_due(&mut puppet.look_ticks)
                {
                    to_compare.push((puppet.puppet_id, entity_ptr, seed));
                }
            }
        }

        if !to_compare.is_empty() {
            let ours: Vec<usize> = lease
                .puppets
                .iter()
                .filter_map(|p| match p.phase {
                    PuppetPhase::Ready { entity_ptr, .. } => Some(entity_ptr),
                    _ => None,
                })
                .collect();
            for (puppet_id, double, seed) in to_compare {
                unsafe { paint_diff::compare(base, puppet_id, double, seed, &ours) };
            }
        }

        // Clear stale seating / prop attachments whose parent left `Ready` (e.g. `make_anew()`
        // or `puppet_destroy`) so peds re-seat and props re-attach when the parent returns.
        let (unseated_peds, detached_props) = clear_stale_parent_bindings(&mut lease.puppets);
        for handle in unseated_peds {
            unsafe { hold_still(base, handle) };
        }
        for handle in detached_props {
            unsafe {
                natives::call_native(
                    base,
                    natives::NATIVE_FREEZE_ENTITY_POSITION,
                    &[handle[0], handle[1], 1],
                    0,
                );
            }
        }

        // 5b. The live object a replayed prop stands for goes out of sight, once.
        let twins_due = lease.puppets.iter().any(|p| {
            (p.desc_flags & PUPPET_DESC_HIDE_LIVE_TWIN) != 0
                && !p.prop.twin_searched
                && matches!(p.phase, PuppetPhase::Ready { .. })
        });
        if twins_due {
            let puppet_ents: Vec<usize> = lease
                .puppets
                .iter()
                .filter_map(|p| match p.phase {
                    PuppetPhase::Ready { entity_ptr, .. } if entity_ptr != 0 => Some(entity_ptr),
                    _ => None,
                })
                .collect();
            for puppet in &mut lease.puppets {
                if (puppet.desc_flags & PUPPET_DESC_HIDE_LIVE_TWIN) == 0
                    || puppet.prop.twin_searched
                    || !matches!(puppet.phase, PuppetPhase::Ready { .. })
                {
                    continue;
                }
                puppet.prop.twin_searched = true;
                if let PuppetSpawnKind::CreateObject { model_hash } = puppet.spawn_kind {
                    let hidden = unsafe {
                        theatre::hide_live_prop_twin(
                            base,
                            model_hash,
                            puppet.initial.pos,
                            props::LIVE_TWIN_RADIUS_M,
                            &puppet_ents,
                        )
                    };
                    tracing::info!(
                        puppet_id = puppet.puppet_id,
                        model_hash = format_args!("{model_hash:#018x}"),
                        hidden,
                        "scene-props: live double looked for"
                    );
                }
            }
        }

        // 6. Apply latest staged frame (root transforms, seating, calendar, weather).
        let shown = lease.staged.as_ref().map_or(0, |staged| staged.sample_serial);
        if let Some(staged) = lease.staged.as_ref() {
            if staged.calendar.is_some() || staged.weather.is_some() {
                super::sky_is_written();
            }
            if let Some(cal) = staged.calendar {
                if lease.saved_calendar.is_none() {
                    let orig = unsafe { snapshot::read_calendar_best_effort(base) };
                    lease.saved_calendar = Some(orig);
                }
                if lease.saved_clock_paused.is_none() {
                    lease.saved_clock_paused = Some(unsafe { snapshot::read_clock_paused(base) });
                }
                let cal = if *SCENE_DATE { cal } else { on_the_players_day(cal, lease.saved_calendar) };
                lease.calendar_overridden = true;
                lease.written_calendar = Some(cal);
                if !lease.clock_paused {
                    unsafe {
                        natives::call_native(base, natives::NATIVE_PAUSE_CLOCK, &[1, 0], 0);
                    }
                    lease.clock_paused = true;
                }
                // Write calendar words atomically on script tick boundary.
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        cal.as_ptr(),
                        (base + snapshot::CALENDAR_RVA) as *mut i32,
                        8,
                    );
                }
            }
            if let Some((wf, wt, wb)) = staged.weather {
                if lease.written_weather.is_none() {
                    lease.saved_weather = unsafe { snapshot::read_weather_hold(base) };
                }
                unsafe {
                    // (A type of 0 is none: a change from or to it would leave the title without.)
                    if wf != 0 && wt != 0 && wf != wt {
                        natives::call_native(
                            base,
                            natives::NATIVE_SET_WEATHER_TYPE_TRANSITION,
                            &[u64::from(wf), u64::from(wt), u64::from(wb.to_bits()), 1],
                            0,
                        );
                    } else {
                        let hash = if wf != 0 { wf } else { wt };
                        natives::call_native(
                            base,
                            natives::NATIVE_SET_WEATHER_TYPE,
                            &[u64::from(hash), 1, 1, 0, u64::from(0.0f32.to_bits()), 0, 0],
                            0,
                        );
                    }
                }
                lease.written_weather = Some(unsafe { snapshot::read_weather_rule(base) });
            }

            // Who is there and seen in this frame, to carry things (`riders`).
            let loads_need_cars = *riders::SCENE_LOADS;
            let mut carriers: Vec<(u32, SceneTransform)> = Vec::new();
            if loads_need_cars && lease.puppets.iter().any(is_recorded_thing) {
                carriers.extend(staged.poses.iter().filter(|sp| sp.visible).filter_map(|sp| {
                    let p = lease.puppets.iter().find(|p| p.puppet_id == sp.puppet_id)?;
                    let there = p.actor_kind != ACTOR_PROP && matches!(p.phase, PuppetPhase::Ready { .. });
                    there.then_some((p.actor_kind, sp.transform))
                }));
                // Until it is known whether one rides, it is not seen, not even for one picture.
                for puppet in &mut lease.puppets {
                    if !is_recorded_thing(puppet) || puppet.prop.rider_met {
                        continue;
                    }
                    if let PuppetPhase::Ready { handle, visible, .. } = &mut puppet.phase {
                        unsafe {
                            natives::call_native(
                                base,
                                natives::NATIVE_SET_ENTITY_VISIBLE,
                                &[handle[0], handle[1], 0],
                                0,
                            );
                        }
                        *visible = false;
                        puppet.prop.rider_met = true;
                    }
                }
            }
            let scene_mark: f64 = staged
                .poses
                .iter()
                .map(|sp| f64::from(sp.transform.pos[0]) + f64::from(sp.transform.pos[1]))
                .sum();

            // Snapshot ready vehicle handles by puppet_id so ped seating can resolve parents.
            let ready_handles: Vec<(u64, natives::EntityHandle)> = lease
                .puppets
                .iter()
                .filter_map(|p| match p.phase {
                    PuppetPhase::Ready { handle, .. } => Some((p.puppet_id, handle)),
                    _ => None,
                })
                .collect();

            let scene_s = lease.scene_s;
            let now = std::time::Instant::now();
            let real_s = lease
                .ticked
                .replace(now)
                .map_or(0.0, |was| now.duration_since(was).as_secs_f32());
            // What is set against it goes by the title's clock.
            let real_s = super::super::scene_pace::titles_seconds(real_s);
            for sp in &staged.poses {
                let Some(puppet) = lease.puppets.iter_mut().find(|p| p.puppet_id == sp.puppet_id)
                else {
                    continue;
                };
                let rides_alone = loads_need_cars
                    && sp.visible
                    && is_recorded_thing(puppet)
                    && !props::wants_attach(sp.pose_flags, sp.parent_puppet_id)
                    && matches!(puppet.phase, PuppetPhase::Ready { .. })
                    && {
                        let at = sp.transform.pos;
                        let carried = carriers.iter().any(|(kind, c)| riders::is_at(*kind, c, at));
                        !puppet.prop.rider.is_shown(&sp.transform, carried, scene_mark)
                    };
                let shown = sp.visible && !rides_alone;
                let PuppetPhase::Ready {
                    handle,
                    entity_ptr,
                    visible,
                    seated_parent,
                    seated_slot,
                    ..
                } = &mut puppet.phase
                else {
                    continue;
                };
                if *visible != shown {
                    unsafe {
                        natives::call_native(
                            base,
                            natives::NATIVE_SET_ENTITY_VISIBLE,
                            &[handle[0], handle[1], u64::from(shown)],
                            0,
                        );
                    }
                    *visible = shown;
                }
                if puppet.actor_kind == ACTOR_VEHICLE {
                    puppet.initial = sp.transform; // where it is made anew, if it has to be
                    puppet.wheels.went_to(&sp.transform);
                    if let Some(worn) = &puppet.applied_appearance {
                        unsafe { puppet.lights.step(base, *entity_ptr, worn.ped_outfit_id) };
                        unsafe { super::car_doors::step(base, *handle, *entity_ptr, worn) };
                    }
                }
                if puppet.actor_kind == ACTOR_PROP {
                    let parent = ready_handles
                        .iter()
                        .find(|&&(id, _)| id == sp.parent_puppet_id && id != sp.puppet_id)
                        .map(|&(_, h)| h);
                    unsafe {
                        props::apply_staged(
                            base,
                            *handle,
                            &mut puppet.prop,
                            sp,
                            parent,
                            apply_root_transform,
                        );
                    }
                    continue;
                }
                if puppet.actor_kind == ACTOR_PED
                    && sp.parent_puppet_id != 0
                    && SEATS.contains(&sp.seat_or_slot)
                {
                    puppet.last_root = None;
                    unsafe { puppet.walker.let_go(base, *handle) };
                    puppet.walker.forget();
                    if let Some(&(_, veh_h)) = ready_handles
                        .iter()
                        .find(|&&(id, _)| id == sp.parent_puppet_id)
                        && (*seated_parent != sp.parent_puppet_id
                            || *seated_slot != sp.seat_or_slot)
                    {
                        unsafe {
                            natives::call_native(
                                base,
                                natives::NATIVE_SET_PED_INTO_VEHICLE,
                                &[
                                    handle[0],
                                    handle[1],
                                    veh_h[0],
                                    veh_h[1],
                                    sp.seat_or_slot as i64 as u64,
                                ],
                                0,
                            );
                        }
                        *seated_parent = sp.parent_puppet_id;
                        *seated_slot = sp.seat_or_slot;
                    }
                    if clip_play::enabled() {
                        unsafe {
                            self.clip_play
                                .note_seated_live(base, lease.lease_id, sp.puppet_id, *handle);
                        }
                    }
                    continue;
                }
                if puppet.actor_kind == ACTOR_PED && *seated_parent != 0 {
                    unsafe {
                        natives::call_native(
                            base,
                            natives::NATIVE_CLEAR_PED_TASKS_IMMEDIATELY,
                            &[handle[0], handle[1], 0, 1],
                            0,
                        );
                        // Out of the seat the title gives a body its weight and its
                        // collision back: inside the car that throws it into the air.
                        hold_still(base, *handle);
                    }
                    *seated_parent = 0;
                    *seated_slot = -3;
                }
                // A running clip is a task: the move must not clear it, and a person who
                // stands where wanted is left alone. A person without a recorded pose
                // keeps its tasks too, so it stands and breathes instead of a stiff pose.
                let animated = self.anims.owns_pose(sp.puppet_id);
                let clip_driven = if clip_play::enabled() && puppet.actor_kind == ACTOR_PED && !animated {
                    let (mh, is_player) = match puppet.spawn_kind {
                        PuppetSpawnKind::CreatePed { model_hash } => {
                            (model_hash, (puppet.desc_flags & PUPPET_DESC_CLONE_PLAYER) != 0)
                        }
                        PuppetSpawnKind::ClonePlayerPed => (0, true),
                        _ => (0, false),
                    };
                    unsafe {
                        self.clip_play.step_ped_live(
                            base,
                            lease.lease_id,
                            sp.puppet_id,
                            *handle,
                            *entity_ptr,
                            mh,
                            puppet.outfit_or_flags,
                            is_player,
                            staged.sample_serial,
                            (sp.pose_flags >> 16) as u16,
                            sp.pose_flags & hair_time::FLAGS,
                            &sp.transform,
                            &sp.bones,
                        )
                    }
                } else {
                    false
                };
                let far = far_walk::is_active() && puppet.actor_kind == ACTOR_PED;
                if far && (animated || clip_driven || !sp.bones.is_empty()) {
                    unsafe { puppet.walker.watch(base, *handle, &sp.transform, scene_s, real_s) };
                } else if far {
                    unsafe {
                        puppet.walker.step(base, *handle, *entity_ptr, &sp.transform, scene_s, real_s);
                    }
                }
                if clip_driven && self.clip_play.root_is_unchanged(sp.puppet_id, &sp.transform) {
                    continue;
                }
                // A person with recorded joints goes from sample to sample without the title's
                // teleport, which starts half of the person anew, the clothes with it.
                let was = puppet.last_root.take();
                let wants_glide = match puppet.actor_kind {
                    ACTOR_PED => {
                        !animated
                            && (!sp.bones.is_empty() || clip_driven || far)
                            && (pose::clothes_arm() & pose::CLOTHES_GLIDE != 0)
                    }
                    ACTOR_VEHICLE => {
                        // Is it still where the last tick has put it?
                        if *VEHICLE_GLIDE
                            && !puppet.pulled_back
                            && let Some(was) = was.as_ref()
                            && let Some(now) = unsafe {
                                super::crowd::entity_transform(natives::handle_to_entity(base, *handle))
                            }
                            && natives::dist3(now.pos, was.pos) > PULLED_BACK_M
                        {
                            puppet.pulled_back = true;
                            tracing::warn!(
                                puppet_id = sp.puppet_id,
                                away_m = natives::dist3(now.pos, was.pos),
                                "scene-puppets: a gliding vehicle was moved by the game; teleported from now on"
                            );
                        }
                        *VEHICLE_GLIDE && !puppet.pulled_back
                    }
                    _ => false,
                };
                if wants_glide {
                    puppet.last_root = Some(sp.transform);
                    if let Some(was) = was
                        && unsafe {
                            glide_root(
                                base,
                                *handle,
                                &was,
                                &sp.transform,
                                puppet.actor_kind == ACTOR_PED,
                            )
                        }
                    {
                        continue;
                    }
                }
                if animated && self.anims.root_is_unchanged(sp.puppet_id, &sp.transform) {
                    continue;
                }
                let keep_tasks = puppet.actor_kind == ACTOR_PED
                    && (animated || clip_driven || sp.bones.is_empty() || *KEEP_POSED_TASKS);
                unsafe { move_root(base, *handle, &sp.transform, keep_tasks) };
            }
        }

        // 6b. The wheels, as far as the vehicles have come.
        if super::wheel_play::is_active() {
            let puppets = &lease.puppets;
            let rolls = |p: &PuppetRecord| match p.phase {
                PuppetPhase::Ready { entity_ptr, .. } if p.actor_kind == ACTOR_VEHICLE => Some(entity_ptr),
                _ => None,
            };
            for (at, puppet) in puppets.iter().enumerate() {
                if let Some(entity) = rolls(puppet) {
                    unsafe { super::wheel_play::publish(base, at, entity, &puppet.wheels) };
                }
            }
            super::wheel_play::keep(|at| puppets.get(at).and_then(rolls).is_some());
        }

        // 7. Props asked to be set down, after they stand where the last frame wants them.
        for puppet in &mut lease.puppets {
            if puppet.prop.snap == props::SnapState::Requested
                && let PuppetPhase::Ready { handle, .. } = puppet.phase
            {
                puppet.prop.snap = if puppet.prop.attached.is_some() {
                    props::SnapState::NoGround
                } else {
                    unsafe { props::snap_to_ground(base, handle) }
                };
            }
        }
        Some(shown)
    }
}

/// `XIAOHU_EDITOR_SCENE_DATE=1`: a scene brings the date it was recorded on, not its hour alone.
static SCENE_DATE: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
    std::env::var("XIAOHU_EDITOR_SCENE_DATE").is_ok_and(|v| v.trim() == "1")
});

/// The scene's time of day on the player's own day. The title goes by the seconds since 1970 of its
/// clock in a hundred places (`0x5351dc0`), and its scripts run on during a scene: what one of them
/// notes under the date of another week or another playthrough stays in the next save, long after
/// the clock has been put back.
fn on_the_players_day(scenes: [i32; 8], own: Option<[i32; 8]>) -> [i32; 8] {
    match own.filter(snapshot::calendar_fits_title) {
        Some([weekday, day, month, year, ..]) => {
            [weekday, day, month, year, scenes[4], scenes[5], scenes[6], scenes[7]]
        }
        None => scenes,
    }
}

/// Whether what stands in the title's clock is still what the scene wrote there.
fn clock_is_ours(written: Option<[i32; 8]>, game_read: bool, now: impl FnOnce() -> [i32; 8]) -> bool {
    match written {
        Some(written) if game_read => snapshot::clock_still_stands(&now(), &written),
        Some(written) => snapshot::clock_is_from_scene(&now(), &written),
        None => !game_read,
    }
}

/// Gives the weather back as it was, whoever ruled it: a script, or the title's own cycle.
///
/// Not by the title's release (`0x2370c10`): where the scene's weather is none of the cycle's at
/// this hour, that picks one by chance, fades to it for 45 s, and keeps the scene's forced all
/// the while. A scene begun in that time took it for a script's and gave it back for good; and
/// where it is one of the cycle's, the whole cycle is shifted to it.
unsafe fn restore_weather(
    base: usize,
    written: [u32; 3],
    before: snapshot::WeatherHold,
    same_world: bool,
) {
    if unsafe { snapshot::read_weather_rule(base) } != written {
        tracing::info!("scene-puppets: the weather is no longer the scene's; left as it is");
        return;
    }
    unsafe { snapshot::write_weather_hold(base, &before, same_world) };
    tracing::info!(
        forced_before = before.forced(),
        frozen_before = before.frozen(),
        same_world,
        "scene-puppets: weather given back"
    );
}

/// A thing of a clip, not one the player has placed in a scene of their own.
fn is_recorded_thing(puppet: &PuppetRecord) -> bool {
    puppet.actor_kind == ACTOR_PROP && (puppet.desc_flags & PUPPET_DESC_HIDE_LIVE_TWIN) != 0
}

/// What the animations need to know about one person of the scene.
fn presence(scene: Option<&ActiveLease>, lease_id: u64, puppet_id: u64) -> anims::Presence {
    let person = scene
        .filter(|l| l.lease_id == lease_id)
        .and_then(|l| l.puppets.iter().find(|p| p.puppet_id == puppet_id));
    match person.map(|p| p.phase) {
        None | Some(PuppetPhase::Failed) => anims::Presence::Gone,
        Some(PuppetPhase::Ready { seated_parent, .. }) if seated_parent != 0 => {
            anims::Presence::InVehicle
        }
        Some(PuppetPhase::Ready { handle, .. }) => anims::Presence::Ready(handle),
        Some(_) => anims::Presence::Coming,
    }
}

unsafe fn apply_root_transform(
    base: usize,
    handle: natives::EntityHandle,
    tf: &SceneTransform,
) {
    unsafe { move_root(base, handle, tf, false) };
}

/// `(entity, place*, u8, u8, u8 warp)`: the plain "stand there" inside the title's teleport.
/// The place is four numbers on a 16-byte boundary, metres of the world; the last does not
/// count (`[C]` `0x52ae150`, called so at `0x1cab497`).
const FN_ENTITY_SET_POSITION: usize = 0x052A_E150;
#[rustfmt::skip]
const FN_ENTITY_SET_POSITION_CODE: [u8; 39] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x58,
    0x40, 0x8A, 0xAC, 0x24, 0xC0, 0x00, 0x00, 0x00, 0x48, 0x89, 0xCE, 0x44, 0x89, 0xCB, 0x48, 0x89,
    0xD7, 0x89, 0xE8, 0x34, 0x01, 0xF6, 0x81,
];
/// Farther than this in one step is a jump in the clip, and a teleport after all.
const GLIDE_MAX_M: f32 = 3.0;

fn is_a_step(from: &SceneTransform, to: &SceneTransform) -> bool {
    let away: f32 = (0..3).map(|k| (to.pos[k] - from.pos[k]).powi(2)).sum();
    away <= GLIDE_MAX_M * GLIDE_MAX_M
}

#[repr(C, align(16))]
struct Place([f32; 4]);

type SetPositionFn = unsafe extern "system" fn(usize, *const Place, u8, u8, u8);

/// Moves a person or vehicle that stands at `from` to `to` without the title's teleport. `false`: not done,
/// the teleport has to do it.
///
/// # Safety
/// As `move_root`: script thread, GC mutator held, retail image at `base`.
unsafe fn glide_root(
    base: usize,
    handle: natives::EntityHandle,
    from: &SceneTransform,
    to: &SceneTransform,
    set_heading: bool,
) -> bool {
    static CODE_IS_KNOWN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !is_a_step(from, to) {
        return false;
    }
    // (`anims` has compared the title's lock and unlock.)
    let known = *CODE_IS_KNOWN.get_or_init(|| {
        let there = (base + FN_ENTITY_SET_POSITION) as *const [u8; 39];
        let known = anims::is_available()
            && unsafe { there.read_unaligned() } == FN_ENTITY_SET_POSITION_CODE;
        tracing::info!(known, "scene-puppets: recorded people and vehicles move without a teleport");
        known
    });
    if !known {
        return false;
    }
    if from == to {
        return true;
    }
    let entity = unsafe { natives::handle_to_entity(base, handle) };
    if !natives::plausible_ptr(entity) {
        return false;
    }
    if from.pos != to.pos {
        let place = Place([to.pos[0], to.pos[1], to.pos[2], 0.0]);
        let _title = unsafe { anims::LiveTitle::new(base) };
        let set: SetPositionFn = unsafe { std::mem::transmute(base + FN_ENTITY_SET_POSITION) };
        unsafe { set(entity, &place, 1, 1, 0) };
    }
    if from.axes != to.axes {
        let euler = natives::pack_vec3(natives::euler_from_basis(&to.axes));
        unsafe {
            if set_heading {
                let hdg = natives::heading_from_basis(&to.axes);
                natives::call_native(
                    base,
                    natives::NATIVE_SET_ENTITY_HEADING,
                    &[handle[0], handle[1], u64::from(hdg.to_bits())],
                    0,
                );
            }
            natives::call_native(
                base,
                natives::NATIVE_SET_ENTITY_ROTATION,
                &[handle[0], handle[1], euler[0], euler[1], 2, 0],
                0,
            );
        }
    }
    true
}

/// Farther than this from where it was put, a frozen vehicle has been moved by the title.
const PULLED_BACK_M: f32 = 0.1;

/// `XIAOHU_EDITOR_VEHICLE_GLIDE=0`: recorded vehicles are teleported at every tick, as before.
/// Gliding, they keep the place of the picture before, which the upscaler needs to follow them:
/// the teleport marks them as set down anew (`[C]` `0x52ae261`: the picture's number into the
/// drawn thing's `+0x42c`).
static VEHICLE_GLIDE: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
    !matches!(
        std::env::var("XIAOHU_EDITOR_VEHICLE_GLIDE")
            .as_deref()
            .map(str::trim),
        Ok("0" | "off" | "OFF" | "false" | "FALSE")
    )
});

/// `XIAOHU_EDITOR_POSE_KEEP_TASKS=1`: to find out whether being cleared at every tick
/// is what keeps the clothes of a recorded person from moving with the body.
static KEEP_POSED_TASKS: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var("XIAOHU_EDITOR_POSE_KEEP_TASKS").as_deref() == Ok("1"));

/// `keep_tasks`: slot 5 of the move. With 0 the title clears the person's tasks
/// (`0x01b74440` -> `0x01caad90` -> `0x01c97b40`), and with them any animation.
unsafe fn move_root(
    base: usize,
    handle: natives::EntityHandle,
    tf: &SceneTransform,
    keep_tasks: bool,
) {
    let pos = natives::pack_vec3(tf.pos);
    let hdg = natives::heading_from_basis(&tf.axes);
    let euler = natives::pack_vec3(natives::euler_from_basis(&tf.axes));
    unsafe {
        natives::call_native(
            base,
            natives::NATIVE_SET_ENTITY_COORDS_AND_HEADING,
            &[
                handle[0],
                handle[1],
                pos[0],
                pos[1],
                u64::from(hdg.to_bits()),
                u64::from(keep_tasks),
                0,
                0,
            ],
            0,
        );
        natives::call_native(
            base,
            natives::NATIVE_SET_ENTITY_ROTATION,
            &[handle[0], handle[1], euler[0], euler[1], 2, 0],
            0,
        );
    }
}

/// Clears cached seating and prop-attachment bindings whose parent puppet is no longer `Ready`,
/// returning handles of peds and props that should be held still until re-bound.
fn clear_stale_parent_bindings(
    puppets: &mut [PuppetRecord],
) -> (Vec<natives::EntityHandle>, Vec<natives::EntityHandle>) {
    let any_bound = puppets.iter().any(|p| {
        matches!(p.phase, PuppetPhase::Ready { seated_parent, .. } if seated_parent != 0)
            || (matches!(p.phase, PuppetPhase::Ready { .. }) && p.prop.attached.is_some())
    });
    if !any_bound {
        return (Vec::new(), Vec::new());
    }
    let ready_ids: Vec<u64> = puppets
        .iter()
        .filter_map(|p| matches!(p.phase, PuppetPhase::Ready { .. }).then_some(p.puppet_id))
        .collect();
    let mut unseated_peds = Vec::new();
    let mut detached_props = Vec::new();
    for puppet in puppets {
        if let PuppetPhase::Ready {
            handle,
            seated_parent,
            seated_slot,
            ..
        } = &mut puppet.phase
        {
            if *seated_parent != 0 && !ready_ids.contains(&*seated_parent) {
                *seated_parent = 0;
                *seated_slot = -3;
                unseated_peds.push(*handle);
            }
            if puppet
                .prop
                .attached
                .is_some_and(|a| !ready_ids.contains(&a.parent_puppet_id))
            {
                puppet.prop.attached = None;
                detached_props.push(*handle);
            }
        }
    }
    (unseated_peds, detached_props)
}

/// No weight, no collision: it stands where it is put.
unsafe fn hold_still(base: usize, handle: natives::EntityHandle) {
    unsafe {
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

unsafe fn make_puppet_inert(
    base: usize,
    actor_kind: u32,
    handle: natives::EntityHandle,
    outfit_or_flags: u32,
    desc_flags: u32,
) {
    unsafe {
        natives::call_native(
            base,
            natives::NATIVE_SET_ENTITY_AS_MISSION_ENTITY,
            &[handle[0], handle[1], 1, 1],
            0,
        );
        hold_still(base, handle);
        // It was in the world before it was known as ours, and then the theatre may have
        // hidden it with the people who live there.
        natives::call_native(
            base,
            natives::NATIVE_SET_ENTITY_VISIBLE,
            &[handle[0], handle[1], 1],
            0,
        );
        natives::call_native(
            base,
            natives::NATIVE_SET_ENTITY_INVINCIBLE,
            &[handle[0], handle[1], 1],
            0,
        );
        if actor_kind == ACTOR_PED {
            natives::call_native(
                base,
                natives::NATIVE_SET_BLOCKING_OF_NON_TEMPORARY_EVENTS,
                &[handle[0], handle[1], 1],
                0,
            );
            natives::call_native(
                base,
                natives::NATIVE_SET_PED_CAN_RAGDOLL,
                &[handle[0], handle[1], 0],
                0,
            );
            if (desc_flags & PUPPET_DESC_APPLY_OUTFIT) != 0 && outfit_or_flags != 0 {
                natives::call_native(
                    base,
                    natives::NATIVE_SET_PED_OUTFIT,
                    &[handle[0], handle[1], u64::from(outfit_or_flags)],
                    0,
                );
            }
        }
    }
}

unsafe fn delete_entity_handle(
    base: usize,
    actor_kind: u32,
    handle: &mut natives::EntityHandle,
) {
    if natives::is_null_handle(*handle) {
        return;
    }
    let exists =
        unsafe { natives::call_native(base, natives::NATIVE_DOES_ENTITY_EXIST, handle, 1)[0] != 0 };
    if !exists {
        *handle = [0, 0];
        return;
    }
    // Whatever went wrong before: the player is never one of ours.
    let player = unsafe { natives::call_native(base, natives::NATIVE_PLAYER_PED_ID, &[], 2) };
    if *handle == [player[0], player[1]] {
        tracing::error!("scene-puppets: an actor of the scene is the player; not deleted");
        *handle = [0, 0];
        return;
    }
    unsafe {
        natives::call_native(
            base,
            natives::NATIVE_SET_ENTITY_AS_MISSION_ENTITY,
            &[handle[0], handle[1], 1, 1],
            0,
        );
        let ptr = (handle as *mut natives::EntityHandle) as usize as u64;
        let del_rva = match actor_kind {
            ACTOR_PED => natives::NATIVE_DELETE_PED,
            ACTOR_VEHICLE => natives::NATIVE_DELETE_VEHICLE,
            // For a prop DELETE_ENTITY goes first: DELETE_OBJECT empties the handle
            // even when it leaves the object standing.
            _ => natives::NATIVE_DELETE_ENTITY,
        };
        natives::call_native(base, del_rva, &[ptr], 0);
        if actor_kind == ACTOR_PROP
            && !natives::is_null_handle(*handle)
            && natives::call_native(base, natives::NATIVE_DOES_ENTITY_EXIST, handle, 1)[0] != 0
        {
            natives::call_native(base, props::NATIVE_DELETE_OBJECT, &[ptr], 0);
        }
        // Fallback to DELETE_ENTITY if specialized deleter skipped it.
        if !natives::is_null_handle(*handle)
            && natives::call_native(base, natives::NATIVE_DOES_ENTITY_EXIST, handle, 1)[0] != 0
        {
            natives::call_native(base, natives::NATIVE_DELETE_ENTITY, &[ptr], 0);
        }
    }
    *handle = [0, 0];
}

/// Returns the type-specific streaming model-validation native RVA for a spawn kind
/// (`IS_MODEL_A_PED` `0x044604e0` for peds, `IS_MODEL_A_VEHICLE` `0x04460540` for vehicles).
/// Note: `0x044605a0` checks a secondary model flag (`BYTE [mi+0x52] & 2`) and returns
/// false for normal traffic vehicles, so we never call `0x044605a0`.
pub fn model_check_native_rva(spawn_kind: PuppetSpawnKind) -> Option<usize> {
    match spawn_kind {
        // Props have no streaming check of their own: the model's kind byte decides.
        PuppetSpawnKind::ClonePlayerPed | PuppetSpawnKind::CreateObject { .. } => None,
        PuppetSpawnKind::CreatePed { .. } => Some(natives::NATIVE_IS_MODEL_A_PED),
        PuppetSpawnKind::CreateVehicle { .. } => Some(natives::NATIVE_IS_MODEL_A_VEHICLE),
    }
}

/// A copy of the living player shows the recorded one only if it is the same character.
/// An unreadable model keeps the old way: copy whoever is there.
fn clone_shows_recorded_player(recorded_model: u64, played_model: u64) -> bool {
    recorded_model == 0 || played_model == 0 || recorded_model == played_model
}

fn copy_wears_recorded_outfit(recorded: u32, worn: Option<u32>) -> bool {
    recorded != 0 && worn == Some(recorded)
}

unsafe fn advance_puppet(
    base: usize,
    player_ped: natives::EntityHandle,
    live_types: Option<natives::LivePromiseTypes>,
    puppet: &mut PuppetRecord,
) -> Option<PendingDestroy> {
    match puppet.phase {
        PuppetPhase::QueuedModelLoad {
            mut requested,
            mut frames_waited,
        } => {
            if !requested
                && let PuppetSpawnKind::CreatePed { model_hash } = puppet.spawn_kind
                && (puppet.desc_flags & PUPPET_DESC_CLONE_PLAYER) != 0
            {
                let played = if natives::is_null_handle(player_ped) {
                    0
                } else {
                    unsafe {
                        natives::entity_model_hash(base, natives::handle_to_entity(base, player_ped))
                    }
                };
                if clone_shows_recorded_player(model_hash, played) {
                    puppet.spawn_kind = PuppetSpawnKind::ClonePlayerPed;
                    puppet.phase = PuppetPhase::QueuedSpawn;
                    return None;
                }
                tracing::info!(
                    puppet_id = puppet.puppet_id,
                    recorded = format_args!("{model_hash:#018x}"),
                    played = format_args!("{played:#018x}"),
                    "scene-puppets: another character was played in the clip; made from its own model"
                );
            }
            let model_hash = match puppet.spawn_kind {
                PuppetSpawnKind::CreatePed { model_hash }
                | PuppetSpawnKind::CreateVehicle { model_hash }
                | PuppetSpawnKind::CreateObject { model_hash } => model_hash,
                PuppetSpawnKind::ClonePlayerPed => {
                    puppet.phase = PuppetPhase::QueuedSpawn;
                    return None;
                }
            };
            if !requested {
                let check_rva = model_check_native_rva(puppet.spawn_kind);
                let valid = match check_rva {
                    Some(rva) => unsafe {
                        natives::call_native(base, rva, &[model_hash], 1)[0] != 0
                    },
                    None => unsafe { natives::model_info_kind_byte_by_hash(base, model_hash) }
                        .is_some_and(props::is_prop_model_kind),
                };
                if !valid {
                    tracing::warn!(
                        puppet_id = puppet.puppet_id,
                        kind = puppet.actor_kind,
                        check_rva = format_args!("{:#x}", check_rva.unwrap_or(0)),
                        model_hash = format_args!("{model_hash:#018x}"),
                        "scene-puppets: the title has no model of this kind under this hash"
                    );
                    puppet.phase = PuppetPhase::Failed;
                    return None;
                }
                unsafe {
                    natives::call_native(base, natives::NATIVE_REQUEST_MODEL, &[model_hash, 0], 0);
                }
                puppet.requested_model = Some(model_hash);
                requested = true;
            }
            let loaded = unsafe {
                natives::call_native(base, natives::NATIVE_HAS_MODEL_LOADED, &[model_hash], 1)[0]
                    != 0
            };
            if loaded {
                puppet.phase = PuppetPhase::QueuedSpawn;
            } else {
                frames_waited = frames_waited.saturating_add(1);
                if frames_waited >= MODEL_LOAD_TIMEOUT_FRAMES {
                    tracing::warn!(
                        puppet_id = puppet.puppet_id,
                        model_hash = format_args!("{model_hash:#018x}"),
                        "scene-puppets: model load timed out"
                    );
                    if let Some(m) = puppet.requested_model.take() {
                        unsafe {
                            natives::call_native(
                                base,
                                natives::NATIVE_SET_MODEL_AS_NO_LONGER_NEEDED,
                                &[m],
                                0,
                            );
                        }
                    }
                    puppet.phase = PuppetPhase::Failed;
                } else {
                    puppet.phase = PuppetPhase::QueuedModelLoad {
                        requested,
                        frames_waited,
                    };
                }
            }
        }
        PuppetPhase::QueuedSpawn => {
            let Some(types) = live_types else {
                // Current scrProgram does not expose a verified 0x48391b87 Promise dep;
                // wait for a tick that does rather than risking a mismatched type_id.
                return None;
            };
            if !promise_hook::has_free_slot() {
                return None;
            }
            let pos = natives::pack_vec3(puppet.initial.pos);
            let promise_ptr = match puppet.spawn_kind {
                PuppetSpawnKind::ClonePlayerPed => {
                    if natives::is_null_handle(player_ped) {
                        tracing::warn!(
                            puppet_id = puppet.puppet_id,
                            "scene-puppets: ClonePlayerPed failed (null player_ped handle)"
                        );
                        puppet.phase = PuppetPhase::Failed;
                        return None;
                    }
                    // Putting an outfit on resets everything the player chose piece by
                    // piece. The copy of a player who still wears what the clip shows
                    // keeps the clothes it was copied with.
                    let worn = unsafe {
                        super::snapshot::ped_equipped_clothing(
                            base,
                            natives::handle_to_entity(base, player_ped),
                        )
                    };
                    if copy_wears_recorded_outfit(puppet.outfit_or_flags, worn) {
                        puppet.desc_flags &= !PUPPET_DESC_APPLY_OUTFIT;
                        puppet.applied_appearance =
                            Some(appearance::build_ped_appearance(Some(puppet.outfit_or_flags)));
                    }
                    tracing::info!(
                        puppet_id = puppet.puppet_id,
                        recorded_outfit = format_args!("{:#010x}", puppet.outfit_or_flags),
                        worn_outfit = format_args!("{:#010x}", worn.unwrap_or(0)),
                        keeps_own_clothes = (puppet.desc_flags & PUPPET_DESC_APPLY_OUTFIT) == 0,
                        "scene-puppets: copy of the player"
                    );
                    let args = [
                        player_ped[0],
                        player_ped[1],
                        1u64, // bMissionEntity
                        0u64, // bNet
                        0u64,
                        1u64, // bLinkBlends
                        0u64, // cancel token
                        u64::from(types.ped_type_id),
                    ];
                    unsafe { natives::call_native(base, natives::NATIVE_CLONE_PED, &args, 1)[0] as usize }
                }
                PuppetSpawnKind::CreatePed { model_hash } => {
                    // 64-bit `CREATE_PED` (`0x04bc8cf0`, hash `0x84fac91ed5fe7b56`, 14->1 Promise<Ped>*).
                    let mut args = natives::build_create_ped_args(
                        model_hash,
                        &puppet.initial,
                        types.ped_type_id,
                    );
                    let wanted = puppet.outfit_or_flags;
                    let outfit = super::snapshot::SAME_CLOTHES
                        .then(|| unsafe { natives::outfit_key(base, model_hash, wanted) })
                        .flatten();
                    if let Some(key) = outfit {
                        natives::dress(&mut args, key);
                    }
                    if wanted != 0 {
                        tracing::info!(
                            puppet_id = puppet.puppet_id,
                            recorded_outfit = format_args!("{wanted:#010x}"),
                            // false: an older recording, or another character's number.
                            found = outfit.is_some(),
                            "scene-puppets: a recorded person's clothes"
                        );
                    }
                    unsafe { natives::call_native(base, natives::NATIVE_CREATE_PED, &args, 1)[0] as usize }
                }
                PuppetSpawnKind::CreateObject { model_hash } => {
                    let args = props::build_create_object_args(
                        model_hash,
                        &puppet.initial,
                        types.ped_type_id,
                    );
                    unsafe {
                        natives::call_native(
                            base,
                            props::NATIVE_CREATE_OBJECT_NO_OFFSET,
                            &args,
                            1,
                        )[0] as usize
                    }
                }
                PuppetSpawnKind::CreateVehicle { model_hash } => {
                    // Primary: CREATE_VEHICLE_REQUEST_EX (`0x04a80260`, 14->1 Promise<Vehicle>*
                    // accepting the full 64-bit model hash from [mi+0x60] and veh_type_id = base+2810).
                    let args = natives::build_create_vehicle_ex_args(
                        model_hash,
                        &puppet.initial,
                        types.veh_type_id,
                    );
                    let p = unsafe {
                        natives::call_native(
                            base,
                            natives::NATIVE_CREATE_VEHICLE_REQUEST_EX,
                            &args,
                            1,
                        )[0] as usize
                    };
                    if !natives::plausible_ptr(p) {
                        // Fallback: handle-based vehicle request (`0x04a80330` -> `0x04a811a0` -> `0x04a87610`).
                        let dir = natives::pack_vec3(puppet.initial.axes[1]);
                        let zero = natives::pack_vec3([0.0; 3]);
                        let fb_args = [model_hash, pos[0], pos[1], dir[0], dir[1], zero[0], zero[1]];
                        let req_id = unsafe {
                            natives::call_native(
                                base,
                                natives::NATIVE_CREATE_VEHICLE_HANDLE_REQ,
                                &fb_args,
                                1,
                            )[0] as i32
                        };
                        if req_id > 0 {
                            puppet.phase = PuppetPhase::WaitingVehicleHandleReq {
                                req_id,
                                frames_waited: 0,
                            };
                        } else {
                            tracing::warn!(
                                puppet_id = puppet.puppet_id,
                                model_hash = format_args!("{model_hash:#018x}"),
                                req_id,
                                "scene-puppets: CreateVehicle returned null promise and fallback req failed"
                            );
                            puppet.phase = PuppetPhase::Failed;
                        }
                        return None;
                    }
                    p
                }
            };
            if !natives::plausible_ptr(promise_ptr) {
                tracing::warn!(
                    puppet_id = puppet.puppet_id,
                    kind = puppet.actor_kind,
                    spawn_kind = ?puppet.spawn_kind,
                    promise_ptr = format_args!("{promise_ptr:#x}"),
                    "scene-puppets: spawn native returned null/invalid Promise pointer"
                );
                puppet.phase = PuppetPhase::Failed;
                return None;
            }
            let gc_root = unsafe { natives::add_gc_root(base, promise_ptr) };
            let Some(capture_ticket) = promise_hook::register_pending(gc_root, promise_ptr) else {
                unsafe { natives::rel_gc_root(base, gc_root) };
                tracing::warn!(
                    puppet_id = puppet.puppet_id,
                    kind = puppet.actor_kind,
                    spawn_kind = ?puppet.spawn_kind,
                    "scene-puppets: promise_hook::register_pending table full"
                );
                puppet.phase = PuppetPhase::Failed;
                return None;
            };
            puppet.phase = PuppetPhase::WaitingPromise {
                promise_ptr,
                gc_root,
                capture_ticket,
                frames_waited: 0,
            };
        }
        PuppetPhase::WaitingPromise {
            mut promise_ptr,
            gc_root,
            capture_ticket,
            mut frames_waited,
        } => {
            frames_waited = frames_waited.saturating_add(1);
            let live_ptr = unsafe { natives::resolve_gc_root(base, gc_root) };
            if let Some(p) = live_ptr {
                promise_ptr = p;
            }
            // Primary path: synchronous capture from 0x672280!
            if let Some(cap) = promise_hook::take_captured(capture_ticket, live_ptr) {
                unsafe { natives::rel_gc_root(base, gc_root) };
                if let Some(m) = puppet.requested_model.take() {
                    unsafe {
                        natives::call_native(
                            base,
                            natives::NATIVE_SET_MODEL_AS_NO_LONGER_NEEDED,
                            &[m],
                            0,
                        );
                    }
                }
                let handle = cap.handle;
                let exists = !natives::is_null_handle(handle)
                    && unsafe {
                        natives::call_native(base, natives::NATIVE_DOES_ENTITY_EXIST, &handle, 1)[0]
                            != 0
                    };
                if exists {
                    let entity_ptr = unsafe { natives::handle_to_entity(base, handle) };
                    unsafe {
                        make_puppet_inert(
                            base,
                            puppet.actor_kind,
                            handle,
                            puppet.outfit_or_flags,
                            puppet.desc_flags,
                        );
                        apply_root_transform(base, handle, &puppet.initial);
                    }
                    puppet.phase = PuppetPhase::Ready {
                        handle,
                        entity_ptr,
                        inert_applied: true,
                        outfit_applied: true,
                        visible: true,
                        seated_parent: 0,
                        seated_slot: -3,
                        captured_via_hook: true,
                    };
                } else {
                    tracing::warn!(
                        puppet_id = puppet.puppet_id,
                        handle = format_args!("{:#018x}:{:#018x}", handle[0], handle[1]),
                        "scene-puppets: hook-captured handle failed DOES_ENTITY_EXIST"
                    );
                    puppet.phase = PuppetPhase::Failed;
                }
                return None;
            }
            // Secondary check: promise cancelled/failed/completed without hitting 0x672280. Only
            // through a live root: without one there is no telling where the promise is now, and
            // what lies at its old place may be another's, with somebody of the title's in it.
            let state = match live_ptr {
                Some(p) => unsafe { natives::read_u8(p + natives::PROMISE_STATE_OFF) },
                None => 0,
            };
            if state == natives::PROMISE_STATE_COMPLETE {
                // Fallback direct read if completion took callback path 0x6722e7.
                let h = [
                    unsafe { natives::read_u64(promise_ptr + 0x28) },
                    unsafe { natives::read_u64(promise_ptr + 0x30) },
                ];
                promise_hook::cancel(capture_ticket);
                unsafe { natives::rel_gc_root(base, gc_root) };
                if let Some(m) = puppet.requested_model.take() {
                    unsafe {
                        natives::call_native(
                            base,
                            natives::NATIVE_SET_MODEL_AS_NO_LONGER_NEEDED,
                            &[m],
                            0,
                        );
                    }
                }
                let exists = !natives::is_null_handle(h)
                    && unsafe {
                        natives::call_native(base, natives::NATIVE_DOES_ENTITY_EXIST, &h, 1)[0] != 0
                    }
                    && !unsafe { natives::is_the_players(base, h) };
                if exists {
                    let entity_ptr = unsafe { natives::handle_to_entity(base, h) };
                    unsafe {
                        make_puppet_inert(
                            base,
                            puppet.actor_kind,
                            h,
                            puppet.outfit_or_flags,
                            puppet.desc_flags,
                        );
                        apply_root_transform(base, h, &puppet.initial);
                    }
                    puppet.phase = PuppetPhase::Ready {
                        handle: h,
                        entity_ptr,
                        inert_applied: true,
                        outfit_applied: true,
                        visible: true,
                        seated_parent: 0,
                        seated_slot: -3,
                        captured_via_hook: false,
                    };
                } else {
                    tracing::warn!(
                        puppet_id = puppet.puppet_id,
                        kind = puppet.actor_kind,
                        spawn_kind = ?puppet.spawn_kind,
                        handle = format_args!("{:#018x}:{:#018x}", h[0], h[1]),
                        "scene-puppets: completed promise handle failed DOES_ENTITY_EXIST, or is the player's"
                    );
                    puppet.phase = PuppetPhase::Failed;
                }
            } else if frames_waited >= PROMISE_TIMEOUT_FRAMES
                && state != natives::PROMISE_STATE_CANCELLED
                && state != natives::PROMISE_STATE_FAILED
            {
                tracing::warn!(
                    puppet_id = puppet.puppet_id,
                    kind = puppet.actor_kind,
                    spawn_kind = ?puppet.spawn_kind,
                    promise_state = state,
                    frames_waited,
                    "scene-puppets: promise timed out"
                );
                let late = PendingDestroy::of(puppet);
                puppet.requested_model = None;
                puppet.phase = PuppetPhase::Failed;
                return late;
            } else if state == natives::PROMISE_STATE_CANCELLED
                || state == natives::PROMISE_STATE_FAILED
            {
                tracing::warn!(
                    puppet_id = puppet.puppet_id,
                    kind = puppet.actor_kind,
                    spawn_kind = ?puppet.spawn_kind,
                    promise_state = state,
                    frames_waited,
                    "scene-puppets: promise cancelled or failed"
                );
                promise_hook::cancel(capture_ticket);
                unsafe { natives::rel_gc_root(base, gc_root) };
                if let Some(m) = puppet.requested_model.take() {
                    unsafe {
                        natives::call_native(
                            base,
                            natives::NATIVE_SET_MODEL_AS_NO_LONGER_NEEDED,
                            &[m],
                            0,
                        );
                    }
                }
                puppet.phase = PuppetPhase::Failed;
            } else {
                puppet.phase = PuppetPhase::WaitingPromise {
                    promise_ptr,
                    gc_root,
                    capture_ticket,
                    frames_waited,
                };
            }
        }
        PuppetPhase::WaitingVehicleHandleReq {
            req_id,
            mut frames_waited,
        } => {
            frames_waited = frames_waited.saturating_add(1);
            let exists_req = unsafe {
                natives::call_native(
                    base,
                    natives::NATIVE_DOES_VEH_OBJ_REQUEST_EXIST,
                    &[req_id as i64 as u64],
                    1,
                )[0] != 0
            };
            if exists_req {
                let r = unsafe {
                    natives::call_native(
                        base,
                        natives::NATIVE_GET_VEHICLE_FROM_REQUEST,
                        &[req_id as i64 as u64],
                        2,
                    )
                };
                let h = [r[0], r[1]];
                if !natives::is_null_handle(h)
                    && unsafe {
                        natives::call_native(base, natives::NATIVE_DOES_ENTITY_EXIST, &h, 1)[0] != 0
                    }
                {
                    if let Some(m) = puppet.requested_model.take() {
                        unsafe {
                            natives::call_native(
                                base,
                                natives::NATIVE_SET_MODEL_AS_NO_LONGER_NEEDED,
                                &[m],
                                0,
                            );
                        }
                    }
                    let entity_ptr = unsafe { natives::handle_to_entity(base, h) };
                    unsafe {
                        make_puppet_inert(
                            base,
                            puppet.actor_kind,
                            h,
                            puppet.outfit_or_flags,
                            puppet.desc_flags,
                        );
                        apply_root_transform(base, h, &puppet.initial);
                    }
                    puppet.phase = PuppetPhase::Ready {
                        handle: h,
                        entity_ptr,
                        inert_applied: true,
                        outfit_applied: true,
                        visible: true,
                        seated_parent: 0,
                        seated_slot: -3,
                        captured_via_hook: false,
                    };
                    return None;
                }
            }
            if frames_waited >= PROMISE_TIMEOUT_FRAMES {
                tracing::warn!(
                    puppet_id = puppet.puppet_id,
                    spawn_kind = ?puppet.spawn_kind,
                    req_id,
                    frames_waited,
                    "scene-puppets: vehicle handle request timed out"
                );
                let late = PendingDestroy::of(puppet);
                puppet.requested_model = None;
                puppet.phase = PuppetPhase::Failed;
                return late;
            } else {
                puppet.phase = PuppetPhase::WaitingVehicleHandleReq {
                    req_id,
                    frames_waited,
                };
            }
        }
        PuppetPhase::Ready { handle, .. } => {
            let alive = unsafe {
                natives::call_native(base, natives::NATIVE_DOES_ENTITY_EXIST, &handle, 1)[0] != 0
            };
            if !alive {
                tracing::warn!(
                    puppet_id = puppet.puppet_id,
                    kind = puppet.actor_kind,
                    spawn_kind = ?puppet.spawn_kind,
                    handle = format_args!("{:#018x}:{:#018x}", handle[0], handle[1]),
                    made_anew = puppet.made_anew,
                    "scene-puppets: ready puppet handle ceased to exist"
                );
                if !puppet.make_anew() {
                    puppet.phase = PuppetPhase::Failed;
                }
            }
        }
        PuppetPhase::Failed => {}
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_its_mod_has_lost_does_not_keep_the_saves_shut_for_good() {
        let tick = std::time::Duration::from_millis(20);
        let mut m = SceneLeaseManager::new();
        assert!(!m.is_forgotten(tick), "no scene");
        let id = m.enter_lease(7, 7, 0, 1, |_| Ok(())).unwrap();
        let most = (FORGOTTEN_AFTER.as_millis() / tick.as_millis()) as usize;
        assert!((1..most).all(|_| !m.is_forgotten(tick)));
        assert!(m.stage_frame(id, 1, &[], None, 0, 0, 0.0), "a frame at the last moment");
        // The PC slept for a night.
        assert!(!m.is_forgotten(std::time::Duration::from_secs(30_000)));
        assert!((1..most).any(|_| m.is_forgotten(tick)));
        assert!(m.exit_lease(id, |_| {}));
        assert!(!m.is_forgotten(tick));
    }

    #[test]
    fn a_scene_brings_its_hour_and_not_its_date() {
        let own = [3, 14, 5, 2027, 21, 40, 7, 500];
        let clip = [1, 2, 0, 2028, 6, 15, 30, 250];
        assert_eq!(on_the_players_day(clip, Some(own)), [3, 14, 5, 2027, 6, 15, 30, 250]);
        assert_eq!(on_the_players_day(own, Some(own)), own);
        // No date of the player's is known: the scene's own is at least one.
        assert_eq!(on_the_players_day(clip, None), clip);
        assert_eq!(on_the_players_day(clip, Some([0; 8])), clip);
    }

    #[test]
    fn only_a_jump_in_the_clip_is_a_teleport() {
        let at = |x: f32, z: f32| SceneTransform {
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            pos: [-2400.0 + x, -5665.0, 3.8 + z],
        };
        assert!(is_a_step(&at(0.0, 0.0), &at(0.0, 0.0)));
        assert!(is_a_step(&at(0.0, 0.0), &at(0.3, 0.1)));
        assert!(!is_a_step(&at(0.0, 0.0), &at(2.5, 2.5)));
        assert!(!is_a_step(&at(0.0, 0.0), &at(f32::NAN, 0.0)));
        assert_eq!(std::mem::align_of::<Place>(), 16);
    }

    fn valid_tf(x: f32) -> SceneTransform {
        SceneTransform {
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            pos: [x, -5600.0, 4.0],
        }
    }

    fn ped_desc(model_hash: u64) -> PuppetDesc {
        PuppetDesc {
            size: size_of::<PuppetDesc>() as u32,
            kind: ACTOR_PED,
            model_hash,
            outfit_or_flags: 0,
            desc_flags: 0,
            initial: valid_tf(-2390.0),
        }
    }

    #[test]
    fn lease_lifetime_single_active_epoch_match_and_teardown() {
        let mut mgr = SceneLeaseManager::new();
        let mut gate_closed = false;

        // Zero or mismatched epoch refused.
        assert!(mgr.enter_lease(0, 7, 0, 0x1000, |_| Ok(())).is_none());
        assert!(mgr.enter_lease(6, 7, 0, 0x1000, |_| Ok(())).is_none());

        // Save gate refusal blocks enter.
        assert!(
            mgr.enter_lease(7, 7, 0, 0x1000, |_| Err(save_gate::GateRefusal::TitleSaveInFlight))
                .is_none()
        );

        // Clean enter succeeds.
        let lease_id = mgr
            .enter_lease(7, 7, 0, 0x1000, |_| {
                gate_closed = true;
                Ok(())
            })
            .unwrap();
        assert!(gate_closed);

        // Second concurrent lease refused.
        assert!(mgr.enter_lease(7, 7, 0, 0x2000, |_| Ok(())).is_none());

        // Create two puppets: clone ped + vehicle.
        let p1 = mgr.puppet_create(lease_id, &ped_desc(0)).unwrap();
        let vdesc = PuppetDesc {
            size: size_of::<PuppetDesc>() as u32,
            kind: ACTOR_VEHICLE,
            model_hash: 0xdead_beef,
            outfit_or_flags: 0,
            desc_flags: 0,
            initial: valid_tf(-2385.0),
        };
        let p2 = mgr.puppet_create(lease_id, &vdesc).unwrap();
        assert_eq!(mgr.puppet_status(lease_id, p1), 0);
        assert_eq!(mgr.puppet_status(lease_id, p2), 0);
        assert_eq!(mgr.puppet_status(lease_id + 1, p1), -1);

        // Simulate p1 becoming Ready so teardown has a live handle to delete.
        mgr.active_lease_mut().unwrap().puppets[0].phase = PuppetPhase::Ready {
            handle: [0x1111, 0x2222],
            entity_ptr: 0x5000,
            inert_applied: true,
            outfit_applied: true,
            visible: true,
            seated_parent: 0,
            seated_slot: -3,
            captured_via_hook: true,
        };
        assert_eq!(mgr.puppet_status(lease_id, p1), 1);

        // Wrong owner cannot trigger owner teardown.
        assert!(!mgr.teardown_for_owner(0x9999, |_| gate_closed = false));
        assert!(gate_closed);

        // Faulting owner tears down lease, queues puppet deletion, and reopens save gate.
        assert!(mgr.teardown_for_owner(0x1000, |_| gate_closed = false));
        assert!(!gate_closed);
        assert!(mgr.active_lease().is_none());
        assert_eq!(mgr.pending_destroy_len(), 1);
        assert_eq!(mgr.puppet_status(lease_id, p1), -1);
    }

    #[test]
    fn stage_frame_validates_lease_transforms_and_capacity() {
        let mut mgr = SceneLeaseManager::new();
        let lease_id = mgr.enter_lease(9, 9, 0, 0x1000, |_| Ok(())).unwrap();
        let p1 = mgr.puppet_create(lease_id, &ped_desc(0)).unwrap();

        let good_pose = PuppetPose {
            puppet_id: p1,
            visible: 1,
            bone_count: 0,
            transform: valid_tf(-2391.0),
            bones: std::ptr::null(),
            parent_puppet_id: 0,
            seat_or_slot: -3,
            pose_flags: 0,
        };
        assert!(mgr.stage_frame(lease_id, 1, &[good_pose], None, 0, 0, 0.0));
        assert!(!mgr.stage_frame(lease_id + 1, 2, &[good_pose], None, 0, 0, 0.0));

        let mut bad_pose = good_pose;
        bad_pose.transform.pos[0] = f32::NAN;
        assert!(!mgr.stage_frame(lease_id, 3, &[bad_pose], None, 0, 0, 0.0));
        assert!(!mgr.stage_frame(lease_id, 4, &[good_pose], None, 1, 2, f32::NAN));

        assert!(mgr.exit_lease(lease_id, |_| {}));
        assert!(!mgr.exit_lease(lease_id, |_| {}));
    }

    #[test]
    fn a_scene_knows_the_places_it_plays_at() {
        let mut mgr = SceneLeaseManager::new();
        assert!(mgr.places(75.0, 8).is_empty());
        let lease_id = mgr.enter_lease(9, 9, 0, 0x1000, |_| Ok(())).unwrap();
        let mut near = ped_desc(0);
        near.initial = valid_tf(-2380.0);
        let near = mgr.puppet_create(lease_id, &near).unwrap();
        let mut far = ped_desc(0);
        far.initial = valid_tf(100.0);
        mgr.puppet_create(lease_id, &far).unwrap();
        let xs = |mgr: &SceneLeaseManager, most| -> Vec<f32> {
            mgr.places(75.0, most).iter().map(|p| p[0]).collect()
        };
        assert_eq!(xs(&mgr, 8), [-2380.0, 100.0], "before the first frame: where they begin");
        let moved = PuppetPose {
            puppet_id: near,
            visible: 1,
            bone_count: 0,
            transform: valid_tf(-900.0),
            bones: std::ptr::null(),
            parent_puppet_id: 0,
            seat_or_slot: -3,
            pose_flags: 0,
        };
        assert!(mgr.stage_frame(lease_id, 1, &[moved], None, 0, 0, 0.0));
        assert_eq!(xs(&mgr, 1), [-900.0], "the frame's own come first");
        assert_eq!(xs(&mgr, 8), [-900.0, -2380.0, 100.0]);
    }

    #[test]
    fn puppet_create_rejects_bad_size_zero_vehicle_hash_and_overflow() {
        let mut mgr = SceneLeaseManager::new();
        let lease_id = mgr.enter_lease(1, 1, 0, 0x1000, |_| Ok(())).unwrap();

        let mut bad_size = ped_desc(0);
        bad_size.size = 12;
        assert!(mgr.puppet_create(lease_id, &bad_size).is_none());

        let bad_veh = PuppetDesc {
            size: size_of::<PuppetDesc>() as u32,
            kind: ACTOR_VEHICLE,
            model_hash: 0,
            outfit_or_flags: 0,
            desc_flags: 0,
            initial: valid_tf(-2390.0),
        };
        assert!(mgr.puppet_create(lease_id, &bad_veh).is_none());

        for _ in 0..MAX_PUPPETS_PER_LEASE {
            assert!(mgr.puppet_create(lease_id, &ped_desc(0)).is_some());
        }
        assert!(mgr.puppet_create(lease_id, &ped_desc(0)).is_none());
    }

    #[test]
    fn pending_promise_destroy_preserves_gc_root_ticket_and_model_for_cleanup() {
        let mut mgr = SceneLeaseManager::new();
        let lease_id = mgr.enter_lease(3, 3, 0, 0x3000, |_| Ok(())).unwrap();
        let pid = mgr.puppet_create(lease_id, &ped_desc(0x1234)).unwrap();
        {
            let p = &mut mgr.active_lease_mut().unwrap().puppets[0];
            p.requested_model = Some(0x1234);
            p.phase = PuppetPhase::WaitingPromise {
                promise_ptr: 0x8000,
                gc_root: 11,
                capture_ticket: 77,
                frames_waited: 2,
            };
        }
        assert_eq!(mgr.puppet_status(lease_id, pid), 0);
        assert!(mgr.teardown_any(|_| {}));
        assert_eq!(mgr.pending_destroy_len(), 1);
        let pd = mgr.pending_destroy[0];
        assert_eq!(pd.gc_root, 11);
        assert_eq!(pd.capture_ticket, 77);
        assert_eq!(pd.requested_model, Some(0x1234));
        assert_eq!(pd.late, LateActor::Promise { promise_ptr: 0x8000 });
        assert!(!mgr.world_is_put_right(), "the title may still bring the actor");
    }

    #[test]
    fn an_actor_on_its_way_is_kept_track_of_when_its_puppet_goes() {
        let mut mgr = SceneLeaseManager::new();
        let lease_id = mgr.enter_lease(3, 3, 0, 0x3000, |_| Ok(())).unwrap();
        let pid = mgr.puppet_create(lease_id, &ped_desc(0x1234)).unwrap();
        mgr.active_lease_mut().unwrap().puppets[0].phase =
            PuppetPhase::WaitingVehicleHandleReq { req_id: 9, frames_waited: 1 };
        assert!(mgr.puppet_destroy(lease_id, pid));
        assert_eq!(mgr.pending_destroy_len(), 1);
        assert_eq!(mgr.pending_destroy[0].late, LateActor::VehicleRequest { req_id: 9 });
        // After a load nothing is waited for, and no root of the old world is touched.
        mgr.pending_destroy[0].gc_root = 5;
        mgr.pending_destroy[0].forget_promise();
        assert_eq!(mgr.pending_destroy[0].late, LateActor::None);
        assert_eq!(mgr.pending_destroy[0].gc_root, -1);
        // One that was never asked for leaves nothing behind.
        let pid = mgr.puppet_create(lease_id, &ped_desc(0)).unwrap();
        assert!(mgr.puppet_destroy(lease_id, pid));
        assert_eq!(mgr.pending_destroy_len(), 1);
        assert!(!mgr.world_is_put_right());
        mgr.pending_destroy.clear();
        assert!(!mgr.world_is_put_right(), "the lease lives");
        assert!(mgr.exit_lease(lease_id, |_| {}));
        assert!(mgr.world_is_put_right());
    }

    #[test]
    fn an_actor_that_does_not_come_shuts_the_saves_for_seconds_only() {
        let mut mgr = SceneLeaseManager::new();
        mgr.pending_destroy.push(PendingDestroy {
            puppet_id: 1,
            actor_kind: ACTOR_PED,
            handle: [0, 0],
            gc_root: -1,
            capture_ticket: 0,
            requested_model: None,
            late: LateActor::Promise { promise_ptr: 0x1000 },
            ticks_waited: LATE_ACTOR_SHUTS_SAVES_TICKS - 1,
        });
        assert!(!mgr.world_is_put_right());
        mgr.pending_destroy[0].ticks_waited += 1;
        assert!(mgr.world_is_put_right());
        assert_eq!(mgr.pending_destroy_len(), 1, "still waited for, and deleted if it comes");
        // One that is there has to go first, however long it takes.
        mgr.pending_destroy[0].late = LateActor::None;
        assert!(!mgr.world_is_put_right());
    }

    #[test]
    fn a_scene_right_after_another_keeps_the_players_clock_not_the_scenes() {
        let players = [5, 28, 5, 2019, 17, 26, 36, 0];
        let scenes = [2, 4, 11, 2021, 3, 0, 0, 0];
        let mut mgr = SceneLeaseManager::new();
        let first = mgr.enter_lease(1, 1, 0, 0x1000, |_| Ok(())).unwrap();
        mgr.record_initial_clock(first, players, false);
        {
            let lease = mgr.active_lease_mut().unwrap();
            (lease.calendar_overridden, lease.clock_paused) = (true, true);
            lease.written_calendar = Some(scenes);
        }
        assert!(mgr.exit_lease(first, |_| {}));
        // No script tick in between: the clock still shows the scene's time, and stands.
        let second = mgr.enter_lease(1, 1, 0, 0x1000, |_| Ok(())).unwrap();
        mgr.record_initial_clock(second, scenes, true);
        let lease = mgr.active_lease().unwrap();
        assert_eq!(lease.saved_calendar, Some(players));
        assert_eq!(lease.saved_clock_paused, Some(false));
        // Nor does a second scene that left the clock alone lose what the first one owes.
        assert!(mgr.exit_lease(second, |_| {}));
        let owed = mgr.pending_cleanup();
        assert_eq!(owed.restore_calendar, Some(players));
        assert_eq!(owed.written_calendar, Some(scenes));
    }

    #[test]
    fn stage_frame_accepts_calendar_and_clamps_weather_blend() {
        let mut mgr = SceneLeaseManager::new();
        let lease_id = mgr.enter_lease(5, 5, 0, 0x4000, |_| Ok(())).unwrap();
        let cal = [1, 15, 5, 2026, 14, 30, 0, 250];
        assert!(mgr.stage_frame(lease_id, 99, &[], Some(cal), 0x1111, 0x2222, 1.75));
        let staged = mgr.active_lease().unwrap().staged.as_ref().unwrap();
        assert_eq!(staged.sample_serial, 99);
        assert_eq!(staged.calendar, Some(cal));
        assert_eq!(staged.weather, Some((0x1111, 0x2222, 1.0)));

        // A clock that is none is left out, the frame is taken.
        for bad in [[1, 15, 12, 2026, 14, 30, 0, 0], [1, 0, 5, 2026, 14, 30, 0, 0], [i32::MIN; 8]] {
            assert!(mgr.stage_frame(lease_id, 99, &[], Some(bad), 0, 0, 0.0));
            assert_eq!(mgr.active_lease().unwrap().staged.as_ref().unwrap().calendar, None);
        }

        // Zero weather hashes leave weather unchanged (None).
        assert!(mgr.stage_frame(lease_id, 100, &[], None, 0, 0, 0.5));
        let staged2 = mgr.active_lease().unwrap().staged.as_ref().unwrap();
        assert_eq!(staged2.calendar, None);
        assert_eq!(staged2.weather, None);
    }

    #[test]
    fn a_recorded_player_is_copied_only_as_the_same_character_in_the_same_clothes() {
        assert!(clone_shows_recorded_player(7, 7));
        assert!(!clone_shows_recorded_player(7, 8));
        assert!(clone_shows_recorded_player(7, 0));
        assert!(copy_wears_recorded_outfit(0x1234, Some(0x1234)));
        assert!(!copy_wears_recorded_outfit(0x1234, Some(0x4321)));
        assert!(!copy_wears_recorded_outfit(0x1234, None));
        assert!(!copy_wears_recorded_outfit(0, Some(0)));

        let mut mgr = SceneLeaseManager::new();
        let lease_id = mgr.enter_lease(7, 7, 0, 0x5000, |_| Ok(())).unwrap();
        let mut desc = ped_desc(0x1122_3344_5566_7788);
        desc.desc_flags |= PUPPET_DESC_CLONE_PLAYER;
        mgr.puppet_create(lease_id, &desc).unwrap();
        mgr.puppet_create(lease_id, &ped_desc(0)).unwrap();
        let puppets = &mgr.active_lease().unwrap().puppets;
        // Decided on the script tick, where the living player can be looked at.
        assert!(matches!(
            puppets[0].spawn_kind,
            PuppetSpawnKind::CreatePed { model_hash: 0x1122_3344_5566_7788 }
        ));
        assert_eq!(puppets[1].spawn_kind, PuppetSpawnKind::ClonePlayerPed);
    }

    #[test]
    fn model_check_native_selects_type_specific_streaming_validators() {
        assert_eq!(
            model_check_native_rva(PuppetSpawnKind::ClonePlayerPed),
            None
        );
        assert_eq!(
            model_check_native_rva(PuppetSpawnKind::CreatePed {
                model_hash: 0x1122_3344_5566_7788
            }),
            Some(natives::NATIVE_IS_MODEL_A_PED)
        );
        assert_eq!(
            model_check_native_rva(PuppetSpawnKind::CreateVehicle {
                model_hash: 0xf6a2_671d_b763_f034
            }),
            Some(natives::NATIVE_IS_MODEL_A_VEHICLE)
        );
        assert_eq!(
            model_check_native_rva(PuppetSpawnKind::CreateObject { model_hash: 1 }),
            None
        );
    }

    #[test]
    fn stage_frame_validates_bone_qts_and_gates_overrides_to_ready_puppets() {
        let mut mgr = SceneLeaseManager::new();
        let lease_id = mgr.enter_lease(7, 7, 0, 0x5000, |_| Ok(())).unwrap();
        let pid_ready = mgr.puppet_create(lease_id, &ped_desc(0)).unwrap();
        let pid_pending = mgr.puppet_create(lease_id, &ped_desc(0)).unwrap();

        // Mark only `pid_ready` as Ready with an entity pointer.
        mgr.active_lease_mut().unwrap().puppets[0].phase = PuppetPhase::Ready {
            handle: [1, 2],
            entity_ptr: 0x0000_0200_1111_0000,
            inert_applied: true,
            outfit_applied: true,
            visible: true,
            seated_parent: 0,
            seated_slot: -3,
            captured_via_hook: true,
        };

        let valid_bones = [
            BoneQts {
                quat: [0.0, 0.0, 0.0, 1.0],
                trans: [0.0, 0.0, 0.0],
                pad0: 0.0,
                scale: [1.0, 1.0, 1.0],
                pad1: 0.0,
            };
            5
        ];

        // Null pointer with non-zero bone_count rejected.
        let bad_null = PuppetPose {
            puppet_id: pid_ready,
            visible: 1,
            bone_count: 5,
            transform: valid_tf(-2390.0),
            bones: std::ptr::null(),
            parent_puppet_id: 0,
            seat_or_slot: -3,
            pose_flags: 0,
        };
        assert!(!mgr.stage_frame(lease_id, 1, &[bad_null], None, 0, 0, 0.0));

        // Over MAX_QTS_PER_ENTITY rejected.
        let bad_count = PuppetPose {
            bone_count: (pose::MAX_QTS_PER_ENTITY + 1) as u32,
            bones: valid_bones.as_ptr(),
            ..bad_null
        };
        assert!(!mgr.stage_frame(lease_id, 2, &[bad_count], None, 0, 0, 0.0));

        // NaN quaternion rejected.
        let mut nan_bones = valid_bones;
        nan_bones[2].quat[0] = f32::NAN;
        let bad_nan = PuppetPose {
            bone_count: nan_bones.len() as u32,
            bones: nan_bones.as_ptr(),
            ..bad_null
        };
        assert!(!mgr.stage_frame(lease_id, 3, &[bad_nan], None, 0, 0, 0.0));

        // Valid bone override staged for both puppets; only ready host-owned puppet is returned.
        let good_ready = PuppetPose {
            puppet_id: pid_ready,
            visible: 1,
            bone_count: valid_bones.len() as u32,
            transform: valid_tf(-2390.0),
            bones: valid_bones.as_ptr(),
            parent_puppet_id: 0,
            seat_or_slot: -3,
            pose_flags: xiaohu_core::mod_api::PUPPET_POSE_BONES_DUAL_BANK,
        };
        let good_pending = PuppetPose {
            puppet_id: pid_pending,
            ..good_ready
        };
        assert!(mgr.stage_frame(lease_id, 4, &[good_ready, good_pending], None, 0, 0, 0.0));

        {
            let mut ov = Vec::new();
            mgr.ready_puppet_bone_overrides(&mut ov);
            assert_eq!(ov.len(), 1);
            assert_eq!(ov[0].0, pid_ready);
            assert_eq!(ov[0].1, 0x0000_0200_1111_0000);
            assert_eq!(ov[0].3.len(), 5);
        }

        // Teardown removes all staged overrides.
        assert!(mgr.exit_lease(lease_id, |_| {}));
        let mut ov_after = Vec::new();
        mgr.ready_puppet_bone_overrides(&mut ov_after);
        assert!(ov_after.is_empty());
    }

    #[test]
    fn stage_frame_accepts_817_bone_dual_bank_and_isolated_helper_bones() {
        let mut mgr = SceneLeaseManager::new();
        let lease_id = mgr.enter_lease(11, 11, 0, 0x5000, |_| Ok(())).unwrap();
        let pid = mgr.puppet_create(lease_id, &ped_desc(0)).unwrap();
        mgr.active_lease_mut().unwrap().puppets[0].phase = PuppetPhase::Ready {
            handle: [1, 2],
            entity_ptr: 0x0000_0200_2222_0000,
            inert_applied: true,
            outfit_applied: true,
            visible: true,
            seated_parent: 0,
            seated_slot: -3,
            captured_via_hook: true,
        };

        let mut bones = vec![
            BoneQts {
                quat: [0.0, 0.0, 0.0, 1.0],
                trans: [0.0, 0.0, 0.0],
                pad0: 0.0,
                scale: [1.0, 1.0, 1.0],
                pad1: 0.0,
            };
            2 * 817 + 1
        ];
        // Isolated zero-quat dummy bone in an 817-bone skeleton must be clamped, not rejected.
        bones[123].quat = [0.0, 0.0, 0.0, 0.0];

        let pose = PuppetPose {
            puppet_id: pid,
            visible: 1,
            bone_count: bones.len() as u32,
            transform: valid_tf(-2390.0),
            bones: bones.as_ptr(),
            parent_puppet_id: 0,
            seat_or_slot: -3,
            pose_flags: xiaohu_core::mod_api::PUPPET_POSE_BONES_DUAL_BANK,
        };
        assert!(mgr.stage_frame(lease_id, 1, &[pose], None, 0, 0, 0.0));
        let mut ov = Vec::new();
        mgr.ready_puppet_bone_overrides(&mut ov);
        assert_eq!(ov.len(), 1);
        assert_eq!(ov[0].3.len(), 1635);
        assert_eq!(ov[0].3[123].quat, [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn tyre_burst_invincible_rearm_countdown_triggers_once_after_delay() {
        let mut ticks = 0u8;
        assert!(!tick_rearm_invincible(&mut ticks));

        ticks = TYRE_BURST_INVINCIBLE_REARM_TICKS;
        assert_eq!(ticks, 3);
        assert!(!tick_rearm_invincible(&mut ticks));
        assert_eq!(ticks, 2);
        assert!(!tick_rearm_invincible(&mut ticks));
        assert_eq!(ticks, 1);
        assert!(tick_rearm_invincible(&mut ticks));
        assert_eq!(ticks, 0);
        assert!(!tick_rearm_invincible(&mut ticks));
    }

    #[test]
    fn stage_puppet_appearance_validates_lease_puppet_and_fields() {
        let mut mgr = SceneLeaseManager::new();
        let lease_id = mgr.enter_lease(6, 6, 0, 0x5000, |_| Ok(())).unwrap();
        let pid = mgr.puppet_create(lease_id, &ped_desc(0)).unwrap();

        let good = EntityAppearance {
            appear_flags: xiaohu_core::mod_api::APPEAR_FLAG_HAS_PAINT
                | xiaohu_core::mod_api::APPEAR_FLAG_HAS_DIRT
                | xiaohu_core::mod_api::APPEAR_FLAG_HAS_DOORS
                | xiaohu_core::mod_api::APPEAR_FLAG_HAS_LIGHTS
                | xiaohu_core::mod_api::APPEAR_FLAG_HAS_TYRES,
            primary_color: 27,
            secondary_color: 38,
            lights_byte: 1,
            door_present_mask: 1,
            custom_color_rgba: 0xFF11_2233,
            dirt_level: 0.75,
            door_open_ratios: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            tyre_burst_flags: 1,
            ped_outfit_id: 0,
        };
        assert!(!mgr.stage_puppet_appearance(lease_id + 1, pid, &good));
        assert!(!mgr.stage_puppet_appearance(lease_id, pid + 99, &good));
        assert!(mgr.stage_puppet_appearance(lease_id, pid, &good));
        assert_eq!(
            mgr.active_lease().unwrap().puppets[0].pending_appearance,
            Some(good)
        );

        let mut bad = good;
        bad.dirt_level = f32::NAN;
        assert!(!mgr.stage_puppet_appearance(lease_id, pid, &bad));
    }

    #[test]
    fn stage_puppet_vehicle_paint_validates_and_scaled_budget_holds_128_puppets() {
        assert_eq!(MAX_PUPPETS_PER_LEASE, 128);
        let mut mgr = SceneLeaseManager::new();
        let lease_id = mgr.enter_lease(8, 8, 0, 0x6000, |_| Ok(())).unwrap();
        let veh_desc = PuppetDesc {
            size: size_of::<PuppetDesc>() as u32,
            kind: ACTOR_VEHICLE,
            model_hash: 0xf6a2_671d_b763_f034,
            outfit_or_flags: 0,
            desc_flags: 0,
            initial: valid_tf(-2390.0),
        };
        let pid = mgr.puppet_create(lease_id, &veh_desc).unwrap();
        let good_paint = VehiclePaintExt {
            paint_flags: xiaohu_core::mod_api::PAINT_EXT_FLAG_HAS_PALETTE
                | xiaohu_core::mod_api::PAINT_EXT_FLAG_HAS_SEED,
            color_combo_idx: 3,
            paint_byte0: 1,
            paint_byte2: 2,
            livery_index: -1,
            entity_seed: 0x4242,
            ..VehiclePaintExt::default()
        };
        assert!(!mgr.stage_puppet_vehicle_paint(lease_id + 1, pid, &good_paint));
        assert!(!mgr.stage_puppet_vehicle_paint(lease_id, pid + 99, &good_paint));
        assert!(mgr.stage_puppet_vehicle_paint(lease_id, pid, &good_paint));
        assert_eq!(
            mgr.active_lease().unwrap().puppets[0].pending_paint,
            Some(good_paint)
        );
        let mut bad_paint = good_paint;
        bad_paint.mod_count = (xiaohu_core::mod_api::VEHICLE_PAINT_MAX_MODS + 1) as u8;
        assert!(!mgr.stage_puppet_vehicle_paint(lease_id, pid, &bad_paint));
    }

    #[test]
    fn a_game_that_was_read_keeps_its_own_clock() {
        let scenes = [2, 4, 11, 2021, 3, 0, 0, 0];
        let minutes_later = [2, 4, 11, 2021, 3, 5, 0, 0];
        // The same world: the clock ran on for a moment before it could be put back.
        assert!(clock_is_ours(Some(scenes), false, || minutes_later));
        // Read from a save, a clock near the scene's is the save's.
        assert!(!clock_is_ours(Some(scenes), true, || minutes_later));
        // The save is read, the old world still there: it is put right as ever.
        assert!(clock_is_ours(Some(scenes), true, || scenes));
        // A scene that set only the weather.
        assert!(clock_is_ours(None, false, || unreachable!()));
        assert!(!clock_is_ours(None, true, || unreachable!()));
    }

    #[test]
    fn calendar_save_is_queued_for_restore_on_scene_exit_and_fault_teardown() {
        let lease_start_cal = [2, 15, 11, 2026, 9, 15, 30, 0];
        let later_drifted_cal = [2, 15, 11, 2026, 9, 18, 25, 0];

        // Path 1: normal scene_exit restores lease-start calendar (not later drifted clock)
        // and re-arms exact pre-lease pause state (`false`).
        let mut mgr = SceneLeaseManager::new();
        let l1 = mgr.enter_lease(11, 11, 0, 0x7000, |_| Ok(())).unwrap();
        mgr.record_initial_clock(l1, lease_start_cal, false);
        // Subsequent record_initial_clock calls must NOT clobber the lease-start timestamp.
        mgr.record_initial_clock(l1, later_drifted_cal, true);
        {
            let lease = mgr.active_lease_mut().unwrap();
            lease.calendar_overridden = true;
            lease.clock_paused = true;
        }
        assert!(mgr.exit_lease(l1, |_| {}));
        let c1 = mgr.pending_cleanup();
        assert_eq!(c1.restore_calendar, Some(lease_start_cal));
        assert_eq!(c1.restore_clock_paused, Some(false));

        // Path 2: mod fault / unload (`teardown_for_owner`) restores calendar AND preserves
        // `clock_paused == true` when the game clock was already paused before the lease.
        let mut mgr2 = SceneLeaseManager::new();
        let l2 = mgr2.enter_lease(12, 12, 0, 0x8000, |_| Ok(())).unwrap();
        mgr2.record_initial_clock(l2, lease_start_cal, true);
        {
            let lease = mgr2.active_lease_mut().unwrap();
            lease.calendar_overridden = true;
            lease.clock_paused = true;
        }
        assert!(mgr2.teardown_for_owner(0x8000, |_| {}));
        let c2 = mgr2.pending_cleanup();
        assert_eq!(c2.restore_calendar, Some(lease_start_cal));
        assert_eq!(c2.restore_clock_paused, Some(true));

        // Path 3: lease that never touched calendar or clock does NOT queue calendar/clock cleanup.
        let mut mgr3 = SceneLeaseManager::new();
        let l3 = mgr3.enter_lease(13, 13, 0, 0x9000, |_| Ok(())).unwrap();
        mgr3.record_initial_clock(l3, lease_start_cal, false);
        assert!(mgr3.exit_lease(l3, |_| {}));
        let c3 = mgr3.pending_cleanup();
        assert_eq!(c3.restore_calendar, None);
        assert_eq!(c3.restore_clock_paused, None);
    }

    #[test]
    fn a_vehicle_the_title_took_away_comes_back_as_it_was_but_not_for_ever() {
        let mut mgr = SceneLeaseManager::new();
        let lease_id = mgr.enter_lease(9, 9, 0, 0x1000, |_| Ok(())).unwrap();
        let mut desc = ped_desc(0x56a1_339a_b42c_c155);
        desc.kind = ACTOR_VEHICLE;
        mgr.puppet_create(lease_id, &desc).unwrap();
        mgr.puppet_create(lease_id, &ped_desc(0x77)).unwrap();
        let puppets = &mut mgr.active.as_mut().unwrap().puppets;
        let worn = EntityAppearance {
            appear_flags: APPEAR_FLAG_HAS_PAINT,
            ..Default::default()
        };
        puppets[0].applied_appearance = Some(worn);
        puppets[0].applied_paint = Some(VehiclePaintExt::default());
        for _ in 0..MADE_ANEW_AT_MOST {
            puppets[0].phase = PuppetPhase::Failed;
            assert!(puppets[0].make_anew());
            assert!(matches!(puppets[0].phase, PuppetPhase::QueuedModelLoad { requested: false, .. }));
            assert!(puppets[0].pending_appearance.is_some() && puppets[0].applied_appearance.is_none());
            assert!(puppets[0].pending_paint.is_some() && puppets[0].applied_paint.is_none());
        }
        assert!(!puppets[0].make_anew(), "a vehicle that never stays is given up");
        assert!(!puppets[1].make_anew(), "a person would come back without its seat and its clothes");
    }

    fn prop_desc(model_hash: u64) -> PuppetDesc {
        PuppetDesc {
            size: size_of::<PuppetDesc>() as u32,
            kind: ACTOR_PROP,
            model_hash,
            outfit_or_flags: 0,
            desc_flags: PUPPET_DESC_HIDE_LIVE_TWIN,
            initial: valid_tf(-2390.0),
        }
    }

    #[test]
    fn puppet_create_takes_props_up_to_their_own_cap() {
        let mut mgr = SceneLeaseManager::new();
        let lease_id = mgr.enter_lease(14, 14, 0, 0xA000, |_| Ok(())).unwrap();
        assert_eq!(mgr.puppet_create(lease_id, &prop_desc(0)), None);
        for i in 0..props::MAX_PROP_PUPPETS_PER_LEASE {
            assert!(
                mgr.puppet_create(lease_id, &prop_desc(1 + i as u64))
                    .is_some()
            );
        }
        assert_eq!(mgr.puppet_create(lease_id, &prop_desc(999)), None);
        // People and cars still find room once the props are full.
        assert!(mgr.puppet_create(lease_id, &ped_desc(0)).is_some());
        assert_eq!(
            mgr.active_puppet_count(),
            props::MAX_PROP_PUPPETS_PER_LEASE + 1
        );
        // A prop that goes away makes room for another.
        let first = mgr.active_lease().unwrap().puppets[0].puppet_id;
        assert!(mgr.puppet_destroy(lease_id, first));
        assert!(mgr.puppet_create(lease_id, &prop_desc(999)).is_some());
    }

    #[test]
    fn prop_snap_needs_a_ready_free_prop_and_answers_once() {
        let mut mgr = SceneLeaseManager::new();
        let lease_id = mgr.enter_lease(15, 15, 0, 0xB000, |_| Ok(())).unwrap();
        let ped = mgr.puppet_create(lease_id, &ped_desc(0)).unwrap();
        let pid = mgr.puppet_create(lease_id, &prop_desc(7)).unwrap();
        assert!(!mgr.request_prop_snap(lease_id, pid), "not ready yet");
        for p in &mut mgr.active_lease_mut().unwrap().puppets {
            p.phase = PuppetPhase::Ready {
                handle: [1, 2],
                entity_ptr: 0x5000,
                inert_applied: true,
                outfit_applied: true,
                visible: true,
                seated_parent: 0,
                seated_slot: -3,
                captured_via_hook: true,
            };
        }
        assert!(
            !mgr.request_prop_snap(lease_id, ped),
            "people are not props"
        );
        assert!(!mgr.request_prop_snap(lease_id + 1, pid));
        assert!(mgr.request_prop_snap(lease_id, pid));
        assert_eq!(
            mgr.take_prop_snap(lease_id, pid),
            props::SnapState::Requested
        );
        let done = props::SnapState::Done(valid_tf(-2390.0));
        mgr.active_lease_mut().unwrap().puppets[1].prop.snap = done;
        assert_eq!(mgr.take_prop_snap(lease_id, pid), done);
        assert_eq!(mgr.take_prop_snap(lease_id, pid), props::SnapState::Idle);
        // Dies while waiting: an answer, not an endless wait.
        assert!(mgr.request_prop_snap(lease_id, pid));
        mgr.active_lease_mut().unwrap().puppets[1].phase = PuppetPhase::Failed;
        assert_eq!(
            mgr.take_prop_snap(lease_id, pid),
            props::SnapState::NoGround
        );
    }

    #[test]
    fn stale_parent_bindings_clear_when_parent_leaves_ready() {
        let mut mgr = SceneLeaseManager::new();
        let lease_id = mgr.enter_lease(16, 16, 0, 0xC000, |_| Ok(())).unwrap();
        let mut veh_desc = ped_desc(0x56a1_339a_b42c_c155);
        veh_desc.kind = ACTOR_VEHICLE;
        let veh_id = mgr.puppet_create(lease_id, &veh_desc).unwrap();
        let _ped_id = mgr.puppet_create(lease_id, &ped_desc(0x77)).unwrap();
        let _prop_id = mgr.puppet_create(lease_id, &prop_desc(7)).unwrap();
        let puppets = &mut mgr.active_lease_mut().unwrap().puppets;
        puppets[0].phase = PuppetPhase::Ready {
            handle: [10, 11],
            entity_ptr: 0x1000,
            inert_applied: true,
            outfit_applied: true,
            visible: true,
            seated_parent: 0,
            seated_slot: -3,
            captured_via_hook: true,
        };
        puppets[1].phase = PuppetPhase::Ready {
            handle: [20, 21],
            entity_ptr: 0x2000,
            inert_applied: true,
            outfit_applied: true,
            visible: true,
            seated_parent: veh_id,
            seated_slot: -1,
            captured_via_hook: true,
        };
        puppets[2].phase = PuppetPhase::Ready {
            handle: [30, 31],
            entity_ptr: 0x3000,
            inert_applied: true,
            outfit_applied: true,
            visible: true,
            seated_parent: 0,
            seated_slot: -3,
            captured_via_hook: true,
        };
        puppets[2].prop.attached = Some(props::Attachment {
            parent_puppet_id: veh_id,
            slot: 0,
            offset: valid_tf(-2390.0),
        });

        // While the vehicle is Ready, bindings remain intact.
        assert_eq!(clear_stale_parent_bindings(puppets), (Vec::new(), Vec::new()));
        assert!(matches!(
            puppets[1].phase,
            PuppetPhase::Ready {
                seated_parent,
                seated_slot: -1,
                ..
            } if seated_parent == veh_id
        ));
        assert!(puppets[2].prop.attached.is_some());

        // When the vehicle leaves Ready via make_anew(), both dependents clear and hold still.
        assert!(puppets[0].make_anew());
        let (unseated, detached) = clear_stale_parent_bindings(puppets);
        assert_eq!(unseated, vec![[20, 21]]);
        assert_eq!(detached, vec![[30, 31]]);
        assert!(matches!(
            puppets[1].phase,
            PuppetPhase::Ready {
                seated_parent: 0,
                seated_slot: -3,
                ..
            }
        ));
        assert!(puppets[2].prop.attached.is_none());
        assert_eq!(clear_stale_parent_bindings(puppets), (Vec::new(), Vec::new()));
    }
}
