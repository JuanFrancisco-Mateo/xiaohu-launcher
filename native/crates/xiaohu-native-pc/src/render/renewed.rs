//! Programs of ours that were put right after packs with them were made.
//!
//! A pack is made once on the player's PC, which takes minutes, and has our own programs (`shaders/replace`) as they were then. A newer one of these
//! runs in the place of the pack's without a new pack: it binds what the pack's own binds ([`declared`]), so the pack's binding data holds for it.
//! Where the pack's code declares anything else, the pack's runs. A pack made later has them itself.
//!
//! What was put right:
//! * the sorting of tiles for projected decals, translated: with waves of 32 a tile of two objects, one in its upper and one in its lower half,
//!   was taken for one, and whole squares of 8 by 8 pixels lost their stains. Ours; its source is beside it in `shaders/programs`;
//!
//! and these, from `shaders/replace` (all from NOTICE#04 0.9.0 and 0.9.1, GPL-3.0-or-later; `NOTICE.md` names who found what):
//! * the shadows of local lights, five programs: a tile's entry in the atlas and its flags reached half of the tile's pixels by luck; and
//!   (ours, not NOTICE#04's) they count the rays a light asks for through the typed view the title made of that list, where they did so raw;
//! * their two filters: the sum of nine values, where their mean was meant, does not fit the atlas's byte;
//! * the masks of materials: the surface's specular colour by the game's own curve.
//!
//! Six more run with a switch alone ([`NORMALS`], `XIAOHU_NATIVE_RAY_NORMALS=1`): they shade what the rays of the reflections hit, and find the hit triangle's
//! normal beside its structure as well as its three corners. (Ours, from `shaders/replace-normals`; the pack has those of `shaders/replace` still.)
//!
//! And one that a single kind of PC runs ([`ROUNDS_ON_RADV`]): the program that works out animation graphs in rounds. On AMD cards under
//! vkd3d-proton RADV can read old values between two rounds, which deforms faces; ours keeps the first 4096 words in group memory. Nobody
//! has seen the fault on another PC, and the pack's stays there. Its source is beside it in `shaders/programs`.
//!
//! And one that puts nothing right but takes a third of the time ([`SUN_ON_NVIDIA`], `XIAOHU_NATIVE_FAST_SUN_ALPHA=1`, off by default): the sun's
//! shadow where casters let light through in a colour (after relaymlg and recompdev 0.7.2, GPL-3.0-or-later). On NVIDIA's cards on Windows
//! alone: packs for others bind otherwise. Its source is beside it too.
//!
//! They are made with `dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -DXIAOHU_NATIVE_VIEW_HEAP_SIZE=1000000u -I shaders/replace`
//! from `shaders/replace/<hash>.compute.hlsl`, those with `.tabled` with `-DXIAOHU_NATIVE_PACK_TABLES` too, as `crates/xiaohu-native-pack/build.rs` makes them.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use super::arch::{Arch, classify_adapter_description};
use super::desc::Stage;
use super::driver_profile::NVIDIA;

const AMD: u32 = 0x1002;

/// Compute programs by hash, each in the forms a pack may have it in.
static RENEWED: [(u64, &[&[u8]]); 9] = [
    (0x002e_93a6_cc2a_a355, &[include_bytes!("../../shaders/programs/002e93a6cc2aa355.dxil")]),
    (0x07c9_3bfb_77fe_cebb, &[include_bytes!("../../shaders/programs/07c93bfb77fecebb.dxil")]),
    (0x0e64_f14f_ae06_0d04, &[include_bytes!("../../shaders/programs/0e64f14fae060d04.dxil")]),
    (0x0e90_505e_ff27_4aa4, &[include_bytes!("../../shaders/programs/0e90505eff274aa4.dxil")]),
    (0x96cc_b14e_f981_fd85, &[include_bytes!("../../shaders/programs/96ccb14ef981fd85.dxil")]),
    (0xdbdb_f362_9872_7135, &[include_bytes!("../../shaders/programs/dbdbf36298727135.dxil")]),
    (0xb1eb_5db3_61c1_0621, &[include_bytes!("../../shaders/programs/b1eb5db361c10621.tabled.dxil"), include_bytes!("../../shaders/programs/b1eb5db361c10621.dxil")]),
    (0xc078_2359_1d4c_66c0, &[include_bytes!("../../shaders/programs/c07823591d4c66c0.tabled.dxil"), include_bytes!("../../shaders/programs/c07823591d4c66c0.dxil")]),
    (0xf0c9_1b4d_2578_f5bf, &[include_bytes!("../../shaders/programs/f0c91b4d2578f5bf.tabled.dxil"), include_bytes!("../../shaders/programs/f0c91b4d2578f5bf.dxil")]),
];

