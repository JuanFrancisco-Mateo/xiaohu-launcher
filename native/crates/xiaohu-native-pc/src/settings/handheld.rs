//! A start for graphics inside a processor and for handhelds (`XIAOHU_NATIVE_HANDHELD=1`, off by itself; `docs/HANDHELD.md`).
//!
//! Four rows get a value where nobody chose one, the way the launcher's mode gives them: the player's choice, here or in Classic, stays, and so does a
//! row's own variable. `=all` goes before the file and Classic as well (not before a row's own variable): the first start writes picks for the PC into
//! the file, so a tester's file has most of these rows chosen, and a test has to say one thing. Nothing is written anywhere.
//!
//! No such PC has sent a record. What the rows rest on stands beside each of them and in the doc, with what is known and what is reckoned.
use std::sync::OnceLock;

use super::Opt;

pub(super) const SWITCH: &str = "XIAOHU_NATIVE_HANDHELD";

/// What the switch asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Asked {
    No,
    /// Where nobody chose.
    Unchosen,
    /// Before the file and Classic, too.
    All,
}

/// Read once. (Off: nothing else of this file runs.)
pub(super) fn asked() -> Asked {
    static ASKED: OnceLock<Asked> = OnceLock::new();
    *ASKED.get_or_init(|| by_word(std::env::var(SWITCH).ok().as_deref(), || xiaohu_native_core::switch::on(SWITCH)))
}

/// `on`: what the switch is as every other one reads it, for a word that is not `all`.
fn by_word(word: Option<&str>, on: impl FnOnce() -> bool) -> Asked {
    match word.map(str::trim) {
        None | Some("") => Asked::No,
        Some(word) if word.eq_ignore_ascii_case("all") => Asked::All,
        Some(_) if on() => Asked::Unchosen,
        Some(_) => Asked::No,
    }
}

/// The rows, by key and the text of the choice. `little`: a PC with 16 GB or less (`system::ram::is_small`), where the card's memory and the game's are
/// the same few.
fn rows(little: bool) -> [(&'static str, &'static str); 4] {
    [
        // What comes behind the upscaler is drawn at the picture's size, and the upscaler's own time goes by it: AMD's page on its upscaler has about 3 ms
        // on an RX 6500 XT for 1920x1080 (as a search gave it, not read on the page). As many lines in the screen's shape: `chosen_on` fills it, 1280x800
        // on a handheld's.
        ("resolution", "1280x720"),
        // 853x480 drawn. Fewer help little: in two records of an RX 6950 XT the card worked 17.2 ms with 640x360 drawn and 17.9 with 1280x720 (both with
        // a mark around every draw, which makes either longer).
        ("upscaler_mode", "quality"),
        // As a Steam Deck has it (`by_screen`): the screen's rule would hold it to 60, which no such card is reckoned to reach, and frames come unevenly.
        ("frame_rate", "30"),
        // The smaller console at 960x540 with one level less is reckoned at 4.5 GB, the second takes some 170 MiB more (`panels/f1/base/rig.rs`).
        ("texture_detail", if little { "2 levels down" } else { "1 level down" }),
    ]
}

fn value(o: &Opt, text: &str) -> Option<f64> {
    super::choice(o.def, text).flatten().map(|at| o.def.choices[at].value)
}

/// Whether the row has the start's value and nobody's own.
fn holds(o: &Opt, value: f64) -> bool {
    o.env.is_none() && o.pick.is_none() && !o.alone && o.by_mode && o.classic == Some(value)
}

/// Gives the rows their values. What the player chose stays, unless all is asked for; a row's own variable goes first in either case ([`Opt::value`]).
pub(super) fn fill(opts: &mut [Opt], asked: Asked, little: bool) {
    if asked == Asked::No {
        return;
    }
    for (key, text) in rows(little) {
        let Some(o) = opts.iter_mut().find(|o| o.def.key == key) else { continue };
        let Some(value) = value(o, text) else { continue };
        let chosen = o.pick.is_some() || o.alone || (o.classic.is_some() && !o.by_mode);
        if chosen && asked != Asked::All {
            continue;
        }
        (o.pick, o.alone, o.classic, o.by_mode) = (None, false, Some(value), true);
    }
}

/// The line for the log, once the rows are filled: that it is on, for which card and PC, what it set and what it left. `card`: the name of the one that
/// will draw and the bytes it counts as; `memory`: the PC's bytes.
fn said(opts: &[Opt], asked: Asked, little: bool, card: Option<&(String, u64)>, memory: u64) -> Option<String> {
    if asked == Asked::No {
        return None;
    }
    let (mut set, mut left) = (Vec::new(), Vec::new());
    for (key, text) in rows(little) {
        let Some(o) = opts.iter().find(|o| o.def.key == key) else { continue };
        if value(o, text).is_some_and(|value| holds(o, value)) {
            set.push(format!("{key} = {text}"));
        } else {
            left.push(format!("{key} = {}", o.value().map_or_else(|| "default".to_owned(), |v| o.text(v))));
        }
    }
    let list = |rows: &[String]| if rows.is_empty() { "nothing".to_owned() } else { rows.join(", ") };
    let word = if asked == Asked::All { "all" } else { "1" };
    let card = card.map_or_else(|| "no card known".to_owned(), |(name, bytes)| format!("{name}, which counts as {} MiB", bytes >> 20));
    let before = if asked == Asked::All { "set, before the file and Classic" } else { "set where nobody chose" };
    let hint = if left.is_empty() || asked == Asked::All { "" } else { "; `=all` goes before the file, too" };
    Some(format!(
        "settings: the start for graphics inside a processor is on ({SWITCH}={word}): {card}, in a PC with {} MiB; {before}: {}; left as chosen: {}{hint}",
        memory >> 20,
        list(&set),
        list(&left)
    ))
}

