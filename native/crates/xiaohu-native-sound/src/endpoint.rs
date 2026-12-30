//! The output the engine plays through, when the one Windows names will not do.
//!
//! The engine plays through Windows' spatial sound and asks the default output for it, no other. Some outputs have none (those that programs of
//! headsets put in the place of the real ones, for example), and the game would stay silent. The engine's own function goes first here, as always;
//! only when it fails are other ways tried, each through that same function: the same output with the engine's switch for plain stereo, then every
//! other output there is, the likeliest first.
//!
//! When it begins the engine asks once. When it has lost an output later (one was unplugged, or Windows names another), a thread of its own asks
//! ten times a second until something works. An output that was just plugged in may need a moment, and must not lose the game's sound to another
//! one for that: so then it is tried alone for a second, and what is wrong is said once and not each time.
//!
//! Its thread begins to ask when Windows reports a change of outputs or when a stream breaks off, and there is neither if none was ever begun, or if
//! another program had the right output for itself and gives it back. So somebody here tells the engine then ([`watch`]).
//!
//! `XIAOHU_NATIVE_SOUND_BACK=1` (off by itself) closes two more gaps of that kind. An output that has no spatial sound for a moment, or refuses the engine
//! although it is nobody's, was left for another one and never taken again: it is looked at too, and taken once it can be. And the engine passes over what
//! Windows reports while it is beginning an output, so it may play on one that is not the usual one any more: two seconds after each beginning that is
//! compared, once.
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE_ACTIVE, IAudioClient, IDeviceTopology, IMMDevice, IMMDeviceEnumerator, ISpatialAudioClient, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantClear};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, STGM_READ};
use windows::Win32::System::Variant::{VT_LPWSTR, VT_UI4};
use windows::core::{GUID, HSTRING, Interface};

use crate::watched::Watched;
use crate::{backs, guard, lock, program};

/// The engine's function: its object, the output, whether that is worn on the head, whether it is another than before, its settings; whether it
/// worked ([`yes`]).
type Begin = unsafe extern "system" fn(*mut c_void, *mut c_void, u32, u32, *const c_void) -> u32;

/// Where it can be called once ours stands in its place.
pub static ENGINES: AtomicUsize = AtomicUsize::new(0);

/// The engine's yes or no is the lowest byte; the others are whatever was in the register.
fn yes(word: u32) -> bool {
    word & 0xFF != 0
}

/// Failures in a row. It begins as if there had been [`PATIENCE`] of them already, for at the start the engine asks only once.
static FAILED: AtomicU32 = AtomicU32::new(PATIENCE);
/// So many failures are the engine's own matter; after them others are tried, at the next one and then at every so many.
const PATIENCE: u32 = 10;
const EVERY: u32 = 20;

/// At a failure with so many `before` it: whether to try other outputs, and whether to say why.
fn others_too(before: u32) -> (bool, bool) {
    let more = before.checked_sub(PATIENCE);
    (more.is_some_and(|more| more.is_multiple_of(EVERY)), more == Some(0))
}

/// # Safety
/// The engine's arguments.
pub unsafe extern "system" fn begin(this: *mut c_void, output: *mut c_void, worn: u32, changed: u32, settings: *const c_void) -> u32 {
    match ENGINES.load(Acquire) {
        0 => 0,
        // SAFETY: the engine's function, whose place this one took, and its own arguments.
        engines => unsafe { begin_with(std::mem::transmute::<usize, Begin>(engines), this, output, worn, changed, settings) },
    }
}

