//! The title's own script camera, stood where the editor's camera is.
//!
//! The editor's camera is put into every picture after the title has made up its mind about it
//! ([`super::super::title_camera`]). What the title chooses before that goes by its own camera:
//! which place it loads the world around, how much detail it takes, where hair and shadows are
//! wanted. So one of its script cameras follows the editor's, a script tick behind at most, and
//! the world is loaded around it. The picture's exact camera stays what it was.
//!
//! `XIAOHU_EDITOR_SCRIPT_CAM`: `0` = none of it, `focus` = only the loading.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use xiaohu_core::mod_api::ViewPose;

use super::{natives, save_gate};
use crate::test_drive::{HANDLER, Native, native};

/// `(name of a kind of camera, active at once) -> camera`, below 0 for none.
const CREATE: Native = native(0x3CC_FE80, 0x15B9_93B9_A832_0786);
/// `(camera, whether it may be another script's)`
const DESTROY: Native = native(0x3CD_00E0, 0x2802_AEBA_B198_1F49);
/// `(camera) -> bool`
const EXISTS: Native = native(0x3CD_0250, 0x89B0_28FB_EAC5_2BA8);
/// `(camera) -> bool`: the picture is taken from it.
const IS_DRAWN: Native = native(0x3CD_3BA0, 0x3AC9_2C60_BBEA_0759);
/// `(camera, bool)`
const SET_ACTIVE: Native = native(0x3CD_64A0, 0x9EC7_FF37_78D6_A435);
/// `(on, ease, ms to ease over, bool, bool, options)`: the picture from a script camera.
const DRAW_FROM_SCRIPTS: Native = native(0x3CD_5EE0, 0x1B6B_D1B0_CCD7_EE98);
/// `(camera, vector, whether that is a cut)`
const SET_PLACE: Native = native(0x3CD_6540, 0x611B_6219_0611_82BE);
/// `(camera, vector of radians, order, whether that is a cut)`
const SET_TURN: Native = native(0x3CD_67E0, 0xF528_78E6_9C20_597E);
/// `(camera, degrees)`
const SET_FOV: Native = native(0x3CD_6640, 0x7726_2BD6_D899_91A6);
/// `(vector, vector of its speed)`: the world is loaded around this place.
const SET_FOCUS: Native = native(0x446_A220, 0x99BA_BF1D_DA09_1077);
/// `()`: around the player again.
const CLEAR_FOCUS: Native = native(0x445_C750, 0x1B6C_1041_7933_5083);

/// `(vector, float *height, vector *normal) -> bool`: the ground below a place, where it is loaded.
const GROUND: Native = native(0x3E8_5910, 0x9CE6_1954_D5D6_3565);

const ALL: [Native; 11] = [
    CREATE,
    DESTROY,
    EXISTS,
    IS_DRAWN,
    SET_ACTIVE,
    DRAW_FROM_SCRIPTS,
    SET_PLACE,
    SET_TURN,
    SET_FOV,
    SET_FOCUS,
    CLEAR_FOCUS,
];

/// The title's name for an ordinary script camera, as its scripts hash it.
const KIND: u32 = name_hash(b"default_scripted_camera");
/// Turn about y, then x, then z: that of [`natives::euler_from_basis`].
const TURN_ORDER: u64 = 2;

/// What [`SET_FOCUS`] writes (`0x275ff60`): 0 = the player, 1 = an entity, 2 = a place; and the
/// place. [`CLEAR_FOCUS`] writes the 0 (`0x5885500`).
const FOCUS_KIND: usize = 0xAB5_6F20;
const FOCUS_PLACE: usize = 0xAB5_6F30;
const FOCUS_IS_A_PLACE: u32 = 2;

/// The object that holds the scripts' cameras (`0x4ee7630`). At [`DRAWS`]: 1 the picture is taken
/// from them, 0 and 2 it goes over to them or back, [`DRAWS_NOT`] it is not (made so at
/// `0x5b77ec5`, set at `0x5b7edc0` and `0x18edfa0`). And how many are active (`0x5a73468`).
const DIRECTOR: usize = 0x99F_ECF0;
const DRAWS: usize = 0x258;
const DRAWS_NOT: u32 = 3;
const ACTIVE: usize = 0x28C;

