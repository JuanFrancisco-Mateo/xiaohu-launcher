//! Classic and Native never play at once ("Saves" in docs/PC_SYSTEM.md).
//!
//! Each has saves of its own, but the card and the memory are there once, and whoever plays in the one while the other still runs looks for that evening
//! in the wrong place later. Classic keeps a second one of itself out with two locks in its data folder; Native takes the same two for as long as it
//! plays, so the Classic of today and those before it know what to do without having heard of Native:
//!
//! - `.game-7952987A-in-use`, one byte far behind its end, for one alone. In the file stands the holder's process number, by which Classic sees whether
//!   that one has a window.
//! - `.saves-in-use`, all of it, for any number of games: it keeps an import of saves out, and the launcher's copying of Classic's saves.
//!
//! Windows lets a lock go with its process, however that ends. Nothing else is ever written in that folder. Whatever leaves a doubt about one of them
//! ends the start with a text for the player: one evening without Native is nothing against a lost save.
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Error, Read as _, Result as Io, Seek as _, Write as _};
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{ERROR_LOCK_VIOLATION, HWND, LPARAM};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle, FILE_SHARE_READ, FILE_SHARE_WRITE, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx};
use windows_sys::Win32::System::IO::{OVERLAPPED, OVERLAPPED_0, OVERLAPPED_0_0};
use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible};

use xiaohu_native_core::patience::Patience;

/// The byte Classic locks.
const BYTE: u32 = 1 << 30;

/// How long somebody else is waited for: with a window (one that is closing keeps it for 15 s at the most) and without one (Windows takes 20 GB back).
/// The launcher gives a start 90 s in all.
const WAITS: [Duration; 2] = [Duration::from_secs(20), Duration::from_secs(45)];

/// How long an import of saves is waited for.
const IMPORT: Duration = Duration::from_secs(15);

