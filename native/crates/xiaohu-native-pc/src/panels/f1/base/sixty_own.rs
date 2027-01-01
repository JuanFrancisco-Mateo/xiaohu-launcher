//! Who says what a row is while "60 fps" is on: the choice itself (its table is in [`super::sixty`], and nothing of it is here) or the player.
//!
//! The rule: a row the player changes with his own hand while "60 fps" is on is his from then on, in this menu and in the launcher alike, and "60 fps" says
//! nothing of it any more. He is not asked. A player with an RTX 3060 Ti was told to turn ray tracing on, did so, and wrote "RT didn't help": "60 fps" had
//! turned it off again at every start, and said so in the log alone. A question ("60 fps or ray tracing?") would have asked him to know what "60 fps" does,
//! which is the very thing he did not know; and the later, plainer wish of the two is the click on the row itself. Nothing is lost by it: the row says in
//! one line that "60 fps" sets it, the row "60 fps" lists what is left to the player, and a click on "60 fps" itself (off, or on again) forgets the list.
//!
//! Who goes first stands in [`super::who`], for this and for everybody else.
//!
//! One thing stays with "60 fps": ray tracing on a Radeon. The table has it off there because it has stopped those cards within a minute, so the row
//! says that, and that "60 fps" has to go off first.
//!
//! What is kept: one line of the menu's own file, [`LINE`], with the words of such rows between commas. The launcher writes the same line
//! (`Add-NativeSixtyMine` in `scripts/launcher-native.ps1`, whose test has the same words). "60 fps" itself writes nothing into the player's files, now as
//! before: off, and every row is what it was.
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::super::look::Item;
use super::super::{State, extra, menu};
use super::begin::{self, MODEL, RECONSTRUCTION, SCALE};
use super::sixty::RAYS;
use super::who::{Voice, first};
use xiaohu_native_core::i18n;

const FAR: &str = "XIAOHU_NATIVE_OPTIMISED";
/// (Not of "60 fps" itself any more: its row stays here, so that a player who turns our own lead on beside it has it.)
const LEAD: &str = crate::render::reflex::TIMING;
/// The row of the choice itself.
const SIXTY: &str = "fps60";

/// The line of the menu's own file that names the rows the player changed himself while "60 fps" was on.
pub(crate) const LINE: &str = "fps60_mine";

/// A row "60 fps" can say something of.
#[derive(Debug, PartialEq)]
struct Row {
    /// Its word in [`LINE`].
    word: &'static str,
    variable: &'static str,
    /// Its row in the menu; the render scale is an option there, and is found by its variable.
    row: &'static str,
    /// The player's choice of it is an option of `crate::settings`; else a line of the menu's own file.
    setting: bool,
}

static ROWS: [Row; 6] = [
    Row { word: "rays", variable: RAYS, row: "ray_tracing", setting: true },
    Row { word: "reconstruction", variable: RECONSTRUCTION, row: "ray_reconstruction", setting: true },
    Row { word: "scale", variable: SCALE, row: "upscaler_mode", setting: true },
    Row { word: "model", variable: MODEL, row: "dlss_preset", setting: true },
    Row { word: "far", variable: FAR, row: "optimised", setting: false },
    Row { word: "lead", variable: LEAD, row: "reflex_own_lead", setting: false },
];

/// Who says what a row is at a start with "60 fps" on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Who {
    /// A variable from outside: the command line, a starter file, the launcher's own switches. As ever, before everything.
    Outside,
    /// The player changed the row with his own hand while "60 fps" was on.
    Player,
    Sixty,
    /// "60 fps" says nothing of it on this PC: it is what the player's files say.
    AsChosen,
}

/// Whether the player's own change can take a row from "60 fps": every one but ray tracing on a Radeon.
fn may_be_the_players(variable: &str, radeon: bool) -> bool {
    !(radeon && variable == RAYS)
}

/// `outside`: a variable from outside says it. `changed`: the player changed it with "60 fps" on. `says`: the table says something of it on this PC.
fn who(variable: &str, outside: bool, changed: bool, radeon: bool, says: bool) -> Who {
    let speaks = |voice| match voice {
        Voice::Outside => outside,
        Voice::Hand => changed && may_be_the_players(variable, radeon),
        Voice::Sixty => says,
        _ => false,
    };
    match first(speaks) {
        Voice::Outside => Who::Outside,
        Voice::Hand => Who::Player,
        Voice::Sixty => Who::Sixty,
        _ => Who::AsChosen,
    }
}

