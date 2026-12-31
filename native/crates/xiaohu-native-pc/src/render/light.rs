//! What the player wants of the engine's light: whether rays find anything, and which of its passes run (`docs/PC_RENDER.md`, "Light the player leaves
//! out").
//!
//! A pass is known by the sums of its programs ([`super::created::hash`]). One that is left out is not recorded, and what it writes stays as it was, so
//! a change counts from the next frame on. Which programs these are, and that a picture goes on without them, is from Xiaohu Native's `lighting_passes.rs` and
//! `rt_mode.rs` (GPL-3.0-or-later).
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};

use xiaohu_native_game::settings::Light;

use super::desc::Pipeline;
use crate::engine::parts::{GLASS_SEES, HITS_REST, POST_REST};

/// The light in the water's volume, in tiles.
const WATER: u8 = 1;
/// Shadows of far lights, by rays.
const DISTANT: u8 = 2;
/// The heap's defragmentation and the shimmering air.
const PASSES: u8 = 4;
/// The depth made as large as the output (`CS_DepthUpscale`), which no reader was seen of yet. (16 is spoken for.)
const ENLARGED: u8 = 32;
/// What the frames before had of the layer one sees through: without rays glasses glowed indoors with it. It writes the picture windows take all their
/// reflections from, so without it they show none, not even of what is on the screen. The glow is likely to have been the sky, which rays without a hit
/// left there; those reflect nothing now (`Role::Misses` in `estimate.rs`), so it may stay ([`GLASS_SEES`]).
const GLASS: u8 = 8;
/// What shades the hits of rays. The engine sorts them by the kind of surface and has a program run over each kind: 1,000 of its programs of compute, some
/// hundreds of dispatches a frame. Without rays there are no hits, and each of them runs over nothing ([`HITS_REST`]). What misses need has other names.
const HITS: u8 = 16;
pub(super) const SHADES_HITS: &str = "CS_RaytracingResolve";

const PARTS: [(u64, u8); 10] = [
    (0x5dc3_b259_8662_2949, WATER),
    (0x6f22_5b64_1c5b_0708, WATER),
    (0xa1b2_0bc4_7e3c_9597, DISTANT),
    (0xe8c9_6235_8d86_2e3f, DISTANT),
    (0x1782_9ac7_1aab_4e8d, DISTANT),
    (0xafee_a48b_bb99_13ad, DISTANT),
    (0x0238_4a60_fda6_f2d0, PASSES),
    (0x731a_3917_1b56_8298, PASSES),
    (0x3499_2f2b_65a7_89a5, GLASS),
    (0x53bf_43a0_abcc_da0e, ENLARGED),
];

/// Which of them the player leaves out.
static WITHOUT: AtomicU8 = AtomicU8::new(0);
/// Whether he wants rays to find anything.
static RAYS: AtomicBool = AtomicBool::new(true);

/// The player chooses (nothing: as it usually is).
pub(crate) fn set(of: Light, value: Option<f64>) {
    let keep = value != Some(0.0);
    let part = match of {
        Light::Rays => return RAYS.store(keep, Relaxed),
        Light::ShadowLift => return super::laid::set_lift(value.unwrap_or(0.0) as f32),
        Light::Estimate | Light::Neutral | Light::Reflections | Light::Air | Light::Mirror => return super::recorder::estimate::set(of, value),
        Light::RaysBuild | Light::RaysTriangles | Light::RaysCompaction => return,
        Light::DistantShadows => DISTANT,
        Light::Water => WATER,
        Light::Passes => PASSES,
    };
    if keep { WITHOUT.fetch_and(!part, Relaxed) } else { WITHOUT.fetch_or(part, Relaxed) };
}

/// Whether the player wants them, whatever the card can. (Of his settings, once they are read.)
pub(super) fn wanted() -> bool {
    RAYS.load(Relaxed) && std::env::var("XIAOHU_NATIVE_PC_RENDER_RAYS").map_or(true, |v| v.trim() != "0")
}

/// Whether rays find anything in this run: as it was wanted when somebody first asked. (The engine takes the memory for what they find as it loads it.)
pub(super) fn rays() -> bool {
    static SAID: OnceLock<bool> = OnceLock::new();
    *SAID.get_or_init(|| {
        let traces = super::card::traces();
        let on = traces && wanted();
        if !traces {
            tracing::warn!("PC renderer: this card traces no rays out of ordinary programs (DXR 1.1): the game runs with ray tracing off");
        }
        if !on {
            tracing::info!("PC renderer: ray tracing is off: nothing is built for rays, and they find nothing");
            WITHOUT.fetch_or(GLASS, Relaxed);
        }
        // (A test's, from the start on. Who reads it all the same finds an old one, or nothing.)
        const ASKED: &str = "XIAOHU_NATIVE_DEPTH_ENLARGED";
        if std::env::var_os(ASKED).is_some() && !xiaohu_native_core::switch::on(ASKED) {
            tracing::info!("PC renderer: the depth is not made as large as the output ({ASKED}=0)");
            WITHOUT.fetch_or(ENLARGED, Relaxed);
        }
        on
    })
}

