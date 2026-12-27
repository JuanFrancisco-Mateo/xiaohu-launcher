//! Self-contained one-run diagnostic probe (`XIAOHU_EDITOR_SCENE_PROBE=1`).
//!
//! Default OFF (zero hooks, zero allocations). Only active when
//! `XIAOHU_MOD_HOST_API=1`, `XIAOHU_EDITOR_SCENE=1`, and
//! `XIAOHU_EDITOR_SCENE_PROBE=1` are all set on the verified retail 1.0.2.1 build.
//!
//! Proves in a single `parking` run (no `REPLAY_EDITOR_TEST_SCRIPT` required):
//! 1. Occupied `CPed` (`0xabb6918`), `CVehicle` (`0xabbe8c8`), and `CObject`
//!    (`0xabbe2e8`) slot counts vs pool headers.
//! 2. Lock-free `0x4da4db0` (`crSkeleton::Update`) call rate per second,
//!    main-vs-worker thread split, and hits on player vs puppet skeletons.
//! 3. 20x create/move/delete cycle of one ped (`CLONE_PED`) and one vehicle
//!    (`CREATE_VEHICLE_REQUEST`) puppet with `0x672280` handle-capture results,
//!    move readback error, and pool counts returning to baseline.
//! 4. Save gate `Open -> Closed -> Open` transitions across the probe lease.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

use xiaohu_core::mod_api::{
    ACTOR_PED, ACTOR_VEHICLE, APPEAR_FLAG_HAS_DIRT, APPEAR_FLAG_HAS_DOORS, APPEAR_FLAG_HAS_LIGHTS,
    APPEAR_FLAG_HAS_PAINT, APPEAR_FLAG_HAS_TYRES, EntityAppearance, PUPPET_DESC_CLONE_PLAYER,
    PUPPET_POSE_BONES_DUAL_BANK, PuppetDesc, PuppetPose, SCENE_THEATRE_ENABLED, SceneTransform,
    THEATRE_FLAG_FREEZE_AMBIENT, THEATRE_FLAG_HIDE_PLAYER, THEATRE_FLAG_PAUSE_SCRIPTS,
    THEATRE_FLAG_SAVE_GATE, THEATRE_FLAG_SUPPRESS_SPAWNS, VehiclePaintExt,
};

use super::{
    WorldNotReadyReason, appearance, crowd, natives, paint, pose, promise_hook,
    puppets::{MAX_PUPPETS_PER_LEASE, SceneLeaseManager},
    save_gate, snapshot, theatre,
};

/// `crSkeleton::Update(crSkeleton* rcx)` RVA and verified 14-byte clean prologue.
const POSE_FINALIZER_RVA: usize = 0x04DA_4DB0;
const POSE_FINALIZER_PROLOGUE: [u8; 14] = [
    0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x8B, 0x81, 0xD4, 0x01, 0x00, 0x00, 0x85, 0xC0,
];

const PROBE_CYCLES: u32 = 20;
/// Wait ~18 s after `WorldReadyGate` settles so the post-load billboard fade finishes
/// and cycle 1's ~14 s hold lands cleanly on `ShotFrames` (~2400) in live gameplay.
const PROBE_VISUAL_SETTLE_FRAMES: u32 = 540;
const PROBE_CYCLE1_HOLD_FRAMES: u32 = 420;
const PROBE_VEH_WAIT_LIMIT: u32 = 180;
const PROBE_MOVE_HOLD_FRAMES: u32 = 6;
const PROBE_TWIST_PREP_LIMIT: u32 = 30;
const PROBE_DELETE_WAIT_FRAMES: u32 = 4;
const PROBE_SPAWN_WAIT_LIMIT: u32 = 200;

static POSE_ORIG: AtomicUsize = AtomicUsize::new(0);
static POSE_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);

// Lock-free counters safe across main thread + animation job workers.
static POSE_MAIN_TID: AtomicU32 = AtomicU32::new(0);
static POSE_PLAYER_SKEL: AtomicUsize = AtomicUsize::new(0);
static POSE_PUPPET_SKEL: AtomicUsize = AtomicUsize::new(0);
static POSE_TOTAL_1S: AtomicU64 = AtomicU64::new(0);
static POSE_WORKER_1S: AtomicU64 = AtomicU64::new(0);
static POSE_PLAYER_1S: AtomicU64 = AtomicU64::new(0);
static POSE_PUPPET_1S: AtomicU64 = AtomicU64::new(0);
static POSE_TOTAL_ALL: AtomicU64 = AtomicU64::new(0);
static POSE_PLAYER_ALL: AtomicU64 = AtomicU64::new(0);
static POSE_PUPPET_ALL: AtomicU64 = AtomicU64::new(0);

