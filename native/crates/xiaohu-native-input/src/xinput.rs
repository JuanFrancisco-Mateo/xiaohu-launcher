//! Xbox pads, and every other that Windows shows as one (XInput).
//!
//! Windows lets one thread at a time into this library, whichever pad it asks for. An answer about an empty place takes 0.1 ms as a rule
//! and now and then tens of milliseconds. The game's thread therefore never waits for one: it asks in the frame about the pads that are
//! there, and while another thread of ours is inside, the pads read as they did a frame ago. A thread of its own looks for new pads.
//!
//! The library is Windows' own, by its whole path. Named in the program's imports, or loaded by its name alone, a file `xinput1_4.dll` beside the program
//! would come in its place: Windows looks there first, and before anything of ours could say no. A wrapper for pads (x360ce 3 and its like) that a player
//! put there is taken all the same, but looked at first; `XIAOHU_NATIVE_XINPUT_BESIDE=0`: not ([`beside`]).

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{ERROR_DEVICE_NOT_CONNECTED, ERROR_SUCCESS};
use windows_sys::Win32::UI::Input::XboxController::{
    XINPUT_GAMEPAD, XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_BACK, XINPUT_GAMEPAD_DPAD_DOWN, XINPUT_GAMEPAD_DPAD_LEFT,
    XINPUT_GAMEPAD_DPAD_RIGHT, XINPUT_GAMEPAD_DPAD_UP, XINPUT_GAMEPAD_LEFT_SHOULDER, XINPUT_GAMEPAD_LEFT_THUMB,
    XINPUT_GAMEPAD_RIGHT_SHOULDER, XINPUT_GAMEPAD_RIGHT_THUMB, XINPUT_GAMEPAD_START, XINPUT_GAMEPAD_X, XINPUT_GAMEPAD_Y, XINPUT_STATE,
    XINPUT_CAPABILITIES, XINPUT_VIBRATION,
};
use windows_sys::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

use crate::feedback::Motors;
use crate::pad::{
    A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PADS, PadState, RIGHT, RIGHT_SHOULDER, RIGHT_STICK, UP, VIEW, X, Y,
};

/// One empty place is asked about this often, so each once a second.
const EMPTY_PLACE: Duration = Duration::from_millis(250);

/// Whoever calls the library holds this.
static LIBRARY: Mutex<()> = Mutex::new(());
/// A pad was in the place when it was last asked about.
static CONNECTED: [AtomicBool; PADS] = [const { AtomicBool::new(false) }; PADS];
/// It says it is a real pad ([`crate::joined::is_its_own`]).
static OWN: [AtomicBool; PADS] = [const { AtomicBool::new(false) }; PADS];
/// Another thread has been in the library for so long (a pad that is going): what a pad read before that is not held any more.
const STUCK: Duration = Duration::from_millis(250);

const BUTTONS: [(u16, u32); 14] = [
    (XINPUT_GAMEPAD_START, MENU),
    (XINPUT_GAMEPAD_BACK, VIEW),
    (XINPUT_GAMEPAD_A, A),
    (XINPUT_GAMEPAD_B, B),
    (XINPUT_GAMEPAD_X, X),
    (XINPUT_GAMEPAD_Y, Y),
    (XINPUT_GAMEPAD_DPAD_UP, UP),
    (XINPUT_GAMEPAD_DPAD_DOWN, DOWN),
    (XINPUT_GAMEPAD_DPAD_LEFT, LEFT),
    (XINPUT_GAMEPAD_DPAD_RIGHT, RIGHT),
    (XINPUT_GAMEPAD_LEFT_SHOULDER, LEFT_SHOULDER),
    (XINPUT_GAMEPAD_RIGHT_SHOULDER, RIGHT_SHOULDER),
    (XINPUT_GAMEPAD_LEFT_THUMB, LEFT_STICK),
    (XINPUT_GAMEPAD_RIGHT_THUMB, RIGHT_STICK),
];

