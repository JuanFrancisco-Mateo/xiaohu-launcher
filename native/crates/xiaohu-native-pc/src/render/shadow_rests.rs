//! The far pictures of trees in the sun's shadow maps, which a player can have left out: two parts, each with a switch of its own, off by themselves.
//!
//! A tree far away is one flat picture that turns with the eye (the engine's `Octa` programs). The engine draws those into the sun's shadow maps too, by
//! programs of their own with `Ortho` in the name: one draw for each map, every picture's pixels through a pixel program, where all else in such a map
//! needs none but leaves. A player's record of an RX 9060 XT at 2560x1440 has them in six of nine samples in the woods, from 0.17 to 0.92 ms of the card's
//! time in a frame of 27 to 34 (three draws, 0.38, 0.36 and 0.18 ms, into the texture the sun's other shadow draws of that frame went to). No card of ours
//! has measured what they are worth there, and no Radeon is in the house: so they are parts that take turns, and the log counts what was seen and left out.
//!
//! - `XIAOHU_NATIVE_IMPOSTER_SHADOWS_NEAR=1` (`imposter_shadows_near`): left out of the two far maps of the sun's four, as
//!   `XIAOHU_NATIVE_CUTOUT_SHADOWS_NEAR` does with leaves.
//! - `XIAOHU_NATIVE_NO_IMPOSTER_SHADOWS=1` (`no_imposter_shadows`): left out of all of them.
//!
//! Both are seen: a far tree's shadow is missing where it would fall, and comes when the tree is near enough to be drawn whole. A draw that is left out
//! asks for no pipeline and changes no texture's state, on any card. Off, a draw costs four reads of a flag here.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::engine::parts::{IMPOSTER_SHADOWS_NEAR, NO_IMPOSTER_SHADOWS};

/// The engine's phases of the sun's shadows: all of them together (`cascade shadows`), then its four maps, the nearest first.
const FIRST: u32 = 22;
const LAST: u32 = 26;
/// The two far maps.
const FAR: u32 = 25;

/// Draws of such pictures seen in each of the phases while a part was in place, and those left out, since the last line.
static SEEN: [AtomicU64; (LAST - FIRST + 1) as usize] = [const { AtomicU64::new(0) }; (LAST - FIRST + 1) as usize];
static LEFT: AtomicU64 = AtomicU64::new(0);

/// The phase of the sun's shadows a draw of trees' far pictures is recorded in; none: it is another draw, or nobody says the phase.
/// (`VS_OctaOrtho`, `VS_OctaVsplitOrtho`, `VS_OctaWindOrtho`, `VS_OctaVsplitWindOrtho` with `PS_OctaOrtho` or `PS_OctaOrthoVSplit`.)
pub(super) fn imposters_phase(title: &str, phase: Option<u32>) -> Option<u32> {
    phase.filter(|phase| (FIRST..=LAST).contains(phase) && title.contains("Octa") && title.contains("Ortho"))
}

/// Whether one in this phase is left out: with `none` everywhere, with `near` in the two far maps.
pub(super) fn rests(phase: u32, near: bool, none: bool) -> bool {
    none || near && phase >= FAR
}

/// What the list of draws says of this draw if it is left out; none: it is drawn.
#[inline]
pub(super) fn left_out(title: &str) -> Option<&'static str> {
    let (near, none) = (IMPOSTER_SHADOWS_NEAR.on(), NO_IMPOSTER_SHADOWS.on());
    // (A part that takes turns is in place while it is held off: what it would leave out is counted then, too.)
    if !(near || none || IMPOSTER_SHADOWS_NEAR.is_in_place() || NO_IMPOSTER_SHADOWS.is_in_place()) {
        return None;
    }
    let phase = imposters_phase(title, crate::engine::order::phase())?;
    SEEN[(phase - FIRST) as usize].fetch_add(1, Relaxed);
    rests(phase, near, none).then(|| {
        LEFT.fetch_add(1, Relaxed);
        "LEFT OUT (a far tree's shadow)"
    })
}

