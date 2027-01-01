//! What the title clears, and whether a card of AMD's can do that the fast way (`XIAOHU_NATIVE_CLEAR_CENSUS=1`, off by itself; `docs/PC_RENDER.md`).
//!
//! We have no such card. But which texture is cleared, to which value and through which view is the title's, and the same with every card; and AMD has
//! said in public what a clear has to be for its cards to note the value beside the picture, where they write every texel else ("RDNA Performance
//! Guide", Clears: "Fast clears are designed to be ~100x faster than normal clears"; the whole image; a colour of 0,0,0,0, 0,0,0,1, 1,1,1,0 or
//! 1,1,1,1; a depth of 0 or 1 with a stencil of 0; all slices of an array of depth at once. And Resources: arrays of targets with levels are not packed
//! at all.) D3D12 itself has one rule more, for every card: the value is the one the texture was made for.
//!
//! So a run with any card says which of the title's clears are slow ones with a Radeon ([`line`], in the block the log has every so often), and with
//! the card's clock running (`XIAOHU_NATIVE_PC_RENDER_TIMES=1`) a Radeon's log says what each kind of them costs there: every kind has a name of its own
//! ([`Seen::name`]), and "clears" alone is then what comes before them, the textures' way into the layouts they are cleared in.
//!
//! It changes nothing the card does but for those timestamps, and without the switch none of it runs. What it says of a Radeon is AMD's rule held
//! against the title's clears, and no measurement.
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, OnceLock, PoisonError};

use super::decode::{pc_format, typeless};
use super::layouts::Range;
use super::targets::Target;
use super::textures::{Tex, UNORDERED};

const SWITCH: &str = "XIAOHU_NATIVE_CLEAR_CENSUS";
/// Kinds of clears it tells apart; what comes after these is counted as one. (The title has some tens.)
const KINDS: usize = 128;
/// So many of them a line names.
const NAMED: usize = 40;

/// `D3D12_CLEAR_FLAG_DEPTH` and `D3D12_CLEAR_FLAG_STENCIL`.
pub(crate) const OF_DEPTH: u32 = 1;
pub(crate) const OF_STENCIL: u32 = 2;

/// Why a clear is none of the fast ones: a bit for each rule it breaks.
/// The value is none of those AMD names.
pub(crate) const VALUE: u8 = 1;
/// It is not the value the texture was made for, or that was made for none (D3D12's rule, for every card).
pub(crate) const NOT_AS_MADE: u8 = 2;
/// Depth with slices, and not all of them at once.
pub(crate) const SLICES: u8 = 4;
/// A target with slices and with levels: such a one is not packed.
pub(crate) const LEVELS_OF_SLICES: u8 = 8;

/// Whether the census runs.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on(SWITCH);
        if on {
            tracing::info!(
                "PC renderer: the clears are counted by what is cleared to which value, and held against AMD's rules for fast clears; with the card's clock \
                 each kind has its own time ({SWITCH}=1)"
            );
        }
        on
    })
}

/// One clear as the rules see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Cleared {
    /// Of the level that is cleared.
    pub(crate) size: [u32; 2],
    /// The format it is cleared in, as the card has it.
    pub(crate) format: u32,
    pub(crate) depth: bool,
    /// A colour's four numbers, as bits. Of depth: the depth's bits, the stencil, and which of the two are cleared ([`OF_DEPTH`], [`OF_STENCIL`]).
    pub(crate) to: [u32; 4],
    /// What the texture was made for being cleared to, in the same form (of depth: the depth's bits and the stencil).
    pub(crate) made_for: Option<[u32; 4]>,
    /// The view shows all levels and all slices of the texture.
    pub(crate) whole: bool,
    /// The texture's levels and slices.
    pub(crate) levels: u32,
    pub(crate) slices: u32,
    /// In how many formats it may be viewed besides its own, whether its own leaves open what its channels hold, and whether shaders may write it.
    /// (AMD: "Avoid using TYPELESS or MUTABLE formats on render targets", and no such use of targets as shaders writing them, which costs the packing
    /// on its cards before 2015 alone. The line names these; they make no clear a slow one here.)
    pub(crate) casts: u32,
    pub(crate) typeless: bool,
    pub(crate) shaders_write: bool,
}

