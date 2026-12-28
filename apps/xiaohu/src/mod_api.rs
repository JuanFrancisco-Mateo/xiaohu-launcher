//! Native process-lifetime mod API. The callbacks stay dormant until a mod registers.
pub mod creep;
mod freeze_physics;
mod freeze_trains;
mod scene;
mod scene_pace;
mod solver_guard;
mod still;
mod title_camera;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, RwLock};
use windows_sys::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, PAGE_WRITECOPY, VirtualQuery,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use xiaohu_core::mod_api::*;
use xiaohu_hle::modules::gameinput::held;

/// Whether a scene of the replay editor sets the hour and the weather now.
pub fn scene_holds_sky() -> bool {
    scene::holds_sky()
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Api {
    size: u32,
    version: u32,
    present: extern "C" fn(Option<PresentFn>) -> i32,
    input: extern "C" fn(Option<InputFn>) -> i32,
    audio: extern "C" fn(Option<AudioFn>) -> i32,
    address: extern "C" fn(u32, usize) -> usize,
    read: extern "C" fn(u32, *mut c_void, usize) -> i32,
    write: extern "C" fn(u32, *const c_void, usize) -> i32,
    clock: unsafe extern "C" fn(u32, f32) -> i32,
    log: extern "C" fn(*const u8, usize),
    submitted: extern "C" fn(Option<SubmittedFn>) -> i32,
}
static API: Api = Api {
    size: size_of::<Api>() as u32,
    version: 1,
    present,
    input,
    audio,
    address,
    read,
    write,
    clock: xiaohu_mod_clock,
    log,
    submitted,
};
#[derive(Clone, Copy)]
#[repr(C)]
struct ApiV2 {
    prefix: Api,
    local_epoch: extern "C" fn() -> u64,
    present_v2: extern "C" fn(Option<PresentV2Fn>) -> i32,
    retired: extern "C" fn(Option<RetiredFn>) -> i32,
    unregister: extern "C" fn(u32, usize) -> i32,
}

static API_V2: ApiV2 = ApiV2 {
    prefix: Api {
        size: size_of::<ApiV2>() as u32,
        version: 2,
        ..API
    },
    local_epoch: xiaohu_local_recording_epoch_v1,
    present_v2: xiaohu_on_present_v2,
    retired,
    unregister,
};

#[repr(C)]
struct ApiV3 {
    prefix: ApiV2,
    on_game_update: extern "C" fn(Option<UpdateFn>) -> i32,
    on_pre_view: Option<extern "C" fn(Option<PreViewFn>) -> i32>,
    view_capabilities: AtomicU32,
    present_without_title_ui: extern "C" fn(),
}

const VIEW_CAPS_BASE: u32 = 2 | 4;
const VIEW_CAPS_TITLE: u32 = 2 | 4 | 8;

const fn make_api_v3(size: u32, version: u32) -> ApiV3 {
    ApiV3 {
        prefix: ApiV2 {
            prefix: Api { size, version, ..API },
            ..API_V2
        },
        on_game_update: game_update,
        on_pre_view: Some(pre_view),
        view_capabilities: AtomicU32::new(VIEW_CAPS_BASE),
        present_without_title_ui,
    }
}

static API_V3: ApiV3 = make_api_v3(size_of::<ApiV3>() as u32, 3);

#[repr(C)]
struct ApiV4 {
    prefix: ApiV3,
    scene_capabilities: AtomicU32,
    reserved_v4: u32,
    on_scene_capture: extern "C" fn(Option<SceneCaptureFn>, u32, u32) -> i32,
    scene_enter: unsafe extern "C" fn(u64, u32, *mut u64) -> i32,
    scene_exit: extern "C" fn(u64) -> i32,
    puppet_create: extern "C" fn(u64, *const PuppetDesc, *mut u64) -> i32,
    puppet_status: extern "C" fn(u64, u64) -> i32,
    puppet_destroy: extern "C" fn(u64, u64) -> i32,
    scene_apply_frame:
        extern "C" fn(u64, u64, *const PuppetPose, u32, *const i32, u32, u32, f32) -> i32,
    puppet_set_appearance: extern "C" fn(u64, u64, *const EntityAppearance) -> i32,
    puppet_set_vehicle_paint: extern "C" fn(u64, u64, *const VehiclePaintExt) -> i32,
    query_model_valid: extern "C" fn(u64, u32) -> i32,
    list_weather_hashes: extern "C" fn(*mut u32, u32) -> u32,
    puppet_play_anim: extern "C" fn(u64, u64, u64, u64, u32, f32) -> i32,
    puppet_snap_to_ground: extern "C" fn(u64, u64) -> i32,
    puppet_snap_result: extern "C" fn(u64, u64, *mut SceneTransform) -> i32,
    puppet_play_clip: extern "C" fn(u64, u64, *const AnimRequest) -> i32,
    puppet_stop_clip: extern "C" fn(u64, u64, f32) -> i32,
    puppet_clip_status: extern "C" fn(u64, u64, *mut AnimStatus) -> i32,
    anim_dict_exists: extern "C" fn(u32) -> i32,
    anim_list_dicts: extern "C" fn(*mut u32, u32) -> u32,
    anim_list_clips: extern "C" fn(u32, *mut AnimClipInfo, u32, *mut u32) -> i32,
}

const SCENE_CAPS_FULL: u32 = SCENE_CAP_ENTITY_CAPTURE
    | SCENE_CAP_PUPPET_PLAYBACK
    | SCENE_CAP_WORLD_THEATRE
    | SCENE_CAP_APPEARANCE
    | SCENE_CAP_VEHICLE_PAINT_EXT
    | SCENE_CAP_CROWDS_AND_PROPS
    | SCENE_CAP_DIRECTOR_QUERIES
    | SCENE_CAP_CALENDAR_RESTORE
    | SCENE_CAP_PROP_PUPPETS
    | SCENE_CAP_PUPPET_ANIM
    | SCENE_CAP_ANIM_CATALOGUE;
#[cfg(test)]
const SCENE_CAPS_FULL_POSE: u32 =
    SCENE_CAPS_FULL | SCENE_CAP_POSE_CAPTURE | SCENE_CAP_POSE_OVERRIDE;
#[cfg(test)]
const SCENE_CAPS_THEATRE: u32 = SCENE_CAPS_FULL | SCENE_CAP_THEATRE_ISOLATION;

static SCENE_CAPS_PUBLISHED: AtomicBool = AtomicBool::new(false);

fn preadvertised_scene_caps() -> u32 {
    let mut caps = SCENE_CAPS_FULL;
    if *SCENE_POSE_ENABLED {
        caps |= SCENE_CAP_POSE_CAPTURE | SCENE_CAP_POSE_OVERRIDE;
    }
    if *SCENE_THEATRE_ENABLED {
        caps |= SCENE_CAP_THEATRE_ISOLATION;
    }
    caps
}

/// Stable v4 table whose `view_capabilities` and `scene_capabilities` update in place
/// via `AtomicU32` (identical 4-byte Win64 ABI layout to `u32`). Pre-advertises
/// enabled scene caps when `XIAOHU_EDITOR_SCENE=1` so mods querying v4 at DLL load
/// (before `attach()`) can subscribe immediately; `attach()` updates it to the
/// actually installed bitmask (or `0` on non-retail images) and `Attached::drop` clears it.
static API_V4: ApiV4 = ApiV4 {
    prefix: make_api_v3(size_of::<ApiV4>() as u32, 4),
    scene_capabilities: AtomicU32::new(SCENE_CAPS_FULL),
    reserved_v4: 0,
    on_scene_capture: scene::abi_on_scene_capture,
    scene_enter: xiaohu_mod_scene_enter,
    scene_exit: scene::abi_scene_exit,
    puppet_create: scene::abi_puppet_create,
    puppet_status: scene::abi_puppet_status,
    puppet_destroy: scene::abi_puppet_destroy,
    scene_apply_frame: scene::abi_scene_apply_frame,
    puppet_set_appearance: scene::abi_puppet_set_appearance,
    puppet_set_vehicle_paint: scene::abi_puppet_set_vehicle_paint,
    query_model_valid: scene::abi_query_model_valid,
    list_weather_hashes: scene::abi_list_weather_hashes,
    puppet_play_anim: scene::abi_puppet_play_anim,
    puppet_snap_to_ground: scene::abi_puppet_snap_to_ground,
    puppet_snap_result: scene::abi_puppet_snap_result,
    puppet_play_clip: scene::abi_puppet_play_clip,
    puppet_stop_clip: scene::abi_puppet_stop_clip,
    puppet_clip_status: scene::abi_puppet_clip_status,
    anim_dict_exists: scene::abi_anim_dict_exists,
    anim_list_dicts: scene::abi_anim_list_dicts,
    anim_list_clips: scene::abi_anim_list_clips,
};

pub(crate) fn set_title_camera_capability(active: bool) {
    TITLE_CAMERA.store(active, Ordering::Release);
    let caps = if active { VIEW_CAPS_TITLE } else { VIEW_CAPS_BASE };
    API_V3.view_capabilities.store(caps, Ordering::Release);
    API_V4.prefix.view_capabilities.store(caps, Ordering::Release);
}

pub(crate) fn set_scene_capabilities(caps: u32) {
    SCENE_CAPS_PUBLISHED.store(true, Ordering::Release);
    SCENE_CAPABILITIES.store(caps, Ordering::Release);
    API_V4.scene_capabilities.store(caps, Ordering::Release);
}
extern "C" fn pre_view(f: Option<PreViewFn>) -> i32 {
    let _ = VIEW_EPOCH.set(view_epoch);
    PRE_VIEW.register(f)
}

extern "C" fn view_epoch() -> u64 {
    let Ok(mut image) = IMAGE.write() else { return 0 };
    image.as_mut().filter(|i| i.clock_ready).map_or(0, |i| i.recording.query())
}

extern "C" fn game_update(f: Option<UpdateFn>) -> i32 {
    if IMAGE.read().is_ok_and(|image| image.as_ref().is_some_and(|i| i.tick_ready)) {
        GAME_UPDATE.register(f)
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn xiaohu_get_mod_api(version: u32) -> *const Api {
    match (*ENABLED, version) {
        (true, 1) => &API,
        (true, 4) if *SCENE_ENABLED => {
            if !SCENE_CAPS_PUBLISHED.load(Ordering::Acquire) {
                API_V4
                    .scene_capabilities
                    .store(preadvertised_scene_caps(), Ordering::Release);
            }
            &API_V4.prefix.prefix.prefix
        }
        (true, 3) => &API_V3.prefix.prefix,
        (true, 2) => &API_V2.prefix,
        _ => std::ptr::null(),
    }
}

extern "C" fn retired(f: Option<RetiredFn>) -> i32 {
    RETIRED.register_between_frames(f)
}

#[unsafe(no_mangle)]
pub extern "C" fn xiaohu_on_present_v2(f: Option<PresentV2Fn>) -> i32 {
    if *ENABLED { PRESENT_V2.upgrade(f) } else { 0 }
}

/// Tells the host what a mod's own pass over the picture needs, for the next
/// few presents (`xiaohu_core::mod_api::picture_pass`).
#[unsafe(no_mangle)]
pub extern "C" fn xiaohu_picture_pass_v1(flags: u32) -> u32 {
    if *ENABLED { picture_pass(flags) } else { 0 }
}

extern "C" fn unregister(kind: u32, address: usize) -> i32 {
    if in_mod_callback() { return 0; }
    let _present = matches!(kind, 1 | 5).then(|| PRESENT_REGISTRATION.write().unwrap());
    match kind {
        1 => PRESENT.unregister(address),
        2 => INPUT.unregister(address),
        3 => {
            let _lifecycle = LIFECYCLE.lock().unwrap();
            let removed = AUDIO.unregister(address);
            if removed != 0 && !AUDIO.active() { xiaohu_hle::mod_audio::stop(); }
            removed
        }
        4 => SUBMITTED.unregister(address),
        5 => PRESENT_V2.unregister(address),
        6 => RETIRED.unregister(address),
        7 => GAME_UPDATE.unregister(address),
        8 => PRE_VIEW.unregister(address),
        9 => {
            let removed = SCENE_CAPTURE.unregister(address);
            if removed != 0 {
                scene::on_capture_unregistered();
            }
            removed
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn xiaohu_report_mod_callback_panic() {
    report_mod_callback_panic();
}

extern "C" fn submitted(f: Option<SubmittedFn>) -> i32 {
    SUBMITTED.register_between_frames(f)
}
extern "C" fn present(f: Option<PresentFn>) -> i32 {
    PRESENT.register_between_frames(f)
}
extern "C" fn input(f: Option<InputFn>) -> i32 {
    INPUT.register(f)
}
extern "C" fn audio(f: Option<AudioFn>) -> i32 {
    if in_mod_callback() { return 0; }
    let _lifecycle = LIFECYCLE.lock().unwrap();
    let registered = AUDIO.register(f);
    if registered != 0
        && let Ok(image) = IMAGE.read()
        && image.is_some()
    {
        xiaohu_hle::mod_audio::start();
    }
    registered
}
extern "C" fn log(p: *const u8, n: usize) {
    if !p.is_null() && n <= 65536 {
        let bytes = unsafe { std::slice::from_raw_parts(p, n) };
        tracing::info!(target: "mod", "{}", String::from_utf8_lossy(bytes));
    }
}

struct Image {
    recording: xiaohu_hle::modules::xnetworking::RecordingEpoch,
    base: usize,
    size: usize,
    clock_ready: bool,
    tick_ready: bool,
}
static LIFECYCLE: Mutex<()> = Mutex::new(());
#[unsafe(no_mangle)]
pub extern "C" fn xiaohu_local_recording_epoch_v1() -> u64 {
    if !*ENABLED {
        return 0;
    }
    let Ok(mut image) = IMAGE.write() else { return 0 };
    image.as_mut().map_or(0, |image| image.recording.query())
}
/// Which `sample_serial` of `scene_apply_frame` the people and cars of the picture being made
/// come from; 0 = no scene. Asked from the pre-view callback, which runs in the same title tick
/// after they were placed, it tells which moment the camera has to show. Later frames may have
/// come in since: they belong to the next picture.
#[unsafe(no_mangle)]
pub extern "C" fn xiaohu_scene_shown_serial_v1() -> u64 {
    scene::puppets::SHOWN_SERIAL.load(Ordering::Acquire)
}
/// One step of the title's clock in a world the calling mod holds still (`set_clock(1, ..)`): the
/// next tick takes it, then the world stands again. `seconds`: 1/3000 to 1/30; 0 asks whether the
/// last one is through. From a callback of the mod that holds the clock. Returns 1: noted, or
/// none waits; 0: one still waits; -1: refused.
#[unsafe(no_mangle)]
pub extern "C" fn xiaohu_frozen_step_v1(seconds: f32) -> i32 {
    if !*ENABLED || mod_clock_command() >> 32 != 1 || !holds_mod_clock() {
        return -1;
    }
    creep::ask(seconds)
}
/// While the calling mod makes a film of a world it holds still, step by step: `hold` = 1, said
/// anew for each view, gives the title what the player held when the world was stopped (aim, fire,
/// walking, throttle, steering) in place of a pad at rest; 0, or half a second without a word, lets
/// it go. From a callback of the mod that holds the clock. Returns 1: handed out; 0: nothing is, or
/// nothing was held; -1: refused.
#[unsafe(no_mangle)]
pub extern "C" fn xiaohu_frozen_hold_v1(hold: u32) -> i32 {
    if !*ENABLED || mod_clock_command() >> 32 != 1 || !holds_mod_clock() {
        return -1;
    }
    held::ask(hold != 0)
}
/// The player, for [`held`].
fn player_seen() -> held::Seen {
    let step = ORIGINAL.load(Ordering::Acquire);
    let (in_play, seat) = if step == 0 {
        Default::default()
    } else {
        // SAFETY: `ORIGINAL` is set for the verified, mapped 1.0.2.1 image only.
        unsafe { xiaohu_hle::vehicle::play_and_seat(step - TIMER_STEP) }
    };
    held::Seen { in_play, dead: scene::player_is_dead(), seat }
}
/// The title's step of its game timer.
const TIMER_STEP: usize = 0x222_6040;
static IMAGE: RwLock<Option<Image>> = RwLock::new(None);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
pub struct Attached;
impl Drop for Attached {
    fn drop(&mut self) {
        let _lifecycle = LIFECYCLE.lock().unwrap();
        still::on_detach();
        scene::on_detach();
        held::freeze_ends();
        set_title_camera_capability(false);
        *IMAGE.write().unwrap() = None;
        // A title thread winding down can still pass through the installed timer call.
        reset_mod_clock();
        xiaohu_hle::mod_audio::stop();
    }
}
pub fn attach(hash: &str, base: usize, size: usize, tick_ready: bool) -> Option<Attached> {
    if !*ENABLED {
        return None;
    }
    let _lifecycle = LIFECYCLE.lock().unwrap();
    still::on_attach();
    let mut clock_ready = false;
    let mut scene_installed = false;
    // The retail 1.0.2.1 game timer call, distinct from its wall/UI clocks.
    if hash == "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93"
        && size >= 0x222675e
    {
        let result = unsafe {
            xiaohu_loader::call_site(
                base + 0x2226759,
                &[0xe8, 0xe2, 0xf8, 0xff, 0xff],
                game_step as *const () as usize,
            )
        };
        match result {
            Ok(()) => {
                ORIGINAL.store(base + TIMER_STEP, Ordering::Release);
                clock_ready = true;
                solver_guard::install(base, size);
                freeze_physics::install(base, size);
                freeze_trains::install(base, size);
                title_camera::install(base, size);
                if *SCENE_ENABLED {
                    // SAFETY: verified retail 1.0.2.1 image mapped at `base`, no title threads running yet.
                    unsafe { scene::install(base, size) };
                    scene_installed = true;
                }
            }
            Err(err) => tracing::warn!("mod clock unavailable: {err}"),
        }
    }
    if *SCENE_ENABLED && !scene_installed {
        // Non-retail image or clock hook failure: clear pre-advertised v4 caps.
        set_scene_capabilities(0);
    }
    *IMAGE.write().unwrap() = Some(Image {
        recording: Default::default(),
        base,
        size,
        clock_ready,
        tick_ready,
    });
    if AUDIO.active() {
        xiaohu_hle::mod_audio::start();
    }
    Some(Attached)
}

#[cfg(target_env = "msvc")]
unsafe extern "C" {
    fn xiaohu_mod_clock(mode: u32, value: f32) -> i32;
    fn xiaohu_mod_scene_enter(
        expected_epoch: u64,
        theatre_flags: u32,
        out_lease_id: *mut u64,
    ) -> i32;
}
#[cfg(not(target_env = "msvc"))]
unsafe extern "C" fn xiaohu_mod_clock(mode: u32, value: f32) -> i32 {
    xiaohu_mod_clock_from(mode, value, 0)
}
#[cfg(not(target_env = "msvc"))]
unsafe extern "C" fn xiaohu_mod_scene_enter(
    expected_epoch: u64,
    theatre_flags: u32,
    out_lease_id: *mut u64,
) -> i32 {
    xiaohu_mod_scene_enter_from(expected_epoch, theatre_flags, out_lease_id, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn xiaohu_mod_scene_enter_from(
    expected_epoch: u64,
    theatre_flags: u32,
    out_lease_id: *mut u64,
    caller: usize,
) -> i32 {
    scene::abi_scene_enter_from(expected_epoch, theatre_flags, out_lease_id, caller)
}

#[unsafe(no_mangle)]
pub extern "C" fn xiaohu_set_worker_clock(mode: u32, value: f32, callback_address: usize) -> i32 {
    if !*ENABLED || callback_address == 0 {
        return 0;
    }
    xiaohu_mod_clock_from(mode, value, callback_address)
}

#[unsafe(no_mangle)]
pub extern "C" fn xiaohu_mod_clock_from(mode: u32, value: f32, caller: usize) -> i32 {
    let Ok(image) = IMAGE.read() else { return 0 };
    if !image.as_ref().is_some_and(|s| s.clock_ready)
        || !match mode {
            0 | 1 => true,
            2 => value.is_finite() && (0.05..=2.).contains(&value),
            3 => value.is_finite() && (0.0001..=1.).contains(&value),
            _ => false,
        }
    {
        return 0;
    }
    if mode == 1 && mod_clock_command() >> 32 != 1 && scene::save_gate::save_under_way() {
        // What a save waits for is counted in the frames that would stand: it would be through only
        // after the freeze, and a game closed meanwhile would be without it.
        tracing::info!("mod clock: the world is not frozen while the title saves; ask again in a moment");
        return 0;
    }
    let stood = mod_clock_command() >> 32 == 1;
    let taken = set_mod_clock_from(mode as u8, value, caller);
    if taken && mode == 1 {
        creep::freeze_begins();
        still::freeze_begins();
        if !stood {
            held::freeze_begins(player_seen());
        }
    } else if taken {
        creep::freeze_ends();
        held::freeze_ends();
    }
    i32::from(taken)
}
unsafe extern "system" fn game_step(timer: *mut u8, dt: f32, scale: f32, clamp: u8) {
    let original: unsafe extern "system" fn(*mut u8, f32, f32, u8) =
        unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    scene::frame_begins();
    let command = mod_clock_command();
    let value = f32::from_bits(command as u32);
    if command >> 32 == 1 {
        still::frozen_tick();
        held::frozen_tick(player_seen);
    } else {
        still::tick();
        held::running_tick();
    }
    match command >> 32 {
        1 => match creep::step() {
            Some(step) => unsafe { original(timer, step, 1., 0) },
            // Keep counters and fractional carry. Clear step, integral step and reciprocal.
            None => unsafe { std::ptr::write_bytes(timer.add(12), 0, 12) },
        },
        2 => unsafe { original(timer, dt, scale * value, clamp) },
        3 => unsafe { original(timer, value, 1., 0) },
        _ => match scene_pace::step() {
            Some(step) => unsafe { original(timer, step, 1., 0) },
            None => unsafe { original(timer, dt, scale, clamp) },
        },
    }
}

fn with_address<T>(rva: u32, n: usize, f: impl FnOnce(usize) -> T) -> Option<T> {
    let image = IMAGE.read().ok()?;
    let Image { base, size, .. } = image.as_ref()?;
    let start = rva as usize;
    if n == 0 || start.checked_add(n)? > *size {
        return None;
    }
    Some(f(base.checked_add(start)?))
}
extern "C" fn address(_rva: u32, _n: usize) -> usize {
    // An unleased address cannot survive concurrent title detach.
    0
}
extern "C" fn read(rva: u32, dst: *mut c_void, n: usize) -> i32 {
    with_address(rva, n, |p| unsafe {
        let mut done = 0;
        i32::from(
            ReadProcessMemory(GetCurrentProcess(), p as _, dst, n, &mut done) != 0 && done == n,
        )
    })
    .unwrap_or(0)
}
extern "C" fn write(rva: u32, src: *const c_void, n: usize) -> i32 {
    with_address(rva, n, |p| unsafe {
        let mut region: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
        if VirtualQuery(p as _, &mut region, size_of::<MEMORY_BASIC_INFORMATION>()) == 0
            || region.State != MEM_COMMIT
            || !matches!(region.Protect, PAGE_READWRITE | PAGE_WRITECOPY)
            || (region.BaseAddress as usize)
                .saturating_add(region.RegionSize)
                .saturating_sub(p)
                < n
        {
            return 0;
        }
        let mut done = 0;
        i32::from(
            WriteProcessMemory(GetCurrentProcess(), p as _, src, n, &mut done) != 0 && done == n,
        )
    })
    .unwrap_or(0)
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<ApiV4>() == 312);
    assert!(std::mem::offset_of!(ApiV4, scene_capabilities) == 144);
    assert!(std::mem::offset_of!(ApiV4, reserved_v4) == 148);
    assert!(std::mem::offset_of!(ApiV4, on_scene_capture) == 152);
    assert!(std::mem::offset_of!(ApiV4, scene_enter) == 160);
    assert!(std::mem::offset_of!(ApiV4, scene_exit) == 168);
    assert!(std::mem::offset_of!(ApiV4, puppet_create) == 176);
    assert!(std::mem::offset_of!(ApiV4, puppet_status) == 184);
    assert!(std::mem::offset_of!(ApiV4, puppet_destroy) == 192);
    assert!(std::mem::offset_of!(ApiV4, scene_apply_frame) == 200);
    assert!(std::mem::offset_of!(ApiV4, puppet_set_appearance) == 208);
    assert!(std::mem::offset_of!(ApiV4, puppet_set_vehicle_paint) == 216);
    assert!(std::mem::offset_of!(ApiV4, query_model_valid) == 224);
    assert!(std::mem::offset_of!(ApiV4, list_weather_hashes) == 232);
    assert!(std::mem::offset_of!(ApiV4, puppet_play_anim) == 240);
    assert!(std::mem::offset_of!(ApiV4, puppet_snap_to_ground) == 248);
    assert!(std::mem::offset_of!(ApiV4, puppet_snap_result) == 256);
    assert!(std::mem::offset_of!(ApiV4, puppet_play_clip) == 264);
    assert!(std::mem::offset_of!(ApiV4, puppet_stop_clip) == 272);
    assert!(std::mem::offset_of!(ApiV4, puppet_clip_status) == 280);
    assert!(std::mem::offset_of!(ApiV4, anim_dict_exists) == 288);
    assert!(std::mem::offset_of!(ApiV4, anim_list_dicts) == 296);
    assert!(std::mem::offset_of!(ApiV4, anim_list_clips) == 304);
    assert!(size_of::<ApiV3>() == 144 && std::mem::offset_of!(ApiV3, present_without_title_ui) == 136 && std::mem::offset_of!(ApiV3, view_capabilities) == 128 && std::mem::offset_of!(ApiV3, on_game_update) == 112);
    assert!(size_of::<ApiV2>() == 112);
    assert!(std::mem::offset_of!(ApiV2, local_epoch) == 80);
    assert!(size_of::<PresentV2>() == 120);
    assert!(std::mem::offset_of!(PresentV2, color_space) == 72);
    assert!(std::mem::offset_of!(PresentV2, depth) == 80);
    assert!(std::mem::offset_of!(PresentV2, depth_near) == 96);
    assert!(std::mem::offset_of!(PresentV2, picture_width) == 112);
    assert!(size_of::<Api>() == 80);
    assert!(std::mem::offset_of!(Api, present) == 8);
    assert!(std::mem::offset_of!(Api, submitted) == 72);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mod_unregister_drains_dispatch_and_reuses_capacity() {
        use std::sync::{Barrier, OnceLock};
        static START: OnceLock<Barrier> = OnceLock::new();
        static FINISH: OnceLock<Barrier> = OnceLock::new();
        extern "C" fn capture(_: u64, _: i32) {
            START.get().unwrap().wait();
            FINISH.get().unwrap().wait();
        }
        START.set(Barrier::new(2)).unwrap();
        FINISH.set(Barrier::new(2)).unwrap();
        let registry = Subscribers::<RetiredFn>::new();
        assert_eq!(registry.register(Some(capture)), 1);
        std::thread::scope(|scope| {
            scope.spawn(|| registry.dispatch(1, 1));
            START.get().unwrap().wait();
            let removal = scope.spawn(|| registry.unregister(capture as RetiredFn as usize));
            FINISH.get().unwrap().wait();
            assert_eq!(removal.join().unwrap(), 1);
        });
        assert!(!registry.active());
        for _ in 0..20 {
            assert_eq!(registry.register(Some(capture)), 1);
            assert_eq!(registry.unregister(capture as RetiredFn as usize), 1);
        }
    }

    #[cfg(target_env = "msvc")]
    #[test]
    fn mod_v2_session_and_worker_quarantine() {
        // The flags and module quarantine are process lifetime. Isolate the
        // fixture from parallel tests and keep the parent's environment intact.
        if std::env::var_os("XIAOHU_MOD_V2_TEST_CHILD").is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "mod_api::tests::mod_v2_session_and_worker_quarantine",
                ])
                .env("XIAOHU_MOD_V2_TEST_CHILD", "1")
                .env("XIAOHU_MOD_HOST_API", "1")
                .env_remove("XIAOHU_COOP")
                .env_remove("XIAOHU_MOD_HOST_SAFETY")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        assert_eq!(xiaohu_get_mod_api(1), std::ptr::addr_of!(API));
        assert_eq!(xiaohu_get_mod_api(2), std::ptr::addr_of!(API_V2.prefix));
        assert_eq!(xiaohu_get_mod_api(3), std::ptr::addr_of!(API_V3.prefix.prefix));
        assert!(API_V3.on_pre_view.is_some());
        assert_eq!(API_V3.view_capabilities.load(Ordering::Acquire), 2 | 4);
        assert!(xiaohu_get_mod_api(4).is_null());
        assert_eq!(SCENE_CAPABILITIES.load(Ordering::Acquire), 0);
        assert!(!scene::save_gate::hooks_installed());
        assert!(!scene::promise_hook::is_installed());
        assert!(!scene::pose::is_installed());
        assert!(scene::pose::rcu().is_none());
        assert_eq!(xiaohu_local_recording_epoch_v1(), 0);
        let first = attach("fixture", 0, 0, false).unwrap();
        let epoch = xiaohu_local_recording_epoch_v1();
        assert_ne!(epoch, 0);
        assert_eq!(unsafe { (API.clock)(1, 0.0) }, 0);
        drop(first);
        assert_eq!(xiaohu_local_recording_epoch_v1(), 0);
        let _second = attach("fixture", 0, 0, false).unwrap();
        assert!(xiaohu_local_recording_epoch_v1() > epoch);
        IMAGE.write().unwrap().as_mut().unwrap().clock_ready = true;
        extern "C" fn fault(_: u64, _: i32) {
            report_mod_callback_panic();
        }
        assert_eq!(retired(Some(fault)), 1);
        fn worker_pause() -> i32 {
            std::thread::spawn(|| unsafe { (API.clock)(1, 0.) })
                .join()
                .unwrap()
        }
        assert_eq!(worker_pause(), 1);
        assert_eq!(mod_clock_command() >> 32, 1);
        assert_eq!(unregister(6, fault as RetiredFn as usize), 1);
        assert_eq!(mod_clock_command(), 0);
        assert_eq!(worker_pause(), 0);
        assert_eq!(retired(Some(fault)), 1);
        extern "C" fn draw(_: *const Present) {}
        extern "C" fn draw_v2(_: *const PresentV2) {}
        assert_eq!(present(Some(draw)), 1);
        assert_eq!(xiaohu_on_present_v2(Some(draw_v2)), 1);
        assert!(!PRESENT.active());
        assert_eq!(unregister(5, draw_v2 as PresentV2Fn as usize), 1);
        extern "C" fn consume(_: *const Input) -> i32 { 1 }
        let key = Input { kind: 1, message: 0, hwnd: 0, wparam: 0, lparam: 0, pad: std::ptr::null() };
        assert_eq!(input(Some(consume)), 1);
        assert!(INPUT.dispatch_key(&key, Some((16, true))));
        assert!(INPUT.key_consumed(16));
        assert_eq!(unregister(2, consume as InputFn as usize), 1);
        assert!(!INPUT.key_consumed(16));
        assert_eq!(input(Some(consume)), 1);
        assert!(INPUT.dispatch_key(&key, Some((16, true))));
        assert_eq!(worker_pause(), 1);
        RETIRED.dispatch(1, 1);
        assert_eq!(mod_clock_command(), 0);
        assert_eq!(worker_pause(), 0);
        assert_eq!(unregister(6, fault as RetiredFn as usize), 1);
        assert!(!RETIRED.active());
        assert!(!INPUT.key_consumed(16));
    }

    #[cfg(target_env = "msvc")]
    #[test]
    fn mod_v4_scene_api_lease_save_gate_and_teardown() {
        const CHILD: &str = "XIAOHU_MOD_V4_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "mod_api::tests::mod_v4_scene_api_lease_save_gate_and_teardown",
                ])
                .env(CHILD, "1")
                .env("XIAOHU_MOD_HOST_API", "1")
                .env("XIAOHU_EDITOR_SCENE", "1")
                .env_remove("XIAOHU_EDITOR_SCENE_PROBE")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        assert!(*SCENE_ENABLED);
        assert!(!*SCENE_PROBE_ENABLED);
        assert!(!*SCENE_POSE_ENABLED);
        assert!(!scene::pose::is_installed());
        assert!(scene::pose::rcu().is_none());
        // Pre-attach v4 query returns stable live table with SCENE_CAPS_FULL pre-advertised
        // and allows pre-attach `on_scene_capture` registration.
        let raw = xiaohu_get_mod_api(4);
        assert!(!raw.is_null());
        let v4 = unsafe { &*(raw as *const ApiV4) };
        assert_eq!(v4.prefix.prefix.prefix.size, 312);
        assert_eq!(v4.prefix.prefix.prefix.version, 4);
        assert_eq!(v4.scene_capabilities.load(Ordering::Acquire), SCENE_CAPS_FULL);
        assert_ne!(SCENE_CAPS_FULL & SCENE_CAP_DIRECTOR_QUERIES, 0);
        assert_ne!(SCENE_CAPS_FULL & SCENE_CAP_CALENDAR_RESTORE, 0);
        assert_ne!(SCENE_CAPS_FULL & SCENE_CAP_PROP_PUPPETS, 0);
        assert_ne!(SCENE_CAPS_FULL & SCENE_CAP_PUPPET_ANIM, 0);
        assert_ne!(SCENE_CAPS_FULL & SCENE_CAP_ANIM_CATALOGUE, 0);
        assert_eq!(v4.prefix.view_capabilities.load(Ordering::Acquire), VIEW_CAPS_BASE);
        // Before retail image/world ready: query_model_valid returns -1,
        // list_weather_hashes returns 0, no animation is taken and none is known.
        assert_eq!((v4.query_model_valid)(0x1234, ACTOR_VEHICLE), -1);
        assert_eq!((v4.puppet_snap_to_ground)(1, 1), 0);
        assert_eq!((v4.puppet_snap_result)(1, 1, std::ptr::null_mut()), -1);
        assert_eq!((v4.list_weather_hashes)(std::ptr::null_mut(), 0), 0);
        assert_eq!((v4.puppet_play_anim)(0, 0, 0, 0, 0, 1.0), 0);
        let no = -(ANIM_REFUSED_UNSUPPORTED as i32);
        assert_eq!((v4.puppet_play_clip)(1, 1, std::ptr::null()), no);
        assert_eq!((v4.puppet_stop_clip)(1, 1, 0.2), 0);
        assert_eq!((v4.puppet_clip_status)(1, 1, std::ptr::null_mut()), 0);
        assert_eq!((v4.anim_dict_exists)(1), -1);
        assert_eq!((v4.anim_list_dicts)(std::ptr::null_mut(), 0), 0);
        assert_eq!(
            (v4.anim_list_clips)(1, std::ptr::null_mut(), 0, std::ptr::null_mut()),
            no
        );
        assert!(!*SCENE_THEATRE_ENABLED);
        assert!(!scene::theatre::hooks_installed());

        extern "C" fn on_pre_cap(_: *const SceneSnapshot) {}
        assert_eq!((v4.on_scene_capture)(Some(on_pre_cap), 30, 0), 1);
        assert!(SCENE_CAPTURE.active());
        assert_eq!(unregister(9, on_pre_cap as SceneCaptureFn as usize), 1);
        assert!(!SCENE_CAPTURE.active());

        // Non-retail attach clears pre-advertised caps in place on the cached pointer.
        let attached = attach("fixture", 0, 0, false).unwrap();
        assert_eq!(v4.scene_capabilities.load(Ordering::Acquire), 0);
        IMAGE.write().unwrap().as_mut().unwrap().clock_ready = true;
        let epoch = xiaohu_local_recording_epoch_v1();
        assert_ne!(epoch, 0);

        // Without retail hooks published, scene_enter refuses cleanly (0).
        let mut lease = 0u64;
        assert_eq!(unsafe { (v4.scene_enter)(epoch, 0, &mut lease) }, SCENE_ENTER_REFUSED);
        assert_eq!(lease, 0);
        assert!(!xiaohu_hle::modules::xgamesave::is_save_gate_closed());

        // Publish capabilities as retail attach does; cached v4/v3 pointers update in place!
        set_title_camera_capability(true);
        set_scene_capabilities(SCENE_CAPS_FULL);
        assert_eq!(xiaohu_get_mod_api(4), raw);
        assert_eq!(v4.scene_capabilities.load(Ordering::Acquire), SCENE_CAPS_FULL);
        assert_eq!(v4.prefix.view_capabilities.load(Ordering::Acquire), VIEW_CAPS_TITLE);
        assert_eq!(API_V3.view_capabilities.load(Ordering::Acquire), VIEW_CAPS_TITLE);

        // Before the world is ready (loading screen / not settled), scene_enter returns
        // SCENE_ENTER_NOT_READY (-1) with lease == 0 so the mod knows to retry.
        scene::set_world_ready_for_test(None);
        assert_eq!(unsafe { (v4.scene_enter)(epoch, 0, &mut lease) }, SCENE_ENTER_NOT_READY);
        assert_eq!(lease, 0);
        assert!(!scene::save_gate::is_closed());

        // Mark world ready for this epoch -> scene_enter succeeds (1).
        scene::set_world_ready_for_test(Some(epoch));

        set_scene_capabilities(SCENE_CAPS_THEATRE);
        let raw_theatre = xiaohu_get_mod_api(4);
        assert_eq!(raw_theatre, raw);
        assert_eq!(v4.scene_capabilities.load(Ordering::Acquire), SCENE_CAPS_THEATRE);
        set_scene_capabilities(SCENE_CAPS_FULL);

        // Register & unregister on_scene_capture via kind 9; verify owner release
        // callback tears down any lease held by the unregistering module.
        let _ = SCENE_OWNER_RELEASE.set(scene::on_owner_released);
        extern "C" fn on_cap(_: *const SceneSnapshot) {}
        assert_eq!((v4.on_scene_capture)(Some(on_cap), 30, 0), 1);
        assert!(SCENE_CAPTURE.active());
        assert_eq!(unsafe { (v4.scene_enter)(epoch, 0, &mut lease) }, SCENE_ENTER_OK);
        assert!(scene::save_gate::is_closed());
        assert_eq!(unregister(9, on_cap as SceneCaptureFn as usize), 1);
        assert!(!SCENE_CAPTURE.active());
        assert!(!scene::save_gate::is_closed());
        assert!(!xiaohu_hle::modules::xgamesave::is_save_gate_closed());

        // Enter lease again -> closes both scene save gate and HLE xgamesave gate.
        lease = 0;
        assert_eq!(unsafe { (v4.scene_enter)(epoch, 0, &mut lease) }, SCENE_ENTER_OK);
        assert_ne!(lease, 0);
        assert!(scene::save_gate::is_closed());
        assert!(xiaohu_hle::modules::xgamesave::is_save_gate_closed());

        // Create ped puppet, check status pending, stage valid frame, destroy.
        let tf = SceneTransform {
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            pos: [-2390.0, -5660.0, 4.0],
        };
        let desc = PuppetDesc {
            size: size_of::<PuppetDesc>() as u32,
            kind: ACTOR_PED,
            model_hash: 0,
            outfit_or_flags: 0,
            desc_flags: PUPPET_DESC_CLONE_PLAYER,
            initial: tf,
        };
        // If world drops not-ready, puppet_create refuses cleanly.
        scene::set_world_ready_for_test(None);
        let mut pid = 0u64;
        assert_eq!((v4.puppet_create)(lease, &desc, &mut pid), 0);
        assert_eq!(pid, 0);
        scene::set_world_ready_for_test(Some(epoch));

        assert_eq!((v4.puppet_create)(lease, &desc, &mut pid), 1);
        assert_ne!(pid, 0);
        assert_eq!((v4.puppet_status)(lease, pid), 0);
        let pose = PuppetPose {
            puppet_id: pid,
            visible: 1,
            bone_count: 0,
            transform: tf,
            bones: std::ptr::null(),
            parent_puppet_id: 0,
            seat_or_slot: -3,
            pose_flags: 0,
        };
        assert_eq!(
            (v4.scene_apply_frame)(lease, 1, &pose, 1, std::ptr::null(), 0, 0, 0.0),
            1
        );
        let appear = EntityAppearance {
            appear_flags: APPEAR_FLAG_HAS_PED_OUTFIT,
            ped_outfit_id: 0x1234_5678,
            ..EntityAppearance::default()
        };
        assert_eq!((v4.puppet_set_appearance)(lease, pid, &appear), 1);
        let paint_ext = VehiclePaintExt {
            paint_flags: PAINT_EXT_FLAG_HAS_PALETTE,
            color_combo_idx: 2,
            ..VehiclePaintExt::default()
        };
        // Ped puppet still accepts staging cleanly (or vehicle puppet applies on script tick).
        assert_eq!((v4.puppet_set_vehicle_paint)(lease, pid, &paint_ext), 1);
        assert_eq!((v4.puppet_destroy)(lease, pid), 1);
        assert_eq!((v4.puppet_status)(lease, pid), -1);

        // Exit lease -> reopens save gate cleanly.
        assert_eq!((v4.scene_exit)(lease), 1);
        assert!(!scene::save_gate::is_closed());
        assert!(!xiaohu_hle::modules::xgamesave::is_save_gate_closed());

        // Re-enter lease, then drop Attached -> automatic teardown reopens gate
        // and clears cached v4/v3 capabilities in place.
        let mut lease2 = 0u64;
        assert_eq!(unsafe { (v4.scene_enter)(epoch, 0, &mut lease2) }, SCENE_ENTER_OK);
        assert!(scene::save_gate::is_closed());
        drop(attached);
        assert!(!scene::save_gate::is_closed());
        assert!(!xiaohu_hle::modules::xgamesave::is_save_gate_closed());
        assert_eq!(SCENE_CAPABILITIES.load(Ordering::Acquire), 0);
        assert_eq!(v4.scene_capabilities.load(Ordering::Acquire), 0);
        assert_eq!(v4.prefix.view_capabilities.load(Ordering::Acquire), VIEW_CAPS_BASE);
        assert!(!scene::is_world_ready());
    }

    #[cfg(target_env = "msvc")]
    #[test]
    fn default_off_scene_switch_installs_nothing_and_refuses_v4() {
        const CHILD: &str = "XIAOHU_MOD_V4_OFF_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "mod_api::tests::default_off_scene_switch_installs_nothing_and_refuses_v4",
                ])
                .env(CHILD, "1")
                .env_remove("XIAOHU_MOD_HOST_API")
                .env("XIAOHU_EDITOR_SCENE", "1")
                .env("XIAOHU_EDITOR_SCENE_POSE", "1")
                .env("XIAOHU_EDITOR_SCENE_THEATRE", "1")
                .env("XIAOHU_EDITOR_SCENE_PROBE", "1")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        assert!(!*ENABLED);
        assert!(!*SCENE_ENABLED);
        assert!(!*SCENE_POSE_ENABLED);
        assert!(!*SCENE_THEATRE_ENABLED);
        assert!(!*SCENE_PROBE_ENABLED);
        for v in 1..=4 {
            assert!(xiaohu_get_mod_api(v).is_null());
        }
        assert!(attach("fixture", 0, 0, false).is_none());
        assert_eq!(SCENE_CAPABILITIES.load(Ordering::Acquire), 0);
        assert!(!scene::save_gate::hooks_installed());
        assert!(!scene::promise_hook::is_installed());
        assert!(!scene::pose::is_installed());
        assert!(scene::pose::rcu().is_none());
        assert!(!scene::theatre::hooks_installed());
        assert!(!xiaohu_hle::modules::xgamesave::is_save_gate_closed());
    }

    #[cfg(target_env = "msvc")]
    #[test]
    fn mod_v4_scene_pose_capabilities_switch_and_teardown() {
        const CHILD: &str = "XIAOHU_MOD_V4_POSE_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "mod_api::tests::mod_v4_scene_pose_capabilities_switch_and_teardown",
                ])
                .env(CHILD, "1")
                .env("XIAOHU_MOD_HOST_API", "1")
                .env("XIAOHU_EDITOR_SCENE", "1")
                .env("XIAOHU_EDITOR_SCENE_POSE", "1")
                .env_remove("XIAOHU_EDITOR_SCENE_PROBE")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        assert!(*SCENE_ENABLED);
        assert!(*SCENE_POSE_ENABLED);
        assert!(!*SCENE_PROBE_ENABLED);

        // Publish pose capability bits and verify v4 table exposes both capture + override.
        set_scene_capabilities(SCENE_CAPS_FULL_POSE);
        let raw = xiaohu_get_mod_api(4);
        assert!(!raw.is_null());
        let v4 = unsafe { &*(raw as *const ApiV4) };
        assert_eq!(v4.scene_capabilities.load(Ordering::Acquire), SCENE_CAPS_FULL_POSE);
        assert_ne!(v4.scene_capabilities.load(Ordering::Acquire) & SCENE_CAP_POSE_CAPTURE, 0);
        assert_ne!(v4.scene_capabilities.load(Ordering::Acquire) & SCENE_CAP_POSE_OVERRIDE, 0);

        // With title camera also active, both view_capabilities (0x0e) and pose caps appear.
        set_title_camera_capability(true);
        let v4_t = unsafe { &*(xiaohu_get_mod_api(4) as *const ApiV4) };
        assert_eq!(v4_t.prefix.view_capabilities.load(Ordering::Acquire), VIEW_CAPS_TITLE);
        assert_eq!(v4_t.scene_capabilities.load(Ordering::Acquire), SCENE_CAPS_FULL_POSE);

        set_title_camera_capability(false);
        set_scene_capabilities(0);
    }

    #[cfg(target_env = "msvc")]
    #[test]
    fn mod_v4_combined_pose_and_theatre_abi_and_preadvertised_caps() {
        const CHILD: &str = "XIAOHU_MOD_V4_COMBINED_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "mod_api::tests::mod_v4_combined_pose_and_theatre_abi_and_preadvertised_caps",
                ])
                .env(CHILD, "1")
                .env("XIAOHU_MOD_HOST_API", "1")
                .env("XIAOHU_EDITOR_SCENE", "1")
                .env("XIAOHU_EDITOR_SCENE_POSE", "1")
                .env("XIAOHU_EDITOR_SCENE_THEATRE", "1")
                .env_remove("XIAOHU_EDITOR_SCENE_PROBE")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        assert!(*SCENE_ENABLED);
        assert!(*SCENE_POSE_ENABLED);
        assert!(*SCENE_THEATRE_ENABLED);
        assert_eq!(SNAPSHOT_FLAG_HAS_BONE_LAYOUTS, 1 << 5);
        assert_eq!(SNAPSHOT_FLAG_HAS_APPEARANCE, 1 << 6);

        // Pre-attach v4 query pre-advertises all enabled scene caps (0x3fff).
        let expected_all = SCENE_CAPS_FULL_POSE | SCENE_CAP_THEATRE_ISOLATION;
        assert_eq!(expected_all, 0x3fff);
        let raw = xiaohu_get_mod_api(4);
        assert!(!raw.is_null());
        let v4 = unsafe { &*(raw as *const ApiV4) };
        assert_eq!(v4.prefix.prefix.prefix.size, 312);
        assert_eq!(v4.scene_capabilities.load(Ordering::Acquire), expected_all);
        assert_eq!((v4.puppet_play_anim)(0, 0, 0, 0, 0, 1.0), 0);
    }
}
