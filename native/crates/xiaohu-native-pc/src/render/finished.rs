//! Which pipelines are finished for this program (`docs/PC_RENDER.md`, "Pipelines before play").
//!
//! What [`super::compiled`] keeps is the first half of the compiler's work. The other half, the code the card runs, the driver gives to Windows, which keeps
//! it in a folder that belongs to the path of the program ([`Place`]) and says nowhere what it has. So the names of those that are finished are written
//! down here, one file for each such folder. It begins with the card, its driver and the time Windows' file was made: if somebody empties the folder,
//! as Windows offers when it tidies up, there is another file afterwards, and everything is finished once more.
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use super::compiled::{self, HEAD, Name};
use super::driver::Place;

const TAG: &[u8; 8] = b"HPCDONE2";
/// Before, names were also written down where Windows had been told to keep nothing ([`super::driver::with_its_own`]).
const BEFORE: &[u8; 8] = b"HPCDONE1";
/// So those only count if Windows' file has at least so many bytes for each. (111,000 took 12,800 each.)
const LEAST: u64 = 4096;
const EACH: usize = size_of::<Name>();

/// See the module.
pub(super) struct Finished {
    /// The file, written at its end only, and what stands in it.
    known: Mutex<(File, HashSet<Name>)>,
}

impl Finished {
    /// The file with the names, for this place.
    pub(super) fn file(folder: &Path, place: &Place) -> PathBuf {
        folder.join(format!("finished-{}.bin", place.name))
    }

    /// `folder`: where the first halves are kept, `head`: what theirs begin with ([`super::compiled::card`]).
    pub(super) fn open(folder: &Path, head: &[u8; HEAD], place: &Place) -> std::io::Result<Finished> {
        let [begins, before] = [TAG, BEFORE].map(|tag| [&tag[..], head, &place.made.to_le_bytes()].concat());
        let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(Self::file(folder, place))?;
        let (mut have, mut known) = (Vec::new(), HashSet::new());
        file.read_to_end(&mut have)?;
        if let Some(names) = have.strip_prefix(&before[..]) {
            let n = (names.len() / EACH) as u64;
            if place.bytes >= n * LEAST {
                file.seek(SeekFrom::Start(0))?;
                file.write_all(TAG)?;
                have[..TAG.len()].copy_from_slice(TAG);
            } else {
                tracing::info!("PC renderer: Windows has {} KiB for {n} pipelines that were to be finished: they are finished once more", place.bytes >> 10);
            }
        }
        if let Some(names) = have.strip_prefix(&begins[..]) {
            known.extend(names.as_chunks::<EACH>().0.iter().map(|name| Name::from_le_bytes(*name)));
            // (The last one may have been cut short.)
            let whole = (begins.len() + names.len() / EACH * EACH) as u64;
            file.set_len(whole)?;
            file.seek(SeekFrom::Start(whole))?;
        } else {
            file.set_len(0)?;
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&begins)?;
        }
        Ok(Finished { known: Mutex::new((file, known)) })
    }

    pub(super) fn has(&self, name: Name) -> bool {
        self.known.lock().unwrap_or_else(PoisonError::into_inner).1.contains(&name)
    }

    /// The driver has finished it. (If that cannot be written down, it is done once more at another start.)
    pub(super) fn add(&self, name: Name) {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if known.1.insert(name) {
            let _ = known.0.write_all(&name.to_le_bytes());
        }
    }
}

/// The list where Windows' folder is not among the files of this process. Its name is none of Windows' (those are numbers alone), but made of the program's
/// path, for there is one such folder for each. Nothing stands in it at first, as in one for an empty folder: so all is made before play, once, and is then
/// known by this name, also where the folder is never seen. (Before, all of which we had the first half counted as finished: behind a new version in a new
/// folder that was all there is, and a player's game stood still for 22 of them in seven minutes, 50 to 200 ms each.)
fn unseen_for(program: &Path) -> Place {
    let of = compiled::name(compiled::NAMELESS, program.to_string_lossy().to_lowercase().as_bytes());
    Place { name: format!("own-{:016x}", of as u64), made: 0, bytes: u64::MAX }
}

/// The same for this program.
fn unseen() -> Place {
    unseen_for(&std::env::current_exe().unwrap_or_default())
}

