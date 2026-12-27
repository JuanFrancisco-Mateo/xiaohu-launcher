//! Better ray-traced reflections in the title's own terms
//! (`XIAOHU_REFL_RAYS_HIGH`: normal, better, best, reconstructed).
//!
//! How the title does it (build 1.0.2.1, read in its code and its shaders):
//! - A table at `0x6b4_d760` has a row of 256 bytes per global illumination
//!   quality (low, medium, high, ultra; `0x545_1e10` gives a row). When the
//!   title makes the images of its lighting it takes some of the row over into
//!   running values (`0x1ee_d687` on: the row's number at `0x6b4_def4`), and
//!   from those it fills the shaders' constants every frame (`0x358_dfb0`).
//!   So the running values can be changed while it runs, at once and without
//!   anything being made again.
//! - Half a grid's points get a ray by the angle the surface is seen at
//!   (`CS_RayBudgeting_Cull_RayBinning`, `03e3e26783a5799b`): the tier is
//!   `3 * saturate((v - a) / (b - a))`, 0 for one point in four, 3 for all.
//!   Medium, the choice of both consoles, has a = 0.75 and b = 1, high 0 and
//!   0.25: nearly every point.
//! - How rough a surface may be to get rays, and where the light of the
//!   screen's probes takes over, are two more ranges of the row.
//! - A byte of the row, set at high and not at medium, has the title put some
//!   of what is near into a ray-tracing scene of its own (`0x50e_d59e`), which
//!   the rays meet as well, and lets a hit that the picture shows take its
//!   colour from the picture (dword 3 of the constants of
//!   `6d7fe7745ab9c6d8`). The row in use is asked for it every frame, at
//!   `0x22_c90f` and `0x359_912e`, and nowhere else.
//! - A share per layer (opaque surfaces, glass, water) bounds the rays: with a
//!   share of f a cell of 128 x 128 points gets at most f of its points, and
//!   less still if the layer asks for more than f of the whole grid. The title
//!   ships 1 for all, no bound.
//! - The row says for each layer whether it is traced on the half grid (1) or
//!   with a point for every pixel (0). That one makes the images, so it is
//!   taken only when they are made: before the title runs.
//!
//! Better takes all of that from high, and bounds glass that fills the picture:
//! car windows get every ray, a shop window from edge to edge one for every
//! second point (39 in 100 as the title ships). Best gives glass and water a
//! point for every pixel ([`WHOLE_GRID_GLASS`]) and bounds both. (Before a glass
//! door better cost 0.17 ms a frame and best 0.34, RTX 4070 at 1120 x 624, 27
//! December 2026.)
//!
//! The opaque surfaces get a ray for every point of the half grid at both, at
//! any angle and without a bound: 13 in 100 more than at high. Where the title
//! thins them out it keeps the same pixels of each two by two in every turn, and
//! a mirror made of its own pixels' rays has combs for edges there (seen on that
//! door while glass was made so too). Reconstructed is best
//! as far as the title goes: what is made of the rays is the layer's
//! (`xiaohu_gpu::dlss_rr`).

use crate::CodePatch;

/// What is asked of the ray-traced reflections.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Level {
    /// The title's own.
    #[default]
    Normal = 0,
    Better = 1,
    Best = 2,
    /// Best, with the rays as they are where a mirror moves and NVIDIA's DLSS
    /// Ray Reconstruction to clean them, in place of DLSS.
    Reconstructed = 3,
}

impl Level {
    /// The level of a switch's or a setting's word; none for any other. (`1` and `more` are what the switch had when it
    /// had two values.)
    pub fn parse(text: &str) -> Option<Level> {
        let is = |words: &[&str]| words.iter().any(|w| text.trim().trim_matches('"').trim().eq_ignore_ascii_case(w));
        if is(&["", "0", "off", "false", "no", "normal"]) {
            Some(Level::Normal)
        } else if is(&["1", "on", "true", "yes", "more", "better"]) {
            Some(Level::Better)
        } else if is(&["2", "best"]) {
            Some(Level::Best)
        } else if is(&["3", "reconstructed", "ray reconstruction", "rr"]) {
            Some(Level::Reconstructed)
        } else {
            None
        }
    }

    pub fn of_number(number: u8) -> Level {
        match number {
            0 => Level::Normal,
            1 => Level::Better,
            2 => Level::Best,
            _ => Level::Reconstructed,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Level::Normal => "normal",
            Level::Better => "better",
            Level::Best => "best",
            Level::Reconstructed => "reconstructed",
        }
    }

