// SPDX-License-Identifier: GPL-3.0-or-later
//! Output-height model, near-building, and pedestrian detail scaling for retail 1.0.2.1.
//!
//! Switches (all off by default; [`super::far_detail`] has up to 1.5 for models and people):
//! - `XIAOHU_NATIVE_MODEL_DETAIL`: `1`/`on`/`auto` (output_height / 1080 clamped to `1..=2`,
//!   e.g. 1.33x at 1440p, 1.5x at 1620p, 2x at 4K) or explicit `1..=2`.
//! - `XIAOHU_NATIVE_NEAR_BUILDINGS`: explicit `1..=3` (default `1x`).
//! - `XIAOHU_NATIVE_PEOPLE_DETAIL`: `1`/`on`/`auto` (output_height / 1080 clamped to `1..=2`)
//!   or explicit `1..=2`.
//!
//! Licence: GPL-3.0-or-later. From **Tequila** 1.0.0 by recompdev (recompdev/tequila, GPL-3.0-or-later), after the native
//! engine of MochaMishu (GPL-3.0-or-later; `native/NOTICE.md` has its name); changed here.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use super::{far_detail, people};
use super::tree_quality::{DRAW, DRAW_ALT};

const MODEL_SWITCH: &str = "XIAOHU_NATIVE_MODEL_DETAIL";
const BUILDING_SWITCH: &str = "XIAOHU_NATIVE_NEAR_BUILDINGS";
const PEOPLE_SWITCH: &str = "XIAOHU_NATIVE_PEOPLE_DETAIL";

const MODELS: usize = 0xA15_E0A8;
const BUILDINGS: usize = 0xA15_E0AC;
const FRAME_DRAW: usize = 0xA15_E100;
const FRAME_MODELS: usize = 0xA15_E128;

fn auto_height(height: u32) -> f32 {
    (height as f32 / 1080.0).clamp(1.0, 2.0)
}

fn parse_scale(raw: Option<&str>, max: f32, auto: Option<f32>) -> f32 {
    let Some(raw) = raw else { return 1.0 };
    let word = raw.trim().to_ascii_lowercase();
    match word.as_str() {
        "" | "0" | "off" | "false" | "no" | "game" | "stock" => 1.0,
        "1" | "on" | "true" | "yes" | "auto" => auto.unwrap_or(1.0),
        _ => word
            .strip_suffix('x')
            .unwrap_or(&word)
            .parse::<f32>()
            .ok()
            .filter(|v| (1.0..=max).contains(v))
            .unwrap_or(1.0),
    }
}

/// Whether `XIAOHU_NATIVE_MODEL_DETAIL` leaves models as they are when it says this.
pub(super) fn is_off(said: &str) -> bool {
    parse_scale(Some(said), 2.0, Some(2.0)) == 1.0
}

#[derive(Debug, PartialEq)]
struct Detail {
    models: f32,
    buildings: f32,
    people: f32,
}

fn detail(height: u32, models: Option<&str>, buildings: Option<&str>, people: Option<&str>) -> Detail {
    let by_height = auto_height(height);
    Detail {
        models: parse_scale(models, 2.0, Some(by_height)),
        buildings: parse_scale(buildings, 3.0, None),
        people: parse_scale(people, 2.0, Some(by_height)),
    }
}

struct Table {
    base: usize,
    models: f32,
    buildings: f32,
    draws: Option<[Draw; 3]>,
}

static TABLE: OnceLock<Table> = OnceLock::new();

fn apply(at: &AtomicU32, factor: f32) {
    if factor != 1.0 {
        let _ = at.compare_exchange(1.0f32.to_bits(), factor.to_bits(), Relaxed, Relaxed);
    }
}

/// Called from `settings::lod_init` right after the engine initializes the world LOD table.
pub(crate) fn started() {
    let Some(table) = TABLE.get() else { return };
    // SAFETY: verified idle image; both aligned floats remain mapped for program lifetime.
    unsafe {
        apply(AtomicU32::from_ptr((table.base + MODELS) as *mut u32), table.models);
        apply(AtomicU32::from_ptr((table.base + BUILDINGS) as *mut u32), table.buildings);
    }
}

fn ratio(draw: f32, models: f32) -> f32 {
    if draw <= 0.0 || draw == models {
        return 1.0;
    }
    let scale = models / draw;
    if (0.25..=4.0).contains(&scale) { scale } else { 1.0 }
}

fn transitions(ends: &mut [f32; 4], last: usize, scale: f32) {
    if scale == 1.0 || !(1..=3).contains(&last) {
        return;
    }
    let mut prev = 0.0;
    for &end in &ends[..=last] {
        if !end.is_finite() || end <= prev {
            return;
        }
        prev = end;
    }
    let mut limit = ends[last];
    for end in ends[..last].iter_mut().rev() {
        let farther = *end * scale;
        *end = if farther < limit { farther } else { limit.next_down() };
        limit = *end;
    }
}

type Draw = unsafe extern "win64" fn(*const u8, *mut f32, *mut f32) -> u32;
const SLOTS: [usize; 3] = [0x0646_D1E8, 0x0646_D858, 0x0646_DEB8];