/// The title's black film bars: worked out here once a tick, and their size, two floats of 0 to 1.
/// What `XIAOHU_NO_LETTERBOX` stops for good.
const BARS_CALL: usize = 0x191_4664;
const BARS_CALL_CODE: [u8; 5] = [0xE8, 0x07, 0x00, 0x00, 0x00];
const BARS: usize = 0x191_4670;
const BARS_SIZE: usize = 0x98C_16D8;

/// The object that holds the title's film cameras (`0x4e761d0`; the older one beside it is not in
/// use, `0x5069700`): how many kinds of shots it has, and a pointer to pointers to them.
const FILM_CAMERAS: usize = 0x98C_1478;
const SHOTS: usize = 0x27C;
const SHOT_TABLE: usize = 0x280;
const MOST_SHOTS: usize = 64;
/// A shot: its settings, the title's time since when what it needs is so or not so any more, and
/// flags. One that starts by itself (settings, byte 0x10) gets [`SHOT_STARTS`] once what it needs
/// has been so for as many ms as the settings say at 0x14 (`0x5069b85`), the one for a player who
/// does nothing after about a minute. It is drawn from then on, whatever the title is asked for.
const SHOT_SINCE: usize = 0x30;
const SHOT_FLAGS: usize = 0x34;
const SHOT_STARTS: u8 = 1 << 3;
const SETTINGS_BY_ITSELF: usize = 0x10;
const SETTINGS_AFTER_MS: usize = 0x14;
/// The title's time in ms that they are measured in.
const SHOT_TIME: usize = 0xA95_8358;

/// A step further than this is a cut.
const CUT_M: f32 = 5.0;
/// Whether the picture is taken from it: asked this many ticks after it was made, then each
/// [`LOOK_EVERY`].
const FIRST_LOOK: u32 = 10;
const LOOK_EVERY: u32 = 30;
/// So often the title may lose it in one go of the editor's camera; then it is left alone.
const RENEWED_AT_MOST: u32 = 3;
/// Ticks without an editor's camera before the title's goes: one can miss it by a hair.
const GONE_AFTER: u32 = 2;

/// The world is loaded around a camera further from the player than this; the ground under them may
/// be gone by the end (as `theatre::FAR_FROM_PLAYER_M`).
const FAR_FROM_PLAYER_M: f32 = 120.0;
/// Somebody stands on ground that is no further below their middle than this.
const STANDS_ABOVE_M: f32 = 2.5;
/// The ground is back when it has its old height again, give or take, so many ticks in a row.
const GROUND_OFF_M: f32 = 0.5;
const GROUND_TICKS: u32 = 3;
/// Longer than this nobody is held.
const HELD_AT_MOST: Duration = Duration::from_secs(5);

const OFF: u8 = 0;
const FOCUS_ONLY: u8 = 1;
const WHOLE: u8 = 2;
static MODE: AtomicU8 = AtomicU8::new(OFF);
/// `XIAOHU_EDITOR_NO_IDLE_CAMERA`: the title's idle film camera and its bars stay away.
static NO_IDLE: AtomicBool = AtomicBool::new(false);
static BASE: AtomicUsize = AtomicUsize::new(0);
static SHOTS_SAID: AtomicBool = AtomicBool::new(false);
static FOLLOWING: AtomicBool = AtomicBool::new(false);
static CAMERA_ON: AtomicBool = AtomicBool::new(false);
static FOLLOWS: Mutex<Option<Follow>> = Mutex::new(None);
/// `XIAOHU_EDITOR_SHOT_GROUND`: the player is held after a far shot until there is ground again.
static HOLDS: AtomicBool = AtomicBool::new(false);
static HOLDING: AtomicBool = AtomicBool::new(false);
static HELD: Mutex<Option<Held>> = Mutex::new(None);

const fn name_hash(name: &[u8]) -> u32 {
    let mut hash = 0u32;
    let mut i = 0;
    while i < name.len() {
        hash = hash.wrapping_add(name[i] as u32);
        hash = hash.wrapping_add(hash << 10);
        hash ^= hash >> 6;
        i += 1;
    }
    hash = hash.wrapping_add(hash << 3);
    hash ^= hash >> 11;
    hash.wrapping_add(hash << 15)
}