/// Which of the passes a pipeline belongs to. `title`: what the engine calls it ([`super::purpose::title`]).
pub(super) fn part_of(of: &Pipeline, title: &str) -> u8 {
    part([of.compute, of.mesh, of.vertex, of.pixel]) | if title == SHADES_HITS { HITS } else { 0 }
}

fn part(programs: [Option<u64>; 4]) -> u8 {
    PARTS.iter().filter(|(hash, _)| programs.contains(&Some(*hash))).fold(0, |all, (_, part)| all | part)
}

/// Whether it is not recorded now.
pub(super) fn left_out(part: u8) -> bool {
    part != 0
        && (part & WITHOUT.load(Relaxed) != 0 && !sees(part, || GLASS_SEES.on())
            || rests(part, rays, || HITS_REST.on())
            || enlarged_skipped(part, || POST_REST.on()))
}

/// Whether it is `CS_DepthUpscale` and `POST_REST` is on.
fn enlarged_skipped(part: u8, wanted: impl Fn() -> bool) -> bool {
    part & ENLARGED != 0 && wanted()
}

/// Whether it is the reflections of windows, and they are wanted without rays too. (Asked only where they would be left out.)
fn sees(part: u8, wanted: impl Fn() -> bool) -> bool {
    part == GLASS && wanted()
}

/// Whether it is for hits, and there are none. (Whether that is wanted is asked last: with ray tracing on nobody hears of it.)
fn rests(part: u8, rays: impl Fn() -> bool, wanted: impl Fn() -> bool) -> bool {
    part & HITS != 0 && !rays() && wanted()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_shades_hits_rests_only_without_rays() {
        let of = |title| part_of(&Pipeline { compute: Some(1), mesh: None, vertex: None, pixel: None, graphics: None }, title);
        assert_eq!(of(SHADES_HITS), HITS);
        // What misses need, and what counts and sorts the hits.
        for title in ["", "CS_RayMiss", "CS_ScreenProbe_RayMiss", "CS_ResolveScreenSpace", "CS_ResolveScreenSpace_GBufferSSR", "CS_DummyResolve", "CS_GenerateShaderBinOffsets"] {
            assert_eq!(of(title), 0, "{title}");
        }
        assert!(rests(HITS, || false, || true));
        assert!(!rests(HITS, || false, || false), "nobody asked for it");
        assert!(!rests(HITS, || true, || unreachable!("with rays it is not even asked")));
        assert!(!rests(WATER | GLASS, || false, || true));
    }

    #[test]
    fn windows_reflect_without_rays_only_if_it_is_asked_for() {
        let glass = part([Some(0x3499_2f2b_65a7_89a5), None, None, None]);
        assert_eq!(glass, GLASS);
        assert!(sees(glass, || true) && !sees(glass, || false));
        // The others stay as the player has them, and are not asked about it.
        for other in [WATER, DISTANT, PASSES, ENLARGED, HITS] {
            assert!(!sees(other, || unreachable!("{other} is no window")));
        }
    }

    #[test]
    fn post_rest_skips_depth_upscale_alone() {
        assert!(enlarged_skipped(ENLARGED, || true));
        assert!(!enlarged_skipped(ENLARGED, || false));
        for other in [WATER, DISTANT, PASSES, GLASS, HITS] {
            assert!(!enlarged_skipped(other, || true), "{other}");
        }
    }

    #[test]
    fn a_pass_is_left_out_while_the_player_wants_it() {
        let of = |hash| part([Some(hash), None, None, None]);
        let (water, far, other) = (of(PARTS[1].0), of(PARTS[3].0), of(1));
        assert_eq!((water, far, other), (WATER, DISTANT, 0));
        assert_eq!(part([None, None, Some(1), Some(PARTS[7].0)]), PASSES);
        assert_eq!(of(PARTS[9].0), ENLARGED);
        let now = || [water, far, other].map(left_out);
        assert_eq!(now(), [false; 3]);
        set(Light::Water, Some(0.0));
        assert_eq!(now(), [true, false, false]);
        set(Light::DistantShadows, Some(0.0));
        set(Light::Water, None);
        assert_eq!(now(), [false, true, false]);
        set(Light::DistantShadows, Some(1.0));
        assert_eq!(now(), [false; 3]);
    }
}