/// The rows a line names, in the order of the table here. A word nobody knows is left out; a row's name in the menu counts as its word.
fn named(kept: &str) -> Vec<&'static Row> {
    let words: Vec<String> = kept.split([',', ';', ' ']).map(|word| word.trim().to_ascii_lowercase()).filter(|word| !word.is_empty()).collect();
    ROWS.iter().filter(|row| words.iter().any(|word| word == row.word || word == row.row)).collect()
}

/// The variables "60 fps" leaves alone at a start because the player changed their rows himself: what [`super::sixty`] counts as said before it.
pub(super) fn stay(kept: Option<&str>, radeon: bool) -> Vec<&'static str> {
    let all = named(kept.unwrap_or_default());
    // (Whatever the table says of it: a row it says nothing of is the player's anyway.)
    all.into_iter().filter(|row| who(row.variable, false, true, radeon, true) == Who::Player).map(|row| row.variable).collect()
}

/// The line with one more row in it.
fn with(kept: Option<&str>, word: &str) -> String {
    let already = named(kept.unwrap_or_default());
    let words: Vec<&str> = ROWS.iter().filter(|row| row.word == word || already.contains(row)).map(|row| row.word).collect();
    words.join(",")
}

fn locked<T>(of: &'static Mutex<T>) -> MutexGuard<'static, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The rows that are the player's, by their variables: those the line named at the start, and those changed since.
static YOURS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
/// What "60 fps" held when this run began and has let go of since: the variable, and the place of the value this run has of the row.
static LET_GO: Mutex<Vec<(&'static str, Option<usize>)>> = Mutex::new(Vec::new());

/// Before the settings are read (`settings`: `settings.ini`): the variables the table is to leave alone on the card of this name. Writes nothing.
pub(super) fn at_the_start(settings: &Path, card: &str) -> Vec<&'static str> {
    let kept = super::super::menu_values(settings).remove(LINE);
    let stay = stay(kept.as_deref(), super::rig::radeon_pace(card).is_some());
    if !stay.is_empty() {
        tracing::info!("menu: \"60 fps\": the player changed these rows himself while it was on, so they stay as he has them: {stay:?} ({LINE} in the menu's file; F1 > Picture > 60 fps off, or on again: it has all of them once more)");
    }
    locked(&YOURS).clone_from(&stay);
    stay
}

/// Whether the row of this variable is the player's own beside "60 fps".
pub(crate) fn is_the_players(variable: &str) -> bool {
    locked(&YOURS).contains(&variable)
}

/// Whether "60 fps" held this variable when the run began and the player has taken the row since.
pub(super) fn has_let_go(variable: &str) -> bool {
    locked(&LET_GO).iter().any(|(of, _)| *of == variable)
}

/// For a row of the start options that "60 fps" let go of in this run: the place of the value this run goes on with. None: it is no such row.
pub(in crate::panels::f1) fn ran_as(row: &str) -> Option<usize> {
    let variable = ROWS.iter().find(|of| of.row == row)?.variable;
    locked(&LET_GO).iter().find(|(of, _)| *of == variable).and_then(|(_, at)| *at)
}

/// A Radeon draws.
fn on_a_radeon() -> bool {
    !begin::waits_fit()
}

/// "60 fps" is chosen for the next start, as the menu's file or Classic's has it.
fn is_chosen(s: &State) -> bool {
    menu::value(s, SIXTY).is_some_and(|value| value.trim() == "1")
}

fn row_of(s: &State, item: Item) -> Option<&'static Row> {
    match item {
        Item::Start(i) => ROWS.iter().find(|row| row.row == extra::STARTS[i].key),
        Item::Opt(o) => s.opts[o].def.env.and_then(|variable| ROWS.iter().find(|row| row.variable == variable)),
        _ => None,
    }
}

/// The variable of a row of the start options, if "60 fps" can say something of it.
pub(in crate::panels::f1) fn variable_of(row: &str) -> Option<&'static str> {
    ROWS.iter().find(|of| of.row == row).map(|of| of.variable)
}

/// Whether "60 fps" holds the row of this variable in this run and gives way to a click on it: the row is shown as one that can be changed.
pub(in crate::panels::f1) fn gives_way(variable: &str) -> bool {
    begin::of_sixty(variable) && may_be_the_players(variable, on_a_radeon())
}

