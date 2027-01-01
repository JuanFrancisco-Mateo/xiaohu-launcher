//! `xiaohu-native.exe`: makes a Windows program of the player's own copy of the game and starts it ([`native`]).
//!
//! It is the launcher's helper: it asks nobody anything, waits for no key, opens no window and fetches nothing.
//!
//! - `config`: where Native keeps its things, `data_dir : <folder>` and `cache_dir : <folder>`. Changes nothing.
//! - `setup <game exe>`: makes what is missing. A line `step <n> <of> <label> <done> <total>` says how far it is, `steps done` that nothing is
//!   missing, `failed: <why>` why it stopped. It may be ended at any moment; the next one goes on there.
//! - `run <game exe> [--console series-s|series-x] [--execute]`: the same where something is missing, then the start. It ends with 0 once the game
//!   has begun.
//! - `textures-ahead <game exe> [--gb <1 to 1000> | --everything] [--world <1 to 250>] [--state | --check | --delete]`: unpacks the game's textures before anybody plays, those that are needed most
//!   or all of them, and says how far it is, a JSON object a line. It may be ended at any moment, too. It ends with 0 when it is done, and with 3 if it can go on. With `--world` so many
//!   GiB of what the game's archives have as well (models, the map, collision), those that are needed most.
//! - `pipeline-list <out> [--from <list>]... [--game <exe>] [--against <list>] [--carry]`: for us (`pipeline_list`).
//!
//! What it is told by its environment: `XIAOHU_NATIVE_GAME_DIR`, `XIAOHU_NATIVE_DATA_DIR`, `XIAOHU_NATIVE_CACHE_DIR`, `XIAOHU_NATIVE_HOME` (the
//! logs), `XIAOHU_NATIVE_TEXTURES_AHEAD_DIR` (another place for what is prepared), and `XIAOHU_NATIVE_LISTS`, folders with lists of pipelines somebody else made, between `;`: they are only read.
/// Rust's own `println!` ends the program where nobody hears it any more, so a launcher that is closed while the game gets ready would end that too, or
/// what comes behind the game's start. These take its place in all of this program.
macro_rules! println {
    ($($text:tt)*) => { xiaohu_native_core::aloud::out(format_args!($($text)*)) };
}
/// The same for `eprintln!`.
macro_rules! eprintln {
    ($($text:tt)*) => { xiaohu_native_core::aloud::err(format_args!($($text)*)) };
}

mod agility;
mod host;
mod native;
mod pipeline_list;
mod steps;

use std::alloc::{GlobalAlloc, Layout};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use mimalloc::MiMalloc;
use native::ahead::{Choice, What};

/// The translation of a hundred thousand programs asks for memory from all threads at once.
#[global_allocator]
static MEMORY: Memory = Memory;

/// Where Windows has none this process ends at once, by Rust's own way, and that looks like a crash of its own: so that is written down first.
struct Memory;

fn had(at: *mut u8, bytes: usize) -> *mut u8 {
    if at.is_null() {
        native::refused(bytes);
    }
    at
}

// SAFETY: its answers are mimalloc's.
unsafe impl GlobalAlloc for Memory {
    unsafe fn alloc(&self, of: Layout) -> *mut u8 {
        // SAFETY: the caller's.
        had(unsafe { MiMalloc.alloc(of) }, of.size())
    }

    unsafe fn alloc_zeroed(&self, of: Layout) -> *mut u8 {
        // SAFETY: the caller's.
        had(unsafe { MiMalloc.alloc_zeroed(of) }, of.size())
    }

    unsafe fn realloc(&self, at: *mut u8, of: Layout, bytes: usize) -> *mut u8 {
        // SAFETY: the caller's.
        had(unsafe { MiMalloc.realloc(at, of, bytes) }, bytes)
    }

    unsafe fn dealloc(&self, at: *mut u8, of: Layout) {
        // SAFETY: the caller's.
        unsafe { MiMalloc.dealloc(at, of) };
    }
}

/// The build's name (`XIAOHU_NATIVE_BUILD` when it was compiled), or "dev".
pub(crate) fn build_name() -> &'static str {
    option_env!("XIAOHU_NATIVE_BUILD").map(str::trim).filter(|name| !name.is_empty()).unwrap_or("dev")
}

