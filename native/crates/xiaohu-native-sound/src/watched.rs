//! An output that stops taking sound does not stop the game.
//!
//! Some outputs (those of a headset that is asleep, a screen that was switched off, a program's virtual one) take what they are given until they are
//! full and then ask for nothing more, and Windows reports no fault. The engine's sound thread waits for that question, and whatever goes by the
//! sound's clock stands. So the engine gets each output from us in a wrapping ([`Watched`]): what it asks of it goes on to Windows, but the stream
//! of spatial sound it opens there is watched. Two and a half seconds without a question for sound, and we ask in the output's place, one period
//! after the other, and throw away what the engine gives. An output that had played is tried again after two seconds, then ever more rarely. (As
//! Classic's `modules/wasapi.rs`.)
//!
//! An engine that is asked and gives nothing (its thread stands, in a long load) is another matter: then Windows' stream stays.
//!
//! `XIAOHU_NATIVE_AUDIO_FALLBACK=1` turns it on; `detect`: it is only said in the log; `null`: silence from the beginning. Off by itself, and then there is
//! nothing of all this: the engine has Windows' own output, and no thread looks. (What is wrong with it: the objects the engine was given during our
//! silence stay ours when the output plays again, so what it plays on them is not heard until it opens its stream anew.)
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{GetCurrentProcess, SetEvent, WaitForSingleObject};
use windows::core::GUID;

use crate::{guard, lock};

/// Windows' answers, as numbers.
type Answer = i32;
const OK: Answer = 0;
const NO_POINTER: Answer = 0x8000_4003_u32 as i32;
const NO_INTERFACE: Answer = 0x8000_4002_u32 as i32;

const UNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const DEVICE: GUID = GUID::from_u128(0xd666063f_1587_4e43_81f1_b948e807363f);
const CLIENT: GUID = GUID::from_u128(0xbbf8e066_aaaa_49be_9a4d_fd2a858ea27f);
const STREAM: GUID = GUID::from_u128(0xbab5f473_b423_477b_85f5_b5a332a04153);
const STREAM_BASE: GUID = GUID::from_u128(0xfeaaf403_c1d8_450d_aa05_e0ccee7502a8);
const OBJECT: GUID = GUID::from_u128(0xdde28967_521b_46e5_8f00_bd6f2bc8ab1d);
const OBJECT_BASE: GUID = GUID::from_u128(0xcce0b8f2_8d4d_4efb_a8cf_3d6ecf1c30e0);

// ---- When an output is taken for one that stands -----------------------------------------------------------------------------------------

/// So long without a question for sound is said, and after so long we ask in the output's place.
const SAID_AFTER: Duration = Duration::from_millis(1500);
const SILENT_AFTER: Duration = Duration::from_millis(2500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    WhenItStands,
    /// It is only said.
    Never,
    Always,
}

/// `None`: outputs are left alone.
fn mode_of(asked: Option<&str>) -> Option<Mode> {
    match asked.map(|asked| asked.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "yes") => Some(Mode::WhenItStands),
        Some("detect") => Some(Mode::Never),
        Some("null" | "force") => Some(Mode::Always),
        _ => None,
    }
}

fn mode() -> Option<Mode> {
    static MODE: OnceLock<Option<Mode>> = OnceLock::new();
    *MODE.get_or_init(|| mode_of(std::env::var("XIAOHU_NATIVE_AUDIO_FALLBACK").ok().as_deref()))
}

/// What one look at a stream shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Fine,
    /// The output asks for sound and the engine's thread does not answer. `true`: for the first time on this stream.
    EngineStands(bool),
    Say,
    GoSilent,
}

struct Watch {
    passes: u64,
    since: Instant,
    looked: Instant,
    said: bool,
    said_of_engine: bool,
}

impl Watch {
    fn new(now: Instant, passes: u64) -> Self {
        Self { passes, since: now, looked: now, said: false, said_of_engine: false }
    }

    /// `asked`: whether the output has asked and nobody has heard it.
    fn look(&mut self, now: Instant, passes: u64, mode: Mode, asked: impl FnOnce() -> bool) -> Look {
        // Our own thread stood as long: the PC slept, or the whole program was held. That says nothing about the output.
        let stood = now.saturating_duration_since(self.looked) >= Duration::from_secs(1);
        self.looked = now;
        if passes != self.passes || stood {
            self.passes = passes;
            self.since = now;
            return Look::Fine;
        }
        let without = now.saturating_duration_since(self.since);
        if without < SAID_AFTER {
            return Look::Fine;
        }
        if asked() {
            self.since = now;
            return Look::EngineStands(!std::mem::replace(&mut self.said_of_engine, true));
        }
        if mode == Mode::WhenItStands && without >= SILENT_AFTER {
            return Look::GoSilent;
        }
        if std::mem::replace(&mut self.said, true) { Look::Fine } else { Look::Say }
    }
}

/// When we ask next in an output's place: what one sleep took too long the next one is shorter, for the engine gives a whole period each time.
struct Pace {
    period: Duration,
    next: Instant,
}

impl Pace {
    fn new(now: Instant, period: Duration) -> Self {
        Self { period: period.clamp(Duration::from_millis(2), Duration::from_millis(100)), next: now }
    }