/// # Safety
/// The engine's function and arguments.
unsafe fn begin_with(engines: Begin, this: *mut c_void, output: *mut c_void, worn: u32, changed: u32, settings: *const c_void) -> u32 {
    let begin = move |output: *mut c_void, worn| {
        // (Sets of six with two at the back, if the player asks for it. The engine keeps nothing of the output itself, only what it gets from it.)
        // SAFETY: the output is the engine's, or one of ours that outlives this.
        let turned = guard(None, || unsafe { IMMDevice::from_raw_borrowed(&output) }.and_then(backs::turned));
        let output = turned.as_ref().map_or(output, Interface::as_raw);
        // (Nothing, unless the player asks for it: then the engine gets Windows' own output.)
        // SAFETY: the output is the engine's, or one of ours that outlives this. The engine takes a hold on what it keeps.
        let watched = guard(None, || unsafe {
            Watched::asked_for(output, || IMMDevice::from_raw_borrowed(&output).map_or_else(String::new, |output| look_at(output).0.name().to_owned()))
        });
        // SAFETY: by contract; only the output and how it is worn may be others.
        unsafe { engines(this, watched.as_ref().map_or(output, Watched::as_raw), worn, changed, settings) }
    };
    // SAFETY: the output is the engine's as long as it is in here.
    let named = unsafe { IMMDevice::from_raw_borrowed(&output) };
    guard((), || rich_again(named));
    let there = guard(None, || named.and_then(speakers));
    if let Some(answer) = guard(None, || off_the_pad(named, worn, &begin)) {
        return answer;
    }
    let worn = heard(worn, there);
    let mut answer = begin(output, worn);
    if yes(answer) {
        let often = lock(&OFTEN).begins(Instant::now());
        if often == Often::MANY {
            tracing::warn!(
                "sound: the output Windows names takes no sound (asleep, switched off, or a program's?): the engine has begun it {often} times in a row and goes on trying, which is not said any more"
            );
        } else if often < Often::MANY {
            tracing::info!("sound: plays on the output Windows names (worn on the head: {}, another than before: {})", yes(worn), yes(changed));
        }
        if let Some(named) = named.filter(|_| often < Often::MANY) {
            guard((), || {
                let (output, _) = look_at(named);
                tracing::info!("sound: {} (form {:?}, {} spatial formats): {}", output.name(), output.form, output.formats, layout(there, program::layout()));
            });
        }
        became(this, Now::Plays, named);
    } else if let (true, say) = others_too(FAILED.fetch_add(1, Relaxed)) {
        answer = guard(0, || {
            let (answer, now) = elsewhere(named, worn, program::stereo_switch(), &begin, say);
            became(this, now, named);
            answer
        });
    }
    if yes(answer) {
        FAILED.store(0, Relaxed);
    }
    answer
}

/// How often in a row an output was begun, each time soon after the last. The engine waits a tenth of a second for an output to ask for sound; one that does not
/// (a headset that is asleep) it begins anew, for as long as that lasts.
struct Often {
    last: Option<Instant>,
    times: u32,
}

static OFTEN: Mutex<Often> = Mutex::new(Often { last: None, times: 0 });

impl Often {
    /// So many are no change of outputs any more.
    const MANY: u32 = 8;

    fn begins(&mut self, now: Instant) -> u32 {
        let soon = self.last.replace(now).is_some_and(|last| now.saturating_duration_since(last) < Duration::from_secs(2));
        self.times = if soon { self.times.saturating_add(1) } else { 1 };
        self.times
    }
}

// ---- Who tells the engine that it could begin again --------------------------------------------------------------------------------------

/// What came of the last try.
#[derive(Clone, Debug, PartialEq)]
enum Now {
    Plays,
    /// No output would.
    Silent,
    /// It plays on another one, for somebody has the one Windows names for himself: this one. (Or, with [`goes_back`], for that one had no spatial sound.)
    Elsewhere(String),
    /// The same, but this one was nobody's and has spatial sound, and refused all the same. (Only with [`goes_back`].)
    Refused(String),
}

/// After so many looks one that refused is tried again: each try in vain is a second without sound.
const REFUSED_FOR: u32 = 15;

/// `XIAOHU_NATIVE_SOUND_BACK`
fn goes_back() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_SOUND_BACK"))
}

struct Watch {
    /// The engine's object of the last try.
    object: usize,
    now: Now,
    /// The output Windows named at that try, until it was compared with the one it names a little later; `None` without [`goes_back`].
    named: Option<String>,
    /// How many tries there were.
    tries: u64,
    /// There is somebody who watches.
    watched: bool,
}

impl Watch {
    /// All is as it should be, and there is nothing to compare.
    fn rests(&self) -> bool {
        self.now == Now::Plays && self.named.is_none()
    }
}

static WATCH: Mutex<Watch> = Mutex::new(Watch { object: 0, now: Now::Plays, named: None, tries: 0, watched: false });
static BECAME: Condvar = Condvar::new();
/// The outputs are looked at so often while something is not as it should be.
const LOOKS: Duration = Duration::from_secs(2);