/// What is finished, for the process that compiles. `seen`: Windows' folder, where it is among this process' files.
pub(super) fn known(folder: &Path, head: &[u8; HEAD], seen: Option<Place>) -> std::io::Result<Finished> {
    let place = seen.unwrap_or_else(|| {
        let own = unseen();
        tracing::warn!("PC renderer: Windows' folder of finished code is not seen in this process: only what stands in finished-{}.bin counts as finished", own.name);
        own
    });
    settles(folder, head, &place);
    Finished::open(folder, head, &place)
}

// ---- What Windows lost again -------------------------------------------------------------------------------------------------------------

/// Work of the driver's from which on the other half of a pipeline was not there, though the first came from disk. (Time its thread stood still does not count:
/// Windows locks its file now and then.)
const SLOW: std::time::Duration = std::time::Duration::from_millis(50);
/// So many in one run are no accident: most logs of players have none, some have one or two, and the few this is for have 7 to 36.
const MANY: u32 = 6;

/// Where the game's first halves are kept, and the card.
static GAME: std::sync::OnceLock<(std::path::PathBuf, [u8; HEAD])> = std::sync::OnceLock::new();

fn is_on() -> bool {
    crate::system::ram::on("XIAOHU_NATIVE_PC_LOST_PIPELINES")
}

/// Said by the game before play: from now on [`loaded`] counts.
pub(super) fn game_in(folder: &Path, head: &[u8; HEAD]) {
    if is_on() {
        let _ = GAME.set((folder.to_owned(), *head));
    }
}

/// Beside the names, of one of Windows' files. That may stay and lose some of what it had, and nothing says so: then the names promise what is not there, and
/// a draw that first wants it stands still while the driver works. So the game counts those, and leaves a mark. The next process that compiles takes
/// no name for finished then: what Windows still has is there in a millisecond or two. That is done once for each of its files: where it does not
/// help, it is not done at every start.
struct Mark {
    lost: std::path::PathBuf,
    mended: std::path::PathBuf,
    names: std::path::PathBuf,
    says: Vec<u8>,
}

impl Mark {
    fn new(folder: &Path, head: &[u8; HEAD], place: &Place) -> Mark {
        let [lost, mended, names] = ["lost", "mended", "finished"].map(|what| folder.join(format!("{what}-{}.bin", place.name)));
        Mark { lost, mended, names, says: [&b"HPCLOST1"[..], head, &place.made.to_le_bytes()].concat() }
    }

    /// (Of this card, driver and file of Windows' alone.)
    fn stands(&self, file: &Path) -> bool {
        std::fs::read(file).is_ok_and(|have| have == self.says)
    }

    /// Windows lost some. Whether that is written down now: not if it was mended before.
    fn leaves(&self) -> std::io::Result<bool> {
        if self.stands(&self.mended) {
            return Ok(false);
        }
        std::fs::write(&self.lost, &self.says).map(|()| true)
    }

    /// If it stands there, no name counts any more. Whether that was so. (First that it was done: whatever fails then, no start does it again and again.)
    fn settles(&self) -> std::io::Result<bool> {
        if !self.stands(&self.lost) {
            return Ok(false);
        }
        std::fs::rename(&self.lost, &self.mended)?;
        match std::fs::remove_file(&self.names) {
            Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(why),
            _ => Ok(true),
        }
    }
}

/// The mark for this place, and the one a game left that did not see Windows' folder (`own`), though this process may: then the names of `place` promised
/// too much. (That mark goes first here, too. So whatever fails then, no start does it again and again.)
fn settles_both(folder: &Path, head: &[u8; HEAD], place: &Place, own: &Place) -> std::io::Result<bool> {
    let lost = Mark::new(folder, head, place).settles()?;
    if place == own || !Mark::new(folder, head, own).settles()? {
        return Ok(lost);
    }
    match std::fs::remove_file(Finished::file(folder, place)) {
        Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(why),
        _ => Ok(true),
    }
}

/// For the process that compiles, before it opens the names.
fn settles(folder: &Path, head: &[u8; HEAD], place: &Place) {
    match if is_on() { settles_both(folder, head, place, &unseen()) } else { Ok(false) } {
        Ok(true) => tracing::info!("PC renderer: Windows had lost some of what was finished: every pipeline is asked for once more, and only what is gone is made"),
        Ok(false) => {}
        Err(why) => tracing::warn!("PC renderer: Windows had lost some of what was finished, and the names of it stay: {why}"),
    }
}

