//! Whether AMD's driver still has the finished code it made for this program (`docs/RADEON.md`, "In the renderer").
//!
//! What [`super::compiled`] keeps of a pipeline is not the code the card runs. With NVIDIA's driver that is in a file of Windows', and the names of what is
//! finished ([`super::finished`]) begin with the time that file was made: when somebody empties it, nothing counts as finished, and the step before play makes
//! it again. AMD's driver under Windows gives Windows next to nothing and keeps the code in files of its own, `AMD\DxcCache\<the program's name ...>.parc`
//! ([`super::driver`]). Nothing of ours was bound to those. When they go (Adrenalin has a button for it, "Reset Shader Cache", and players press it against
//! stutter), every name still promises what is not there: the start makes thousands of pipelines "from disk" that the driver compiles in full, and a draw
//! stands for each that play meets first. [`super::finished::loaded`] finds that out after six slow ones, in play, and mends it at the start after; once for a
//! driver, and never again.
//!
//! So, with `XIAOHU_NATIVE_RADEON_FILES_WATCH=1` (off by itself; no Radeon has run it): when all is made, how many bytes the driver has in those files is
//! written down beside the pipelines (`amds-files-<number>.bin`, one for each path of the program). A start that finds less than half of it takes no name
//! for finished, before play: every pipeline is asked for once more, which is over in seconds for what is there (111,419 in 6 s on an RX 7900 XT), and only
//! what is gone is compiled. Twice for one driver at the most: a driver that throws its files away by itself would have every start do it.
//!
//! It reads one folder's list at a start, and does nothing else. Off, not even that.
use std::path::{Path, PathBuf};

use super::compiled::{self, HEAD};

const SWITCH: &str = "XIAOHU_NATIVE_RADEON_FILES_WATCH";
/// Where the driver has them, below the user's `AppData\Local`.
const FOLDER: &str = r"AMD\DxcCache";
const TAG: &[u8; 8] = b"HPCAMDF1";
/// Less than this written down is nothing to watch. (A few hundred pipelines are 16 MiB; all of the game's are gigabytes.)
const MUCH: u64 = 16 << 20;
/// So often it is mended for one card, driver and Direct3D.
const TIMES: u32 = 2;

/// Whether this is watched: the switch, and AMD's own compiler ([`super::filling::amds_compiler`]).
fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on(SWITCH) && super::filling::amds_compiler())
}

/// What the driver has for a program: so many files, so many bytes in all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Seen {
    files: u32,
    bytes: u64,
}

/// What was written down: what was there when all was made, and how often it has been mended since for this driver.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Note {
    seen: Seen,
    mended: u32,
}

/// What a start does about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    /// All is as it was, or there is nothing to tell by.
    Nothing,
    /// Nothing is written down yet, everything counts as made, and the driver has enough to tell by: it is written down now.
    Notes,
    /// The driver has less than half of what it had: no name counts.
    Gone,
    /// The same, but that was mended [`TIMES`] times for this driver.
    NoMore,
}

/// `ready`: everything counts as made for this card, driver and programs.
fn verdict(note: Option<Note>, now: Seen, ready: bool) -> Verdict {
    match note.filter(|note| note.seen.bytes >= MUCH) {
        None if ready && now.bytes >= MUCH => Verdict::Notes,
        None => Verdict::Nothing,
        // (Half: the driver writes a file for each process, and may put its own in order. What a button empties is all of it.)
        Some(note) if now.bytes < note.seen.bytes / 2 => {
            if note.mended >= TIMES {
                Verdict::NoMore
            } else {
                Verdict::Gone
            }
        }
        Some(_) => Verdict::Nothing,
    }
}

/// The program's name as the driver's files begin with it: without the folder and what is behind the last dot, small letters.
fn stem_of(program: &Path) -> Option<String> {
    program.file_stem().map(|stem| stem.to_string_lossy().to_lowercase()).filter(|stem| !stem.is_empty())
}

/// The user's folder for such things: by the variable, and where Windows has it by itself. (As [`super::driver`] looks for it.)
fn locals() -> Vec<PathBuf> {
    let of = |name: &str| std::env::var_os(name).filter(|at| !at.is_empty()).map(PathBuf::from);
    of("LOCALAPPDATA").into_iter().chain(of("USERPROFILE").map(|home| home.join(r"AppData\Local"))).collect()
}

