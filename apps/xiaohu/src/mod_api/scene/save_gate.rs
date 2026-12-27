//! Save-admission gate for active 3D replay scene leases.
//!
//! Blocks three independent sinks while a scene lease is open:
//! 1. Retail write funnel `BeginSaveData` (`0x28d2630`, covers both `XGameSave`
//!    and `type == 5` direct-filesystem profile/settings writes).
//! 2. Retail delete funnel `BeginDeleteSaveData` (`0x28d3910`).
//! 3. HLE `XGameSave` storage fence (`xiaohu_hle::modules::xgamesave`).
//!
//! The title's own autosave does not come so far: it is not begun while the gate is shut
//! ([`autosave_wanted_detour`]). Refused half way, it puts "Couldn't autosave. Retry?" over the whole
//! picture, over a scene that may be filmed.
//!
//! The gate outlives the lease. When the lease ends, the world still holds puppets, a changed
//! clock and a changed weather until the next script tick has put them right, and a save that
//! the title began meanwhile may carry them. So the end of a lease only marks the gate
//! ([`begin_release`]); the script tick opens it ([`release_tick`]) once all is put right and the
//! title has had no save under way for some ticks. It does not open while the title stands, in its
//! pause menu or behind a question: no script tick comes there, the world is still the scene's, and
//! what is saved from there goes into the player's own slot. Back in the game a tick comes at once.
//!
//! Off by default: `install()` is only called when `XIAOHU_MOD_HOST_API=1` and
//! `XIAOHU_EDITOR_SCENE=1` on the verified retail 1.0.2.1 image.

use std::sync::{LazyLock, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

/// Retail `BeginSaveData(CGameSaveUser* rcx, SaveMeta* rdx, const void* buf r8, u32 len r9d) -> bool`.
const WRITE_FUNNEL_RVA: usize = 0x028D_2630;
/// 14 clean prologue bytes (0 RIP-rel, 0 branches), verified in `re-b0-rva.md`.
const WRITE_FUNNEL_PROLOGUE: [u8; 14] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x49, 0x89, 0xD6,
];

/// Retail `BeginDeleteSaveData(CGameSaveUser* rcx, const char* container rdx) -> bool`.
const DELETE_FUNNEL_RVA: usize = 0x028D_3910;
/// 15 clean prologue bytes (0 RIP-rel, 0 branches), verified in `re-b0-rva.md`.
const DELETE_FUNNEL_PROLOGUE: [u8; 15] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xD7, 0xBA, 0x08, 0x00, 0x00, 0x00,
];

/// The scripts ask for the autosave through one native (`0x4461180`), and all it does ends in this
/// call: the autosave's job is put into the save module's queue. The call answers 0 where there is no
/// room, and then the scripts hear the same "no", without a word to the player, as with the autosave
/// switched off in the title's settings (`0x448180e`) or while it loads.
const AUTOSAVE_QUEUED_RVA: usize = 0x028B_B527;
const AUTOSAVE_QUEUED: [u8; 5] = [0xE8, 0xC4, 0x6B, 0x02, 0x03];
/// What it calls: `(job) -> bool`.
const PUT_IN_QUEUE_RVA: usize = 0x058E_20F0;

/// Primary `CGameSaveUser` array base (`stride = 0x7f0`, `[user + 0x00]` state:
/// `<= 1` idle, `4` SAVING, `8` DELETING).
const GAME_SAVE_USER0_RVA: usize = 0x079F_7858;
const SAVE_TYPE_PROFILE_DIRECT: u32 = 5;
/// A game, by hand or by itself (`0x28d03a0`, for `0x289b800` alone). The other kinds are none: 3 is the
/// container `Player`, 2,012 bytes, written some seconds after a game is read, 9 the profile
/// (`0x28a01b0`). One of those refused is no reason to tell the player of a game that was not saved,
/// nor to ask for an autosave.
const SAVE_TYPE_GAME: u32 = 1;
/// What the save module is at (`i32`), 0 for nothing. A save is 5 into a slot the player has chosen
/// and 6 into the autosave's (`0x28b834d` to `0x28b836b`: `5 + (slot < 0)`); the profile's, a load
/// and a look at the slots have numbers of their own. The title begins no save itself before this
/// is 0 (`0x28b8300`). Its `IS_SAVE_IN_PROGRESS` (`0x1580e80`) knows the 6 alone, and nothing of a
/// save made by hand.
const SAVE_OPERATION_RVA: usize = 0x09DF_77C4;
const SAVES_BY_HAND: u32 = 5;
const SAVES_BY_ITSELF: u32 = 6;
/// How many operations wait in the save module's queue (`i32`), the second test there. A save is
/// put in as it is asked for (`0x1bfa970`) and taken out when it is through (`0x1d79020`). What
/// kind an operation is only a thread of the title may ask; a load waits for nobody's scene either.
///
/// It gathers the world first (`0x28b80b0`, steps 5 to 8) and only then begins to write (step 9, where
/// the operation is set). A save that could not be written stays where it is while the title asks
/// whether to try again (`0x289b3d2`), and a yes writes what was gathered before: it counts as one
/// under way until the question is answered.
const SAVE_QUEUE_COUNT_RVA: usize = 0x078C_CD68;