/// Raw values, no dead zone: the game applies its own.
fn convert(pad: &XINPUT_GAMEPAD) -> PadState {
    let stick = |v: i16| (f32::from(v) / 32767.0).max(-1.0);
    PadState {
        buttons: BUTTONS
            .iter()
            .filter(|(host, _)| pad.wButtons & host != 0)
            .fold(0, |all, (_, bit)| all | bit),
        left_trigger: f32::from(pad.bLeftTrigger) / 255.0,
        right_trigger: f32::from(pad.bRightTrigger) / 255.0,
        left_x: stick(pad.sThumbLX),
        left_y: stick(pad.sThumbLY),
        right_x: stick(pad.sThumbRX),
        right_y: stick(pad.sThumbRY),
    }
}

#[repr(C)]
struct CapabilitiesEx {
    _known: XINPUT_CAPABILITIES,
    vendor: u16,
    product: u16,
    /// The version and what is not known, with room to spare.
    _rest: [u32; 8],
}

type GetState = unsafe extern "system" fn(u32, *mut XINPUT_STATE) -> u32;
type SetState = unsafe extern "system" fn(u32, *const XINPUT_VIBRATION) -> u32;
type Ids = unsafe extern "system" fn(u32, u32, u32, *mut CapabilitiesEx) -> u32;

/// What is asked of the library.
struct Windows {
    get: GetState,
    set: SetState,
    /// `XInputGetCapabilitiesEx`, the export 108, which has no name; not in every Windows.
    ids: Option<Ids>,
}

/// The library's whole path.
fn path() -> Option<Vec<u16>> {
    let mut path = [0u16; 260];
    // SAFETY: room for as many letters as are said.
    let n = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
    let folder = path.get(..n).filter(|folder| !folder.is_empty())?;
    Some(folder.iter().copied().chain("\\xinput1_4.dll".encode_utf16()).chain([0]).collect())
}

/// The `xinput1_4.dll` beside the program comes in place of Windows' own, as it did up to 4.1.2: who has one there put it there. `0`: Windows' own.
const BESIDE: &str = "XIAOHU_NATIVE_XINPUT_BESIDE";
/// A larger file is no wrapper for pads.
const LARGEST: u64 = 64 << 20;

/// Why a file of this name is not taken although it lies there. VISE's way into Classic is called the same and would start VISE here, past its
/// own switch.
fn refused(bytes: &[u8], cores_beside: bool) -> Option<&'static str> {
    const CORE: &[u8] = b"vise_core";
    let wide: Vec<u8> = CORE.iter().flat_map(|&letter| [letter, 0]).collect();
    let names = |what: &[u8]| bytes.windows(what.len()).any(|part| part.eq_ignore_ascii_case(what));
    if !bytes.starts_with(b"MZ") {
        Some("it is no library")
    } else if cores_beside || names(CORE) || names(&wide) {
        Some("it is VISE's, which has a switch of its own in F1 > Mods")
    } else {
        None
    }
}

/// Whether the library beside the program counts: yes where nobody says anything (`said`), else as the switch is (`on`).
fn counts(said: bool, on: bool) -> bool {
    !said || on
}

/// The library beside the program, if there is one and the player does not say no. Whatever is wrong with it is said, and Windows' own is taken.
fn beside() -> Option<Windows> {
    let said = std::env::var_os(BESIDE).is_some();
    let wanted = counts(said, said && xiaohu_native_core::switch::on(BESIDE));
    let file = std::env::current_exe().ok()?.with_file_name("xinput1_4.dll");
    match (std::fs::metadata(&file).ok().filter(std::fs::Metadata::is_file), wanted) {
        (None, true) if !said => return None,
        (None, false) => return None,
        (None, true) => {
            tracing::warn!("pads: {BESIDE} asks for an xinput1_4.dll beside the program, and there is none: Windows' own is used");
            return None;
        }
        (Some(_), false) => {
            tracing::info!("pads: an xinput1_4.dll lies beside the program and is not used, as {BESIDE}=0 asks: Windows' own is");
            return None;
        }
        (Some(about), true) if about.len() > LARGEST => {
            tracing::warn!("pads: the xinput1_4.dll beside the program is too large for one: Windows' own is used");
            return None;
        }
        (Some(_), true) => {}
    }
    let taken = std::fs::read(&file).map_err(|why| why.to_string()).and_then(|bytes| {
        match refused(&bytes, file.with_file_name("vise_core.dll").exists()) {
            Some(why) => Err(why.to_owned()),
            None => load_beside(&file),
        }
    });
    match taken {
        Ok(library) => {
            tracing::info!("pads: the xinput1_4.dll beside the program is used in place of Windows' own ({BESIDE}=0: not)");
            Some(library)
        }
        Err(why) => {
            tracing::warn!("pads: the xinput1_4.dll beside the program is not used: {why}; Windows' own is");
            None
        }
    }
}

