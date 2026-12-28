//! The file with how far each trophy is: `achievements.txt` beside `settings.ini`, the same Classic writes, line for line, so what the launcher copies
//! counts on here and the launcher's page of trophies reads either.
//!
//! A line for each is `<number>` and `<percent>` with a tab between, the highest the game ever said, whatever save it came from. What else has to be
//! remembered stands in remarks: `# taken over`, once what the save had is in the file, and `# won <number> <time>`, when one was won (seconds since
//! 1970). Whoever writes holds `achievements.lock` beside it. (Form and rules from Classic's `achievements.rs`, GPL-3.0-or-later.)
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{Error, ErrorKind, Result as Io};
use std::os::windows::io::AsRawHandle as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::ERROR_LOCK_VIOLATION;
use windows_sys::Win32::Storage::FileSystem::{LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx};

use xiaohu_native_core::Patience;

pub(super) const FILE: &str = "achievements.txt";
const HEAD: &str = "# xiaohu achievement progress: <id>\\t<percent>, the highest the title reported\n";
const TAKEN_OVER: &str = "# taken over";
const WON: &str = "# won ";
/// No more numbers than this are kept.
const MOST: usize = 1024;

/// The highest percent of each, by its number.
pub(super) type Percents = BTreeMap<u32, u8>;

/// What the file says besides.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Notes {
    /// What a save had before anybody looked is in the file: what is won from here on is won now.
    pub(super) taken_over: bool,
    /// When each was won; none for those a save had.
    pub(super) won: BTreeMap<u32, u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Kept {
    pub(super) percents: Percents,
    pub(super) notes: Notes,
}

/// Keeps the higher percent. Whether it went up.
pub(super) fn raise(all: &mut Percents, number: u32, percent: u8) -> bool {
    let full = all.len() >= MOST;
    match all.get_mut(&number) {
        Some(had) if *had >= percent => false,
        Some(had) => {
            *had = percent;
            true
        }
        None if full => false,
        None => {
            all.insert(number, percent);
            true
        }
    }
}

impl Kept {
    /// What a text says, and how many lines made no sense. Nothing: it has lines, and none of them does; such a file is not to be written over.
    fn of(text: &str) -> Option<(Kept, usize)> {
        let (mut kept, mut lines, mut lost) = (Kept::default(), 0, 0);
        for line in text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|line| !line.is_empty()) {
            if line == TAKEN_OVER {
                kept.notes.taken_over = true;
            } else if let Some([number, at]) = line.strip_prefix(WON).and_then(numbers) {
                let (Ok(number), won) = (u32::try_from(number), &mut kept.notes.won) else { continue };
                if won.len() < MOST || won.contains_key(&number) {
                    // (The first time counts.)
                    won.entry(number).and_modify(|had| *had = at.min(*had)).or_insert(at);
                }
            } else if !line.starts_with('#') {
                lines += 1;
                match numbers(line).and_then(|[number, percent]| Some((u32::try_from(number).ok()?, percent.min(100) as u8))) {
                    Some((number, percent)) => _ = raise(&mut kept.percents, number, percent),
                    None => lost += 1,
                }
            }
        }
        (lines == 0 || !kept.percents.is_empty()).then_some((kept, lost))
    }

    fn text(&self) -> String {
        let mut text = String::from(HEAD);
        if self.notes.taken_over {
            text.push_str(TAKEN_OVER);
            text.push('\n');
        }
        for (number, at) in &self.notes.won {
            let _ = writeln!(text, "{WON}{number} {at}");
        }
        for (number, percent) in &self.percents {
            let _ = writeln!(text, "{number}\t{percent}");
        }
        text
    }

    /// (No file is one without lines; one that cannot be read is an error.)
    pub(super) fn read(file: &Path) -> Io<Kept> {
        let text = match Patience::of(Duration::from_millis(500)).with(|| xiaohu_native_core::text::read(file)) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Kept::default()),
            text => text?,
        };
        let (kept, lost) = Kept::of(&text).ok_or_else(|| Error::new(ErrorKind::InvalidData, "no line of it makes sense"))?;
        if lost > 0 {
            tracing::warn!("trophies: {lost} lines of {} make no sense, and go when it is written next", file.display());
        }
        Ok(kept)
    }
}

/// Two numbers and nothing else.
fn numbers(line: &str) -> Option<[u64; 2]> {
    let mut words = line.split_whitespace().map(|word| word.parse().ok());
    let both = [words.next()??, words.next()??];
    words.next().is_none().then_some(both)
}

pub(super) fn unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// What a write changed.
#[derive(Debug, Default)]
pub(super) struct Saved {
    /// What went up, with its new percent.
    pub(super) raised: Vec<(u32, u8)>,
    /// [`Notes::taken_over`] as the file had it before.
    pub(super) was_taken_over: bool,
    /// All of it as it is now.
    pub(super) kept: Kept,
}