/// What the driver has for a program of this name below one such folder. None: it has no folder there.
fn seen_in(local: &Path, stem: &str) -> Option<Seen> {
    let mut seen = Seen::default();
    for file in std::fs::read_dir(local.join(FOLDER)).ok()?.flatten() {
        let name = file.file_name().to_string_lossy().to_lowercase();
        if name.starts_with(stem)
            && name.ends_with(".parc")
            && let Ok(is) = file.metadata()
        {
            seen.files += 1;
            seen.bytes += is.len();
        }
    }
    Some(seen)
}

/// The same, where this user has the folder. (Two names of one folder are not counted twice: the first that is there.)
fn seen_now(stem: &str) -> Option<Seen> {
    locals().iter().find_map(|local| seen_in(local, stem))
}

/// A number for the path a program is started from, as the other files of a place have it ([`super::finished`]).
fn number(program: &Path) -> u64 {
    compiled::name(compiled::NAMELESS, program.to_string_lossy().to_lowercase().as_bytes()) as u64
}

fn note_at(folder: &Path, program: &Path) -> PathBuf {
    folder.join(format!("amds-files-{:016x}.bin", number(program)))
}

/// What says to the process that compiles that no name counts. (One for all paths: the driver's files go by the program's name.)
fn mark_at(folder: &Path) -> PathBuf {
    folder.join("amds-files.gone")
}

/// What is written down for this card, driver and Direct3D. (Of another one: nothing.)
fn read(path: &Path, head: &[u8; HEAD]) -> Option<Note> {
    let have = std::fs::read(path).ok()?;
    let numbers = have.strip_prefix(TAG)?.strip_prefix(head)?;
    let (&files, rest) = numbers.split_first_chunk::<4>()?;
    let (&bytes, rest) = rest.split_first_chunk::<8>()?;
    let (&mended, rest) = rest.split_first_chunk::<4>()?;
    rest.is_empty().then(|| Note { seen: Seen { files: u32::from_le_bytes(files), bytes: u64::from_le_bytes(bytes) }, mended: u32::from_le_bytes(mended) })
}

fn write(path: &Path, head: &[u8; HEAD], note: Note) -> std::io::Result<()> {
    let numbers = [&note.seen.files.to_le_bytes()[..], &note.seen.bytes.to_le_bytes(), &note.mended.to_le_bytes()].concat();
    std::fs::write(path, [&TAG[..], head, &numbers].concat())
}

fn mib(bytes: u64) -> u64 {
    bytes >> 20
}

/// What [`before_play`] came to, for the log and for what follows.
#[derive(Debug, PartialEq, Eq)]
enum Came {
    Nothing,
    Noted(Seen),
    /// The next look before play takes no name for finished: so much was there, so much is.
    Gone(Seen, Seen),
    NoMore(Seen, Seen),
}

/// The game's look, with what the driver has `now`. It writes down what it decides before anybody acts on it, so whatever fails then, no start does it again
/// and again.
fn looked(folder: &Path, head: &[u8; HEAD], program: &Path, now: Seen, ready: bool) -> std::io::Result<Came> {
    let path = note_at(folder, program);
    let note = read(&path, head);
    Ok(match verdict(note, now, ready) {
        Verdict::Nothing => Came::Nothing,
        Verdict::Notes => {
            write(&path, head, Note { seen: now, mended: note.map_or(0, |note| note.mended) })?;
            Came::Noted(now)
        }
        Verdict::NoMore => Came::NoMore(note.unwrap_or_default().seen, now),
        Verdict::Gone => {
            let was = note.unwrap_or_default();
            // (What is there now is written down, so the process behind this one finds nothing gone; when all is made again it says how much that is.)
            write(&path, head, Note { seen: now, mended: was.mended + 1 })?;
            std::fs::write(mark_at(folder), head)?;
            Came::Gone(was.seen, now)
        }
    })
}