#[inline]
fn current_tid() -> u32 {
    // SAFETY: Win32 `GetCurrentThreadId` has no preconditions.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

unsafe extern "system" fn pose_finalizer_probe_detour(skel: usize) {
    let orig: unsafe extern "system" fn(usize) =
        unsafe { std::mem::transmute(POSE_ORIG.load(Ordering::Acquire)) };
    unsafe { orig(skel) };

    if !super::is_world_ready() {
        return;
    }

    POSE_TOTAL_1S.fetch_add(1, Ordering::Relaxed);
    POSE_TOTAL_ALL.fetch_add(1, Ordering::Relaxed);

    let main_tid = POSE_MAIN_TID.load(Ordering::Relaxed);
    if main_tid != 0 && current_tid() != main_tid {
        POSE_WORKER_1S.fetch_add(1, Ordering::Relaxed);
    }
    let player_skel = POSE_PLAYER_SKEL.load(Ordering::Relaxed);
    if player_skel != 0 && skel == player_skel {
        POSE_PLAYER_1S.fetch_add(1, Ordering::Relaxed);
        POSE_PLAYER_ALL.fetch_add(1, Ordering::Relaxed);
    }
    let puppet_skel = POSE_PUPPET_SKEL.load(Ordering::Relaxed);
    if puppet_skel != 0 && skel == puppet_skel {
        POSE_PUPPET_1S.fetch_add(1, Ordering::Relaxed);
        POSE_PUPPET_ALL.fetch_add(1, Ordering::Relaxed);
    }
}

/// Installs the read-only `0x4da4db0` (`crSkeleton::Update`) diagnostic counter
/// detour. Only called when `XIAOHU_EDITOR_SCENE_PROBE=1`.
///
/// # Safety
/// `base` is the mapped retail 1.0.2.1 title image and no title thread is running yet.
pub unsafe fn install_pose_probe(base: usize, size: usize) -> bool {
    if size <= POSE_FINALIZER_RVA + POSE_FINALIZER_PROLOGUE.len() {
        return false;
    }
    match unsafe {
        xiaohu_loader::detour(
            base + POSE_FINALIZER_RVA,
            &POSE_FINALIZER_PROLOGUE,
            &[],
            pose_finalizer_probe_detour as *const () as usize,
            &POSE_ORIG,
        )
    } {
        Ok(()) => {
            POSE_HOOK_INSTALLED.store(true, Ordering::Release);
            tracing::info!(
                rva = format_args!("{POSE_FINALIZER_RVA:#x}"),
                "scene-probe: installed read-only 0x4da4db0 crSkeleton::Update probe"
            );
            true
        }
        Err(err) => {
            tracing::warn!("scene-probe: 0x4da4db0 probe unavailable: {err}");
            false
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProbePhase {
    WaitingSettle,
    StartingCycle { iter: u32 },
    WaitingSpawn {
        iter: u32,
        ped_id: u64,
        veh_id: u64,
        frames: u32,
    },
    Moving {
        iter: u32,
        ped_id: u64,
        veh_id: u64,
        frames: u32,
        ped_target: [u32; 3],
        veh_target: [u32; 3],
    },
    WaitingDelete {
        iter: u32,
        frames: u32,
        ped_handle: natives::EntityHandle,
        veh_handle: natives::EntityHandle,
        pre_pools: snapshot::PoolCounts,
    },
    WaitingTheatreRestore {
        frames: u32,
    },
    Done,
}

pub struct SceneProbeRunner {
    start: Instant,
    next_1s_ms: u64,
    ready_wait_frames: u32,
    lease_id: u64,
    phase: ProbePhase,
    baseline_pools: snapshot::PoolCounts,
    veh_model_hash: u64,
    npc_ped_model_hash: u64,
    ped_ok: u32,
    npc_ped_ok: u32,
    npc_ped_checked: u32,
    veh_ok: u32,
    ped_del_ok: u32,
    ped_del_checked: u32,
    veh_del_ok: u32,
    veh_del_checked: u32,
    hook_captures: u32,
    total_move_err_m: f32,
    move_samples: u32,
    cycles_completed: u32,
    twist: pose::ProbeTwistTest,
    theatre_pause_logged: bool,
    appearance_tested: bool,
    appearance_before: Option<EntityAppearance>,
    appearance_target: Option<EntityAppearance>,
    appearance_roundtrip_ok: bool,
    source_veh_paint: Option<VehiclePaintExt>,
    source_veh_paint_diag: Option<paint::VehiclePaintDiag>,
    puppet_paint_before: Option<VehiclePaintExt>,
    paint_tested: bool,
    paint_roundtrip_ok: bool,
    director_tested: bool,
    model_valid_ok: bool,
    weather_count: u32,
    weather_list_ok: bool,
    anim_unsupported_ok: bool,
    pre_calendar: Option<[i32; 8]>,
    pre_clock_paused: bool,
    /// When the lease was let go: from then on the clock may run on.
    let_go: Option<Instant>,
    calendar_staged: bool,
    calendar_restore_ok: bool,
}

impl SceneProbeRunner {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
            next_1s_ms: 0,
            ready_wait_frames: 0,
            lease_id: 0,
            phase: ProbePhase::WaitingSettle,
            baseline_pools: snapshot::PoolCounts::default(),
            veh_model_hash: 0,
            npc_ped_model_hash: 0,
            ped_ok: 0,
            npc_ped_ok: 0,
            npc_ped_checked: 0,
            veh_ok: 0,
            ped_del_ok: 0,
            ped_del_checked: 0,
            veh_del_ok: 0,
            veh_del_checked: 0,
            hook_captures: 0,
            total_move_err_m: 0.0,
            move_samples: 0,
            cycles_completed: 0,
            twist: pose::ProbeTwistTest::new(),
            theatre_pause_logged: false,
            appearance_tested: false,
            appearance_before: None,
            appearance_target: None,
            appearance_roundtrip_ok: false,
            source_veh_paint: None,
            source_veh_paint_diag: None,
            puppet_paint_before: None,
            paint_tested: false,
            paint_roundtrip_ok: false,
            director_tested: false,
            model_valid_ok: false,
            weather_count: 0,
            weather_list_ok: false,
            anim_unsupported_ok: false,
            pre_calendar: None,
            pre_clock_paused: false,
            let_go: None,
            calendar_staged: false,
            calendar_restore_ok: false,
        }
    }

    fn run_director_queries_probe(&mut self) {
        if self.director_tested {
            return;
        }
        self.director_tested = true;
        let veh_ok = if self.veh_model_hash != 0 {
            super::abi_query_model_valid(self.veh_model_hash, ACTOR_VEHICLE)
        } else {
            -2
        };
        let veh_wrong_kind = if self.veh_model_hash != 0 {
            super::abi_query_model_valid(self.veh_model_hash, ACTOR_PED)
        } else {
            -2
        };
        let ped_ok = if self.npc_ped_model_hash != 0 {
            super::abi_query_model_valid(self.npc_ped_model_hash, ACTOR_PED)
        } else {
            -2
        };
        let ped_wrong_kind = if self.npc_ped_model_hash != 0 {
            super::abi_query_model_valid(self.npc_ped_model_hash, ACTOR_VEHICLE)
        } else {
            -2
        };
        let bogus = super::abi_query_model_valid(0xDEAD_BEEF_CAFE_BABEu64, ACTOR_VEHICLE);
        let zero = super::abi_query_model_valid(0, ACTOR_PED);
        let invalid_kind = super::abi_query_model_valid(self.veh_model_hash, 99);
        self.model_valid_ok = (self.veh_model_hash == 0 || (veh_ok == 1 && veh_wrong_kind == 0))
            && (self.npc_ped_model_hash == 0 || (ped_ok == 1 && ped_wrong_kind == 0))
            && bogus == 0
            && zero == 0
            && invalid_kind == 0;
        tracing::info!(
            veh_hash = format_args!("{:#018x}", self.veh_model_hash),
            veh_valid = veh_ok,
            veh_wrong_kind,
            ped_hash = format_args!("{:#018x}", self.npc_ped_model_hash),
            ped_valid = ped_ok,
            ped_wrong_kind,
            bogus_valid = bogus,
            zero_valid = zero,
            invalid_kind,
            model_valid_ok = self.model_valid_ok,
            "scene-probe-director: model validity check"
        );

        let total = super::abi_list_weather_hashes(std::ptr::null_mut(), 0);
        let mut buf = [0u32; 64];
        let count2 = super::abi_list_weather_hashes(buf.as_mut_ptr(), buf.len() as u32);
        let filled = (count2 as usize).min(buf.len());
        let all_nonzero = filled > 0 && buf[..filled].iter().all(|&h| h != 0);
        self.weather_count = total;
        self.weather_list_ok = total > 0 && count2 == total && all_nonzero;
        let sample: Vec<String> = buf[..filled.min(8)]
            .iter()
            .map(|h| format!("{h:#010x}"))
            .collect();
        self.anim_unsupported_ok =
            super::abi_puppet_play_anim(self.lease_id, 0, 0, 0, 0, 1.0) == 0; // nobody, nothing
        tracing::info!(
            weather_count = total,
            copied = filled,
            sample_hashes = sample.join(",").as_str(),
            weather_list_ok = self.weather_list_ok,
            anim_unsupported_ok = self.anim_unsupported_ok,
            "scene-probe-director: weather hash catalogue"
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub unsafe fn tick(
        &mut self,
        base: usize,
        frame_count: i32,
        epoch: u64,
        world_ready: bool,
        not_ready_reason: Option<WorldNotReadyReason>,
        pools: snapshot::PoolCounts,
        player_ped: natives::EntityHandle,
        player_ped_ptr: usize,
        player_pos: [f32; 3],
        manager: &mut SceneLeaseManager,
    ) {
        POSE_MAIN_TID.store(current_tid(), Ordering::Relaxed);
        let pose_on = pose::is_installed();
        let player_skel = if world_ready && player_ped_ptr != 0 {
            unsafe { natives::entity_skeleton_ptr(base, player_ped_ptr) }
        } else {
            0
        };
        let player_hdr = if pose_on && player_skel != 0 {
            unsafe { pose::read_skeleton_header(player_skel) }
        } else {
            None
        };
        POSE_PLAYER_SKEL.store(player_skel, Ordering::Relaxed);

        // Update tracked puppet skeleton pointer whenever a probe ped puppet is ready.
        let puppet_skel = if world_ready {
            manager
                .first_ready_puppet_info(ACTOR_PED)
                .map(|(_, _, ptr, _)| unsafe { natives::entity_skeleton_ptr(base, ptr) })
                .unwrap_or(0)
        } else {
            0
        };
        POSE_PUPPET_SKEL.store(puppet_skel, Ordering::Relaxed);
        if pose_on && world_ready {
            pose::note_main_thread_and_targets(player_skel, puppet_skel);
        }

        // Once-per-second telemetry: pool counts + 0x4da4db0 call counts + save gate state.
        let elapsed_ms = self.start.elapsed().as_millis() as u64;
        if elapsed_ms >= self.next_1s_ms {
            self.next_1s_ms = elapsed_ms + 1000;
            let (pose_1s, worker_1s, player_1s, puppet_1s, pose_t1s) = if pose_on {
                let t = pose::take_telemetry_1s();
                (
                    t.calls_total_1s,
                    t.calls_worker_1s,
                    t.calls_player_1s,
                    t.calls_puppet_1s,
                    Some(t),
                )
            } else {
                (
                    POSE_TOTAL_1S.swap(0, Ordering::Relaxed),
                    POSE_WORKER_1S.swap(0, Ordering::Relaxed),
                    POSE_PLAYER_1S.swap(0, Ordering::Relaxed),
                    POSE_PUPPET_1S.swap(0, Ordering::Relaxed),
                    None,
                )
            };
            let gate = save_gate::stats();
            let (p_tot, p_match, p_unmatch) = promise_hook::counters();
            tracing::info!(
                frame = frame_count,
                world_ready,
                not_ready = ?not_ready_reason,
                peds = format_args!("{}/{}/{}", pools.peds_occupied, pools.peds_active_count, pools.peds_capacity),
                vehs = format_args!("{}/{}/{}", pools.vehs_occupied, pools.vehs_active_count, pools.vehs_capacity),
                objs = format_args!("{}/{}/{}", pools.objs_occupied, pools.objs_active_count, pools.objs_capacity),
                pose_0x4da4db0_1s = pose_1s,
                pose_worker_1s = worker_1s,
                pose_player_1s = player_1s,
                pose_puppet_1s = puppet_1s,
                player_skel = format_args!("{player_skel:#x}"),
                puppet_skel = format_args!("{puppet_skel:#x}"),
                promise_0x672280 = format_args!("tot={p_tot},match={p_match},unmatch={p_unmatch}"),
                save_gate_closed = gate.closed,
                save_gate_transitions = gate.transitions,
                "scene-probe: 1s pools + 0x4da4db0 + save-gate"
            );
            let cc = crowd::capture_cost_report();
            tracing::info!(
                frame = frame_count,
                samples = cc.samples,
                capture_last_us = cc.last_us,
                capture_avg_us = cc.avg_us,
                capture_max_us = cc.max_us,
                entities = cc.last_entities,
                peds = cc.last_peds,
                vehs = cc.last_vehicles,
                parked_vehs = cc.last_parked_vehicles,
                props = cc.last_props,
                veh_wheels_ok = cc.last_veh_wheels_ok,
                veh_bones_ok = cc.last_veh_bones_ok,
                max_puppets = MAX_PUPPETS_PER_LEASE,
                "scene-probe-crowd: 1s capture cost + crowds/traffic/props"
            );
            if let Some(t) = pose_t1s {
                let (pn, pm, plod, plh) = match player_hdr {
                    Some(h) => (
                        h.total_n,
                        h.mapped_m,
                        h.lod_level,
                        unsafe { pose::compute_live_skeleton_layout_hash(&h, player_ped_ptr) },
                    ),
                    None => (0, 0, 0, 0),
                };
                let ent_hits = pose::format_entity_hit_stats(&t.entity_hits);
                tracing::info!(
                    frame = frame_count,
                    calls_db0_1s = t.calls_db0_1s,
                    calls_fast_1s = t.calls_fast_1s,
                    calls_gen_1s = t.calls_gen_1s,
                    capture_watched = t.capture_watched,
                    capture_ready = t.capture_ready,
                    capture_hits_1s = t.capture_hits_1s,
                    capture_bytes_1s = t.capture_bytes_1s,
                    capture_skipped_cap = t.capture_skipped_cap,
                    override_watched = t.override_watched,
                    override_hits_1s = t.override_hits_1s,
                    partial_suppressed_1s = t.partial_suppressed_1s,
                    player_bones_n = pn,
                    player_bones_m = pm,
                    player_lod = plod,
                    player_layout_hash = format_args!("{plh:#018x}"),
                    ent_hits = ent_hits.as_str(),
                    twist_active = self.twist.active,
                    twist_verified = self.twist.verified,
                    twist_bone_name = self.twist.target_bone_name.as_str(),
                    "scene-pose-probe: 1s capture + override stats"
                );
            }
        }

        if !world_ready || natives::is_null_handle(player_ped) || epoch == 0 {
            if self.lease_id != 0 && self.phase != ProbePhase::Done {
                self.lease_id = 0;
                self.phase = ProbePhase::WaitingSettle;
            }
            return;
        }

        match self.phase {
            ProbePhase::WaitingSettle => {
                self.ready_wait_frames = self.ready_wait_frames.saturating_add(1);
                if self.ready_wait_frames < PROBE_VISUAL_SETTLE_FRAMES {
                    return;
                }
                // Wait until the player's vehicle or a live traffic vehicle exists so we have a
                // guaranteed valid 64-bit model hash AND real `comp30` source paint to round-trip.
                if self.veh_model_hash == 0 {
                    if let Some((veh_ptr, mh, _)) =
                        unsafe { snapshot::find_player_or_nearest_vehicle(base, player_ped_ptr, &[]) }
                    {
                        self.veh_model_hash = mh;
                        let captured_paint = unsafe { paint::capture_vehicle_paint(base, veh_ptr) };
                        let captured_diag =
                            unsafe { paint::capture_vehicle_paint_diag(base, veh_ptr) };
                        self.source_veh_paint = Some(captured_paint);
                        self.source_veh_paint_diag = Some(captured_diag);
                    } else if self.ready_wait_frames
                        < PROBE_VISUAL_SETTLE_FRAMES + PROBE_VEH_WAIT_LIMIT
                    {
                        return;
                    }
                }
                if self.npc_ped_model_hash == 0 {
                    if let Some(mh) =
                        unsafe { snapshot::find_sample_npc_ped_model(base, player_ped_ptr, &[]) }
                    {
                        self.npc_ped_model_hash = mh;
                    }
                }
                self.baseline_pools = pools;
                let theatre_flags = if *SCENE_THEATRE_ENABLED {
                    THEATRE_FLAG_SAVE_GATE
                        | THEATRE_FLAG_PAUSE_SCRIPTS
                        | THEATRE_FLAG_SUPPRESS_SPAWNS
                        | THEATRE_FLAG_HIDE_PLAYER
                        | THEATRE_FLAG_FREEZE_AMBIENT
                } else {
                    THEATRE_FLAG_SAVE_GATE
                };
                let Some(lease_id) = manager.enter_lease(
                    epoch,
                    epoch,
                    theatre_flags,
                    0,
                    save_gate::try_close,
                ) else {
                    tracing::warn!(frame = frame_count, "scene-probe: scene_enter refused (busy or save in flight)");
                    return;
                };
                self.lease_id = lease_id;
                let pre_cal = unsafe { snapshot::read_calendar_best_effort(base) };
                let pre_paused = unsafe { snapshot::read_clock_paused(base) };
                manager.record_initial_clock(lease_id, pre_cal, pre_paused);
                self.pre_calendar = Some(pre_cal);
                self.pre_clock_paused = pre_paused;
                self.run_director_queries_probe();
                if *SCENE_THEATRE_ENABLED {
                    theatre::reset_counters_for_probe();
                    theatre::on_lease_entered(lease_id, theatre_flags);
                }
                tracing::info!(
                    frame = frame_count,
                    lease_id,
                    theatre_flags = format_args!("{theatre_flags:#x}"),
                    veh_model_hash = format_args!("{:#018x}", self.veh_model_hash),
                    npc_ped_model_hash = format_args!("{:#018x}", self.npc_ped_model_hash),
                    baseline_peds = pools.peds_occupied,
                    baseline_vehs = pools.vehs_occupied,
                    baseline_objs = pools.objs_occupied,
                    save_gate_closed = save_gate::is_closed(),
                    "scene-probe: entered probe lease, starting 20x ped+vehicle puppet cycle"
                );
                self.phase = ProbePhase::StartingCycle { iter: 1 };
            }
            ProbePhase::StartingCycle { iter } => {
                let ped_pos = [player_pos[0] + 2.5, player_pos[1], player_pos[2]];
                let veh_pos = [player_pos[0] + 6.0, player_pos[1] + 2.0, player_pos[2]];
                let ident = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

                // Odd cycles (including cycle 1 for the +45 deg twist test) use `CLONE_PED`;
                // even cycles use 64-bit `CREATE_PED` (`0x04bc8cf0`) when a live NPC model hash
                // is present so one probe run verifies both ped spawn paths.
                let use_npc_create = iter % 2 == 0 && self.npc_ped_model_hash != 0;
                let ped_desc = PuppetDesc {
                    size: size_of::<PuppetDesc>() as u32,
                    kind: ACTOR_PED,
                    model_hash: if use_npc_create {
                        self.npc_ped_model_hash
                    } else {
                        0
                    },
                    outfit_or_flags: 0,
                    desc_flags: if use_npc_create {
                        0
                    } else {
                        PUPPET_DESC_CLONE_PLAYER
                    },
                    initial: SceneTransform {
                        axes: ident,
                        pos: ped_pos,
                    },
                };
                if use_npc_create {
                    self.npc_ped_checked += 1;
                }
                let ped_id = manager.puppet_create(self.lease_id, &ped_desc).unwrap_or(0);
                let veh_id = if self.veh_model_hash != 0 {
                    let veh_desc = PuppetDesc {
                        size: size_of::<PuppetDesc>() as u32,
                        kind: ACTOR_VEHICLE,
                        model_hash: self.veh_model_hash,
                        outfit_or_flags: 0,
                        desc_flags: 0,
                        initial: SceneTransform {
                            axes: ident,
                            pos: veh_pos,
                        },
                    };
                    manager.puppet_create(self.lease_id, &veh_desc).unwrap_or(0)
                } else {
                    0
                };
                self.phase = ProbePhase::WaitingSpawn {
                    iter,
                    ped_id,
                    veh_id,
                    frames: 0,
                };
            }
            ProbePhase::WaitingSpawn {
                iter,
                ped_id,
                veh_id,
                mut frames,
            } => {
                frames = frames.saturating_add(1);
                let ped_st = if ped_id != 0 {
                    manager.puppet_status(self.lease_id, ped_id)
                } else {
                    -1
                };
                let veh_st = if veh_id != 0 {
                    manager.puppet_status(self.lease_id, veh_id)
                } else {
                    -1
                };
                let ped_done = ped_st != 0;
                let veh_done = veh_st != 0;
                if (ped_done && veh_done) || frames >= PROBE_SPAWN_WAIT_LIMIT {
                    let ped_info = manager.first_ready_puppet_info(ACTOR_PED);
                    let veh_info = manager.first_ready_puppet_info(ACTOR_VEHICLE);
                    if let Some((_, _, _, via_hook)) = ped_info {
                        self.ped_ok += 1;
                        if iter % 2 == 0 && self.npc_ped_model_hash != 0 {
                            self.npc_ped_ok += 1;
                        }
                        if via_hook {
                            self.hook_captures += 1;
                        }
                    }
                    if let Some((_, _, _, via_hook)) = veh_info {
                        self.veh_ok += 1;
                        if via_hook {
                            self.hook_captures += 1;
                        }
                    }
                    let ped_h = ped_info.map(|x| x.1).unwrap_or([0, 0]);
                    let veh_h = veh_info.map(|x| x.1).unwrap_or([0, 0]);
                    tracing::info!(
                        iter,
                        frames_waited = frames,
                        ped_status = ped_st,
                        ped_hook = ped_info.is_some_and(|x| x.3),
                        ped_handle = format_args!("{:#018x}:{:#018x}", ped_h[0], ped_h[1]),
                        veh_status = veh_st,
                        veh_hook = veh_info.is_some_and(|x| x.3),
                        veh_handle = format_args!("{:#018x}:{:#018x}", veh_h[0], veh_h[1]),
                        pools_peds = pools.peds_occupied,
                        pools_vehs = pools.vehs_occupied,
                        "scene-probe: cycle spawn result"
                    );
                    let angle = (iter as f32) * 0.3;
                    let ped_target = [
                        player_pos[0] + 3.0 + angle.cos(),
                        player_pos[1] + angle.sin(),
                        player_pos[2],
                    ];
                    let veh_target = [
                        player_pos[0] + 7.5 + angle.cos(),
                        player_pos[1] + 2.5 + angle.sin(),
                        player_pos[2],
                    ];
                    let basis = natives::basis_from_euler(0.0, 0.0, angle);
                    let mut poses = Vec::with_capacity(2);
                    if ped_st == 1 {
                        poses.push(PuppetPose {
                            puppet_id: ped_id,
                            visible: 1,
                            bone_count: 0,
                            transform: SceneTransform {
                                axes: basis,
                                pos: ped_target,
                            },
                            bones: std::ptr::null(),
                            parent_puppet_id: 0,
                            seat_or_slot: -3,
                            pose_flags: 0,
                        });
                    }
                    if veh_st == 1 {
                        poses.push(PuppetPose {
                            puppet_id: veh_id,
                            visible: 1,
                            bone_count: 0,
                            transform: SceneTransform {
                                axes: basis,
                                pos: veh_target,
                            },
                            bones: std::ptr::null(),
                            parent_puppet_id: 0,
                            seat_or_slot: -3,
                            pose_flags: 0,
                        });
                        if !self.paint_tested
                            && let Some(src_paint) = self.source_veh_paint
                            && let Some((_, _, veh_ptr, _)) = veh_info
                        {
                            let before_paint = unsafe { paint::capture_vehicle_paint(base, veh_ptr) };
                            self.puppet_paint_before = Some(before_paint);
                            let _ = manager.stage_puppet_vehicle_paint(
                                self.lease_id,
                                veh_id,
                                &src_paint,
                            );
                        }
                        if *SCENE_THEATRE_ENABLED && !self.appearance_tested {
                            if let Some((_, _, veh_ptr, _)) = veh_info {
                                let before =
                                    unsafe { appearance::capture_vehicle_appearance(base, veh_ptr) };
                                self.appearance_before = Some(before);
                                let mut target = EntityAppearance {
                                    appear_flags: APPEAR_FLAG_HAS_DIRT
                                        | APPEAR_FLAG_HAS_DOORS
                                        | APPEAR_FLAG_HAS_LIGHTS
                                        | APPEAR_FLAG_HAS_TYRES,
                                    lights_byte: 1,
                                    door_present_mask: 1,
                                    dirt_level: 0.75,
                                    door_open_ratios: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                                    tyre_burst_flags: 1,
                                    ped_outfit_id: 0,
                                    ..EntityAppearance::default()
                                };
                                if let Some(src_paint) = self.source_veh_paint {
                                    paint::pack_paint_into_legacy_appearance(&src_paint, &mut target);
                                }
                                self.appearance_target = Some(target);
                                let _ =
                                    manager.stage_puppet_appearance(self.lease_id, veh_id, &target);
                            }
                        }
                    }
                    let staged_cal = if iter == PROBE_CYCLES {
                        self.pre_calendar.map(|orig| {
                            let mut shifted = orig;
                            shifted[4] = (orig[4] + 6) % 24;
                            shifted[5] = (orig[5] + 17) % 60;
                            self.calendar_staged = true;
                            shifted
                        })
                    } else {
                        None
                    };
                    let _ = manager.stage_frame(
                        self.lease_id,
                        u64::from(iter),
                        &poses,
                        staged_cal,
                        0,
                        0,
                        0.0,
                    );
                    self.phase = ProbePhase::Moving {
                        iter,
                        ped_id,
                        veh_id,
                        frames: 0,
                        ped_target: ped_target.map(f32::to_bits),
                        veh_target: veh_target.map(f32::to_bits),
                    };
                } else {
                    self.phase = ProbePhase::WaitingSpawn {
                        iter,
                        ped_id,
                        veh_id,
                        frames,
                    };
                }
            }
            ProbePhase::Moving {
                iter,
                ped_id,
                veh_id,
                mut frames,
                ped_target,
                veh_target,
            } => {
                frames = frames.saturating_add(1);
                // On cycle 1 with Stage B3 pose enabled, run the 1-bone upper-arm +45 deg
                // twist test on the ped puppet and hold for ~6 s so a live screenshot confirms it.
                if pose_on && iter == 1 && !self.twist.done {
                    if !self.twist.active {
                        if frames >= 3
                            && let Some((pid, _, ent_ptr, _)) =
                                manager.first_ready_puppet_info(ACTOR_PED)
                            && unsafe { self.twist.prepare_from_live_puppet(base, pid, ent_ptr) }
                        {
                            let basis = natives::basis_from_euler(0.0, 0.0, (iter as f32) * 0.3);
                            let mut twist_poses = Vec::with_capacity(2);
                            twist_poses.push(PuppetPose {
                                puppet_id: pid,
                                visible: 1,
                                bone_count: self.twist.twisted_qts.len() as u32,
                                transform: SceneTransform {
                                    axes: basis,
                                    pos: ped_target.map(f32::from_bits),
                                },
                                bones: self.twist.twisted_qts.as_ptr(),
                                parent_puppet_id: 0,
                                seat_or_slot: -3,
                                pose_flags: PUPPET_POSE_BONES_DUAL_BANK,
                            });
                            if veh_id != 0 && manager.puppet_status(self.lease_id, veh_id) == 1 {
                                twist_poses.push(PuppetPose {
                                    puppet_id: veh_id,
                                    visible: 1,
                                    bone_count: 0,
                                    transform: SceneTransform {
                                        axes: basis,
                                        pos: veh_target.map(f32::from_bits),
                                    },
                                    bones: std::ptr::null(),
                                    parent_puppet_id: 0,
                                    seat_or_slot: -3,
                                    pose_flags: 0,
                                });
                            }
                            let staged = manager.stage_frame(
                                self.lease_id,
                                1000 + u64::from(frames),
                                &twist_poses,
                                None,
                                0,
                                0,
                                0.0,
                            );
                            if !staged {
                                tracing::warn!(
                                    pid,
                                    bone_count = self.twist.twisted_qts.len(),
                                    "scene-pose-probe: stage_frame rejected 1-bone twist pose"
                                );
                                self.twist.active = false;
                                self.twist.last_prep_err = Some("stage_frame_rejected");
                            }
                        }
                        if !self.twist.active && frames >= PROBE_TWIST_PREP_LIMIT {
                            tracing::warn!(
                                frames,
                                reason = ?self.twist.last_prep_err,
                                "scene-pose-probe: 1-bone twist preparation timed out"
                            );
                            self.twist.done = true;
                        }
                        if self.twist.active || (!self.twist.done && frames < PROBE_TWIST_PREP_LIMIT) {
                            self.phase = ProbePhase::Moving {
                                iter,
                                ped_id,
                                veh_id,
                                frames,
                                ped_target,
                                veh_target,
                            };
                            return;
                        }
                    } else {
                        self.twist.hold_frames = self.twist.hold_frames.saturating_add(1);
                        let hold_target =
                            PROBE_CYCLE1_HOLD_FRAMES.max(pose::ProbeTwistTest::HOLD_TARGET_FRAMES);
                        let is_final = self.twist.hold_frames >= hold_target;
                        let should_verify = !self.twist.verified
                            && self.twist.hold_frames >= pose::ProbeTwistTest::VERIFY_AT_FRAME
                            && (self.twist.hold_frames == pose::ProbeTwistTest::VERIFY_AT_FRAME
                                || self.twist.hold_frames % 15 == 0
                                || is_final);
                        if should_verify
                            && let Some((_, _, ent_ptr, _)) =
                                manager.first_ready_puppet_info(ACTOR_PED)
                        {
                            unsafe { self.twist.verify_readback(base, ent_ptr, is_final) };
                        }
                        if !is_final {
                            self.phase = ProbePhase::Moving {
                                iter,
                                ped_id,
                                veh_id,
                                frames,
                                ped_target,
                                veh_target,
                            };
                            return;
                        }
                        self.twist.active = false;
                        self.twist.done = true;
                        pose::clear_overrides();
                    }
                } else if frames < PROBE_MOVE_HOLD_FRAMES {
                    self.phase = ProbePhase::Moving {
                        iter,
                        ped_id,
                        veh_id,
                        frames,
                        ped_target,
                        veh_target,
                    };
                    return;
                }
                let mut ped_err = -1.0f32;
                let mut ped_handle = [0u64; 2];
                if let Some((_, h, _, _)) = manager.first_ready_puppet_info(ACTOR_PED) {
                    ped_handle = h;
                    let cur = natives::unpack_vec3(unsafe {
                        natives::call_native(base, natives::NATIVE_GET_ENTITY_COORDS, &[h[0], h[1], 1], 2)
                    });
                    ped_err = natives::dist3(cur, ped_target.map(f32::from_bits));
                    self.total_move_err_m += ped_err;
                    self.move_samples += 1;
                }
                let mut veh_err = -1.0f32;
                let mut veh_handle = [0u64; 2];
                if let Some((_, h, veh_ptr, _)) = manager.first_ready_puppet_info(ACTOR_VEHICLE) {
                    veh_handle = h;
                    let cur = natives::unpack_vec3(unsafe {
                        natives::call_native(base, natives::NATIVE_GET_ENTITY_COORDS, &[h[0], h[1], 1], 2)
                    });
                    veh_err = natives::dist3(cur, veh_target.map(f32::from_bits));
                    self.total_move_err_m += veh_err;
                    self.move_samples += 1;

                    if !self.paint_tested
                        && let Some(src_paint) = self.source_veh_paint
                    {
                        let puppet_before = self.puppet_paint_before.take().unwrap_or_default();
                        let src_diag = self.source_veh_paint_diag.unwrap_or_default();
                        let applied = unsafe { paint::capture_vehicle_paint(base, veh_ptr) };
                        let applied_diag =
                            unsafe { paint::capture_vehicle_paint_diag(base, veh_ptr) };
                        let breakdown = paint::evaluate_paint_match(
                            &src_paint,
                            &applied,
                            Some(&applied_diag.all_mods[..applied_diag.unique_mod_count]),
                            Some(src_diag.mat_map_hash),
                            Some(&applied_diag),
                        );
                        let paint_ok = breakdown.full_ok();
                        self.paint_tested = true;
                        self.paint_roundtrip_ok = paint_ok;
                        tracing::info!(
                            iter,
                            combo = format_args!(
                                "cap={} before={} applied={} (cnt={})",
                                src_paint.color_combo_idx,
                                puppet_before.color_combo_idx,
                                applied.color_combo_idx,
                                applied.color_combo_count
                            ),
                            b0 = format_args!(
                                "cap={} applied={}",
                                src_paint.paint_byte0, applied.paint_byte0
                            ),
                            b2 = format_args!(
                                "cap={} applied={}",
                                src_paint.paint_byte2, applied.paint_byte2
                            ),
                            livery = format_args!(
                                "cap={} applied={}",
                                src_paint.livery_index, applied.livery_index
                            ),
                            seed = format_args!(
                                "cap={:#x} applied={:#x}",
                                src_paint.entity_seed, applied.entity_seed
                            ),
                            preset = format_args!(
                                "cap={:#x} applied={:#x}",
                                src_paint.preset_hash, applied.preset_hash
                            ),
                            mods_n = format_args!(
                                "cap={} applied={} raw={}->{}",
                                src_paint.mod_count,
                                applied.mod_count,
                                src_diag.raw_mod_count,
                                applied_diag.raw_mod_count
                            ),
                            pal_slot = format_args!(
                                "cap={} before={} applied={} (per-entity GPU slot)",
                                src_paint.palette_row_idx,
                                puppet_before.palette_row_idx,
                                applied.palette_row_idx
                            ),
                            mat_map = format_args!(
                                "cap={:#018x} applied={:#018x}",
                                src_diag.mat_map_hash, applied_diag.mat_map_hash
                            ),
                            gpu_state = format_args!(
                                "built={} dirty={}",
                                applied_diag.palette_built, applied_diag.dirty_pending
                            ),
                            tint_s = format_args!(
                                "cap={:.3} applied={:.3}",
                                src_paint.tint_scalar, applied.tint_scalar
                            ),
                            checks = format_args!(
                                "pal={} tint={} liv={} preset={} mods={} mat={} gpu={}",
                                breakdown.palette_ok,
                                breakdown.tint_ok,
                                breakdown.livery_ok,
                                breakdown.preset_ok,
                                breakdown.mods_ok,
                                breakdown.mat_map_ok,
                                breakdown.gpu_rebuilt_ok
                            ),
                            paint_match = paint_ok,
                            "scene-probe-paint: captured vs applied vehicle paint roundtrip"
                        );
                    }

                    if *SCENE_THEATRE_ENABLED
                        && !self.appearance_tested
                        && let Some(before) = self.appearance_before.take()
                    {
                        let target = self.appearance_target.take().unwrap_or_default();
                        let after = unsafe { appearance::capture_vehicle_appearance(base, veh_ptr) };
                        let paint_ok = if (target.appear_flags & APPEAR_FLAG_HAS_PAINT) != 0 {
                            (after.appear_flags & APPEAR_FLAG_HAS_PAINT) != 0
                                && after.primary_color == target.primary_color
                                && after.secondary_color == target.secondary_color
                                && (after.custom_color_rgba & 0xFFFF)
                                    == (target.custom_color_rgba & 0xFFFF)
                        } else {
                            true
                        };
                        let dirt_ok = (after.appear_flags & APPEAR_FLAG_HAS_DIRT) != 0
                            && (after.dirt_level - 0.75).abs() < 0.05;
                        let door0_ok = (after.appear_flags & APPEAR_FLAG_HAS_DOORS) != 0
                            && (after.door_present_mask & 1) != 0
                            && after.door_open_ratios[0] > 0.5;
                        let tyre0_ok = (after.appear_flags & APPEAR_FLAG_HAS_TYRES) != 0
                            && (after.tyre_burst_flags & 1) != 0;
                        let ok = paint_ok
                            && dirt_ok
                            && tyre0_ok
                            && ((after.door_present_mask & 1) == 0 || door0_ok);
                        self.appearance_tested = true;
                        self.appearance_roundtrip_ok = ok;
                        tracing::info!(
                            iter,
                            primary = format_args!("{}->{}", before.primary_color, after.primary_color),
                            secondary = format_args!("{}->{}", before.secondary_color, after.secondary_color),
                            custom = format_args!("{:#010x}->{:#010x}", before.custom_color_rgba, after.custom_color_rgba),
                            dirt = format_args!("{:.2}->{:.2}", before.dirt_level, after.dirt_level),
                            door0 = format_args!("{:.2}->{:.2}", before.door_open_ratios[0], after.door_open_ratios[0]),
                            lights = format_args!("{}->{}", before.lights_byte, after.lights_byte),
                            tyres = format_args!("{:#x}->{:#x}", before.tyre_burst_flags, after.tyre_burst_flags),
                            paint_ok,
                            dirt_ok,
                            door0_ok,
                            tyre0_ok,
                            ok,
                            "scene-probe-theatre: appearance_roundtrip"
                        );
                    }
                }
                if *SCENE_THEATRE_ENABLED && !self.theatre_pause_logged {
                    let ts = theatre::stats();
                    if ts.paused_script_ticks > 0 {
                        self.theatre_pause_logged = true;
                        tracing::info!(
                            iter,
                            pause = "on",
                            paused_threads = ts.paused_thread_count,
                            paused_ticks = ts.paused_script_ticks,
                            traffic_suppressed = ts.traffic_spawns_suppressed,
                            parked_suppressed = ts.parked_spawns_suppressed,
                            frozen_ambient = ts.frozen_ambient_count,
                            player_isolated = ts.player_isolated,
                            save_gate_closed = save_gate::is_closed(),
                            "scene-probe-theatre: pause=on"
                        );
                    }
                }
                let pre_pools = pools;
                if ped_id != 0 {
                    let _ = manager.puppet_destroy(self.lease_id, ped_id);
                }
                if veh_id != 0 {
                    let _ = manager.puppet_destroy(self.lease_id, veh_id);
                }
                let pose_puppet_all = if pose_on {
                    pose::telemetry_totals().2
                } else {
                    POSE_PUPPET_ALL.load(Ordering::Relaxed)
                };
                tracing::info!(
                    iter,
                    ped_err_m = format_args!("{ped_err:.3}"),
                    veh_err_m = format_args!("{veh_err:.3}"),
                    pose_puppet_all,
                    "scene-probe: cycle moved + queued destroy"
                );
                self.phase = ProbePhase::WaitingDelete {
                    iter,
                    frames: 0,
                    ped_handle,
                    veh_handle,
                    pre_pools,
                };
            }
            ProbePhase::WaitingDelete {
                iter,
                mut frames,
                ped_handle,
                veh_handle,
                pre_pools,
            } => {
                frames = frames.saturating_add(1);
                if frames < PROBE_DELETE_WAIT_FRAMES || manager.pending_destroy_len() > 0 {
                    self.phase = ProbePhase::WaitingDelete {
                        iter,
                        frames,
                        ped_handle,
                        veh_handle,
                        pre_pools,
                    };
                    return;
                }
                let ped_deleted_ok = if !natives::is_null_handle(ped_handle) {
                    self.ped_del_checked += 1;
                    let exists = unsafe {
                        natives::call_native(base, natives::NATIVE_DOES_ENTITY_EXIST, &ped_handle, 1)[0]
                            != 0
                    };
                    if !exists {
                        self.ped_del_ok += 1;
                    }
                    Some(!exists)
                } else {
                    None
                };
                let veh_deleted_ok = if !natives::is_null_handle(veh_handle) {
                    self.veh_del_checked += 1;
                    let exists = unsafe {
                        natives::call_native(base, natives::NATIVE_DOES_ENTITY_EXIST, &veh_handle, 1)[0]
                            != 0
                    };
                    if !exists {
                        self.veh_del_ok += 1;
                    }
                    Some(!exists)
                } else {
                    None
                };
                self.cycles_completed += 1;
                tracing::info!(
                    iter,
                    ped_deleted_ok = ?ped_deleted_ok,
                    veh_deleted_ok = ?veh_deleted_ok,
                    peds_before_del = pre_pools.peds_occupied,
                    peds_after_del = pools.peds_occupied,
                    peds_baseline = self.baseline_pools.peds_occupied,
                    vehs_before_del = pre_pools.vehs_occupied,
                    vehs_after_del = pools.vehs_occupied,
                    vehs_baseline = self.baseline_pools.vehs_occupied,
                    "scene-probe: cycle delete complete"
                );
                if iter < PROBE_CYCLES {
                    self.phase = ProbePhase::StartingCycle { iter: iter + 1 };
                } else {
                    if *SCENE_THEATRE_ENABLED {
                        let ts = theatre::stats();
                        tracing::info!(
                            traffic_suppressed = ts.traffic_spawns_suppressed,
                            parked_suppressed = ts.parked_spawns_suppressed,
                            peds = format_args!("{}->{}", self.baseline_pools.peds_occupied, pools.peds_occupied),
                            vehs = format_args!("{}->{}", self.baseline_pools.vehs_occupied, pools.vehs_occupied),
                            frozen_ambient = ts.frozen_ambient_count,
                            "scene-probe-theatre: spawn_suppression"
                        );
                    }
                    let puppet_count = manager.active_puppet_count();
                    let exiting_id = self.lease_id;
                    let mut exited_id = 0u64;
                    let _ = manager.exit_lease(exiting_id, |id| {
                        pose::clear_overrides();
                        exited_id = id;
                    });
                    pose::clear_overrides();
                    let deferred = if *SCENE_THEATRE_ENABLED {
                        theatre::on_lease_teardown(
                            Some(exited_id),
                            theatre::TeardownReason::SceneExit,
                            puppet_count,
                        )
                    } else {
                        false
                    };
                    super::release_save_gate(exited_id);
                    tracing::info!(deferred, "scene-probe: lease over, the world is put right before the saves open");
                    self.lease_id = 0;
                    self.let_go = Some(Instant::now());
                    self.phase = ProbePhase::WaitingTheatreRestore { frames: 0 };
                }
            }
            ProbePhase::WaitingTheatreRestore { mut frames } => {
                frames = frames.saturating_add(1);
                let ts = theatre::stats();
                let waiting_script_restore =
                    ts.script_pause_hook && ts.paused_script_ticks > 0 && ts.script_pause_restores == 0;
                let waiting_theatre = *SCENE_THEATRE_ENABLED
                    && (ts.script_pause_active
                        || ts.spawn_suppress_active
                        || waiting_script_restore);
                let waiting = waiting_theatre
                    || save_gate::is_closed()
                    || (self.calendar_staged && frames < 2);
                if frames < 60 && waiting {
                    self.phase = ProbePhase::WaitingTheatreRestore { frames };
                    return;
                }
                if self.calendar_staged
                    && let Some(orig_cal) = self.pre_calendar
                {
                    let after_cal = unsafe { snapshot::read_calendar_best_effort(base) };
                    let after_paused = unsafe { snapshot::read_clock_paused(base) };
                    self.calendar_restore_ok = calendar_matches_restored(
                        &orig_cal,
                        &after_cal,
                        self.pre_clock_paused,
                        self.let_go.map_or(0.0, |at| at.elapsed().as_secs_f32()),
                    ) && after_paused == self.pre_clock_paused;
                    tracing::info!(
                        before = ?orig_cal,
                        after = ?after_cal,
                        paused_before = self.pre_clock_paused,
                        paused_after = after_paused,
                        calendar_restore_ok = self.calendar_restore_ok,
                        "scene-probe-director: calendar save/restore check"
                    );
                }
                if *SCENE_THEATRE_ENABLED {
                    tracing::info!(
                        pause = "off",
                        restores = ts.script_pause_restores,
                        paused_threads = ts.paused_thread_count,
                        script_pause_active = ts.script_pause_active,
                        spawn_suppress_active = ts.spawn_suppress_active,
                        frozen_ambient = ts.frozen_ambient_count,
                        player_isolated = ts.player_isolated,
                        save_gate_closed = save_gate::is_closed(),
                        appearance_roundtrip_ok = self.appearance_roundtrip_ok,
                        "scene-probe-theatre: pause=off"
                    );
                }
                self.log_summary(pools, pose_on);
                self.phase = ProbePhase::Done;
            }
            ProbePhase::Done => {}
        }
    }

    fn log_summary(&self, pools: snapshot::PoolCounts, pose_on: bool) {
        let gate = save_gate::stats();
        let avg_err = if self.move_samples > 0 {
            self.total_move_err_m / (self.move_samples as f32)
        } else {
            -1.0
        };
        let (p_tot, p_plr, p_pup, cap_hits, cap_bytes, ov_hits, part_sup) = if pose_on {
            pose::telemetry_totals()
        } else {
            (
                POSE_TOTAL_ALL.load(Ordering::Relaxed),
                POSE_PLAYER_ALL.load(Ordering::Relaxed),
                POSE_PUPPET_ALL.load(Ordering::Relaxed),
                0,
                0,
                0,
                0,
            )
        };
        tracing::info!(
            cycles = format_args!("{}/{}", self.cycles_completed, PROBE_CYCLES),
            ped_ok = self.ped_ok,
            npc_ped_ok = format_args!("{}/{}", self.npc_ped_ok, self.npc_ped_checked),
            veh_ok = self.veh_ok,
            ped_del_ok = format_args!("{}/{}", self.ped_del_ok, self.ped_del_checked),
            veh_del_ok = format_args!("{}/{}", self.veh_del_ok, self.veh_del_checked),
            hook_captures = self.hook_captures,
            avg_move_err_m = format_args!("{avg_err:.3}"),
            ped_pool = format_args!("{}->{}", self.baseline_pools.peds_occupied, pools.peds_occupied),
            veh_pool = format_args!("{}->{}", self.baseline_pools.vehs_occupied, pools.vehs_occupied),
            obj_pool = format_args!("{}->{}", self.baseline_pools.objs_occupied, pools.objs_occupied),
            pose_total = p_tot,
            pose_player = p_plr,
            pose_puppet = p_pup,
            pose_hook = POSE_HOOK_INSTALLED.load(Ordering::Acquire) || pose_on,
            save_gate_closed = gate.closed,
            save_gate_transitions = gate.transitions,
            appearance_roundtrip_ok = self.appearance_roundtrip_ok,
            paint_roundtrip_ok = self.paint_roundtrip_ok,
            model_valid_ok = self.model_valid_ok,
            weather_count = self.weather_count,
            weather_list_ok = self.weather_list_ok,
            anim_unsupported_ok = self.anim_unsupported_ok,
            calendar_restore_ok = self.calendar_restore_ok,
            "scene-probe: SUMMARY"
        );
        let cc = crowd::capture_cost_report();
        tracing::info!(
            samples = cc.samples,
            capture_avg_us = cc.avg_us,
            capture_max_us = cc.max_us,
            capture_last_us = cc.last_us,
            last_entities = cc.last_entities,
            last_peds = cc.last_peds,
            last_vehs = cc.last_vehicles,
            last_parked_vehs = cc.last_parked_vehicles,
            last_props = cc.last_props,
            last_veh_wheels_ok = cc.last_veh_wheels_ok,
            last_veh_bones_ok = cc.last_veh_bones_ok,
            max_puppets = MAX_PUPPETS_PER_LEASE,
            paint_roundtrip_ok = self.paint_roundtrip_ok,
            "scene-probe-crowd: SUMMARY"
        );
        if pose_on {
            let ov_after = pose::rcu().map_or(0, |r| r.override_active_count());
            let (calls_db0_all, calls_fast_all, calls_gen_all, capture_skipped_cap) =
                pose::telemetry_hook_totals();
            tracing::info!(
                calls_db0_all,
                calls_fast_all,
                calls_gen_all,
                capture_hits_all = cap_hits,
                capture_bytes_all = cap_bytes,
                capture_skipped_cap,
                override_hits_all = ov_hits,
                partial_suppressed_all = part_sup,
                twist_verified = self.twist.verified,
                twist_bone_name = self.twist.target_bone_name.as_str(),
                twist_angle_deg = format_args!("{:.2}", self.twist.twist_angle_deg),
                twist_readback_err_deg = format_args!("{:.3}", self.twist.readback_err_deg),
                twist_prep_err = ?self.twist.last_prep_err,
                override_active_after_exit = ov_after,
                "scene-pose-probe: SUMMARY"
            );
        }
    }
}

/// Whether `after` is the clock `orig` again, `real_secs` after the lease was
/// let go. A clock that was paused has to stand where it stood. One that ran
/// runs on at 8.5 game seconds a second [measured, three runs], and its seconds
/// are where it is inside the game's minute: they jump by up to 59 as it is let
/// go, and as well back.
pub fn calendar_matches_restored(
    orig: &[i32; 8],
    after: &[i32; 8],
    was_paused: bool,
    real_secs: f32,
) -> bool {
    const DAY: i64 = 86_400;
    let of_day = |c: &[i32; 8]| i64::from(c[4]) * 3600 + i64::from(c[5]) * 60 + i64::from(c[6]);
    let (from, to) = (of_day(orig), of_day(after));
    // The nearer way round: a few seconds past midnight are a few, not a day.
    let delta = (to - from + DAY / 2).rem_euclid(DAY) - DAY / 2;
    let same_date = orig[0..4] == after[0..4];
    if was_paused {
        return same_date && delta == 0;
    }
    let past_midnight = !(0..DAY).contains(&(from + delta));
    let most = 60 + (10.0 * real_secs.clamp(0.0, 60.0)) as i64;
    same_date != past_midnight && (-59..=most).contains(&delta)
}

#[cfg(test)]
mod tests {
    use super::calendar_matches_restored;

    #[test]
    fn calendar_restore_check_accepts_restored_clock_and_rejects_shifted_or_stale() {
        let orig = [2, 15, 11, 2026, 9, 15, 30, 0];
        let at = |h, m, s| [2, 15, 11, 2026, h, m, s, 0];
        let ok = |after: [i32; 8], secs| calendar_matches_restored(&orig, &after, false, secs);
        assert!(ok(orig, 0.0));
        assert!(ok(at(9, 15, 34), 0.1));
        assert!(ok(at(9, 15, 0), 0.1), "back inside its minute");
        assert!(ok(at(9, 16, 22), 0.07), "on by 52 seconds in 68 ms, as in probe 7");
        assert!(!ok(at(9, 18, 26), 0.1), "+176 s, the true fault of probe 6");
        assert!(ok(at(9, 18, 26), 14.0), "but 14 seconds of running are that much");
        assert!(!ok(at(15, 32, 30), 1.0));
        assert!(!ok([3, 16, 11, 2026, 9, 15, 30, 0], 1.0), "the same hour of another day");

        // Paused before the lease: exactly where it stood.
        assert!(calendar_matches_restored(&orig, &orig, true, 5.0));
        assert!(!calendar_matches_restored(&orig, &at(9, 15, 34), true, 5.0));

        let before = [2, 15, 11, 2026, 23, 59, 50, 0];
        let behind = [3, 16, 11, 2026, 0, 0, 5, 0];
        assert!(calendar_matches_restored(&before, &behind, false, 0.1));
        assert!(!calendar_matches_restored(&before, &behind, true, 0.1));
        assert!(!calendar_matches_restored(&before, &[2, 15, 11, 2026, 0, 0, 5, 0], false, 0.1), "a day back");
    }
}