fn commit() -> &'static str {
    option_env!("XIAOHU_NATIVE_COMMIT").map(str::trim).filter(|name| !name.is_empty()).unwrap_or("unknown")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Console {
    SeriesX,
    SeriesS,
}

impl Console {
    /// As `--console` and `XIAOHU_NATIVE_CONSOLE` name it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Console::SeriesX => "series-x",
            Console::SeriesS => "series-s",
        }
    }
}

/// What a command line asks for.
#[derive(Debug, PartialEq)]
enum Asked {
    Config,
    Setup { game: PathBuf },
    Run { game: PathBuf, console: Option<Console> },
    Ahead { game: PathBuf, what: What, choice: Option<Choice>, world: Option<u64> },
    List { out: PathBuf, from: Vec<PathBuf>, game: Option<PathBuf>, against: Option<PathBuf>, carry: bool },
}

const USAGE: &str = "xiaohu-native config | setup <the game's exe> | run <the game's exe> [--console series-s|series-x] [--execute] | textures-ahead <the game's exe> [--gb <number> | --everything] [--world <number>] [--state | --check | --delete]";

fn asked(given: Vec<std::ffi::OsString>) -> Result<Asked> {
    let mut given = given.into_iter();
    let what = given.next().context(USAGE)?;
    let (mut files, mut from, mut game, mut against, mut console, mut carry) = (Vec::new(), Vec::new(), None, None, None, false);
    let (mut does, mut choice, mut world) = (What::Prepare, None, None);
    while let Some(one) = given.next() {
        let word = one.to_string_lossy().into_owned();
        let (word, mut value) = match word.split_once('=') {
            Some((word, value)) if word.starts_with("--") => (word.to_owned(), Some(std::ffi::OsString::from(value))),
            _ => (word, None),
        };
        let mut value = || value.take().or_else(|| given.next()).with_context(|| format!("{word} wants a value"));
        match &*word {
            // (What the launcher says for both engines.)
            "--execute" => {}
            "--console" => {
                let name = value()?;
                console = Some(match &*name.to_string_lossy() {
                    "series-x" => Console::SeriesX,
                    "series-s" => Console::SeriesS,
                    other => bail!("no such console: {other}"),
                });
            }
            "--from" => from.push(value()?.into()),
            "--game" => game = Some(value()?.into()),
            "--against" => against = Some(value()?.into()),
            "--carry" => carry = true,
            "--gb" => {
                let number = value()?.to_string_lossy().trim().parse::<u64>().ok().filter(|number| (1..=1000).contains(number));
                choice = Some(Choice::Best(number.context("--gb wants a whole number from 1 to 1000")?));
            }
            "--everything" => choice = Some(Choice::Everything),
            "--world" => {
                let number = value()?.to_string_lossy().trim().parse::<u64>().ok().filter(|number| (1..=250).contains(number));
                world = Some(number.context("--world wants a whole number from 1 to 250")?);
            }
            "--state" => does = What::State,
            "--check" => does = What::Check,
            "--delete" => does = What::Delete,
            word if word.starts_with("--") => bail!("unknown option {word}\n{USAGE}"),
            _ => files.push(PathBuf::from(one)),
        }
    }
    let one = |files: Vec<PathBuf>| match <[PathBuf; 1]>::try_from(files) {
        Ok([file]) => Ok(file),
        Err(_) => bail!(USAGE),
    };
    Ok(match &*what.to_string_lossy() {
        "config" => Asked::Config,
        "setup" => Asked::Setup { game: one(files)? },
        "run" => Asked::Run { game: one(files)?, console },
        "textures-ahead" => {
            if does == What::Prepare && choice.is_none() {
                bail!("which textures? --gb <number> or --everything");
            }
            if world.is_some() && choice.is_none() && matches!(does, What::Prepare | What::State) {
                bail!("--world goes with --gb <number> or --everything");
            }
            Asked::Ahead { game: one(files)?, what: does, choice, world }
        }
        "pipeline-list" => Asked::List { out: one(files)?, from, game, against, carry },
        other => bail!("unknown command {other}\n{USAGE}"),
    })
}

