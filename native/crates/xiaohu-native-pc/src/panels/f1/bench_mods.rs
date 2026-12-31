//! What mods cost, on the page Mods: the time of our own calls into them (`xiaohu_native_loader::mod_cost`), and the comparison with and without them.
//!
//! VISE and the mods work from hooks of their own in the game's code, not from calls of ours. To stop our calls would stop nothing of that, and to take
//! the hooks out while the game runs is not safe. So nothing is switched in the middle: the comparison is four starts of the game, which
//! `crate::scene::bench` measures as it does F1's benchmark, in a copy of the player's saves. What came of it is shown with how far the starts are
//! apart, stays beside the settings, and goes into the log.
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use xiaohu_native_loader::{loaded_mods, mod_cost};

use super::base::core::i18n;
use super::{State, bench_run};
use crate::scene::bench;

fn tr(key: &'static str) -> &'static str {
    i18n::text(key)
}

fn fmt(key: &'static str, args: &[&dyn std::fmt::Display]) -> String {
    i18n::format(key, args)
}

// ---- The comparison ----------------------------------------------------------------------------------------------------------------------

/// The frames a second of each start.
#[derive(Clone, Debug, PartialEq)]
struct Compared {
    /// The mods there were, and the day.
    names: String,
    date: String,
    with: Vec<f32>,
    without: Vec<f32>,
}

/// What it says of the mods: hundredths of the frame rate without them, less than nought where they cost some.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Found {
    with: f32,
    without: f32,
    change: f32,
    /// The same from the starts that are the furthest apart, either way.
    least: f32,
    most: f32,
}

impl Compared {
    /// From the lines of `crate::scene::bench::rounds`; nothing unless every start was measured.
    fn of(names: &str, date: &str, rounds: &str) -> Option<Compared> {
        let fps = |which: &str| -> Vec<f32> {
            let of = |line: &str| {
                let mut words = line.split_whitespace();
                (words.next()? == which).then_some(())?;
                words.next()?.parse::<f32>().ok().filter(|fps| fps.is_finite() && *fps > 0.0)
            };
            rounds.lines().filter_map(of).collect()
        };
        let (with, without) = (fps("with"), fps("without"));
        let whole = with.len() == bench::ROUNDS / 2 && without.len() == with.len();
        whole.then(|| Compared { names: names.trim().to_owned(), date: date.trim().to_owned(), with, without })
    }

    /// The names, the day, and a line for each start.
    fn render(&self) -> String {
        let lines = |which: &str, all: &[f32]| all.iter().map(|fps| format!("{which} {fps:.3}\n")).collect::<String>();
        format!("{}\n{}\n{}{}", self.names, self.date, lines("with", &self.with), lines("without", &self.without))
    }

    fn parse(text: &str) -> Option<Compared> {
        let (names, rest) = text.split_once('\n')?;
        let (date, rounds) = rest.split_once('\n')?;
        Self::of(names, date, rounds)
    }

    fn found(&self) -> Found {
        let mean = |all: &[f32]| all.iter().sum::<f32>() / all.len() as f32;
        let least = |all: &[f32]| all.iter().copied().fold(f32::INFINITY, f32::min);
        let most = |all: &[f32]| all.iter().copied().fold(0.0, f32::max);
        let change = |with: f32, without: f32| (with / without - 1.0) * 100.0;
        let (with, without) = (mean(&self.with), mean(&self.without));
        Found { with, without, change: change(with, without), least: change(least(&self.with), most(&self.without)), most: change(most(&self.with), least(&self.without)) }
    }

    /// In the menu's language. Where the starts are as far apart as what was looked for, that is what is said first.
    fn says(&self) -> String {
        let found = self.found();
        let key = if found.least < 0.0 && found.most > 0.0 { "mods.compare.unclear" } else { "mods.compare.result" };
        let time = 1000.0 / found.with - 1000.0 / found.without;
        let one = |n: f32| format!("{n:.1}");
        let signed = |n: f32| format!("{n:+.1}");
        fmt(key, &[&one(found.with), &one(found.without), &signed(found.change), &format!("{time:+.2}"), &signed(found.least), &signed(found.most)])
    }

    /// The log's part of the line that a report shows.
    fn for_the_log(&self) -> String {
        i18n::in_english(|| format!("compared on {} ({}): {}", self.date, self.names, self.says()))
    }
}

/// The last one.
static COMPARED: Mutex<Option<Compared>> = Mutex::new(None);

/// The mods that are compared, until the result is taken.
fn job_file(s: &State) -> PathBuf {
    s.path.with_file_name("mods-compare-job.txt")
}

fn kept_file(s: &State) -> PathBuf {
    s.path.with_file_name("mods-compared.txt")
}

/// Starts it: the game begins anew for the first of the four.
pub(super) fn begin(s: &mut State) -> Result<(), String> {
    let names = loaded_mods().ok_or_else(|| tr("look.mods.cost.none").to_owned())?;
    if !crate::system::saves_settle(Duration::from_secs(5)) {
        return Err("The game is still saving. Try again in a moment.".into());
    }
    let with = bench::ready_for_mods()?;
    let copy = bench::copied().ok_or("the game has no data folder yet")?;
    bench_run::hand_on(s, &copy, &super::read_text(&super::menu_path(&s.path)).unwrap_or_default())?;
    super::save(&job_file(s), names).map_err(|e| e.to_string())?;
    tracing::info!("settings       menu: mods are compared: {names}");
    s.menu.note = Some(tr("bench.run.restarting").to_owned());
    crate::system::again(with, Vec::new());
    Ok(())
}