/// The programs that look a hit's triangle up beside its structure, as they are since they find a normal there, too (`rt_vertices` in their sources). All of
/// them or none, for what lies there is the same for all ([`finds_normals`]). Corners they read as those before them did.
static NORMALS: [(u64, &[&[u8]]); 6] = [
    (0x08e5_0a38_1bf0_a55d, &[include_bytes!("../../shaders/programs/08e50a381bf0a55d.dxil")]),
    (0x0fa0_a1fc_b90a_8d21, &[include_bytes!("../../shaders/programs/0fa0a1fcb90a8d21.dxil")]),
    (0x381e_f164_94cc_782d, &[include_bytes!("../../shaders/programs/381ef16494cc782d.dxil")]),
    (0x41d9_4341_5588_0e8a, &[include_bytes!("../../shaders/programs/41d9434155880e8a.dxil")]),
    (0x6d7f_e774_5ab9_c6d8, &[include_bytes!("../../shaders/programs/6d7fe7745ab9c6d8.dxil")]),
    (0x8e5d_070d_8d47_93ea, &[include_bytes!("../../shaders/programs/8e5d070d8d4793ea.dxil")]),
];

/// Whether `pack` hands out every one of [`NORMALS`] as it is here. (Not one for a Radeon, whose own take a care with their rays that these do not, nor one for
/// a card without rays, nor where a folder has another program in the place of one.)
pub(super) fn finds_normals(pack: &super::pack::Pack) -> bool {
    NORMALS.iter().all(|&(hash, forms)| pack.program(hash, Stage::Compute).is_ok_and(|program| forms.iter().any(|form| **form == program.code[..])))
}

/// For AMD cards under Wine alone. (Of the size of a wave it asks nothing: it goes by the group's own numbers, and has no operation on waves.)
static ROUNDS_ON_RADV: (u64, &[&[u8]]) = (0x0aa7_9340_9479_4dbf, &[include_bytes!("../../shaders/programs/0aa7934094794dbf.dxil")]);

/// For NVIDIA's cards on Windows alone when `XIAOHU_NATIVE_FAST_SUN_ALPHA=1`, and not where the driver makes it wrong ([`sun_holds`]).
static SUN_ON_NVIDIA: (u64, &[&[u8]]) = (0xab54_55fc_6abb_804f, &[include_bytes!("../../shaders/programs/ab5455fc6abb804f.dxil")]);