    /// How long to sleep after a question asked `now`.
    fn wait(&mut self, now: Instant) -> Duration {
        self.next += self.period;
        if now.saturating_duration_since(self.next) > self.period * 2 {
            // (The PC slept, or the output had the engine meanwhile. That is not made up for.)
            self.next = now + self.period;
        }
        self.next.saturating_duration_since(now)
    }
}

/// So many passes make an output one that has played: a second of sound.
const PLAYED: u64 = 100;
/// It is tried again after so long at first, and at most.
const AGAIN: Duration = Duration::from_secs(2);
const AGAIN_AT_MOST: Duration = Duration::from_secs(60);
/// A try is so many periods without a question of ours; it plays if it asked for so many of them itself. (The first may still come of our last one.)
const TRY_PERIODS: u32 = 10;
const TRY_PASSES: u64 = 4;
/// And so long it goes on without that. A stream Windows gave up never plays again, only a new one does, and the engine opens that by itself a
/// quarter of a second after the last question.
const TRY_FOR: Duration = Duration::from_millis(500);

/// Whether the output asks again by itself.
fn asks_again(passes: &AtomicU64, over: &AtomicBool, period: Duration) -> bool {
    let began = Instant::now();
    loop {
        let before = passes.load(Acquire);
        std::thread::sleep(period * TRY_PERIODS);
        if over.load(Acquire) {
            return false;
        }
        if passes.load(Acquire).saturating_sub(before) >= TRY_PASSES {
            return true;
        }
        if began.elapsed() >= TRY_FOR {
            return false;
        }
    }
}

/// A handle of our own to the engine's event, which it closes right after it has let go of its stream: Windows may have given the number to something
/// else by the time we use it.
struct Event(usize);

impl Event {
    fn of(engines: HANDLE) -> Option<Arc<Self>> {
        if engines.0.is_null() {
            return None;
        }
        let mut own = HANDLE::default();
        // SAFETY: the engine's live event, handles of this process, and room for one.
        let made = unsafe { DuplicateHandle(GetCurrentProcess(), engines, GetCurrentProcess(), &mut own, 0, false, DUPLICATE_SAME_ACCESS) };
        (made.is_ok() && !own.0.is_null()).then(|| Arc::new(Self(own.0 as usize)))
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0 as *mut c_void)
    }

    fn set(&self) {
        // SAFETY: a handle of ours.
        let _ = unsafe { SetEvent(self.handle()) };
    }

    /// Whether it is set and nobody waits for it. It is set again then: the engine's thread finds it when it comes.
    fn left_set(&self) -> bool {
        // SAFETY: a handle of ours; a wait of no length only asks.
        let set = unsafe { WaitForSingleObject(self.handle(), 0) } == WAIT_OBJECT_0;
        if set {
            self.set();
        }
        set
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: made in `of`, closed only here.
        let _ = unsafe { CloseHandle(self.handle()) };
    }
}

// ---- The stream --------------------------------------------------------------------------------------------------------------------------

/// Where the engine's pass was begun. Who is asked may change between its beginning and its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pass {
    None,
    Windows,
    Silent,
}

/// Whether what the engine asks within a pass, and its end, goes to Windows' stream: where the pass was begun. Windows refuses objects outside of a
/// pass of its own.
fn is_windows(pass: Pass, silent: bool) -> bool {
    match pass {
        Pass::Windows => true,
        Pass::Silent => false,
        Pass::None => !silent,
    }
}

/// What the engine's thread, and the one that watches, both use.
struct Shared {
    name: String,
    event: Option<Arc<Event>>,
    period: Duration,
    mode: Mode,
    /// Passes the engine began, and those of them on Windows' stream.
    passes: AtomicU64,
    played: AtomicU64,
    silent: AtomicBool,
}

/// Watches from the stream's start to its end (`over`).
fn watch(of: &Shared, over: &AtomicBool) {
    let mut watch = Watch::new(Instant::now(), of.passes.load(Acquire));
    let mut pace = Pace::new(Instant::now(), of.period);
    let mut wait = AGAIN;
    let mut again = Instant::now() + wait;
    if of.mode == Mode::Always {
        tracing::warn!("sound: silent, as XIAOHU_NATIVE_AUDIO_FALLBACK asks");
    }
    while !over.load(Acquire) {
        if of.silent.load(Acquire) {
            if of.mode == Mode::WhenItStands && of.event.is_some() && of.played.load(Acquire) >= PLAYED && Instant::now() >= again {
                if asks_again(&of.passes, over, pace.period) {
                    of.silent.store(false, Release);
                    watch = Watch::new(Instant::now(), of.passes.load(Acquire));
                    wait = AGAIN;
                    tracing::info!("sound: {} takes sound again", of.name);
                    continue;
                }
                wait = (wait * 2).min(AGAIN_AT_MOST);
                again = Instant::now() + wait;
                if over.load(Acquire) {
                    break;
                }
            }
            if let Some(event) = &of.event {
                event.set();
            }
            std::thread::sleep(pace.wait(Instant::now()));
            continue;
        }
        std::thread::sleep(Duration::from_millis(100));
        if over.load(Acquire) {
            break;
        }
        let now = Instant::now();
        match watch.look(now, of.passes.load(Acquire), of.mode, || of.event.as_ref().is_some_and(|event| event.left_set())) {
            Look::Fine => {}
            Look::EngineStands(first) => {
                if first {
                    tracing::info!("sound: {} asks for sound and the game's thread for it stands; the stream stays (said once)", of.name);
                }
            }
            Look::Say => {
                tracing::warn!("sound: {} takes no sound (asleep, switched off, or a program's?): another output can be chosen in Windows' sound settings", of.name);
            }
            Look::GoSilent => {
                of.silent.store(true, Release);
                again = now + wait;
                tracing::warn!(
                    "sound: {} has taken no sound for {} s, so the game plays on in silence until it does, or until Windows names another output",
                    of.name,
                    SILENT_AFTER.as_secs_f32(),
                );
            }
        }
    }
}

