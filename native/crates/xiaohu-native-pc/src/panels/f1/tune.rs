//! "Tune my PC": one button that finds the best-looking settings which reach a frame rate on this PC, puts them on, and shows before and after on one
//! card. `crate::scene::bench::tune` searches, in a game begun anew with a copy of the player's saves and settings, as F1's benchmark does; that game
//! begins the player's again, and here the result is taken.
//!
//! The player's settings are touched in one place only, [`apply`], after the run, and what they were is written down first ([`before_file`]). What is
//! asked for waits in a file of its own ([`job_file`]), which says how far it is: a run that never came back (a crash, a closed window, the power) changes
//! nothing, and one that was cut off while the settings were put on has them put back at the next start ([`Then`]).
use std::path::PathBuf;
use std::time::Duration;

use super::base::core::i18n;
use super::base::game::settings::SETTINGS;
use super::look::studio;
use super::{State, bench_run, menu};
use crate::scene::bench::{self, tune::Found, tune::Limit, tune::Numbers};

fn tr(key: &'static str) -> &'static str {
    i18n::text(key)
}

fn fmt(key: &'static str, args: &[&dyn std::fmt::Display]) -> String {
    i18n::format(key, args)
}

/// The card of a run that was just taken, until the world is drawn: before that the title's first pages want the keys, and a menu that lies open over
/// them keeps the player from getting into the game. (Seen on the bench: the game that came back stood at its first page for good.)
static CARD: std::sync::Mutex<Option<(String, Kind)>> = std::sync::Mutex::new(None);
static CARD_WAITS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// At every look of the menu at its keys: shows the card that waits, once the world is there.
pub(super) fn shows(s: &mut State) {
    use std::sync::atomic::Ordering::Relaxed;
    if !CARD_WAITS.load(Relaxed) || !crate::render::frames::world_drawn() {
        return;
    }
    CARD_WAITS.store(false, Relaxed);
    let Some((rows, kind)) = CARD.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() else { return };
    studio::show_results(s, &rows);
    studio::results_cursor(s, kind);
}

/// What is asked for, until its result is taken: [`RUNS`] or [`APPLIES`].
fn job_file(s: &State) -> PathBuf {
    s.path.with_file_name("tune-job.txt")
}

/// What the settings it changed were before: a line `key = word` for each.
fn before_file(s: &State) -> PathBuf {
    s.path.with_file_name("tune-before.txt")
}

/// The settings a run found that do not reach the goal: a line `key = value` for each. They wait here until the player takes them.
fn offer_file(s: &State) -> PathBuf {
    s.path.with_file_name("tune-offer.txt")
}

/// The run is under way, and nothing of the player's is changed.
const RUNS: &str = "run";
/// The settings are being put on: what they were is in [`before_file`] already.
const APPLIES: &str = "apply";

/// How long all of it takes, in minutes, for the player to read before it begins.
pub(super) fn minutes() -> u32 {
    bench::tune::minutes()
}

/// The goals there are, and their frames a second. `hz`: the screen's rate; the goal of that name is there where it is more than 60.
pub(super) fn goals(hz: u32) -> Vec<(String, u32)> {
    let mut goals = vec![(tr("tune.goal.sixty").to_owned(), 60)];
    if (61..=500).contains(&hz) {
        goals.push((fmt("tune.goal.screen", &[&hz]), hz));
    }
    goals.push((tr("tune.goal.picture").to_owned(), 40));
    goals
}

/// What stands beside the page's row `at`.
pub(super) fn help(at: usize, hz: u32) -> String {
    let about = fmt("look.tune.about", &[&minutes()]);
    if at != goals(hz).len() {
        return about;
    }
    let yours = labels(bench::tune::by_hand(bench::tune::own).iter().copied());
    let hand = tr("tune.hand.about").to_owned();
    if yours.is_empty() { hand } else { format!("{hand} {}", fmt("tune.hand.yours", &[&yours])) }
}

/// The settings of these keys as the menu names them.
fn labels<'a>(keys: impl Iterator<Item = &'a str>) -> String {
    let label = |key: &str| SETTINGS.iter().find(|def| def.key == key).map(|def| menu::setting_label(def).to_owned());
    keys.filter_map(label).collect::<Vec<_>>().join(", ")
}

