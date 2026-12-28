//! The photos of the phone in the game, as picture files of the player's own (`XIAOHU_NATIVE_PHONE_PHOTOS=1`; off otherwise). Files, names and folder are
//! Classic's (`phone_photos.rs`, GPL-3.0-or-later), so a player has them in one place whichever of the two they play with.
//!
//! The game keeps each photo in a file of its own in its `storage`, `GA<3 hex>_<number>`: a JPEG between its own tags, not a file any viewer opens. Beside
//! it, under the same number, goes a small square copy for its lists, whose three digits have the bit 0x800; that one is left alone. A thread waits until
//! Windows says that something in that folder changed, reads what is new, and writes the JPEG in it into `Pictures\Grand Theft Auto VI\Phone photos`, under
//! the day and the time. The game's own reads and writes are not touched.
//!
//! The game's files are only read: none is changed, renamed or removed, and what the game does with them later is not followed, so a photo deleted there
//! stays with the player. (The game keeps 32 for each of the two.) A picture that is there already is not written twice, and no file is ever replaced.
//! Where the player's folder holds no `.jpg` yet, the photos from before are written into it too. If `Pictures` refuses, they go into `Phone photos` in
//! Native's own folder for the rest of the run.
//!
//! The game's file, every number in little endian: 0x170 bytes of head; at 0x170 the length of all of it; at 0x180 `JPEG`, the room for the picture and
//! its length; at 0x18c the picture, and the rest of its room; then `JSON`, `TITL` and `DESC`, each with its room, and `JEND`.
use std::collections::HashMap;
use std::io::{Error, ErrorKind, Result as Io, Write as _};
use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FindFirstChangeNotificationW, FindNextChangeNotification, MoveFileExW,
};
use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};

use crate::system::free_on_disk;

const SWITCH: &str = "XIAOHU_NATIVE_PHONE_PHOTOS";
const FOLDER: &str = "Phone photos";

const TOTAL_AT: usize = 0x170;
const TAG_AT: usize = 0x180;
const ROOM_AT: usize = 0x184;
const USED_AT: usize = 0x188;
const PICTURE_AT: usize = 0x18c;
/// What follows the picture's room at the least: three tags with their rooms, and the last tag.
const TAIL: usize = 3 * 8 + 4;
/// Far above any photo of the game's (about 1 MiB); a file beyond it is none.
const LONGEST: usize = 32 << 20;
/// Left free on the drive in any case: the saves may be on the same one.
const KEEP_FREE: u64 = 64 << 20;

/// So long nothing may have changed before the folder is looked at, and so often a file is looked at again that is not whole yet.
const QUIET: Duration = Duration::from_millis(400);
const AGAIN: Duration = Duration::from_secs(2);
const TRIES: u32 = 30;

/// Whether a file is one of the game's photos by its name, and not the small copy of one.
fn is_photo(name: &str) -> bool {
    let Some((kind, number)) = name.strip_prefix("GA").and_then(|rest| rest.split_once('_')) else { return false };
    let number = number.strip_prefix('-').unwrap_or(number);
    let digits = |text: &str, radix| !text.is_empty() && text.chars().all(|c| c.is_digit(radix));
    kind.len() == 3 && digits(kind, 16) && digits(number, 10) && kind.as_bytes()[0] < b'8'
}

#[derive(Debug, PartialEq, Eq)]
enum Look<'a> {
    /// The file goes on.
    More,
    Picture(&'a [u8]),
    /// Not a photo as we know them.
    Other(&'static str),
}

/// What the beginning of a file, or all of it, says.
fn look(file: &[u8]) -> Look<'_> {
    if file.len() < PICTURE_AT {
        return Look::More;
    }
    let number = |at: usize| u32::from_le_bytes([file[at], file[at + 1], file[at + 2], file[at + 3]]) as usize;
    let (total, room, used) = (number(TOTAL_AT), number(ROOM_AT), number(USED_AT));
    if file[TAG_AT..ROOM_AT] != *b"JPEG" {
        // (Or it is still written, and this part is empty.)
        return if file[TOTAL_AT..PICTURE_AT].iter().all(|&b| b == 0) { Look::More } else { Look::Other("it holds no picture where photos have it") };
    }
    if total > LONGEST || room > total || total < PICTURE_AT + room + TAIL || used > room {
        return Look::Other("its lengths do not fit together");
    }
    if file.len() < total || file[total - 4..total] == [0; 4] {
        return Look::More;
    }
    let picture = &file[PICTURE_AT..PICTURE_AT + used];
    if file[total - 4..total] != *b"JEND" {
        Look::Other("its end is not where it says")
    } else if !picture.starts_with(&[0xff, 0xd8, 0xff]) {
        Look::Other("its picture is no JPEG")
    } else {
        Look::Picture(picture)
    }
}