impl Cleared {
    /// Which rules it breaks; 0: it is a fast clear by all of them.
    pub(crate) fn slow(&self) -> u8 {
        let number = f32::from_bits;
        let (value, as_made) = if self.depth {
            let (depth, stencil) = (self.to[2] & OF_DEPTH != 0, self.to[2] & OF_STENCIL != 0);
            let value = depth && ![0.0, 1.0].contains(&number(self.to[0])) || stencil && self.to[1] != 0;
            let as_made = self.made_for.is_some_and(|made| (!depth || number(made[0]) == number(self.to[0])) && (!stencil || made[1] == self.to[1]));
            (value, as_made)
        } else {
            let [r, g, b, a] = self.to.map(number);
            let value = !(r == g && g == b && [0.0, 1.0].contains(&r) && [0.0, 1.0].contains(&a));
            // (As numbers: nought with a sign is nought.)
            (value, self.made_for.is_some_and(|made| made.map(number) == self.to.map(number)))
        };
        let mut why = 0;
        why |= if value { VALUE } else { 0 };
        why |= if as_made { 0 } else { NOT_AS_MADE };
        why |= if self.depth && self.slices > 1 && !self.whole { SLICES } else { 0 };
        why |= if !self.depth && self.slices > 1 && self.levels > 1 { LEVELS_OF_SLICES } else { 0 };
        why
    }

    /// Texels one such clear writes if it is a slow one.
    fn texels(&self) -> u64 {
        u64::from(self.size[0]) * u64::from(self.size[1])
    }

    /// What it is, in words: for the clock and for the line.
    pub(crate) fn says(&self) -> String {
        let number = f32::from_bits;
        let to = if self.depth {
            let depth = if self.to[2] & OF_DEPTH != 0 { format!("depth {}", number(self.to[0])) } else { String::new() };
            let stencil = if self.to[2] & OF_STENCIL != 0 { format!("stencil {}", self.to[1]) } else { String::new() };
            [depth, stencil].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" and ")
        } else {
            self.to.map(|bits| number(bits).to_string()).join(",")
        };
        let part = match (self.whole, self.levels > 1 || self.slices > 1) {
            (false, _) => format!(", a part of {} levels and {} slices", self.levels, self.slices),
            (true, true) => format!(", all {} levels and {} slices", self.levels, self.slices),
            (true, false) => String::new(),
        };
        let why = self.slow();
        let mut rules = Vec::new();
        if why & VALUE != 0 {
            rules.push("the value is none of AMD's".to_owned());
        }
        if why & NOT_AS_MADE != 0 {
            rules.push(match self.made_for {
                None => "made for no value".to_owned(),
                Some(made) if self.depth => format!("made for depth {} and stencil {}", number(made[0]), made[1]),
                Some(made) => format!("made for {}", made.map(|bits| number(bits).to_string()).join(",")),
            });
        }
        if why & SLICES != 0 {
            rules.push("not all slices at once".to_owned());
        }
        if why & LEVELS_OF_SLICES != 0 {
            rules.push("slices with levels are not packed".to_owned());
        }
        let verdict = if why == 0 { "fast".to_owned() } else { format!("SLOW with a Radeon: {}", rules.join("; ")) };
        let mut notes = Vec::new();
        if self.casts != 0 {
            notes.push(format!("viewed in {} formats more", self.casts));
        }
        if self.typeless {
            notes.push("typeless".to_owned());
        }
        if self.shaders_write {
            notes.push("shaders may write it".to_owned());
        }
        let notes = if notes.is_empty() { String::new() } else { format!(" [{}]", notes.join(", ")) };
        format!("clears: {}x{} f{} to {to}{part}, {verdict}{notes}", self.size[0], self.size[1], self.format)
    }
}

/// A clear that was counted: what the clock calls its kind.
pub(crate) struct Seen {
    pub(crate) kind: u64,
    cleared: Cleared,
}

impl Seen {
    pub(crate) fn name(&self) -> String {
        self.cleared.says()
    }
}

/// The clock's number for such a clear. (Draws and dispatches by pass have one of the two highest bits, the kinds with a name of their own are small
/// numbers, and copies told apart have this bit too: `transfer.rs`, `called`.)
fn kind(cleared: &Cleared) -> u64 {
    let mut sum = DefaultHasher::new();
    (3u8, cleared).hash(&mut sum);
    (sum.finish() & !(3u64 << 62)) | 1 << 61
}

#[derive(Default)]
struct Census {
    /// How often each kind came, and how often until the line before.
    kinds: HashMap<Cleared, [u64; 2]>,
    /// Clears of kinds beyond [`KINDS`], likewise.
    others: [u64; 2],
    /// The frame of the line before.
    frame: u32,
}

static CENSUS: OnceLock<Mutex<Census>> = OnceLock::new();

fn census() -> std::sync::MutexGuard<'static, Census> {
    CENSUS.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner)
}