/// How often the engine was told to go back to the right output although it could not begin there: once too often, and it stays where it is. There is a
/// gap in the sound each time.
#[derive(Default)]
struct Back {
    last: Option<Instant>,
    in_vain: u32,
}

impl Back {
    fn may(&mut self, now: Instant) -> bool {
        const TRIES: u32 = 3;
        // (Somebody took the output again much later: that is another matter.)
        if self.last.take().is_some_and(|last| now.duration_since(last) < Duration::from_secs(60)) {
            self.in_vain += 1;
        } else if self.in_vain < TRIES {
            self.in_vain = 0;
        }
        self.in_vain < TRIES
    }
}

/// Whether an output that could not be had is looked at again, at the `looks`th look since. One that had no spatial sound may never have any (`slower`):
/// after a minute it is asked four times a minute.
fn due(looks: u32, slower: bool) -> bool {
    !slower || looks <= 30 || looks.is_multiple_of(8)
}

/// Whether Windows names another output now than the one it named when the engine began. (None at all is no reason to begin anew.)
fn moved(begun: &str, now: Option<&str>) -> bool {
    now.is_some_and(|now| !now.eq_ignore_ascii_case(begun))
}

fn became(this: *mut c_void, now: Now, named: Option<&IMMDevice>) {
    let named = named.filter(|_| goes_back()).and_then(id_of);
    let mut watch = lock(&WATCH);
    (watch.object, watch.now, watch.named) = (this as usize, now, named);
    watch.tries += 1;
    if !watch.rests() && !watch.watched {
        watch.watched = std::thread::Builder::new().name("sound: outputs".into()).spawn(|| guard((), self::watch)).is_ok();
    }
    drop(watch);
    BECAME.notify_one();
}

/// Tells the engine to begin anew: every so often while it is silent, and as soon as it can have the output Windows names when it plays on another.
fn watch() {
    // SAFETY: this thread has not used COM yet.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut back = Back::default();
    let (mut seen, mut looks) = (0, 0u32);
    loop {
        let (object, now, named, tries) = {
            let mut watch = lock(&WATCH);
            while watch.rests() {
                watch = BECAME.wait(watch).unwrap_or_else(|e| e.into_inner());
            }
            (watch.object, watch.now.clone(), watch.named.clone(), watch.tries)
        };
        if tries != seen {
            (seen, looks) = (tries, 0);
        }
        std::thread::sleep(LOOKS);
        looks = looks.saturating_add(1);
        let another = named.as_deref().is_some_and(|named| moved(named, usual().as_deref()));
        let tells = another
            || match &now {
                Now::Plays => false,
                Now::Silent => true,
                Now::Elsewhere(id) | Now::Refused(id) => {
                    let due = if matches!(now, Now::Refused(_)) { looks == REFUSED_FOR } else { due(looks, goes_back()) };
                    due && by_id(id).is_some_and(|output| has_formats(&output) && lets_others(&output)) && back.may(Instant::now())
                }
            };
        let mut watch = lock(&WATCH);
        if watch.now != now || (goes_back() && watch.tries != tries) {
            continue;
        }
        // (That is compared once.)
        watch.named = None;
        if !tells {
            continue;
        }
        if another {
            watch.now = Now::Plays;
            tracing::info!("sound: Windows names another output than when the engine began: it begins anew there");
        } else if matches!(now, Now::Elsewhere(_) | Now::Refused(_)) {
            back.last = Some(Instant::now());
            // (What the engine begins next says how it is then.)
            watch.now = Now::Plays;
            tracing::info!("sound: the output Windows names is free again");
        }
        drop(watch);
        program::outputs_changed(object);
    }
}

/// How many loudspeakers Windows mixes for on an output.
fn speakers(output: &IMMDevice) -> Option<u16> {
    // SAFETY: Windows' interfaces; the format is Windows' own and is freed.
    unsafe {
        let format = output.Activate::<IAudioClient>(CLSCTX_ALL, None).ok()?.GetMixFormat().ok()?;
        let channels = format.read_unaligned().nChannels;
        CoTaskMemFree(Some(format.cast()));
        Some(channels)
    }
}

/// Whether the engine is to take an output as worn on the head. Some sound cards say they are headphones and have six loudspeakers; the engine would
/// give those two channels. Nobody wears six: what Windows mixes 5.1 for gets 5.1.
fn heard(worn: u32, speakers: Option<u16>) -> u32 {
    if speakers == Some(6) { 0 } else { worn }
}

