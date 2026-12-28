//! `XIAOHU_SHARP_SHADOWS=1` (alias `VICTORY_SHARP_SHADOWS`), title build 1.0.2.1 only, off by default: finer
//! shadow maps for the sun and for lamps at night. Off, not one byte of the title changes.
//!
//! **The sun.** Four maps lie one below the other in a texture of `w` by `4 w` points ([`SUN_SIZES`]: 1536,
//! 1280, 2048 or 4096 by "Sun shadow quality"; Series S has 1280, Series X 2048). In play the title does not
//! draw into it but into one of half the width ([`HALF_CALL`]), so 640 and 1024 points a map.
//! - Low, medium and high all have 2048, and always the whole one is drawn into. Ultra keeps its 4096, then
//!   whole too. No other widths on purpose: they are the title's own, and powers of two. The levels made of
//!   the maps are read between points at other widths, which takes a changed shader on some cards
//!   (`XIAOHU_EXTRA_SHADER_FIXES`).
//! - Where one map ends and the next begins is a mix of even steps and steps by a factor; the title takes
//!   0.9 of the second ([`SPLIT_CALL`]). With [`MIX`] the first three reach farther out: they end at 12, 27
//!   and 61 m instead of 6, 17 and 50 where the last ends at 177 m (the test below reckons it). A value of the title's below
//!   that stays.
//!
//! The first map's own tight ball round the player is left as it is: that is where it is finest.
//!
//! **Lamps.** The title has 4 large, 24 middle and 76 small maps for lamps, made at once ([`LAMP_CALL`]).
//! - The middle ones have 384 points a side at Low (Series S) and 512 at medium and high (Series X). They get
//!   [`lamps_for`]: 1024 on a card with 11 GB or more, 768 with 7 GB or more, 512 below. Large ones have
//!   twice that and small ones half of it, as the title has it above Low.
//! - If the title finds no memory for them it says so and tries again with a smaller quality. That second try
//!   gets the sizes the player's own quality has.
//! - A lamp gets the large or the middle map from a smaller part of the picture on ([`TIER_CALL`]: by
//!   [`NEARER`]), within the title's own counts, and the one beside the player keeps the large one
//!   ([`BESIDE`]).
//!
//! The finds and most of the values are another project's (`CREDITS.md`, GPL-3.0-or-later). Different here:
//! Low and medium get the finer maps too, no odd widths, sizes by the card, and the balls round the player
//! stay.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering::Relaxed};

use xiaohu_loader::DetourError;

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const SWITCH: &str = "XIAOHU_SHARP_SHADOWS";
const SWITCH_ALIAS: &str = "VICTORY_SHARP_SHADOWS";

/// Widths by "Sun shadow quality", four u32: 1536, 1280, 2048, 4096.
const SUN_SIZES: usize = 0x63D_EFF8;
#[rustfmt::skip]
const SUN_SIZES_WERE: [u8; 16] = [0, 6, 0, 0, 0, 5, 0, 0, 0, 8, 0, 0, 0, 0x10, 0, 0];
#[rustfmt::skip]
const SUN_SIZES_ARE: [u8; 16] = [0, 8, 0, 0, 0, 8, 0, 0, 0, 8, 0, 0, 0, 0x10, 0, 0];

/// The one call of `the half one?(view) -> al`, and "no" in its place: `xor eax, eax`.
const HALF_CALL: usize = 0x146_E483;
const HALF_CALL_WAS: [u8; 5] = [0xE8, 0xC8, 0x3F, 0xE1, 0x01];
const HALF_CALL_IS: [u8; 5] = [0x31, 0xC0, 0x0F, 0x1F, 0x00];

/// The call of [`SPLITS`] each frame makes.
const SPLIT_CALL: usize = 0x146_E065;
const SPLIT_CALL_WAS: [u8; 5] = [0xE8, 0x26, 0x36, 0x85, 0xFF];
/// `splits(mix)`: 0 leaves the ends as they are, else they are even steps for 0, steps by a factor for 1.
const SPLITS: usize = 0xCC_1690;
/// The mix with the finer maps, at most.
const MIX: f32 = 0.78;

