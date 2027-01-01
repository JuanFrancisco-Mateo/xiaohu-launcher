//! The key for a screenshot, and the game's own camera for photos: the window's picture as a PNG file, where Xiaohu Native puts its own. (Folder, names and key are Xiaohu Native's: `xiaohu-native-hle`
//! `modules/display.rs`, GPL-3.0-or-later.)
//!
//! `XIAOHU_NATIVE_SCREENSHOT_DIR`: `xiaohu-native` (its folder `screenshots`), `pictures`, `captures`, or a folder; without it the setting `screenshot_folder` says it.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use windows::Win32::Foundation::{E_FAIL, S_OK};
use windows::core::HRESULT;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

use crate::panels;
use crate::render::pictures;

/// One of the key's is under way: until it is written there is no other. (The game's camera has as many as it takes: it would tell the player that a photo
/// failed.)
static UNDER_WAY: AtomicBool = AtomicBool::new(false);
/// The files that are to be: two photos of one second must not have one name.
static TO_BE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
const WAITS: Duration = Duration::from_secs(10);

fn folder() -> Option<PathBuf> {
    let of = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let set = std::env::var("XIAOHU_NATIVE_SCREENSHOT_DIR").ok().filter(|set| !set.trim().is_empty());
    folder_for(Some(set.as_deref().unwrap_or(crate::settings::screenshot_folder())), of("USERPROFILE"), xiaohu_native_core::config::home())
}

fn folder_for(set: Option<&str>, profile: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    match set.map(str::trim).unwrap_or_default() {
        "" | "xiaohu-native" => home.map(|home| home.join("screenshots")),
        "pictures" => profile.map(|own| own.join("Pictures").join("Xiaohu Native")),
        "captures" => profile.map(|own| own.join("Videos").join("Captures")),
        path => Some(PathBuf::from(path)),
    }
}

/// Where the player's pictures of this game are, those of its camera for photos and those of the phone: `Pictures\Grand Theft Auto VI`, as with Classic.
/// It need not be there yet.
pub(crate) fn players_folder() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Pictures, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    // SAFETY: a plain question; the text it gives ends with a nought and is given back.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None).ok()?;
        let pictures = <std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(path.as_wide());
        CoTaskMemFree(Some(path.0.cast()));
        (!pictures.is_empty()).then(|| PathBuf::from(pictures).join("Grand Theft Auto VI"))
    }
}

/// A name nothing in `folder` has yet or is to have, for a picture taken at `time`. (`start`: what is before that.)
fn name(folder: &Path, start: &str, time: &str) -> Option<PathBuf> {
    let of = |n| folder.join(if n == 0 { format!("{start}{time}.png") } else { format!("{start}{time}_{n}.png") });
    let mut to_be = TO_BE.lock().unwrap_or_else(PoisonError::into_inner);
    let free = (0..1000).map(of).find(|path| !to_be.contains(path) && !path.exists())?;
    to_be.push(free.clone());
    Some(free)
}

/// The file is there, or never will be.
fn settled(path: &Path) {
    TO_BE.lock().unwrap_or_else(PoisonError::into_inner).retain(|to_be| to_be != path);
}