    /// Whether glass and water have a point for every pixel.
    pub fn is_whole(self) -> bool {
        self >= Level::Best
    }
}

/// Every level.
const LEVELS: [Level; 4] = [Level::Normal, Level::Better, Level::Best, Level::Reconstructed];

/// The build these places are of (`crate::KNOWN_BUILDS`).
pub const BUILD_1021_BLAKE3: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// The title's table: where it begins, the bytes of a row, and the rows a
/// player can have (low, medium, high).
const TABLE: usize = 0x6b4_d760;
const ROW: usize = 0x100;
const ROWS: usize = 3;
/// The number of the row in use.
const IN_USE: usize = 0x6b4_def4;
/// The dword of a row with the byte for the scene of what is near, `0xc2`
/// (beside it which layers are traced at all: none at low, where the byte
/// does nothing).
const LAYERS: usize = 0xc0;
const LAYERS_STOCK: [u32; ROWS] = [0, 1, 1 | NEAR_SCENE];
const NEAR_SCENE: u32 = 1 << 16;

/// A row's dword [`LAYERS`] at `level`.
fn layers(level: Level, row: usize) -> u32 {
    match (LAYERS_STOCK[row], level) {
        (stock, Level::Normal) | (stock @ 0, _) => stock,
        (stock, _) => stock | NEAR_SCENE,
    }
}

/// Two or three numbers of a row, what they are in each, and where the title
/// keeps them while it runs.
struct Range {
    at: usize,
    stock: [&'static [f32]; ROWS],
    better: &'static [f32],
    best: &'static [f32],
    running: &'static [usize],
}

impl Range {
    fn of(&self, level: Level, row: usize) -> &'static [f32] {
        match level {
            Level::Normal => self.stock[row],
            Level::Better => self.better,
            Level::Best | Level::Reconstructed => self.best,
        }
    }
}

const ANGLES: [&[f32]; ROWS] = [&[0.5, 1.0], &[0.75, 1.0], &[0.0, 0.25]];
/// The highest tier from 0 on: a ray for every point.
const EVERY: &[f32] = &[-0.001, 0.0];

const RANGES: [Range; 6] = [
    // How rough a surface may be: from here to there the rays fade out.
    Range {
        at: 0x60,
        stock: [&[0.5, 1.0], &[0.5, 1.0], &[1.0, 2.0]],
        better: &[1.0, 2.0],
        best: &[1.0, 2.0],
        running: &[0x6b4_df70, 0x6b4_df80],
    },
    // Where the probes' light takes over from the rays'.
    Range {
        at: 0x70,
        stock: [&[0.25, 0.75], &[0.25, 0.75], &[0.5, 0.75]],
        better: &[0.5, 0.75],
        best: &[0.5, 0.75],
        running: &[0x6b4_df90],
    },
    // The angles, of the opaque surfaces, the glass and the water.
    Range { at: 0x80, stock: ANGLES, better: EVERY, best: EVERY, running: &[0x876_e160] },
    Range { at: 0x90, stock: ANGLES, better: ANGLES[2], best: ANGLES[2], running: &[0x876_e170] },
    Range { at: 0xa0, stock: ANGLES, better: ANGLES[2], best: ANGLES[2], running: &[0x876_e180] },
    // The shares, in the same order. A layer that fills the picture is held to
    // tier 4 * share * share: 0.55 gives half of the points; one that covers
    // less than three quarters of that share of its cell gets all.
    // With a point for every pixel there are four times as many, so 0.4 (tier
    // 0, one in four) is still every point of the half grid, and the water has
    // a share too. On the half grid it has none: far water has every ray as
    // the title ships, and no level may have fewer than that.
    Range {
        at: 0xb0,
        stock: [&[1.0; 3]; ROWS],
        better: &[1.0, 0.55, 1.0],
        best: &[1.0, 0.4, 0.4],
        running: &[0x6b4_dff8],
    },
];

/// Glass and water with a point for every pixel (`best`): the glass's entry
/// and the water's five places ([`crate::reflection_full_grid_patches`]). The
/// glass needs nothing else of the title's code: every dispatch of its passes
/// takes the count of the grid it is on. But its resolve
/// (`34992f2b65a789a5`) keeps the rays of the half grid only and draws bars on
/// this one, so the layer has to make the glass's image from the rays itself
/// (`xiaohu_gpu::refl_calm`, `whole`).
pub const WHOLE_GRID_GLASS: [CodePatch; 3] = [
    glass_entry("reflections: glass with a ray for every pixel, quality low", 0),
    glass_entry("reflections: glass with a ray for every pixel, quality medium", 1),
    glass_entry("reflections: glass with a ray for every pixel, quality high", 2),
];