/// The call of [`LAMP_SIZE`] by which the lamps' maps are made.
const LAMP_CALL: usize = 0xCC_1EF2;
const LAMP_CALL_WAS: [u8; 5] = [0xE8, 0xD9, 0x5C, 0x21, 0x05];
/// `lamp_size(quality) -> points a side of the middle maps`; also writes [`IS_LOW`].
const LAMP_SIZE: usize = 0x5ED_7BD0;
/// Whether the quality is Low: other counts for the filter, and the large maps held to 768.
const IS_LOW: usize = 0x84A_1024;
/// The title tries again after it found no memory: 1.
const AGAIN: usize = 0x849_FDD3;
/// The quality it goes by, one less at each new try. (Under 0 it ends the game.)
const QUALITY: usize = 0x849_FDD4;

/// The call of [`TIER`] for each lamp with a shadow.
const TIER_CALL: usize = 0x151_9226;
const TIER_CALL_WAS: [u8; 5] = [0xE8, 0x85, 0xE8, 0xBF, 0xFE];
/// `tier(kept, share, flags, forced) -> 3 large, 2 middle, 1 small`: large from a share of 0.75 on, middle
/// from 0.25, as long as one of them is free.
const TIER: usize = 0x11_7AB0;
/// A lamp counts for so much more.
const NEARER: f32 = 2.5;

/// `cmovne ecx, edx`: the large map becomes a middle one for a lamp that has a map of its own for what is round
/// the player.
const BESIDE: usize = 0x151_9270;
const BESIDE_WAS: [u8; 3] = [0x0F, 0x45, 0xCA];
const BESIDE_IS: [u8; 3] = [0x0F, 0x1F, 0x00];

/// The title's code round these places and in the functions called: other code, and nothing is done.
#[rustfmt::skip]
static ROUND: [(usize, &[u8]); 11] = [
    // The sun's size: (out, quality, rays, half, more). Half the width where asked for.
    (0x1CE_8BB0, &[
        0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0xBE, 0x00, 0x04, 0x00, 0x00, 0x83, 0xFA, 0x03, 0x77, 0x0D,
        0x89, 0xD0, 0x4C, 0x8D, 0x15, 0x2E, 0x64, 0x6F, 0x04, 0x41, 0x8B, 0x34, 0x82, 0x48, 0x8B, 0x7C, 0x24, 0x60,
        0x45, 0x84, 0xC9, 0x74, 0x15, 0xD1, 0xEE, 0x45, 0x85, 0xC0, 0x74, 0x0E, 0x81, 0xFE, 0x01, 0x04, 0x00, 0x00,
        0xB8, 0x00, 0x04, 0x00, 0x00, 0x0F, 0x42, 0xF0,
    ]),
    (0x146_E480, &[0x48, 0x89, 0xF1]),                                      // mov rcx, rsi (the view)
    (0x146_E488, &[0xC5, 0xA2, 0x2A, 0x05]),                                // (eax is read for its lowest byte only)
    (0x328_2450, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x58, 0x48, 0x89, 0xCE]),
    (0x146_E061, &[0xC5, 0xF8, 0x28, 0xC6]),                                // vmovaps xmm0, xmm6 (the mix)
    (SPLITS, &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0xC8, 0x01, 0x00, 0x00]),
    // The lamps' maps are made; without memory: the next quality down, `int3` under the last.
    (0xCC_1EEC, &[0x8B, 0x48, 0x68, 0x0F, 0x95, 0xC3]),
    (0xCC_1EF7, &[
        0x89, 0xC1, 0x89, 0xDA, 0xE8, 0xB0, 0xA8, 0x2B, 0x00, 0x8B, 0x0D, 0xCE, 0xDE, 0x7D, 0x07, 0x84, 0xC0, 0x75, 0x19,
        0x85, 0xC9, 0x75, 0x07, 0xCC, 0x8B, 0x0D, 0xBF, 0xDE, 0x7D, 0x07, 0xC6, 0x05, 0xB7, 0xDE, 0x7D, 0x07, 0x01,
        0xFF, 0xC9, 0xE9, 0x86, 0xFB,
    ]),
    (LAMP_SIZE, &[
        0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x80, 0x3D, 0xF6, 0x81, 0x5C, 0x02, 0x01, 0x89, 0xCE, 0x74, 0x38,
        0x83, 0xFE, 0x03, 0x77, 0x1F, 0x8D, 0x04, 0xF5, 0x00, 0x00, 0x00, 0x00, 0xB9, 0x01, 0x00, 0x00, 0x00,
        0x48, 0x8D, 0x15, 0x8F, 0x73, 0x50, 0x00, 0xC4, 0xE2, 0x7B, 0xF7, 0xC9, 0x89, 0xF0, 0x8B, 0x04, 0x82, 0xEB, 0x07,
        0xB8, 0x00, 0x02, 0x00, 0x00, 0x31, 0xC9, 0x88, 0x0D, 0x12, 0x94, 0x5C, 0x02, 0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xC3,
    ]),
    (TIER, &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x30]),
    (0x151_9264, &[0x0F, 0xB6, 0xC0, 0x84, 0xC9, 0xBA, 0x02, 0x00, 0x00, 0x00, 0x89, 0xC1]),
];