fn mode_of(asked: Option<&str>) -> u8 {
    match asked.map(str::trim) {
        Some("0" | "off") => OFF,
        Some("focus") => FOCUS_ONLY,
        _ => WHOLE,
    }
}

/// At the start, on the image of the build whose addresses these are.
pub(super) fn install(base: usize) {
    let asked = std::env::var("XIAOHU_EDITOR_SCRIPT_CAM").ok();
    let mode = mode_of(asked.as_deref());
    let idle = std::env::var("XIAOHU_EDITOR_NO_IDLE_CAMERA").ok();
    let no_idle = mode_of(idle.as_deref()) != OFF;
    if mode == OFF {
        tracing::info!("editor camera: the title's own stays with the player (XIAOHU_EDITOR_SCRIPT_CAM=0)");
        if !no_idle {
            return;
        }
    }
    // SAFETY: code of the mapped, verified image.
    let code = |n: &Native| unsafe {
        std::slice::from_raw_parts((base + n.at) as *const u8, HANDLER)
    };
    if let Some(other) = ALL.iter().find(|n| !n.is_itself(code(n))) {
        tracing::warn!(
            "editor camera: the title's own stays with the player: title+{:#x} is not the native it should be",
            other.at
        );
        return;
    }
    MODE.store(mode, Ordering::Release);
    let ground = std::env::var("XIAOHU_EDITOR_SHOT_GROUND").ok();
    HOLDS.store(mode_of(ground.as_deref()) != OFF && GROUND.is_itself(code(&GROUND)), Ordering::Release);
    if mode != OFF {
        tracing::info!(
            only_the_loading = mode == FOCUS_ONLY,
            "editor camera: the title's own script camera follows it (XIAOHU_EDITOR_SCRIPT_CAM)"
        );
    }
    if no_idle {
        BASE.store(base, Ordering::Release);
        // SAFETY: the call as it was read in this image, before any thread of the title runs; the
        // function put there takes and gives what the one called does, nothing.
        let bars = unsafe {
            xiaohu_loader::call_site(
                base + BARS_CALL,
                &BARS_CALL_CODE,
                work_out_bars as *const () as usize,
            )
        };
        if let Err(err) = &bars {
            tracing::warn!("editor camera: the title's film bars stay: {err}");
        }
        NO_IDLE.store(true, Ordering::Release);
        tracing::info!(
            without_bars = bars.is_ok(),
            "editor camera: the title's idle film camera stays away under it (XIAOHU_EDITOR_NO_IDLE_CAMERA)"
        );
    }
}

/// In place of the title's own: under the editor's camera its film bars have no size.
unsafe extern "system" fn work_out_bars() {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: the function this call named, and the global it leaves the size in.
    unsafe {
        let bars: unsafe extern "system" fn() = std::mem::transmute(base + BARS);
        bars();
        if xiaohu_gpu::editor_camera_active() {
            ((base + BARS_SIZE) as *mut u64).write_volatile(0);
        }
    }
}

/// Whether [`step`] has anything to do. Two loads while no editor's camera is on.
pub(super) fn wanted() -> bool {
    (MODE.load(Ordering::Acquire) != OFF || NO_IDLE.load(Ordering::Acquire))
        && (FOLLOWING.load(Ordering::Acquire)
            || HOLDING.load(Ordering::Acquire)
            || xiaohu_gpu::editor_camera_active())
}

/// Whether the title draws from the camera made here.
pub(in crate::mod_api) fn is_on() -> bool {
    CAMERA_ON.load(Ordering::Acquire)
}

/// The title goes, and its cameras with it: no script thread runs any more to take ours out.
pub(super) fn on_detach() {
    MODE.store(OFF, Ordering::Release);
    NO_IDLE.store(false, Ordering::Release);
    FOLLOWING.store(false, Ordering::Release);
    CAMERA_ON.store(false, Ordering::Release);
    HOLDING.store(false, Ordering::Release);
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if let Some(follow) = FOLLOWS.lock().unwrap_or_else(|e| e.into_inner()).take() {
        follow.say_end("the title ended");
    }
}