// ---- Windows' objects, as they lie in memory ---------------------------------------------------------------------------------------------

#[repr(transparent)]
struct Table<const N: usize>([*const c_void; N]);
// SAFETY: addresses of functions, which nobody changes.
unsafe impl<const N: usize> Sync for Table<N> {}

/// An object of Windows'.
#[repr(C)]
struct Theirs {
    table: *const *const c_void,
}

impl Theirs {
    /// # Safety
    /// `this` is a live object, and the function at `slot` of its table has the signature `F`.
    unsafe fn method<F: Copy>(this: *mut Theirs, slot: usize) -> F {
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        // SAFETY: the caller's.
        unsafe { std::mem::transmute_copy(&*(*this).table.add(slot)) }
    }

    /// # Safety
    /// `this` is a live object.
    unsafe fn add_ref(this: *mut Theirs) {
        // SAFETY: every such object has it there.
        unsafe { Self::method::<extern "system" fn(*mut Theirs) -> u32>(this, 1)(this) };
    }

    /// # Safety
    /// A hold on `this` that is given up here.
    unsafe fn release(this: *mut Theirs) {
        // SAFETY: every such object has it there.
        unsafe { Self::method::<extern "system" fn(*mut Theirs) -> u32>(this, 2)(this) };
    }

    /// # Safety
    /// `this` is a live object, and the rest is as somebody gave it to one of ours.
    unsafe fn query(this: *mut Theirs, id: *const GUID, out: *mut *mut c_void) -> Answer {
        // SAFETY: every such object has it there.
        unsafe { Self::method::<extern "system" fn(*mut Theirs, *const GUID, *mut *mut c_void) -> Answer>(this, 0)(this, id, out) }
    }
}

/// One of ours that stands before one of theirs.
#[repr(C)]
struct Ours<const N: usize, T> {
    table: &'static Table<N>,
    theirs: *mut Theirs,
    held: AtomicU32,
    what: T,
}

impl<const N: usize, T> Ours<N, T> {
    fn new(table: &'static Table<N>, theirs: *mut Theirs, what: T) -> *mut Self {
        Box::into_raw(Box::new(Self { table, theirs, held: AtomicU32::new(1), what }))
    }

    /// # Safety
    /// `this` is a live one of these.
    unsafe fn is(this: *mut Self, which: &[GUID], id: *const GUID, out: *mut *mut c_void) -> Answer {
        if id.is_null() || out.is_null() {
            return NO_POINTER;
        }
        // SAFETY: neither is null, and `this` lives.
        unsafe {
            if which.contains(&*id) {
                (*this).held.fetch_add(1, Relaxed);
                out.write(this.cast());
                return OK;
            }
            Theirs::query((*this).theirs, id, out)
        }
    }

    /// # Safety
    /// `this` is a live one of these.
    unsafe fn hold(this: *mut Self) -> u32 {
        // SAFETY: the caller's.
        unsafe { (*this).held.fetch_add(1, Relaxed) + 1 }
    }

    /// # Safety
    /// A hold on `this` that is given up here.
    unsafe fn let_go(this: *mut Self) -> u32 {
        // SAFETY: the caller's; the last hold gives back what `new` made, and with it ours on theirs.
        unsafe {
            let left = (*this).held.fetch_sub(1, AcqRel) - 1;
            if left == 0 {
                let ours = Box::from_raw(this);
                Theirs::release(ours.theirs);
            }
            left
        }
    }
}

/// Hands a call on to theirs: `slot`, the types of its arguments, the arguments.
macro_rules! on {
    ($this:expr, $slot:literal, ($($type:ty),*), $($argument:expr),*) => {{
        // SAFETY: a live object of ours, whose own lives with it, and a function as Windows' headers have it.
        unsafe {
            let theirs = (*$this).theirs;
            Theirs::method::<extern "system" fn(*mut Theirs, $($type),*) -> Answer>(theirs, $slot)(theirs, $($argument),*)
        }
    }};
}

// ---- The output (`IMMDevice`) --------------------------------------------------------------------------------------------------------------

type Device = Ours<7, String>;

/// An output for the engine, whose streams are watched. It lives as long as this and whoever took a hold on it.
pub struct Watched(*mut c_void, bool);

impl Watched {
    /// One, if the player asks for it; `name` is only asked then.
    ///
    /// # Safety
    /// As [`Watched::new`]'s.
    pub unsafe fn asked_for(output: *mut c_void, name: impl FnOnce() -> String) -> Option<Self> {
        // SAFETY: the caller's.
        unsafe { Self::for_mode(mode(), output, name) }
    }