/// Does it. With what this process ends.
fn does(asked: Asked) -> Result<ExitCode> {
    match asked {
        Asked::Ahead { game, what, choice, world } => {
            // (Whoever reads its lines hears from it alone, also why it could not begin.)
            let code = native::textures_ahead(&game, what, choice, world).unwrap_or_else(|why| {
                println!("{}", native::ahead::failed(&format!("{why:#}")));
                1
            });
            return Ok(ExitCode::from(u8::try_from(code).unwrap_or(1)));
        }
        Asked::Config => {
            let config = xiaohu_native_core::Config::load()?;
            println!("data_dir : {}", config.data_dir.display());
            println!("cache_dir : {}", config.cache_dir.display());
        }
        Asked::List { out, from, game, against, carry } => pipeline_list::run(&out, from, game, against.as_deref(), carry)?,
        Asked::Setup { game } => {
            println!("xiaohu-native  {} {}", build_name(), commit());
            native::setup(&game)?;
        }
        Asked::Run { game, console } => {
            println!("xiaohu-native  {} {}", build_name(), commit());
            native::run(&game, console)?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    // (What a start has done in processes of their own.)
    if let Some(code) = native::helper() {
        return ExitCode::from(u8::try_from(code).unwrap_or(1));
    }
    xiaohu_native_core::logging::init();
    match asked(std::env::args_os().skip(1).collect()).and_then(does) {
        Ok(code) => code,
        Err(why) => {
            println!("{}{}", steps::FAILED, format!("{why:#}").replace(['\r', '\n'], " "));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(all: &[&str]) -> Result<Asked> {
        asked(all.iter().map(|one| (*one).into()).collect())
    }

    #[test]
    fn the_launchers_lines_are_understood() {
        let game = PathBuf::from(r"D:\Games\a game.exe");
        assert_eq!(of(&["config"]).unwrap(), Asked::Config);
        assert_eq!(of(&["setup", r"D:\Games\a game.exe"]).unwrap(), Asked::Setup { game: game.clone() });
        assert_eq!(of(&["run", r"D:\Games\a game.exe", "--console", "series-s", "--execute"]).unwrap(), Asked::Run { game: game.clone(), console: Some(Console::SeriesS) });
        assert_eq!(of(&["run", "--execute", "--console=series-x", r"D:\Games\a game.exe"]).unwrap(), Asked::Run { game, console: Some(Console::SeriesX) });
        let ahead = |more: &[&str]| of(&[&["textures-ahead", r"D:\Games\a game.exe"][..], more].concat());
        for (more, what, choice) in [
            (&["--gb", "20"][..], What::Prepare, Some(Choice::Best(20))),
            (&["--everything"][..], What::Prepare, Some(Choice::Everything)),
            (&["--state"][..], What::State, None),
            (&["--gb=10", "--state"][..], What::State, Some(Choice::Best(10))),
            (&["--check"][..], What::Check, None),
            (&["--delete"][..], What::Delete, None),
        ] {
            assert_eq!(ahead(more).unwrap(), Asked::Ahead { game: PathBuf::from(r"D:\Games\a game.exe"), what, choice, world: None }, "{more:?}");
        }
        let both = ahead(&["--gb", "20", "--world", "50"]).unwrap();
        assert_eq!(both, Asked::Ahead { game: PathBuf::from(r"D:\Games\a game.exe"), what: What::Prepare, choice: Some(Choice::Best(20)), world: Some(50) });
        assert!([&["--world", "50"][..], &["--world", "50", "--state"], &["--everything", "--world"], &["--everything", "--world", "0"], &["--everything", "--world", "251"]].iter().all(|more| ahead(more).is_err()));
        assert!([&[][..], &["--gb"], &["--gb", "0"], &["--gb", "1.5"], &["--gb", "all"]].iter().all(|more| ahead(more).is_err()));
        for wrong in [&[][..], &["run"], &["setup", "a", "b"], &["run", "a", "--console"], &["run", "a", "--console", "ps5"], &["get-dlss"], &["run", "a", "--strict"]] {
            assert!(of(wrong).is_err(), "{wrong:?}");
        }
    }
}
