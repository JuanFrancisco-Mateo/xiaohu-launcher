//! `xiaohu-native.exe`: makes a Windows program of the player's own copy of the game and starts it ([`native`]).
//!
//! It is the launcher's helper: it asks nobody anything, waits for no key, opens no window and fetches nothing.
//!
//! - `config`: where Native keeps its things, `data_dir : <folder>` and `cache_dir : <folder>`. Changes nothing.
//! - `setup <game exe>`: makes what is missing. A line `step <n> <of> <label> <done> <total>` says how far it is, `steps done` that nothing is
//!   missing, `failed: <why>` why it stopped. It may be ended at any moment; the next one goes on there.
//! - `run <game exe> [--console series-s|series-x] [--execute]`: the same where something is missing, then the start. It ends with 0 once the game
//!   has begun.
//! - `pipeline-list <out> [--from <list>]... [--game <exe>] [--against <list>] [--carry]`: for us (`pipeline_list`).
//!
//! What it is told by its environment: `XIAOHU_NATIVE_GAME_DIR`, `XIAOHU_NATIVE_DATA_DIR`, `XIAOHU_NATIVE_CACHE_DIR`, `XIAOHU_NATIVE_HOME` (the
//! logs), and `XIAOHU_NATIVE_LISTS`, folders with lists of pipelines somebody else made, between `;`: they are only read.
mod agility;
mod host;
mod native;
mod pipeline_list;
mod steps;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};

/// The translation of a hundred thousand programs asks for memory from all threads at once.
#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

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
    List { out: PathBuf, from: Vec<PathBuf>, game: Option<PathBuf>, against: Option<PathBuf>, carry: bool },
}

const USAGE: &str = "xiaohu-native config | setup <the game's exe> | run <the game's exe> [--console series-s|series-x] [--execute]";

fn asked(given: Vec<std::ffi::OsString>) -> Result<Asked> {
    let mut given = given.into_iter();
    let what = given.next().context(USAGE)?;
    let (mut files, mut from, mut game, mut against, mut console, mut carry) = (Vec::new(), Vec::new(), None, None, None, false);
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
        "pipeline-list" => Asked::List { out: one(files)?, from, game, against, carry },
        other => bail!("unknown command {other}\n{USAGE}"),
    })
}

fn does(asked: Asked) -> Result<()> {
    match asked {
        Asked::Config => {
            let config = xiaohu_native_core::Config::load()?;
            println!("data_dir : {}", config.data_dir.display());
            println!("cache_dir : {}", config.cache_dir.display());
            Ok(())
        }
        Asked::List { out, from, game, against, carry } => pipeline_list::run(&out, from, game, against.as_deref(), carry),
        Asked::Setup { game } => {
            println!("xiaohu-native  {} {}", build_name(), commit());
            native::setup(&game)
        }
        Asked::Run { game, console } => {
            println!("xiaohu-native  {} {}", build_name(), commit());
            native::run(&game, console)
        }
    }
}

fn main() -> ExitCode {
    // (What a start has done in processes of their own.)
    if let Some(code) = native::helper() {
        return ExitCode::from(u8::try_from(code).unwrap_or(1));
    }
    xiaohu_native_core::logging::init();
    match asked(std::env::args_os().skip(1).collect()).and_then(does) {
        Ok(()) => ExitCode::SUCCESS,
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
        for wrong in [&[][..], &["run"], &["setup", "a", "b"], &["run", "a", "--console"], &["run", "a", "--console", "ps5"], &["get-dlss"], &["run", "a", "--strict"]] {
            assert!(of(wrong).is_err(), "{wrong:?}");
        }
    }
}