fn count(census: &mut Census, cleared: Cleared) {
    let room = census.kinds.len() < KINDS;
    match census.kinds.get_mut(&cleared) {
        Some(n) => n[0] += 1,
        None if room => drop(census.kinds.insert(cleared, [1, 0])),
        None => census.others[0] += 1,
    }
}

/// What a clear through `view` of `tex` is, with the value in the census's form. It is counted.
fn seen(tex: &Tex, view: &Target, depth: bool, to: [u32; 4]) -> Seen {
    let all = Range::whole(tex);
    let part = view.bound.first().map_or(all, |bound| bound.0);
    let level = part.mips[0].min(31);
    let cleared = Cleared {
        size: [((tex.title.width >> level) as u32).max(1), (tex.title.height >> level).max(1)],
        format: match pc_format(view.format()) {
            0 => tex.format,
            format => format,
        },
        depth,
        to,
        made_for: tex.made_for(view.object()),
        whole: part.mips == all.mips && part.slices == all.slices,
        levels: all.mips[1],
        slices: all.slices[1],
        casts: tex.casts.len() as u32,
        // (Depth is typeless with every title: shaders read it as a colour.)
        typeless: !depth && typeless(tex.format),
        shaders_write: tex.flags & UNORDERED != 0,
    };
    count(&mut census(), cleared);
    Seen { kind: kind(&cleared), cleared }
}

/// A target is cleared to the colour `to` through `view`.
pub(crate) fn colour(tex: &Tex, view: &Target, to: [f32; 4]) -> Seen {
    seen(tex, view, false, to.map(f32::to_bits))
}

/// Depth, a stencil or both (`what`: [`OF_DEPTH`], [`OF_STENCIL`]) are cleared through `view`.
pub(crate) fn depth(tex: &Tex, view: &Target, what: u32, depth: f32, stencil: u8) -> Seen {
    seen(tex, view, true, [depth.to_bits(), stencil.into(), what, 0])
}

/// What came since the line before, over `frames` frames: each kind with how often it came (`kinds`), and the clears of kinds beyond those.
fn written(kinds: &[(Cleared, u64)], others: u64, frames: u64) -> String {
    let frames = frames.max(1) as f64;
    let mut kinds: Vec<&(Cleared, u64)> = kinds.iter().filter(|kind| kind.1 != 0).collect();
    // (The slow ones first, those that write most before the others.)
    kinds.sort_by_key(|(cleared, n)| (cleared.slow() == 0, std::cmp::Reverse(cleared.texels() * *n), cleared.size, cleared.format, cleared.to));
    let all: u64 = kinds.iter().map(|kind| kind.1).sum::<u64>() + others;
    let slow: Vec<_> = kinds.iter().filter(|(cleared, _)| cleared.slow() != 0).collect();
    let (slow_n, texels) = slow.iter().fold((0u64, 0u64), |(n, texels), (cleared, times)| (n + *times, texels + cleared.texels() * *times));
    let named: Vec<String> = kinds.iter().take(NAMED).map(|(cleared, n)| format!("{:.2} a frame {}", *n as f64 / frames, cleared.says())).collect();
    let more = kinds.len().saturating_sub(NAMED);
    let more = if more != 0 || others != 0 { format!("; {more} kinds more, and {others} clears of kinds beyond {KINDS}") } else { String::new() };
    format!(
        "; clear census ({SWITCH}=1): {:.1} clears a frame, {:.1} of them slow with a Radeon by AMD's rules, which write {:.2} million texels a frame: {}{more}",
        all as f64 / frames,
        slow_n as f64 / frames,
        texels as f64 / frames / 1e6,
        if named.is_empty() { "none".to_owned() } else { named.join(" | ") }
    )
}

