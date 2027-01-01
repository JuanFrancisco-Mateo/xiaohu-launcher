//! One tracing setup for every binary.
//!
//! Filter with `XIAOHU_NATIVE_LOG` (falls back to `RUST_LOG`), e.g.
//! `XIAOHU_NATIVE_LOG=xiaohu_native_loader=trace,info`. A plain release build logs info
//! and above whatever the filter asks for; a build with the `diagnostics`
//! feature can log every level and by default logs the layer's own debug
//! lines too. Set `XIAOHU_NATIVE_LOG_FILE` to an absolute path to mirror the same
//! events to a plain-text file, replacing the previous run's log. If that
//! file cannot be made, `logs\native.log` beside the program takes its place.
//!
//! # Levels
//!
//! - `error`: something failed and has consequences the layer cannot
//!   cover (the device is removed, a call with no fallback fails).
//! - `warn`: something went wrong or is not supported and the layer fell
//!   back in a way that may show (a feature refused, a file missing, a view
//!   left null). Once per kind, with a count if it repeats; never for an
//!   expected event.
//! - `info`, what a release build shows: what is running (build, console,
//!   title, device, the settings and switches in effect, the upscaler),
//!   milestones (the world is running, the title exited), and the periodic
//!   frame line with the presents' timing. A few dozen lines at the start,
//!   then a few lines each report.
//! - `debug`, what a diagnostics build shows: the periodic reports of
//!   counters, once-per-kind notes, the debugging switches' states, and
//!   events that come at most a few hundred times a run.
//! - `trace`: one line per object, call or frame beyond that; shown only
//!   when `XIAOHU_NATIVE_LOG` asks for it.
//!
//! # Form
//!
//! - A message starts with its subject and a colon (`copy queue: ...`,
//!   `pipelines: ...`): the thing it is about, in plain words, not the
//!   module, which the target already names.
//! - Then what happened, in plain words. A report says what it counts and
//!   over what (`per frame`, `since the last line`).
//! - Every number has a label and a unit (`sent 12.3 MB/frame`,
//!   `waited 0.4 ms`); identifiers are fields (`hash=...`).
//! - No history and no commentary: no "as before", run names, or why the
//!   code is as it is. That is for comments.
//! - A count that shows a wrong premise when it is not 0 says `expected 0`.
//! - A long report continues on lines indented two spaces; no line much
//!   past 200 characters.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use crate::log_behind::{AT_THE_END, Behind};
pub use crate::log_behind::{go as write_behind, stop as write_at_once, written};

/// The most verbose level this build can log.
const CAP: LevelFilter = if cfg!(feature = "diagnostics") {
    LevelFilter::TRACE
} else {
    LevelFilter::INFO
};

/// The filter without `XIAOHU_NATIVE_LOG`: info, and in a diagnostics build the
/// debug lines of the layer's own crates (every target starting `xiaohu-native`).
const DEFAULT: &str = if cfg!(feature = "diagnostics") {
    "info,xiaohu-native=debug"
} else {
    "info"
};

pub fn init() {
    let filter = std::env::var("XIAOHU_NATIVE_LOG")
        .or_else(|_| std::env::var("RUST_LOG"))
        .ok()
        .and_then(|v| EnvFilter::try_new(v).ok())
        .unwrap_or_else(|| EnvFilter::new(DEFAULT));
    let wanted = std::env::var_os("XIAOHU_NATIVE_LOG_FILE").filter(|path| !path.is_empty()).map(PathBuf::from);
    let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join(BESIDE)));
    let (path, why) = place(wanted, beside);
    if subscriber(filter, path.as_deref()).try_init().is_ok() {
        panics_are_written_down();
    }
    if let Some(why) = why {
        tracing::warn!("the log: it could not be made where it was wanted: {why}");
    }
}

/// So many panics go into the log. (One that is caught can come again with every frame.)
const MOST_PANICS: u32 = 50;