const fn glass_entry(name: &'static str, row: usize) -> CodePatch {
    CodePatch { name, rva: crate::REFLECTION_GRID_ROWS[row] + 4, expect: &[1, 0, 0, 0], write: &[0, 0, 0, 0] }
}

/// The title's memory, by offsets into its image.
pub trait Memory {
    fn read(&self, rva: usize) -> u32;
    fn write(&self, rva: usize, value: u32);
}

/// Whether the table and the running values are the ones known here: as the
/// title ships them, or as one of the levels leaves them.
pub fn known(memory: &impl Memory) -> bool {
    (0..ROWS).all(|row| {
        let at = TABLE + row * ROW;
        LEVELS.iter().any(|&level| memory.read(at + LAYERS) == layers(level, row))
            && RANGES.iter().all(|r| LEVELS.iter().any(|&level| holds(memory, at + r.at, r.of(level, row))))
    })
}

fn holds(memory: &impl Memory, at: usize, numbers: &[f32]) -> bool {
    numbers.iter().enumerate().all(|(i, n)| memory.read(at + 4 * i) == n.to_bits())
}

fn put(memory: &impl Memory, at: usize, numbers: &[f32]) {
    for (i, n) in numbers.iter().enumerate() {
        memory.write(at + 4 * i, n.to_bits());
    }
}

/// What [`set`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The rows are the level's; the title takes them over when it makes its
    /// images. `running`: so are the values it runs on.
    Set { running: bool },
    /// The table is not the one known here; nothing was written.
    Unknown,
}

/// Writes `level` into the rows and into the running values. (Each is one
/// aligned number the title reads by itself: a frame that takes half of them
/// has a few rays more or less.) The running values are left alone while they
/// are not the ones of the row in use: before the title has made its images,
/// and with a quality the player cannot choose here.
pub fn set(memory: &impl Memory, level: Level) -> Outcome {
    if !known(memory) {
        return Outcome::Unknown;
    }
    for row in 0..ROWS {
        for r in &RANGES {
            put(memory, TABLE + row * ROW + r.at, r.of(level, row));
        }
        memory.write(TABLE + row * ROW + LAYERS, layers(level, row));
    }
    let row = memory.read(IN_USE) as usize;
    let running = row < ROWS
        && RANGES.iter().all(|r| {
            r.running.iter().all(|&at| LEVELS.iter().any(|&l| holds(memory, at, r.of(l, row))))
        });
    if running {
        for r in &RANGES {
            for &at in r.running {
                put(memory, at, r.of(level, row));
            }
        }
    }
    Outcome::Set { running }
}

/// A card with less memory of its own than this (MiB) gets [`Level::Better`]
/// where [`Level::Best`] is asked for: the images of glass and water are four
/// times as large, and what does not fit any more costs far more than rays.
/// (Cards sold with 10 GB tell a little less.)
pub const BEST_NEEDS_MIB: u64 = 9_700;

/// The same for [`Level::Reconstructed`], which gets best then: its network
/// takes 154 MB more at an output of 1920 x 1080 and 580 at 3840 x 2160
/// (NVIDIA's guide, June 2026). A card sold with 12 GB tells about 12,000.
pub const RECONSTRUCTED_NEEDS_MIB: u64 = 11_000;