/// Steady indirect-light temporal resolve (`XIAOHU_NATIVE_STEADY_INDIRECT_LIGHT=1`, off by default) and its
/// steadier foliage variant (`XIAOHU_NATIVE_STEADY_LEAVES=1`, off by default), matching the NVIDIA tabled pack.
const STEADY_LIGHT_SWITCH: &str = "XIAOHU_NATIVE_STEADY_INDIRECT_LIGHT";
const STEADY_LEAVES_SWITCH: &str = "XIAOHU_NATIVE_STEADY_LEAVES";
static STEADY_LIGHT: (u64, &[&[u8]]) = (0x34fb_51b8_a031_2e82, &[include_bytes!("../../shaders/programs/34fb51b8a0312e82.steady.tabled.dxil")]);
static STEADY_LIGHT_LEAVES: (u64, &[&[u8]]) = (0x34fb_51b8_a031_2e82, &[include_bytes!("../../shaders/programs/34fb51b8a0312e82.steady_leaves.tabled.dxil")]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SteadyMode {
    Off,
    Standard,
    Leaves,
}

fn steady_mode_from(steady: Option<&str>, leaves: Option<&str>, half_gather: bool, radeon: bool) -> SteadyMode {
    if half_gather || radeon {
        return SteadyMode::Off;
    }
    let on = |raw: Option<&str>| raw.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"));
    if on(leaves) {
        SteadyMode::Leaves
    } else if on(steady) {
        SteadyMode::Standard
    } else {
        SteadyMode::Off
    }
}

fn steady_mode() -> SteadyMode {
    let half_gather = xiaohu_native_core::switch::on("XIAOHU_NATIVE_GI_HALF_GATHER") || super::faster_rays::asks("XIAOHU_NATIVE_GI_HALF_GATHER");
    steady_mode_from(
        std::env::var(STEADY_LIGHT_SWITCH).ok().as_deref(),
        std::env::var(STEADY_LEAVES_SWITCH).ok().as_deref(),
        half_gather,
        super::card::radeon().is_some(),
    )
}

fn steady_for(mode: SteadyMode, hash: u64, stage: Stage, code: &[u8]) -> Option<&'static [u8]> {
    let entry = match mode {
        SteadyMode::Off => return None,
        SteadyMode::Standard => &STEADY_LIGHT,
        SteadyMode::Leaves => &STEADY_LIGHT_LEAVES,
    };
    among([entry], hash, stage, code)
}

/// Radeon-safe local-lamp shadow compute shader (`07c93bfb77fecebb`) that replaces the shared LDS wave-counter
/// atomic with `SV_GroupIndex` while keeping `careful_rays.hlsli` ray guards (`XIAOHU_NATIVE_RADEON_LAMP_WAVES=1`, off by default).
const RADEON_LAMP_WAVES_SWITCH: &str = "XIAOHU_NATIVE_RADEON_LAMP_WAVES";
static RADEON_LAMP_WAVES: (u64, &[&[u8]]) = (0x07c9_3bfb_77fe_cebb, &[include_bytes!("../../shaders/programs/07c93bfb77fecebb.radeon.dxil")]);

fn radeon_lamp_waves_from(raw: Option<&str>) -> bool {
    raw.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

fn radeon_lamp_waves_on() -> bool {
    radeon_lamp_waves_from(std::env::var(RADEON_LAMP_WAVES_SWITCH).ok().as_deref())
}

fn radeon_lamp_waves_for(enabled: bool, is_radeon: bool, hash: u64, stage: Stage, code: &[u8]) -> Option<&'static [u8]> {
    if !enabled || !is_radeon {
        return None;
    }
    among([&RADEON_LAMP_WAVES], hash, stage, code)
}

/// Of [`RENEWED`], what a pack for a Radeon has in a form of its own (`xiaohu-native-pack`, `radeon.rs`): what is here would take the care for its rays
/// away again, or the reflections' mask that goes by the whole number of the frame.
const OWN_ON_RADEON: [u64; 6] = [
    0x002e_93a6_cc2a_a355, 0x07c9_3bfb_77fe_cebb, 0x0e64_f14f_ae06_0d04, 0x96cc_b14e_f981_fd85, 0xdbdb_f362_9872_7135, 0xf0c9_1b4d_2578_f5bf,
];

/// The renderer's card is AMD's, and this is Wine.
static RADV: AtomicBool = AtomicBool::new(false);
/// The renderer's card, driver and switch (`XIAOHU_NATIVE_FAST_SUN_ALPHA=1`) allow [`SUN_ON_NVIDIA`].
static SUN: AtomicBool = AtomicBool::new(false);
/// The card and its driver allow programs of ours for the sun's tiles at all ([`sun_holds`]), whatever the switches say.
static SUN_HOLDS: AtomicBool = AtomicBool::new(false);