/// Where the image is, and the points a side the lamps' middle maps get.
static PLACED: OnceLock<(usize, u32)> = OnceLock::new();

/// The mix the maps' ends are made with where the title asks for `asked`.
fn mix(asked: f32) -> f32 {
    if asked > MIX { MIX } else { asked }
}

/// In place of `splits(mix)` at [`SPLIT_CALL`].
extern "system" fn splits(asked: f32) {
    let Some(&(base, _)) = PLACED.get() else { return };
    // SAFETY: the title's function, its first bytes compared, with its own argument.
    let original: extern "system" fn(f32) = unsafe { std::mem::transmute(base + SPLITS) };
    original(mix(asked));
}

/// Points a side of the lamps' middle maps on a card with `card_mb` of its own memory; 0: not known, or a part
/// of the processor.
fn lamps_for(card_mb: u64) -> u32 {
    match card_mb {
        11_000.. => 1024,
        7_000.. => 768,
        _ => 512,
    }
}

/// What the maps are made with: `Some((points, quality))` for ours, `None` for `its`, the title's own size.
/// The `quality` is what the title counts down from if it finds no memory: one more than the player's, so that
/// the next try is at the player's own.
fn lamps(quality: u32, its: u32, again: bool, ours: u32) -> Option<(u32, u32)> {
    (!again && quality <= 3 && ours > its).then_some((ours, quality + 1))
}

/// In place of `lamp_size(quality)` at [`LAMP_CALL`].
extern "system" fn lamp_size(quality: u32) -> u32 {
    let &(base, ours) = PLACED.get().expect("set before the call is placed");
    // SAFETY: the title's function, all of it compared, with its own argument.
    let original: extern "system" fn(u32) -> u32 = unsafe { std::mem::transmute(base + LAMP_SIZE) };
    let its = original(quality);
    // SAFETY: a byte and two words of the title's data, which the thread that makes the maps writes, this one.
    let (again, low, counted) = unsafe {
        (&*((base + AGAIN) as *const AtomicU8), &*((base + IS_LOW) as *const AtomicU8), &*((base + QUALITY) as *const AtomicU32))
    };
    let again = again.load(Relaxed) == 1;
    match lamps(quality, its, again, ours) {
        Some((points, count_from)) => {
            low.store(0, Relaxed);
            counted.store(count_from, Relaxed);
            tracing::info!("sharp shadows: the lamps' maps are asked for with {points} points a side, not {its} (quality {quality})");
            points
        }
        None => {
            if again {
                tracing::warn!("sharp shadows: the game has no memory for the lamps' larger maps: {its} points a side");
            }
            its
        }
    }
}