/// Starts it: the game begins anew for the run. `fps`: the goal; `hand`: what the player chose may be lowered too.
pub(super) fn begin(s: &mut State, fps: u32, hand: bool) -> Result<(), String> {
    if !crate::system::saves_settle(Duration::from_secs(5)) {
        return Err("The game is still saving. Try again in a moment.".into());
    }
    let with = bench::ready_for_tune(fps, hand)?;
    let copy = bench::copied().ok_or("the game has no data folder yet")?;
    bench_run::hand_on(s, &copy, &super::read_text(&super::menu_path(&s.path)).unwrap_or_default())?;
    super::save(&job_file(s), RUNS).map_err(|e| e.to_string())?;
    tracing::info!("settings       menu: tune my PC for {fps} fps{}", if hand { ", the player's own choices too" } else { "" });
    s.menu.note = Some(tr("bench.run.restarting").to_owned());
    crate::system::again(with, Vec::new());
    Ok(())
}

/// What a start of the player's game does about a job that waits.
#[derive(Clone, Debug, PartialEq)]
enum Then {
    /// Nobody asked for anything.
    Nothing,
    /// The run did not come to its end: nothing was changed and nothing is. Why, where the run said so.
    Unchanged(Option<bench::Cut>),
    /// It was cut off while the settings were put on: they are put back.
    PutBack,
    Apply(Found),
}

/// `job`: the text of [`job_file`]; `results`: what the run left in its copy.
fn then(job: Option<&str>, results: Option<&str>) -> Then {
    match job.map(str::trim) {
        None => Then::Nothing,
        Some(APPLIES) => Then::PutBack,
        Some(_) => match (results.and_then(bench::cut), results.and_then(Found::parse)) {
            (None, Some(found)) => Then::Apply(found),
            (cut, _) => Then::Unchanged(cut),
        },
    }
}