fn sun_asked() -> bool {
    xiaohu_native_core::switch::on(super::faster_rays::SUN) || super::faster_rays::asks(super::faster_rays::SUN)
}

/// Whether [`SUN_ON_NVIDIA`] runs in this process, once the card is known. Pipelines depend on it ([`super::prepare`]).
pub(super) fn sun_is_fast() -> bool {
    SUN.load(Relaxed)
}

/// Whether the card is NVIDIA's on Windows, with a driver that makes the sun's programs right, once the card is known. ([`super::sun_chequered`] goes by it.)
pub(super) fn sun_driver_is_right() -> bool {
    SUN_HOLDS.load(Relaxed)
}

/// Says what the renderer draws with: the maker of its card, its name, its driver's version as Windows counts it, and whether this is Wine. Before the
/// first program is asked for.
pub(super) fn drawn_with(vendor: u32, name: &str, driver: u64, wine: bool) {
    RADV.store(is_radv(vendor, wine), Relaxed);
    let holds = sun_holds(vendor, name, driver, wine);
    SUN_HOLDS.store(holds, Relaxed);
    let sun = sun_asked() && holds;
    SUN.store(sun, Relaxed);
    if is_radv(vendor, wine) {
        tracing::info!("PC renderer: an AMD card under Wine: the animation graphs' program is our own");
    }
    if sun {
        tracing::info!("PC renderer: sun shadows through coloured casters use the fast NVIDIA program (XIAOHU_NATIVE_FAST_SUN_ALPHA=1)");
    }
    match steady_mode() {
        SteadyMode::Standard => tracing::info!("PC renderer: steady indirect light temporal resolve is on ({STEADY_LIGHT_SWITCH}=1)"),
        SteadyMode::Leaves => tracing::info!("PC renderer: steady indirect light temporal resolve with steadier foliage is on ({STEADY_LEAVES_SWITCH}=1)"),
        SteadyMode::Off => {}
    }
    if vendor == AMD && radeon_lamp_waves_on() {
        tracing::info!("PC renderer: Radeon local-lamp shadow shader uses deterministic SV_GroupIndex wave IDs ({RADEON_LAMP_WAVES_SWITCH}=1)");
    }
}

fn is_radv(vendor: u32, wine: bool) -> bool {
    vendor == AMD && wine
}

/// NVIDIA's compiler of the drivers 616 to 620 makes this program wrong for Blackwell cards (left out there).
/// Under Wine another compiler makes it, and nobody has looked.
fn sun_holds(vendor: u32, name: &str, driver: u64, wine: bool) -> bool {
    // (32.0.16.2147 is NVIDIA's 621.47.)
    let (build, revision) = (driver >> 16 & 0xffff, driver & 0xffff);
    let wrong = driver == 0 || (61600..62100).contains(&(build % 10 * 10_000 + revision));
    vendor == NVIDIA && !wine && !(wrong && classify_adapter_description(name) == Arch::Blackwell)
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// A part of a program's container.
fn part<'a>(code: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    let parts = word(code, 28)?.min(64) as usize;
    let part = (0..parts).filter_map(|i| word(code, 32 + 4 * i)).map(|at| at as usize).find(|&at| code.get(at..at + 4) == Some(name))?;
    code.get(part + 8..part + 8 + word(code, part + 4)? as usize)
}

/// Whether a program wants a card that traces rays out of it (`D3D_SHADER_REQUIRES_RAYTRACING_TIER_1_1`). A pack for a card without has none.
fn traces(code: &[u8]) -> bool {
    part(code, b"SFI0").and_then(|wants| word(wants, 0)).is_some_and(|wants| wants & 0x10_0000 != 0)
}

