//! A choice that may end the game is marked while it is tried, and taken back at the next start if the game ended badly in it (`docs/PC_SYSTEM.md`, "Choices
//! being tried").
//!
//! `XIAOHU_NATIVE_TRY_CHOICES=1` (off by itself: nothing is read or written). Some rows bring in a library of somebody else's or make the picture's targets
//! anew ([`LIBRARIES`], [`SIZES`]). Who chose one of them that ends the game at every start could not get back to the menu to choose otherwise. So a note
//! beside the player's settings holds with which values a start has come into the world and stayed there for [`LASTS`]. Other values are tried: they are in
//! the note, on the disk, before anybody hears of them, until they have lasted as long or the game has ended well. Where they are still there at the next
//! start, that start puts back the values that worked, in the player's file too, and says so.
//!
//! It never goes round in circles: what is put back is not tried again, and the same choice made once more is a new one. Where no start has worked yet,
//! nobody knows what to go back to, and one bad end may have had any cause: after two in a row the libraries' rows go to what needs none of them, and the
//! picture's size stays (the screen's own may be larger still).
//!
//! The upscalers' libraries are looked for at every start, whatever is chosen. A mark of its own stands while that is done: if the game ends there, they stay
//! out with this version, and the engine's own upscaler draws, until the player chooses an upscaler again.
//!
//! What a variable holds is not the player's to change here, and is neither tried nor put back. In a safe start (`safe_start.rs`) all of this rests, and the
//! note waits for the start after it. (No part that takes turns: it does nothing for a frame.)
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use xiaohu_native_core::i18n;

use super::{OWN, Opt, Setting, VERSION, When, choice, file, keep, options, read};

const SWITCH: &str = "XIAOHU_NATIVE_TRY_CHOICES";
/// The note, beside the player's settings.
const NOTE: &str = "choices-tried.txt";
/// The world has to be drawn for so long without a break, and a choice has worked.
const LASTS: Duration = Duration::from_secs(20);
/// So many bad ends in a row where nobody knows what has worked.
const ENOUGH: u32 = 2;

/// Rows that bring in a library, or have the screen shown to in another way.
const LIBRARIES: [&str; 10] =
    ["upscaler", "dlss_preset", OWN_FSR, "ray_reconstruction", "rr_preset", "rr_raw", "frame_generation", "frame_generator", "hdr", "neural_rendering"];
/// Rows that say how large the pictures are. (Only put back where it is known what has worked.)
const SIZES: [&str; 4] = ["resolution", "aspect_ratio", "supersampling", "upscaler_mode"];
const UPSCALER: &str = "upscaler";
/// The one row by which another library is loaded with the upscalers' at the start.
const OWN_FSR: &str = "fsr4_int8";
/// Nobody chose.
const NOBODY: &str = "-";
/// Brings in nothing, in any of the rows.
const OFF: &str = "off";

/// Rows and their values, as the file names them.
type Words = BTreeMap<String, String>;

/// What the file says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Note {
    /// With these a start has come into the world.
    worked: Words,
    /// These are being tried now.
    tried: Words,
    /// What each of those goes back to, where that is known.
    back: Words,
    /// Bad ends in a row before this run with something tried.
    ends: u32,
    /// The upscalers' libraries are being looked for.
    loading: bool,
    /// They stay out with this version.
    out: Option<String>,
}

/// A row that goes back: its name, what was tried, and what it is to be.
#[derive(Debug, PartialEq, Eq)]
struct Back {
    key: String,
    tried: String,
    to: String,
}