/// Brings the title's camera to the editor's, makes it, or takes it out. `still`: the title's
/// clock stands, and this is one of the pictures of that time.
///
/// # Safety
/// On the title's script thread under the collector's lock, with `script` the handler of the
/// script that runs, and no lock of the scene's held.
pub(super) unsafe fn step(base: usize, script: usize, world_ready: bool, still: bool) {
    let pose = xiaohu_gpu::editor_camera_pose();
    if world_ready && pose.is_some() && NO_IDLE.load(Ordering::Acquire) {
        // SAFETY: the caller's promise.
        unsafe { hold_back_shots(base) };
    }
    let mode = MODE.load(Ordering::Acquire);
    if mode == OFF {
        return;
    }
    if HOLDING.load(Ordering::Acquire) {
        // SAFETY: the caller's promise.
        unsafe { hold_on(base, world_ready) };
    }
    let mut follows = FOLLOWS.lock().unwrap_or_else(|e| e.into_inner());
    let pose = match (pose, follows.as_mut()) {
        (Some(pose), _) if world_ready => pose,
        (_, None) => return,
        (_, Some(follow)) => {
            follow.missed += 1;
            if world_ready && follow.missed == 1 {
                // At once: the title's time may run already.
                // SAFETY: the caller's promise.
                unsafe { follow.hold_the_player(base) };
            }
            if world_ready && follow.missed < GONE_AFTER {
                return;
            }
            // SAFETY: the caller's promise.
            unsafe { follow.let_go(base, script) };
            follow.say_end(if world_ready {
                "the editor's camera is off"
            } else {
                "the world is not there"
            });
            *follows = None;
            FOLLOWING.store(false, Ordering::Release);
            return;
        }
    };
    let follow = follows.get_or_insert_with(|| {
        FOLLOWING.store(true, Ordering::Release);
        Follow::new()
    });
    follow.missed = 0;
    follow.count(still);
    if follow.ticks == 1 && HOLDS.load(Ordering::Acquire) && !save_gate::is_closed() {
        // Before anything is loaded elsewhere. (A scene holds the player itself.)
        // SAFETY: the caller's promise.
        follow.stands = unsafe { stands(base) };
    }
    follow.note_far([pose[9], pose[10], pose[11]]);
    // SAFETY: the caller's promise.
    unsafe {
        follow.focus(base, [pose[9], pose[10], pose[11]]);
        if mode == WHOLE {
            follow.camera(base, script, &pose);
        }
    }
}

/// Starts the wait of every shot that begins by itself anew, so that none begins, and ends the one
/// that has begun as the title does when somebody touches the pad.
unsafe fn hold_back_shots(base: usize) {
    // SAFETY: a global of the verified image, the objects it leads to, which live as long as the
    // title plays, and the thread that works on them: the one the scripts run on.
    unsafe {
        let film = natives::read_u64(base + FILM_CAMERAS) as usize;
        if !natives::plausible_ptr(film) {
            return;
        }
        let count = natives::read_u32(film + SHOTS) as usize;
        let table = natives::read_u64(film + SHOT_TABLE) as usize;
        if count == 0 || count > MOST_SHOTS || !natives::plausible_ptr(table) {
            return;
        }
        let now = natives::read_u32(base + SHOT_TIME);
        let say = !SHOTS_SAID.swap(true, Ordering::Relaxed);
        let mut waits = Vec::new();
        for i in 0..count {
            let shot = natives::read_u64(table + i * 8) as usize;
            if !natives::plausible_ptr(shot) {
                continue;
            }
            let settings = natives::read_u64(shot) as usize;
            if !natives::plausible_ptr(settings)
                || natives::read_u8(settings + SETTINGS_BY_ITSELF) != 1
            {
                continue;
            }
            if say {
                waits.push(natives::read_u32(settings + SETTINGS_AFTER_MS));
            }
            ((shot + SHOT_SINCE) as *mut u32).write_volatile(now);
            let flags = natives::read_u8(shot + SHOT_FLAGS);
            if flags & SHOT_STARTS != 0 {
                ((shot + SHOT_FLAGS) as *mut u8).write_volatile(flags & !SHOT_STARTS);
                tracing::info!(shot = i, "editor camera: a film camera of the title had begun by itself; ended");
            }
        }
        if say {
            tracing::info!(
                shots = count,
                by_themselves_after_ms = ?waits,
                "editor camera: the title's film cameras that begin by themselves are held back"
            );
        }
    }
}