/// A file as it was when it was looked at last.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Seen {
    bytes: u64,
    written: SystemTime,
    /// How often it was not whole; nothing: there is nothing more to do with it.
    tries: Option<u32>,
}

/// Where the pictures go, and what of the game's files is done.
struct Writer {
    storage: PathBuf,
    /// The player's folder, then the one that is taken if that refuses.
    folders: Vec<PathBuf>,
    seen: HashMap<String, Seen>,
    failing: bool,
}

impl Writer {
    fn new(storage: PathBuf, folders: Vec<PathBuf>) -> Writer {
        Writer { storage, folders, seen: HashMap::new(), failing: false }
    }

    /// The game's photos there are now, with size and time.
    fn photos(&self) -> Vec<(String, u64, SystemTime)> {
        let entries = std::fs::read_dir(&self.storage).into_iter().flatten().flatten();
        let of = |entry: std::fs::DirEntry| {
            let name = entry.file_name().into_string().ok().filter(|name| is_photo(name))?;
            let about = std::fs::metadata(entry.path()).ok().filter(std::fs::Metadata::is_file)?;
            Some((name, about.len(), about.modified().ok()?))
        };
        entries.filter_map(of).collect()
    }

    /// Before play: what is there already is written only for a player who has no such picture yet.
    fn begins(&mut self) {
        if self.folders.iter().any(|folder| has_jpg(folder)) {
            for (name, bytes, written) in self.photos() {
                self.seen.insert(name, Seen { bytes, written, tries: None });
            }
        } else {
            self.goes_through();
        }
    }

    /// Writes what is new. Whether some file has to be looked at again soon.
    fn goes_through(&mut self) -> bool {
        let photos = self.photos();
        // (A number the game gives again is another photo.)
        self.seen.retain(|name, _| photos.iter().any(|(there, ..)| there == name));
        let mut again = false;
        for (name, bytes, written) in photos {
            let before = self.seen.get(&name).copied().filter(|seen| (seen.bytes, seen.written) == (bytes, written));
            let tried = match before {
                Some(Seen { tries: None, .. }) => continue,
                Some(Seen { tries: Some(n), .. }) => n,
                None => 0,
            };
            let tries = self.one(&name, bytes, written).then_some(tried + 1).filter(|&n| n < TRIES);
            again |= tries.is_some();
            self.seen.insert(name, Seen { bytes, written, tries });
        }
        again
    }

    /// Whether this file has to be looked at again.
    fn one(&mut self, name: &str, bytes: u64, written: SystemTime) -> bool {
        if bytes > LONGEST as u64 {
            return false;
        }
        // (Read as everybody may read it: the game can write, rename and remove it meanwhile.)
        let Ok(file) = std::fs::read(self.storage.join(name)) else { return true };
        let picture = match look(&file) {
            Look::More => return true,
            Look::Picture(picture) => picture,
            Look::Other(why) => {
                tracing::warn!("phone photos: no picture file of {name}: {why}");
                return false;
            }
        };
        let stem = local(written);
        loop {
            let Some(folder) = self.folders.first() else { return false };
            match keep(folder, &stem, picture, written) {
                Ok(kept) => {
                    self.failing = false;
                    match kept {
                        Kept::New(path) => tracing::info!("phone photos: {name} is written: {}", path.display()),
                        Kept::Before(path) => tracing::debug!("phone photos: {name} is there already: {}", path.display()),
                    }
                    return false;
                }
                Err(e) if self.folders.len() > 1 && e.kind() != ErrorKind::StorageFull => {
                    let refused = self.folders.remove(0);
                    tracing::warn!(
                        "phone photos: nothing can be written into {}: {e} (Windows' \"Controlled folder access\" is a likely reason); {} is taken until the next start",
                        refused.display(),
                        self.folders[0].display()
                    );
                }
                Err(e) => {
                    // (One line, however many follow; again after one that worked.)
                    if !std::mem::replace(&mut self.failing, true) {
                        tracing::warn!("phone photos: nothing can be written into {}: {e}. Photos are in the game alone until it works again", folder.display());
                    }
                    return true;
                }
            }
        }
    }
}