fn load_beside(file: &Path) -> Result<Windows, String> {
    let path: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    let mut before = 0;
    // (Windows opens no window over a broken file. What the library itself needs comes from its folder or Windows', from nowhere else.)
    // SAFETY: this thread's own mode, put back below; and a whole path that ends in nought.
    let (module, why) = unsafe {
        let changed = SetThreadErrorMode(SEM_FAILCRITICALERRORS, &mut before) != 0;
        let module = LoadLibraryExW(path.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32);
        let why = std::io::Error::last_os_error();
        if changed {
            SetThreadErrorMode(before, std::ptr::null_mut());
        }
        (module, why)
    };
    if module.is_null() {
        return Err(why.to_string());
    }
    // SAFETY: a loaded library with names that end in nought, each with the signature Windows gives it.
    let both = unsafe {
        GetProcAddress(module, c"XInputGetState".as_ptr().cast()).zip(GetProcAddress(module, c"XInputSetState".as_ptr().cast())).map(|(get, set)| Windows {
            get: std::mem::transmute::<unsafe extern "system" fn() -> isize, GetState>(get),
            set: std::mem::transmute::<unsafe extern "system" fn() -> isize, SetState>(set),
            // (The number 108 may be something else there. Without it a pad counts as one that may stand for another, which is what a wrapper's is.)
            ids: None,
        })
    };
    both.ok_or_else(|| "it does not offer XInputGetState and XInputSetState".to_owned())
}

/// The library that is asked, the player's own choice first ([`beside`]), else Windows' own; loaded once and for good. `None` where Windows has none
/// either (one without its media parts): then there are no pads of this kind.
fn windows() -> Option<&'static Windows> {
    static WINDOWS: OnceLock<Option<Windows>> = OnceLock::new();
    let load = || {
        // SAFETY: a whole path that ends in nought, of a library of Windows'.
        let module = unsafe { LoadLibraryExW(path()?.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            tracing::warn!("pads: Windows' library for Xbox pads was not loaded: {}", std::io::Error::last_os_error());
            return None;
        }
        // SAFETY: a loaded library with names that end in nought, and a number in place of a name; each with the signature Windows gives it.
        unsafe {
            Some(Windows {
                get: std::mem::transmute::<unsafe extern "system" fn() -> isize, GetState>(GetProcAddress(module, c"XInputGetState".as_ptr().cast())?),
                set: std::mem::transmute::<unsafe extern "system" fn() -> isize, SetState>(GetProcAddress(module, c"XInputSetState".as_ptr().cast())?),
                ids: GetProcAddress(module, 108usize as *const u8).map(|ids| std::mem::transmute::<unsafe extern "system" fn() -> isize, Ids>(ids)),
            })
        }
    };
    WINDOWS.get_or_init(|| beside().or_else(load)).as_ref()
}

/// What the pad in a place reads; `None` without one.
fn ask(place: usize) -> Option<PadState> {
    let windows = windows()?;
    let mut state = XINPUT_STATE::default();
    // SAFETY: room for the state.
    (unsafe { (windows.get)(place as u32, &mut state) } == 0).then(|| convert(&state.Gamepad))
}

/// The maker's and the pad's number, where this Windows tells.
fn ids(place: usize) -> Option<(u16, u16)> {
    let ask = windows()?.ids?;
    // SAFETY: plain numbers, for which all zeros is a value.
    let mut told: CapabilitiesEx = unsafe { std::mem::zeroed() };
    // SAFETY: room for the answer and more; the first argument is always 1.
    (unsafe { ask(1, place as u32, 0, &mut told) } == 0).then_some((told.vendor, told.product))
}

fn look(place: usize) {
    let _library = LIBRARY.lock().unwrap_or_else(PoisonError::into_inner);
    let there = ask(place).is_some();
    if there {
        let ids = ids(place);
        let own = ids.is_some_and(|(vendor, product)| crate::joined::is_its_own(vendor, product));
        OWN[place].store(own, Relaxed);
        let told = ids.map_or_else(|| "not told".to_owned(), |(vendor, product)| format!("{vendor:04X}:{product:04X}"));
        tracing::info!(place, ids = %told, own, "pads: Windows has an Xbox pad");
    }
    CONNECTED[place].store(there, Relaxed);
}