    /// # Safety
    /// As [`Watched::new`]'s.
    unsafe fn for_mode(mode: Option<Mode>, output: *mut c_void, name: impl FnOnce() -> String) -> Option<Self> {
        // SAFETY: the caller's.
        mode.map(|_| unsafe { Self::new(output, &name()) })
    }

    /// # Safety
    /// `output` is an output of Windows' that lives longer than this, or null.
    unsafe fn new(output: *mut c_void, name: &str) -> Self {
        if output.is_null() {
            return Self(output, false);
        }
        // SAFETY: by contract; the hold is given back with ours.
        unsafe { Theirs::add_ref(output.cast()) };
        Self(Device::new(&DEVICE_TABLE, output.cast(), name.to_owned()).cast(), true)
    }

    pub fn as_raw(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        if self.1 {
            // SAFETY: the hold `new` made.
            unsafe { Device::let_go(self.0.cast()) };
        }
    }
}

static DEVICE_TABLE: Table<7> = Table([
    device_is as *const c_void,
    device_hold as *const c_void,
    device_let_go as *const c_void,
    device_activate as *const c_void,
    device_store as *const c_void,
    device_id as *const c_void,
    device_state as *const c_void,
]);

extern "system" fn device_is(this: *mut Device, id: *const GUID, out: *mut *mut c_void) -> Answer {
    // SAFETY: called on a live one, as Windows' are.
    unsafe { Device::is(this, &[UNKNOWN, DEVICE], id, out) }
}

extern "system" fn device_hold(this: *mut Device) -> u32 {
    // SAFETY: as above.
    unsafe { Device::hold(this) }
}

extern "system" fn device_let_go(this: *mut Device) -> u32 {
    // SAFETY: as above.
    unsafe { Device::let_go(this) }
}

extern "system" fn device_activate(this: *mut Device, id: *const GUID, context: u32, how: *mut c_void, out: *mut *mut c_void) -> Answer {
    if id.is_null() || out.is_null() {
        return NO_POINTER;
    }
    let answer = on!(this, 3, (*const GUID, u32, *mut c_void, *mut *mut c_void), id, context, how, out);
    // SAFETY: neither is null; what Windows wrote there is a hold on the object asked for, which ours takes over.
    unsafe {
        if answer >= 0 && *id == CLIENT && !(*out).is_null() {
            let name = (*this).what.clone();
            out.write(Client::new(&CLIENT_TABLE, (*out).cast(), name).cast());
        }
    }
    answer
}

extern "system" fn device_store(this: *mut Device, access: u32, out: *mut *mut c_void) -> Answer {
    on!(this, 4, (u32, *mut *mut c_void), access, out)
}

extern "system" fn device_id(this: *mut Device, out: *mut *mut u16) -> Answer {
    on!(this, 5, (*mut *mut u16), out)
}

extern "system" fn device_state(this: *mut Device, out: *mut u32) -> Answer {
    on!(this, 6, (*mut u32), out)
}

// ---- Its spatial sound (`ISpatialAudioClient`) ---------------------------------------------------------------------------------------------

type Client = Ours<11, String>;

static CLIENT_TABLE: Table<11> = Table([
    client_is as *const c_void,
    client_hold as *const c_void,
    client_let_go as *const c_void,
    client_place as *const c_void,
    client_number as *const c_void,
    client_most as *const c_void,
    client_formats as *const c_void,
    client_frames as *const c_void,
    client_takes as *const c_void,
    client_has as *const c_void,
    client_stream as *const c_void,
]);

extern "system" fn client_is(this: *mut Client, id: *const GUID, out: *mut *mut c_void) -> Answer {
    // SAFETY: called on a live one, as Windows' are.
    unsafe { Client::is(this, &[UNKNOWN, CLIENT], id, out) }
}

extern "system" fn client_hold(this: *mut Client) -> u32 {
    // SAFETY: as above.
    unsafe { Client::hold(this) }
}

extern "system" fn client_let_go(this: *mut Client) -> u32 {
    // SAFETY: as above.
    unsafe { Client::let_go(this) }
}

/// `GetStaticObjectPosition`
extern "system" fn client_place(this: *mut Client, which: u32, x: *mut f32, y: *mut f32, z: *mut f32) -> Answer {
    on!(this, 3, (u32, *mut f32, *mut f32, *mut f32), which, x, y, z)
}

/// `GetNativeStaticObjectTypeMask`
extern "system" fn client_number(this: *mut Client, out: *mut u32) -> Answer {
    on!(this, 4, (*mut u32), out)
}

/// `GetMaxDynamicObjectCount`
extern "system" fn client_most(this: *mut Client, out: *mut u32) -> Answer {
    on!(this, 5, (*mut u32), out)
}

/// `GetSupportedAudioObjectFormatEnumerator`
extern "system" fn client_formats(this: *mut Client, out: *mut *mut c_void) -> Answer {
    on!(this, 6, (*mut *mut c_void), out)
}

/// `GetMaxFrameCount`
extern "system" fn client_frames(this: *mut Client, format: *const Format, out: *mut u32) -> Answer {
    on!(this, 7, (*const Format, *mut u32), format, out)
}