/// What the title says of its scripts' cameras.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Scripts {
    /// The picture is asked from them.
    draw: bool,
    /// Cameras that are active.
    active: u32,
}

unsafe fn scripts(base: usize) -> Option<Scripts> {
    // SAFETY: a global of the verified image, and the object it points to for good.
    unsafe {
        let director = natives::read_u64(base + DIRECTOR) as usize;
        natives::plausible_ptr(director).then(|| Scripts {
            draw: natives::read_u32(director + DRAWS) != DRAWS_NOT,
            active: natives::read_u32(director + ACTIVE),
        })
    }
}

/// Whether the picture was asked from the scripts' cameras by us alone: `before` of them were
/// active when we asked, and there are no more now that ours is not counted.
fn asked_by_us_alone(now: Scripts, before: u32) -> bool {
    now.draw && now.active <= before
}

fn call(base: usize, native: Native, args: &[u64], answers: u32) -> u64 {
    // SAFETY: a native of this build, checked at the start, with the arguments it takes; `step`
    // promises the thread.
    unsafe { natives::call_native(base, native.at, args, answers)[0] }
}

fn float(v: f32) -> u64 {
    u64::from(v.to_bits())
}

/// The living player, or the vehicle they are in, on the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stands {
    who: natives::EntityHandle,
    at: [f32; 3],
    ground: f32,
}

/// Somebody held in the air until the ground is there again.
struct Held {
    on: Stands,
    since: Instant,
    found: u32,
}

fn is_back(ground: Option<f32>, was: f32) -> bool {
    ground.is_some_and(|now| (now - was).abs() <= GROUND_OFF_M)
}

/// The height of the ground below `at`.
unsafe fn ground_below(base: usize, at: [f32; 3]) -> Option<f32> {
    // (The title writes a vector as one piece.)
    #[repr(C, align(16))]
    struct Vector([u64; 4]);
    let (mut height, mut normal) = (0.0f32, Vector([0; 4]));
    let place = natives::pack_vec3(at);
    let args = [place[0], place[1], (&raw mut height) as u64, (&raw mut normal) as u64];
    (call(base, GROUND, &args, 1) as u8 != 0 && height.is_finite()).then_some(height)
}

/// Where the player stands, if there is ground below: nobody who flies, swims or is on a boat.
unsafe fn stands(base: usize) -> Option<Stands> {
    // SAFETY: the caller's promise.
    unsafe {
        let two = |r: [u64; 4]| [r[0], r[1]];
        let ped = two(natives::call_native(base, natives::NATIVE_PLAYER_PED_ID, &[], 2));
        if natives::is_null_handle(ped) {
            return None;
        }
        let of = natives::NATIVE_GET_VEHICLE_OF_PED;
        let vehicle = two(natives::call_native(base, of, &[ped[0], ped[1], 0], 2));
        let who = if natives::is_null_handle(vehicle) { ped } else { vehicle };
        let at = natives::NATIVE_GET_ENTITY_COORDS;
        let at = natives::unpack_vec3(natives::call_native(base, at, &[who[0], who[1], 1], 2));
        if !at.iter().all(|v| v.is_finite()) {
            return None;
        }
        let ground = ground_below(base, at)?;
        (0.0..=STANDS_ABOVE_M).contains(&(at[2] - ground)).then_some(Stands { who, at, ground })
    }
}

unsafe fn freeze(base: usize, who: natives::EntityHandle, held: bool) {
    // SAFETY: the caller's promise.
    unsafe {
        if natives::call_native(base, natives::NATIVE_DOES_ENTITY_EXIST, &who, 1)[0] as u8 != 0 {
            let args = [who[0], who[1], u64::from(held)];
            natives::call_native(base, natives::NATIVE_FREEZE_ENTITY_POSITION, &args, 0);
        }
    }
}