/// Begins to look for pads, first in all places, then into one empty place at a time.
pub(crate) fn start() {
    // (Before SDL asks for a library of this name: it gets the one that is there.)
    let _ = windows();
    let looking = std::thread::Builder::new().name("input: new pads".into()).spawn(|| {
        (0..PADS).for_each(look);
        for place in (0..PADS).cycle() {
            std::thread::sleep(EMPTY_PLACE);
            if !CONNECTED[place].load(Relaxed) {
                look(place);
            }
        }
    });
    if let Err(why) = looking {
        tracing::warn!(%why, "Xbox pads: not looked for");
    }
}

/// The places with a pad.
pub(crate) fn there() -> [bool; PADS] {
    std::array::from_fn(|place| CONNECTED[place].load(Relaxed))
}

/// By place, whether the pad there says it is a real one.
pub(crate) fn their_own() -> [bool; PADS] {
    std::array::from_fn(|place| OWN[place].load(Relaxed))
}

/// Whether there is a pad.
pub(crate) fn connected() -> bool {
    CONNECTED.iter().any(|there| there.load(Relaxed))
}

/// What the pads read now; `last` is what this answered before. For the game's thread: it never waits here.
pub(crate) fn read(last: &mut [Option<PadState>; PADS]) {
    /// Since when another thread has been in there, frame after frame.
    static BUSY: Mutex<Option<Instant>> = Mutex::new(None);
    let mut busy = BUSY.lock().unwrap_or_else(PoisonError::into_inner);
    let _library = match LIBRARY.try_lock() {
        Ok(library) => library,
        Err(TryLockError::Poisoned(library)) => library.into_inner(),
        Err(TryLockError::WouldBlock) => {
            if busy.get_or_insert_with(Instant::now).elapsed() > STUCK {
                last.iter_mut().flatten().for_each(|pad| *pad = PadState::REST);
            }
            return;
        }
    };
    *busy = None;
    for (place, (pad, there)) in last.iter_mut().zip(&CONNECTED).enumerate() {
        *pad = if there.load(Relaxed) { ask(place) } else { None };
        if pad.is_none() {
            there.store(false, Relaxed);
        }
    }
}

/// Whether something is pressed on a pad this moment. (Nobody is waited for: while another thread asks, no.)
pub(crate) fn pressed() -> bool {
    let Ok(_library) = LIBRARY.try_lock() else { return false };
    (0..PADS).any(|place| CONNECTED[place].load(Relaxed) && ask(place).is_some_and(|pad| pad.pressed()))
}

/// Windows refused to turn a pad's motors (said once).
static REFUSED: AtomicBool = AtomicBool::new(false);