/// The game, before it asks whether anything is missing ([`super::prepare::before_play`]). `ready`: whether everything counts as made now. True: it does not
/// any more, and the caller has to look again.
pub(super) fn before_play(folder: &Path, head: &[u8; HEAD], ready: bool) -> bool {
    if !on() {
        return false;
    }
    let Ok(program) = std::env::current_exe() else { return false };
    let Some(stem) = stem_of(&program) else { return false };
    let Some(now) = seen_now(&stem) else {
        tracing::info!("PC renderer: AMD's own files of finished code are not watched: there is no {FOLDER} for this user ({SWITCH}=1)");
        return false;
    };
    match looked(folder, head, &program, now, ready) {
        Ok(Came::Nothing) => {
            let noted = read(&note_at(folder, &program), head).map_or(0, |note| note.seen.bytes);
            tracing::info!(
                "PC renderer: AMD's own files of finished code are watched ({SWITCH}=1): {} files with {} MiB for {stem} now, {} MiB written down{}",
                now.files,
                mib(now.bytes),
                mib(noted),
                if noted < MUCH { ": too little to tell by until all is made once" } else { "" }
            );
            false
        }
        Ok(Came::Noted(seen)) => {
            tracing::info!("PC renderer: AMD's own files of finished code are watched from now on ({SWITCH}=1): {} files with {} MiB for {stem}", seen.files, mib(seen.bytes));
            false
        }
        Ok(Came::NoMore(was, now)) => {
            tracing::warn!(
                "PC renderer: AMD's driver has {} MiB of finished code for {stem} where it had {}, and that was mended {TIMES} times for this driver: it is not done again by \
                 itself. Clear shaders in the menu has all made anew ({SWITCH}=1)",
                mib(now.bytes),
                mib(was.bytes)
            );
            false
        }
        Ok(Came::Gone(was, now)) => {
            tracing::warn!(
                "PC renderer: AMD's driver has {} MiB of finished code for {stem} in {} files where it had {} MiB in {}: its shader cache was emptied. Every pipeline is \
                 asked for once more before play, and only what is gone is compiled ({SWITCH}=1)",
                mib(now.bytes),
                now.files,
                mib(was.bytes),
                was.files
            );
            // (What says that nothing is missing, and the starter's note of it.)
            if let Err(why) = super::prepare::looks_again(folder) {
                tracing::warn!("PC renderer: {}: {why}; the next start looks again", folder.display());
            }
            true
        }
        Err(why) => {
            tracing::warn!("PC renderer: AMD's own files of finished code are not watched: {}: {why}", folder.display());
            false
        }
    }
}

/// The process that compiles, before it opens the names of what is finished: whether the game said that none counts. Then none is there any more, for any
/// path of the program: the driver's files go by its name. How many files that were. (The mark goes first: if a name's file stays, nobody does this for ever.)
fn names_go(folder: &Path, head: &[u8; HEAD]) -> std::io::Result<Option<usize>> {
    let mark = mark_at(folder);
    if !std::fs::read(&mark).is_ok_and(|have| have == head) {
        // (Of another driver: it says nothing, and is in nobody's way.)
        return Ok(None);
    }
    std::fs::remove_file(&mark)?;
    let mut gone = 0;
    for file in std::fs::read_dir(folder)?.flatten() {
        if file.file_name().to_str().is_some_and(|name| name.starts_with("finished-") && name.ends_with(".bin")) {
            std::fs::remove_file(file.path())?;
            gone += 1;
        }
    }
    Ok(Some(gone))
}

/// See [`names_go`]; for [`super::prepare`], with the log's line.
pub(super) fn before_names(folder: &Path, head: &[u8; HEAD]) {
    if !on() {
        return;
    }
    match names_go(folder, head) {
        Ok(None) => {}
        Ok(Some(n)) => tracing::info!("PC renderer: AMD's driver had lost its files of finished code: {n} lists of what is finished are gone, and every pipeline is asked for once more ({SWITCH}=1)"),
        Err(why) => tracing::warn!("PC renderer: AMD's driver had lost its files of finished code, and the names of it stay: {why}"),
    }
}

/// The process that compiles, when every pipeline is made and the driver has written: what it has now is what a later start is held against.
fn all_made(folder: &Path, head: &[u8; HEAD], program: &Path, now: Seen) -> std::io::Result<Note> {
    let path = note_at(folder, program);
    let note = Note { seen: now, mended: read(&path, head).map_or(0, |note| note.mended) };
    write(&path, head, note).map(|()| note)
}