/// `IsAudioObjectFormatSupported`
extern "system" fn client_takes(this: *mut Client, format: *const Format) -> Answer {
    on!(this, 8, (*const Format), format)
}

/// `IsSpatialAudioStreamAvailable`
extern "system" fn client_has(this: *mut Client, stream: *const GUID, more: *const c_void) -> Answer {
    on!(this, 9, (*const GUID, *const c_void), stream, more)
}

/// `WAVEFORMATEX`
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Format {
    _tag: u16,
    _channels: u16,
    rate: u32,
    _bytes_a_second: u32,
    _block: u16,
    bits: u16,
    _more: u16,
}

/// `SpatialAudioObjectRenderStreamActivationParams`
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Wish {
    format: *const Format,
    _static: u32,
    _least: u32,
    most: u32,
    _category: u32,
    event: *mut c_void,
    _notify: *mut c_void,
}

/// A `PROPVARIANT` with a blob.
#[repr(C)]
struct Blob {
    kind: u16,
    _nothing: [u16; 3],
    bytes: u32,
    at: *const Wish,
}
const BLOB: u16 = 65;

/// `ActivateSpatialAudioStream`
extern "system" fn client_stream(this: *mut Client, how: *const Blob, id: *const GUID, out: *mut *mut c_void) -> Answer {
    if id.is_null() || out.is_null() {
        return NO_POINTER;
    }
    let answer = on!(this, 10, (*const Blob, *const GUID, *mut *mut c_void), how, id, out);
    // SAFETY: neither is null; what Windows wrote there is a hold on the object asked for.
    let theirs = unsafe { *out };
    // SAFETY: as above.
    if answer < 0 || theirs.is_null() || ![STREAM, STREAM_BASE].contains(unsafe { &*id }) {
        return answer;
    }
    // SAFETY: what the engine asked with, which Windows has just read too.
    let wish = unsafe { how.as_ref() }
        .filter(|how| how.kind == BLOB && how.bytes as usize >= size_of::<Wish>() && !how.at.is_null())
        .map(|how| unsafe { how.at.read_unaligned() });
    // SAFETY: as above.
    let format = wish.filter(|wish| !{ wish.format }.is_null()).map(|wish| (wish.format, unsafe { wish.format.read_unaligned() }));
    let (rate, bytes) = format.map_or((48_000, 4), |(_, format)| ({ format.rate }.max(8_000), u32::from({ format.bits } / 8).max(2)));
    let mut frames = 0;
    if let Some((format, _)) = format {
        client_frames(this, format, &mut frames);
    }
    let frames = if frames == 0 { rate / 100 } else { frames };
    let event = Event::of(HANDLE(wish.map_or(std::ptr::null_mut(), |wish| wish.event)));
    let shared = Shared {
        // SAFETY: a live one.
        name: unsafe { (*this).what.clone() },
        // (Without a handle of our own nobody can tell who stands, nor ask in the output's place: then Windows' stream plays, whatever was wished.)
        mode: mode().filter(|_| event.is_some()).unwrap_or(Mode::Never),
        event,
        period: Duration::from_nanos(u64::from(frames) * 1_000_000_000 / u64::from(rate)),
        passes: AtomicU64::new(0),
        played: AtomicU64::new(0),
        silent: AtomicBool::new(false),
    };
    let most = wish.map_or(0, |wish| wish.most);
    tracing::debug!("sound: a stream of {rate} Hz, {frames} frames at a time, watched: {}", shared.mode != Mode::Never);
    let state = State { shared: Arc::new(shared), over: Mutex::new(Arc::new(AtomicBool::new(true))), pass: Mutex::new(Pass::None), frames, bytes, most };
    // SAFETY: not null; ours takes the hold over.
    unsafe { out.write(Stream::new(&STREAM_TABLE, theirs.cast(), state).cast()) };
    answer
}

// ---- The stream (`ISpatialAudioObjectRenderStream`) ----------------------------------------------------------------------------------------

struct State {
    shared: Arc<Shared>,
    /// Tells the thread that watches now that it is over.
    over: Mutex<Arc<AtomicBool>>,
    pass: Mutex<Pass>,
    frames: u32,
    /// Of one sample.
    bytes: u32,
    most: u32,
}

impl State {
    /// Whether a question goes to Windows' stream now.
    fn is_windows(&self) -> bool {
        is_windows(*lock(&self.pass), self.shared.silent.load(Acquire))
    }
}

impl Drop for State {
    fn drop(&mut self) {
        lock(&self.over).store(true, Release);
    }
}

type Stream = Ours<11, State>;

static STREAM_TABLE: Table<11> = Table([
    stream_is as *const c_void,
    stream_hold as *const c_void,
    stream_let_go as *const c_void,
    stream_most as *const c_void,
    stream_service as *const c_void,
    stream_start as *const c_void,
    stream_stop as *const c_void,
    stream_reset as *const c_void,
    stream_begin as *const c_void,
    stream_end as *const c_void,
    stream_object as *const c_void,
]);

/// What a stream of ours knows.
///
/// # Safety
/// `this` is a live one.
unsafe fn state<'a>(this: *mut Stream) -> &'a State {
    // SAFETY: the caller's.
    unsafe { &(*this).what }
}