/// The one line beside a row: that "60 fps" sets it here, or that it is the player's own. None: "60 fps" has nothing to do with it now.
pub(in crate::panels::f1) fn note(s: &State, variable: &str) -> Option<String> {
    if !ROWS.iter().any(|row| row.variable == variable) {
        return None;
    }
    // (Chosen in this run and waiting for the next start: it will, and the row says so at once.)
    let will = || !begin::sixty_runs() && super::sixty::is_clever() && is_chosen(s) && super::sixty::says(variable);
    let held = begin::of_sixty(variable) || will();
    let yours = is_the_players(variable) && (begin::sixty_runs() || is_chosen(s));
    let key = match who(variable, false, yours, on_a_radeon(), held) {
        Who::Sixty if variable == SCALE => return Some(i18n::format("look.scale.fps60", &[&begin::sixty_ends_at()])),
        Who::Sixty if may_be_the_players(variable, on_a_radeon()) => "look.sixty.row_held",
        Who::Sixty => "look.sixty.row_held_radeon",
        Who::Player => "look.sixty.row_yours",
        Who::Outside | Who::AsChosen => return None,
    };
    Some(i18n::text(key).to_owned())
}

/// For the row "60 fps": which rows are left to the player. None: none.
pub(in crate::panels::f1) fn left_to_you() -> Option<String> {
    let yours = locked(&YOURS).clone();
    let names: Vec<&str> = ROWS.iter().filter(|row| yours.contains(&row.variable)).map(label).collect();
    (!names.is_empty()).then(|| i18n::format("look.sixty.yours_list", &[&names.join(", ")]))
}

fn label(row: &Row) -> &'static str {
    let option = || super::game::settings::SETTINGS.iter().find(|def| def.env == Some(row.variable));
    match option().filter(|_| row.variable == SCALE) {
        Some(def) => menu::setting_label(def),
        None => extra::words(row.row, "label"),
    }
}

/// The player's own hand is on a row of the menu, before the click does what it does. A click on "60 fps" itself forgets the rows that were his. On a row
/// "60 fps" can say something of, while it is on or chosen: the row is his from here on. Where "60 fps" holds it in this run it lets go: the value it
/// held is the one the click goes on from, it counts as every change of that row counts (at once, or from the next start), and the line is written.
pub(in crate::panels::f1) fn by_hand(s: &mut State, item: Item) {
    if matches!(item, Item::Start(i) if extra::STARTS[i].key == SIXTY) {
        if menu::values(s).contains_key(LINE) {
            menu::set_value(s, LINE, None);
            tracing::info!("menu: a click on \"60 fps\": the rows the player had changed beside it are its own again from the next start with it");
        }
        locked(&YOURS).clear();
        return;
    }
    let Some(row) = row_of(s, item) else { return };
    if !(begin::sixty_runs() || is_chosen(s)) || !may_be_the_players(row.variable, on_a_radeon()) {
        return;
    }
    // (Clicked by mistake on a row it says nothing of here: it stays the player's, as it is.)
    if begin::of_sixty(row.variable) {
        let_go(s, row, item);
    }
    if !is_the_players(row.variable) {
        locked(&YOURS).push(row.variable);
        s.menu.note = Some(i18n::text("look.sixty.row_yours").to_owned());
    }
    let kept = menu::values(s).get(LINE).cloned();
    let line = with(kept.as_deref(), row.word);
    if kept.as_deref() != Some(line.as_str()) {
        menu::set_value(s, LINE, Some(&line));
        tracing::info!("menu: {} changed by the player with \"60 fps\" on: it is his from here on ({LINE} = {line})", row.row);
    }
}