impl Note {
    fn read(text: &str) -> Note {
        let mut note = Note::default();
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')).map(|(key, value)| (key.trim(), value.trim())) {
            match key.split_once('.') {
                Some(("worked", row)) => _ = note.worked.insert(row.into(), value.into()),
                Some(("tried", row)) => _ = note.tried.insert(row.into(), value.into()),
                Some(("back", row)) => _ = note.back.insert(row.into(), value.into()),
                None if key == "ends" => note.ends = value.parse().unwrap_or(0),
                None if key == "loading" => note.loading = value == "1",
                None if key == "out" && !value.is_empty() => note.out = Some(value.into()),
                _ => {}
            }
        }
        note
    }

    fn text(&self) -> String {
        let mut text = format!("ends={}\nloading={}\n", self.ends, u8::from(self.loading));
        if let Some(version) = &self.out {
            text += &format!("out={version}\n");
        }
        for (what, words) in [("worked", &self.worked), ("tried", &self.tried), ("back", &self.back)] {
            for (row, word) in words {
                text += &format!("{what}.{row}={word}\n");
            }
        }
        text
    }

    /// A start reads the note of the run before: what goes back now, and whether the upscalers' libraries stay out from now on.
    fn after(&mut self, version: &str) -> (Vec<Back>, bool) {
        // (Another version may have mended it, or brought other libraries.)
        self.out.take_if(|of| of != version);
        let loading = std::mem::take(&mut self.loading);
        // (Nothing that was chosen is why, but for a library of the player's own, which comes in there.)
        let by_choice = self.tried.contains_key(OWN_FSR);
        if loading && !by_choice {
            self.out = Some(version.into());
            return (Vec::new(), true);
        }
        if self.tried.is_empty() {
            return (Vec::new(), false);
        }
        self.ends = self.ends.saturating_add(1);
        let known = self.tried.keys().all(|row| self.back.contains_key(row));
        if !(known || loading) && self.ends < ENOUGH {
            return (Vec::new(), false);
        }
        self.ends = 0;
        let (tried, mut back) = (std::mem::take(&mut self.tried), std::mem::take(&mut self.back));
        let goes = tried.into_iter().filter(|(row, _)| !loading || row == OWN_FSR).map(|(key, tried)| {
            // (The best upscaler there is would be a library's again.)
            let unknown = if key == UPSCALER || key == OWN_FSR { OFF } else { NOBODY };
            let to = back.remove(&key).unwrap_or_else(|| unknown.to_owned());
            Back { key, tried, to }
        });
        (goes.filter(|row| row.tried != row.to).collect(), false)
    }

    /// The game begins with these values.
    fn begins(&mut self, now: &Words) {
        let is_tried = |(row, word): &(&String, &String)| {
            word.as_str() != OFF
                && match self.worked.get(*row) {
                    Some(worked) => worked != *word,
                    None => word.as_str() != NOBODY && LIBRARIES.contains(&row.as_str()),
                }
        };
        self.tried = now.iter().filter(is_tried).map(|(row, word)| (row.clone(), word.clone())).collect();
        self.back = self.tried.keys().filter_map(|row| Some((row.clone(), self.worked.get(row)?.clone()))).collect();
    }

    /// The player chooses `word` for a row that had another one until now, and it counts at once.
    fn chosen(&mut self, row: &str, word: &str, had: &str) {
        self.tried.remove(row);
        let before = self.back.remove(row);
        let back = self.worked.get(row).cloned().or(before).unwrap_or_else(|| had.to_owned());
        if word != OFF && word != back {
            self.tried.insert(row.into(), word.into());
            self.back.insert(row.into(), back);
        }
    }

    /// The world has been there for long enough. `began`: what the game began with and still has.
    fn lasted(&mut self, began: &Words) {
        self.worked.extend(began.iter().map(|(row, word)| (row.clone(), word.clone())));
        self.let_go();
        self.ends = 0;
    }

    /// Nothing that is tried is to blame for an end from here on.
    fn let_go(&mut self) {
        self.tried.clear();
        self.back.clear();
        self.loading = false;
    }
}

struct Run {
    file: PathBuf,
    note: Note,
    /// The note as it lies on the disk.
    written: Note,
    /// What the game began with, without what was changed since.
    began: Words,
    /// What this start has put back.
    put_back: Vec<&'static Setting>,
    /// The upscalers' libraries stay out from this start on.
    first_without: bool,
}

static RUN: Mutex<Option<Run>> = Mutex::new(None);
/// Something is being tried, or the note lacks what the game runs with.
static WAITS: AtomicBool = AtomicBool::new(false);
/// How often the player has chosen: what lasted before the last time says nothing of it.
static CHOICES: AtomicU32 = AtomicU32::new(0);

