//! Textures prepared before anybody plays (`xiaohu-native textures-ahead`). The program that makes the game's does it, for that has the code that reads the game's files and unpacks what
//! is in them (`native/`'s `system/textures_ahead.rs`): what it says, a JSON object a line, goes right through to whoever started this one. Here is how it is started, and how it makes
//! way for the game.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

/// The store's folder, in that for what can be made again; the file in it that whoever writes there holds; and the one that asks for an end (`native/` has the same).
const FOLDER: &str = "textures-ahead";
const WRITING: &str = "writing";
const STOP: &str = "stop";
/// So long the start of the game waits for that end.
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    State,
    Prepare,
    Check,
    Delete,
}

/// Which textures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    /// Those that are needed most, in so many GiB.
    Best(u64),
    Everything,
}

impl Choice {
    /// As that program wants it: in bytes.
    fn word(self) -> String {
        match self {
            Choice::Best(gigabytes) => (gigabytes << 30).to_string(),
            Choice::Everything => "everything".to_owned(),
        }
    }
}

/// The choice, and behind it so many GiB of the world: what the game's archives have (models, the map, collision).
fn words(choice: Option<Choice>, world: Option<u64>) -> String {
    match (choice, world) {
        (None, _) => "-".to_owned(),
        (Some(choice), None) => choice.word(),
        (Some(choice), Some(gigabytes)) => format!("{}+{}", choice.word(), gigabytes << 30),
    }
}

/// How it ended: 0, it is done; 3, something ended it, and it can go on; 1, it cannot be done.
pub(super) fn run(place: &super::Place, what: What, choice: Option<Choice>, world: Option<u64>) -> Result<i32> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // (A PC that goes to sleep in the middle of it would leave the player with half of it in the morning.)
    crate::host::keep_awake();
    let maker = place.folder.join(super::parts::MAKER);
    let word = match what {
        What::State => "state",
        What::Prepare => "prepare",
        What::Check => "check",
        What::Delete => "delete",
    };
    let mut other = Command::new(&maker);
    other.args(["textures-ahead", word]).arg(place.game.parent().context("the game's folder")?).arg(place.config.cache_dir.join(FOLDER));
    other.arg(words(choice, world)).arg(&place.program).arg(std::process::id().to_string());
    let ended = other.stdin(Stdio::null()).creation_flags(CREATE_NO_WINDOW).status().with_context(|| format!("starting {}", maker.display()))?;
    Ok(ended.code().unwrap_or(1))
}

/// That it could not even begin, in the words of that program.
pub(crate) fn failed(why: &str) -> String {
    let mut text = String::new();
    for letter in why.chars() {
        match letter {
            '"' | '\\' => text.extend(['\\', letter]),
            letter if letter < ' ' => text.push(' '),
            letter => text.push(letter),
        }
    }
    format!(r#"{{"ahead":"failed","why":"{text}"}}"#)
}

/// The game is about to begin: a preparation that is under way ends, and is waited for. (One that does not write yet sees by itself that the game runs.)
pub(super) fn make_way(cache: &Path) {
    let folder = cache.join(FOLDER);
    if !is_written(&folder) {
        return;
    }
    println!("native         textures are being prepared: that stops now, and can go on another time");
    let stop = folder.join(STOP);
    if std::fs::write(&stop, b"game").is_err() {
        return;
    }
    let began = Instant::now();
    while is_written(&folder) && began.elapsed() < PATIENCE {
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = std::fs::remove_file(stop);
}

/// Whether somebody writes to the store: nobody else can open that file for writing then.
fn is_written(folder: &Path) -> bool {
    const SHARING_VIOLATION: i32 = 32;
    std::fs::OpenOptions::new().write(true).open(folder.join(WRITING)).is_err_and(|why| why.raw_os_error() == Some(SHARING_VIOLATION))
}

#[cfg(test)]
mod tests {
    use super::super::tests::Scratch;
    use super::*;

    #[test]
    fn a_choice_is_told_in_bytes() {
        assert_eq!([Choice::Best(20), Choice::Everything].map(Choice::word), ["21474836480", "everything"]);
        assert_eq!([None, Some(50)].map(|world| words(Some(Choice::Everything), world)), ["everything", "everything+53687091200"]);
        assert_eq!([None, Some(50)].map(|world| words(None, world)), ["-", "-"]);
        assert_eq!(failed("\"a\\b\"\n"), r#"{"ahead":"failed","why":"\"a\\b\" "}"#);
    }

    /// The game waits until whoever prepares textures has let go of the store, and leaves nothing there that would stop the next one.
    #[test]
    fn a_preparation_makes_way_for_the_game() {
        use std::os::windows::fs::OpenOptionsExt;
        let at = Scratch::new("ahead");
        let folder = at.0.join(FOLDER);
        make_way(&at.0);
        assert!(!folder.exists(), "there is none, and nothing is made");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(WRITING), b"").unwrap();
        make_way(&at.0);
        let held = std::fs::OpenOptions::new().write(true).share_mode(0).open(folder.join(WRITING)).unwrap();
        let stop = folder.join(STOP);
        let ends = std::thread::spawn(move || {
            let began = Instant::now();
            while !stop.exists() && began.elapsed() < PATIENCE {
                std::thread::sleep(Duration::from_millis(5));
            }
            let said = std::fs::read(&stop).unwrap();
            std::thread::sleep(Duration::from_millis(50));
            drop(held);
            said
        });
        make_way(&at.0);
        assert_eq!(ends.join().unwrap(), b"game");
        assert!(!is_written(&folder) && !folder.join(STOP).exists());
    }
}