/// Kind, space, first and last register of everything a program declares to bind (the `PSV0` part of its container), in order.
fn declared(code: &[u8]) -> Option<Vec<[u32; 4]>> {
    let data = part(code, b"PSV0")?;
    let list = 4 + word(data, 0)? as usize;
    let count = word(data, list)? as usize;
    if count == 0 {
        return Some(Vec::new());
    }
    let size = word(data, list + 4)? as usize;
    let mut all = (0..count)
        .map(|n| {
            let at = list + 8 + n * size;
            Some([word(data, at)?, word(data, at + 4)?, word(data, at + 8)?, word(data, at + 12)?])
        })
        .collect::<Option<Vec<_>>>()?;
    all.sort_unstable();
    Some(all)
}

/// The masks of materials: in a pack for AMD's cards that one is the translation and stays it (`xiaohu-native-pack`, `ours.rs`, `PROVED_ON_NVIDIA`).
const NOT_ON_AMDS: u64 = 0xf0c9_1b4d_2578_f5bf;

/// The newer code for program `hash`, of which a pack has `code`.
pub(super) fn of(hash: u64, stage: Stage, code: &[u8]) -> Option<&'static [u8]> {
    let is_radeon = super::card::radeon().is_some();
    if let Some(fixed) = radeon_lamp_waves_for(radeon_lamp_waves_on(), is_radeon, hash, stage, code) {
        return Some(fixed);
    }
    if (hash == NOT_ON_AMDS || OWN_ON_RADEON.contains(&hash)) && is_radeon {
        return None;
    }
    let normals = super::rays::wants_normals() && super::card::radeon().is_none();
    normals
        .then(|| among(&NORMALS, hash, stage, code))
        .flatten()
        .or_else(|| steady_for(steady_mode(), hash, stage, code))
        .or_else(|| on([RADV.load(Relaxed), SUN.load(Relaxed)], hash, stage, code))
}

/// `apart`: whether [`ROUNDS_ON_RADV`] and [`SUN_ON_NVIDIA`] run.
fn on(apart: [bool; 2], hash: u64, stage: Stage, code: &[u8]) -> Option<&'static [u8]> {
    let apart = [&ROUNDS_ON_RADV, &SUN_ON_NVIDIA].into_iter().zip(apart).filter_map(|(one, runs)| runs.then_some(one));
    among(RENEWED.iter().chain(apart), hash, stage, code)
}