extern "system" fn stream_is(this: *mut Stream, id: *const GUID, out: *mut *mut c_void) -> Answer {
    // SAFETY: called on a live one, as Windows' are.
    unsafe { Stream::is(this, &[UNKNOWN, STREAM, STREAM_BASE], id, out) }
}

extern "system" fn stream_hold(this: *mut Stream) -> u32 {
    // SAFETY: as above.
    unsafe { Stream::hold(this) }
}

extern "system" fn stream_let_go(this: *mut Stream) -> u32 {
    // SAFETY: as above.
    unsafe { Stream::let_go(this) }
}

/// `GetAvailableDynamicObjectCount`
extern "system" fn stream_most(this: *mut Stream, out: *mut u32) -> Answer {
    if out.is_null() {
        return NO_POINTER;
    }
    // SAFETY: a live one, and room for a number.
    unsafe {
        if !state(this).is_windows() {
            out.write(state(this).most);
            return OK;
        }
    }
    on!(this, 3, (*mut u32), out)
}

/// `GetService`
extern "system" fn stream_service(this: *mut Stream, id: *const GUID, out: *mut *mut c_void) -> Answer {
    on!(this, 4, (*const GUID, *mut *mut c_void), id, out)
}

extern "system" fn stream_start(this: *mut Stream) -> Answer {
    // SAFETY: a live one.
    let state = unsafe { state(this) };
    // (Before the engine's next question. A stream that is begun again plays on Windows' own again.)
    state.shared.silent.store(state.shared.mode == Mode::Always, Release);
    let answer = if state.shared.mode == Mode::Always { OK } else { on!(this, 5, (),) };
    if answer >= 0 {
        let over = Arc::new(AtomicBool::new(false));
        std::mem::replace(&mut *lock(&state.over), over.clone()).store(true, Release);
        let shared = state.shared.clone();
        let watching = std::thread::Builder::new().name("sound: output".into()).spawn(move || guard((), || watch(&shared, &over)));
        if let Err(why) = watching {
            once!(warn, "sound: nobody watches the output: {why}");
        }
    }
    answer
}

/// `Stop` or `Reset` of Windows' stream. It was started unless silence was asked for from the beginning, so it gets them behind our silence too: one left
/// running refuses the engine's next `Start`. What a standing one answers does not concern the engine.
fn halts(state: &State, theirs: impl FnOnce() -> Answer) -> Answer {
    if state.shared.mode == Mode::Always {
        return OK;
    }
    let answer = theirs();
    if state.shared.silent.load(Acquire) { OK } else { answer }
}

extern "system" fn stream_stop(this: *mut Stream) -> Answer {
    // SAFETY: a live one.
    let state = unsafe { state(this) };
    lock(&state.over).store(true, Release);
    halts(state, || on!(this, 6, (),))
}

extern "system" fn stream_reset(this: *mut Stream) -> Answer {
    // SAFETY: a live one.
    halts(unsafe { state(this) }, || on!(this, 7, (),))
}

/// `BeginUpdatingAudioObjects`
extern "system" fn stream_begin(this: *mut Stream, most: *mut u32, frames: *mut u32) -> Answer {
    // SAFETY: a live one.
    let state = unsafe { state(this) };
    state.shared.passes.fetch_add(1, Release);
    if state.shared.silent.load(Acquire) {
        *lock(&state.pass) = Pass::Silent;
        // SAFETY: the engine's room for two numbers.
        unsafe {
            if !most.is_null() {
                most.write(state.most);
            }
            if !frames.is_null() {
                frames.write(state.frames);
            }
        }
        return OK;
    }
    let answer = on!(this, 8, (*mut u32, *mut u32), most, frames);
    *lock(&state.pass) = if answer >= 0 { Pass::Windows } else { Pass::None };
    if answer >= 0 {
        state.shared.played.fetch_add(1, Release);
    }
    answer
}

/// `EndUpdatingAudioObjects`
extern "system" fn stream_end(this: *mut Stream) -> Answer {
    // SAFETY: a live one.
    let state = unsafe { state(this) };
    let pass = std::mem::replace(&mut *lock(&state.pass), Pass::None);
    if !is_windows(pass, state.shared.silent.load(Acquire)) {
        return OK;
    }
    on!(this, 9, (),)
}

/// `ActivateSpatialAudioObject`
extern "system" fn stream_object(this: *mut Stream, which: u32, out: *mut *mut c_void) -> Answer {
    if out.is_null() {
        return NO_POINTER;
    }
    // SAFETY: a live one, and room for an object.
    unsafe {
        let state = state(this);
        if !state.is_windows() {
            let room = vec![0; (state.frames as usize * state.bytes as usize).max(1920)];
            let object = Object { table: &OBJECT_TABLE, held: AtomicU32::new(1), which, active: AtomicBool::new(true), room };
            out.write(Box::into_raw(Box::new(object)).cast());
            return OK;
        }
    }
    on!(this, 10, (u32, *mut *mut c_void), which, out)
}

// ---- One of its objects while nobody hears them (`ISpatialAudioObject`) --------------------------------------------------------------------

#[repr(C)]
struct Object {
    table: &'static Table<9>,
    held: AtomicU32,
    which: u32,
    active: AtomicBool,
    room: Vec<u8>,
}

