//! `XIAOHU_NATIVE_SHARP_SHADOWS=1`, title build 1.0.2.1 only, off by default: finer shadow maps for the sun
//! and for lamps at night. Off, not one byte of the title changes. (Read once at the start: the title makes
//! its maps then, so no scene can hold it off.)
//!
//! **The sun.** Four maps lie one below the other in a texture of `w` by `4 w` points ([`SUN_SIZES`]: 1536,
//! 1280, 2048 or 4096 by "Sun shadow quality"; Series S has 1280, Series X 2048). In play the title can draw
//! into half the width ([`HALF_CALL`]), so 640 and 1024 points a map.
//! - Low, medium and high all get 2048, and always the whole map is drawn into. Ultra keeps its 4096, whole
//!   too. Only power-of-two widths the title already has are used, so no shader changes are needed.
//! - Where one cascade ends and the next begins mixes linear and logarithmic steps; the title uses 0.9
//!   ([`SPLIT_CALL`]). Clamping to [`MIX`] (0.78) extends the first three cascades from ~6, 17, 50 m to
//!   ~12, 27, 61 m (for a 177 m far range).
//!
//! **Lamps.** The title allocates 4 large, 24 middle and 76 small maps at once ([`LAMP_CALL`]).
//! - Middle maps get [`lamps_for`]: 1024 on >= 15 GB discrete VRAM, 768 on >= 11 GB, 512 on >= 9 GB and on UMA/iGPU, else the title's own (384 Low / 512 Med+High).
//!   Large maps are 2x and small maps 0.5x. If allocation fails, the retry falls back to the player's own quality.
//! - [`TIER_CALL`] promotes lamps earlier (`NEARER` = 2.5x screen share) and [`BESIDE`] keeps the player-adjacent
//!   lamp in the large tier.
//!
//! Ported from our own Classic `apps/xiaohu/src/sharp_shadows.rs` (attribution in `NOTICE.md`, GPL-3.0-or-later).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering::Relaxed};

use xiaohu_native_loader::DetourError;

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const SWITCH: &str = "XIAOHU_NATIVE_SHARP_SHADOWS";


/// Widths by "Sun shadow quality", four u32: 1536, 1280, 2048, 4096.
const SUN_SIZES: usize = 0x63D_EFF8;
#[rustfmt::skip]
const SUN_SIZES_WERE: [u8; 16] = [0, 6, 0, 0, 0, 5, 0, 0, 0, 8, 0, 0, 0, 0x10, 0, 0];
#[rustfmt::skip]
const SUN_SIZES_ARE: [u8; 16] = [0, 8, 0, 0, 0, 8, 0, 0, 0, 8, 0, 0, 0, 0x10, 0, 0];

/// The sole call to `should_use_half_res(view) -> al`, and "no" (`xor eax, eax; nop`) in its place.
const HALF_CALL: usize = 0x146_E483;
const HALF_CALL_WAS: [u8; 5] = [0xE8, 0xC8, 0x3F, 0xE1, 0x01];
const HALF_CALL_IS: [u8; 5] = [0x31, 0xC0, 0x0F, 0x1F, 0x00];

/// The per-frame call to [`SPLITS`].
const SPLIT_CALL: usize = 0x146_E065;
const SPLIT_CALL_WAS: [u8; 5] = [0xE8, 0x26, 0x36, 0x85, 0xFF];
/// `splits(mix)`: 0 leaves cascade ends unchanged, else blends linear (0) and logarithmic (1) steps.
const SPLITS: usize = 0xCC_1690;
/// Maximum cascade split lambda with the finer maps.
const MIX: f32 = 0.78;