/// Turns the motors of the pad in a place, if there is one. This can take a while.
pub(crate) fn rumble(place: usize, motors: Motors) {
    let _library = LIBRARY.lock().unwrap_or_else(PoisonError::into_inner);
    if !CONNECTED[place].load(Relaxed) {
        return;
    }
    let Some(windows) = windows() else { return };
    let (low, high) = motors.speeds();
    let speeds = XINPUT_VIBRATION { wLeftMotorSpeed: low, wRightMotorSpeed: high };
    // SAFETY: a valid vibration.
    let error = unsafe { (windows.set)(place as u32, &speeds) };
    // (A pad that has just left is no fault.)
    if error != ERROR_SUCCESS && error != ERROR_DEVICE_NOT_CONNECTED && !REFUSED.swap(true, Relaxed) {
        tracing::warn!(place, error, "pads: Windows refused to turn the pad's motors (said once)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pad_is_told_in_the_games_terms() {
        let pad = XINPUT_GAMEPAD {
            wButtons: XINPUT_GAMEPAD_A | XINPUT_GAMEPAD_START | XINPUT_GAMEPAD_DPAD_LEFT | XINPUT_GAMEPAD_RIGHT_THUMB,
            bLeftTrigger: 255,
            bRightTrigger: 51,
            sThumbLX: i16::MIN,
            sThumbLY: i16::MAX,
            sThumbRX: 0,
            sThumbRY: -16384,
        };
        let told = convert(&pad);
        assert_eq!(told.buttons, A | MENU | LEFT | RIGHT_STICK);
        assert_eq!((told.left_trigger, told.right_trigger), (1.0, 0.2));
        assert_eq!((told.left_x, told.left_y, told.right_x), (-1.0, 1.0, 0.0));
        assert!((told.right_y + 0.5).abs() < 0.001);
        // Every button is one of the game's, and none is there twice.
        let all = BUTTONS.iter().fold(0, |all, (host, bit)| {
            assert_eq!((host.count_ones(), all & bit), (1, 0));
            all | bit
        });
        assert_eq!(all, 0x3FFF);
    }

    /// By itself it counts, as up to 4.1.2; the switch says no.
    #[test]
    fn a_library_beside_the_program_counts_until_somebody_says_no() {
        assert!(counts(false, false));
        assert!(counts(true, true));
        assert!(!counts(true, false));
    }

    /// What a wrapper is, and what only has its name.
    #[test]
    fn vises_file_is_not_taken_for_a_wrapper() {
        let wide: Vec<u8> = "..\\VISE_Core.dll".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(refused(b"MZ, some wrapper with XInputGetState", false), None);
        for (bytes, cores_beside) in [(&b"MZ vise_core.dll"[..], false), (&[&b"MZ"[..], &wide[..]].concat()[..], false), (&b"MZ, some wrapper"[..], true)] {
            assert!(refused(bytes, cores_beside).is_some_and(|why| why.contains("VISE")));
        }
        assert_eq!(refused(b"", false), Some("it is no library"));
        assert_eq!(refused(b"[Options]", false), Some("it is no library"));
    }

    /// A broken file is said to be one and is no fault of the game's; a library without pads is none for us.
    #[test]
    fn a_file_that_cannot_be_used_is_refused() {
        let file = std::env::temp_dir().join(format!("xiaohu-xinput-{}.dll", std::process::id()));
        std::fs::write(&file, b"MZ and no more").unwrap();
        let broken = load_beside(&file).err();
        std::fs::remove_file(&file).unwrap();
        assert!(broken.is_some());
        let windows = String::from_utf16(&path().unwrap()).unwrap();
        let version = Path::new(windows.trim_end_matches('\0')).with_file_name("version.dll");
        assert!(load_beside(&version).err().is_some_and(|why| why.contains("XInputGetState")));
    }

    /// The one in Windows' folder, whatever lies beside the program, and with all that is asked of it.
    #[test]
    fn the_library_is_windows_own() {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
        let whole = path().unwrap();
        assert!(String::from_utf16_lossy(&whole).to_ascii_lowercase().ends_with("\\system32\\xinput1_4.dll\0"));
        assert!(windows().is_some_and(|windows| windows.ids.is_some()));
        // Whoever asks by the name alone behind that gets this one.
        let name: Vec<u16> = "XInput1_4.dll".encode_utf16().chain([0]).collect();
        let mut there = [0u16; 260];
        // SAFETY: a name that ends in nought, and room for the answer.
        let n = unsafe { GetModuleFileNameW(GetModuleHandleW(name.as_ptr()), there.as_mut_ptr(), there.len() as u32) } as usize;
        assert!(String::from_utf16_lossy(&there[..n]).eq_ignore_ascii_case(String::from_utf16_lossy(&whole).trim_end_matches('\0')));
    }

    /// What a frame pays: nothing here for an empty place, and this for a pad that is there. An empty place is asked as often as the thread
    /// asks: for so long the game's thread does without the library.
    #[test]
    #[ignore = "measures this computer"]
    fn asking_about_a_place() {
        for place in 0..PADS {
            let mut there = false;
            let mut times: Vec<Duration> = (0..24)
                .map(|_| {
                    std::thread::sleep(if there { Duration::from_millis(16) } else { EMPTY_PLACE });
                    let begun = std::time::Instant::now();
                    there = ask(place).is_some();
                    begun.elapsed()
                })
                .collect();
            times.sort();
            println!("place {place}: a pad: {there}, {:?} as a rule, at worst {:?}", times[times.len() / 2], times[times.len() - 1]);
        }
    }
}
