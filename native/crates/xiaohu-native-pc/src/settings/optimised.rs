//! Opt-in "Optimised" game-settings profile (`XIAOHU_NATIVE_OPTIMISED=1`, OFF by default).
//!
//! Keeps Series X textures, sun shadows, global illumination, reflections, crowds, and materials
//! intact while capping the four game-setting groups that gave the largest frame-time and BVH
//! savings for minimal side-by-side visual change (`draw_distance` 75%, `tree_quality`/`imposter_quality`
//! low, `vehicle_hd_count` 1 + `car_detail_distance` 50%, `volumetrics_*` low, `bvh_quality` low).
//! Every explicit player choice (F1, settings.ini including `= own`, Classic, or env var) always
//! wins, and no field is ever raised above the console preset's own value.
//!
//! `XIAOHU_NATIVE_OPTIMISED=2` is a second set, for the city: trees, their far pictures and the fog stay as the console has them (lowered they gave
//! about nothing there by day, and in the woods the trees were seen to turn flat), and what is small or far goes sooner instead: `draw_distance` 70 %,
//! `small_cull_threshold` 2 (Series S has 1). Cars and `bvh_quality` are as in the first set.
//!
//! `XIAOHU_NATIVE_OPTIMISED=3` is both together: all that the first set lowers, and small and far things go as soon as in the second. Nothing in it is
//! new; it is for "60 fps", which had the first set alone and so drew more small things, and further, than a start without it has by itself.

//!
//! `XIAOHU_NATIVE_FARTHER=1` is the other way, for a card with room: things and cars keep their detail a quarter further, small things are drawn that
//! both consoles leave out, and trees and their far pictures are at least on high. A card of less than 11 GiB, and a PC with either set above, stays as it is.
//!
//! `XIAOHU_NATIVE_OPTIMISED_FURTHER=1` is one step further than whichever set is on: things keep their detail to 55 % of the distance and cars to 40 %. It is
//! for the last step of "Extra fps" (`panels/f1/base/extra_fps.rs`), is seen, and without a set it does nothing.

use std::sync::OnceLock;

/// Environment switch name (OFF by default).
pub(super) const SWITCH: &str = "XIAOHU_NATIVE_OPTIMISED";
/// Default draw-distance scale when the profile is active and the player did not choose one.
pub(super) const DRAW_SCALE: f64 = 0.75;
/// Default car-detail distance share when the profile is active and the player did not choose one.
pub(super) const CAR_DETAIL: f64 = 0.5;

/// The same of the second set. The size under which things are left out goes only with the set's own draw distance, not with one the player chose.
pub(super) const DRAW_SCALE_2: f64 = 0.7;
const SMALL_THINGS_2: f64 = 2.0;

/// One step further than the set that is on. (Cars: under 37.5 % those further off get simpler lights and trim, and at 25 % cars close by look blocky.)
const FURTHER: &str = "XIAOHU_NATIVE_OPTIMISED_FURTHER";
const DRAW_SCALE_FURTHER: f64 = 0.55;
const CAR_DETAIL_FURTHER: f64 = 0.4;

/// Whether that is asked for, and nobody wants more of what is far.
pub(super) fn further() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on(FURTHER) && !farther();
        if on {
            tracing::info!("settings: one step further than the optimised set ({FURTHER}=1): things to {:.0} % of the distance, cars to {:.0} %; what the player chose stays", DRAW_SCALE_FURTHER * 100.0, CAR_DETAIL_FURTHER * 100.0);
        }
        on
    })
}

/// A set's own share, or the lesser one of the step further.
fn deeper(own: f64, further: bool, least: f64) -> f64 {
    if further { own.min(least) } else { own }
}

/// A set's own draw distance, or that of the step further.
pub(super) fn draw_scale_further(own: f64) -> f64 {
    deeper(own, further(), DRAW_SCALE_FURTHER)
}