/// What a start holds of one of Classic's folders.
#[derive(Debug)]
struct Held(#[allow(dead_code)] Vec<File>);

/// The title's number for a Classic that does not know it: its saves are filed under that one then, and so is its lock.
const UNKNOWN: u32 = 0;

/// Holds both locks in Classic's data folder until this process ends. An error is a text for the player: somebody else plays, saves are being copied, or
/// nobody can say. `folders`: the one Classic plays in now, then others that may be its own. Those are locked where it has played, and nothing is made in
/// them: a lock's file is how the launcher tells that a folder was played in, and it would leave the player's saves behind for an empty one.
pub fn keep_classic_out(folders: &[PathBuf], id: u32) -> Result<(), String> {
    static HELD: OnceLock<Vec<Held>> = OnceLock::new();
    let _ = HELD.set(hold_all(folders, id, |data, makes| hold(data, id, WAITS, IMPORT, shows_a_window, makes))?);
    Ok(())
}

fn hold_all(folders: &[PathBuf], id: u32, hold: impl Fn(&Path, bool) -> Result<Held, String>) -> Result<Vec<Held>, String> {
    let (first, others) = folders.split_first().ok_or("nobody can say where Classic has its saves, so Native does not start beside them")?;
    let mut held = vec![hold(first, true)?];
    // (By another way to the first one it would find itself playing there.)
    let known = |data: &Path| Place::of(data, [game_file(data, id), game_file(data, UNKNOWN), saves_file(data)]);
    let mut seen = vec![known(first)];
    for data in others.iter().filter(|data| [game_file(data, id), game_file(data, UNKNOWN), saves_file(data)].iter().any(|file| file.exists())) {
        let at = known(data);
        if !seen.iter().any(|seen| seen.is(&at)) {
            held.push(hold(data, false)?);
            seen.push(at);
        }
    }
    Ok(held)
}

/// By what a folder is known again under another name. Some drives (in memory, of other programs, of a network) do not say what a path leads to.
#[derive(Debug, Default)]
struct Place {
    real: Option<String>,
    whole: String,
    /// The lock's files in it, by the numbers of their drive and of themselves.
    files: Vec<(u32, u64)>,
}

impl Place {
    fn of(data: &Path, files: [PathBuf; 3]) -> Place {
        let text = |path: PathBuf| path.to_string_lossy().trim_end_matches('\\').to_lowercase();
        Place {
            real: std::fs::canonicalize(data).ok().map(text),
            whole: text(std::path::absolute(data).unwrap_or_else(|_| data.to_owned())),
            files: files.iter().filter_map(|file| numbers(file)).collect(),
        }
    }

    /// Whether it is the same folder. (In doubt it is another one, and is locked as well.)
    fn is(&self, other: &Place) -> bool {
        self.whole == other.whole || self.real.is_some() && self.real == other.real || self.files.iter().any(|file| other.files.contains(file))
    }
}

fn numbers(file: &Path) -> Option<(u32, u64)> {
    let file = File::open(file).ok()?;
    // SAFETY: a structure of numbers, filled in for a file that is open.
    let about = unsafe {
        let mut about: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
        (GetFileInformationByHandle(file.as_raw_handle(), &mut about) != 0).then_some(about)?
    };
    let number = u64::from(about.nFileIndexHigh) << 32 | u64::from(about.nFileIndexLow);
    // (A drive that has none says nought for all of them.)
    (number != 0).then_some((about.dwVolumeSerialNumber, number))
}

/// Every lock of one folder. `makes`: the two of today's Classic are made if they are not there; else only what is there is locked.
fn hold(data: &Path, id: u32, waits: [Duration; 2], import: Duration, window: impl Fn(u32) -> bool, makes: bool) -> Result<Held, String> {
    let unknown = |what: &str, e: &Error| {
        let at = data.display();
        format!("Classic's folder {at} cannot be locked ({e}), so nobody can say whether {what}. Native does not start, so that your saves stay safe. Look whether that drive is there and can be written to")
    };
    let mut held = Vec::new();
    for id in [id, UNKNOWN] {
        if !(makes && id != UNKNOWN) && !game_file(data, id).exists() {
            continue;
        }
        match only_game(data, id, waits, &window) {
            Ok(Some(file)) => held.push(file),
            Ok(None) => return Err("the game runs already, with Classic or a second Native: close it first, so that your saves stay safe".into()),
            Err(e) => return Err(unknown("Classic runs", &e)),
        }
    }
    if !makes && !saves_file(data).exists() {
        return Ok(Held(held));
    }
    match saves_in_use(data, import) {
        Ok(Some(file)) => held.push(file),
        Ok(None) => return Err("saves are being copied or imported: wait for the end of that, then start again".into()),
        Err(e) => return Err(unknown("saves are being imported", &e)),
    }
    Ok(Held(held))
}

fn saves_file(data: &Path) -> PathBuf {
    data.join(".saves-in-use")
}

fn game_file(data: &Path, id: u32) -> PathBuf {
    data.join(format!(".game-{id:08X}-in-use"))
}

/// The first lock; nothing: another process has it, and does not end.
fn only_game(data: &Path, id: u32, waits: [Duration; 2], window: impl Fn(u32) -> bool) -> Io<Option<File>> {
    std::fs::create_dir_all(data)?;
    // (Not shared for deleting: with the file gone the next one would lock another beside this.)
    let path = game_file(data, id);
    let how = || {
        let mut how = OpenOptions::new();
        how.read(true).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
        how
    };
    let open = || how().write(true).create(true).truncate(false).open(&path);
    // (One that is marked as only to be read can be locked all the same, but not signed.)
    let marked = std::fs::metadata(&path).is_ok_and(|about| about.permissions().readonly());
    let mut file = if marked { how().open(&path)? } else { Patience::of(Duration::from_secs(5)).with(open).or_else(|e| how().open(&path).map_err(|_| e))? };
    let (began, mut said) = (Instant::now(), false);
    while !lock(&file)? {
        let lasts = if holder(&mut file).is_some_and(&window) { waits[0] } else { waits[1] };
        if began.elapsed() >= lasts {
            return Ok(None);
        }
        if !said && began.elapsed() >= Duration::from_millis(500) {
            said = true;
            tracing::info!("saves: a game still has them; it is waited for up to {} s", lasts.as_secs());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let sign = |file: &mut File| {
        file.set_len(0)?;
        file.rewind()?;
        writeln!(file, "{}", std::process::id())
    };
    if let Err(e) = sign(&mut file) {
        tracing::debug!("saves: this process's number is not in the lock's file: {e}");
    }
    Ok(Some(file))
}

/// Whether the byte is ours now. (An error: the drive knows no locks.)
fn lock(file: &File) -> Io<bool> {
    let place = OVERLAPPED_0 { Anonymous: OVERLAPPED_0_0 { Offset: BYTE, OffsetHigh: 0 } };
    let mut at = OVERLAPPED { Internal: 0, InternalHigh: 0, Anonymous: place, hEvent: std::ptr::null_mut() };
    // SAFETY: a file that is open, not for overlapped work, and a structure that names the place.
    if unsafe { LockFileEx(file.as_raw_handle(), LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, 0, 1, 0, &mut at) } != 0 {
        return Ok(true);
    }
    match Error::last_os_error() {
        e if e.raw_os_error() == Some(ERROR_LOCK_VIOLATION as i32) => Ok(false),
        e => Err(e),
    }
}

/// The number in the file. (For a moment it can be that of the one before.)
fn holder(file: &mut File) -> Option<u32> {
    let mut text = String::new();
    file.rewind().ok()?;
    file.take(16).read_to_string(&mut text).ok()?;
    text.trim().parse().ok()
}

/// The second lock, shared; nothing: somebody copies or imports, and does not get done.
fn saves_in_use(data: &Path, wait: Duration) -> Io<Option<File>> {
    let path = saves_file(data);
    let open = || {
        if !path.exists() {
            OpenOptions::new().append(true).create(true).open(&path)?;
        }
        // (For reading alone, as Classic has it, so that a backup of the folder can read it, too.)
        File::open(&path)
    };
    let file = Patience::of(Duration::from_secs(5)).with(open)?;
    let began = Instant::now();
    loop {
        match file.try_lock_shared() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::Error(e)) => return Err(e),
            Err(TryLockError::WouldBlock) if began.elapsed() >= wait => return Ok(None),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Whether a process has a window the player can see.
fn shows_a_window(process: u32) -> bool {
    struct Search {
        process: u32,
        found: bool,
    }
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> i32 {
        // SAFETY: the structure below, which lives as long as the windows are gone through, on this thread.
        let search = unsafe { &mut *(search as *mut Search) };
        let mut process = 0;
        // SAFETY: a window of Windows' own list, and room for the number.
        let seen = unsafe {
            GetWindowThreadProcessId(window, &mut process);
            IsWindowVisible(window) != 0
        };
        search.found = seen && process == search.process;
        i32::from(!search.found)
    }
    let mut search = Search { process, found: false };
    // SAFETY: as above.
    unsafe { EnumWindows(Some(look), &raw mut search as LPARAM) };
    search.found
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: u32 = 0x7952_987A;
    const NOW: [Duration; 2] = [Duration::ZERO; 2];

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Folder {
            let at = std::env::temp_dir().join(format!("xiaohu-native-classic-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&at);
            Folder(at)
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn start(data: &Path) -> Result<Held, String> {
        hold(data, ID, NOW, Duration::ZERO, |_| false, true)
    }
    fn start_all(folders: &[PathBuf]) -> Result<Vec<Held>, String> {
        hold_all(folders, ID, |data, makes| hold(data, ID, NOW, Duration::ZERO, |_| false, makes))
    }

    #[test]
    fn one_plays_and_the_other_does_not() {
        let at = Folder::new("one");
        let first = start(&at.0).unwrap();
        assert!(start(&at.0).err().unwrap().contains("Classic"));
        // As Classic asks: the same file and byte, and the number in it can be read meanwhile.
        let file = at.0.join(".game-7952987A-in-use");
        assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), std::process::id().to_string());
        assert!(!lock(&OpenOptions::new().read(true).write(true).open(&file).unwrap()).unwrap());
        assert!(std::fs::remove_file(&file).is_err());
        drop(first);
        drop(start(&at.0).unwrap());
        // Nothing else is there afterwards.
        let mut names: Vec<_> = std::fs::read_dir(&at.0).unwrap().map(|e| e.unwrap().file_name()).collect();
        names.sort();
        assert_eq!(names, [".game-7952987A-in-use", ".saves-in-use"]);
    }

    #[test]
    fn an_import_waits_for_the_game_and_the_game_for_an_import() {
        let at = Folder::new("import");
        let plays = start(&at.0).unwrap();
        // As Classic's import and the launcher's copying ask.
        let import = File::open(at.0.join(".saves-in-use")).unwrap();
        assert!(matches!(import.try_lock(), Err(TryLockError::WouldBlock)));
        drop(plays);
        import.try_lock().unwrap();
        assert!(start(&at.0).err().unwrap().contains("copied"));
        let ends = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(import);
        });
        assert!(hold(&at.0, ID, NOW, Duration::from_secs(20), |_| false, true).is_ok());
        ends.join().unwrap();
    }

    #[test]
    fn one_that_is_closing_is_waited_for() {
        let at = Folder::new("closing");
        let first = start(&at.0).unwrap();
        // (One with a window plays, and is not waited for as long as one without.)
        let waits = [Duration::ZERO, Duration::from_secs(20)];
        assert!(hold(&at.0, ID, waits, Duration::ZERO, |process| process == std::process::id(), true).is_err());
        let ends = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(first);
        });
        assert!(hold(&at.0, ID, waits, Duration::ZERO, |_| false, true).is_ok());
        ends.join().unwrap();
    }

    #[test]
    fn any_doubt_about_a_lock_ends_the_start() {
        let at = Folder::new("none");
        std::fs::create_dir_all(&at.0).unwrap();
        let file = at.0.join("a file");
        std::fs::write(&file, "x").unwrap();
        let why = start(&file.join("data")).unwrap_err();
        assert!(why.contains("cannot be locked") && why.contains("does not start"), "{why}");
        // Something else stands in a lock's place.
        std::fs::create_dir_all(at.0.join("one").join(".game-7952987A-in-use")).unwrap();
        assert!(start(&at.0.join("one")).unwrap_err().contains("whether Classic runs"));
        std::fs::create_dir_all(at.0.join("two").join(".saves-in-use")).unwrap();
        assert!(start(&at.0.join("two")).unwrap_err().contains("being imported"));
        assert!(start_all(&[]).is_err());
        assert!(!shows_a_window(0));
    }

    #[test]
    fn a_lock_that_can_only_be_read_still_locks() {
        let at = Folder::new("read-only");
        std::fs::create_dir_all(&at.0).unwrap();
        let file = at.0.join(".game-7952987A-in-use");
        std::fs::write(&file, "1\n").unwrap();
        let mark = |only: bool| {
            let mut may = std::fs::metadata(&file).unwrap().permissions();
            may.set_readonly(only);
            std::fs::set_permissions(&file, may).unwrap();
        };
        mark(true);
        let plays = start(&at.0).unwrap();
        assert!(start(&at.0).unwrap_err().contains("runs already"));
        drop(plays);
        mark(false);
    }

    #[test]
    fn others_that_may_be_classics_are_locked_and_never_marked_as_played() {
        let at = Folder::new("others");
        let [now, unplayed, played] = ["now", "unplayed", "played"].map(|name| at.0.join(name));
        std::fs::create_dir_all(&unplayed).unwrap();
        std::fs::create_dir_all(&played).unwrap();
        std::fs::write(played.join(".game-7952987A-in-use"), "").unwrap();
        let gone = at.0.join("not there");
        // (The same one twice is one.)
        let held = start_all(&[now.clone(), unplayed.clone(), gone.clone(), played.clone(), now.clone(), played.clone()]).unwrap();
        assert_eq!(held.len(), 2);
        assert!(start(&played).is_err() && start(&now).is_err());
        assert!(!gone.exists() && std::fs::read_dir(&unplayed).unwrap().next().is_none(), "the launcher takes such a file for a game played there");
        drop(held);
        // Classic plays in one of the others.
        let classic = start(&played).unwrap();
        assert!(start_all(&[now, played]).unwrap_err().contains("Classic"));
        drop(classic);
    }

    #[test]
    fn a_folder_is_known_again_where_the_drive_does_not_tell() {
        let silent = |whole: &str, files: &[(u32, u64)]| Place { real: None, whole: whole.into(), files: files.to_vec() };
        let told = |whole: &str, real: &str| Place { real: Some(real.into()), whole: whole.into(), files: Vec::new() };
        // Two folders of which nobody knows more are two: the second one may be where Classic runs.
        assert!(!silent(r"r:\one", &[]).is(&silent(r"r:\two", &[])));
        // The same by its name, though only one of them was found out; and by a file in it.
        assert!(silent(r"r:\one", &[]).is(&told(r"r:\one", r"\\?\volume\one")));
        assert!(silent(r"r:\one", &[(7, 1), (7, 2)]).is(&silent(r"s:\", &[(7, 2)])) && !silent(r"r:\one", &[(7, 1)]).is(&silent(r"s:\", &[(8, 1)])));
        assert!(told(r"c:\link", r"\\?\c:\one").is(&told(r"c:\one", r"\\?\c:\one")));
        // Of real folders, one of them by another spelling and by a link.
        let at = Folder::new("place");
        let [one, two] = ["One", "two"].map(|name| at.0.join(name));
        std::fs::create_dir_all(&two).unwrap();
        drop(start(&one).unwrap());
        drop(start(&two).unwrap());
        let of = |data: &Path| Place::of(data, [game_file(data, ID), game_file(data, UNKNOWN), saves_file(data)]);
        assert!(of(&one).is(&of(&at.0.join("ONE").join("."))) && !of(&one).is(&of(&two)));
        assert!(of(&one).files.iter().any(|file| of(&at.0.join("one")).files.contains(file)));
        // (Its own lock is not waited for.)
        assert_eq!(start_all(&[one, at.0.join("ONE"), two]).unwrap().len(), 2);
    }

    #[test]
    fn a_classic_that_does_not_know_the_title_and_an_import_are_seen_as_well() {
        let at = Folder::new("unknown");
        let [now, other] = ["now", "other"].map(|name| at.0.join(name));
        std::fs::create_dir_all(&now).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        for data in [&now, &other] {
            // Classic plays under the number for a title it does not know.
            let classic = only_game(data, UNKNOWN, NOW, |_| false).unwrap().unwrap();
            assert!(start_all(&[now.clone(), other.clone()]).unwrap_err().contains("runs already"), "{}", data.display());
            drop(classic);
            let held = start_all(&[now.clone(), other.clone()]).unwrap();
            assert!(only_game(data, UNKNOWN, NOW, |_| false).unwrap().is_none(), "it could start beside Native");
            drop(held);
            std::fs::remove_file(game_file(data, UNKNOWN)).unwrap();
        }
        // An import into the other one.
        let import = File::create(saves_file(&other)).unwrap();
        import.try_lock().unwrap();
        assert!(start_all(&[now.clone(), other.clone()]).unwrap_err().contains("copied or imported"));
        drop(import);
        drop(start_all(&[now, other.clone()]).unwrap());
        let names: Vec<_> = std::fs::read_dir(&other).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, [".saves-in-use"], "nothing is made there");
    }
}