fn run() -> MutexGuard<'static, Option<Run>> {
    RUN.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Run {
    /// All of it is on the disk when this comes back: the PC may go down with the game. Without a note the game goes on as ever.
    fn writes(&mut self) {
        if self.note == self.written {
            return;
        }
        let new = self.file.with_extension("txt.new");
        let done = (|| {
            let mut to = std::fs::File::create(&new)?;
            std::io::Write::write_all(&mut to, self.note.text().as_bytes())?;
            to.sync_all()?;
            drop(to);
            std::fs::rename(&new, &self.file)
        })();
        match done {
            Ok(()) => self.written = self.note.clone(),
            Err(why) => tracing::warn!("choices: {} is not written, so the next start may not know how this one went: {why}", self.file.display()),
        }
    }
}

fn is_watched(key: &str) -> bool {
    LIBRARIES.contains(&key) || SIZES.contains(&key)
}

/// What a row is now, in the note's words; none: it is not one of these, or a variable holds it.
pub(super) fn word(o: &Opt) -> Option<String> {
    (is_watched(o.def.key) && o.env.is_none()).then(|| o.value().map_or_else(|| NOBODY.to_owned(), |value| o.text(value)))
}

/// What the file is to say so that the row is `to` again.
fn line(o: &Opt, to: &str) -> String {
    let of_classic = o.classic.map(|value| o.text(value));
    if of_classic.as_deref() == Some(to) {
        // (So the launcher still has a say in it.)
        "default".into()
    } else if to != NOBODY && choice(o.def, to).flatten().is_some() {
        to.into()
    } else if of_classic.is_some() {
        OWN.into()
    } else {
        "default".into()
    }
}

/// Puts the rows back in the player's file: those that it was done for. One that is something else by now was chosen since, and stays.
fn puts_back(path: &Path, rows: &[Back]) -> Vec<&'static Setting> {
    let text = read(path).ok().flatten().unwrap_or_default();
    let opts = options(path, &file::File::parse(&text));
    let mut done = Vec::new();
    for row in rows {
        let Some(o) = opts.iter().find(|o| o.def.key == row.key).filter(|o| word(o).as_deref() == Some(row.tried.as_str())) else { continue };
        let to = line(o, &row.to);
        match keep(path, o.def, &to) {
            Ok(()) => {
                tracing::warn!("choices: the game ended badly while {} = {} was tried: it is {to} again, and can be chosen anew", row.key, row.tried);
                done.push(o.def);
            }
            Err(why) => tracing::warn!("choices: the game ended badly while {} = {} was tried, but {to} is not kept in the file: {why}", row.key, row.tried),
        }
    }
    done
}

/// Before anybody reads the player's settings (`path`), and behind the safe start.
pub(crate) fn begins(path: &Path) {
    if !xiaohu_native_core::switch::on(SWITCH) || crate::safe_start::is_safe() {
        return;
    }
    let file = path.with_file_name(NOTE);
    let written = std::fs::read_to_string(&file).map(|text| Note::read(&text)).unwrap_or_default();
    let mut note = written.clone();
    let (rows, first_without) = note.after(VERSION.trim());
    if first_without {
        tracing::warn!("choices: the last run ended while the upscalers' libraries were looked for: they stay out with this version until an upscaler is chosen in F1");
    }
    let put_back = if rows.is_empty() { Vec::new() } else { puts_back(path, &rows) };
    *run() = Some(Run { file, note, written, began: Words::new(), put_back, first_without });
}

/// The settings are read: what of them is new is tried from here on.
pub(super) fn are_read(opts: &[Opt]) {
    let mut run = run();
    let Some(run) = run.as_mut() else { return };
    run.began = opts.iter().filter_map(|o| Some((o.def.key.to_owned(), word(o)?))).collect();
    run.note.begins(&run.began);
    if !run.note.tried.is_empty() {
        let tried: Vec<_> = run.note.tried.iter().map(|(row, word)| format!("{row} = {word}")).collect();
        tracing::info!("choices: no start has lasted with {} yet: if this one ends badly before the world was there for {} s, that counts against it", tried.join(", "), LASTS.as_secs());
    }
    run.writes();
    let is_new = run.began.iter().any(|(row, word)| run.note.worked.get(row) != Some(word));
    WAITS.store(is_new, Relaxed);
}