/// What Windows mixes for and what the engine made of it: a player with more than two loudspeakers sees here which of the two left some out. (The
/// engine asks the same question, and has a layout for two, for six, and for eight and more; on the head it takes two or eight.)
fn layout(speakers: Option<u16>, engines: u32) -> String {
    let speakers = speakers.map_or("an unknown number of".to_owned(), |n| n.to_string());
    let engines = match engines {
        0 => "stereo".to_owned(),
        3 => "5.1".to_owned(),
        10 => "7.1 or more".to_owned(),
        other => format!("number {other}"),
    };
    format!("Windows mixes for {speakers} channels on it, the engine's layout is {engines}")
}

fn by_id(id: &str) -> Option<IMMDevice> {
    // SAFETY: Windows' interface for it, on a thread that has begun COM.
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        all.GetDevice(&HSTRING::from(id)).ok()
    }
}

/// The output Windows names now, as the engine asks for it.
fn usual() -> Option<String> {
    // SAFETY: Windows' interface for it, on a thread that has begun COM.
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        id_of(&all.GetDefaultAudioEndpoint(eRender, eConsole).ok()?)
    }
}

/// Whether an output has spatial sound, where that is asked at all ([`goes_back`]).
fn has_formats(output: &IMMDevice) -> bool {
    !goes_back() || look_at(output).0.formats > 0
}

/// Whether an output plays what several programs give it. It does not while one of them has it for itself, nor while it is not quite there yet.
fn lets_others(output: &IMMDevice) -> bool {
    // SAFETY: Windows' interfaces; the format is Windows' own and is freed. Nothing is played: the stream goes before it began.
    unsafe {
        let Ok(client) = output.Activate::<IAudioClient>(CLSCTX_ALL, None) else { return false };
        let Ok(format) = client.GetMixFormat() else { return false };
        let begun = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 0, 0, format, None);
        CoTaskMemFree(Some(format.cast()));
        begun.is_ok()
    }
}

/// The output for which the switch for plain stereo is on, if that was done here: another one may have the rich formats.
static STEREO: Mutex<Option<Option<String>>> = Mutex::new(None);

fn rich_again(named: Option<&IMMDevice>) {
    let mut stereo = lock(&STEREO);
    if stereo.as_ref().is_some_and(|only| named.is_none_or(|named| id_of(named) != *only)) {
        *stereo = None;
        // SAFETY: the engine's switch, which was off before it was set here.
        unsafe { program::stereo_switch().write_volatile(0) };
    }
}

fn stereo_for(output: &Output) {
    *lock(&STEREO) = Some(output.id.clone());
}

/// A DualSense on a cable is a sound output with four channels, two of which are the motors in its grips, and Windows may make it the usual one when it is
/// plugged in: then the game is heard by the hands. That is said once. `XIAOHU_NATIVE_SOUND_NOT_ON_PAD=1` (off by itself, for somebody may have headphones in the
/// controller's jack) begins on another output in its place; `None` if it is no controller, or there is no other.
fn off_the_pad(named: Option<&IMMDevice>, worn: u32, begin: &dyn Fn(*mut c_void, u32) -> u32) -> Option<u32> {
    named.filter(|named| is_pad(behind(named).as_deref(), look_at(named).0.name()))?;
    once!(
        warn,
        "sound: Windows' usual output is a DualSense, so its grips shake with the game's sound and the loudspeakers are silent: choose another output in Windows' sound settings, unless headphones are plugged into the controller"
    );
    if !xiaohu_native_core::switch::on("XIAOHU_NATIVE_SOUND_NOT_ON_PAD") {
        return None;
    }
    let (answer, _) = elsewhere(None, worn, program::stereo_switch(), begin, false);
    yes(answer).then(|| {
        FAILED.store(0, Relaxed);
        // (It is where it is to be, until Windows reports another.)
        lock(&WATCH).now = Now::Plays;
        answer
    })
}

/// What an output says of itself.
#[derive(Clone, Debug, Default, PartialEq)]
struct Output {
    id: Option<String>,
    name: Option<String>,
    /// Windows' `EndpointFormFactor`.
    form: Option<u32>,
    /// How many formats of spatial sound it has.
    formats: u32,
    /// It is a DualSense's: its speaker, and the motors in its grips. (Only asked where another output is looked for.)
    pad: bool,
}