/// The call to [`LAMP_SIZE`] when lamp shadow maps are allocated.
const LAMP_CALL: usize = 0xCC_1EF2;
const LAMP_CALL_WAS: [u8; 5] = [0xE8, 0xD9, 0x5C, 0x21, 0x05];
/// `lamp_size(quality) -> points a side of the middle maps`; also writes [`IS_LOW`].
const LAMP_SIZE: usize = 0x5ED_7BD0;
/// Whether the quality is Low: alternate filter counts and large maps capped to 768.
const IS_LOW: usize = 0x84A_1024;
/// Retry flag set to 1 after an allocation failure.
const AGAIN: usize = 0x849_FDD3;
/// Quality index decremented on each retry (negative terminates).
const QUALITY: usize = 0x849_FDD4;

/// The call to [`TIER`] for each shadow-casting lamp.
const TIER_CALL: usize = 0x151_9226;
const TIER_CALL_WAS: [u8; 5] = [0xE8, 0x85, 0xE8, 0xBF, 0xFE];
/// `tier(kept, share, flags, forced) -> 3 large, 2 middle, 1 small`.
const TIER: usize = 0x11_7AB0;
/// Screen-share multiplier promoting closer lamps into higher tiers.
const NEARER: f32 = 2.5;

/// `cmovne ecx, edx`: demotes a large map to middle for a lamp with a local player map.
const BESIDE: usize = 0x151_9270;
const BESIDE_WAS: [u8; 3] = [0x0F, 0x45, 0xCA];
const BESIDE_IS: [u8; 3] = [0x0F, 0x1F, 0x00];

/// Retail 1.0.2.1 surrounding code verified before patching.
#[rustfmt::skip]
static ROUND: [(usize, &[u8]); 11] = [
    (0x1CE_8BB0, &[
        0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0xBE, 0x00, 0x04, 0x00, 0x00, 0x83, 0xFA, 0x03, 0x77, 0x0D,
        0x89, 0xD0, 0x4C, 0x8D, 0x15, 0x2E, 0x64, 0x6F, 0x04, 0x41, 0x8B, 0x34, 0x82, 0x48, 0x8B, 0x7C, 0x24, 0x60,
        0x45, 0x84, 0xC9, 0x74, 0x15, 0xD1, 0xEE, 0x45, 0x85, 0xC0, 0x74, 0x0E, 0x81, 0xFE, 0x01, 0x04, 0x00, 0x00,
        0xB8, 0x00, 0x04, 0x00, 0x00, 0x0F, 0x42, 0xF0,
    ]),
    (0x146_E480, &[0x48, 0x89, 0xF1]),
    (0x146_E488, &[0xC5, 0xA2, 0x2A, 0x05]),
    (0x328_2450, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x58, 0x48, 0x89, 0xCE]),
    (0x146_E061, &[0xC5, 0xF8, 0x28, 0xC6]),
    (SPLITS, &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0xC8, 0x01, 0x00, 0x00]),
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

/// Base address of the mapped image and chosen middle lamp map size.
static PLACED: OnceLock<(usize, u32)> = OnceLock::new();

fn mix(asked: f32) -> f32 {
    if asked > MIX { MIX } else { asked }
}

extern "system" fn splits(asked: f32) {
    let Some(&(base, _)) = PLACED.get() else { return };
    // SAFETY: the title's function, prologue verified before patching, called with its own argument.
    let original: extern "system" fn(f32) = unsafe { std::mem::transmute(base + SPLITS) };
    original(mix(asked));
}

/// Points a side of the lamps' middle maps for a card with `card_mb` MiB of memory.
/// Built-in/UMA GPUs (`shares`) stay at 512 (118 MiB); 12 GB discrete cards cap at 768 (265.5 MiB)
/// because Native's lazy D3D12 texture creation pages rather than triggering the title's OOM retry;
/// 16 GB+ discrete cards get 1024 (472 MiB).
fn lamps_for(card_mb: u64, shares: bool) -> u32 {
    if shares {
        return 512;
    }
    match card_mb {
        15_000.. => 1024,
        11_000.. => 768,
        9_000.. => 512,
        // (A card of 8 GB is full as it is: the title's own.)
        _ => 0,
    }
}

/// Returns `Some((points, retry_quality))` for our lamp size, or `None` to keep `its` (the title's own).
fn lamps(quality: u32, its: u32, again: bool, ours: u32) -> Option<(u32, u32)> {
    (!again && quality <= 3 && ours > its).then_some((ours, quality + 1))
}