/// In the player's game, once: takes a result that waits.
pub(super) fn take(s: &mut State) {
    let job = job_file(s);
    let text = super::read_text(&job).ok();
    let done = |s: &State| {
        if let Err(e) = std::fs::remove_file(job_file(s)) {
            tracing::warn!("settings       menu: {}: {e}", job_file(s).display());
        }
    };
    match then(text.as_deref(), bench::results().as_deref()) {
        Then::Nothing => {}
        Then::Unchanged(cut) => {
            done(s);
            let why = cut.as_ref().map(bench_run::told);
            say(s, why.map_or_else(|| tr("tune.cut").to_owned(), |why| format!("{why} {}", tr("tune.cut"))));
        }
        Then::PutBack => {
            // (The file goes once they are back: a start that is cut off here too does it again.)
            put_back(s);
            done(s);
            say(s, tr("tune.cut").to_owned());
        }
        Then::Apply(found) => {
            let planned = plan(s, &found.sets);
            // (A set that does not reach the goal is the player's to take or to leave: nothing is put on before they say so.)
            let kind = match (planned.is_empty(), found.reached) {
                (true, _) => Kind::Plain,
                (false, true) => Kind::Restore,
                (false, false) => Kind::Offer,
            };
            if kind == Kind::Offer {
                let offer: String = found.sets.iter().map(|(key, value)| format!("{key} = {value}\n")).collect();
                if let Err(e) = super::save(&offer_file(s), &offer) {
                    tracing::warn!("settings       menu: tune my PC: the nearest settings could not be kept: {e}");
                }
            } else if let Err(why) = put_on(s, &planned) {
                done(s);
                return say(s, fmt("tune.not_saved", &[&why]));
            }
            done(s);
            let kept = labels(found.kept.iter().map(String::as_str));
            let rows = card(&found, &changes_of(&planned), &kept, &pc(s), kind);
            say(s, told(&found, kind == Kind::Offer));
            // (Kept at once, for "Last result"; shown once the world is there.)
            studio::keep_results(s, &rows);
            *CARD.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((rows, kind));
            CARD_WAITS.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

/// What the card is: whether its first row puts the old settings back, puts the nearest ones on, or there is neither.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    Plain,
    Restore,
    Offer,
}

/// One setting that gets another value: which it is, its new choice, the word that makes it what it was, and for the card its name, what it was and
/// what it is then, as the menu says them.
struct Planned {
    o: usize,
    to: usize,
    back: &'static str,
    label: String,
    was: String,
    is: String,
}

/// What of a run's settings would be another value than the player has now. Changes nothing.
fn plan(s: &State, sets: &[(String, String)]) -> Vec<Planned> {
    let mut planned = Vec::new();
    for (key, value) in sets {
        let Some(o) = s.opts.iter().position(|o| o.def.key == key && o.ready) else { continue };
        let def = s.opts[o].def;
        let Some(to) = super::parse(def, value).flatten() else { continue };
        if s.opts[o].wanted == Some(to) {
            continue;
        }
        let back = s.opts[o].wanted.map_or("default", |i| def.choices[i].text);
        let (was, is) = (s.opts[o].display_text(s.opts[o].wanted), super::display_choice(def.target, def.choices[to].text));
        planned.push(Planned { o, to, back, label: menu::setting_label(def).to_owned(), was, is });
    }
    planned
}

fn changes_of(planned: &[Planned]) -> Vec<(String, String, String)> {
    planned.iter().map(|p| (p.label.clone(), p.was.clone(), p.is.clone())).collect()
}

/// Puts them on, for good. What they were is written down before the first of them changes, and [`job_file`] says that it is under way: whoever calls
/// takes that file away once this has come back.
fn put_on(s: &mut State, planned: &[Planned]) -> Result<(), String> {
    if planned.is_empty() {
        return Ok(());
    }
    let before: String = planned.iter().map(|p| format!("{} = {}\n", s.opts[p.o].def.key, p.back)).collect();
    super::save(&before_file(s), &before).map_err(|e| e.to_string())?;
    super::save(&job_file(s), APPLIES).map_err(|e| e.to_string())?;
    for p in planned {
        super::choose(s, p.o, Some(p.to), true);
        let def = s.opts[p.o].def;
        tracing::info!("settings       menu: tune my PC: {} = {}", def.key, def.choices[p.to].text);
    }
    Ok(())
}

/// The card's button where the goal was not reached: the nearest settings go on now, and the card gets the button that puts the old ones back.
pub(super) fn take_offer(s: &mut State) {
    let file = offer_file(s);
    let text = super::read_text(&file).unwrap_or_default();
    let sets: Vec<(String, String)> = before_lines(&text).into_iter().map(|(key, value)| (key.to_owned(), value.to_owned())).collect();
    let planned = plan(s, &sets);
    let went = put_on(s, &planned);
    for gone in [job_file(s), file] {
        let _ = std::fs::remove_file(gone);
    }
    if let Err(why) = went {
        s.menu.note = Some(fmt("tune.not_saved", &[&why]));
        return;
    }
    // (The same rows: the result now says that they are on, and what was "with the nearest settings" is "after".)
    let (result, nearest, on) = (tr("tune.result.label"), tr("tune.nearest"), tr("tune.result.nearest"));
    let (rows, _) = studio::results(s);
    let row = |(label, value): &(String, String)| match label.as_str() {
        label if label == result => format!("{label}\t{on}\n"),
        label if label == nearest => format!("{}\t{value}\n", tr("tune.after")),
        label => format!("{label}\t{value}\n"),
    };
    let rows: String = rows.iter().map(row).collect();
    let kind = if planned.is_empty() { Kind::Plain } else { Kind::Restore };
    studio::show_results(s, &format!("{}\n{rows}", first_line(kind)));
    studio::results_cursor(s, kind);
    s.menu.note = Some(on.to_owned());
}

/// The card's first line, which says what its first row does.
fn first_line(kind: Kind) -> &'static str {
    match kind {
        Kind::Plain => "#tune",
        Kind::Restore => "#tune restore",
        Kind::Offer => "#tune offer",
    }
}

/// The lines of [`before_file`]: the setting and the word that makes it what it was.
fn before_lines(text: &str) -> Vec<(&str, &str)> {
    text.lines().filter_map(|line| line.split_once(" = ")).map(|(key, word)| (key.trim(), word.trim())).filter(|(key, word)| !key.is_empty() && !word.is_empty()).collect()
}

/// Makes the settings what they were before the last run changed them. Whether there was something to put back.
fn put_back(s: &mut State) -> bool {
    let file = before_file(s);
    let Ok(text) = super::read_text(&file) else { return false };
    for (key, word) in before_lines(&text) {
        let Some(o) = s.opts.iter().position(|o| o.def.key == key && o.ready) else { continue };
        if let Some(to) = super::parse(s.opts[o].def, word) {
            super::choose(s, o, to, true);
            tracing::info!("settings       menu: tune my PC: {key} = {word} again");
        }
    }
    if let Err(e) = std::fs::remove_file(&file) {
        tracing::warn!("settings       menu: {}: {e}", file.display());
    }
    true
}

/// The card's button: the old settings are back, and the card has no such button any more.
pub(super) fn restore(s: &mut State) {
    let back = put_back(s);
    let (rows, _) = studio::results(s);
    let rows: String = rows.iter().map(|(label, value)| format!("{label}\t{value}\n")).collect();
    studio::show_results(s, &format!("#tune\n{rows}"));
    studio::results_cursor(s, Kind::Plain);
    s.menu.note = Some(tr(if back { "tune.restored" } else { "tune.cut" }).to_owned());
}

fn say(s: &mut State, note: String) {
    tracing::info!("settings       menu: tune my PC: {note}");
    crate::panels::notice(tr("look.tune.label"), note.clone());
    s.menu.note = Some(note);
}

/// What came of it, and where the frame rate moved by itself while it was measured, that the numbers are rough.
fn told(found: &Found, offered: bool) -> String {
    let verdict = verdict(found, offered);
    if found.unsteady { format!("{verdict} {}", tr("tune.unsteady")) } else { verdict }
}

/// What came of it, in a sentence. `offered`: the settings it found are not on, and wait for the player's word.
fn verdict(found: &Found, offered: bool) -> String {
    let processor = found.limit == Some(Limit::Processor);
    let first = match (found.sets.is_empty(), found.reached) {
        (true, true) => return tr("tune.result.already").to_owned(),
        (true, false) if processor => return tr("tune.result.processor").to_owned(),
        (true, false) => return fmt("tune.result.nothing", &[&format!("{:.1}", found.noise)]),
        (false, true) => tr("tune.result.reached"),
        (false, false) if offered => tr("tune.result.offer"),
        (false, false) => tr("tune.result.nearest"),
    };
    if processor { format!("{first} {}", tr("tune.result.processor")) } else { first.to_owned() }
}

fn numbers(n: &Numbers) -> String {
    let (fps, low) = (format!("{:.0}", n.fps), format!("{:.0}", n.low));
    let gb = |mib: u64| format!("{:.1}", mib as f64 / 1024.0);
    if n.used == 0 || n.room == 0 { fmt("tune.numbers_plain", &[&fps, &low]) } else { fmt("tune.numbers", &[&fps, &low, &gb(n.used), &gb(n.room)]) }
}

/// The card's rows (`label<TAB>value` lines after a first line that says what the card's first row does, [`first_line`]), as the results page shows them
/// and the picture has them. Nothing of the player's is in them but the settings' names and values: no name, no folder.
fn card(found: &Found, changes: &[(String, String, String)], kept: &str, pc: &str, kind: Kind) -> String {
    let mut rows = vec![first_line(kind).to_owned()];
    let mut row = |label: &str, value: String| rows.push(format!("{label}\t{value}"));
    row(tr("bench.results.goal"), fmt("tune.goal_value", &[&found.goal, &bench::tune::low_of(found.goal)]));
    row(tr("tune.result.label"), told(found, kind == Kind::Offer));
    row(tr("tune.before"), numbers(&found.before));
    row(tr(if kind == Kind::Offer { "tune.nearest" } else { "tune.after" }), numbers(&found.after));
    if let Some(limit) = found.limit {
        row(tr("tune.limit.label"), tr(if limit == Limit::Card { "tune.limit.card" } else { "tune.limit.processor" }).to_owned());
    }
    for (label, was, is) in changes {
        row(label, format!("{was} \u{2192} {is}"));
    }
    if !kept.is_empty() {
        // (With the name of the tick that lets them change.)
        row(tr("tune.kept"), format!("{kept} (\u{2192} {})", tr("tune.hand.label")));
    }
    if !pc.is_empty() {
        row(tr("tune.pc"), pc.to_owned());
    }
    rows.join("\n") + "\n"
}

/// The card as Windows names it and the size of the game's picture: what a card that is shown to others is for. (Not the screen's size: the bench's
/// screen has 3440x1440, and the game drew 2560x1440.)
fn pc(s: &State) -> String {
    #[cfg(windows)]
    let hw = super::base::rig::detect_in_game();
    #[cfg(not(windows))]
    let hw = super::base::rig::Hardware::default();
    let (w, h) = super::look::output_size(s);
    hw.gpu.as_ref().map_or(String::new(), |gpu| format!("{} \u{2022} {w}x{h}", gpu.name))
}

// ---- The card as a picture ---------------------------------------------------------------------------------------------------------------

/// The card's button: the card as a PNG file beside the settings.
pub(super) fn save_picture(s: &mut State) {
    let (rows, _) = studio::results(s);
    let stamp: String = crate::player::save_share::stamp().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let file = s.path.with_file_name(format!("tune-my-pc-{stamp}.png"));
    let saved = picture(tr("look.tune.label"), rows).ok_or_else(|| "no picture".to_owned()).and_then(|(size, texels)| std::fs::write(&file, crate::render::pictures::png(size, &texels)).map_err(|e| e.to_string()));
    s.menu.note = Some(match saved {
        Ok(()) => fmt("tune.saved", &[&file.display()]),
        Err(why) => fmt("tune.not_saved", &[&why]),
    });
}

/// The words of `text` in lines that are at most `room` pixels wide.
fn wrapped(canvas: &mut super::overlay::dfont::Canvas, text: &str, face: super::overlay::dfont::Face, room: i32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() && lines.len() < 6 {
        let fits = canvas.fitted(rest, face, room).len();
        // (At a space where there is one; a text without spaces is cut where it ends.)
        let at = if fits >= rest.len() { rest.len() } else { rest[..fits].rfind(' ').filter(|at| *at > 0).unwrap_or(fits.max(rest.chars().next().map_or(1, char::len_utf8))) };
        lines.push(rest[..at].trim().to_owned());
        rest = rest[at..].trim();
    }
    lines
}

/// The card: its size, and its pixels as red, green and blue. Only what is given is drawn, and a line that names the program.
fn picture(title: &str, rows: &[(String, String)]) -> Option<([u32; 2], Vec<u8>)> {
    use super::overlay::dfont::{Canvas, Face};
    const WIDTH: u32 = 1200;
    const EDGE: i32 = 56;
    const GROUND: (u8, u8, u8) = (17, 19, 24);
    let (head, label, value, small) = (Face::ui(44, true), Face::ui(20, false), Face::ui(26, true), Face::ui(20, false));
    let room = WIDTH as i32 - 2 * EDGE;
    // (Measured on a small one first: how high it is depends on how the values break.)
    let mut measure = Canvas::new(8, 8)?;
    let rows: Vec<(&str, Vec<String>)> = rows.iter().map(|(name, text)| (name.as_str(), wrapped(&mut measure, text, value, room))).collect();
    let lines: i32 = rows.iter().map(|(_, lines)| lines.len().max(1) as i32).sum();
    let height = EDGE + 64 + 16 + rows.len() as i32 * 44 + lines * 34 + 50 + EDGE;
    let mut canvas = Canvas::new(WIDTH, height as u32)?;
    canvas.clear(GROUND);
    canvas.fill_rect(0, 0, WIDTH, 10, (90, 170, 255));
    canvas.text(EDGE, EDGE, title, head, (255, 255, 255), 0);
    let mut y = EDGE + 64 + 16;
    for (name, lines) in &rows {
        canvas.text(EDGE, y, name, label, (120, 180, 250), 0);
        y += 28;
        for line in lines {
            canvas.text(EDGE, y, line, value, (240, 242, 246), 0);
            y += 34;
        }
        y += 16 + if lines.is_empty() { 34 } else { 0 };
    }
    canvas.text(EDGE, height - EDGE - 6, &format!("Xiaohu Native {}", crate::panels::brand::version()), small, (150, 160, 175), 0);
    let texels = canvas.rgba(GROUND, 255).into_iter().flat_map(|[r, g, b, _]| [r, g, b]).collect();
    Some(([WIDTH, height as u32], texels))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: &str = "# tune 60\nlimit = card\nnoise = 2.00\nreached = yes\nbefore = 50.00 24.00 30.00 4096 8192\nafter = 62.50 16.00 16.00 3900 8192\nset upscaler_mode = balanced\nkept draw_distance\ntried upscaler_mode = quality: 55.00 taken\n";

    #[test]
    fn a_run_that_never_came_back_changes_nothing() {
        assert_eq!(then(None, Some(WHOLE)), Then::Nothing, "nobody asked");
        // A crash, a closed window, the power: the copy has no results, or half of them, or an older benchmark's.
        for results in [None, Some(""), Some(&WHOLE[..60]), Some("# Stable 30: reached\n# picked: 30.0 fps\n")] {
            assert_eq!(then(Some(RUNS), results), Then::Unchanged(None), "{results:?}");
        }
        // The player ended it, or it stopped: nothing either, and the reason is known.
        assert_eq!(then(Some("run\n"), Some("# cancelled\n")), Then::Unchanged(Some(bench::Cut::Cancelled)));
        assert_eq!(then(Some(RUNS), Some("# no world\n")), Then::Unchanged(Some(bench::Cut::NoWorld)));
        // Cut off while the settings were put on: they go back, whatever the results say.
        for results in [None, Some(WHOLE), Some("# cancelled\n")] {
            assert_eq!(then(Some(APPLIES), results), Then::PutBack);
        }
        assert!(matches!(then(Some(RUNS), Some(WHOLE)), Then::Apply(found) if found.sets == [("upscaler_mode".to_owned(), "balanced".to_owned())]));
    }

    #[test]
    fn what_the_settings_were_is_read_again() {
        assert_eq!(before_lines("upscaler_mode = default\ncrowd_density = 100%\n\n = x\nhalf\n"), [("upscaler_mode", "default"), ("crowd_density", "100%")]);
        assert!(before_lines("").is_empty());
    }

    #[test]
    fn the_card_says_before_and_after_and_nothing_of_the_player() {
        let _words = crate::panels::WORDS.read();
        let found = Found::parse(WHOLE).unwrap();
        let changes = [("Upscaler mode".to_owned(), "Quality".to_owned(), "Balanced".to_owned())];
        let text = card(&found, &changes, "Draw distance", "A card \u{2022} 2560x1440", Kind::Restore);
        let rows: Vec<(&str, &str)> = text.lines().skip(1).map(|line| line.split_once('\t').unwrap()).collect();
        assert_eq!(text.lines().next(), Some("#tune restore"));
        let names = ["bench.results.goal", "tune.result.label", "tune.before", "tune.after", "tune.limit.label"].map(tr);
        let mut all = names.to_vec();
        all.extend(["Upscaler mode", tr("tune.kept"), tr("tune.pc")]);
        assert_eq!(rows.iter().map(|row| row.0).collect::<Vec<_>>(), all);
        // Frames a second, the slowest hundredth as frames a second, and the card's memory in GB.
        assert!(["50", "42", "4.0", "8.0"].iter().all(|part| rows[2].1.contains(part)), "{}", rows[2].1);
        assert!(rows[3].1.contains("3.8"), "{}", rows[3].1);
        assert_eq!((rows[1].1, rows[4].1, rows[5].1), (tr("tune.result.reached"), tr("tune.limit.card"), "Quality \u{2192} Balanced"));
        // No folder and no name: nothing but what was given.
        assert!(!text.contains('\\') && !text.contains('/') && !text.contains(":\\"), "{text}");
        // Nothing changed: no button to put anything back, and the result says why.
        let none = Found { sets: Vec::new(), reached: false, ..found.clone() };
        assert!(card(&none, &[], "", "", Kind::Plain).starts_with("#tune\n"));
        assert_eq!(verdict(&none, false), fmt("tune.result.nothing", &[&"2.0"]));
        assert_eq!(verdict(&Found { limit: Some(Limit::Processor), ..none.clone() }, false), tr("tune.result.processor"));
        assert_eq!(verdict(&Found { reached: true, ..none }, false), tr("tune.result.already"));
        // The goal was not reached: the card offers the nearest settings, says that nothing was changed, and does not call them "after".
        let short = Found { reached: false, ..found.clone() };
        let offer = card(&short, &changes, "", "", Kind::Offer);
        let offered: Vec<(&str, &str)> = offer.lines().skip(1).map(|line| line.split_once('\t').unwrap()).collect();
        assert_eq!(offer.lines().next(), Some("#tune offer"));
        assert_eq!((offered[1].1, offered[3].0), (tr("tune.result.offer"), tr("tune.nearest")));
        assert_ne!(verdict(&short, true), verdict(&short, false));
        // Where the frame rate moved by itself, the result says that the numbers are rough; else it says nothing of it.
        assert_eq!(told(&short, true), verdict(&short, true));
        assert!(told(&Found { unsteady: true, ..short.clone() }, true).ends_with(tr("tune.unsteady")));
        assert_eq!([Kind::Plain, Kind::Restore, Kind::Offer].map(first_line), ["#tune", "#tune restore", "#tune offer"]);
        let near = verdict(&Found { reached: false, limit: Some(Limit::Processor), ..found }, false);
        assert!(near.contains(tr("tune.result.nearest")) && near.contains(tr("tune.result.processor")));
        // Without the card's memory the numbers stand alone.
        assert_eq!(numbers(&Numbers { fps: 59.6, low: 47.4, used: 0, room: 0 }), fmt("tune.numbers_plain", &[&"60", &"47"]));
    }

    #[test]
    fn the_goals_and_the_time_are_told_before_it_begins() {
        let _words = crate::panels::WORDS.read();
        assert_eq!(goals(0).iter().map(|goal| goal.1).collect::<Vec<_>>(), [60, 40]);
        assert_eq!(goals(60).len(), 2, "the screen's rate is the first goal there");
        assert_eq!(goals(144).iter().map(|goal| goal.1).collect::<Vec<_>>(), [60, 144, 40]);
        assert!(goals(165)[1].0.contains("165"));
        assert!((1..=5).contains(&minutes()));
        assert!(help(0, 144).contains(&minutes().to_string()));
        let keys = [
            "look.tune.label", "look.tune.value", "look.tune.about", "tune.goal.sixty", "tune.goal.screen", "tune.goal.picture", "tune.start", "tune.hand.label", "tune.hand.about", "tune.hand.yours",
            "tune.last", "tune.result.label", "tune.result.reached", "tune.result.already", "tune.result.nearest", "tune.result.processor", "tune.result.nothing", "tune.before", "tune.after",
            "tune.numbers", "tune.numbers_plain", "tune.goal_value", "tune.limit.label", "tune.limit.card", "tune.limit.processor", "tune.kept", "tune.restore", "tune.restored", "tune.save", "tune.saved",
            "tune.not_saved", "tune.cut", "tune.pc", "tune.result.offer", "tune.offer", "tune.nearest", "tune.unsteady", "look.section.tune",
        ];
        for key in keys {
            assert!(i18n::lookup(key).is_some(), "{key}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_picture_has_the_rows_and_breaks_long_ones() {
        use super::super::overlay::dfont::{Canvas, Face};
        let rows = [("Goal".to_owned(), "60 fps".to_owned()), ("Result".to_owned(), "word ".repeat(80))];
        let Some(([w, h], texels)) = picture("Tune my PC", &rows) else { return };
        assert_eq!(texels.len(), (w * h * 3) as usize);
        assert!(w == 1200 && h > 300);
        let png = crate::render::pictures::png([w, h], &texels);
        assert!(png.starts_with(b"\x89PNG"));
        let mut canvas = Canvas::new(8, 8).unwrap();
        let lines = wrapped(&mut canvas, &"word ".repeat(80), Face::ui(26, true), 1088);
        assert!(lines.len() > 1 && lines.iter().all(|line| !line.is_empty() && !line.starts_with(' ')));
        assert_eq!(wrapped(&mut canvas, "short", Face::ui(26, true), 1088), ["short"]);
    }
}