/// The level that runs where `asked` is asked for on a card with `card_mib`
/// (0: not known).
pub fn that_fits(asked: Level, card_mib: u64) -> Level {
    let short_of = |needs: u64| card_mib != 0 && card_mib < needs;
    if asked >= Level::Best && short_of(BEST_NEEDS_MIB) {
        Level::Better
    } else if asked == Level::Reconstructed && short_of(RECONSTRUCTED_NEEDS_MIB) {
        Level::Best
    } else {
        asked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    /// The title's memory: what was written, over what it ships.
    struct Fake(RefCell<BTreeMap<usize, u32>>);

    impl Memory for Fake {
        fn read(&self, rva: usize) -> u32 {
            self.0.borrow().get(&rva).copied().unwrap_or(0xdead_beef)
        }
        fn write(&self, rva: usize, value: u32) {
            self.0.borrow_mut().insert(rva, value);
        }
    }

    /// As shipped, with `row` taken over (none: the title has not run yet).
    fn title(row: Option<usize>) -> Fake {
        let fake = Fake(RefCell::default());
        for q in 0..ROWS {
            for r in &RANGES {
                put(&fake, TABLE + q * ROW + r.at, r.stock[q]);
            }
            fake.write(TABLE + q * ROW + LAYERS, LAYERS_STOCK[q]);
        }
        fake.write(IN_USE, row.unwrap_or(1) as u32);
        if let Some(q) = row {
            for r in &RANGES {
                for &at in r.running {
                    put(&fake, at, r.stock[q]);
                }
            }
        }
        fake
    }

    #[test]
    fn words_of_the_switch() {
        for text in ["", "0", "off", " Normal ", "\"0\""] {
            assert_eq!(Level::parse(text), Some(Level::Normal), "{text:?}");
        }
        for text in ["1", "on", "more", "Better"] {
            assert_eq!(Level::parse(text), Some(Level::Better), "{text:?}");
        }
        for text in ["2", "best"] {
            assert_eq!(Level::parse(text), Some(Level::Best), "{text:?}");
        }
        for text in ["3", "RR", "Ray Reconstruction"] {
            assert_eq!(Level::parse(text), Some(Level::Reconstructed), "{text:?}");
        }
        assert_eq!(Level::parse("4"), None);
        for (number, level) in LEVELS.into_iter().enumerate() {
            assert_eq!(Level::parse(level.name()), Some(level));
            assert_eq!((Level::of_number(number as u8), level as usize), (level, number));
        }
        assert!(LEVELS.windows(2).all(|two| two[0] < two[1]));
        assert_eq!(LEVELS.map(Level::is_whole), [false, false, true, true]);
    }

    #[test]
    fn normal_leaves_the_title_as_it_ships() {
        for row in [None, Some(0), Some(1), Some(2)] {
            let fake = title(row);
            let before = fake.0.borrow().clone();
            assert_eq!(set(&fake, Level::Normal), Outcome::Set { running: row.is_some() });
            assert_eq!(*fake.0.borrow(), before, "{row:?}");
        }
    }

    #[test]
    fn a_level_is_taken_and_given_back() {
        for row in 0..ROWS {
            let fake = title(Some(row));
            let before = fake.0.borrow().clone();
            for level in [Level::Better, Level::Best, Level::Better, Level::Reconstructed, Level::Best] {
                assert_eq!(set(&fake, level), Outcome::Set { running: true });
                assert!(known(&fake));
                // Every row and what runs have the same.
                for q in 0..ROWS {
                    for r in &RANGES {
                        assert!(holds(&fake, TABLE + q * ROW + r.at, r.of(level, q)));
                    }
                    assert_eq!(fake.read(TABLE + q * ROW + LAYERS), layers(level, q));
                }
                assert!(RANGES.iter().all(|r| r.running.iter().all(|&at| holds(&fake, at, r.of(level, row)))));
            }
            assert_eq!(set(&fake, Level::Normal), Outcome::Set { running: true });
            assert_eq!(*fake.0.borrow(), before, "{row}");
        }
    }

    /// Better is what the title does at its quality high, with a bound; so is
    /// best but for the grid.
    #[test]
    fn the_levels_are_the_titles_own_high() {
        const HIGH: usize = 2;
        for level in [Level::Better, Level::Best, Level::Reconstructed] {
            for row in 0..ROWS {
                for r in RANGES.iter().filter(|r| ![0x80, 0xb0].contains(&r.at)) {
                    assert_eq!(r.of(level, row), r.stock[HIGH], "{level:?} {row} {:#x}", r.at);
                }
                // (Low traces no layer: the byte beside that stays as it is.)
                let traced = LAYERS_STOCK[row] != 0;
                assert_eq!(layers(level, row), if traced { LAYERS_STOCK[HIGH] } else { 0 }, "{level:?} {row}");
            }
        }
        assert_eq!([0, 1, 2].map(|row| layers(Level::Normal, row)), LAYERS_STOCK);
        // The opaque surfaces: all of high's points and the rest of them.
        let tier = |range: &[f32], v: f32| (3.0 * ((v - range[0]) / (range[1] - range[0])).clamp(0.0, 1.0)) as u32;
        for v in [0.0, 0.001, 0.1, 0.25, 0.5, 1.0] {
            for level in [Level::Better, Level::Best, Level::Reconstructed] {
                assert_eq!(tier(RANGES[2].of(level, 1), v), 3, "{level:?} {v}");
            }
            assert!(tier(ANGLES[2], v) <= 3 && tier(ANGLES[1], v) <= tier(ANGLES[2], v));
        }
        // For the title the last level is best, to the bound of the rays.
        assert!(RANGES.iter().all(|r| (0..ROWS).all(|row| r.of(Level::Reconstructed, row) == r.of(Level::Best, row))));
        // One byte of the dword, the third.
        assert_eq!((LAYERS_STOCK[HIGH] ^ LAYERS_STOCK[1]).to_le_bytes(), [0, 0, 1, 0]);
    }

    #[test]
    fn before_the_title_runs_only_the_rows_are_written() {
        let fake = title(None);
        assert_eq!(set(&fake, Level::Better), Outcome::Set { running: false });
        assert!(RANGES.iter().flat_map(|r| r.running).all(|&at| fake.read(at) == 0xdead_beef));
        // The title makes its images: it takes the row over.
        for r in &RANGES {
            for &at in r.running {
                for i in 0..r.stock[1].len() {
                    let number = fake.read(TABLE + ROW + r.at + 4 * i);
                    fake.write(at + 4 * i, number);
                }
            }
        }
        assert_eq!(set(&fake, Level::Best), Outcome::Set { running: true });
    }

    #[test]
    fn another_table_is_left_alone() {
        let fake = title(Some(1));
        fake.write(TABLE + ROW + 0x80, 0.7f32.to_bits());
        let before = fake.0.borrow().clone();
        assert!(!known(&fake));
        assert_eq!(set(&fake, Level::Best), Outcome::Unknown);
        assert_eq!(*fake.0.borrow(), before);
        let fake = title(Some(1));
        fake.write(TABLE + ROW + LAYERS, 0x0101);
        assert_eq!(set(&fake, Level::Best), Outcome::Unknown, "other layers traced than known here");
        // Ultra (3) runs on values of its own: they stay.
        let fake = title(Some(1));
        fake.write(IN_USE, 3);
        assert_eq!(set(&fake, Level::Better), Outcome::Set { running: false });
        assert!(holds(&fake, 0x876_e160, &[0.75, 1.0]));
    }

    /// The tier the title's program gives the points of a full cell when its
    /// layer fills the whole grid, by its share.
    fn tier_of_a_full_picture(share: f32) -> u32 {
        // (the share of the grid over what is asked for, held to 1) * the cell's share, in four tiers.
        ((share.min(1.0) * share).min(1.0) * 4.0) as u32
    }

    #[test]
    fn a_window_that_fills_the_picture_is_bounded() {
        let share = |level: Level, layer: usize| RANGES[5].of(level, 1)[layer];
        assert_eq!(tier_of_a_full_picture(share(Level::Normal, 1)).min(3), 3, "no bound in the title");
        assert_eq!(tier_of_a_full_picture(share(Level::Better, 1)), 1, "every second point");
        for layer in [1, 2] {
            assert_eq!(tier_of_a_full_picture(share(Level::Best, layer)), 0, "{layer}: one pixel in four");
        }
        // Mirrors of the pixels' own rays, and water on the half grid.
        assert_eq!([share(Level::Better, 0), share(Level::Best, 0), share(Level::Better, 2)], [1.0; 3], "no bound");
    }

    #[test]
    fn a_small_card_gets_better_for_best() {
        assert_eq!(that_fits(Level::Best, 8_192), Level::Better);
        assert_eq!(that_fits(Level::Best, 10_000), Level::Best);
        assert_eq!(that_fits(Level::Best, 12_282), Level::Best);
        assert_eq!(that_fits(Level::Best, 0), Level::Best, "not known: as asked");
        for (card, level) in [(8_192, Level::Better), (10_000, Level::Best), (12_009, Level::Reconstructed), (0, Level::Reconstructed)] {
            assert_eq!(that_fits(Level::Reconstructed, card), level, "{card}");
        }
        assert_eq!(that_fits(Level::Better, 6_144), Level::Better);
        assert_eq!(that_fits(Level::Normal, 6_144), Level::Normal);
    }

    #[test]
    fn the_glass_entries_lie_beside_the_waters() {
        let water = crate::reflection_full_grid_patches(crate::FULL_GRID_WATER);
        for (row, glass) in WHOLE_GRID_GLASS.iter().enumerate() {
            assert_eq!(glass.rva, TABLE + row * ROW + 0x24);
            assert_eq!(glass.rva + 4, water[row].rva);
            assert_ne!(glass.expect, glass.write);
            for w in water {
                assert!(glass.rva + 4 <= w.rva || w.rva + w.expect.len() <= glass.rva, "{}", w.name);
            }
        }
        // Nor do the numbers a level writes touch the grids.
        assert!(RANGES.iter().all(|r| r.at >= 0x30) && LAYERS >= 0x30);
    }
}