unsafe extern "win64" fn distances<const SLOT: usize>(obj: *const u8, out: *mut f32, fades: *mut f32) -> u32 {
    let Some(Table { base, draws: Some(draws), .. }) = TABLE.get() else { return 0 };
    // SAFETY: verified drawable callback writes four distances and returns the last model index.
    let last = unsafe { draws[SLOT](obj, out, fades) };
    if (1..=3).contains(&last) {
        // SAFETY: aligned frame factors in verified retail image.
        let [draw, models] = [FRAME_DRAW, FRAME_MODELS].map(|rva| f32::from_bits(unsafe { AtomicU32::from_ptr((base + rva) as *mut u32) }.load(Relaxed)));
        // SAFETY: both retail `Draw` implementations write four aligned floats.
        transitions(unsafe { &mut *out.cast::<[f32; 4]>() }, last as usize, ratio(draw, models));
    }
    last
}

unsafe fn groups(base: usize, trees: bool) -> Result<Option<[Draw; 3]>, String> {
    let wrappers: [Draw; 3] = [distances::<0>, distances::<1>, distances::<2>];
    // SAFETY: reading the three drawable vtable slots while idle.
    let old = SLOTS.map(|rva| unsafe { ((base + rva) as *const usize).read() });
    let valid = if trees {
        old[0] == old[1] && !old.contains(&0)
    } else {
        old == [base + DRAW, base + DRAW, base + DRAW_ALT]
    };
    if !valid {
        return Ok(None);
    }
    for (i, rva) in SLOTS.into_iter().enumerate() {
        let new = (wrappers[i] as usize).to_le_bytes();
        if let Err(why) = unsafe { super::change(base, rva, &old[i].to_le_bytes(), &new, "group model distances") } {
            for j in (0..i).rev() {
                let _ = unsafe { xiaohu_native_loader::patch(base + SLOTS[j], &(wrappers[j] as usize).to_le_bytes(), &old[j].to_le_bytes()) };
            }
            tracing::warn!("{why}; keeping the engine's model distances");
            return Ok(None);
        }
    }
    // SAFETY: verified callbacks published before engine threads start.
    Ok(Some(old.map(|at| unsafe { std::mem::transmute::<usize, Draw>(at) })))
}

/// # Safety
/// Verified retail image mapped at `base` and idle. `trees` reports whether `tree_quality` wrapped the three vtable slots.
pub(super) unsafe fn install(base: usize, trees: bool) -> Result<(), String> {
    let height = crate::settings::output().map_or(0, |(_, h)| h);
    let requested = detail(
        height,
        far_detail::models(MODEL_SWITCH, height).as_deref(),
        std::env::var(BUILDING_SWITCH).ok().as_deref(),
        far_detail::models(PEOPLE_SWITCH, height).as_deref(),
    );
    if requested.models == 1.0 && requested.buildings == 1.0 && requested.people == 1.0 {
        return Ok(());
    }
    // SAFETY: caller guarantees verified idle image.
    let draws = if requested.models > 1.0 { unsafe { groups(base, trees) }? } else { None };
    let models = if draws.is_some() { requested.models } else { 1.0 };
    if requested.models != models {
        tracing::warn!("the engine: group distances unavailable, leaving model detail at 1");
    }
    unsafe { people::install(base, requested.people) };
    if models > 1.0 || requested.buildings > 1.0 {
        tracing::info!("the engine: output height {height}, model distances {models}x, near buildings {}x ({MODEL_SWITCH})", requested.buildings);
        TABLE
            .set(Table { base, models, buildings: requested.buildings, draws })
            .map_err(|_| "model distances already installed".to_owned())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_three_switches_are_off_by_default() {
        for height in [0, 1080, 1440, 2160] {
            assert_eq!(detail(height, None, None, None), Detail { models: 1.0, buildings: 1.0, people: 1.0 });
            assert_eq!(detail(height, Some("0"), Some("off"), Some("false")), Detail { models: 1.0, buildings: 1.0, people: 1.0 });
        }
    }

    #[test]
    fn auto_uses_output_height_and_explicit_overrides_work() {
        for (height, want) in [(720, 1.0), (1080, 1.0), (1440, 4.0 / 3.0), (1620, 1.5), (2160, 2.0), (4320, 2.0)] {
            assert_eq!(detail(height, Some("1"), None, Some("auto")), Detail { models: want, buildings: 1.0, people: want });
        }
        assert_eq!(detail(1080, Some("1.5x"), Some("2.5"), Some("1.75")), Detail { models: 1.5, buildings: 2.5, people: 1.75 });
        assert_eq!(detail(1440, Some("3.5"), Some("4.0"), Some("2.5")), Detail { models: 1.0, buildings: 1.0, people: 1.0 });
    }

    #[test]
    fn groups_apply_missing_ratio_without_crossing_handoff() {
        assert_eq!(ratio(1.5, 3.0), 2.0);
        assert_eq!(ratio(1.5, 1.5), 1.0);
        assert_eq!(ratio(0.0, 1.0), 1.0);
        let mut tree = [18.0, 30.0, 45.0, 55.0];
        transitions(&mut tree, 3, 2.0);
        assert_eq!(tree[0], 36.0);
        assert!(tree.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(tree[3], 55.0);
    }

    #[test]
    fn apply_only_updates_initialized_unit_fields() {
        let field = AtomicU32::new(0);
        apply(&field, 1.5);
        assert_eq!(field.load(Relaxed), 0);
        field.store(1.0f32.to_bits(), Relaxed);
        apply(&field, 1.5);
        assert_eq!(f32::from_bits(field.load(Relaxed)), 1.5);
    }
}