/// In the player's game, once: takes a result that waits, and has the log know the last one.
pub(super) fn take(s: &mut State) {
    let job = job_file(s);
    if let Ok(names) = super::read_text(&job) {
        // (Once: whatever comes of it.)
        if let Err(e) = std::fs::remove_file(&job) {
            tracing::warn!("settings       menu: {}: {e}", job.display());
        }
        let cut = bench::results().as_deref().and_then(bench::cut);
        let found = bench::rounds().and_then(|rounds| Compared::of(&names, &crate::player::save_share::stamp()[..10], &rounds));
        let note = match (cut, found) {
            (Some(cut), _) => bench_run::told(&cut),
            (None, None) => tr("mods.compare.no_result").to_owned(),
            (None, Some(found)) => {
                if let Err(e) = super::save(&kept_file(s), &found.render()) {
                    tracing::warn!("settings       menu: the comparison of mods could not be kept: {e}");
                }
                found.says()
            }
        };
        tracing::info!("settings       menu: mods compared: {note}");
        crate::panels::notice("Mods", note.clone());
        s.menu.note = Some(note);
    }
    // (Without mods nobody asks for it.)
    let kept = loaded_mods().and_then(|_| Compared::parse(&super::read_text(&kept_file(s)).ok()?));
    if let Some(kept) = &kept {
        mod_cost::compared(kept.for_the_log());
        mod_cost::say();
    }
    *COMPARED.lock().unwrap_or_else(PoisonError::into_inner) = kept;
}

// ---- The page's rows ---------------------------------------------------------------------------------------------------------------------

fn ms(time: Duration, digits: usize) -> String {
    format!("{:.digits$}", time.as_secs_f64() * 1000.0)
}

/// The row that tells what our calls take.
pub(super) fn cost_value() -> String {
    match mod_cost::now() {
        (_, Some(calls)) => fmt("look.mods.cost.value", &[&ms(calls.average, 3)]),
        (_, None) => tr("look.mods.cost.no_calls").to_owned(),
    }
}

pub(super) fn cost_about() -> String {
    let (loading, calls) = mod_cost::now();
    let calls = match calls {
        Some(calls) => fmt("look.mods.cost.calls", &[&ms(calls.average, 3), &ms(calls.longest, 3)]),
        None => tr("look.mods.cost.no_calls_about").to_owned(),
    };
    format!("{calls} {} {}", fmt("look.mods.cost.loading", &[&ms(loading, 0)]), tr("look.mods.cost.not_all"))
}

/// What stands under the description of Compare: the last result, and that our own pictures do not show what a mod draws as the picture is shown. (They are
/// copied before that. Whoever compares by screenshots would look for a difference that is not in them.)
pub(super) fn compare_notes() -> Vec<String> {
    let kept = COMPARED.lock().unwrap_or_else(PoisonError::into_inner);
    let last = kept.iter().map(|kept| fmt("mods.compare.last", &[&kept.date, &kept.names, &kept.says()]));
    let hook = crate::render::present_hook::module_name();
    last.chain(hook.map(|module| fmt("look.mods.compare.pictures", &[&module]))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compared(with: [f32; 2], without: [f32; 2]) -> Compared {
        Compared { names: "VISE, a.asi".into(), date: "2026-12-29".into(), with: with.into(), without: without.into() }
    }

    #[test]
    fn a_comparison_wants_all_four_starts() {
        let rounds = "with 58.000 20.1 33.0\nwithout 61.000 19.0 30.0\nwithout 59.000 19.0 30.0\nwith 56.000 20.0 41.5\n";
        assert_eq!(Compared::of(" VISE, a.asi\n", "2026-12-29", rounds), Some(compared([58.0, 56.0], [61.0, 59.0])));
        for cut in ["", "with 58.0 20.1 33.0\nwithout 61.0 19.0 30.0\n", "with\nwithout 1\nwithout 1\nwith 2", "with nan\nwithout 1\nwithout 1\nwith 2", "with 0\nwithout 1\nwithout 1\nwith 2"] {
            assert_eq!(Compared::of("a", "b", cut), None, "{cut}");
        }
    }

    #[test]
    fn what_is_kept_is_read_again() {
        let one = compared([58.125, 56.0], [61.0, 59.5]);
        assert_eq!(Compared::parse(&one.render()), Some(one));
        assert_eq!(Compared::parse(""), None);
        assert_eq!(Compared::parse("VISE\n2026-12-29"), None);
    }

    #[test]
    fn the_difference_comes_with_how_far_the_starts_are_apart() {
        let found = compared([58.0, 56.0], [61.0, 59.0]).found();
        assert_eq!((found.with, found.without), (57.0, 60.0));
        assert!((found.change + 5.0).abs() < 0.01 && (found.least + 8.2).abs() < 0.01 && (found.most + 1.69).abs() < 0.01, "{found:?}");
    }

    #[test]
    fn a_difference_the_starts_have_among_themselves_is_called_none() {
        let english = |one: Compared| one.for_the_log();
        let clear = english(compared([58.0, 56.0], [61.0, 59.0]));
        assert!(["2026-12-29", "VISE, a.asi", "57.0", "60.0", "-5.0", "+0.88", "-8.2", "-1.7"].iter().all(|part| clear.contains(part)), "{clear}");
        let unclear = english(compared([58.0, 62.0], [61.0, 59.0]));
        assert!(unclear.contains("not proven") && !clear.contains("not proven"), "{unclear}");
        assert!(clear.is_ascii() && unclear.is_ascii(), "the report's script reads it");
    }
}