/// The player has chosen for `o`, which had the word `had`, and nobody has heard of it yet.
pub(super) fn chosen(o: &Opt, had: Option<String>) {
    let mut run = run();
    let Some(run) = run.as_mut() else { return };
    if o.def.key == UPSCALER && run.note.out.take().is_some() {
        tracing::info!("choices: an upscaler is chosen: the next start looks for the upscalers' libraries again");
        run.writes();
    }
    // (What counts from the next start on is tried there.)
    if matches!(o.def.when, When::Start(_)) {
        return;
    }
    let (Some(had), Some(word)) = (had, word(o)) else { return };
    if had == word {
        return;
    }
    run.began.remove(o.def.key);
    run.note.chosen(o.def.key, &word, &had);
    run.writes();
    CHOICES.fetch_add(1, Relaxed);
    WAITS.store(true, Relaxed);
}

/// Whether the upscalers' libraries stay out of this start. If not, they are looked for now, and [`libraries_are_in`] follows.
pub(crate) fn libraries_stay_out() -> bool {
    let mut run = run();
    let Some(run) = run.as_mut() else { return false };
    if run.note.out.is_some() {
        tracing::warn!("choices: the upscalers' libraries stay out (an earlier start ended while they were looked for); choose an upscaler in F1 and the next start looks again");
        return true;
    }
    run.note.loading = true;
    run.writes();
    false
}

pub(crate) fn libraries_are_in() {
    if let Some(run) = run().as_mut() {
        run.note.loading = false;
        run.writes();
    }
}

/// A frame is over; `world`: it was one of the world's. (On the engine's thread: the disk is another's business.)
pub(crate) fn frame(world: bool) {
    static SINCE: Mutex<Option<(u32, Instant)>> = Mutex::new(None);
    if !WAITS.load(Relaxed) {
        return;
    }
    let mut since = SINCE.lock().unwrap_or_else(PoisonError::into_inner);
    let choices = CHOICES.load(Relaxed);
    match *since {
        _ if !world => *since = None,
        Some((of, at)) if of == choices => {
            if at.elapsed() >= LASTS {
                *since = None;
                WAITS.store(false, Relaxed);
                // (Asked for, but not at work: it has shown nothing yet, and the next start tries it again.)
                let generated = crate::render::frames::with_generated().is_some();
                if let Err(why) = std::thread::Builder::new().name("pc-settings".into()).spawn(move || have_lasted(choices, generated)) {
                    tracing::warn!("choices: that they work is not written down: {why}");
                }
            }
        }
        _ => *since = Some((choices, Instant::now())),
    }
}

fn have_lasted(choices: u32, generated: bool) {
    let mut run = run();
    let Some(run) = run.as_mut() else { return };
    // (Another one was made meanwhile, and waits itself.)
    if CHOICES.load(Relaxed) != choices {
        return;
    }
    if !generated {
        run.began.retain(|row, word| !row.starts_with("frame_generat") || [OFF, NOBODY].contains(&word.as_str()));
    }
    run.note.lasted(&run.began);
    run.writes();
}