static OBJECT_TABLE: Table<9> = Table([
    object_is as *const c_void,
    object_hold as *const c_void,
    object_let_go as *const c_void,
    object_buffer as *const c_void,
    object_ends as *const c_void,
    object_active as *const c_void,
    object_which as *const c_void,
    object_place as *const c_void,
    object_loud as *const c_void,
]);

extern "system" fn object_is(this: *mut Object, id: *const GUID, out: *mut *mut c_void) -> Answer {
    if id.is_null() || out.is_null() {
        return NO_POINTER;
    }
    // SAFETY: neither is null, and `this` lives.
    unsafe {
        if [UNKNOWN, OBJECT, OBJECT_BASE].contains(&*id) {
            object_hold(this);
            out.write(this.cast());
            return OK;
        }
        out.write(std::ptr::null_mut());
    }
    NO_INTERFACE
}

extern "system" fn object_hold(this: *mut Object) -> u32 {
    // SAFETY: a live one.
    unsafe { (*this).held.fetch_add(1, Relaxed) + 1 }
}

extern "system" fn object_let_go(this: *mut Object) -> u32 {
    // SAFETY: a live one; the last hold gives it back.
    unsafe {
        let left = (*this).held.fetch_sub(1, AcqRel) - 1;
        if left == 0 {
            drop(Box::from_raw(this));
        }
        left
    }
}

extern "system" fn object_buffer(this: *mut Object, room: *mut *mut u8, bytes: *mut u32) -> Answer {
    if room.is_null() || bytes.is_null() {
        return NO_POINTER;
    }
    // SAFETY: a live one, which only the engine's thread of the pass uses, and its room for two answers.
    unsafe {
        let own = &mut (*this).room;
        room.write(own.as_mut_ptr());
        bytes.write(own.len() as u32);
    }
    OK
}

extern "system" fn object_ends(this: *mut Object, _: u32) -> Answer {
    // SAFETY: a live one.
    unsafe { (*this).active.store(false, Relaxed) };
    OK
}

extern "system" fn object_active(this: *mut Object, out: *mut i32) -> Answer {
    if out.is_null() {
        return NO_POINTER;
    }
    // SAFETY: a live one, and room for a yes or no.
    unsafe { out.write((*this).active.load(Relaxed).into()) };
    OK
}

extern "system" fn object_which(this: *mut Object, out: *mut u32) -> Answer {
    if out.is_null() {
        return NO_POINTER;
    }
    // SAFETY: a live one, and room for a number.
    unsafe { out.write((*this).which) };
    OK
}

extern "system" fn object_place(_: *mut Object, _: f32, _: f32, _: f32) -> Answer {
    OK
}

