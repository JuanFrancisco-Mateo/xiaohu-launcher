//! Series S's own sharpening of its textures rests while DLSS or FSR makes the picture large (`XIAOHU_NATIVE_LEVEL_BIAS_RESTS=1`, off until a run has shown it).
//!
//! **Why.** The settings of a Series S have `texture_level_bias` at -1.5, those of a Series X at 0 (the title's own presets, read side by side on
//! 24 December 2026). It was made for the console's own upscaler. Under DLSS and FSR the engine adds a number of its own to the materials' samplers as well
//! (`render/samplers.rs`, `for_its_upscaler`), which is what NVIDIA's guide asks for, so with both a Series S asks for finer levels than any upscaler wants:
//! stripes and dots in fine patterns, and more of the card's memory read for each pixel.
//!
//! **What this does.** Where nobody chose anything for the row, a number below nought counts as nought while an upscaler of ours is at work. What the player
//! chose stays, `own` included, and so does a number of the engine's that is nought or above. On a Series X it does nothing. It is a softer picture where
//! nothing moves, and a calmer one where something does: a choice, and no saving behind the player's back.

use std::sync::OnceLock;

use super::Opt;

/// The row (`+0x620`, a decimal).
pub(super) const KEY: &str = "texture_level_bias";
const SWITCH: &str = "XIAOHU_NATIVE_LEVEL_BIAS_RESTS";

/// Whether it counts in this run.
pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on(SWITCH);
        if on {
            tracing::info!("settings: {KEY} below 0 that nobody chose counts as 0 while DLSS or FSR makes the picture large ({SWITCH}=1)");
        }
        on
    })
}

/// What the engine is to have for this row; none: it is another row, or nothing of it is ours. `own`: the engine's; `external`: DLSS or FSR is at work.
pub(super) fn in_force(o: &Opt, own: f64, external: bool) -> Option<f64> {
    (o.def.key == KEY && external && enabled()).then(|| rests(o.value(), o.alone, own)).flatten()
}

fn rests(chosen: Option<f64>, alone: bool, own: f64) -> Option<f64> {
    (chosen.is_none() && !alone && own < 0.0).then_some(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use xiaohu_native_game::settings::{Kind, SETTINGS, Target};

    #[test]
    fn only_a_number_below_nought_that_nobody_chose_rests() {
        assert_eq!(rests(None, false, -1.5), Some(0.0), "a Series S");
        assert_eq!([0.0, 0.5].map(|own| rests(None, false, own)), [None, None], "a Series X, and a softer one");
        assert_eq!([-1.5, -1.0, 0.0, 0.5].map(|chosen| rests(Some(chosen), false, -1.5)), [None; 4], "the player's");
        assert_eq!(rests(None, true, -1.5), None, "`own`");
    }

    #[test]
    fn the_row_is_the_one_meant_and_others_stay() {
        let row = |key: &str| SETTINGS.iter().find(|def| def.key == key).unwrap();
        assert_eq!(row(KEY).target, Target::Field { at: 0x620, kind: Kind::F32 });
        let of = |key| Opt { def: row(key), pick: None, env: None, classic: None, by_mode: false, alone: false, own: Some(-1.5), begun: None };
        assert_eq!(in_force(&of("lens_flares_screen_res_div_exponent"), -1.5, true), None);
        assert_eq!(in_force(&of(KEY), -1.5, false), None, "the engine's own upscaler wants it");
    }
}
