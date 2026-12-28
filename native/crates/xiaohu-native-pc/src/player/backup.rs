//! A copy of the player's saves before each start ("Saves" in docs/PC_SYSTEM.md).
//!
//! `save-backups\saves-<day>-<time>` beside `saves` and `storage` holds both as they were before the game began. The last [`KEPT`] stay; nobody else's
//! files there are touched. A start that finds everything as the last copy has it makes none, so five starts that crash do not push the good ones out.
//! Folders of this form are what Classic makes, and what its import and ours take. `XIAOHU_NATIVE_SAVE_BACKUP=0`: none are made.
use std::io::{Result as Io, Write as _};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::save_share::{self, PARTS};
use crate::system::free_on_disk;

const SWITCH: &str = "XIAOHU_NATIVE_SAVE_BACKUP";
const FOLDER: &str = "save-backups";
/// How the folder of one begins that is still being written.
const UNDONE: &str = ".tmp-saves-";
const KEPT: usize = 5;
/// The most one of them may hold, and what has to stay free on the disk besides.
const MOST: u64 = 2 << 30;
const SPARE: u64 = 256 << 20;

/// A file by its place in the folder, with its size and when it was last written.
type Listed = (PathBuf, u64, SystemTime);

/// Before play, once nobody else plays with what is in `own`, the profile's folder. It is no reason not to play if there cannot be one.
pub(super) fn before_play(own: &Path) {
    if std::env::var(SWITCH).is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")) {
        return tracing::info!("saves: no copy of them is made ({SWITCH})");
    }
    let t = save_share::now();
    let stamp = format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    match make(own, &stamp, free_on_disk(own), MOST) {
        Ok(Some(to)) => tracing::info!("saves: as they are now they are kept in {}", to.display()),
        Ok(None) => {}
        Err(e) => tracing::warn!("saves: no copy of them could be made before play: {e}"),
    }
}

/// The new copy; nothing: there is no save, or the last copy has it already.
fn make(own: &Path, stamp: &str, free: u64, most: u64) -> Io<Option<PathBuf>> {
    let backups = own.join(FOLDER);
    // (What a start left that did not get to its end.)
    for name in names(&backups).iter().filter(|name| name.starts_with(UNDONE)) {
        let _ = std::fs::remove_dir_all(backups.join(name));
    }
    let bytes = |all: &[Listed]| all.iter().map(|(_, bytes, _)| bytes).sum::<u64>();
    let fits = |all: &[Listed]| bytes(all) <= most && bytes(all).saturating_add(SPARE) <= free;
    let mut files = list(own, &PARTS)?;
    if !fits(&files) {
        // (The game's photos are the large part, and the saves the one that counts.)
        files.retain(|(place, ..)| place.starts_with(PARTS[0]));
        if !fits(&files) {
            return Err(std::io::Error::other(format!("{} MiB of saves, and {} MiB are free", bytes(&files) >> 20, free >> 20)));
        }
        tracing::warn!("saves: there is no room to keep a copy of the game's photos as well");
    }
    if files.is_empty() {
        return Ok(None);
    }
    let last = made(&backups).pop();
    if last.is_some_and(|last| list(&backups.join(last), &PARTS).is_ok_and(|kept| kept == files)) {
        return Ok(None);
    }
    let name = format!("saves-{stamp}");
    let to = (0..1000).map(|n| backups.join(if n == 0 { name.clone() } else { format!("{name}-{n}") })).find(|to| !to.exists());
    let to = to.ok_or_else(|| std::io::Error::other("there is one of this moment already"))?;
    let undone = backups.join(format!("{UNDONE}{}", std::process::id()));
    let copied = (|| {
        for (place, bytes, written) in &files {
            copy(&own.join(place), &undone.join(place), *bytes, *written)?;
        }
        xiaohu_native_core::Patience::of(std::time::Duration::from_secs(2)).with(|| std::fs::rename(&undone, &to))
    })();
    if let Err(e) = copied {
        let _ = std::fs::remove_dir_all(&undone);
        return Err(e);
    }
    let all = made(&backups);
    for old in &all[..all.len().saturating_sub(KEPT)] {
        let _ = std::fs::remove_dir_all(backups.join(old));
    }
    Ok(Some(to))
}

/// A file on its own, never a second name of the same one, on the disk before it counts.
fn copy(from: &Path, to: &Path, bytes: u64, written: SystemTime) -> Io<()> {
    let holds = std::fs::read(from)?;
    if holds.len() as u64 != bytes {
        return Err(std::io::Error::other(format!("{} changes while it is copied", from.display())));
    }
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut file = std::fs::File::create_new(to)?;
    file.write_all(&holds)?;
    file.set_modified(written)?;
    file.sync_all()
}