/// Further than the console: asked for, and only where the card has the room.
const FARTHER: &str = "XIAOHU_NATIVE_FARTHER";
/// (A card sold with 12 GB has some 11.7 GiB.)
const ROOM: u64 = 11 << 30;
/// How far things and cars keep their detail then. (Not more: with four times as far the engine ran out of places, `engine/object_room.rs`.)
const BY: f64 = 1.25;
/// The size under which things are left out then (both consoles have 1), and the least quality of trees and their far pictures (high).
const SMALL_THINGS_FARTHER: f64 = 0.5;
const TREES_FARTHER: f64 = 2.0;

/// Whether what is far keeps its detail longer than on the console.
pub(super) fn farther() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if !xiaohu_native_core::switch::on(FARTHER) {
            return false;
        }
        let memory = crate::render::card_memory_to_be();
        let on = goes_farther(memory, small_sooner() || xiaohu_native_core::switch::on(SWITCH));
        let what = if on { "far things keep their detail a quarter further" } else { "not used: the card has less than 11 GiB, or an optimised set is on" };
        tracing::info!("settings: {FARTHER}=1, a card of {} MiB: {what}; what the player chose stays", memory >> 20);
        on
    })
}

fn goes_farther(memory: u64, optimised: bool) -> bool {
    memory >= ROOM && !optimised
}

/// What a field nobody chose is raised to; none: it has as much, or it is another field.
fn raised(key: &str, chosen: Option<f64>, alone: bool, own: f64) -> Option<f64> {
    let trees = matches!(key, "tree_quality" | "imposter_quality");
    (trees && chosen.is_none() && !alone && own < TREES_FARTHER).then_some(TREES_FARTHER)
}

fn small_things_farther(key: &str, alone: bool, own: f64) -> Option<f64> {
    (key == "small_cull_threshold" && !alone && own > SMALL_THINGS_FARTHER).then_some(SMALL_THINGS_FARTHER)
}

/// Whether it is the second set (`=2`).
pub(super) fn second() -> bool {
    static SECOND: OnceLock<bool> = OnceLock::new();
    *SECOND.get_or_init(|| std::env::var(SWITCH).is_ok_and(|v| v.trim() == "2"))
}

/// Whether it is both sets together (`=3`).
pub(super) fn both() -> bool {
    static BOTH: OnceLock<bool> = OnceLock::new();
    *BOTH.get_or_init(|| which(std::env::var(SWITCH).ok().as_deref()) == Set::Both)
}

/// Whether small and far things go sooner: in the second set, and in both together.
pub(super) fn small_sooner() -> bool {
    second() || both()
}

/// Which set a word of the switch means.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Set {
    /// No set, or what `switch::on` makes of the word: the first.
    FirstOrNone,
    Second,
    Both,
}

fn which(word: Option<&str>) -> Set {
    match word.map(str::trim) {
        Some("2") => Set::Second,
        Some("3") => Set::Both,
        _ => Set::FirstOrNone,
    }
}

/// The size under which things are left out in the second set; none: another field, the player wants the engine's own, or the engine leaves out as much.
pub(super) fn small_things(key: &str, alone: bool, own: f64) -> Option<f64> {
    if farther() { small_things_farther(key, alone, own) } else { small_things_in(small_sooner(), key, alone, own) }
}

fn small_things_in(second: bool, key: &str, alone: bool, own: f64) -> Option<f64> {
    (second && key == "small_cull_threshold" && !alone && own < SMALL_THINGS_2).then_some(SMALL_THINGS_2)
}

/// Whether the optimised profile, or [`farther`], is enabled in this process (OFF unless explicitly set).
pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = small_sooner() || xiaohu_native_core::switch::on(SWITCH);
        if farther() {
            return true;
        }
        if both() {
            tracing::info!("settings: both optimised sets are on together ({SWITCH}=3): what the first lowers, and small and far things go as soon as in the second; what the player chose stays");
        } else if second() {
            tracing::info!("settings: the second optimised set is on ({SWITCH}=2): small and far things go sooner, trees and fog stay; what the player chose stays");
        } else if on {
            tracing::info!("settings: optimised game-settings profile active ({SWITCH}=1)");
        }
        on
    })
}

pub(super) fn draw_scale_with(on: bool) -> Option<f64> {
    on.then(|| match () {
        () if farther() => BY,
        () if small_sooner() => DRAW_SCALE_2,
        () => DRAW_SCALE,
    })
}