/// Lets go who is held, once the ground is there, the time is over, or somebody else sees to them.
unsafe fn hold_on(base: usize, world_ready: bool) {
    let mut slot = HELD.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(held) = slot.as_mut() {
        // SAFETY: the caller's promise.
        let there = is_back(unsafe { ground_below(base, held.on.at) }, held.on.ground);
        held.found = if there { held.found + 1 } else { 0 };
        // (A scene that has begun holds the player itself, later in this tick.)
        let others = !world_ready || save_gate::is_closed();
        if held.found < GROUND_TICKS && held.since.elapsed() < HELD_AT_MOST && !others {
            return;
        }
        // SAFETY: the caller's promise.
        unsafe { freeze(base, held.on.who, false) };
        tracing::info!(
            after_ms = held.since.elapsed().as_millis() as u64,
            ground_is_back = there,
            others,
            "editor camera: the player is let go"
        );
    }
    *slot = None;
    HOLDING.store(false, Ordering::Release);
}

struct Follow {
    /// Where the player stood as it began, and whether the camera has been far from there since.
    stands: Option<Stands>,
    far: bool,
    camera: Option<i32>,
    /// The handler of the script the camera belongs to.
    script: usize,
    /// Script cameras of the title's own that were active when ours was made.
    others: u32,
    /// Not again before the editor's camera has been off.
    left_alone: bool,
    /// The title draws from a script camera of its own: said once.
    waits: bool,
    renewed: u32,
    look_in: u32,
    at: [f32; 3],
    /// The place the world was last asked to load around.
    focus: Option<[u32; 3]>,
    ticks: u32,
    still: u32,
    missed: u32,
    last: Instant,
    longest: Duration,
}

impl Follow {
    fn new() -> Self {
        Self {
            stands: None,
            far: false,
            camera: None,
            script: 0,
            others: 0,
            left_alone: false,
            waits: false,
            renewed: 0,
            look_in: FIRST_LOOK,
            at: [0.0; 3],
            focus: None,
            ticks: 0,
            still: 0,
            missed: 0,
            last: Instant::now(),
            longest: Duration::ZERO,
        }
    }

    fn count(&mut self, still: bool) {
        let now = Instant::now();
        self.longest = self.longest.max(now.duration_since(self.last));
        self.last = now;
        self.ticks = self.ticks.saturating_add(1);
        self.still = self.still.saturating_add(u32::from(still));
    }

    fn note_far(&mut self, camera: [f32; 3]) {
        self.far |= self.stands.is_some_and(|s| natives::dist3(s.at, camera) > FAR_FROM_PLAYER_M);
    }

    /// The shot is over and the world was loaded far away: without ground below them the player is
    /// held until it is back.
    unsafe fn hold_the_player(&mut self, base: usize) {
        let free = !HOLDING.load(Ordering::Acquire) && !save_gate::is_closed();
        let Some(on) = self.stands.filter(|_| self.far && free) else {
            return;
        };
        // SAFETY: the caller's promise.
        let ground = unsafe { ground_below(base, on.at) };
        if is_back(ground, on.ground) {
            tracing::info!("editor camera: far from the player, and the ground below them is still there");
            return;
        }
        // SAFETY: as above.
        unsafe { freeze(base, on.who, true) };
        *HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(Held { on, since: Instant::now(), found: 0 });
        HOLDING.store(true, Ordering::Release);
        tracing::info!(
            ?ground,
            was = on.ground,
            "editor camera: the ground below the player is not there after a far shot; they are held until it is \
             (XIAOHU_EDITOR_SHOT_GROUND=0: not)"
        );
    }

    fn say_end(&self, why: &str) {
        tracing::info!(
            why,
            ticks = self.ticks,
            while_the_world_stood = self.still,
            longest_without_a_tick_ms = self.longest.as_millis() as u64,
            made_again = self.renewed,
            "editor camera: the title's own script camera and the loading around it are given back"
        );
    }