/// For the log's block: what was cleared since the block before. Nothing without the switch.
pub(crate) fn line() -> String {
    if !on() {
        return String::new();
    }
    let now = super::frame_now();
    let mut census = census();
    let frames = u64::from(now.saturating_sub(census.frame));
    census.frame = now;
    let kinds: Vec<(Cleared, u64)> = census.kinds.iter().map(|(cleared, n)| (*cleared, n[0] - n[1])).collect();
    let others = census.others[0] - census.others[1];
    census.kinds.values_mut().for_each(|n| n[1] = n[0]);
    census.others[1] = census.others[0];
    drop(census);
    written(&kinds, others, frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(numbers: [f32; 4]) -> [u32; 4] {
        numbers.map(f32::to_bits)
    }

    /// A target of the frame's size, cleared to what it was made for.
    fn target(to: [f32; 4]) -> Cleared {
        Cleared { size: [2560, 1440], format: 10, depth: false, to: bits(to), made_for: Some(bits(to)), whole: true, levels: 1, slices: 1, casts: 0, typeless: false, shaders_write: false }
    }

    /// Depth of a shadow map with `slices`, cleared to what it was made for.
    fn shadow(depth: f32, stencil: u32, what: u32, slices: u32, whole: bool) -> Cleared {
        let made = Some([depth.to_bits(), stencil, 0, 0]);
        Cleared { size: [2048, 2048], format: 40, depth: true, to: [depth.to_bits(), stencil, what, 0], made_for: made, whole, levels: 1, slices, casts: 0, typeless: false, shaders_write: false }
    }

    /// AMD's four colours are fast, and no other.
    #[test]
    fn only_amds_four_colours_are_fast() {
        for fast in [[0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 0.0], [1.0, 1.0, 1.0, 1.0], [-0.0, 0.0, 0.0, 0.0]] {
            assert_eq!(target(fast).slow(), 0, "{fast:?}");
        }
        for slow in [[0.5, 0.5, 1.0, 0.0], [1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0], [0.0, 0.0, 0.0, 0.5], [2.0, 2.0, 2.0, 1.0], [f32::MAX; 4]] {
            assert_eq!(target(slow).slow(), VALUE, "{slow:?}");
        }
    }

    /// The value is the one the texture was made for: else the clear is slow with every card, whatever the value.
    #[test]
    fn a_clear_to_another_value_than_it_was_made_for_is_slow() {
        let black = target([0.0; 4]);
        assert_eq!(Cleared { made_for: None, ..black }.slow(), NOT_AS_MADE);
        assert_eq!(Cleared { made_for: Some(bits([1.0; 4])), ..black }.slow(), NOT_AS_MADE);
        // (Nought with a sign is the same number.)
        assert_eq!(Cleared { made_for: Some(bits([-0.0; 4])), ..black }.slow(), 0);
        assert_eq!(Cleared { made_for: Some(bits([0.25; 4])), ..target([0.5; 4]) }.slow(), VALUE | NOT_AS_MADE);
        // Of depth only what is cleared counts.
        let depth = shadow(1.0, 0, OF_DEPTH, 1, true);
        assert_eq!(Cleared { made_for: Some([1f32.to_bits(), 7, 0, 0]), ..depth }.slow(), 0);
        assert_eq!(Cleared { made_for: Some([0f32.to_bits(), 0, 0, 0]), ..depth }.slow(), NOT_AS_MADE);
        assert_eq!(Cleared { made_for: Some([1f32.to_bits(), 7, 0, 0]), ..shadow(1.0, 0, OF_DEPTH | OF_STENCIL, 1, true) }.slow(), NOT_AS_MADE);
    }

    /// Depth: nought or one, a stencil of nought, and all slices at once.
    #[test]
    fn depth_is_fast_at_nought_or_one_with_all_slices() {
        assert_eq!(shadow(0.0, 0, OF_DEPTH | OF_STENCIL, 1, true).slow(), 0);
        assert_eq!(shadow(1.0, 0, OF_DEPTH, 4, true).slow(), 0);
        assert_eq!(shadow(0.5, 0, OF_DEPTH, 1, true).slow(), VALUE);
        assert_eq!(shadow(1.0, 128, OF_DEPTH | OF_STENCIL, 1, true).slow(), VALUE);
        // (A stencil that is not cleared is not asked after, nor a depth.)
        assert_eq!(shadow(1.0, 128, OF_DEPTH, 1, true).slow(), 0);
        assert_eq!(shadow(0.5, 0, OF_STENCIL, 1, true).slow(), 0);
        assert_eq!(shadow(1.0, 0, OF_DEPTH, 4, false).slow(), SLICES);
        // A part of one with levels and no slices is a whole image.
        assert_eq!(Cleared { levels: 5, ..shadow(1.0, 0, OF_DEPTH, 1, false) }.slow(), 0);
    }

    /// Slices with levels are not packed; slices alone are, and so are levels alone.
    #[test]
    fn a_target_with_slices_and_levels_is_slow() {
        let black = target([0.0; 4]);
        assert_eq!(Cleared { levels: 6, slices: 6, ..black }.slow(), LEVELS_OF_SLICES);
        assert_eq!(Cleared { levels: 1, slices: 6, whole: false, ..black }.slow(), 0);
        assert_eq!(Cleared { levels: 6, slices: 1, whole: false, ..black }.slow(), 0);
    }

    /// What can be viewed otherwise or written by shaders is named and makes no clear a slow one.
    #[test]
    fn notes_are_no_verdict() {
        let noted = Cleared { casts: 4, typeless: true, shaders_write: true, ..target([0.0; 4]) };
        assert_eq!(noted.slow(), 0);
        assert_eq!(noted.says(), "clears: 2560x1440 f10 to 0,0,0,0, fast [viewed in 4 formats more, typeless, shaders may write it]");
    }

    #[test]
    fn it_says_what_and_why() {
        assert_eq!(target([0.0, 0.0, 0.0, 1.0]).says(), "clears: 2560x1440 f10 to 0,0,0,1, fast");
        assert_eq!(
            Cleared { made_for: None, ..target([0.5, 0.5, 1.0, 0.0]) }.says(),
            "clears: 2560x1440 f10 to 0.5,0.5,1,0, SLOW with a Radeon: the value is none of AMD's; made for no value"
        );
        assert_eq!(
            shadow(1.0, 0, OF_DEPTH, 4, false).says(),
            "clears: 2048x2048 f40 to depth 1, a part of 1 levels and 4 slices, SLOW with a Radeon: not all slices at once"
        );
        assert_eq!(
            Cleared { made_for: Some([0f32.to_bits(), 0, 0, 0]), ..shadow(1.0, 0, OF_DEPTH | OF_STENCIL, 1, true) }.says(),
            "clears: 2048x2048 f40 to depth 1 and stencil 0, SLOW with a Radeon: made for depth 0 and stencil 0"
        );
    }

    /// Each kind has a number of its own for the clock, none of them one of the kinds with a fixed name or of those by pass.
    #[test]
    fn kinds_are_told_apart() {
        let (black, white) = (target([0.0; 4]), target([1.0; 4]));
        assert_ne!(kind(&black), kind(&white));
        assert_eq!(kind(&black), kind(&target([0.0; 4])));
        for k in [kind(&black), kind(&white), kind(&shadow(1.0, 0, OF_DEPTH, 1, true))] {
            assert_eq!(k >> 61, 1, "{k:x}");
        }
    }

    /// The census counts by kind, and what is beyond its room as one.
    #[test]
    fn it_counts_by_kind() {
        let mut census = Census::default();
        (0..3).for_each(|_| count(&mut census, target([0.0; 4])));
        count(&mut census, target([1.0; 4]));
        assert_eq!((census.kinds[&target([0.0; 4])], census.kinds[&target([1.0; 4])], census.others), ([3, 0], [1, 0], [0, 0]));
        for width in 0..KINDS as u32 + 5 {
            count(&mut census, Cleared { size: [width + 1, 1], ..target([0.0; 4]) });
        }
        assert_eq!((census.kinds.len(), census.others[0]), (KINDS, 7));
        // (One that is known is counted though there is no room for new ones.)
        count(&mut census, target([0.0; 4]));
        assert_eq!(census.kinds[&target([0.0; 4])][0], 4);
    }

    /// The line: the slow ones first, by what they write, and the sums by the frame.
    #[test]
    fn the_line_names_the_slow_ones_first() {
        let kinds = [
            (target([0.0; 4]), 600),
            (Cleared { size: [1280, 720], ..target([0.5; 4]) }, 100),
            (target([0.5, 0.5, 1.0, 0.0]), 100),
            (target([1.0; 4]), 0),
        ];
        let line = written(&kinds, 0, 100);
        assert!(line.starts_with("; clear census (XIAOHU_NATIVE_CLEAR_CENSUS=1): 8.0 clears a frame, 2.0 of them slow with a Radeon by AMD's rules, which write 4.61 million texels a frame: "), "{line}");
        let at = |what: &str| line.find(what).unwrap_or_else(|| panic!("{what} is not in {line}"));
        assert!(at("1.00 a frame clears: 2560x1440 f10 to 0.5,0.5,1,0, SLOW") < at("1.00 a frame clears: 1280x720 f10 to 0.5,0.5,0.5,0.5, SLOW"), "{line}");
        assert!(at("1.00 a frame clears: 1280x720") < at("6.00 a frame clears: 2560x1440 f10 to 0,0,0,0, fast"), "{line}");
        // What did not come since the line before is not named.
        assert!(!line.contains("to 1,1,1,1"), "{line}");
        assert_eq!(written(&[], 0, 0), "; clear census (XIAOHU_NATIVE_CLEAR_CENSUS=1): 0.0 clears a frame, 0.0 of them slow with a Radeon by AMD's rules, which write 0.00 million texels a frame: none");
        assert!(written(&kinds, 9, 100).ends_with("; 0 kinds more, and 9 clears of kinds beyond 128"));
    }
}