/// Puts what is new into the file, on top of what it says by now.
pub(super) fn save(file: &Path, new: &Percents, words: &Notes, until: Instant) -> Io<Saved> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let _lock = lock(&file.with_extension("lock"), until)?;
    let before = match Kept::read(file) {
        Err(e) if e.kind() == ErrorKind::InvalidData => {
            let aside = set_aside(file)?;
            tracing::warn!("trophies: {}: {e}; it is {} now, and a new one begins", file.display(), aside.display());
            Kept::default()
        }
        read => read?,
    };
    let mut kept = before.clone();
    let raised = new.iter().filter(|&(&number, &percent)| raise(&mut kept.percents, number, percent)).map(|(&number, &percent)| (number, percent)).collect();
    kept.notes.taken_over |= words.taken_over;
    for (&number, &at) in &words.won {
        kept.notes.won.entry(number).or_insert(at);
    }
    if kept != before {
        xiaohu_native_core::whole::put(file, kept.text().as_bytes())?;
    }
    Ok(Saved { raised, was_taken_over: before.notes.taken_over, kept })
}

/// The first byte of the file, for one process alone. It goes with the handle.
fn lock(path: &Path, until: Instant) -> Io<std::fs::File> {
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
    loop {
        // SAFETY: a file that is open, not for overlapped work; a structure of numbers that names its beginning.
        if unsafe { LockFileEx(file.as_raw_handle(), LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, 0, 1, 0, &mut std::mem::zeroed()) } != 0 {
            return Ok(file);
        }
        let e = Error::last_os_error();
        if e.raw_os_error() != Some(ERROR_LOCK_VIOLATION as i32) {
            return Err(e);
        }
        if Instant::now() >= until {
            return Err(Error::new(ErrorKind::TimedOut, "somebody else has its lock"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Nothing of the player's is written over: a file nobody can read gets another name.
fn set_aside(file: &Path) -> Io<PathBuf> {
    let name = |n: u32| {
        let mut name = file.as_os_str().to_owned();
        name.push(format!(".unreadable-{}{}", unix(), if n == 0 { String::new() } else { format!("-{n}") }));
        PathBuf::from(name)
    };
    let to = (0..100).map(name).find(|to| !to.exists()).ok_or(ErrorKind::AlreadyExists)?;
    std::fs::rename(file, &to)?;
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file as Classic writes it.
    const CLASSICS: &str = "# xiaohu achievement progress: <id>\\t<percent>, the highest the title reported\n# taken over\n# won 3 1796000000\n1\t100\n3\t100\n18\t40\n1000\t7\n";

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(5)
    }

    #[test]
    fn it_is_classics_file_line_for_line() {
        let (kept, lost) = Kept::of(CLASSICS).unwrap();
        assert_eq!((kept.text().as_str(), lost), (CLASSICS, 0));
        assert!(kept.notes.taken_over && kept.notes.won == BTreeMap::from([(3, 1_796_000_000)]));
        assert_eq!(kept.percents, Percents::from([(1, 100), (3, 100), (18, 40), (1000, 7)]));
        // Any spaces, another file's lines beside good ones, the better of two, the earlier of two times.
        let (kept, lost) = Kept::of("\u{feff}  5   40\r\n5 90\n5 80\nx\n1 100 123\n# won 5 9\n# won 5 7\n# won 5\n7 250\n").unwrap();
        assert_eq!((kept.percents, lost), (Percents::from([(5, 90), (7, 100)]), 2));
        assert_eq!((kept.notes.won, kept.notes.taken_over), (BTreeMap::from([(5, 7)]), false));
        assert!(Kept::of("1 100 123\n2 5 0\n").is_none() && Kept::of("# nothing yet\n").is_some());
    }

    #[test]
    fn what_is_new_goes_on_top_of_what_the_file_says() {
        let folder = std::env::temp_dir().join(format!("xiaohu-native-trophies-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join(FILE);
        assert_eq!(Kept::read(&file).unwrap(), Kept::default());
        std::fs::write(&file, CLASSICS).unwrap();
        let words = Notes { taken_over: false, won: BTreeMap::from([(3, 5), (18, 6)]) };
        let saved = save(&file, &Percents::from([(1, 50), (18, 100), (20, 3)]), &words, soon()).unwrap();
        assert_eq!(saved.raised, [(18, 100), (20, 3)]);
        assert!(saved.was_taken_over);
        assert_eq!(Kept::read(&file).unwrap(), saved.kept);
        assert_eq!(saved.kept.notes.won, BTreeMap::from([(3, 1_796_000_000), (18, 6)]), "the first time counts");
        // Somebody else writes: it is waited for, not written beside.
        let theirs = lock(&folder.join("achievements.lock"), soon()).unwrap();
        assert_eq!(save(&file, &Percents::from([(20, 9)]), &Notes::default(), Instant::now()).unwrap_err().kind(), ErrorKind::TimedOut);
        drop(theirs);
        // What nobody can read is kept under another name.
        std::fs::write(&file, "what is this\n").unwrap();
        save(&file, &Percents::from([(20, 9)]), &Notes::default(), soon()).unwrap();
        assert_eq!(Kept::read(&file).unwrap().percents, Percents::from([(20, 9)]));
        let mut names: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert!(names.len() == 3 && names[2].starts_with("achievements.txt.unreadable-"), "{names:?}");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