/// Every file in these folders of `at`, in order. What leads elsewhere is not the player's save.
fn list(at: &Path, parts: &[&str]) -> Io<Vec<Listed>> {
    fn into(at: &Path, place: &Path, out: &mut Vec<Listed>) -> Io<()> {
        for entry in std::fs::read_dir(at.join(place))? {
            let entry = entry?;
            let (kind, place) = (entry.file_type()?, place.join(entry.file_name()));
            if kind.is_dir() {
                into(at, &place, out)?;
            } else if kind.is_file() {
                // (Asked of the file: what the folder says of one with several names can be old.)
                let about = std::fs::metadata(at.join(&place))?;
                out.push((place, about.len(), about.modified()?));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    for part in parts.iter().filter(|part| at.join(part).is_dir()) {
        into(at, Path::new(part), &mut out)?;
    }
    out.sort();
    Ok(out)
}

fn names(folder: &Path) -> Vec<String> {
    std::fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect()
}

/// The copies there are, the oldest first: `saves-YYYYMMDD-HHMMSS`, and `-<n>` behind it for more of the same moment. (A folder the player named is not
/// one of them.)
fn made(backups: &Path) -> Vec<String> {
    let when = |name: &str| {
        let mut parts = name.strip_prefix("saves-")?.split('-');
        let digits = |text: &str, n: usize| (text.len() == n && text.bytes().all(|b| b.is_ascii_digit())).then(|| text.to_owned());
        let (day, time) = (digits(parts.next()?, 8)?, digits(parts.next()?, 6)?);
        let more = match parts.next() {
            None => 0,
            Some(n) if n.starts_with(['0', '+']) => return None,
            Some(n) => n.parse::<u32>().ok()?,
        };
        parts.next().is_none().then_some((day, time, more))
    };
    let mut all: Vec<_> = names(backups).into_iter().filter_map(|name| Some((when(&name)?, name))).collect();
    all.sort();
    all.into_iter().map(|(_, name)| name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREE: u64 = u64::MAX;

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Folder {
            let at = std::env::temp_dir().join(format!("xiaohu-native-backup-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&at);
            std::fs::create_dir_all(&at).unwrap();
            Folder(at)
        }
        fn put(&self, place: &str, text: &str) {
            let file = self.0.join(place);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        fn made(&self) -> Vec<String> {
            made(&self.0.join(FOLDER))
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn one_is_made_when_something_changed_and_five_stay() {
        let at = Folder::new("five");
        assert_eq!(make(&at.0, "20261228-100000", FREE, MOST).unwrap(), None, "nothing to lose");
        assert!(!at.0.join(FOLDER).exists());
        at.put("saves/a/v1/0", "one");
        at.put("storage/GA001_1", "photo");
        at.put("settings.ini", "x = 1");
        let first = make(&at.0, "20261228-100000", FREE, MOST).unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(first.join("saves/a/v1/0")).unwrap(), "one");
        assert!(first.join("storage/GA001_1").is_file() && !first.join("settings.ini").exists());
        // As the last one has it already.
        assert_eq!(make(&at.0, "20261228-100001", FREE, MOST).unwrap(), None);
        at.put("save-backups/saves-mine/keep", "the player's");
        at.put("save-backups/saves-20200101-000000 before the heist/keep", "the player's");
        at.put("save-backups/.tmp-saves-7/half", "a start that crashed");
        for n in 2..9 {
            at.put("saves/a/v1/0", &"x".repeat(n));
            // (Two of them in one moment.)
            assert!(make(&at.0, &format!("20261228-10000{}", n / 2), FREE, MOST).unwrap().is_some());
        }
        assert_eq!(at.made(), ["02", "02-1", "03", "03-1", "04"].map(|end| format!("saves-20261228-1000{end}")));
        assert!(at.0.join("save-backups/saves-mine/keep").is_file());
        assert!(at.0.join("save-backups/saves-20200101-000000 before the heist/keep").is_file());
        assert!(!at.0.join("save-backups/.tmp-saves-7").exists());
        // Its files are its own: what the game writes later does not reach them.
        at.put("saves/a/v1/0", "later");
        assert_eq!(std::fs::read_to_string(at.0.join(FOLDER).join("saves-20261228-100004/saves/a/v1/0")).unwrap(), "xxxxxxxx");
    }

    #[test]
    fn without_room_for_all_the_saves_go_first_and_nothing_half_stays() {
        let at = Folder::new("room");
        at.put("saves/a/v1/0", "save");
        at.put("storage/GA001_1", &"photo".repeat(100));
        let only = make(&at.0, "20261228-100000", FREE, 100).unwrap().unwrap();
        assert!(only.join("saves/a/v1/0").is_file() && !only.join("storage").exists());
        at.put("saves/a/v1/0", "saved again");
        assert!(make(&at.0, "20261228-100001", SPARE, MOST).is_err());
        assert_eq!(at.made().len(), 1);
        assert_eq!(names(&at.0.join(FOLDER)).len(), 1);
    }
}