/// In place of `tier(kept, share, flags, forced)` at [`TIER_CALL`].
extern "system" fn tier(kept: u32, share: f32, flags: u32, forced: u8) -> u8 {
    let &(base, _) = PLACED.get().expect("set before the call is placed");
    // SAFETY: the title's function, its first bytes compared, with its own arguments.
    let original: extern "system" fn(u32, f32, u32, u8) -> u8 = unsafe { std::mem::transmute(base + TIER) };
    original(kept, share * NEARER, flags, forced)
}

/// What takes the place of the bytes at a site.
#[derive(Clone, Copy)]
enum Now {
    Bytes(&'static [u8]),
    /// The call that stands there calls this.
    Calls(usize),
}

type Change = (usize, &'static [u8], Now);

/// All six, in the order they are made.
fn changes() -> [Change; 6] {
    [
        (SUN_SIZES, &SUN_SIZES_WERE, Now::Bytes(&SUN_SIZES_ARE)),
        (HALF_CALL, &HALF_CALL_WAS, Now::Bytes(&HALF_CALL_IS)),
        (SPLIT_CALL, &SPLIT_CALL_WAS, Now::Calls(splits as *const () as usize)),
        (LAMP_CALL, &LAMP_CALL_WAS, Now::Calls(lamp_size as *const () as usize)),
        (TIER_CALL, &TIER_CALL_WAS, Now::Calls(tier as *const () as usize)),
        (BESIDE, &BESIDE_WAS, Now::Bytes(&BESIDE_IS)),
    ]
}

/// Makes all of `changes`, or none.
///
/// # Safety
/// The places are mapped code or data that nothing uses yet, what is put there fits, and the functions called
/// have the signature of those they stand for.
unsafe fn change(base: usize, changes: &[Change]) -> Result<(), DetourError> {
    for (i, &(at, was, now)) in changes.iter().enumerate() {
        // SAFETY: by contract; the loader compares what stands there first.
        let done = unsafe {
            match now {
                Now::Bytes(new) => xiaohu_loader::patch(base + at, was, new),
                Now::Calls(ours) => match was.try_into() {
                    Ok(call) => xiaohu_loader::call_site(base + at, call, ours),
                    Err(_) => Err(DetourError::Length(was.len())),
                },
            }
        };
        let Err(e) = done else { continue };
        for &(at, was, _) in changes[..i].iter().rev() {
            // SAFETY: as above; this place was changed just now.
            let back = unsafe {
                let is = std::slice::from_raw_parts((base + at) as *const u8, was.len()).to_vec();
                xiaohu_loader::patch(base + at, &is, was)
            };
            if let Err(kept) = back {
                tracing::warn!("sharp shadows: title+{at:#x} not put back: {kept}");
            }
        }
        return Err(e);
    }
    Ok(())
}

/// The memory of the card this run takes, in MB; 0: not known, or part of the processor. Where the start names
/// a budget (`--card-budget`), as much as a card with that budget has: the launcher asks for 6656 on 8 GB.
fn card_mb() -> u64 {
    if xiaohu_gpu::dxgi::selected_is_built_in() {
        return 0;
    }
    let own = xiaohu_gpu::dxgi::selected_adapter().map_or(0, |card| card.dedicated_vram_mb);
    counts_as(own, xiaohu_gpu::cardmem::asked_budget_mb())
}

fn counts_as(own: u64, budget: Option<u64>) -> u64 {
    budget.map_or(own, |budget| own.min(budget + budget / 4))
}

/// Puts it in, if the switch asks for it and the image (BLAKE3 `blake3_hex` at `base`) is the retail build. One
/// line in the log where it is asked for.
///
/// # Safety
/// `base` is the mapped title image, never unmapped; no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    if !xiaohu_core::switch::asked_either(SWITCH, SWITCH_ALIAS).unwrap_or(xiaohu_core::menu_defaults::SHARP_SHADOWS) {
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        tracing::info!("sharp shadows: not for this build (1.0.2.1 only), nothing changed");
        return;
    }
    let changes = changes();
    for (at, code) in ROUND.into_iter().chain(changes.iter().map(|&(at, was, _)| (at, was))) {
        // SAFETY: inside the retail image, by its hash.
        if unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) } != code {
            tracing::warn!("sharp shadows: title+{at:#x} is not the code expected, nothing changed");
            return;
        }
    }
    let card = card_mb();
    let points = lamps_for(card);
    let _ = PLACED.set((base, points));
    // SAFETY: compared above, the functions have the title's signatures, and nothing runs yet, by contract.
    match unsafe { change(base, &changes) } {
        Ok(()) => tracing::info!(
            "sharp shadows: on ({SWITCH}): the sun's maps 2048 points a side (4096 at Ultra), always whole; the lamps' {points} \
             on a card of {card} MB"
        ),
        Err(e) => tracing::warn!("sharp shadows: nothing changed: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sizes(bytes: &[u8; 16]) -> [u32; 4] {
        std::array::from_fn(|i| u32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap()))
    }

    #[test]
    fn the_suns_maps_get_larger_and_stay_powers_of_two() {
        let (were, are) = (sizes(&SUN_SIZES_WERE), sizes(&SUN_SIZES_ARE));
        assert_eq!(were, [1536, 1280, 2048, 4096]);
        assert_eq!(are, [2048, 2048, 2048, 4096]);
        for (was, is) in were.into_iter().zip(are) {
            assert!(is >= was && is.is_power_of_two());
            // The half one is still made beside it, and it stays one too.
            assert!((is / 2).is_power_of_two());
        }
    }

    /// Where the four maps end, as the title reckons it: `n` the start of the first, `f` the end of the last.
    fn ends(n: f32, f: f32, mix: f32) -> [f32; 4] {
        std::array::from_fn(|i| {
            let t = (i + 1) as f32 / 4.0;
            let even = n + (f - n) * t;
            even - mix * (even - n * (f / n).powf(t))
        })
    }

    #[test]
    fn the_near_maps_reach_farther_and_the_last_ends_where_it_did() {
        let (was, is) = (ends(0.5, 176.55, 0.9), ends(0.5, 176.55, MIX));
        for (got, want) in [(was, [6.4, 17.3, 49.9, 176.6]), (is, [11.5, 26.8, 60.9, 176.6])] {
            for (got, want) in got.into_iter().zip(want) {
                assert!((got - want).abs() < 0.2, "{got} {want}");
            }
        }
        // A point is finer everywhere all the same: a map as wide as its end, 2048 points for 1024 (or 640).
        for (was, is) in was.into_iter().zip(is) {
            assert!(is / 2048.0 < was / 1024.0);
        }
    }

    #[test]
    fn the_mix_is_never_raised() {
        assert_eq!(mix(0.9), MIX);
        for its in [0.0, 0.5, MIX, -1.0] {
            assert_eq!(mix(its), its);
        }
        assert!(mix(f32::NAN).is_nan());
    }

    #[test]
    fn the_lamps_sizes_go_by_the_card() {
        for (mb, points) in [(0, 512), (6_141, 512), (8_188, 768), (10_240, 768), (11_264, 1024), (12_282, 1024), (24_564, 1024)] {
            assert_eq!(lamps_for(mb), points, "{mb} MB");
        }
        // The launcher's budget for 8 GB makes no smaller card of it; a small one asked for on a large card does.
        assert_eq!(counts_as(8_188, Some(6_656)), 8_188);
        assert_eq!(counts_as(12_282, Some(5_000)), 6_250);
        assert_eq!((counts_as(12_282, None), counts_as(0, Some(6_656))), (12_282, 0));
    }

    #[test]
    fn a_try_without_memory_comes_back_to_the_players_quality() {
        for (quality, its) in [(0, 384), (1, 512), (2, 512)] {
            let (points, count_from) = lamps(quality, its, false, 1024).unwrap();
            assert_eq!(points, 1024);
            // The title takes one off and tries again, and ends the game only where nothing is left to take.
            assert!(count_from > 0);
            assert_eq!(count_from - 1, quality);
            assert_eq!(lamps(quality, its, true, 1024), None);
        }
        assert_eq!(lamps(3, 1024, false, 1024), None, "Ultra has them already");
        assert_eq!(lamps(1, 512, false, 512), None);
        assert_eq!(lamps(4, 512, false, 1024), None, "no quality of the title's");
    }

    /// What all the lamps' maps take, in MiB: 2 bytes a point, each `2 s` by `2 s`, 4 large, 24 middle, 76 small.
    fn lamp_mb(points: u64, low: bool) -> f64 {
        let large = if low { (2 * points).min(768) } else { 2 * points };
        let bytes = |s: u64| 8 * s * s;
        (4 * bytes(large) + 24 * bytes(points) + 76 * bytes(points / 2)) as f64 / f64::from(1 << 20)
    }

    #[test]
    fn what_the_documentation_says_the_lamps_cost() {
        for ((points, low), mb) in [((384, true), 66.4), ((512, false), 118.0), ((768, false), 265.5), ((1024, false), 472.0)] {
            assert!((lamp_mb(points, low) - mb).abs() < 0.1, "{points}: {}", lamp_mb(points, low));
        }
    }

    /// The calls go where this module says, and what is put there is as long.
    #[test]
    fn the_sites_are_what_they_are_said_to_be() {
        for (at, was, now) in changes() {
            match now {
                Now::Bytes(new) => assert_eq!(was.len(), new.len(), "{at:#x}"),
                Now::Calls(_) => {
                    let to = match at {
                        SPLIT_CALL => SPLITS,
                        LAMP_CALL => LAMP_SIZE,
                        TIER_CALL => TIER,
                        _ => panic!("{at:#x}"),
                    };
                    assert!(xiaohu_loader::callhook::is_call_to(was, at, to), "{at:#x}");
                }
            }
        }
        assert!(xiaohu_loader::callhook::is_call_to(&HALF_CALL_WAS, HALF_CALL, 0x328_2450));
        // `lamp_size` compares AGAIN and writes IS_LOW: the ways in its code.
        let code = ROUND.iter().find(|(at, _)| *at == LAMP_SIZE).unwrap().1;
        let way = |at: usize, end: usize| {
            (LAMP_SIZE + end).wrapping_add_signed(i32::from_le_bytes(code[at..at + 4].try_into().unwrap()) as isize)
        };
        assert_eq!((way(8, 13), way(62, 66)), (AGAIN, IS_LOW));
        // The other maker of the maps reads and counts QUALITY.
        let code = ROUND.iter().find(|(at, _)| *at == 0xCC_1EF7).unwrap().1;
        let way = i32::from_le_bytes(code[11..15].try_into().unwrap()) as isize;
        assert_eq!((0xCC_1EF7usize + 15).wrapping_add_signed(way), QUALITY);
    }

    /// On a page of the test's own: all of them, or none.
    #[cfg(windows)]
    #[test]
    fn all_changes_are_made_or_none() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        let made: [Change; 3] = [
            (0, &BESIDE_WAS, Now::Bytes(&BESIDE_IS)),
            (16, &TIER_CALL_WAS, Now::Calls(tier as *const () as usize)),
            (32, &SUN_SIZES_WERE, Now::Bytes(&SUN_SIZES_ARE)),
        ];
        // SAFETY: a page of the test's own, which nobody runs.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
            assert_ne!(page, 0);
            let all = |page: usize| std::slice::from_raw_parts(page as *const u8, 64).to_vec();
            for (at, was, _) in &made[..2] {
                std::ptr::copy_nonoverlapping(was.as_ptr(), (page + at) as *mut u8, was.len());
            }
            let before = all(page);
            assert!(change(page, &made).is_err(), "the third is another");
            assert_eq!(all(page), before, "the first two are as they were");
            std::ptr::copy_nonoverlapping(SUN_SIZES_WERE.as_ptr(), (page + 32) as *mut u8, 16);
            change(page, &made).unwrap();
            let after = all(page);
            assert_eq!((&after[..3], after[16], &after[32..48]), (&BESIDE_IS[..], 0xE8, &SUN_SIZES_ARE[..]));
            assert_ne!(after[17..21], TIER_CALL_WAS[1..]);
            VirtualFree(page as *mut _, 0, MEM_RELEASE);
        }
    }
}
