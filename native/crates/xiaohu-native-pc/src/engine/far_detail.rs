// SPDX-License-Identifier: GPL-3.0-or-later
//! F1's row "More detail far away" (`XIAOHU_NATIVE_FAR_DETAIL=1`; off by itself, from the next start on): what keeps things far away finer, and what lets them
//! come in softly, together. Nobody has measured what it costs; it has more to draw, so it takes some of the card.
//!
//! Each part has a switch of its own, which goes first (`=0` leaves it out), and compares the title's code before it changes any of it:
//!
//! - softer: [`super::gradient`], [`super::world_fade`], and the tree fade of [`super::mends`]
//! - farther: [`super::tree_quality`] (trees half as far again), [`super::model_detail`] (things and people, by the lines of the picture, [`by_lines`])
//!
//! The finer models of trees go by the second of the farther ones, too. `XIAOHU_NATIVE_TREE_DISTANCE` would come on top of that, so the row has it only where
//! the player has `XIAOHU_NATIVE_MODEL_DETAIL` off ([`tree_models`]).
//!
//! The farther ones rest on a card with less than [`ROOM`], beside "Simpler far things" or "60 fps", which ask for the opposite, and where the player has already
//! asked for more by another way ([`raised`]): one would be multiplied by the other. A card that runs full makes far textures coarser as without the row.
//!
//! Not in the row: [`super::tree_change`]. In one place it writes to the stack of the title's function that calls it, and nothing here shows that this function
//! has set that room aside. Its own switch, `XIAOHU_NATIVE_TREE_CHANGE=1`, is still there.
//!
//! After a run with the row that was cut short the row goes off, until the player turns it on again ([`super::threads_async`], `ended_badly`).
use std::sync::OnceLock;

use xiaohu_native_game::settings::SETTINGS;

pub(crate) const BUNDLE: &str = "XIAOHU_NATIVE_FAR_DETAIL";
/// "Simpler far things", which "60 fps" turns on, too.
const SIMPLER: &str = "XIAOHU_NATIVE_OPTIMISED";
/// "Farther than the console", of the settings.
const FARTHER: &str = "XIAOHU_NATIVE_FARTHER";
/// The settings that say how far things keep their detail, as a share of the title's own.
const DISTANCES: [&str; 2] = ["draw_distance", "object_detail_distance"];
/// (A card sold with 8 GB says a little less.)
const ROOM: u64 = 7 << 30;
/// The switch for all models, trees among them.
const MODELS: &str = "XIAOHU_NATIVE_MODEL_DETAIL";
/// How much farther trees go.
const TREES: &str = "1.5";

pub(crate) fn bundled() -> bool {
    xiaohu_native_core::switch::on(BUNDLE)
}

/// What the variable `switch` says, if it says anything.
fn own_word(switch: &str) -> Option<String> {
    std::env::var(switch).ok().filter(|said| !said.trim().is_empty())
}

/// Whether one of the softer parts is wanted.
pub(super) fn softer(switch: &str) -> bool {
    super::mends::own_or(switch, BUNDLE)
}

/// Whether the player has things keep their detail farther out already, as the settings are at the start.
fn raised() -> bool {
    let share = |key: &str| SETTINGS.iter().find(|setting| setting.key == key).and_then(|setting| crate::settings::wanted(setting.target));
    xiaohu_native_core::switch::on(FARTHER) || is_more(DISTANCES.map(share))
}

fn is_more(shares: [Option<f64>; 2]) -> bool {
    shares.into_iter().flatten().any(|share| share > 1.0)
}

/// Whether the row asks for the farther parts too.
fn farther() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if !bundled() {
            return false;
        }
        let memory = crate::render::card_memory_to_be();
        let simpler = own_word(SIMPLER).is_some_and(|said| matches!(said.trim(), "2" | "3")) || xiaohu_native_core::switch::on(SIMPLER);
        let raised = raised();
        let on = goes_farther(memory, simpler, raised);
        let what = match (on, simpler, raised) {
            (true, ..) => "trees, things and people keep their detail farther out, and changes are softer",
            (_, true, _) => "only the softer changes: far things are to be simpler (XIAOHU_NATIVE_OPTIMISED)",
            (.., true) => "only the softer changes: the draw distance or the object detail distance is above 100 %, or XIAOHU_NATIVE_FARTHER is on",
            _ => "only the softer changes: the card has less than 7 GiB",
        };
        tracing::info!("the engine: {BUNDLE}=1, a card of {} MiB: {what}; the own switch of each part goes first", memory >> 20);
        on
    })
}