/// The text of every panic goes into the log, before whatever else is done about it. Rust's own way is to print it, and who starts the game gives that to
/// nobody: of a start that failed the log said "something of ours failed", and not what.
fn panics_are_written_down() {
    static SO_FAR: AtomicU32 = AtomicU32::new(0);
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if SO_FAR.fetch_add(1, Relaxed) < MOST_PANICS {
            tracing::error!("{}", panicked(std::thread::current().name(), info));
            written();
        }
        // (That one prints without a care for who hears it, and for whether anybody does.)
        before(info);
    }));
}

/// In one line: whoever looks through the log goes by lines.
fn panicked(thread: Option<&str>, what: &dyn std::fmt::Display) -> String {
    let what = what.to_string();
    let what: Vec<&str> = what.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    format!("a panic on the thread {}: {}", thread.unwrap_or("?"), what.join(" "))
}

/// What a panic that was caught said, if it said anything: in one line.
pub fn said_by(panic: &(dyn std::any::Any + Send)) -> Option<String> {
    let text = panic.downcast_ref::<String>().map(String::as_str).or_else(|| panic.downcast_ref::<&str>().copied())?;
    Some(text.lines().map(str::trim).collect::<Vec<_>>().join(" ")).filter(|text| !text.trim().is_empty())
}

/// The log's place beside the program, for when the one asked for cannot be had. (Without a log nobody learns why the game did not start: Xiaohu Native, which
/// starts it, gives its other output to nobody. One name, so that no more than one lies there. Xiaohu Native looks for it: `native.rs`, `LOG_BESIDE`.)
const BESIDE: &str = "logs/native.log";

/// Where the log goes, and why it is not where it was wanted.
fn place(wanted: Option<PathBuf>, beside: Option<PathBuf>) -> (Option<PathBuf>, Option<String>) {
    let Some(wanted) = wanted else { return (None, None) };
    let Err(why) = open_log(&wanted) else { return (Some(wanted), None) };
    let made = |path: &PathBuf| path.parent().is_some_and(|folder| std::fs::create_dir_all(folder).is_ok()) && open_log(path).is_ok();
    let why = format!("{}: {why:#}", wanted.display());
    (Some(beside.filter(made).unwrap_or(wanted)), Some(why))
}

fn open_log(path: &Path) -> anyhow::Result<File> {
    anyhow::ensure!(path.is_absolute(), "expected an absolute log path");
    crate::ensure_outside_repo(path)?;
    Ok(File::create(path)?)
}