/// See [`all_made`]; for [`super::prepare`], with the log's line.
pub(super) fn made(folder: &Path, head: &[u8; HEAD]) {
    if !on() {
        return;
    }
    let Ok(program) = std::env::current_exe() else { return };
    let Some(now) = stem_of(&program).and_then(|stem| seen_now(&stem)) else { return };
    match all_made(folder, head, &program, now) {
        Ok(note) => tracing::info!(
            "PC renderer: every pipeline is made, and AMD's driver has {} files with {} MiB of finished code for this program: a start that finds less than half of that \
             has all asked for once more ({SWITCH}=1; mended {} times for this driver)",
            note.seen.files,
            mib(note.seen.bytes),
            note.mended
        ),
        Err(why) => tracing::warn!("PC renderer: what AMD's driver has of finished code cannot be written down: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::compiled::tests::folder;

    const MIB: u64 = 1 << 20;

    fn seen(files: u32, mib: u64) -> Seen {
        Seen { files, bytes: mib * MIB }
    }

    fn note(mib: u64, mended: u32) -> Option<Note> {
        Some(Note { seen: seen(3, mib), mended })
    }

    #[test]
    fn it_is_off_by_itself() {
        // (No test sets the switch, and a test has no card.)
        assert!(!on());
        let at = folder("amds-off");
        std::fs::create_dir_all(&at).unwrap();
        assert!(!before_play(&at, &[7; HEAD], true));
        before_names(&at, &[7; HEAD]);
        made(&at, &[7; HEAD]);
        assert_eq!(std::fs::read_dir(&at).unwrap().count(), 0, "off, it writes nothing");
    }

    #[test]
    fn less_than_half_of_what_was_there_is_gone_and_a_little_less_is_not() {
        assert_eq!(verdict(note(2000, 0), seen(1, 0), true), Verdict::Gone);
        assert_eq!(verdict(note(2000, 0), seen(2, 999), false), Verdict::Gone);
        // (The driver put its files in order, or another run's small one went.)
        assert_eq!(verdict(note(2000, 0), seen(2, 1000), true), Verdict::Nothing);
        assert_eq!(verdict(note(2000, 0), seen(9, 2600), true), Verdict::Nothing);
        // Twice for a driver, and then no more.
        assert_eq!([1, 2, 3].map(|mended| verdict(note(2000, mended), seen(0, 0), true)), [Verdict::Gone, Verdict::NoMore, Verdict::NoMore]);
    }

    #[test]
    fn nothing_is_told_by_too_little_and_nothing_written_down_before_all_is_made() {
        // Nothing written down: only a start at which everything counts as made writes, and only what is enough to tell by.
        assert_eq!(verdict(None, seen(4, 800), true), Verdict::Notes);
        assert_eq!(verdict(None, seen(4, 800), false), Verdict::Nothing);
        assert_eq!(verdict(None, seen(1, 15), true), Verdict::Nothing);
        // A driver that keeps next to nothing: what was written down of it says nothing, so no start goes round for it.
        assert_eq!(verdict(note(15, 0), seen(0, 0), true), Verdict::Nothing);
        assert_eq!(verdict(note(15, 0), seen(5, 900), true), Verdict::Notes);
    }

    #[test]
    fn only_the_files_of_this_programs_name_count() {
        let local = folder("amds-seen");
        let at = local.join(FOLDER);
        std::fs::create_dir_all(&at).unwrap();
        let file = |name: &str, bytes: usize| std::fs::write(at.join(name), vec![1u8; bytes]).unwrap();
        file("Xiaohu-Native-PC.exe_1002_7590_32.0.32031.5009.0.parc", 300);
        file("xiaohu-native-pc.exe_1002_7590_32.0.32031.5009.1.PARC", 200);
        file("another-game.exe_1002_7590.0.parc", 5000);
        file("xiaohu-native-pc.exe.txt", 70);
        let stem = stem_of(Path::new(r"C:\Games\Xiaohu-Native-PC.exe")).unwrap();
        assert_eq!(stem, "xiaohu-native-pc");
        assert_eq!(seen_in(&local, &stem), Some(Seen { files: 2, bytes: 500 }));
        assert_eq!(seen_in(&local, "no-such-program"), Some(Seen::default()));
        // No such folder: another maker's card was here, or nothing was ever compiled.
        assert_eq!(seen_in(&local.join("nobody"), &stem), None);
        assert_eq!(stem_of(Path::new("")), None);
    }

    #[test]
    fn what_is_written_down_is_read_for_the_same_driver_alone() {
        let at = folder("amds-note");
        std::fs::create_dir_all(&at).unwrap();
        let (path, head) = (at.join("note.bin"), [3u8; HEAD]);
        let said = Note { seen: Seen { files: 7, bytes: 3 << 30 }, mended: 1 };
        write(&path, &head, said).unwrap();
        assert_eq!(read(&path, &head), Some(said));
        assert_eq!(read(&path, &[4; HEAD]), None, "another driver");
        assert_eq!(read(&at.join("none.bin"), &head), None);
        // Cut short, or with something behind it: as none.
        let whole = std::fs::read(&path).unwrap();
        std::fs::write(&path, &whole[..whole.len() - 1]).unwrap();
        assert_eq!(read(&path, &head), None);
        std::fs::write(&path, [&whole[..], &[0]].concat()).unwrap();
        assert_eq!(read(&path, &head), None);
    }

    #[test]
    fn an_emptied_cache_takes_the_names_once_and_a_second_time_and_not_a_third() {
        let at = folder("amds-gone");
        std::fs::create_dir_all(&at).unwrap();
        let (head, program) = ([5u8; HEAD], Path::new(r"C:\Games\xiaohu-native-pc.exe"));
        let names = || [at.join("finished-12345.bin"), at.join("finished-own-00000000000000aa.bin")];
        let there = |paths: [PathBuf; 2]| paths.map(|path| path.is_file());
        let fill = || names().iter().for_each(|path| std::fs::write(path, b"names").unwrap());
        fill();
        std::fs::write(at.join("pipelines.list"), b"kept").unwrap();

        // A start at which all counts as made, with 2 GiB there: written down. The next ones find the same, and more: nothing.
        assert_eq!(looked(&at, &head, program, seen(3, 2048), true).unwrap(), Came::Noted(seen(3, 2048)));
        assert_eq!(looked(&at, &head, program, seen(4, 2060), true).unwrap(), Came::Nothing);
        assert_eq!(names_go(&at, &head).unwrap(), None);
        assert_eq!(there(names()), [true, true]);

        for time in 1..=2u32 {
            // Somebody presses the button: next to nothing is there.
            assert_eq!(looked(&at, &head, program, seen(1, 2), true).unwrap(), Came::Gone(seen(3, 2048), seen(1, 2)));
            // The process that compiles takes no name, once; one that follows a crash finds the mark gone and leaves what the first wrote since.
            assert_eq!(names_go(&at, &[6; HEAD]).unwrap(), None, "another driver's process leaves it");
            assert_eq!(names_go(&at, &head).unwrap(), Some(2));
            assert_eq!(there(names()), [false, false]);
            assert!(at.join("pipelines.list").is_file(), "what is kept stays");
            fill();
            assert_eq!(names_go(&at, &head).unwrap(), None);
            assert_eq!(there(names()), [true, true]);
            // Until all is made again a start finds little, and does nothing about it.
            assert_eq!(looked(&at, &head, program, seen(2, 300), false).unwrap(), Came::Nothing);
            // All is made: what the driver has now is written down, and how often that was.
            assert_eq!(all_made(&at, &head, program, seen(3, 2048)).unwrap(), Note { seen: seen(3, 2048), mended: time });
        }
        // A third time for the same driver: said, and left.
        assert_eq!(looked(&at, &head, program, seen(0, 0), true).unwrap(), Came::NoMore(seen(3, 2048), seen(0, 0)));
        assert_eq!(names_go(&at, &head).unwrap(), None);
        // Another driver begins anew: its head is another one.
        assert_eq!(looked(&at, &[9; HEAD], program, seen(3, 2048), true).unwrap(), Came::Noted(seen(3, 2048)));
        // And another path of the program has a note of its own.
        assert_ne!(note_at(&at, program), note_at(&at, Path::new(r"D:\Other\xiaohu-native-pc.exe")));
    }
}
