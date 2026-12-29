//! Dynamic resolution-divisor floor for night lens flares (`XIAOHU_NATIVE_FLARE_FLOOR=0`: none).
//!
//! **Why.** The title's settings block holds `lens_flares_screen_res_div_exponent` at offset `+0x568`
//! (`Kind::I32`, defined in `xiaohu_native_game::settings::SETTINGS`), which divides the post-process
//! resolution by `2^div` for the lens-flare BrightPass target. Its stock default `2` (`1/4` height)
//! was tuned for console resolutions (180 px tall at 720p internal, 270 px at 1080p). With an external
//! upscaler (DLSS or FSR) post-process runs at full output size instead of roughly `2/3`; at 1440p or
//! 4K, `div = 2` makes BrightPass 360–540 px tall and produces oversized night starbursts.
//!
//! **What this does.** Where the player chose nothing for it, holds `div` to a floor in `2..=3` so
//! BrightPass height stays at most 270 px (1440p+DLSS/FSR -> 3 / 180 px, 4K+DLSS/FSR -> 3 / 270 px,
//! 4K without external upscaler -> 3 / 180 px, 1080p -> stays 2 / 270 px so flares are not crushed
//! down to 135 px). Whatever the player chose stays, finer or coarser.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Engine setting key in `xiaohu_native_game::settings::SETTINGS` (`+0x568`, `Kind::I32`).
pub(super) const KEY: &str = "lens_flares_screen_res_div_exponent";

/// Environment switch name (on by itself).
const SWITCH: &str = "XIAOHU_NATIVE_FLARE_FLOOR";

/// Maximum BrightPass height in pixels allowed before raising the divisor from 2 to 3.
const MAX_HEIGHT_PX: u32 = 270;
/// Minimum divisor (title default) and maximum automatic floor.
const MIN_DIV: u32 = 2;
const MAX_DIV: u32 = 3;
/// Minimum longest side (in pixels) kept at the raised divisor.
const MIN_LONG_SIDE_PX: u32 = 128;

/// Whether the floor counts in this process.
pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::system::ram::on(SWITCH))
}

/// Minimum power-of-two divisor (`2..=3`) for output size `(out_w, out_h)` so the lens-flare
/// BrightPass target stays at most `270` px tall.
pub(super) fn min_div((out_w, out_h): (u32, u32), external_upscaler: bool) -> u32 {
    let (pw, ph) = if external_upscaler {
        (out_w, out_h)
    } else {
        ((u64::from(out_w) * 2 / 3) as u32, (u64::from(out_h) * 2 / 3) as u32)
    };
    let mut div = MIN_DIV;
    while div < MAX_DIV && (ph >> div) > MAX_HEIGHT_PX {
        div += 1;
    }
    while div > MIN_DIV && (pw.max(ph) >> div) < MIN_LONG_SIDE_PX {
        div -= 1;
    }
    div
}

/// Value for `lens_flares_screen_res_div_exponent` given player choice `chosen`, title default `own`,
/// settled output size `output`, whether an external upscaler is active, and whether the floor is enabled.
/// Returns `chosen` unchanged when there is one, when `!enabled`, or when `output` is unknown.
pub(super) fn held_with(
    chosen: Option<f64>,
    own: f64,
    output: Option<(u32, u32)>,
    external_upscaler: bool,
    enabled: bool,
) -> Option<f64> {
    if !enabled || chosen.is_some() {
        return chosen;
    }
    let Some(size) = output else {
        return chosen;
    };
    let floor = f64::from(min_div(size, external_upscaler));
    (own < floor).then_some(floor)
}

/// Expected engine value for `lens_flares_screen_res_div_exponent` (no logging; safe for drift checks).
pub(super) fn expected(chosen: Option<f64>, own: f64, output: Option<(u32, u32)>, external_upscaler: bool) -> Option<f64> {
    held_with(chosen, own, output, external_upscaler, enabled())
}

/// Value to write into the engine's settings block, logging once if the floor raises it.
pub(super) fn for_engine(chosen: Option<f64>, own: f64, output: Option<(u32, u32)>, external_upscaler: bool) -> Option<f64> {
    let res = expected(chosen, own, output, external_upscaler);
    if res != chosen
        && let Some((w, h)) = output
    {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            let floor = res.unwrap_or_default();
            tracing::info!(
                "settings: {KEY} is held at {floor} (from {own}) for {w}x{h} ({SWITCH}=0 leaves it alone)"
            );
        }
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn min_div_matches_270px_ceiling_and_div_3_cap() {
        let cases = [
            ((1280, 720), true, 2),
            ((1920, 1080), true, 2),
            ((2560, 1080), true, 2),
            ((2560, 1440), true, 3),
            ((3440, 1440), true, 3),
            ((3840, 1600), true, 3),
            ((3840, 2160), true, 3),
            ((1920, 1080), false, 2),
            ((2560, 1440), false, 2),
            ((3840, 2160), false, 3),
            ((0, 0), true, 2),
            ((0, 0), false, 2),
        ];
        for ((w, h), external, want) in cases {
            let div = min_div((w, h), external);
            assert_eq!(div, want, "{w}x{h} external={external}");
            let ph = if external { h } else { (u64::from(h) * 2 / 3) as u32 };
            assert!(ph >> div <= MAX_HEIGHT_PX, "{w}x{h} external={external} div={div}");
            assert!((MIN_DIV..=MAX_DIV).contains(&div));
        }
    }

    #[test]
    fn held_with_is_noop_when_off_or_chosen_and_raises_the_titles_own_when_on() {
        // Off: nothing changes regardless of resolution, upscaler, or chosen value.
        for chosen in [None, Some(0.0), Some(1.0), Some(2.0), Some(4.0)] {
            assert_eq!(held_with(chosen, 2.0, Some((3840, 2160)), true, false), chosen);
            assert_eq!(held_with(chosen, 2.0, Some((2560, 1440)), true, false), chosen);
        }
        // On: the engine's own (2.0) goes up to min_div.
        assert_eq!(held_with(None, 2.0, Some((2560, 1440)), true, true), Some(3.0));
        assert_eq!(held_with(None, 2.0, Some((1920, 1080)), true, true), None);
        assert_eq!(held_with(None, 2.0, Some((3840, 2160)), false, true), Some(3.0));
        // What the player chose is never touched, finer or coarser; turning off external upscaler at 1440p relaxes to None.
        for chosen in [0.0, 1.0, 2.0, 3.0, 4.0] {
            assert_eq!(held_with(Some(chosen), 2.0, Some((3840, 2160)), true, true), Some(chosen));
        }
        assert_eq!(held_with(None, 2.0, Some((2560, 1440)), false, true), None);
        // Unknown output leaves the choice untouched.
        assert_eq!(held_with(None, 2.0, None, true, true), None);
        assert_eq!(held_with(Some(0.0), 2.0, None, true, true), Some(0.0));
    }
}