/// Says in the log what came of it. Once, by [`super::load`].
pub(super) fn tell(opts: &[Opt]) {
    let asked = asked();
    if asked == Asked::No {
        return;
    }
    let chosen = opts.iter().find(|o| o.def.key == "adapter").and_then(Opt::value);
    let cards = crate::render::cards_to_choose();
    let card = super::classic::drawing(chosen, &cards);
    if let Some(line) = said(opts, asked, crate::system::ram::is_small(), card, crate::system::ram::all()) {
        tracing::info!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use xiaohu_native_game::settings::SETTINGS;

    use super::*;

    fn nothing_chosen() -> Vec<Opt> {
        SETTINGS.iter().map(|def| Opt { def, pick: None, env: None, classic: None, by_mode: false, alone: false, own: None, begun: None }).collect()
    }

    fn at(key: &str) -> usize {
        SETTINGS.iter().position(|def| def.key == key).unwrap_or_else(|| panic!("there is no option {key}"))
    }

    fn texts(opts: &[Opt], little: bool) -> Vec<String> {
        rows(little).iter().map(|(key, _)| opts[at(key)].value().map_or_else(|| "default".to_owned(), |v| opts[at(key)].text(v))).collect()
    }

    #[test]
    fn off_changes_nothing_and_says_nothing() {
        let mut opts = nothing_chosen();
        fill(&mut opts, Asked::No, true);
        assert!(opts.iter().all(|o| o.value().is_none() && !o.by_mode));
        assert_eq!(said(&opts, Asked::No, true, None, 0), None);
        let on = || true;
        assert_eq!([None, Some(""), Some(" ")].map(|word| by_word(word, on)), [Asked::No; 3]);
        assert_eq!([Some("1"), Some("all"), Some(" ALL ")].map(|word| by_word(word, on)), [Asked::Unchosen, Asked::All, Asked::All]);
        assert_eq!(by_word(Some("0"), || false), Asked::No);
    }

    #[test]
    fn every_row_is_an_option_with_that_choice() {
        for little in [false, true] {
            for (key, text) in rows(little) {
                assert!(value(&nothing_chosen()[at(key)], text).is_some(), "{key} = {text}");
            }
        }
        // (Each has a variable of its own, which goes before the start's.)
        assert!(rows(true).iter().all(|(key, _)| SETTINGS[at(key)].env.is_some()));
    }

    #[test]
    fn it_fills_what_nobody_chose_and_the_memory_says_how_coarse_the_textures_are() {
        let mut opts = nothing_chosen();
        fill(&mut opts, Asked::Unchosen, true);
        assert_eq!(texts(&opts, true), ["1280x720", "quality", "30", "2 levels down"]);
        // Not as a choice of the player's: the picture still takes the screen's shape, and the menu shows no pick.
        assert!(rows(true).iter().all(|(key, _)| !opts[at(key)].is_chosen() && opts[at(key)].pick.is_none()));
        let mut opts = nothing_chosen();
        fill(&mut opts, Asked::Unchosen, false);
        assert_eq!(texts(&opts, false)[3], "1 level down");
        // What the launcher's mode has is nobody's choice either.
        let mut opts = nothing_chosen();
        (opts[at("resolution")].classic, opts[at("resolution")].by_mode) = (value(&opts[at("resolution")], "2560x1440"), true);
        fill(&mut opts, Asked::Unchosen, true);
        assert_eq!(texts(&opts, true)[0], "1280x720");
    }

    #[test]
    fn what_the_player_chose_stays_unless_all_is_asked_for() {
        let chosen = || {
            let mut opts = nothing_chosen();
            // In the file, as its own there, in Classic, and by a variable.
            opts[at("resolution")].pick = SETTINGS[at("resolution")].choices.iter().position(|c| c.text == "1920x1080");
            opts[at("upscaler_mode")].alone = true;
            opts[at("frame_rate")].classic = Some(60.0);
            opts[at("texture_detail")].env = Some(0.0);
            opts
        };
        let mut opts = chosen();
        fill(&mut opts, Asked::Unchosen, true);
        assert_eq!(texts(&opts, true), ["1920x1080", "default", "60", "full"]);
        let line = said(&opts, Asked::Unchosen, true, Some(&("AMD Radeon(TM) 780M".to_owned(), 7 << 30)), 15 << 30).unwrap();
        assert!(line.contains("XIAOHU_NATIVE_HANDHELD=1") && line.contains("AMD Radeon(TM) 780M, which counts as 7168 MiB, in a PC with 15360 MiB"), "{line}");
        assert!(line.contains("set where nobody chose: nothing; left as chosen: resolution = 1920x1080, upscaler_mode = default, frame_rate = 60, texture_detail = full; `=all`"), "{line}");
        let mut opts = chosen();
        fill(&mut opts, Asked::All, true);
        // The variable of a row still goes first.
        assert_eq!(texts(&opts, true), ["1280x720", "quality", "30", "full"]);
        let line = said(&opts, Asked::All, true, None, 0).unwrap();
        assert!(line.contains("=all): no card known") && line.ends_with("set, before the file and Classic: resolution = 1280x720, upscaler_mode = quality, frame_rate = 30; left as chosen: texture_detail = full"), "{line}");
    }
}