extern "system" fn lamp_size(quality: u32) -> u32 {
    let &(base, ours) = PLACED.get().expect("set before the call is placed");
    // SAFETY: the title's function, full body verified before patching.
    let original: extern "system" fn(u32) -> u32 = unsafe { std::mem::transmute(base + LAMP_SIZE) };
    let its = original(quality);
    // SAFETY: title globals owned by the thread that allocates lamp maps.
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

extern "system" fn tier(kept: u32, share: f32, flags: u32, forced: u8) -> u8 {
    let &(base, _) = PLACED.get().expect("set before the call is placed");
    // SAFETY: the title's function, prologue verified before patching.
    let original: extern "system" fn(u32, f32, u32, u8) -> u8 = unsafe { std::mem::transmute(base + TIER) };
    original(kept, share * NEARER, flags, forced)
}

#[derive(Clone, Copy)]
enum Now {
    Bytes(&'static [u8]),
    Calls(usize),
}

type Change = (usize, &'static [u8], Now);

fn changes(skip_sun_sizes: bool, skip_half_call: bool, skip_split_call: bool) -> Vec<Change> {
    let all: [Change; 6] = [
        (SUN_SIZES, &SUN_SIZES_WERE, Now::Bytes(&SUN_SIZES_ARE)),
        (HALF_CALL, &HALF_CALL_WAS, Now::Bytes(&HALF_CALL_IS)),
        (SPLIT_CALL, &SPLIT_CALL_WAS, Now::Calls(splits as *const () as usize)),
        (LAMP_CALL, &LAMP_CALL_WAS, Now::Calls(lamp_size as *const () as usize)),
        (TIER_CALL, &TIER_CALL_WAS, Now::Calls(tier as *const () as usize)),
        (BESIDE, &BESIDE_WAS, Now::Bytes(&BESIDE_IS)),
    ];
    all.into_iter()
        .filter(|&(at, _, _)| {
            !(skip_sun_sizes && at == SUN_SIZES)
                && !(skip_half_call && at == HALF_CALL)
                && !(skip_split_call && at == SPLIT_CALL)
        })
        .collect()
}

/// Applies all of `changes` or rolls every earlier change back on error.
///
/// # Safety
/// Every address lies inside mapped memory not yet executing, with matching signatures for calls.
unsafe fn change(base: usize, changes: &[Change]) -> Result<(), DetourError> {
    for (i, &(at, was, now)) in changes.iter().enumerate() {
        // SAFETY: by contract; the loader compares the expected bytes first.
        let done = unsafe {
            match now {
                Now::Bytes(new) => xiaohu_native_loader::patch(base + at, was, new),
                Now::Calls(ours) => match was.try_into() {
                    Ok(call) => xiaohu_native_loader::call_site(base + at, call, ours),
                    Err(_) => Err(DetourError::Length(was.len())),
                },
            }
        };
        let Err(e) = done else { continue };
        for &(at, was, _) in changes[..i].iter().rev() {
            // SAFETY: as above; restores the bytes overwritten moments ago.
            let back = unsafe {
                let is = std::slice::from_raw_parts((base + at) as *const u8, was.len()).to_vec();
                xiaohu_native_loader::patch(base + at, &is, was)
            };
            if let Err(kept) = back {
                tracing::warn!("sharp shadows: title+{at:#x} not put back: {kept}");
            }
        }
        return Err(e);
    }
    Ok(())
}

/// Installs sharper sun and lamp shadow maps when requested on retail build 1.0.2.1.
/// Off by default: touches zero bytes of the title unless requested.
///
/// # Safety
/// `base` is the mapped title image of [`crate::title::BUILD`], never unmapped; no title thread runs yet.
pub(super) unsafe fn install(base: usize) {
    if !xiaohu_native_core::switch::on(SWITCH) {
        return;
    }
    if !crate::title::BUILD.eq_ignore_ascii_case(RETAIL_BUILD) {
        tracing::info!("sharp shadows: not for this build (1.0.2.1 only), nothing changed");
        return;
    }
    // Coexist cleanly with `XIAOHU_NATIVE_FULL_SUN_SHADOWS` and `XIAOHU_NATIVE_CRISP_SHADOWS`.
    let (crisp_sizes, crisp_half, crisp_splits) = super::crisp_shadows::installed_sun_sites();
    // SAFETY: inside the retail image, by its hash.
    let half_already = crisp_half || unsafe { std::slice::from_raw_parts((base + HALF_CALL) as *const u8, HALF_CALL_IS.len()) } == HALF_CALL_IS;
    let active = changes(crisp_sizes, half_already, crisp_splits);
    for (at, code) in ROUND.into_iter().chain(active.iter().map(|&(at, was, _)| (at, was))) {
        // SAFETY: inside the retail image, by its hash.
        if unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) } != code {
            tracing::warn!("sharp shadows: title+{at:#x} is not the code expected, nothing changed");
            return;
        }
    }
    let shares = crate::render::card_shares();
    let card_mb = crate::render::card_memory_capped() >> 20;
    let points = lamps_for(card_mb, shares);
    let lamps = if points == 0 { "as the title has them".to_owned() } else { format!("{points}") };
    let _ = PLACED.set((base, points));
    // SAFETY: verified above, matching signatures, and no title thread runs yet.
    match unsafe { change(base, &active) } {
        Ok(()) => tracing::info!(
            "sharp shadows: on ({SWITCH}): {}; lamp maps {lamps} on {card_mb} MiB{}",
            if crisp_sizes || crisp_splits { "sun maps handled by crisp shadows" } else { "sun maps 2048 (4096 Ultra), always full-res" },
            if shares { " (shared memory)" } else { "" }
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
        assert_eq!(sizes(&SUN_SIZES_WERE), [1536, 1280, 2048, 4096]);
        let are = sizes(&SUN_SIZES_ARE);
        assert_eq!(are, [2048, 2048, 2048, 4096]);
        assert!(are.iter().all(|&w| w.is_power_of_two()));
    }

    #[test]
    fn cascade_split_mix_caps_at_0_78() {
        assert_eq!(mix(0.9), MIX);
        assert_eq!(mix(0.78), MIX);
        assert_eq!(mix(0.5), 0.5);
        assert_eq!(mix(0.0), 0.0);
    }

    #[test]
    fn each_card_gets_the_lamp_size_it_has_memory_for() {
        // (Nought is less than any size of the title's, which therefore stays.)
        for small in [0, 6_144, 8_188] {
            assert_eq!(lamps_for(small, false), 0);
            assert_eq!(lamps(0, 384, false, lamps_for(small, false)), None);
        }
        assert_eq!(lamps_for(10_240, false), 512);
        assert_eq!(lamps_for(8_192, true), 512);
        assert_eq!(lamps_for(16_384, true), 512);
        assert_eq!(lamps_for(12_282, false), 768);
        assert_eq!(lamps_for(16_384, false), 1024);
        assert_eq!(lamps_for(24_564, false), 1024);
    }

    #[test]
    fn a_try_without_memory_comes_back_to_the_players_quality() {
        for (quality, its) in [(0, 384), (1, 512), (2, 512)] {
            let (points, count_from) = lamps(quality, its, false, 1024).unwrap();
            assert_eq!(points, 1024);
            assert_eq!(count_from - 1, quality);
            assert_eq!(lamps(quality, its, true, 1024), None);
        }
        assert_eq!(lamps(3, 1024, false, 1024), None);
        assert_eq!(lamps(1, 512, false, 512), None);
        assert_eq!(lamps(4, 512, false, 1024), None);
    }

    fn lamp_mb(points: u64, low: bool) -> f64 {
        let large = if low { (2 * points).min(768) } else { 2 * points };
        let bytes = |s: u64| 8 * s * s;
        (4 * bytes(large) + 24 * bytes(points) + 76 * bytes(points / 2)) as f64 / f64::from(1 << 20)
    }

    #[test]
    fn lamp_map_memory_matches_documented_budgets() {
        for ((points, low), mb) in [((384, true), 66.4), ((512, false), 118.0), ((768, false), 265.5), ((1024, false), 472.0)] {
            assert!((lamp_mb(points, low) - mb).abs() < 0.1, "{points}: {}", lamp_mb(points, low));
        }
    }

    #[test]
    fn half_call_already_patched_skips_only_half_call() {
        let all = changes(false, false, false);
        let without_half = changes(false, true, false);
        let lamps_only = changes(true, true, true);
        assert_eq!(all.len(), 6);
        assert_eq!(without_half.len(), 5);
        assert_eq!(lamps_only.len(), 3);
        assert!(all.iter().any(|&(at, _, _)| at == HALF_CALL));
        assert!(without_half.iter().all(|&(at, _, _)| at != HALF_CALL));
        assert!(lamps_only.iter().all(|&(at, _, _)| ![SUN_SIZES, HALF_CALL, SPLIT_CALL].contains(&at)));
    }

    #[test]
    fn the_sites_are_what_they_are_said_to_be() {
        for (at, was, now) in changes(false, false, false) {
            match now {
                Now::Bytes(new) => assert_eq!(was.len(), new.len(), "{at:#x}"),
                Now::Calls(_) => {
                    let to = match at {
                        SPLIT_CALL => SPLITS,
                        LAMP_CALL => LAMP_SIZE,
                        TIER_CALL => TIER,
                        _ => panic!("{at:#x}"),
                    };
                    assert!(xiaohu_native_loader::callhook::is_call_to(was, at, to), "{at:#x}");
                }
            }
        }
        assert!(xiaohu_native_loader::callhook::is_call_to(&HALF_CALL_WAS, HALF_CALL, 0x328_2450));
        let code = ROUND.iter().find(|(at, _)| *at == LAMP_SIZE).unwrap().1;
        let way = |at: usize, end: usize| {
            (LAMP_SIZE + end).wrapping_add_signed(i32::from_le_bytes(code[at..at + 4].try_into().unwrap()) as isize)
        };
        assert_eq!((way(8, 13), way(62, 66)), (AGAIN, IS_LOW));
        let code = ROUND.iter().find(|(at, _)| *at == 0xCC_1EF7).unwrap().1;
        let way = i32::from_le_bytes(code[11..15].try_into().unwrap()) as isize;
        assert_eq!((0xCC_1EF7usize + 15).wrapping_add_signed(way), QUALITY);
    }

    #[cfg(windows)]
    #[test]
    fn all_changes_are_made_or_none() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        let made: [Change; 3] = [
            (0, &BESIDE_WAS, Now::Bytes(&BESIDE_IS)),
            (16, &TIER_CALL_WAS, Now::Calls(tier as *const () as usize)),
            (32, &SUN_SIZES_WERE, Now::Bytes(&SUN_SIZES_ARE)),
        ];
        // SAFETY: private allocation in this test, never executed.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
            assert_ne!(page, 0);
            let all = |page: usize| std::slice::from_raw_parts(page as *const u8, 64).to_vec();
            for (at, was, _) in &made[..2] {
                std::ptr::copy_nonoverlapping(was.as_ptr(), (page + at) as *mut u8, was.len());
            }
            let before = all(page);
            assert!(change(page, &made).is_err());
            assert_eq!(all(page), before);
            std::ptr::copy_nonoverlapping(SUN_SIZES_WERE.as_ptr(), (page + 32) as *mut u8, 16);
            change(page, &made).unwrap();
            let after = all(page);
            assert_eq!((&after[..3], after[16], &after[32..48]), (&BESIDE_IS[..], 0xE8, &SUN_SIZES_ARE[..]));
            assert_ne!(after[17..21], TIER_CALL_WAS[1..]);
            VirtualFree(page as *mut _, 0, MEM_RELEASE);
        }
    }
}