/// Script ticks without a save under way before the gate opens after a scene.
pub const RELEASE_QUIET_TICKS: u32 = 3;
/// The gate opens after so many ticks at the latest: a save module that says "busy" for ever must
/// not cost the player every later save. A save takes seconds; this is half a minute at 60 fps.
pub const RELEASE_MAX_TICKS: u32 = 1_800;

/// `XIAOHU_EDITOR_SAVE_GUARD` (on; `0` to compare): a save made by hand counts as one, a refused one
/// is made up after the scene, the world is not frozen in the midst of one, and a scene ends with
/// the player's life or when its mod has lost it.
static GUARD: LazyLock<bool> =
    LazyLock::new(|| std::env::var("XIAOHU_EDITOR_SAVE_GUARD").as_deref().map(str::trim) != Ok("0"));

pub fn guard() -> bool {
    *GUARD
}

static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);
static HOOKS_INSTALLED: AtomicBool = AtomicBool::new(false);
static WRITE_ORIG: AtomicUsize = AtomicUsize::new(0);
static DELETE_ORIG: AtomicUsize = AtomicUsize::new(0);
/// Where [`PUT_IN_QUEUE_RVA`] is.
static PUT_IN_QUEUE: AtomicUsize = AtomicUsize::new(0);

static GATE_CLOSED: AtomicBool = AtomicBool::new(false);
static TITLE_IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);
static WRITE_DENIED: AtomicU64 = AtomicU64::new(0);
static PROFILE_WRITE_DENIED: AtomicU64 = AtomicU64::new(0);
static DELETE_DENIED: AtomicU64 = AtomicU64::new(0);
/// Requests for an autosave since the gate shut that were answered with no.
static AUTOSAVES_PUT_OFF: AtomicU64 = AtomicU64::new(0);
static TRANSITIONS: AtomicU64 = AtomicU64::new(0);
/// The lease of the closed gate has ended; mirrors [`SaveGateMachine::releasing`] for the tick.
static RELEASING: AtomicBool = AtomicBool::new(false);
/// A game ([`SAVE_TYPE_GAME`]) was refused since the gate shut, or an autosave put off: the player is
/// told once it is open, not over a scene that may be filmed.
static GAME_REFUSED: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateState {
    Open,
    Closed { lease_id: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateRefusal {
    AlreadyClosed { owner_lease: u64 },
    TitleSaveInFlight,
    HleSaveInFlight(usize),
    InvalidLease,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GateStats {
    pub closed: bool,
    pub lease_id: u64,
    pub transitions: u64,
    pub title_write_denied: u64,
    pub title_profile_write_denied: u64,
    pub title_delete_denied: u64,
    pub hle_denied: u64,
}

/// Since the lease of a closed gate ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Release {
    waited: u32,
    quiet: u32,
}

/// Pure, testable save-gate state machine.
#[derive(Debug)]
#[allow(dead_code)]
pub struct SaveGateMachine {
    state: GateState,
    release: Option<Release>,
    transitions: u64,
    write_denied: u64,
    profile_write_denied: u64,
    delete_denied: u64,
}

#[allow(dead_code)]
impl SaveGateMachine {
    pub const fn new() -> Self {
        Self {
            state: GateState::Open,
            release: None,
            transitions: 0,
            write_denied: 0,
            profile_write_denied: 0,
            delete_denied: 0,
        }
    }

    pub fn state(&self) -> GateState {
        self.state
    }

    pub fn is_closed(&self) -> bool {
        matches!(self.state, GateState::Closed { .. })
    }

    pub fn transitions(&self) -> u64 {
        self.transitions
    }

    pub fn try_close<F>(
        &mut self,
        lease_id: u64,
        title_save_busy: bool,
        close_hle: F,
    ) -> Result<(), GateRefusal>
    where
        F: FnOnce() -> Result<(), usize>,
    {
        if lease_id == 0 {
            return Err(GateRefusal::InvalidLease);
        }
        if let GateState::Closed { lease_id: owner } = self.state {
            // A scene right after another one takes the gate over as it is: still closed.
            if self.release.take().is_some() {
                self.state = GateState::Closed { lease_id };
                return Ok(());
            }
            return Err(GateRefusal::AlreadyClosed { owner_lease: owner });
        }
        if title_save_busy {
            return Err(GateRefusal::TitleSaveInFlight);
        }
        close_hle().map_err(GateRefusal::HleSaveInFlight)?;
        self.state = GateState::Closed { lease_id };
        self.transitions = self.transitions.saturating_add(1);
        Ok(())
    }

    /// `lease_id` has ended: the gate stays closed until [`Self::release_tick`] says that it may
    /// open. False if the gate is not this lease's, or knows already.
    pub fn begin_release(&mut self, lease_id: u64) -> bool {
        if self.state != (GateState::Closed { lease_id }) || self.release.is_some() {
            return false;
        }
        self.release = Some(Release::default());
        true
    }

    pub fn releasing(&self) -> bool {
        self.release.is_some()
    }

    /// One script tick in a world that is put right: `Some(lease)` when the gate may open now.
    pub fn release_tick(&mut self, save_busy: bool) -> Option<u64> {
        let GateState::Closed { lease_id } = self.state else {
            return None;
        };
        let release = self.release.as_mut()?;
        release.waited = release.waited.saturating_add(1);
        release.quiet = if save_busy { 0 } else { release.quiet.saturating_add(1) };
        (release.quiet >= RELEASE_QUIET_TICKS || release.waited >= RELEASE_MAX_TICKS)
            .then_some(lease_id)
    }

    pub fn open_for_lease<F>(&mut self, lease_id: u64, open_hle: F) -> bool
    where
        F: FnOnce(),
    {
        match self.state {
            GateState::Closed { lease_id: owner } if owner == lease_id => {
                self.state = GateState::Open;
                self.release = None;
                self.transitions = self.transitions.saturating_add(1);
                open_hle();
                true
            }
            _ => false,
        }
    }

    pub fn force_open<F>(&mut self, open_hle: F) -> bool
    where
        F: FnOnce(),
    {
        self.release = None;
        if matches!(self.state, GateState::Closed { .. }) {
            self.state = GateState::Open;
            self.transitions = self.transitions.saturating_add(1);
            open_hle();
            true
        } else {
            open_hle();
            false
        }
    }

    pub fn check_write_allowed(&mut self, save_type: u32) -> bool {
        if self.is_closed() {
            self.write_denied = self.write_denied.saturating_add(1);
            if save_type == SAVE_TYPE_PROFILE_DIRECT {
                self.profile_write_denied = self.profile_write_denied.saturating_add(1);
            }
            false
        } else {
            true
        }
    }

    pub fn check_delete_allowed(&mut self) -> bool {
        if self.is_closed() {
            self.delete_denied = self.delete_denied.saturating_add(1);
            false
        } else {
            true
        }
    }
}

static MACHINE: Mutex<SaveGateMachine> = Mutex::new(SaveGateMachine::new());

struct InFlightGuard;
impl InFlightGuard {
    fn enter() -> Self {
        TITLE_IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
        Self
    }
}
impl Drop for InFlightGuard {
    fn drop(&mut self) {
        TITLE_IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
    }
}

fn title_user_saving(base: usize) -> bool {
    if TITLE_IN_FLIGHT.load(Ordering::SeqCst) > 0 {
        return true;
    }
    if base == 0 || !HOOKS_INSTALLED.load(Ordering::Acquire) {
        return false;
    }
    // SAFETY: verified retail 1.0.2.1 image mapped at `base`; `[0x79f7858]` is
    // `CGameSaveUser[0].state` (<= 1 idle, 4 SAVING, 8 DELETING).
    // `[0x9df77c4]` is the save module's operation, a `DWORD` the title compares the same way,
    // `[0x78ccd68]` the count of its queue.
    let (state, operation, queued) = unsafe { save_module(base) };
    if operation == SAVES_BY_HAND && !guard() {
        return is_saving(state, 0, queued);
    }
    is_saving(state, operation, queued)
}

/// State of the save user, operation of the save module, and how many wait in its queue.
///
/// # Safety
/// `base` is the mapped retail 1.0.2.1 title image.
unsafe fn save_module(base: usize) -> (u32, u32, i32) {
    unsafe {
        (
            ((base + GAME_SAVE_USER0_RVA) as *const u32).read_volatile(),
            ((base + SAVE_OPERATION_RVA) as *const u32).read_volatile(),
            ((base + SAVE_QUEUE_COUNT_RVA) as *const i32).read_volatile(),
        )
    }
}

/// A save that waits in the queue counts: shut out once it is its turn, it would be lost, and the
/// title would say that it could not save.
fn is_saving(user_state: u32, operation: u32, queued: i32) -> bool {
    user_state > 1 || matches!(operation, SAVES_BY_HAND | SAVES_BY_ITSELF) || queued > 0
}

/// Whether the title is at a save that is written, as far as a scene could tell: a world that is
/// frozen now would stop it half way. Never where no scene can be.
pub fn save_under_way() -> bool {
    guard()
        && xiaohu_hle::modules::xgamesave::writes()
        && title_user_saving(IMAGE_BASE.load(Ordering::Acquire))
}

/// For the log, when a scene has to wait: what [`is_saving`] was asked.
pub fn busy_with() -> (u32, u32, i32) {
    let base = IMAGE_BASE.load(Ordering::Acquire);
    if base == 0 || !hooks_installed() {
        return (0, 0, 0);
    }
    // SAFETY: `install` leaves the base of the verified image.
    unsafe { save_module(base) }
}

unsafe fn record_begin_save_denied(user: usize, meta: *const u8, len: u32) {
    let save_type = if !meta.is_null() {
        // SAFETY: `SaveMeta` passed by title has `u32 saveType` at `+0x08`.
        unsafe { *(meta.add(0x08) as *const u32) }
    } else {
        0
    };
    WRITE_DENIED.fetch_add(1, Ordering::Relaxed);
    if save_type == SAVE_TYPE_PROFILE_DIRECT {
        PROFILE_WRITE_DENIED.fetch_add(1, Ordering::Relaxed);
    } else if save_type == SAVE_TYPE_GAME {
        GAME_REFUSED.store(true, Ordering::Release);
    }
    tracing::info!(
        user = format_args!("{user:#x}"),
        save_type,
        direct_profile = save_type == SAVE_TYPE_PROFILE_DIRECT,
        len,
        "scene-save-gate: denied BeginSaveData (0x28d2630)"
    );
}

/// In place of the call at [`AUTOSAVE_QUEUED_RVA`]. An autosave that is begun and then refused at
/// `BeginSaveData` makes the title ask, over the whole picture, whether to try again. It stands behind
/// that question, so the scene could not even be cleared away, and a yes would write the scene's
/// world. So none is begun while the gate is shut. The scripts hear the title's own "no", and the
/// autosave is owed like a refused one.
unsafe extern "system" fn autosave_wanted_detour(job: usize) -> u32 {
    // Counted before the look at the gate, as a save is: a scene that begins right now waits for it.
    let _in_flight = InFlightGuard::enter();
    if guard() && GATE_CLOSED.load(Ordering::SeqCst) {
        GAME_REFUSED.store(true, Ordering::Release);
        // A script may ask again in every frame.
        if AUTOSAVES_PUT_OFF.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::info!("scene-save-gate: autosave put off: the title asked for it during a scene");
        }
        return 0;
    }
    // SAFETY: `install` leaves the place before the call comes here; it takes the job alone.
    unsafe {
        let put: unsafe extern "system" fn(usize) -> u32 =
            std::mem::transmute(PUT_IN_QUEUE.load(Ordering::Acquire));
        put(job)
    }
}

unsafe extern "system" fn begin_save_data_detour(
    user: usize,
    meta: *const u8,
    buf: *const u8,
    len: u32,
) -> u8 {
    if GATE_CLOSED.load(Ordering::SeqCst) {
        // SAFETY: `meta` is passed directly from the title's `BeginSaveData` call.
        unsafe { record_begin_save_denied(user, meta, len) };
        return 0;
    }
    let _in_flight = InFlightGuard::enter();
    if GATE_CLOSED.load(Ordering::SeqCst) {
        // SAFETY: as above.
        unsafe { record_begin_save_denied(user, meta, len) };
        return 0;
    }
    let orig: unsafe extern "system" fn(usize, *const u8, *const u8, u32) -> u8 =
        unsafe { std::mem::transmute(WRITE_ORIG.load(Ordering::Acquire)) };
    unsafe { orig(user, meta, buf, len) }
}

unsafe extern "system" fn begin_delete_save_data_detour(user: usize, container: *const u8) -> u8 {
    if GATE_CLOSED.load(Ordering::SeqCst) {
        DELETE_DENIED.fetch_add(1, Ordering::Relaxed);
        tracing::info!(
            user = format_args!("{user:#x}"),
            "scene-save-gate: denied BeginDeleteSaveData (0x28d3910)"
        );
        return 0;
    }
    let _in_flight = InFlightGuard::enter();
    if GATE_CLOSED.load(Ordering::SeqCst) {
        DELETE_DENIED.fetch_add(1, Ordering::Relaxed);
        return 0;
    }
    let orig: unsafe extern "system" fn(usize, *const u8) -> u8 =
        unsafe { std::mem::transmute(DELETE_ORIG.load(Ordering::Acquire)) };
    unsafe { orig(user, container) }
}

/// Installs the retail save-write (`0x28d2630`) and save-delete (`0x28d3910`)
/// detours and takes the autosave's call (`0x28bb527`) before title threads start. Returns true if
/// all of it succeeded.
///
/// # Safety
/// `base` is the mapped retail 1.0.2.1 title image and no title thread is running yet.
pub unsafe fn install(base: usize, size: usize) -> bool {
    if size <= SAVE_OPERATION_RVA + 4 {
        tracing::warn!("scene-save-gate: image too small for retail save funnels");
        return false;
    }
    let write_res = unsafe {
        xiaohu_loader::detour(
            base + WRITE_FUNNEL_RVA,
            &WRITE_FUNNEL_PROLOGUE,
            &[],
            begin_save_data_detour as *const () as usize,
            &WRITE_ORIG,
        )
    };
    if let Err(err) = write_res {
        tracing::warn!("scene-save-gate: BeginSaveData (0x28d2630) detour failed: {err}");
        return false;
    }
    let delete_res = unsafe {
        xiaohu_loader::detour(
            base + DELETE_FUNNEL_RVA,
            &DELETE_FUNNEL_PROLOGUE,
            &[],
            begin_delete_save_data_detour as *const () as usize,
            &DELETE_ORIG,
        )
    };
    if let Err(err) = delete_res {
        tracing::warn!("scene-save-gate: BeginDeleteSaveData (0x28d3910) detour failed: {err}");
        return false;
    }
    PUT_IN_QUEUE.store(base + PUT_IN_QUEUE_RVA, Ordering::Release);
    // SAFETY: a direct call of the verified image, compared before it is changed; the hook takes and
    // answers what the called function does.
    let autosave_res = unsafe {
        xiaohu_loader::call_site(
            base + AUTOSAVE_QUEUED_RVA,
            &AUTOSAVE_QUEUED,
            autosave_wanted_detour as *const () as usize,
        )
    };
    if let Err(err) = autosave_res {
        tracing::warn!("scene-save-gate: the autosave's call (0x28bb527) was not taken: {err}");
        return false;
    }
    IMAGE_BASE.store(base, Ordering::Release);
    HOOKS_INSTALLED.store(true, Ordering::Release);
    tracing::info!(
        write_rva = format_args!("{WRITE_FUNNEL_RVA:#x}"),
        delete_rva = format_args!("{DELETE_FUNNEL_RVA:#x}"),
        autosave_rva = format_args!("{AUTOSAVE_QUEUED_RVA:#x}"),
        "scene-save-gate: installed BeginSaveData + BeginDeleteSaveData detours"
    );
    true
}

pub fn hooks_installed() -> bool {
    HOOKS_INSTALLED.load(Ordering::Acquire)
}

pub fn is_closed() -> bool {
    GATE_CLOSED.load(Ordering::Acquire)
}

/// The gate was shut for a moment, and no scene came of it. An autosave that was put off just then is
/// asked for again, and nobody hears of a scene.
fn not_shut_after_all() {
    GATE_CLOSED.store(false, Ordering::SeqCst);
    if GAME_REFUSED.swap(false, Ordering::AcqRel) {
        let made_up = guard() && xiaohu_hle::fresh_autosave::make_up();
        tracing::info!(made_up, "scene-save-gate: an autosave was put off as a scene was about to begin; asked for again");
    }
}

pub fn try_close(lease_id: u64) -> Result<(), GateRefusal> {
    let mut machine = MACHINE.lock().unwrap_or_else(|e| e.into_inner());
    let base = IMAGE_BASE.load(Ordering::Acquire);
    let busy = title_user_saving(base);
    // Close title atomic first only after checking busy + HLE inside lock so a
    // concurrent title thread cannot race past us.
    machine.try_close(lease_id, busy, || {
        GATE_CLOSED.store(true, Ordering::SeqCst);
        // Looked at again behind the shut gate: a save may have been put into the queue since.
        if title_user_saving(base) {
            not_shut_after_all();
            return Err(1);
        }
        xiaohu_hle::modules::xgamesave::try_close_save_gate().inspect_err(|_| not_shut_after_all())
    })?;
    RELEASING.store(false, Ordering::Release);
    AUTOSAVES_PUT_OFF.store(0, Ordering::Relaxed);
    let t = TRANSITIONS.fetch_add(1, Ordering::Relaxed) + 1;
    tracing::info!(
        lease_id,
        transition = t,
        state = "closed",
        hle_closed = xiaohu_hle::modules::xgamesave::is_save_gate_closed(),
        hooks = hooks_installed(),
        "scene-save-gate: Open -> Closed"
    );
    Ok(())
}

/// The lease has ended. The gate opens from the script tick ([`release_tick`]).
pub fn begin_release(lease_id: u64) {
    let mut machine = MACHINE.lock().unwrap_or_else(|e| e.into_inner());
    if machine.begin_release(lease_id) {
        RELEASING.store(true, Ordering::Release);
        tracing::info!(lease_id, "scene-save-gate: scene over; closed until the world is put right");
    }
}

/// The title has read a game from its saves. The one it was refused belongs to the game before: it
/// is not told of any more, nor made up in this one.
pub fn game_read() {
    GAME_REFUSED.store(false, Ordering::Release);
}

/// Whether the gate waits for the script tick to open it. One load: asked in every tick.
pub fn releasing() -> bool {
    RELEASING.load(Ordering::Acquire)
}

/// A script tick in a world without anything of the scene left. `save_busy`: the title's own word
/// on whether a save is under way. It says nothing of one made by hand, whose data may have been
/// gathered while the scene still lived: that is asked here.
pub fn release_tick(save_busy: bool) {
    let save_busy = save_busy || title_user_saving(IMAGE_BASE.load(Ordering::Acquire));
    let ready = {
        let mut machine = MACHINE.lock().unwrap_or_else(|e| e.into_inner());
        machine.release_tick(save_busy)
    };
    if let Some(lease_id) = ready {
        if save_busy {
            tracing::warn!(lease_id, "scene-save-gate: the title still says that it saves; opened all the same");
        }
        open_for_lease(lease_id);
    }
}

pub fn open_for_lease(lease_id: u64) -> bool {
    let mut machine = MACHINE.lock().unwrap_or_else(|e| e.into_inner());
    let changed = machine.open_for_lease(lease_id, || {
        GATE_CLOSED.store(false, Ordering::SeqCst);
        xiaohu_hle::modules::xgamesave::open_save_gate();
    });
    if changed {
        RELEASING.store(false, Ordering::Release);
        let t = TRANSITIONS.fetch_add(1, Ordering::Relaxed) + 1;
        tracing::info!(
            lease_id,
            transition = t,
            state = "open",
            write_denied = WRITE_DENIED.load(Ordering::Relaxed),
            profile_write_denied = PROFILE_WRITE_DENIED.load(Ordering::Relaxed),
            delete_denied = DELETE_DENIED.load(Ordering::Relaxed),
            hle_denied = xiaohu_hle::modules::xgamesave::save_gate_denied_count(),
            autosaves_put_off = AUTOSAVES_PUT_OFF.load(Ordering::Relaxed),
            "scene-save-gate: Closed -> Open"
        );
        if GAME_REFUSED.swap(false, Ordering::AcqRel) {
            let made_up = guard() && xiaohu_hle::fresh_autosave::make_up();
            tracing::info!(
                made_up,
                "scene-save-gate: the title was refused a save during the scene; the player is told, its autosave asked for"
            );
            xiaohu_gpu::overlay::show_notice(
                xiaohu_core::i18n::text("autosave.no_scene"),
                std::time::Duration::from_secs(8),
            );
        }
    }
    changed
}

pub fn force_open(reason: &str) {
    let mut machine = MACHINE.lock().unwrap_or_else(|e| e.into_inner());
    let changed = machine.force_open(|| {
        GATE_CLOSED.store(false, Ordering::SeqCst);
        xiaohu_hle::modules::xgamesave::open_save_gate();
    });
    RELEASING.store(false, Ordering::Release);
    GAME_REFUSED.store(false, Ordering::Release);
    if changed {
        let t = TRANSITIONS.fetch_add(1, Ordering::Relaxed) + 1;
        tracing::info!(
            reason,
            transition = t,
            state = "open",
            "scene-save-gate: Closed -> Open (forced)"
        );
    }
}

pub fn stats() -> GateStats {
    let machine = MACHINE.lock().unwrap_or_else(|e| e.into_inner());
    let lease_id = match machine.state() {
        GateState::Open => 0,
        GateState::Closed { lease_id } => lease_id,
    };
    GateStats {
        closed: GATE_CLOSED.load(Ordering::Acquire),
        lease_id,
        transitions: TRANSITIONS.load(Ordering::Relaxed),
        title_write_denied: WRITE_DENIED.load(Ordering::Relaxed),
        title_profile_write_denied: PROFILE_WRITE_DENIED.load(Ordering::Relaxed),
        title_delete_denied: DELETE_DENIED.load(Ordering::Relaxed),
        hle_denied: xiaohu_hle::modules::xgamesave::save_gate_denied_count(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// For the tests that turn the gate's globals.
    static ALONE: Mutex<()> = Mutex::new(());

    #[test]
    fn an_autosave_is_not_even_begun_while_the_gate_is_shut() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        static QUEUED: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn put(job: usize) -> u32 {
            assert!(TITLE_IN_FLIGHT.load(Ordering::SeqCst) > 0, "no scene may begin meanwhile");
            QUEUED.fetch_add(job, Ordering::SeqCst);
            1
        }
        PUT_IN_QUEUE.store(put as *const () as usize, Ordering::Release);
        force_open("test");
        assert_eq!(unsafe { autosave_wanted_detour(7) }, 1);
        assert_eq!(QUEUED.load(Ordering::SeqCst), 7);
        assert!(!GAME_REFUSED.load(Ordering::Acquire));

        assert_eq!(try_close(71), Ok(()));
        // In the scene, and after it until the world is put right.
        for over in [false, true] {
            if over {
                begin_release(71);
            }
            assert_eq!(unsafe { autosave_wanted_detour(7) }, 0, "the title's own no");
        }
        assert_eq!(QUEUED.load(Ordering::SeqCst), 7, "nothing waits in the queue for the end of the scene");
        assert_eq!(AUTOSAVES_PUT_OFF.load(Ordering::Relaxed), 2);
        assert!(GAME_REFUSED.load(Ordering::Acquire), "it is owed");

        for _ in 0..RELEASE_QUIET_TICKS {
            assert!(is_closed());
            release_tick(false);
        }
        assert!(!is_closed() && !releasing());
        assert!(!GAME_REFUSED.load(Ordering::Acquire), "told, and asked for");
        assert_eq!(unsafe { autosave_wanted_detour(7) }, 1);
        assert_eq!(QUEUED.load(Ordering::SeqCst), 14);
        assert_eq!(TITLE_IN_FLIGHT.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn save_gate_machine_enforces_single_owner_in_flight_refusal_and_type5_denial() {
        let mut g = SaveGateMachine::new();
        assert!(!g.is_closed());
        assert_eq!(g.transitions(), 0);
        assert!(g.check_write_allowed(5));
        assert!(g.check_delete_allowed());

        // Invalid lease id refused.
        assert_eq!(g.try_close(0, false, || Ok(())), Err(GateRefusal::InvalidLease));
        assert!(!g.is_closed());

        // Title save in flight refused.
        assert_eq!(g.try_close(1, true, || Ok(())), Err(GateRefusal::TitleSaveInFlight));
        assert!(!g.is_closed());

        // HLE save in flight refused.
        assert_eq!(g.try_close(1, false, || Err(2)), Err(GateRefusal::HleSaveInFlight(2)));
        assert!(!g.is_closed());

        // Clean close succeeds.
        assert_eq!(g.try_close(42, false, || Ok(())), Ok(()));
        assert!(g.is_closed());
        assert_eq!(g.transitions(), 1);

        // Second lease cannot close while already held.
        assert_eq!(
            g.try_close(43, false, || Ok(())),
            Err(GateRefusal::AlreadyClosed { owner_lease: 42 })
        );

        // Normal save, type-5 direct profile write, and delete are all denied.
        assert!(!g.check_write_allowed(2));
        assert!(!g.check_write_allowed(5));
        assert!(!g.check_delete_allowed());
        assert_eq!(g.write_denied, 2);
        assert_eq!(g.profile_write_denied, 1);
        assert_eq!(g.delete_denied, 1);

        // Wrong lease id cannot reopen.
        let mut hle_opened = false;
        assert!(!g.open_for_lease(99, || hle_opened = true));
        assert!(!hle_opened);
        assert!(g.is_closed());

        // Owner lease reopens cleanly.
        assert!(g.open_for_lease(42, || hle_opened = true));
        assert!(hle_opened);
        assert!(!g.is_closed());
        assert_eq!(g.transitions(), 2);

        // Double open is idempotent no-op.
        assert!(!g.open_for_lease(42, || {}));
        assert_eq!(g.transitions(), 2);

        // Writes & deletes allowed again.
        assert!(g.check_write_allowed(5));
        assert!(g.check_delete_allowed());

        // Force open tears down regardless of lease id.
        assert_eq!(g.try_close(77, false, || Ok(())), Ok(()));
        assert!(g.force_open(|| {}));
        assert!(!g.is_closed());
        assert_eq!(g.transitions(), 4);
    }

    #[test]
    fn a_save_that_only_waits_for_its_turn_holds_a_scene_back() {
        assert!(!is_saving(0, 0, 0));
        assert!(!is_saving(1, 0xf, 0), "idle, or at something that is no save");
        assert!(is_saving(4, 0, 0));
        assert!(is_saving(0, 0, 1));
    }

    #[test]
    fn a_save_made_by_hand_counts_like_the_autosave() {
        for (what, operation) in [("by hand", SAVES_BY_HAND), ("autosave", SAVES_BY_ITSELF)] {
            assert!(is_saving(0, operation, 0), "{what}");
            assert!(is_saving(1, operation, 0), "{what}");
        }
    }

    #[test]
    fn a_scene_that_does_not_begin_after_all_leaves_no_word_of_a_refused_save() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        force_open("test");
        GATE_CLOSED.store(true, Ordering::SeqCst);
        assert_eq!(unsafe { autosave_wanted_detour(7) }, 0);
        assert!(GAME_REFUSED.load(Ordering::Acquire));
        not_shut_after_all();
        assert!(!is_closed() && !GAME_REFUSED.load(Ordering::Acquire));
    }

    #[test]
    fn a_question_whether_to_try_a_refused_save_again_keeps_the_gate_shut() {
        // A yes would write what was gathered in the scene. The title's scripts run on for the first
        // frames of the question, and those must not open the gate.
        let mut g = SaveGateMachine::new();
        assert_eq!(g.try_close(1, false, || Ok(())), Ok(()));
        assert!(g.begin_release(1));
        for (operation, queued) in [(SAVES_BY_ITSELF, 1), (SAVES_BY_HAND, 1), (SAVES_BY_HAND, 0), (0, 1)] {
            for _ in 0..2 * RELEASE_QUIET_TICKS {
                assert_eq!(g.release_tick(is_saving(0, operation, queued)), None);
            }
        }
        let after_a_no = (0..RELEASE_QUIET_TICKS).find_map(|_| g.release_tick(is_saving(0, 0, 0)));
        assert_eq!(after_a_no, Some(1));
    }

    #[test]
    fn the_gate_stays_shut_after_a_scene_until_no_save_is_under_way() {
        let mut g = SaveGateMachine::new();
        assert!(!g.begin_release(1), "nothing to release while open");
        assert_eq!(g.release_tick(false), None);
        assert_eq!(g.try_close(1, false, || Ok(())), Ok(()));
        assert_eq!(g.release_tick(false), None, "the lease lives");
        assert!(!g.begin_release(2), "another lease's");
        assert!(g.begin_release(1));
        assert!(!g.begin_release(1), "once");

        // A save the title began during the scene: refused until it is over, and then some.
        for _ in 0..50 {
            assert_eq!(g.release_tick(true), None);
            assert!(!g.check_write_allowed(2));
        }
        for _ in 1..RELEASE_QUIET_TICKS {
            assert_eq!(g.release_tick(false), None);
        }
        assert_eq!(g.release_tick(false), Some(1));
        assert!(g.is_closed(), "the caller opens it");
        assert!(g.open_for_lease(1, || {}));
        assert!(!g.releasing());
        assert!(g.check_write_allowed(2));
    }

    #[test]
    fn a_scene_right_after_another_takes_the_shut_gate_over() {
        let mut g = SaveGateMachine::new();
        assert_eq!(g.try_close(1, false, || Ok(())), Ok(()));
        assert!(g.begin_release(1));
        // The storage's own gate is shut already and is not asked again.
        assert_eq!(g.try_close(2, true, || Err(9)), Ok(()));
        assert!(g.is_closed() && !g.releasing());
        assert!(!g.open_for_lease(1, || {}), "the first scene has no say any more");
        assert_eq!(g.release_tick(false), None);
        assert!(g.begin_release(2));
    }

    #[test]
    fn a_save_module_that_never_rests_does_not_shut_the_saves_for_good() {
        let mut g = SaveGateMachine::new();
        assert_eq!(g.try_close(1, false, || Ok(())), Ok(()));
        assert!(g.begin_release(1));
        let opened: Vec<u64> = (0..RELEASE_MAX_TICKS).filter_map(|_| g.release_tick(true)).collect();
        assert_eq!(opened, [1]);
    }

    #[test]
    fn record_begin_save_denied_tracks_profile_and_game_and_force_open_clears_refused() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        GAME_REFUSED.store(false, Ordering::Release);
        let profile_before = PROFILE_WRITE_DENIED.load(Ordering::Relaxed);
        let write_before = WRITE_DENIED.load(Ordering::Relaxed);
        let profile_meta: [u32; 4] = [0, 0, SAVE_TYPE_PROFILE_DIRECT, 0];
        unsafe { record_begin_save_denied(0x10, profile_meta.as_ptr().cast::<u8>(), 64) };
        assert_eq!(WRITE_DENIED.load(Ordering::Relaxed), write_before + 1);
        assert_eq!(PROFILE_WRITE_DENIED.load(Ordering::Relaxed), profile_before + 1);
        assert!(!GAME_REFUSED.load(Ordering::Acquire));

        for no_game in [3, 9] {
            let meta: [u32; 4] = [0, 0, no_game, 0];
            unsafe { record_begin_save_denied(0x10, meta.as_ptr().cast::<u8>(), 2012) };
            assert!(!GAME_REFUSED.load(Ordering::Acquire), "{no_game}");
        }

        let game_meta: [u32; 4] = [0, 0, SAVE_TYPE_GAME, 0];
        unsafe { record_begin_save_denied(0x10, game_meta.as_ptr().cast::<u8>(), 128) };
        assert_eq!(WRITE_DENIED.load(Ordering::Relaxed), write_before + 4);
        assert_eq!(PROFILE_WRITE_DENIED.load(Ordering::Relaxed), profile_before + 1);
        assert!(GAME_REFUSED.load(Ordering::Acquire));

        force_open("test");
        assert!(!GAME_REFUSED.load(Ordering::Acquire));
    }
}