/// For the end of the process: whoever has the note now may never give it back.
fn soon(then: impl FnOnce(&mut Run)) {
    for _ in 0..20 {
        let mut run = match RUN.try_lock() {
            Ok(run) => run,
            Err(TryLockError::Poisoned(run)) => run.into_inner(),
            Err(TryLockError::WouldBlock) => {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
        };
        if let Some(run) = run.as_mut() {
            then(run);
            run.writes();
        }
        return;
    }
}

/// The process ends with this code.
pub(crate) fn ended(code: u32) {
    const BY_THE_CONSOLE: u32 = 0xC000_013A;
    if [0, BY_THE_CONSOLE].contains(&code) {
        soon(|run| {
            run.note.let_go();
            run.note.ends = 0;
        });
    }
}

/// The game ends for something else: it could not begin and has said why, or it crashed in a mod's own code.
pub(crate) fn not_to_blame() {
    soon(|run| run.note.let_go());
}

/// What the player reads once the game is there: over which head, and the words.
pub(crate) fn notice() -> Option<(String, String)> {
    let run = run();
    let run = run.as_ref()?;
    let names = run.put_back.iter().map(|def| i18n::lookup(&format!("setting.{}.label", def.key)).unwrap_or(def.label)).collect::<Vec<_>>().join(", ");
    let rows = (!names.is_empty()).then(|| i18n::format("start.tried.text", &[&names]));
    let libraries = run.first_without.then(|| i18n::text("start.tried.libraries").to_owned());
    let words: Vec<String> = rows.into_iter().chain(libraries).collect();
    (!words.is_empty()).then(|| (i18n::text("start.tried.head").to_owned(), words.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(all: &[(&str, &str)]) -> Words {
        all.iter().map(|(row, word)| (row.to_string(), word.to_string())).collect()
    }

    fn back(key: &str, tried: &str, to: &str) -> Back {
        Back { key: key.into(), tried: tried.into(), to: to.into() }
    }

    /// The next start, as it reads what the run before has left on the disk.
    fn next(note: &Note) -> Note {
        Note::read(&note.text())
    }

    #[test]
    fn a_note_is_read_as_it_was_written() {
        let note = Note {
            worked: words(&[("upscaler", "dlss"), ("resolution", "2560x1440")]),
            tried: words(&[("upscaler", "fsr")]),
            back: words(&[("upscaler", "dlss")]),
            ends: 1,
            loading: true,
            out: Some("4.3.1".into()),
        };
        assert_eq!(next(&note), note);
        assert_eq!(next(&Note::default()), Note::default());
        for text in ["", "\0\0\0", "ends=x\nloading\nwhat.upscaler=dlss\nout=\n"] {
            assert_eq!(Note::read(text), Note::default(), "{text:?}");
        }
    }

    #[test]
    fn what_ended_the_game_goes_back_to_what_worked_and_only_that() {
        let good = words(&[("upscaler", "dlss"), ("resolution", "2560x1440"), ("hdr", "off")]);
        let mut note = Note::default();
        note.lasted(&good);
        // Nothing new: nothing is marked, and a crash counts against nothing.
        note.begins(&good);
        assert!(note.tried.is_empty());
        assert_eq!(next(&note).after("1"), (Vec::new(), false));
        // Another size and HDR at the next start, which ends badly.
        note.begins(&words(&[("upscaler", "dlss"), ("resolution", "3840x2160"), ("hdr", "on")]));
        let mut after = next(&note);
        assert_eq!(after.after("1").0, [back("hdr", "on", "off"), back("resolution", "3840x2160", "2560x1440")]);
        // No circles: what is back is not tried.
        after.begins(&good);
        assert!(after.tried.is_empty() && after.ends == 0);
    }

    #[test]
    fn a_choice_in_the_menu_goes_back_to_what_was_there() {
        let mut note = Note::default();
        note.chosen("ray_reconstruction", "on", "off");
        assert_eq!(next(&note).after("1").0, [back("ray_reconstruction", "on", "off")]);
        // One after the other: to the one before all of them.
        note.chosen("upscaler", "fsr", "dlss");
        note.chosen("upscaler", "-", "fsr");
        assert_eq!(note.back["upscaler"], "dlss");
        // Back by hand, or off: nothing is tried any more.
        note.chosen("upscaler", "dlss", "-");
        note.chosen("ray_reconstruction", "off", "on");
        assert!(note.tried.is_empty() && note.back.is_empty());
        // What has worked goes before what was there.
        note.worked = words(&[("frame_generation", "2x")]);
        note.chosen("frame_generation", "4x", "3x");
        assert_eq!(note.back["frame_generation"], "2x");
    }

    #[test]
    fn a_good_end_or_twenty_seconds_of_the_world_take_the_mark_away() {
        let now = words(&[("upscaler", "fsr")]);
        let mut note = Note { worked: words(&[("upscaler", "dlss")]), ends: 1, ..Note::default() };
        note.begins(&now);
        note.let_go();
        assert_eq!(next(&note).after("1"), (Vec::new(), false));
        // (It has not worked yet, so the next start tries it again.)
        note.begins(&now);
        assert_eq!(note.tried, now);
        note.lasted(&now);
        note.begins(&now);
        assert!(note.tried.is_empty() && note.worked == now && note.ends == 0);
    }

    #[test]
    fn where_nothing_is_known_it_takes_two_bad_ends_and_the_size_stays() {
        let now = words(&[("upscaler", "fsr"), ("frame_generation", "2x"), ("resolution", "1920x1080"), ("hdr", "-")]);
        let mut note = Note::default();
        note.begins(&now);
        assert_eq!(note.tried, words(&[("upscaler", "fsr"), ("frame_generation", "2x")]));
        let mut second = next(&note);
        assert_eq!(second.after("1"), (Vec::new(), false));
        second.begins(&now);
        // (Not to the best upscaler there is: that is a library's again.)
        assert_eq!(next(&second).after("1").0, [back("frame_generation", "2x", "-"), back("upscaler", "fsr", "off")]);
    }

    #[test]
    fn libraries_that_end_the_game_stay_out_with_this_version() {
        let mut note = Note { loading: true, tried: words(&[("resolution", "3840x2160")]), ..Note::default() };
        assert_eq!(note.after("1"), (Vec::new(), true));
        assert_eq!((note.out.as_deref(), note.ends), (Some("1"), 0));
        assert!(!next(&note).after("1").1);
        note.let_go();
        assert_eq!(note.out.as_deref(), Some("1"));
        note.after("2");
        assert_eq!(note.out, None);
        // The player's own FSR is why, where it is new: that goes, and the others come in again.
        let mut note = Note { loading: true, tried: words(&[(OWN_FSR, "on"), ("hdr", "on")]), ..Note::default() };
        assert_eq!(note.after("1"), (vec![back(OWN_FSR, "on", "off")], false));
        assert_eq!(note.out, None);
    }

    #[test]
    fn the_players_file_has_it_and_a_later_choice_stays() {
        let at = std::env::temp_dir().join(format!("xiaohu-native-tries-{}", std::process::id()));
        std::fs::create_dir_all(&at).unwrap();
        let path = at.join("settings.ini");
        std::fs::write(&path, "neural_rendering = on\nrr_preset = e\nvignette = on\n").unwrap();
        let rows = [back("neural_rendering", "on", "off"), back("rr_preset", "d", "-")];
        let done: Vec<_> = puts_back(&path, &rows).iter().map(|def| def.key).collect();
        assert_eq!(done, ["neural_rendering"]);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(["neural_rendering = off", "rr_preset = e", "vignette = on"].iter().all(|line| text.contains(line)), "{text}");
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn a_row_goes_back_to_its_word_to_the_launchers_or_to_nobodys() {
        let path = std::env::temp_dir().join("xiaohu-native-no-such-folder").join("settings.ini");
        let mut opts = options(&path, &file::File::parse(""));
        let o = opts.iter_mut().find(|o| o.def.key == "neural_rendering").unwrap();
        o.classic = None;
        assert_eq!(["off", NOBODY, "what"].map(|to| line(o, to)), ["off", "default", "default"]);
        o.classic = Some(1.0);
        assert_eq!(["on", "off", NOBODY].map(|to| line(o, to)), ["default", "off", OWN]);
    }

    #[test]
    fn what_it_names_is_there() {
        for key in LIBRARIES.into_iter().chain(SIZES) {
            assert!(super::super::is_one(key), "{key}");
        }
        for key in ["start.tried.head", "start.tried.text", "start.tried.libraries"] {
            assert!(i18n::lookup(key).is_some(), "{key}");
        }
        assert!(i18n::text("start.tried.text").contains("{0}"));
    }
}