    /// The world is loaded around `at`, unless the title has asked for a place of its own.
    unsafe fn focus(&mut self, base: usize, at: [f32; 3]) {
        // SAFETY: globals of the verified image.
        let kind = unsafe { natives::read_u32(base + FOCUS_KIND) };
        if kind != 0 && !unsafe { self.focus_is_ours(base) } {
            self.focus = None;
            return;
        }
        let place = natives::pack_vec3(at);
        call(base, SET_FOCUS, &[place[0], place[1], 0, 0], 0);
        self.focus = Some(at.map(f32::to_bits));
    }

    unsafe fn focus_is_ours(&self, base: usize) -> bool {
        // SAFETY: as in `focus`.
        let (kind, place) = unsafe {
            (
                natives::read_u32(base + FOCUS_KIND),
                [0, 4, 8].map(|i| natives::read_u32(base + FOCUS_PLACE + i)),
            )
        };
        kind == FOCUS_IS_A_PLACE && self.focus == Some(place)
    }

    unsafe fn camera(&mut self, base: usize, script: usize, pose: &ViewPose) {
        if self.left_alone {
            return;
        }
        let Some(camera) = self.camera else {
            // SAFETY: the caller's promise.
            unsafe { self.make(base, script, pose) };
            return;
        };
        self.place(base, camera, pose);
        self.look_in = self.look_in.saturating_sub(1);
        if self.look_in > 0 {
            return;
        }
        self.look_in = LOOK_EVERY;
        let exists = call(base, EXISTS, &[handle(camera)], 1) as u8 != 0;
        if exists && call(base, IS_DRAWN, &[handle(camera)], 1) as u8 != 0 {
            return;
        }
        // SAFETY: the caller's promise.
        let now = unsafe { scripts(base) };
        // Gone, or the title went back to its own camera, as after a load. Drawn from the scripts'
        // but not from ours: the title shows a scene.
        let titles = exists && now.is_some_and(|now| now.draw);
        self.renewed += 1;
        // SAFETY: the caller's promise.
        unsafe { self.camera_off(base, script) };
        if titles || self.renewed > RENEWED_AT_MOST {
            self.left_alone = true;
            tracing::info!(camera, exists, ?now, "editor camera: the title draws from a camera of its own; ours is taken out");
        } else {
            tracing::info!(camera, exists, ?now, "editor camera: the title lost the script camera; made again");
        }
    }

    unsafe fn make(&mut self, base: usize, script: usize, pose: &ViewPose) {
        // SAFETY: the caller's promise.
        let Some(before) = (unsafe { scripts(base) }) else {
            return;
        };
        if before.draw {
            // A scene of the title's: its camera is not taken away. Asked again at the next tick.
            if !std::mem::replace(&mut self.waits, true) {
                tracing::info!(?before, "editor camera: the title draws from a script camera of its own; ours waits");
            }
            return;
        }
        let camera = call(base, CREATE, &[u64::from(KIND), 0], 1) as u32 as i32;
        if camera < 0 {
            self.left_alone = true;
            tracing::warn!("editor camera: the title made no script camera");
            return;
        }
        self.at = [pose[9], pose[10], pose[11]];
        call(base, SET_ACTIVE, &[handle(camera), 1], 0);
        self.place(base, camera, pose);
        call(base, DRAW_FROM_SCRIPTS, &[1, 0, 0, 1, 0, 0], 0);
        self.camera = Some(camera);
        self.script = script;
        self.others = before.active;
        self.look_in = FIRST_LOOK;
        CAMERA_ON.store(true, Ordering::Release);
        tracing::info!(
            camera,
            other_cameras = before.active,
            position = ?&pose[9..12],
            while_the_world_stood = self.still != 0,
            "editor camera: the title's own script camera stands there now"
        );
    }

    fn place(&mut self, base: usize, camera: i32, pose: &ViewPose) {
        let at = [pose[9], pose[10], pose[11]];
        let cut = u64::from(natives::dist3(self.at, at) > CUT_M);
        self.at = at;
        let place = natives::pack_vec3(at);
        let turn = natives::pack_vec3(turn_of(pose));
        let camera = handle(camera);
        call(base, SET_PLACE, &[camera, place[0], place[1], cut], 0);
        call(base, SET_TURN, &[camera, turn[0], turn[1], TURN_ORDER, cut], 0);
        call(base, SET_FOV, &[camera, float(pose[12])], 0);
    }