fn among(all: impl IntoIterator<Item = &'static (u64, &'static [&'static [u8]])>, hash: u64, stage: Stage, code: &[u8]) -> Option<&'static [u8]> {
    if stage != Stage::Compute {
        return None;
    }
    let forms = all.into_iter().find(|r| r.0 == hash)?.1;
    let there = declared(code)?;
    forms.iter().copied().find(|new| declared(new).as_ref() == Some(&there) && (traces(code) || !traces(new)))
}

#[cfg(test)]
mod chequered;
#[cfg(test)]
mod leaves;
#[cfg(test)]
mod nearby;
#[cfg(test)]
mod rounds;
#[cfg(test)]
mod skin;
#[cfg(test)]
mod sun;
#[cfg(test)]
mod tiles;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_program_takes_the_place_of_one_that_binds_the_same() {
        for (hash, forms) in RENEWED {
            for (n, form) in forms.iter().enumerate() {
                assert!(form.starts_with(b"DXBC") && u32::from_le_bytes(form[24..28].try_into().unwrap()) as usize == form.len(), "{hash:016x}");
                assert!(!declared(form).unwrap().is_empty());
                // Each form for its own kind of pack, whatever else is in the code there.
                assert_eq!(of(hash, Stage::Compute, form).unwrap().as_ptr(), forms[n].as_ptr(), "{hash:016x}");
            }
            assert!(of(hash, Stage::Pixel, forms[0]).is_none());
        }
    }

    #[test]
    fn the_masks_of_materials_stay_the_packs_on_amds_cards() {
        use crate::render::card::{Radeon, TEST_RADEON};
        let renewed = || RENEWED.iter().filter(|r| of(r.0, Stage::Compute, r.1[0]).is_some()).map(|r| r.0).collect::<Vec<_>>();
        let was = TEST_RADEON.replace(Some(Radeon::Rdna3));
        let on_amds = renewed();
        TEST_RADEON.set(was);
        assert_eq!((on_amds, renewed().len()), (vec![0x0e90_505e_ff27_4aa4, 0xb1eb_5db3_61c1_0621, 0xc078_2359_1d4c_66c0], RENEWED.len()));
    }

    /// The shadows of local lights trace. In a pack for a card without rays that program does not, and stays, though it may bind the same.
    #[test]
    fn a_program_that_traces_takes_no_place_of_one_that_does_not() {
        let tracing: Vec<_> = RENEWED.iter().filter(|(_, forms)| traces(forms[0])).collect();
        assert_eq!(tracing.len(), 5);
        for (hash, forms) in tracing {
            let mut without = forms[0].to_vec();
            let wants = part(&without, b"SFI0").unwrap().as_ptr() as usize - without.as_ptr() as usize;
            without[wants + 2] &= !0x10;
            assert!(!traces(&without) && declared(&without) == declared(forms[0]));
            assert!(of(*hash, Stage::Compute, &without).is_none() && of(*hash, Stage::Compute, forms[0]).is_some(), "{hash:016x}");
        }
    }

    #[test]
    fn the_graphs_program_is_ours_on_an_amd_card_under_wine_alone() {
        let (hash, forms) = ROUNDS_ON_RADV;
        for (vendor, wine, ours) in [(AMD, true, true), (AMD, false, false), (0x10de, true, false), (0x10de, false, false), (0x8086, true, false), (0, true, false)] {
            assert_eq!(is_radv(vendor, wine), ours, "{vendor:#x} {wine}");
            let new = on([is_radv(vendor, wine), false], hash, Stage::Compute, forms[0]);
            assert_eq!(new.map(<[u8]>::as_ptr), ours.then_some(forms[0].as_ptr()), "{vendor:#x} {wine}");
            // The others do not ask for the card.
            assert!(RENEWED.iter().all(|(hash, forms)| on([is_radv(vendor, wine), false], *hash, Stage::Compute, forms[0]).is_some()));
        }
        // Nobody has said which card it is (and none of these tests does): the pack's.
        assert!(of(hash, Stage::Compute, forms[0]).is_none());
        // Not where the pack's binds anything else, and not in another stage.
        assert!(on([true; 2], hash, Stage::Compute, RENEWED[0].1[0]).is_none() && on([true; 2], hash, Stage::Pixel, forms[0]).is_none());
    }

    /// What the converter's own binds in a pack for any card: the words, the constants of its table at a register, the tables' lists.
    #[test]
    fn the_graphs_program_binds_what_the_packs_does() {
        assert_eq!(declared(ROUNDS_ON_RADV.1[0]).unwrap(), [[2, 0, 0, 0], [2, 1, 128, 128], [4, 1, 252, 252]]);
    }

    /// On NVIDIA's Blackwell cards the drivers 616 to 620 are said to make it wrong: there, and wherever nobody has seen it, the pack's runs.
    #[test]
    fn the_suns_program_is_ours_on_nvidias_cards_with_a_driver_that_makes_it_right() {
        let of = |n: u64| 32 << 48 | (10 + n / 10_000) << 16 | n % 10_000;
        for (vendor, name, driver, wine, ours) in [
            (NVIDIA, "NVIDIA GeForce RTX 3060 Ti", of(62147), false, true),
            (NVIDIA, "NVIDIA GeForce RTX 3060 Ti", of(61742), false, true),
            (NVIDIA, "NVIDIA GeForce RTX 4070 Ti", of(61742), false, true),
            (NVIDIA, "NVIDIA RTX 5000 Ada Generation", of(61742), false, true),
            (NVIDIA, "NVIDIA GeForce RTX 5070", of(61599), false, true),
            (NVIDIA, "NVIDIA GeForce RTX 5070", of(61600), false, false),
            (NVIDIA, "NVIDIA GeForce RTX 5090 Laptop GPU", of(61742), false, false),
            (NVIDIA, "NVIDIA RTX PRO 6000 Blackwell Workstation Edition", of(62099), false, false),
            (NVIDIA, "NVIDIA GeForce RTX 5070", of(62100), false, true),
            (NVIDIA, "NVIDIA GeForce RTX 5070", 0, false, false),
            (NVIDIA, "NVIDIA GeForce RTX 3060 Ti", of(62147), true, false),
            (AMD, "AMD Radeon RX 9070 XT", of(62147), false, false),
            (0x8086, "Intel(R) Arc(TM) B580 Graphics", of(62147), false, false),
        ] {
            assert_eq!(sun_holds(vendor, name, driver, wine), ours, "{name} {driver:#x} {wine}");
        }
        let (hash, forms) = SUN_ON_NVIDIA;
        assert_eq!(on([false, true], hash, Stage::Compute, forms[0]).map(<[u8]>::as_ptr), Some(forms[0].as_ptr()));
        assert!(on([true, false], hash, Stage::Compute, forms[0]).is_none());
        // Nobody has said which card it is (and the switch is off by default): the pack's.
        assert!(super::of(hash, Stage::Compute, forms[0]).is_none());
    }

    /// Those that find normals look into the pool, trace, and run for nobody who does not ask.
    #[test]
    fn the_programs_that_find_normals_run_by_a_switch_alone() {
        for (hash, forms) in NORMALS {
            assert!(forms.len() == 1 && forms[0].starts_with(b"DXBC") && traces(forms[0]), "{hash:016x}");
            let binds = declared(forms[0]).unwrap();
            for place in [248, 254] {
                assert!(binds.iter().any(|b| b[0] >= 6 && b[1..] == [1, place, place]), "{hash:016x}: {binds:?}");
            }
            assert_eq!(among(&NORMALS, hash, Stage::Compute, forms[0]).unwrap().as_ptr(), forms[0].as_ptr());
            assert!(among(&NORMALS, hash, Stage::Pixel, forms[0]).is_none());
            assert!(RENEWED.iter().all(|r| r.0 != hash) && on([true, false], hash, Stage::Compute, forms[0]).is_none());
            assert_eq!(of(hash, Stage::Compute, forms[0]).is_some(), crate::render::rays::wants_normals(), "{hash:016x}");
        }
    }

    /// Each finds its place in this PC's pack, which is what [`finds_normals`] asks for with the switch on.
    #[test]
    #[ignore = "needs the pack of the game's programs, one that is not for a Radeon"]
    fn the_programs_that_find_normals_bind_what_the_real_packs_do() {
        let pack = super::super::pack::Pack::open(&super::super::pack::tests::real()).unwrap();
        for (hash, forms) in NORMALS {
            let there = pack.program(hash, Stage::Compute).unwrap();
            assert_eq!(declared(&there.code), declared(forms[0]), "{hash:016x}");
        }
    }

    #[test]
    fn one_that_binds_anything_else_stays() {
        let (hash, forms) = RENEWED[0];
        let mut other = forms[0].to_vec();
        let part = other.windows(4).position(|w| w == b"PSV0").unwrap() + 8;
        let list = part + 4 + u32::from_le_bytes(other[part..part + 4].try_into().unwrap()) as usize;
        other[list + 8 + 8] ^= 1;
        assert!(of(hash, Stage::Compute, &other).is_none());
        assert!(of(hash, Stage::Compute, b"no container").is_none());
        assert!(of(hash ^ 1, Stage::Compute, forms[0]).is_none());
        for n in 0..forms[0].len().min(4096) {
            let _ = declared(&forms[0][..n]);
        }
    }

    /// The pack of this PC has every one of them in a form there is a newer one for.
    #[test]
    #[ignore = "needs the pack of the game's programs"]
    fn every_one_has_its_place_in_the_real_pack() {
        let pack = super::super::pack::Pack::open(&super::super::pack::tests::real()).unwrap();
        for (hash, forms) in RENEWED {
            let program = pack.program(hash, Stage::Compute).unwrap();
            assert!(forms.iter().any(|f| **f == program.code[..]), "{hash:016x}");
        }
    }

    #[test]
    fn steady_indirect_light_defaults_off_and_matches_tabled_bindings() {
        let [std_dxil, leaves_dxil] = [STEADY_LIGHT.1[0], STEADY_LIGHT_LEAVES.1[0]];
        for dxil in [std_dxil, leaves_dxil] {
            assert!(dxil.starts_with(b"DXBC") && u32::from_le_bytes(dxil[24..28].try_into().unwrap()) as usize == dxil.len());
            assert!(!declared(dxil).unwrap().is_empty());
        }
        assert_eq!(declared(std_dxil), declared(leaves_dxil));
        assert_eq!(steady_mode_from(None, None, false, false), SteadyMode::Off);
        assert_eq!(steady_mode_from(Some("0"), Some("off"), false, false), SteadyMode::Off);
        assert_eq!(steady_mode_from(Some("1"), None, false, false), SteadyMode::Standard);
        assert_eq!(steady_mode_from(None, Some("1"), false, false), SteadyMode::Leaves);
        assert_eq!(steady_mode_from(Some("1"), Some("1"), false, false), SteadyMode::Leaves);
        assert_eq!(steady_mode_from(Some("1"), None, true, false), SteadyMode::Off);
        assert_eq!(steady_mode_from(Some("1"), None, false, true), SteadyMode::Off);
        let hash = STEADY_LIGHT.0;
        assert!(steady_for(SteadyMode::Off, hash, Stage::Compute, std_dxil).is_none());
        assert_eq!(steady_for(SteadyMode::Standard, hash, Stage::Compute, std_dxil).map(<[u8]>::as_ptr), Some(std_dxil.as_ptr()));
        assert_eq!(steady_for(SteadyMode::Leaves, hash, Stage::Compute, std_dxil).map(<[u8]>::as_ptr), Some(leaves_dxil.as_ptr()));
        assert!(steady_for(SteadyMode::Standard, hash, Stage::Pixel, std_dxil).is_none());
        assert!(of(hash, Stage::Compute, std_dxil).is_none(), "off by default until opted in");
    }

    #[test]
    fn radeon_lamp_waves_defaults_off_and_replaces_only_on_radeon_when_opted_in() {
        let (hash, forms) = RADEON_LAMP_WAVES;
        let dxil = forms[0];
        assert!(dxil.starts_with(b"DXBC") && u32::from_le_bytes(dxil[24..28].try_into().unwrap()) as usize == dxil.len());
        assert!(traces(dxil));
        let base_dxil = RENEWED.iter().find(|r| r.0 == hash).unwrap().1[0];
        assert_eq!(declared(dxil), declared(base_dxil));
        for off in [None, Some(""), Some("0"), Some("off"), Some("false"), Some("no")] {
            assert!(!radeon_lamp_waves_from(off), "{off:?}");
        }
        for on in [Some("1"), Some("on"), Some(" ON "), Some("true"), Some("yes")] {
            assert!(radeon_lamp_waves_from(on), "{on:?}");
        }
        assert!(radeon_lamp_waves_for(false, true, hash, Stage::Compute, dxil).is_none());
        assert!(radeon_lamp_waves_for(true, false, hash, Stage::Compute, dxil).is_none());
        assert!(radeon_lamp_waves_for(true, true, hash, Stage::Pixel, dxil).is_none());
        assert_eq!(radeon_lamp_waves_for(true, true, hash, Stage::Compute, dxil).map(<[u8]>::as_ptr), Some(dxil.as_ptr()));
        // Must not replace a non-tracing pack entry.
        let mut without = dxil.to_vec();
        let wants = part(&without, b"SFI0").unwrap().as_ptr() as usize - without.as_ptr() as usize;
        without[wants + 2] &= !0x10;
        assert!(radeon_lamp_waves_for(true, true, hash, Stage::Compute, &without).is_none());
    }
}