/// "60 fps" lets go of a row it holds in this run.
fn let_go(s: &mut State, row: &'static Row, item: Item) {
    // (What the row shows while it is held: the value of the variable.)
    let ran = match item {
        Item::Start(i) => Some(extra::shown(s, i)),
        _ => None,
    };
    locked(&LET_GO).push((row.variable, ran));
    match (item, row.setting) {
        (Item::Start(i), false) => {
            // (A line of the menu's own file: it says what the variable says, and the click goes on from there.)
            let of = &extra::STARTS[i];
            if let Some((value, _)) = ran.and_then(|at| of.values.get(at)) {
                menu::set_value(s, of.key, Some(*value));
            }
        }
        _ => {
            if let Err(why) = crate::settings::let_go(row.row) {
                tracing::warn!("menu: {}: \"60 fps\" could not let go of it: {why}", row.row);
            }
            super::super::renew(s);
        }
    }
    tracing::info!("menu: \"60 fps\" lets go of {}: the player changes it himself", row.row);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Who wins, row by row.
    #[test]
    fn the_players_own_change_wins_over_sixty_and_a_variable_over_both() {
        for row in &ROWS {
            let variable = row.variable;
            for radeon in [false, true] {
                let may = !(radeon && variable == RAYS);
                // A variable from outside goes before everything, whatever else is so.
                for (changed, says) in [(false, false), (false, true), (true, false), (true, true)] {
                    assert_eq!(who(variable, true, changed, radeon, says), Who::Outside, "{variable}");
                }
                // The player's own change of the row goes before "60 fps", whether the table says something of it here or not.
                for says in [false, true] {
                    let without_him = if says { Who::Sixty } else { Who::AsChosen };
                    assert_eq!(who(variable, false, true, radeon, says), if may { Who::Player } else { without_him }, "{variable}, a Radeon: {radeon}");
                    // What he has not touched while it was on is as before: "60 fps" where its table says something, else his files.
                    assert_eq!(who(variable, false, false, radeon, says), without_him, "{variable}");
                }
            }
        }
        // Ray tracing on a Radeon alone stays with "60 fps".
        let kept_by_sixty: Vec<_> = ROWS.iter().filter(|row| !may_be_the_players(row.variable, true)).map(|row| row.word).collect();
        assert_eq!(kept_by_sixty, ["rays"]);
        assert!(ROWS.iter().all(|row| may_be_the_players(row.variable, false)));
    }

    /// The story of 1 January 2027: ray tracing turned on beside "60 fps" stays on from the next start, and only that row.
    #[test]
    fn a_row_changed_beside_sixty_stays_changed_at_the_next_start() {
        assert_eq!(stay(None, false), Vec::<&str>::new());
        assert_eq!(stay(Some(""), false), Vec::<&str>::new());
        let line = with(None, "rays");
        assert_eq!(line, "rays");
        assert_eq!(stay(Some(&line), false), [RAYS]);
        // One more row, and the same one twice: each once, in the table's order, whatever the order of the clicks.
        let line = with(Some(&with(Some(&line), "scale")), "reconstruction");
        assert_eq!(line, "rays,reconstruction,scale");
        assert_eq!(with(Some(&line), "rays"), line);
        assert_eq!(stay(Some(&line), false), [RAYS, RECONSTRUCTION, SCALE]);
        // On a Radeon the rays stay with "60 fps", and the rest is the player's.
        assert_eq!(stay(Some(&line), true), [RECONSTRUCTION, SCALE]);
        // However it is written: the launcher's hand, a player's, a row's name in the menu; a word nobody knows is left out and stops nothing.
        assert_eq!(stay(Some(" Scale ; ray_tracing, lead,nonsense,,far model"), false), [RAYS, SCALE, MODEL, FAR, LEAD]);
        assert_eq!(with(Some("nonsense"), "lead"), "lead");
        // All six have a word, a variable and a row, and no two share one.
        for (i, a) in ROWS.iter().enumerate() {
            assert_eq!(stay(Some(a.word), false), [a.variable]);
            assert_eq!(stay(Some(a.row), false), [a.variable]);
            assert_eq!(variable_of(a.row), Some(a.variable));
            assert!(ROWS.iter().skip(i + 1).all(|b| a.word != b.word && a.variable != b.variable && a.row != b.row), "{a:?}");
        }
        assert_eq!(variable_of(SIXTY), None);
    }

    /// The table leaves alone what the player changed himself, and all it says besides is as it was without that.
    #[test]
    fn the_table_counts_the_players_rows_as_said_before_it() {
        // (What the table of `sixty.rs` may say at all is what has a row here, but for the older FSR, which has none in the menu.)
        for variable in [RAYS, RECONSTRUCTION, SCALE, MODEL, FAR, LEAD] {
            assert!(ROWS.iter().any(|row| row.variable == variable), "{variable}");
        }
        // The engine's settings (`crate::settings`, whose `let_go` finds it by that name) have an option for each row whose choice they keep, by the same variable, and the menu a row for the others.
        for row in &ROWS {
            let option = xiaohu_native_game::settings::SETTINGS.iter().find(|def| def.env == Some(row.variable));
            assert_eq!(option.map(|def| def.key), row.setting.then_some(row.row), "{row:?}");
            if row.variable != SCALE {
                assert!(extra::start(row.row).is_some(), "{row:?}");
            }
        }
        let texts = ["row_held", "row_held_radeon", "row_yours", "yours_list"].map(|end| format!("look.sixty.{end}"));
        for key in &texts {
            assert!(i18n::lookup(key).is_some(), "{key}");
        }
    }

    /// Off brings back what was there: nothing of "60 fps" is in the player's files, and of his own rows only the one line is, which a click on it takes out.
    #[test]
    fn off_leaves_nothing_of_sixty_behind() {
        // (The line names rows. It has no value of any: what a row is stands where the player's choices always stood.)
        let line = with(Some(&with(None, "far")), "model");
        assert!(line.split(',').all(|word| ROWS.iter().any(|row| row.word == word)), "{line}");
        // Without the line, as a click on "60 fps" leaves it, the table has every row again.
        assert!(stay(None, false).is_empty() && stay(None, true).is_empty());
    }
}
