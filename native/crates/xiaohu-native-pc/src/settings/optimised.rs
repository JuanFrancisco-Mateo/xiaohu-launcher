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

/// Whether it is the second set (`=2`).
pub(super) fn second() -> bool {
    static SECOND: OnceLock<bool> = OnceLock::new();
    *SECOND.get_or_init(|| std::env::var(SWITCH).is_ok_and(|v| v.trim() == "2"))
}

/// The size under which things are left out in the second set; none: another field, the player wants the engine's own, or the engine leaves out as much.
pub(super) fn small_things(key: &str, alone: bool, own: f64) -> Option<f64> {
    small_things_in(second(), key, alone, own)
}

fn small_things_in(second: bool, key: &str, alone: bool, own: f64) -> Option<f64> {
    (second && key == "small_cull_threshold" && !alone && own < SMALL_THINGS_2).then_some(SMALL_THINGS_2)
}

/// Whether the optimised profile is enabled in this process (OFF unless explicitly set).
pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = second() || xiaohu_native_core::switch::on(SWITCH);
        if second() {
            tracing::info!("settings: the second optimised set is on ({SWITCH}=2): small and far things go sooner, trees and fog stay; what the player chose stays");
        } else if on {
            tracing::info!("settings: optimised game-settings profile active ({SWITCH}=1)");
        }
        on
    })
}

pub(super) fn draw_scale_with(on: bool) -> Option<f64> {
    on.then(|| if second() { DRAW_SCALE_2 } else { DRAW_SCALE })
}

pub(super) fn car_detail_with(on: bool) -> Option<f64> {
    on.then_some(CAR_DETAIL)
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
}