impl Output {
    fn name(&self) -> &str {
        self.name.as_deref().unwrap_or("an output without a name")
    }

    /// Which are tried first: headphones and headsets, then loudspeakers, then the other real ones, then all of which one cannot tell.
    fn rank(&self) -> u8 {
        match self.form {
            Some(3 | 5) => 0,
            Some(1) => 1,
            Some(2 | 6..=9) => 2,
            _ => 3,
        }
    }

    /// Whether it is worn on the head; `otherwise` where one cannot tell.
    fn worn(&self, otherwise: u32) -> u32 {
        match self.form {
            Some(3 | 5) => 1,
            Some(1 | 2 | 7..=9) => 0,
            _ => otherwise,
        }
    }
}

/// The outputs that may do instead of `failed`, the likeliest first. Never a controller, which would shake with the game's sound.
fn in_order(outputs: &[Output], failed: Option<&str>) -> Vec<usize> {
    let same = |id: &Option<String>| id.as_deref().zip(failed).is_some_and(|(id, failed)| id.eq_ignore_ascii_case(failed));
    let mut order: Vec<usize> = (0..outputs.len()).filter(|&at| outputs[at].formats > 0 && !outputs[at].pad && !same(&outputs[at].id)).collect();
    order.sort_by_key(|&at| (outputs[at].rank(), std::cmp::Reverse(outputs[at].formats)));
    order
}

/// Tries `begin` with the engine's switch for plain stereo on. It stays on if that worked; if it was on already there is nothing new to try.
///
/// # Safety
/// `switch` is null or the engine's.
unsafe fn in_stereo(switch: *mut u8, begin: impl FnOnce() -> u32) -> u32 {
    // SAFETY: by contract.
    unsafe {
        if switch.is_null() || switch.read_volatile() != 0 {
            return 0;
        }
        switch.write_volatile(1);
        let answer = begin();
        if !yes(answer) {
            switch.write_volatile(0);
        }
        answer
    }
}

fn elsewhere(named: Option<&IMMDevice>, worn: u32, switch: *mut u8, begin: &dyn Fn(*mut c_void, u32) -> u32, say: bool) -> (u32, Now) {
    let (mut failed, mut bare) = (None, false);
    if let Some(named) = named {
        let (output, why) = look_at(named);
        bare = goes_back() && output.formats == 0;
        if say {
            let why = why.map_or("although it has formats for it".into(), |e| format!("({e})"));
            tracing::warn!("sound: no spatial sound on the output Windows names, {} (form {:?}) {why}", output.name(), output.form);
        }
        if output.formats > 0 {
            // SAFETY: the engine's switch.
            let answer = unsafe { in_stereo(switch, || begin(named.as_raw(), worn)) };
            if yes(answer) {
                tracing::info!("sound: plays on {} in stereo", output.name());
                stereo_for(&output);
                return (answer, Now::Plays);
            }
        }
        failed = output.id;
    }
    let devices = match outputs() {
        Ok(devices) => devices,
        Err(e) => {
            if say {
                tracing::warn!("sound: Windows does not tell which other outputs there are: {e}");
            }
            return (0, Now::Silent);
        }
    };
    let told = |device: &IMMDevice| {
        let output = look_at(device).0;
        Output { pad: is_pad(behind(device).as_deref(), output.name()), ..output }
    };
    let outputs: Vec<Output> = devices.iter().map(told).collect();
    for at in in_order(&outputs, failed.as_deref()) {
        let (output, raw) = (&outputs[at], devices[at].as_raw());
        let worn = output.worn(worn);
        let mut answer = begin(raw, worn);
        if !yes(answer) {
            // SAFETY: the engine's switch.
            answer = unsafe { in_stereo(switch, || begin(raw, worn)) };
            if yes(answer) {
                stereo_for(output);
            }
        }
        if yes(answer) {
            tracing::info!("sound: plays on {} instead (form {:?}, worn on the head: {})", output.name(), output.form, yes(worn));
            // (Only what is in the way of the right one can go.)
            let now = match failed {
                Some(right) if bare || named.is_some_and(|named| !lets_others(named)) => Now::Elsewhere(right),
                Some(right) if goes_back() => Now::Refused(right),
                _ => Now::Plays,
            };
            return (answer, now);
        }
    }
    if say {
        tracing::error!("sound: none of {} outputs has spatial sound: the game is silent until one has", outputs.len());
    }
    (0, Now::Silent)
}