/// Whether a folder holds at least one `.jpg`.
fn has_jpg(folder: &Path) -> bool {
    std::fs::read_dir(folder).into_iter().flatten().flatten().any(|entry| is_jpg(&entry.path()) && entry.file_type().is_ok_and(|kind| kind.is_file()))
}

fn is_jpg(path: &Path) -> bool {
    path.extension().is_some_and(|end| end.eq_ignore_ascii_case("jpg"))
}

#[derive(Debug, PartialEq, Eq)]
enum Kept {
    New(PathBuf),
    Before(PathBuf),
}

/// Writes `picture` into `folder` as `<stem>.jpg`, or `<stem>_1.jpg` and so on where that is taken. It has that name only once it is whole.
fn keep(folder: &Path, stem: &str, picture: &[u8], taken: SystemTime) -> Io<Kept> {
    if let Some(path) = same_picture(folder, picture) {
        return Ok(Kept::Before(path));
    }
    std::fs::create_dir_all(folder)?;
    if free_on_disk(folder) < picture.len() as u64 + KEEP_FREE {
        return Err(ErrorKind::StorageFull.into());
    }
    let part = folder.join(format!("{stem}.{}.part", std::process::id()));
    let written = (|| {
        let mut file = std::fs::File::create(&part)?;
        file.write_all(picture)?;
        let _ = file.set_modified(taken);
        file.sync_all()?;
        drop(file);
        named(&part, folder, stem)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written.map(Kept::New)
}

/// Gives `part` the first name that is free, and refuses in the same step where one is taken. (`std::fs::rename` would replace.)
fn named(part: &Path, folder: &Path, stem: &str) -> Io<PathBuf> {
    let wide = |path: &Path| path.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    for n in 0..10_000 {
        let path = folder.join(if n == 0 { format!("{stem}.jpg") } else { format!("{stem}_{n}.jpg") });
        // SAFETY: two paths with their ends.
        if unsafe { MoveFileExW(wide(part).as_ptr(), wide(&path).as_ptr(), 0) } != 0 {
            return Ok(path);
        }
        let why = Error::last_os_error();
        if why.kind() != ErrorKind::AlreadyExists && !path.exists() {
            return Err(why);
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// The file in `folder` that holds exactly this picture.
fn same_picture(folder: &Path, picture: &[u8]) -> Option<PathBuf> {
    std::fs::read_dir(folder).ok()?.flatten().find_map(|entry| {
        let path = entry.path();
        let same = is_jpg(&path) && entry.metadata().is_ok_and(|about| about.is_file() && about.len() == picture.len() as u64) && std::fs::read(&path).is_ok_and(|b| b == picture);
        same.then_some(path)
    })
}

/// The day and the time a file was written, as the player's clock shows it: `2026-12-26_13-45-07`.
fn local(time: SystemTime) -> String {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    use windows_sys::Win32::System::Time::FileTimeToSystemTime;
    /// Steps of 100 ns from 1601 to 1970.
    const TO_1970: u64 = 116_444_736_000_000_000;
    let steps = time.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |since| since.as_nanos() as u64 / 100) + TO_1970;
    let utc = FILETIME { dwLowDateTime: steps as u32, dwHighDateTime: (steps >> 32) as u32 };
    // SAFETY: plain numbers, and room for the answers.
    let t = unsafe {
        let (mut local, mut t): (FILETIME, SYSTEMTIME) = std::mem::zeroed();
        FileTimeToLocalFileTime(&utc, &mut local);
        FileTimeToSystemTime(&local, &mut t);
        t
    };
    format!("{:04}-{:02}-{:02}_{:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// Goes through the folder whenever something in it has changed, until the process ends.
fn watch(mut writer: Writer) {
    let path: Vec<u16> = writer.storage.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a path with its end.
    let changes = unsafe { FindFirstChangeNotificationW(path.as_ptr(), 0, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE) };
    if changes == INVALID_HANDLE_VALUE {
        return tracing::warn!("phone photos: {} cannot be watched: {}", writer.storage.display(), Error::last_os_error());
    }
    writer.begins();
    let mut wait = INFINITE;
    loop {
        // SAFETY: the notice's own handle, which is never closed.
        let changed = |wait| unsafe { WaitForSingleObject(changes, wait) } == WAIT_OBJECT_0;
        if changed(wait) {
            // (The game writes a photo, its small copy and more in one go.)
            loop {
                // SAFETY: as above.
                if unsafe { FindNextChangeNotification(changes) } == 0 {
                    return tracing::warn!("phone photos: the folder is not watched any more: {}", Error::last_os_error());
                }
                if !changed(QUIET.as_millis() as u32) {
                    break;
                }
            }
        }
        wait = if writer.goes_through() { AGAIN.as_millis() as u32 } else { INFINITE };
    }
}

/// Begins, if the player wants it. `storage`: the game's folder for its photos. Without it the game runs as well.
pub(crate) fn begins(storage: &Path) {
    if !xiaohu_native_core::switch::on(SWITCH) {
        return;
    }
    let folders: Vec<_> = [crate::screenshot::players_folder(), xiaohu_native_core::config::home()].into_iter().flatten().map(|folder| folder.join(FOLDER)).collect();
    let Some(first) = folders.first() else { return tracing::warn!("phone photos: there is no folder for them") };
    tracing::info!("phone photos: every photo is written as a picture file too, into {} ({SWITCH})", first.display());
    let writer = Writer::new(storage.to_owned(), folders);
    if let Err(e) = std::thread::Builder::new().name("pc-phone-photos".into()).spawn(move || watch(writer)) {
        tracing::warn!("phone photos: no thread to write them: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: usize = 0x4000;

    fn jpeg(len: usize, seed: u8) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xe0];
        bytes.extend((4..len - 2).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)));
        bytes.extend([0xff, 0xd9]);
        bytes
    }

    /// A photo as the game lays it out.
    fn photo(picture: &[u8]) -> Vec<u8> {
        let mut file = vec![0u8; TOTAL_AT];
        file[8] = 5;
        let word = |file: &mut Vec<u8>, v: usize| file.extend((v as u32).to_le_bytes());
        for v in [ROOM + 0xe00 + 0x1a8, ROOM + 0x18c, ROOM + 0xd94, ROOM + 0xe9c] {
            word(&mut file, v);
        }
        file.extend(b"JPEG");
        word(&mut file, ROOM);
        word(&mut file, picture.len());
        file.extend(picture);
        file.resize(PICTURE_AT + ROOM, 0);
        for (tag, len) in [(b"JSON", 0xc00), (b"TITL", 0x100), (b"DESC", 0x100)] {
            file.extend(tag);
            word(&mut file, len);
            file.resize(file.len() + len, 0);
        }
        file.extend(b"JEND");
        file
    }

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Folder {
            let at = std::env::temp_dir().join(format!("xiaohu-native-phone-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&at);
            std::fs::create_dir_all(at.join("storage")).unwrap();
            Folder(at)
        }
        fn writer(&self) -> Writer {
            Writer::new(self.0.join("storage"), vec![self.0.join("pictures"), self.0.join("own")])
        }
        fn game(&self, name: &str, bytes: &[u8]) {
            std::fs::write(self.0.join("storage").join(name), bytes).unwrap();
        }
        fn pictures(&self, of: &str) -> Vec<Vec<u8>> {
            let mut all: Vec<_> = std::fs::read_dir(self.0.join(of)).into_iter().flatten().map(|e| e.unwrap().path()).collect();
            all.sort();
            assert!(all.iter().all(|path| is_jpg(path)), "{all:?}");
            all.iter().map(|path| std::fs::read(path).unwrap()).collect()
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn only_the_games_photos_go_by_their_name() {
        for yes in ["GA411_0", "GA412_12", "GA7ff_2147483647", "GA00a_-1"] {
            assert!(is_photo(yes), "{yes}");
        }
        for no in ["", "GA", "GA_", "GA000", "GA000_", "GA000_-", "GA00_1", "GA0000_1", "GA00g_1", "GA000_1a", "GA000_1.bak", "ga000_1", "GAME000_1", "GA811_0", "GAfff_1", "GAA00_1"] {
            assert!(!is_photo(no), "{no}");
        }
    }

    #[test]
    fn a_photo_gives_its_picture_and_nothing_else_does() {
        let picture = jpeg(3000, 1);
        let whole = photo(&picture);
        assert_eq!(look(&whole), Look::Picture(&picture));
        for len in [0, TOTAL_AT, PICTURE_AT - 1, PICTURE_AT + 3000, whole.len() - 1] {
            assert_eq!(look(&whole[..len]), Look::More, "{len}");
        }
        // The game may make room for all of it first and fill it then.
        assert_eq!(look(&vec![0; whole.len()]), Look::More);
        let mut half = whole.clone();
        half[PICTURE_AT + ROOM..].fill(0);
        assert_eq!(look(&half), Look::More);
        let changed = |at: usize, bytes: &[u8]| {
            let mut file = whole.clone();
            file[at..at + bytes.len()].copy_from_slice(bytes);
            matches!(look(&file), Look::Other(_))
        };
        assert!(changed(TAG_AT, b"JPGE") && changed(PICTURE_AT, b"\x89PNG") && changed(whole.len() - 4, b"JOIN"));
        for wrong in [u32::MAX, 0x7fff_ffff] {
            assert!([TOTAL_AT, ROOM_AT, USED_AT].iter().all(|&at| changed(at, &wrong.to_le_bytes())), "{wrong:#x}");
        }
    }

    #[test]
    fn each_photo_is_written_once_and_no_file_is_replaced() {
        let at = Folder::new("once");
        let [one, two, three] = [1, 2, 3].map(|seed| jpeg(3000, seed));
        at.game("GA411_0", &photo(&one));
        at.game("GA811_0", b"the small copy");
        let mut writer = at.writer();
        // A player without pictures gets those from before.
        writer.begins();
        assert_eq!(at.pictures("pictures"), [one.clone()]);
        assert!(!writer.goes_through());
        // One that is still written is looked at again.
        let whole = photo(&two);
        at.game("GA411_1", &whole[..5000]);
        assert!(writer.goes_through());
        at.game("GA411_1", &whole);
        assert!(!writer.goes_through());
        assert_eq!(at.pictures("pictures").len(), 2);
        // Deleted in the game: it stays with the player, and the number's next photo is another one.
        std::fs::remove_file(at.0.join("storage/GA411_0")).unwrap();
        assert!(!writer.goes_through());
        at.game("GA411_0", &photo(&three));
        assert!(!writer.goes_through());
        let all = at.pictures("pictures");
        assert!(all.len() == 3 && [&one, &two, &three].iter().all(|picture| all.contains(picture)));
        assert_eq!(std::fs::read(at.0.join("storage/GA411_1")).unwrap(), whole, "the game's file is as it was");
        // The next start: those from before are the player's to delete.
        let first = std::fs::read_dir(at.0.join("pictures")).unwrap().next().unwrap().unwrap().path();
        std::fs::remove_file(first).unwrap();
        let mut next = at.writer();
        next.begins();
        assert!(!next.goes_through());
        assert_eq!(at.pictures("pictures").len(), 2);
    }

    #[test]
    fn if_pictures_refuses_they_go_into_our_own_folder() {
        let at = Folder::new("refused");
        std::fs::write(at.0.join("pictures"), "a file in its place").unwrap();
        at.game("GA412_7", &photo(&jpeg(2000, 9)));
        let mut writer = at.writer();
        writer.begins();
        assert_eq!(at.pictures("own"), [jpeg(2000, 9)]);
        assert_eq!(writer.folders.len(), 1);
    }

    #[test]
    fn two_of_one_second_have_names_of_their_own() {
        let at = Folder::new("second");
        let (folder, taken) = (at.0.join("pictures"), SystemTime::now());
        let stem = local(taken);
        assert_eq!((stem.len(), stem.as_bytes()[10]), (19, b'_'));
        let of = |seed| keep(&folder, &stem, &jpeg(500, seed), taken).unwrap();
        assert_eq!(of(1), Kept::New(folder.join(format!("{stem}.jpg"))));
        assert_eq!(of(2), Kept::New(folder.join(format!("{stem}_1.jpg"))));
        assert_eq!(of(1), Kept::Before(folder.join(format!("{stem}.jpg"))));
    }
}