pub(super) fn car_detail_with(on: bool) -> Option<f64> {
    on.then(|| if farther() { BY } else { deeper(CAR_DETAIL, further(), CAR_DETAIL_FURTHER) })
}

pub(super) fn car_detail() -> Option<f64> {
    car_detail_with(enabled())
}

/// Upper cap for each title settings-block field trimmed by the optimised profile.
fn cap_for(key: &str, second: bool) -> Option<f64> {
    match key {
        "tree_quality" | "imposter_quality" | "volumetrics_lighting_quality" | "volumetrics_raymarch_quality" if second => None,
        "bvh_quality"
        | "tree_quality"
        | "imposter_quality"
        | "volumetrics_lighting_quality"
        | "volumetrics_raymarch_quality" => Some(0.0),
        "vehicle_hd_count" => Some(1.0),
        _ => None,
    }
}

/// Value to write for `key` given explicit player choice `chosen`, explicit `own` opt-out `alone`,
/// console preset default `own`, and whether the optimised profile is active. Never overrides any
/// player choice (including `key = own`) and never raises `own`.
pub(super) fn held_with(key: &str, chosen: Option<f64>, alone: bool, own: f64, on: bool) -> Option<f64> {
    if farther() {
        return if on { raised(key, chosen, alone, own) } else { None };
    }
    held_in(second(), key, chosen, alone, own, on)
}