/// The outputs that are there.
fn outputs() -> windows::core::Result<Vec<IMMDevice>> {
    // SAFETY: Windows' interface for it; the engine has begun COM on this thread, since it came with an output.
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let there = all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        Ok((0..there.GetCount()?).filter_map(|at| there.Item(at).ok()).collect())
    }
}

pub(crate) fn id_of(output: &IMMDevice) -> Option<String> {
    // SAFETY: Windows' interface; what it allocated is freed.
    unsafe {
        let id = output.GetId().ok()?;
        let text = id.to_string().ok();
        CoTaskMemFree(Some(id.0.cast()));
        text
    }
}

const NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
const FORM: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e), pid: 0 };

/// Whether an output is a DualSense's or a DualSense Edge's: by the USB device behind it, and by its name only where Windows tells none.
fn is_pad(behind: Option<&str>, name: &str) -> bool {
    match behind.map(str::to_ascii_lowercase) {
        Some(path) if path.contains("vid_") => path.contains("vid_054c") && ["pid_0ce6", "pid_0df2"].iter().any(|pad| path.contains(pad)),
        _ => name.contains("DualSense"),
    }
}

/// The path of the device behind an output, where Windows says.
fn behind(device: &IMMDevice) -> Option<String> {
    // SAFETY: Windows' interfaces; the text is freed.
    unsafe {
        let topology = device.Activate::<IDeviceTopology>(CLSCTX_ALL, None).ok()?;
        let path = topology.GetConnector(0).ok()?.GetDeviceIdConnectedTo().ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        text
    }
}