    /// Takes the camera out, and the picture back from the scripts' cameras if only we had asked.
    unsafe fn camera_off(&mut self, base: usize, script: usize) {
        let Some(camera) = self.camera.take() else {
            return;
        };
        if call(base, EXISTS, &[handle(camera)], 1) as u8 != 0 {
            let others_script = u64::from(script != self.script);
            call(base, SET_ACTIVE, &[handle(camera), 0], 0);
            call(base, DESTROY, &[handle(camera), others_script], 0);
        }
        // SAFETY: the caller's promise.
        if unsafe { scripts(base) }.is_some_and(|now| asked_by_us_alone(now, self.others)) {
            call(base, DRAW_FROM_SCRIPTS, &[0, 0, 0, 1, 0, 0], 0);
        }
        CAMERA_ON.store(false, Ordering::Release);
    }

    unsafe fn let_go(&mut self, base: usize, script: usize) {
        // SAFETY: the caller's promise.
        unsafe {
            self.camera_off(base, script);
            if self.focus_is_ours(base) {
                call(base, CLEAR_FOCUS, &[], 0);
            }
        }
        self.focus = None;
    }
}

fn handle(camera: i32) -> u64 {
    u64::from(camera as u32)
}

/// `[about x, about y, about z]` in radians of a view whose rows are right, up, back.
fn turn_of(pose: &ViewPose) -> [f32; 3] {
    natives::euler_from_basis(&[
        [pose[0], pose[1], pose[2]],
        [-pose[6], -pose[7], -pose[8]],
        [pose[3], pose[4], pose[5]],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kind_of_camera_is_hashed_as_the_scripts_do() {
        // A name whose hash is known.
        assert_eq!(name_hash(b"adder"), 0xB779_A091);
        assert_eq!(KIND, name_hash(b"default_scripted_camera"));
    }

    #[test]
    fn a_view_gives_the_turn_it_was_made_of() {
        for [x, y, z] in [[0.0f32, 0.0, 0.0], [0.3, 0.0, 1.2], [-0.4, 0.2, -2.6]] {
            let [right, forward, up] = natives::basis_from_euler(x, y, z);
            let back = forward.map(|v| -v);
            let mut pose = [0.0; 13];
            pose[..3].copy_from_slice(&right);
            pose[3..6].copy_from_slice(&up);
            pose[6..9].copy_from_slice(&back);
            let turn = turn_of(&pose);
            for (a, b) in turn.iter().zip([x, y, z]) {
                assert!((a - b).abs() < 1e-4, "{turn:?}");
            }
        }
    }

    #[test]
    fn the_titles_own_scene_keeps_its_camera() {
        let now = |draw, active| Scripts { draw, active };
        assert!(asked_by_us_alone(now(true, 0), 0));
        assert!(asked_by_us_alone(now(true, 2), 2));
        // The title made one of its own meanwhile, or drew from its own again already.
        assert!(!asked_by_us_alone(now(true, 1), 0));
        assert!(!asked_by_us_alone(now(false, 0), 0));
    }

    #[test]
    fn who_stood_on_the_ground_is_held_only_after_a_far_shot() {
        let mut follow = Follow::new();
        follow.note_far([9000.0, 0.0, 0.0]);
        assert!(!follow.far, "nobody stood anywhere");
        follow.stands = Some(Stands { who: [1, 2], at: [10.0, 20.0, 31.0], ground: 30.0 });
        follow.note_far([10.0, 130.0, 60.0]);
        assert!(!follow.far);
        follow.note_far([10.0, 160.0, 31.0]);
        follow.note_far([10.0, 20.0, 31.0]);
        assert!(follow.far, "also when the camera has come back");
        assert!(is_back(Some(30.2), 30.0) && !is_back(None, 30.0));
        assert!(!is_back(Some(4.0), 30.0), "a tunnel or the sea below what is not there yet");
    }

    #[test]
    fn the_switch() {
        assert_eq!(mode_of(None), WHOLE);
        assert_eq!(mode_of(Some("1")), WHOLE);
        assert_eq!(mode_of(Some(" focus ")), FOCUS_ONLY);
        assert_eq!(mode_of(Some("0")), OFF);
    }
}