fn held_in(second: bool, key: &str, chosen: Option<f64>, alone: bool, own: f64, on: bool) -> Option<f64> {
    if !on || chosen.is_some() || alone {
        return None;
    }
    let cap = cap_for(key, second)?;
    (own > cap).then_some(cap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn farther_needs_a_card_with_room_and_leaves_what_was_chosen() {
        assert!(goes_farther(11_900 << 20, false) && goes_farther(16 << 30, false));
        assert!(!goes_farther(8 << 30, false) && !goes_farther(10 << 30, false) && !goes_farther(0, false), "no room, or not known");
        assert!(!goes_farther(16 << 30, true), "an optimised set goes first");
        for trees in ["tree_quality", "imposter_quality"] {
            assert_eq!([0.0, 1.0, 2.0, 3.0].map(|own| raised(trees, None, false, own)), [Some(2.0), Some(2.0), None, None]);
            assert_eq!([raised(trees, Some(0.0), false, 0.0), raised(trees, None, true, 0.0)], [None, None], "the player's");
        }
        assert_eq!(raised("bvh_quality", None, false, 0.0), None);
        let small = "small_cull_threshold";
        assert_eq!([0.0, 0.5, 1.0].map(|own| small_things_farther(small, false, own)), [None, None, Some(0.5)]);
        assert_eq!([small_things_farther(small, true, 1.0), small_things_farther("grass_lod", false, 1.0)], [None, None]);
        assert!(BY as f32 <= crate::engine::car_detail::MOST);
    }

    #[test]
    fn a_step_further_is_less_than_either_set_and_never_more() {
        assert_eq!([DRAW_SCALE, DRAW_SCALE_2].map(|own| deeper(own, true, DRAW_SCALE_FURTHER)), [0.55; 2]);
        assert_eq!([DRAW_SCALE, DRAW_SCALE_2].map(|own| deeper(own, false, DRAW_SCALE_FURTHER)), [0.75, 0.7]);
        assert_eq!((deeper(CAR_DETAIL, true, CAR_DETAIL_FURTHER), deeper(0.3, true, CAR_DETAIL_FURTHER)), (0.4, 0.3));
        assert!(CAR_DETAIL_FURTHER > 0.375 && CAR_DETAIL_FURTHER as f32 >= crate::engine::car_detail::LEAST);
        if std::env::var_os(FURTHER).is_none() {
            assert!(!further(), "off by itself");
        }
    }

    #[test]
    fn off_changes_nothing_and_on_caps_only_higher_unchosen_fields() {
        for key in ["bvh_quality", "tree_quality", "imposter_quality", "vehicle_hd_count", "volumetrics_lighting_quality", "volumetrics_raymarch_quality"] {
            assert_eq!(held_with(key, None, false, 2.0, false), None, "{key} off");
            assert_eq!(held_with(key, Some(2.0), false, 2.0, true), None, "{key} player wins");
            assert_eq!(held_with(key, None, true, 2.0, true), None, "{key} own opt-out wins");
            assert_eq!(held_with(key, None, false, 0.0, true), None, "{key} never raised");
        }
        assert_eq!(draw_scale_with(false), None);
        assert_eq!(draw_scale_with(true), Some(0.75));
        assert_eq!(car_detail_with(false), None);
        assert_eq!(car_detail_with(true), Some(0.5));
        assert_eq!(held_with("vehicle_hd_count", None, false, 4.0, true), Some(1.0));
        assert_eq!(held_with("vehicle_hd_count", None, false, 1.0, true), None);
        assert_eq!(held_with("bvh_quality", None, false, 2.0, true), Some(0.0));
        assert_eq!(held_with("volumetrics_raymarch_quality", None, false, 2.0, true), Some(0.0));
        // Series X look-defining fields stay untouched.
        for kept in ["global_illumination_quality", "directional_shadow_quality", "reflection_quality", "lighting_quality", "water_simulation_quality"] {
            assert_eq!(held_with(kept, None, false, 2.0, true), None, "{kept} kept");
        }
    }

    #[test]
    fn the_second_set_keeps_trees_and_fog_and_leaves_small_things_out() {
        for kept in ["tree_quality", "imposter_quality", "volumetrics_lighting_quality", "volumetrics_raymarch_quality", "directional_shadow_quality"] {
            assert_eq!(held_in(true, kept, None, false, 2.0, true), None, "{kept} stays");
        }
        assert_eq!(held_in(true, "bvh_quality", None, false, 2.0, true), Some(0.0));
        assert_eq!(held_in(true, "vehicle_hd_count", None, false, 4.0, true), Some(1.0));
        assert_eq!(held_in(true, "bvh_quality", Some(2.0), false, 2.0, true), None, "the player's");
        assert_eq!(held_in(true, "bvh_quality", None, true, 2.0, true), None, "`own`");
        assert_eq!(held_in(true, "bvh_quality", None, false, 2.0, false), None, "off");

        let small = "small_cull_threshold";
        assert_eq!(small_things_in(true, small, false, 0.0), Some(2.0));
        assert_eq!(small_things_in(true, small, false, 1.0), Some(2.0));
        assert_eq!(small_things_in(true, small, false, 4.0), None, "the engine leaves out more");
        assert_eq!(small_things_in(true, small, true, 0.0), None, "`own`");
        assert_eq!(small_things_in(true, "object_detail_distance", false, 1.0), None);
        assert_eq!(small_things_in(false, small, false, 0.0), None, "not in the first set");
    }

    /// `=3` is the first set's fields and the second's small things: `held_in` takes it for the first, `small_things_in` for the second.
    #[test]
    fn both_sets_together_lower_trees_and_fog_and_leave_small_things_out() {
        assert_eq!([None, Some(""), Some("1"), Some("on"), Some("2"), Some(" 3 "), Some("4")].map(which), [Set::FirstOrNone, Set::FirstOrNone, Set::FirstOrNone, Set::FirstOrNone, Set::Second, Set::Both, Set::FirstOrNone]);
        // (With `=3` `second()` is false and `small_sooner()` true.)
        let (second, sooner) = (false, true);
        for lowered in ["tree_quality", "imposter_quality", "volumetrics_lighting_quality", "volumetrics_raymarch_quality", "bvh_quality"] {
            assert_eq!(held_in(second, lowered, None, false, 2.0, true), Some(0.0), "{lowered}");
            assert_eq!(held_in(second, lowered, Some(2.0), false, 2.0, true), None, "{lowered}: the player's");
        }
        assert_eq!(held_in(second, "vehicle_hd_count", None, false, 4.0, true), Some(1.0));
        assert_eq!(small_things_in(sooner, "small_cull_threshold", false, 1.0), Some(2.0));
        assert_eq!(small_things_in(sooner, "small_cull_threshold", true, 1.0), None, "`own`");
        assert_eq!((DRAW_SCALE_2, DRAW_SCALE), (0.7, 0.75));
    }
}