extern "system" fn object_loud(_: *mut Object, _: f32) -> Answer {
    OK
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn what_windows_lays_out_is_laid_out_so_here() {
        assert_eq!((size_of::<Wish>(), std::mem::offset_of!(Wish, most), std::mem::offset_of!(Wish, event)), (40, 16, 24));
        assert_eq!((size_of::<Format>(), std::mem::offset_of!(Format, bits)), (18, 14));
        assert_eq!((size_of::<Blob>(), std::mem::offset_of!(Blob, bytes), std::mem::offset_of!(Blob, at)), (24, 8, 16));
    }

    #[test]
    fn the_switch_is_read_and_off_by_itself() {
        assert_eq!([None, Some(""), Some("0"), Some(" Off "), Some("else")].map(mode_of), [None; 5]);
        assert_eq!([Some("1"), Some(" On"), Some("detect"), Some("null")].map(mode_of), [Mode::WhenItStands, Mode::WhenItStands, Mode::Never, Mode::Always].map(Some));
    }

    /// Looks every 100 ms at an output that stands from the beginning: what is not fine, and when.
    fn looks(mode: Mode, asked: bool) -> Vec<(u64, Look)> {
        let began = Instant::now();
        let mut watch = Watch::new(began, 7);
        (1..=30).map(|n| (n * 100, watch.look(began + MS(n * 100), 7, mode, || asked))).filter(|(_, look)| *look != Look::Fine).take(3).collect()
    }

    #[test]
    fn an_output_that_stands_is_said_and_then_left_out() {
        assert_eq!(looks(Mode::WhenItStands, false)[..2], [(1500, Look::Say), (2500, Look::GoSilent)]);
        assert_eq!(looks(Mode::Never, false), [(1500, Look::Say)]);
        // It asks, and the engine's thread is somewhere else: a long load is no fault of the output's.
        assert_eq!(looks(Mode::WhenItStands, true), [(1500, Look::EngineStands(true)), (3000, Look::EngineStands(false))]);
    }

    #[test]
    fn neither_an_output_that_asks_nor_a_pc_that_slept_is_one_that_stands() {
        let began = Instant::now();
        let mut watch = Watch::new(began, 0);
        assert!((1..100).all(|n| watch.look(began + MS(n * 100), n / 10, Mode::WhenItStands, || false) == Look::Fine));
        assert_eq!(watch.look(began + MS(60_000), 9, Mode::WhenItStands, || false), Look::Fine);
        assert_eq!(watch.look(began + MS(60_100), 9, Mode::WhenItStands, || false), Look::Fine);
    }

    #[test]
    fn a_late_sleep_is_made_up_for_and_a_long_stand_is_not() {
        let began = Instant::now();
        let mut pace = Pace::new(began, MS(10));
        assert_eq!(pace.wait(began), MS(10));
        assert_eq!(pace.wait(began + MS(13)), MS(7));
        assert_eq!(pace.wait(began + MS(500)), MS(10));
        assert_eq!(Pace::new(began, Duration::ZERO).period, MS(2), "never a loop without a rest");
    }

    #[test]
    fn a_pass_ends_where_it_began() {
        for silent in [false, true] {
            assert!(is_windows(Pass::Windows, silent) && !is_windows(Pass::Silent, silent));
            assert_eq!(is_windows(Pass::None, silent), !silent);
        }
    }

    #[test]
    fn an_object_nobody_hears_takes_what_the_engine_gives() {
        let object = Box::into_raw(Box::new(Object { table: &OBJECT_TABLE, held: AtomicU32::new(1), which: 4, active: AtomicBool::new(true), room: vec![0; 1920] }));
        let (mut room, mut bytes, mut which, mut active, mut same) = (std::ptr::null_mut(), 0, 0, 0, std::ptr::null_mut());
        assert_eq!((object_buffer(object, &mut room, &mut bytes), bytes), (OK, 1920));
        // SAFETY: the room it gave.
        unsafe { room.write_bytes(1, bytes as usize) };
        assert_eq!((object_which(object, &mut which), which), (OK, 4));
        assert_eq!((object_active(object, &mut active), active), (OK, 1));
        assert_eq!((object_ends(object, 0), object_active(object, &mut active), active), (OK, OK, 0));
        assert_eq!((object_is(object, &OBJECT, &mut same), same as usize), (OK, object as usize));
        assert_eq!((object_is(object, &STREAM, &mut same), same as usize), (NO_INTERFACE, 0));
        assert_eq!((object_let_go(object), object_let_go(object)), (1, 0));
    }

    /// An output of a test's own: it counts the holds on it, and its spatial sound is the thing itself.
    #[repr(C)]
    struct Fake {
        table: &'static Table<7>,
        held: AtomicU32,
    }

    extern "system" fn fake_hold(this: *mut Fake) -> u32 {
        // SAFETY: the test's own.
        unsafe { (*this).held.fetch_add(1, Relaxed) + 1 }
    }

    extern "system" fn fake_let_go(this: *mut Fake) -> u32 {
        // SAFETY: the test's own.
        unsafe { (*this).held.fetch_sub(1, Relaxed) - 1 }
    }

    extern "system" fn fake_activate(this: *mut Fake, _: *const GUID, _: u32, _: *mut c_void, out: *mut *mut c_void) -> Answer {
        fake_hold(this);
        // SAFETY: the test's own room.
        unsafe { out.write(this.cast()) };
        OK
    }

    extern "system" fn fake_nothing() -> Answer {
        NO_INTERFACE
    }

    static FAKE: Table<7> = Table([
        fake_nothing as *const c_void,
        fake_hold as *const c_void,
        fake_let_go as *const c_void,
        fake_activate as *const c_void,
        fake_nothing as *const c_void,
        fake_nothing as *const c_void,
        fake_nothing as *const c_void,
    ]);

    #[test]
    fn nothing_is_wrapped_unless_it_is_asked_for() {
        let mut fake = Fake { table: &FAKE, held: AtomicU32::new(1) };
        let theirs = &raw mut fake;
        // SAFETY: an object as Windows' lie in memory, which outlives what is made of it.
        unsafe {
            assert!(Watched::for_mode(None, theirs.cast(), || panic!("its name is not asked for")).is_none());
            assert_eq!((*theirs).held.load(Relaxed), 1, "nobody took a hold on it");
            let watched = Watched::for_mode(Some(Mode::WhenItStands), theirs.cast(), || "a test's".into());
            assert!(watched.is_some_and(|watched| watched.as_raw() as usize != theirs as usize));
            assert_eq!((*theirs).held.load(Relaxed), 1);
        }
    }

    #[test]
    fn a_wrapped_output_gives_every_hold_back() {
        let mut fake = Fake { table: &FAKE, held: AtomicU32::new(1) };
        let theirs = &raw mut fake;
        // SAFETY: an object as Windows' lie in memory, which outlives what is made of it.
        unsafe {
            let holds = || (*theirs).held.load(Relaxed);
            let watched = Watched::new(theirs.cast(), "a test's");
            assert_eq!(holds(), 2);
            let mut client = std::ptr::null_mut();
            assert_eq!(device_activate(watched.as_raw().cast(), &CLIENT, 0, std::ptr::null_mut(), &mut client), OK);
            assert_ne!(client as usize, theirs as usize, "the spatial sound is wrapped");
            assert_eq!(holds(), 3);
            // Anything else is Windows' own.
            let mut other = std::ptr::null_mut();
            assert_eq!(device_activate(watched.as_raw().cast(), &OBJECT, 0, std::ptr::null_mut(), &mut other), OK);
            assert_eq!(other as usize, theirs as usize);
            fake_let_go(theirs);
            assert_eq!(client_let_go(client.cast()), 0);
            assert_eq!(holds(), 2);
            drop(watched);
            assert_eq!(holds(), 1);
            assert!(Watched::new(std::ptr::null_mut(), "").as_raw().is_null());
        }
    }
}