/// What the output says, and why it has no format of spatial sound if it has none.
fn look_at(device: &IMMDevice) -> (Output, Option<windows::core::Error>) {
    let mut output = Output { id: id_of(device), ..Output::default() };
    // SAFETY: Windows' interfaces; what it allocated is freed, and a value is read as what it says it is.
    unsafe {
        if let Ok(store) = device.OpenPropertyStore(STGM_READ) {
            let read = |key: &PROPERTYKEY, take: &mut dyn FnMut(&PROPVARIANT)| {
                if let Ok(mut value) = store.GetValue(key) {
                    take(&value);
                    let _ = PropVariantClear(&mut value);
                }
            };
            read(&NAME, &mut |value| {
                let value = &value.Anonymous.Anonymous;
                if value.vt == VT_LPWSTR && !value.Anonymous.pwszVal.is_null() {
                    output.name = value.Anonymous.pwszVal.to_string().ok();
                }
            });
            read(&FORM, &mut |value| {
                let value = &value.Anonymous.Anonymous;
                if value.vt == VT_UI4 {
                    output.form = Some(value.Anonymous.ulVal);
                }
            });
        }
        let formats = device
            .Activate::<ISpatialAudioClient>(CLSCTX_ALL, None)
            .and_then(|client| client.GetSupportedAudioObjectFormatEnumerator())
            .and_then(|formats| formats.GetCount());
        match formats {
            Ok(formats) => output.formats = formats,
            Err(e) => return (output, Some(e)),
        }
    }
    (output, None)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn output(id: &str, form: Option<u32>, formats: u32) -> Output {
        Output { id: Some(id.into()), name: None, form, formats, pad: false }
    }

    #[test]
    fn the_likeliest_output_comes_first_and_the_failed_one_not_again() {
        let outputs = [
            output("virtual", None, 9),
            output("screen", Some(9), 4),
            output("{FAILED}", Some(3), 9),
            output("loud", Some(1), 1),
            output("mute", Some(3), 0),
            output("loud too", Some(1), 5),
            output("ears", Some(5), 1),
            output("ears too", Some(3), 1),
        ];
        assert_eq!(in_order(&outputs, Some("{failed}")), [6, 7, 5, 3, 1, 0]);
        // Without a name to go by, none can be left out.
        assert_eq!(in_order(&outputs, None)[0], 2);
        assert!(in_order(&[], None).is_empty());
    }

    #[test]
    fn the_games_sound_never_goes_to_a_controller_by_itself() {
        let pad = Output { pad: true, ..output("pad", Some(1), 9) };
        assert_eq!(in_order(&[pad.clone(), output("loud", Some(1), 1)], None), [1]);
        assert!(in_order(&[pad], None).is_empty());
        let usb = |ids: &str| format!(r"{{2}}.\\?\usb#{ids}&mi_00#7&1&0&0000#{{6994ad04-93ef-11d0-a3cc-00a0c9223196}}\global/00010001");
        for (ids, wanted) in [("VID_054C&PID_0CE6", true), ("vid_054c&pid_0df2", true), ("vid_054c&pid_0d58", false), ("vid_1532&pid_0ce6", false)] {
            assert_eq!(is_pad(Some(&usb(ids)), "a name of the player's own"), wanted, "{ids}");
        }
        assert!(is_pad(None, "Speakers (DualSense Wireless Controller)") && !is_pad(None, "Speakers (Realtek(R) Audio)"));
    }

    #[test]
    fn what_is_no_controller_is_left_where_it_is() {
        assert_eq!(off_the_pad(None, 0, &|_, _| panic!("nothing is begun")), None);
    }

    #[test]
    fn an_output_that_only_seems_to_be_free_is_not_gone_back_to_for_ever() {
        let (mut back, began) = (Back::default(), Instant::now());
        let mut may = |after: u64| {
            let may = back.may(began + Duration::from_secs(after));
            if may {
                back.last = Some(began + Duration::from_secs(after));
            }
            may
        };
        // Somebody has it now and then: each time it is given back, the sound goes back too.
        assert!((0..20).all(|n| may(n * 600)));
        // It is free, and yet the engine cannot begin there.
        assert_eq!([20_000, 20_005, 20_010, 20_015, 20_020, 30_000].map(may), [true, true, true, false, false, false]);
    }

    #[test]
    fn nobody_watches_what_plays_unless_there_is_something_to_compare() {
        let watch = |now, named: Option<&str>| Watch { object: 1, now, named: named.map(Into::into), tries: 1, watched: false };
        assert!(watch(Now::Plays, None).rests());
        assert!(!watch(Now::Plays, Some("ears")).rests());
        for now in [Now::Silent, Now::Elsewhere("ears".into()), Now::Refused("ears".into())] {
            assert!(!watch(now, None).rests());
        }
        assert!(!goes_back(), "off by itself");
    }

    #[test]
    fn the_engine_begins_anew_only_if_windows_names_another_output_by_now() {
        assert!(moved("{ears}", Some("{loud}")));
        assert!(!moved("{ears}", Some("{EARS}")) && !moved("{ears}", None));
    }

    #[test]
    fn an_output_without_spatial_sound_is_asked_less_often_after_a_minute() {
        let of = |slower| (1..=60).filter(|&looks| due(looks, slower)).count();
        assert_eq!((of(false), of(true)), (60, 30 + 4));
        assert!(due(1, true) && due(30, true) && !due(31, true) && due(32, true));
    }

    /// (Nothing is heard of it.)
    #[test]
    #[ignore = "asks this PC's outputs"]
    fn an_output_nobody_has_for_himself_lets_others() {
        // SAFETY: this thread has not used COM yet.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
        for device in outputs().unwrap() {
            let (output, why) = look_at(&device);
            println!("{}: form {:?}, {} formats {why:?}; lets others: {}", output.name(), output.form, output.formats, lets_others(&device));
            assert_eq!(by_id(output.id.as_deref().unwrap()).and_then(|same| id_of(&same)), output.id);
        }
        assert!(by_id("{no such output}").is_none());
    }

    #[test]
    fn an_output_that_is_begun_again_and_again_is_told_from_one_that_changes() {
        let (mut often, begun) = (Often { last: None, times: 0 }, Instant::now());
        let mut at = |ms: u64| often.begins(begun + Duration::from_millis(ms));
        // At the start, when the layout is known, and when a headset is plugged in.
        assert_eq!([0, 6_000, 60_000, 60_400].map(&mut at), [1, 1, 1, 2]);
        // Asleep: every third of a second.
        assert_eq!((0..20).map(|n| at(100_000 + n * 300)).filter(|&times| times == Often::MANY).count(), 1);
        assert_eq!(at(200_000), 1);
    }

    #[test]
    fn what_is_worn_on_the_head_is_told_from_what_is_not() {
        let worn = |form, otherwise| output("", form, 1).worn(otherwise);
        assert_eq!([worn(Some(3), 0), worn(Some(5), 0), worn(Some(1), 1), worn(Some(9), 1)], [1, 1, 0, 0]);
        assert_eq!([worn(None, 1), worn(None, 0), worn(Some(10), 1), worn(Some(6), 1)], [1, 0, 1, 1]);
    }

    #[test]
    fn the_stereo_switch_stays_on_only_where_it_helped() {
        let mut switch = 0;
        let place = &raw mut switch;
        // SAFETY: the test's own switch, or none.
        unsafe {
            assert_eq!(in_stereo(place, || u32::from(place.read()) * 0x100), 0x100);
            assert_eq!(place.read(), 0, "an answer whose lowest byte is 0 is a failure");
            assert_eq!(in_stereo(place, || 0x101), 0x101);
            assert_eq!(place.read(), 1);
            assert_eq!(in_stereo(place, || panic!("it was on already")), 0);
            assert_eq!(in_stereo(std::ptr::null_mut(), || panic!("there is none")), 0);
        }
    }

    #[test]
    fn others_are_tried_at_the_start_or_when_the_right_one_had_its_time_and_why_is_said_once() {
        let of = |from: u32, what: fn((bool, bool)) -> bool| (from..60).filter(|&before| what(others_too(before))).collect::<Vec<_>>();
        assert_eq!((of(PATIENCE, |it| it.0), of(PATIENCE, |it| it.1)), (vec![10, 30, 50], vec![10]));
        assert_eq!((of(0, |it| it.0), of(0, |it| it.1)), (vec![10, 30, 50], vec![10]));
    }

    #[test]
    fn six_loudspeakers_are_no_headphones() {
        assert_eq!([heard(1, Some(6)), heard(0, Some(6)), heard(1, Some(2)), heard(1, Some(8)), heard(1, None), heard(0, Some(2))], [0, 0, 1, 1, 1, 0]);
    }

    #[test]
    fn the_log_says_how_many_loudspeakers_there_are_and_what_the_engine_made_of_it() {
        assert_eq!(layout(Some(6), 0), "Windows mixes for 6 channels on it, the engine's layout is stereo");
        assert_eq!(layout(Some(6), 3), "Windows mixes for 6 channels on it, the engine's layout is 5.1");
        assert_eq!(layout(None, 12), "Windows mixes for an unknown number of channels on it, the engine's layout is number 12");
    }

    /// The usual output of this PC, if there is one: only asked.
    #[test]
    fn an_output_says_how_many_loudspeakers_it_has() {
        // SAFETY: Windows' interfaces, on this test's own thread.
        let named = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Ok(all) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return };
            let Ok(named) = all.GetDefaultAudioEndpoint(eRender, windows::Win32::Media::Audio::eConsole) else { return };
            named
        };
        let there = speakers(&named);
        println!("speakers: {there:?}");
        assert!(there.is_none_or(|n| (1..=32).contains(&n)));
    }

    #[test]
    fn an_output_that_works_is_begun_once_and_left_alone_and_one_that_was_lost_is_given_time() {
        thread_local!(static CALLS: Cell<usize> = const { Cell::new(0) });
        unsafe extern "system" fn engines(this: *mut c_void, output: *mut c_void, worn: u32, changed: u32, settings: *const c_void) -> u32 {
            CALLS.set(CALLS.get() + 1);
            if (this as usize, output as usize, worn, changed, settings as usize) == (1, 0, 1, 2, 3) { 0x101 } else { 0 }
        }
        // SAFETY: the test's function looks at nothing.
        let begin = |worn| unsafe { begin_with(engines, std::ptr::dangling_mut(), std::ptr::null_mut(), worn, 2, 3 as *const c_void) };
        assert_eq!(FAILED.load(Relaxed), PATIENCE);
        assert_eq!((begin(1), CALLS.get()), (0x101, 1));
        for _ in 0..PATIENCE {
            assert_eq!(begin(0), 0);
        }
        assert_eq!((CALLS.get(), FAILED.load(Relaxed)), (1 + PATIENCE as usize, PATIENCE));
        assert_eq!((begin(1), FAILED.load(Relaxed)), (0x101, 0));
    }
}