fn time() -> String {
    // SAFETY: plain numbers, filled in by a plain question.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    format!("{:04}-{:02}-{:02}_{:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// Whether this key is the one for it.
pub(crate) fn is_key(vk: usize) -> bool {
    xiaohu_native_input::screenshot_keys().iter().any(|&key| usize::from(key) == vk)
}

/// Takes one of what is shown now, and says so when it is there. Nobody waits for it.
pub(crate) fn take() {
    begin(false);
}

/// Photo Mode's picture: without anything of ours on it, among the player's pictures of this game, as the game's own camera for photos has it.
pub(crate) fn take_bare() {
    begin(true);
}

/// The same; the path it will have, or none if there is one under way or it cannot be.
fn begin(by_the_game: bool) -> Option<PathBuf> {
    if !by_the_game && UNDER_WAY.swap(true, Relaxed) {
        return None;
    }
    let over = move || {
        if !by_the_game {
            UNDER_WAY.store(false, Relaxed);
        }
    };
    let failed = move |why: String| {
        tracing::warn!("screenshot: {why}");
        panels::notice("Screenshot", format!("not taken: {why}"));
        over();
    };
    let path = if by_the_game { photo() } else { place() }.map_err(failed).ok()?;
    // (Now, not when the thread has begun: frames go by meanwhile.)
    if by_the_game { pictures::want_next_bare(&path) } else { pictures::want_next(&path) };
    let work = {
        let path = path.clone();
        move || {
            let done = taken(&path);
            settled(&path);
            match done {
                Ok(()) => {
                    panels::notice("Screenshot", path.file_name().unwrap_or_default().to_string_lossy());
                    over();
                }
                Err(why) => failed(why),
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("pc-screenshot".into()).spawn(work) {
        settled(&path);
        failed(e.to_string());
        return None;
    }
    Some(path)
}

/// What the game's camera for photos gets back: a name for the picture, and in which formats there is one (1: as a plain screen shows it).
#[repr(C)]
pub(crate) struct Shot {
    name: [u8; 250],
    formats: u16,
}

impl Shot {
    fn of(path: &Path) -> Shot {
        let mut shot = Shot { name: [0; 250], formats: 1 };
        // (The last byte stays nought: the name ends there.)
        shot.name[..249].iter_mut().zip(path.file_name().unwrap_or_default().to_string_lossy().bytes()).for_each(|(to, from)| *to = from);
        shot
    }
}

/// The game takes a photo: the picture, without anything of ours on it, goes where Classic puts it and has the name it gives. (`XAppCaptureTakeScreenshot`,
/// as Classic's `modules/display.rs` answers it.)
pub(crate) extern "system" fn of_the_game(_user: usize, shot: *mut Shot) -> HRESULT {
    let Some(path) = begin(true) else { return E_FAIL };
    if !shot.is_null() {
        // SAFETY: the game's room for it, by the function's contract.
        unsafe { shot.write_unaligned(Shot::of(&path)) };
    }
    S_OK
}

fn place() -> Result<PathBuf, String> {
    let folder = folder().ok_or("there is no folder for it")?;
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    name(&folder, "Xiaohu_", &time()).ok_or_else(|| "every name for it is taken".into())
}

/// Where the game's own photo goes: among the player's pictures of this game, else where the key's go. (A test's folder takes both.)
fn photo() -> Result<PathBuf, String> {
    let named = std::env::var_os("XIAOHU_NATIVE_SCREENSHOT_DIR").is_some_and(|v| Path::new(&v).is_absolute());
    let theirs = players_folder().filter(|folder| !named && std::fs::create_dir_all(folder).is_ok());
    theirs.and_then(|folder| name(&folder, "", &time())).map_or_else(place, Ok)
}

fn taken(path: &Path) -> Result<(), String> {
    let every = Duration::from_millis(20);
    for _ in 0..WAITS.as_millis() / every.as_millis() {
        if let Some(done) = pictures::there(path) {
            done?;
            tracing::info!("screenshot: {}", path.display());
            return Ok(());
        }
        std::thread::sleep(every);
    }
    Err("no picture came".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_where_xiaohu_natives_go() {
        let of = |set| folder_for(set, Some("U".into()), Some("H".into())).unwrap();
        assert_eq!([of(None), of(Some(" ")), of(Some("xiaohu-native"))], [(); 3].map(|()| Path::new("H").join("screenshots")));
        assert_eq!(of(Some("pictures")), Path::new("U").join("Pictures").join("Xiaohu Native"));
        assert_eq!(of(Some("captures")), Path::new("U").join("Videos").join("Captures"));
        assert_eq!(of(Some(r"D:\Shots")), Path::new(r"D:\Shots"));
        assert_eq!(folder_for(None, Some("U".into()), None), None);
    }

    #[test]
    fn the_game_gets_a_name_that_ends() {
        assert_eq!((size_of::<Shot>(), std::mem::offset_of!(Shot, formats)), (252, 250));
        let shot = Shot::of(&Path::new("H").join("Xiaohu_1.png"));
        assert_eq!((&shot.name[..13], shot.formats), (&b"Xiaohu_1.png\0"[..], 1));
        let long = Shot::of(Path::new(&"x".repeat(400)));
        assert_eq!((long.name[248], long.name[249]), (b'x', 0));
    }

    #[test]
    fn a_second_one_has_a_name_of_its_own() {
        let folder = std::env::temp_dir().join(format!("xiaohu-native-shots-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let first = name(&folder, "Xiaohu_", "2026-12-17_16-35-12").unwrap();
        assert_eq!(first.file_name().unwrap(), "Xiaohu_2026-12-17_16-35-12.png");
        std::fs::write(&first, b"").unwrap();
        assert_eq!(name(&folder, "Xiaohu_", "2026-12-17_16-35-12").unwrap().file_name().unwrap(), "Xiaohu_2026-12-17_16-35-12_1.png");
        assert_eq!(name(&folder, "", "2026-12-17_16-35-12").unwrap().file_name().unwrap(), "2026-12-17_16-35-12.png");
        // The next photo of the same second, before the file of the first one is there.
        assert_eq!(name(&folder, "", "2026-12-17_16-35-12").unwrap().file_name().unwrap(), "2026-12-17_16-35-12_1.png");
        settled(&folder.join("2026-12-17_16-35-12.png"));
        assert_eq!(name(&folder, "", "2026-12-17_16-35-12").unwrap().file_name().unwrap(), "2026-12-17_16-35-12.png");
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(time().len(), 19);
    }
}