fn subscriber(filter: EnvFilter, path: Option<&Path>) -> impl tracing::Subscriber + Send + Sync {
    // Proton can lose stderr. Keep both outputs under the same level and target filters.
    let file_layer =
        path.filter(|path| !path.as_os_str().is_empty())
            .and_then(|path| match open_log(path) {
                Ok(file) => Some(
                    tracing_subscriber::fmt::layer()
                        .with_ansi(false)
                        .with_writer(Behind::new(crate::masked::Masked::new(file), AT_THE_END)),
                ),
                Err(error) => {
                    crate::aloud::err(format_args!("logging: cannot open {path:?}: {error}, continuing with stderr"));
                    None
                }
            });
    tracing_subscriber::registry()
        .with(CAP)
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(true)
                .with_writer(Behind::new(crate::masked::Masked::new(std::io::stderr()), std::time::Duration::ZERO)),
        )
        .with(file_layer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Scratch;
    use std::fs;

    #[test]
    fn log_mirrors_filtered_events_as_plain_text_for_the_current_run() {
        let dir = Scratch::new("log");
        let path = dir.0.join("last run.log");
        fs::write(&path, "previous run").unwrap();
        let sub = subscriber(EnvFilter::new("warn"), Some(&path));
        tracing::subscriber::with_default(sub, || {
            tracing::info!("filtered out");
            tracing::warn!("current run");
        });
        let log = fs::read_to_string(&path).unwrap();
        assert!(log.contains("current run"));
        assert!(!log.contains("previous run"));
        assert!(!log.contains("filtered out"));
        assert!(!log.contains('\x1b'));
    }

    #[test]
    fn what_a_panic_says_is_one_line() {
        assert_eq!(panicked(Some("main"), &"panicked at src\\a.rs:1:2:\nno  way\n"), "a panic on the thread main: panicked at src\\a.rs:1:2: no  way");
        assert!(panicked(None, &"x").ends_with("thread ?: x"));
        let caught = |work: fn()| said_by(&*std::panic::catch_unwind(work).unwrap_err());
        assert_eq!(caught(|| panic!("plain")).as_deref(), Some("plain"));
        assert_eq!(caught(|| panic!("with {}\nand more", 1)).as_deref(), Some("with 1 and more"));
        assert_eq!(caught(|| std::panic::panic_any(7)), None);
    }

    /// Set in the process [`a_panics_text_is_in_the_logs_file`] starts.
    const ALONE: &str = "XIAOHU_NATIVE_TEST_PANIC_ALONE";

    /// In a process of its own (there is one log and one hook in each), with nobody at the other end of its error output, as it was when the text was lost.
    #[test]
    fn a_panics_text_is_in_the_logs_file() {
        use std::process::{Command, Stdio};
        if std::env::var_os(ALONE).is_some() {
            let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut Vec::new());
            init();
            assert!(std::panic::catch_unwind(|| panic!("the reason, {}", 42)).is_err());
            return;
        }
        let dir = Scratch::new("log-panic");
        let log = dir.0.join("play.log");
        let mut other = Command::new(std::env::current_exe().unwrap());
        other.args(["--exact", "logging::tests::a_panics_text_is_in_the_logs_file", "--nocapture", "--test-threads=1"]);
        other.env(ALONE, "1").env("XIAOHU_NATIVE_LOG_FILE", &log).env_remove("XIAOHU_NATIVE_LOG").env_remove("RUST_LOG");
        let mut other = other.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
        drop(other.stderr.take());
        drop(other.stdin.take());
        assert!(other.wait().unwrap().success());
        let log = fs::read_to_string(log).unwrap();
        assert!(log.lines().any(|line| line.contains("ERROR") && line.contains("a panic on the thread") && line.ends_with("the reason, 42")), "{log}");
    }

    #[test]
    fn a_log_that_cannot_be_made_lies_beside_the_program() {
        let dir = Scratch::new("log-beside");
        let (good, bad) = (dir.0.join("play.log"), dir.0.join("not there").join("play.log"));
        let beside = dir.0.join("logs").join("native.log");
        assert_eq!(place(Some(good.clone()), Some(beside.clone())), (Some(good), None));
        assert!(!beside.exists());
        let (path, why) = place(Some(bad.clone()), Some(beside.clone()));
        assert_eq!(path.as_deref(), Some(&*beside));
        assert!(why.unwrap().starts_with(&bad.display().to_string()) && beside.is_file());
        // Neither: as without the second place.
        assert_eq!(place(Some(bad.clone()), Some(dir.0.clone())).0, Some(bad));
        assert_eq!(place(None, Some(beside)), (None, None));
    }

    #[test]
    fn disabled_or_unavailable_log_keeps_stderr_enabled() {
        let dir = Scratch::new("log-fallback");
        let path = dir.0.join("last-run.log");
        fs::write(&path, "keep").unwrap();
        for dest in [None, Some(Path::new("")), Some(dir.0.as_path())] {
            let sub = subscriber(EnvFilter::new("info"), dest);
            tracing::subscriber::with_default(sub, || {
                assert!(tracing::enabled!(tracing::Level::INFO))
            });
        }
        fs::write(dir.0.join(crate::policy::ROOT_MARKER), "").unwrap();
        assert!(open_log(&path).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "keep");
    }
}