fn said(seen: [u64; 5], left: u64, near: bool, none: bool) -> String {
    let [together, maps @ ..] = seen;
    let all: u64 = seen.iter().sum();
    let parts = match (near, none) {
        (_, true) => "no_imposter_shadows: none is drawn",
        (true, false) => "imposter_shadows_near: none in the two far maps",
        (false, false) => "held off just now",
    };
    format!(
        "the sun's shadows: {all} draws of trees' far pictures since the last line ({} into the nearest map, {}, {} and {} into the farthest; {together} before them), {left} left out ({parts})",
        maps[0], maps[1], maps[2], maps[3]
    )
}

/// For the log, where one of the parts is in place: what was seen and what was left out since the last time.
pub(super) fn line() -> Option<String> {
    if !(IMPOSTER_SHADOWS_NEAR.is_in_place() || NO_IMPOSTER_SHADOWS.is_in_place()) {
        return None;
    }
    let seen: [u64; 5] = std::array::from_fn(|i| SEEN[i].swap(0, Relaxed));
    Some(said(seen, LEFT.swap(0, Relaxed), IMPOSTER_SHADOWS_NEAR.on(), NO_IMPOSTER_SHADOWS.on()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const THEIRS: [&str; 6] = ["VS_OctaOrtho", "VS_OctaVsplitOrtho", "VS_OctaWindOrtho", "VS_OctaVsplitWindOrtho", "PS_OctaOrtho", "PS_OctaOrthoVSplit"];

    #[test]
    fn trees_far_pictures_are_known_in_the_suns_phases_alone() {
        for title in THEIRS {
            assert_eq!((20..=28).filter_map(|phase| imposters_phase(title, Some(phase))).collect::<Vec<_>>(), [22, 23, 24, 25, 26], "{title}");
            assert_eq!(imposters_phase(title, None), None, "{title}: nobody says the phase");
            // (The lamps' maps, the hair's, and the picture itself, where the same trees are drawn by other programs.)
            assert!([21, 48, 65, 76].into_iter().all(|phase| imposters_phase(title, Some(phase)).is_none()), "{title}");
        }
        // What else is drawn into the sun's maps, and the trees' pictures in the frame.
        for title in ["MS_VS_CascadeShadows_draw", "VS_CascadeShadows_drawskinnedTexture", "PS_CascadeShadows_texture", "VS_OctaVsplitWind", "MS_VS_OctaSLOD", "PS_OctaSLODReZ", "PS_OrthoBlit", ""] {
            assert!((20..=28).all(|phase| imposters_phase(title, Some(phase)).is_none()), "{title}");
        }
    }

    #[test]
    fn near_leaves_out_the_two_far_maps_and_none_all() {
        let phases = |near, none| (FIRST..=LAST).filter(|&phase| rests(phase, near, none)).collect::<Vec<_>>();
        assert!(phases(false, false).is_empty(), "off: all are drawn");
        assert_eq!(phases(true, false), [25, 26]);
        assert_eq!(phases(false, true), [22, 23, 24, 25, 26]);
        assert_eq!(phases(true, true), [22, 23, 24, 25, 26]);
    }

    #[test]
    fn the_line_says_where_they_were_seen_and_what_was_left_out() {
        let line = said([1, 40, 41, 42, 0], 42, true, false);
        assert!(line.contains("124 draws") && line.contains("40 into the nearest map, 41, 42 and 0 into the farthest; 1 before them"), "{line}");
        assert!(line.contains("42 left out (imposter_shadows_near: none in the two far maps)"), "{line}");
        assert!(said([0; 5], 0, false, true).contains("0 left out (no_imposter_shadows: none is drawn)"));
        assert!(said([0, 3, 3, 3, 0], 0, false, false).contains("held off just now"));
    }
}