fn goes_farther(memory: u64, simpler: bool, raised: bool) -> bool {
    memory >= ROOM && !simpler && !raised
}

/// What the switch for how far trees are real ones says; without a word of its own, how far the row has them.
pub(super) fn trees(switch: &str) -> Option<String> {
    own_word(switch).or_else(|| farther().then(|| TREES.to_owned()))
}

/// The same for how far those keep their finer models. The row leaves that to the switch for all models, unless that one is off.
pub(super) fn tree_models(switch: &str) -> Option<String> {
    own_word(switch).or_else(|| (farther() && models_are_off(own_word(MODELS).as_deref())).then(|| TREES.to_owned()))
}

/// Whether the player has the switch for all models off. (Where it says nothing the row sets it.)
fn models_are_off(said: Option<&str>) -> bool {
    said.is_some_and(super::model_detail::is_off)
}

/// The same for things and people.
pub(super) fn models(switch: &str, lines: u32) -> Option<String> {
    own_word(switch).or_else(|| farther().then(|| by_lines(lines).to_string()))
}

/// The more lines the picture has, the farther away a coarse model is seen as one. (Twice as far with 2160 is what the switches' own `auto` has; that is a
/// lot of models for a row that everybody can turn on.)
fn by_lines(lines: u32) -> f32 {
    (lines as f32 / 1080.0).clamp(1.25, 1.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_asked_for_unless_the_row_is_on() {
        for switch in ["XIAOHU_NATIVE_LOD_GRADIENT", "XIAOHU_NATIVE_TREE_REACH", "XIAOHU_NATIVE_TREE_DISTANCE", "XIAOHU_NATIVE_MODEL_DETAIL", "XIAOHU_NATIVE_PEOPLE_DETAIL"] {
            if [switch, BUNDLE].iter().all(|name| std::env::var_os(name).is_none()) {
                assert!(!softer(switch) && trees(switch).is_none() && tree_models(switch).is_none() && models(switch, 2160).is_none(), "{switch}");
            }
        }
    }

    #[test]
    fn the_farther_parts_want_a_card_with_room_and_nobody_who_wants_less() {
        assert!(goes_farther(7_957 << 20, false, false) && goes_farther(16 << 30, false, false));
        assert!(!goes_farther(6 << 30, false, false) && !goes_farther(0, false, false), "no room, or not known");
        assert!(!goes_farther(16 << 30, true, false) && !goes_farther(16 << 30, false, true) && !goes_farther(16 << 30, true, true));
    }

    #[test]
    fn the_farther_parts_rest_where_the_player_has_raised_a_distance() {
        assert!(DISTANCES.iter().all(|key| SETTINGS.iter().any(|setting| setting.key == *key)));
        assert!(is_more([Some(1.1), None]) && is_more([None, Some(1.5)]) && is_more([Some(0.6), Some(2.0)]));
        assert!(!is_more([None; 2]) && !is_more([Some(1.0); 2]) && !is_more([Some(0.7), None]));
    }

    #[test]
    fn trees_are_not_multiplied_twice() {
        assert!(!models_are_off(None), "the row sets it");
        assert!(["1", "auto", "1.5", "2x"].iter().all(|said| !models_are_off(Some(said))));
        assert!(["0", "off", "stock"].iter().all(|said| models_are_off(Some(said))));
    }

    #[test]
    fn more_lines_keep_models_farther_and_never_more_than_half_as_far_again() {
        assert_eq!([0, 1080, 1440, 1620, 2160, 4320].map(by_lines), [1.25, 1.25, 4.0 / 3.0, 1.5, 1.5, 1.5]);
    }
}