/// A draw waited for a pipeline from disk, and the thread that made it was at work so long. (Behind the draw's back: this may look through the process'
/// memory and write a file, once in a run.)
pub(super) fn loaded(work: std::time::Duration) {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static SLOW_ONES: AtomicU32 = AtomicU32::new(0);
    let Some((folder, head)) = GAME.get() else { return };
    if work < SLOW || SLOW_ONES.fetch_add(1, Relaxed) + 1 != MANY {
        return;
    }
    let seen = Place::among(&super::driver::files());
    if seen.is_none() {
        tracing::warn!("PC renderer: Windows' folder of finished code is not seen in this process, though pipelines from disk take the driver long");
    }
    let place = seen.unwrap_or_else(unseen);
    let what = "pipelines that were finished took the driver 50 ms and more each: Windows' shader cache lost some";
    let left = Mark::new(folder, head, &place).leaves().and_then(|new| if new { super::prepare::looks_again(folder).map(|_| true) } else { Ok(false) });
    match left {
        Ok(true) => tracing::warn!("PC renderer: {MANY} {what}. Before the next play all are asked for once more (XIAOHU_NATIVE_PC_LOST_PIPELINES=0: not)"),
        Ok(false) => tracing::warn!("PC renderer: {MANY} {what}, though that was mended once. It is not done again by itself"),
        Err(why) => tracing::warn!("PC renderer: {MANY} {what}, and that cannot be written down: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::compiled::tests::folder;

    #[test]
    fn names_from_before_count_only_if_windows_has_something_of_them() {
        let at = folder("finished-before");
        std::fs::create_dir_all(&at).unwrap();
        let file = at.join("finished-5b2c.bin");
        let open = |bytes| Finished::open(&at, &[1; HEAD], &Place { name: "5b2c".into(), made: 100, bytes }).unwrap();
        let before = || {
            let names: Vec<u8> = [7 as Name, 8].iter().flat_map(|name| name.to_le_bytes()).collect();
            std::fs::write(&file, [&BEFORE[..], &[1; HEAD], &100u64.to_le_bytes(), &names].concat()).unwrap();
        };
        before();
        assert!(open(2 * LEAST).has(7));
        // (Asked once: from now on they count, however long the file is.)
        let again = open(0);
        assert!(again.has(7) && again.has(8));
        again.add(9);
        drop(again);
        assert!(open(0).has(9));
        before();
        assert!(!open(2 * LEAST - 1).has(7));
        open(0).add(8);
        assert!(open(0).has(8) && !open(0).has(7));
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn what_is_finished_is_known_the_next_time_for_the_same_driver_and_place() {
        let at = folder("finished");
        std::fs::create_dir_all(&at).unwrap();
        let place = |name: &str, made| Place { name: name.into(), made, bytes: 0 };
        let open = |head: u8, place: &Place| Finished::open(&at, &[head; HEAD], place).unwrap();
        let here = place("5b2c", 100);
        let first = open(1, &here);
        assert!(!first.has(7));
        [7, 8, 7, u128::MAX].into_iter().for_each(|name| first.add(name));
        assert!(first.has(7) && first.has(u128::MAX) && !first.has(9));
        drop(first);
        let file = at.join("finished-5b2c.bin");
        let len = || std::fs::metadata(&file).unwrap().len();
        assert_eq!(len() as usize, 8 + HEAD + 8 + 3 * EACH, "each once");
        // Another program's are its own.
        assert!(!open(1, &place("77", 100)).has(7));
        // Killed while it wrote the last one.
        OpenOptions::new().write(true).open(&file).unwrap().set_len(len() - 1).unwrap();
        let again = open(1, &here);
        assert!(again.has(7) && again.has(8) && !again.has(u128::MAX));
        again.add(9);
        drop(again);
        let again = open(1, &here);
        assert!(again.has(8) && again.has(9));
        drop(again);
        // Another driver, or the folder was emptied: nothing is.
        assert!(!open(2, &here).has(7));
        open(2, &here).add(7);
        assert!(open(2, &here).has(7) && !open(2, &place("5b2c", 101)).has(7));
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn what_windows_lost_is_asked_for_once_more_and_not_twice() {
        let at = folder("finished-lost");
        std::fs::create_dir_all(&at).unwrap();
        let place = |name: &str, made| Place { name: name.into(), made, bytes: 0 };
        let mark = |head: u8, place: &Place| Mark::new(&at, &[head; HEAD], place);
        let open = |place: &Place| Finished::open(&at, &[1; HEAD], place).unwrap();
        let (here, other) = (place("5b2c", 100), place("77", 100));
        [&here, &other].into_iter().for_each(|place| open(place).add(7));
        assert!(!mark(1, &here).settles().unwrap() && open(&here).has(7), "nothing was lost");
        assert!(mark(1, &here).leaves().unwrap() && open(&here).has(7), "the game itself takes nothing back");
        // Another program's, another driver's, another file of Windows'.
        for (head, place) in [(1, &other), (2, &here), (1, &place("5b2c", 101))] {
            assert!(!mark(head, place).settles().unwrap());
        }
        assert!(mark(1, &here).settles().unwrap());
        assert!(!open(&here).has(7) && open(&other).has(7));
        // Broken off and gone on with: what is done by then stays.
        open(&here).add(8);
        assert!(!mark(1, &here).settles().unwrap() && open(&here).has(8));
        // It did not help. (Another file of Windows' may be mended once, too.)
        assert!(!mark(1, &here).leaves().unwrap() && !mark(1, &here).settles().unwrap());
        assert!(mark(1, &place("5b2c", 101)).leaves().unwrap());
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn where_windows_folder_is_not_seen_nothing_is_finished_until_it_was_made_once() {
        let at = folder("finished-unseen");
        std::fs::create_dir_all(&at).unwrap();
        let list = |head: u8, seen: Option<Place>| known(&at, &[head; HEAD], seen).unwrap();
        let first = list(1, None);
        assert!(!first.has(7), "nobody made it here yet, whatever is kept of it");
        first.add(7);
        drop(first);
        // Broken off, or the next start: what was made stays known, though the folder is never seen.
        let next = list(1, None);
        assert!(next.has(7) && !next.has(8));
        next.add(8);
        drop(next);
        assert!(list(1, None).has(7) && list(1, None).has(8));
        // Now the folder is there: what stands in its own list counts, and that is a file of its own.
        let here = Place { name: "5b2c".into(), made: 100, bytes: 0 };
        assert!(!list(1, Some(here.clone())).has(7));
        assert!(Finished::file(&at, &here).is_file() && Finished::file(&at, &unseen()).is_file());
        // One name for each path, however it is written, and never one of Windows'.
        let of = |path: &str| unseen_for(Path::new(path)).name;
        assert_eq!(of(r"D:\Games\VI\nxiaohu.exe"), of(r"d:\games\vi\NXiaohu.exe"));
        assert!(of(r"D:\Games\VI\nxiaohu.exe") != of(r"D:\Games\New\nxiaohu.exe") && of("").contains('-'));
        // Another driver makes everything anew.
        assert!(!list(2, None).has(7));
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn a_game_that_does_not_see_the_folder_has_all_asked_for_once_more_and_not_twice() {
        let at = folder("finished-unseen-lost");
        std::fs::create_dir_all(&at).unwrap();
        let (here, own) = (Place { name: "5b2c".into(), made: 100, bytes: 0 }, unseen_for(Path::new("a program")));
        let open = |place: &Place| Finished::open(&at, &[1; HEAD], place).unwrap();
        let mark = || Mark::new(&at, &[1; HEAD], &own);
        let settles = |place: &Place| settles_both(&at, &[1; HEAD], place, &own).unwrap();
        [&here, &own].into_iter().for_each(|place| open(place).add(7));
        assert!(!settles(&here) && !settles(&own) && open(&here).has(7) && open(&own).has(7), "nothing was lost");
        // The process that compiles sees the folder, and the game did not.
        assert!(mark().leaves().unwrap() && settles(&here));
        assert!(!open(&here).has(7) && !open(&own).has(7));
        open(&here).add(7);
        assert!(!settles(&here) && open(&here).has(7));
        // It did not help: no start does it again.
        assert!(!mark().leaves().unwrap() && !settles(&here) && !settles(&own) && open(&here).has(7));
        let _ = std::fs::remove_dir_all(&at);
    }
}
