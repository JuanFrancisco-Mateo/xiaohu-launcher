//! The engine's samplers (`docs/PC_RENDER.md`, "The device").
//!
//! It describes one in the console's words, which name the fields of the card there, and has 16 bytes for it, into which a description of the PC's
//! does not fit. So what is written there is a number: which one of those made so far it is.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use xiaohu_native_game::settings::{MIP_AUTO, MIP_AUTO_SOFT, MIP_NONE};
use windows::Win32::Graphics::Direct3D12::*;

use super::records::Numbers;
use super::textures::as_desc;

const TAG: u32 = u32::from_le_bytes(*b"smPC");
/// Room for as many as differ. (The engine has 128 at a time.)
const ROOM: usize = 4096;

/// A sampler's record: ours, the number of what it is, the number of what it is without what the engine adds for its upscaler plus one when that goes by
/// the size that is drawn ([`follows`]), and the number of its engine-own origin plus one when live parts may rewrite it ([`Self::has_parts`]).
pub(super) type Record = [u32; 4];
/// `D3D12_SAMPLER_DESC` as words.
pub(super) type Desc = [u32; 13];
/// Which live parts work just now, a bit for each ([`Samplers::live`]).
pub(super) const CAP: u8 = 1;
pub(super) const CALM: u8 = 2;
pub(super) const SEEN: u8 = 4;
/// The engine's un-sharpened `D3D12_SAMPLER_DESC` words plus the bits of its upscaler bias word (`described[12]`).
type Origin = [u32; 14];

pub(super) struct Samplers {
    numbers: Numbers<Desc>,
    /// Engine-own origins when live parts (`ANISO_CAP`, `CALM_MIP` or `ANISO_SEEN`) are in place; `None` otherwise so default runs allocate nothing.
    origins: Option<Numbers<Origin>>,
    /// Texels an anisotropic sampler takes at least, and whether those that only mix two levels become such ones.
    finer: (u32, bool),
    /// What the player wants added to the level they read, in place of what the engine adds for its upscaler. `None`: the engine's own.
    bias: fn() -> Option<f32>,
    /// Whether they can be made anew for another size that is drawn ([`Self::again`]).
    follows: bool,
    /// How many levels less fine than the engine wants the textures are read for its upscaler ([`calmer`]).
    calm: fn() -> f32,
    /// Live cap on anisotropic filtering while `ANISO_CAP` works (`None`: part not in place; `Some(0)`: engine's own without forced sharpening).
    aniso_cap: Option<u32>,
    /// Live mip softening while `CALM_MIP` works (`0.0`: part not in place).
    calm_mip: f32,
    /// Only what reads surfaces has the many samples while `ANISO_SEEN` works (`None`: part not in place).
    seen: Option<Seen>,
}

/// What the part `ANISO_SEEN` goes by.
pub(super) struct Seen {
    /// Whether the engine marks the samplers of its materials in this run: only for an upscaler ([`for_its_upscaler`]).
    marks: bool,
    /// Places whose samplers are the title's own whatever they are (`XIAOHU_NATIVE_ANISO_SEEN_BUT`).
    but: Vec<u32>,
}

impl Samplers {
    pub(super) fn new() -> Samplers {
        let aniso_cap = aniso_cap_wanted();
        let calm_mip = calm_mip_wanted();
        let seen = aniso_seen_wanted();
        let origins = (aniso_cap.is_some() || calm_mip > 0.0 || seen.is_some()).then(|| Numbers::new(ROOM));
        Samplers { numbers: Numbers::new(ROOM), origins, finer: finer(), bias, follows: follows(), calm, aniso_cap, calm_mip, seen }
    }

    /// With `ANISO_SEEN` in place, for the tests of the heaps.
    #[cfg(test)]
    pub(super) fn for_a_turn() -> Samplers {
        let seen = Some(Seen { marks: true, but: Vec::new() });
        Samplers { numbers: Numbers::new(8), origins: Some(Numbers::new(8)), finer: (16, true), bias: || None, follows: false, calm: || 0.0, aniso_cap: None, calm_mip: 0.0, seen }
    }

    /// What the engine keeps for the sampler it describes. `None`: there is no room for another one.
    pub(super) fn record(&self, described: &[u32; 27]) -> Option<Record> {
        let raw = plain(described);
        let d = sharpened(raw, self.finer);
        let second = f32::from_bits(described[12]);
        let (made, goes) = match (self.bias)() {
            Some(bias) => (moved(d, bias), false),
            None => (for_its_upscaler(d, calmer(second, (self.calm)())), self.follows && second.is_finite() && second != 0.0),
        };
        let made = self.numbers.number(&words(&made))?;
        // (Without room for that one it stays as the engine made it.)
        let without = if goes { self.numbers.number(&words(&d)).map_or(0, |n| u32::from(n) + 1) } else { 0 };
        let origin = if let Some(origins) = &self.origins {
            let mut o = [0u32; 14];
            o[..13].copy_from_slice(&words(&raw));
            o[13] = described[12];
            origins.number(&o).map_or(0, |n| u32::from(n) + 1)
        } else {
            0
        };
        Some([TAG, made.into(), without, origin])
    }

    /// Whether any of them can be another when the size changes.
    pub(super) fn follows(&self) -> bool {
        self.follows
    }

    /// Whether live parts (`ANISO_CAP`, `CALM_MIP`, `ANISO_SEEN`) may rewrite samplers on turn boundaries.
    pub(super) fn has_parts(&self) -> bool {
        self.origins.is_some()
    }

    /// Whether samplers need to be tracked by slot for live updates (either size changes or live parts).
    pub(super) fn has_live(&self) -> bool {
        self.follows || self.has_parts()
    }

    /// What a record's sampler is while `part` of the output's width is drawn. `None`: the same at every size.
    pub(super) fn again(&self, r: &Record, part: f32) -> Option<Desc> {
        let without = r[2].checked_sub(1).filter(|_| r[0] == TAG)?;
        let d: D3D12_SAMPLER_DESC = as_desc(self.numbers.at(without as usize)?);
        Some(words(&for_its_upscaler(d, calmer(second_at(part), (self.calm)()))))
    }

    /// What the engine described for a record, and its second number. (Only where live parts are in place.)
    fn origin(&self, r: &Record) -> Option<(D3D12_SAMPLER_DESC, f32)> {
        let o = self.origins.as_ref()?.at(r[3].checked_sub(1).filter(|_| r[0] == TAG)? as usize)?;
        Some((as_desc::<_, 13>(o[..13].try_into().ok()?), f32::from_bits(o[13])))
    }

    /// For the log: what the sampler in place `slot` is, and whether it keeps the many samples. `None`: `ANISO_SEEN` is not in place.
    pub(super) fn says(&self, slot: u32, r: &Record) -> Option<String> {
        let seen = self.seen.as_ref()?;
        let (d, second) = self.origin(r)?;
        let keeps = match (sharpened(d, self.finer).MaxAnisotropy > d.MaxAnisotropy, seen.keeps(slot, &d, second)) {
            (false, _) => "never had more",
            (true, true) => "keeps them",
            (true, false) => "goes back",
        };
        Some(format!(
            "sampler {slot}: filter {:#x}, edges {} {} {}, {} samples, levels {} to {} and {:+.2}, second number {second:.3}: {keeps}",
            d.Filter.0, d.AddressU.0, d.AddressV.0, d.AddressW.0, d.MaxAnisotropy, d.MinLOD, d.MaxLOD, d.MipLODBias
        ))
    }

    /// What a record's sampler is in place `slot` for live `part` (if size changed) while the parts of `on` work ([`CAP`], [`CALM`], [`SEEN`]).
    /// `None`: this record has no live rewrite for the given state.
    pub(super) fn live(&self, slot: u32, r: &Record, part: Option<f32>, on: u8) -> Option<Desc> {
        if r[0] != TAG {
            return None;
        }
        if let Some((raw, second)) = self.origin(r) {
            let back = on & SEEN != 0 && self.seen.as_ref().is_some_and(|seen| !seen.keeps(slot, &raw, second));
            let finer = if back { (0, false) } else { self.finer };
            let d = match self.aniso_cap {
                Some(cap) if on & CAP != 0 => capped(raw, cap, finer),
                _ => sharpened(raw, finer),
            };
            let eff_second = if self.follows && second.is_finite() && second != 0.0 { part.map_or(second, second_at) } else { second };
            let base_calm = (self.calm)();
            let eff_calm = if on & CALM != 0 && self.calm_mip > 0.0 { base_calm.max(self.calm_mip) } else { base_calm };
            let out = match (self.bias)() {
                Some(bias) => moved(d, bias),
                None => for_its_upscaler(d, calmer(eff_second, eff_calm)),
            };
            return Some(words(&out));
        }
        part.and_then(|p| self.again(r, p))
    }

    /// What a record says.
    pub(super) fn read(&self, r: &Record) -> Option<&Desc> {
        (r[0] == TAG).then(|| self.numbers.at(r[1] as usize)).flatten()
    }
}

fn words(d: &D3D12_SAMPLER_DESC) -> Desc {
    // SAFETY: 52 bytes of numbers.
    unsafe { (&raw const *d).cast::<Desc>().read() }
}

/// `XIAOHU_NATIVE_LIVE_MIP_BIAS=1`: the textures' levels go with the size that is drawn when the player changes it. The engine makes its samplers once, as it
/// starts; without this those for DLSS at two thirds stay at native size too, where they are a level and a half too fine and shimmer.
fn follows() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_LIVE_MIP_BIAS"))
}

/// The engine's second number ([`for_its_upscaler`]) as it would be after a start with `part` of the output's width drawn.
fn second_at(part: f32) -> f32 {
    if part > 0.0 && part < 0.999 { part.log2() - 1.0 } else { 0.0 }
}

/// `XIAOHU_NATIVE_CALM_TEXTURES=1` (half a level) or `=<0 to 1>`: with an upscaler the textures are read so much less fine than the engine wants it, against
/// waves and glitter on asphalt, cloth, leaves and fences while the camera moves. NVIDIA's guide for DLSS (3.5) allows for it: from `log2(drawn / output) - 1`,
/// which is the engine's, up to `log2(drawn / output)`. Not with rays: what lights that which a ray hits takes glass for solid where the level is too coarse
/// ([`for_its_upscaler`]).
fn calm() -> f32 {
    static SAID: OnceLock<f32> = OnceLock::new();
    *SAID.get_or_init(|| {
        const NAME: &str = "XIAOHU_NATIVE_CALM_TEXTURES";
        let wanted = std::env::var(NAME).map_or(0.0, |v| calm_of(&v));
        if wanted == 0.0 {
            return 0.0;
        }
        if super::light::wanted() {
            tracing::info!("PC renderer: {NAME} is not used with ray tracing: windows would be solid to the rays");
            return 0.0;
        }
        tracing::info!("PC renderer: textures are read {wanted:.2} of a level less fine than the engine wants it for an upscaler ({NAME})");
        wanted
    })
}

fn calm_of(said: &str) -> f32 {
    match said.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => 0.5,
        number => number.parse::<f32>().ok().filter(|n| n.is_finite()).map_or(0.0, |n| n.clamp(0.0, 1.0)),
    }
}

/// The engine's second number, `calm` levels less fine, and never coarser than without an upscaler.
fn calmer(second: f32, calm: f32) -> f32 {
    if calm > 0.0 && second < 0.0 && second.is_finite() { (second + calm).min(0.0) } else { second }
}

/// `XIAOHU_NATIVE_ANISO`: 16 texels unless it says otherwise (0: as the engine wants it, which is one). `XIAOHU_NATIVE_ANISO_ALL=0`: only for the samplers that ask for
/// several themselves. (The engine has the writing on trucks and the like read by others: seen from the side it was a smear with 16 texels, too.)
fn finer() -> (u32, bool) {
    static SAID: OnceLock<(u32, bool)> = OnceLock::new();
    *SAID.get_or_init(|| {
        let var = |name| std::env::var(name).ok();
        let texels = var("XIAOHU_NATIVE_ANISO").and_then(|v| v.trim().parse::<u32>().ok()).map_or(16, |n| n.min(16));
        (texels, var("XIAOHU_NATIVE_ANISO_ALL").is_none_or(|v| v.trim() != "0"))
    })
}

/// What the player wants added to the level of every sampler of surfaces, the bits of it ([`xiaohu_native_game::settings::Target::MipBias`]).
static BIAS: AtomicU32 = AtomicU32::new(0);

/// Counts for the samplers the engine makes from then on, which it does as it starts.
pub(crate) fn set_bias(bias: Option<f64>) {
    BIAS.store((bias.unwrap_or(0.0) as f32).to_bits(), Relaxed);
}

fn bias() -> Option<f32> {
    let wanted = f32::from_bits(BIAS.load(Relaxed));
    if wanted == 0.0 {
        return None;
    }
    let part = super::upscaler::part();
    let added = added(wanted, part);
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| tracing::info!("PC renderer: {added:+.3} is added to the level of textures (part of the output that is drawn: {part:?})"));
    Some(added)
}

/// `part`: how much of the output's width is drawn for an upscaler of ours. The scene has fewer pixels than the screen then, and textures would be read
/// a level too coarse for it; NVIDIA's guide for DLSS wants one level more on top.
fn added(wanted: f32, part: Option<f32>) -> f32 {
    let coarser = part.filter(|&p| p > 0.0).map(f32::log2);
    match f64::from(wanted) {
        MIP_AUTO => coarser.map_or(0.0, |c| c - 1.0),
        MIP_AUTO_SOFT => coarser.unwrap_or(0.0),
        MIP_NONE => 0.0,
        _ => wanted,
    }
}

/// The engine has a second number to add to a sampler's level (`second`, word 12): `log2(drawn / output) - 1` for those of its materials while an
/// upscaler makes the picture larger, 0 for all others. It asks for more than sharpness: the program that lights what a ray hits takes glass for
/// solid where its texture says so, and a level too coarse knows of no clear glass at all, so that no daylight came through a window.
/// The console's card has it in steps from -2 to 31/16.
fn for_its_upscaler(mut d: D3D12_SAMPLER_DESC, second: f32) -> D3D12_SAMPLER_DESC {
    if second.is_finite() && second != 0.0 {
        d.MipLODBias = (d.MipLODBias + second.clamp(-2.0, 31.0 / 16.0)).clamp(D3D12_MIP_LOD_BIAS_MIN, D3D12_MIP_LOD_BIAS_MAX);
    }
    d
}

/// With `bias` added to the level it reads. (Not where a sampler compares, or takes the least or greatest, or reads one level alone, or mixes no texels:
/// those are for calculations. From Xiaohu Native's `mip_bias.rs`, GPL-3.0-or-later.)
fn moved(mut d: D3D12_SAMPLER_DESC, bias: f32) -> D3D12_SAMPLER_DESC {
    let filter = d.Filter.0;
    let looks = filter >> 7 == 0 && d.ComparisonFunc.0 <= 1 && d.MinLOD < d.MaxLOD && filter & 0x54 != 0;
    if bias != 0.0 && looks {
        d.MipLODBias = (d.MipLODBias + bias).clamp(D3D12_MIP_LOD_BIAS_MIN, D3D12_MIP_LOD_BIAS_MAX);
    }
    d
}

/// The engine's description as the PC has it. Its words: flags; how it mixes texels when it magnifies and when it shrinks (0 not, 1 four of them,
/// 2 and 3 the same with several samples), levels (0: there is only the first, 1 not, 2 two of them) and depth; what it makes of the texels (0 their mix,
/// 1 the least, 2 the greatest); how it goes on past the edges, three words; the least and the greatest level and what is added to it (decimals);
/// another such ([`for_its_upscaler`]); samples; two words on those; the comparison; the colour past the edges, four words; the rest is the console's.
fn plain(w: &[u32; 27]) -> D3D12_SAMPLER_DESC {
    const COMPARES: std::ops::RangeInclusive<u32> = 2..=7;
    let number = |i: usize| f32::from_bits(w[i]);
    let mixes = |f: u32| u32::from(f == 1 || f == 3);
    let several = w[1] >= 2 || w[2] >= 2;
    // (There the instruction says that it compares, and the sampler only how. Here a sampler that compares is another one.)
    let makes = match w[5] {
        1 => 2,
        2 => 3,
        _ => u32::from(COMPARES.contains(&w[16])),
    };
    let filter = if several { 0x55 } else { mixes(w[2]) << 4 | mixes(w[1]) << 2 | u32::from(w[3] == 2) };
    let past = |i: usize| D3D12_TEXTURE_ADDRESS_MODE(w[i] as i32);
    D3D12_SAMPLER_DESC {
        Filter: D3D12_FILTER((makes << 7 | filter) as i32),
        AddressU: past(6),
        AddressV: past(7),
        AddressW: past(8),
        MipLODBias: number(11),
        MaxAnisotropy: if several { w[13].clamp(1, 16) } else { 1 },
        ComparisonFunc: D3D12_COMPARISON_FUNC(w[16].max(1) as i32),
        BorderColor: [17, 18, 19, 20].map(number),
        MinLOD: number(9),
        MaxLOD: number(if w[3] == 0 { 9 } else { 10 }),
    }
}

/// `XIAOHU_NATIVE_ANISO_CAP=1` (part `aniso_cap`, off by default): caps anisotropic filtering on dynamic samplers at `XIAOHU_NATIVE_ANISO_CAP_MAX`
/// (default 4; 0 restores the engine's own un-sharpened samplers; 1 drops anisotropic filtering to trilinear). Takes turns live in one run.
fn aniso_cap_wanted() -> Option<u32> {
    if !crate::engine::parts::ANISO_CAP.wanted() {
        return None;
    }
    let cap = aniso_cap_of(std::env::var("XIAOHU_NATIVE_ANISO_CAP_MAX").ok().as_deref());
    let desc = match cap {
        0 => "dynamic samplers keep the engine's own filtering without forced anisotropy".to_owned(),
        1 => "dynamic samplers drop anisotropic filtering to trilinear".to_owned(),
        n => format!("dynamic samplers cap anisotropic filtering at {n}x (XIAOHU_NATIVE_ANISO_CAP_MAX)"),
    };
    crate::engine::parts::ANISO_CAP.is_there(&desc);
    Some(cap)
}

fn aniso_cap_of(said: Option<&str>) -> u32 {
    said.and_then(|s| s.trim().parse::<u32>().ok()).map_or(4, |n| n.min(16))
}

/// `XIAOHU_NATIVE_ANISO_SEEN=1` (part `aniso_seen`, off by default): only samplers that read surfaces get the samples of `XIAOHU_NATIVE_ANISO`
/// ([`Seen::keeps`]), all others are what the title asks for. `XIAOHU_NATIVE_ANISO_SEEN_BUT=<number>[,...]`, for measuring: so are those in these places.
fn aniso_seen_wanted() -> Option<Seen> {
    if !crate::engine::parts::ANISO_SEEN.wanted() {
        return None;
    }
    let marks = super::upscaler::part().is_some_and(|p| p < 0.999);
    let but = places_of(&std::env::var("XIAOHU_NATIVE_ANISO_SEEN_BUT").unwrap_or_default());
    crate::engine::parts::ANISO_SEEN.is_there(&format!(
        "only samplers of surfaces take many samples; the engine {} those of its materials in this run; as the title asks in places {but:?} too (XIAOHU_NATIVE_ANISO_SEEN_BUT)",
        if marks { "marks" } else { "does not mark" }
    ));
    Some(Seen { marks, but })
}

fn places_of(said: &str) -> Vec<u32> {
    said.split(',').filter_map(|n| n.trim().parse().ok()).collect()
}

impl Seen {
    /// Whether the sampler in place `slot` reads what a player sees at a slant, as far as it says so itself. (Who uses it cannot be told where it is written: the
    /// title's programs name its samplers by number, the same ones in draws and in what lights the hits of rays. All else in compute names the level it
    /// reads, and that takes one sample whatever the sampler says.) In doubt it does: nobody is to see the difference.
    fn keeps(&self, slot: u32, d: &D3D12_SAMPLER_DESC, second: f32) -> bool {
        let edges = [d.AddressU, d.AddressV];
        if self.but.contains(&slot) {
            return false;
        }
        // The title wants several samples itself, or marks it as one of its materials' (decals and writing past whose edges there is nothing are among those).
        if d.Filter.0 & 0x40 != 0 || second.is_finite() && second != 0.0 {
            return true;
        }
        // A colour past the edges is a map's, and with less than a level to go through there is nothing a slant could blur.
        if edges.contains(&D3D12_TEXTURE_ADDRESS_MODE_BORDER) || d.MaxLOD - d.MinLOD < 1.0 {
            return false;
        }
        // Tables and atlases end at their edges; what repeats in one direction at least is a surface. (Without marks nothing tells a decal from a table.)
        !self.marks || edges.iter().any(|e| [D3D12_TEXTURE_ADDRESS_MODE_WRAP, D3D12_TEXTURE_ADDRESS_MODE_MIRROR].contains(e))
    }
}

/// `XIAOHU_NATIVE_CALM_MIP=1` (part `calm_mip`, off by default): softens the engine's upscaler mip bias by `XIAOHU_NATIVE_CALM_MIP_BY` (default 0.5,
/// clamped to 0.0..=1.0), also when ray tracing is on, so its GPU cost and visual effect can be measured in turns in one run.
fn calm_mip_wanted() -> f32 {
    if !crate::engine::parts::CALM_MIP.wanted() {
        return 0.0;
    }
    let by = calm_mip_of(std::env::var("XIAOHU_NATIVE_CALM_MIP_BY").ok().as_deref());
    if by > 0.0 {
        crate::engine::parts::CALM_MIP.is_there(&format!("material textures are read {by:.2} of a level less fine with an upscaler (XIAOHU_NATIVE_CALM_MIP_BY)"));
    }
    by
}

fn calm_mip_of(said: Option<&str>) -> f32 {
    said.and_then(|s| s.trim().parse::<f32>().ok()).filter(|n| n.is_finite()).map_or(0.5, |n| n.clamp(0.0, 1.0))
}

/// Applies the live anisotropy cap monotonically on top of `sharpened(raw, finer)`: never raises anisotropy above baseline.
/// `cap == 0`: keeps the engine's own un-sharpened `raw`. `cap == 1`: downgrades anisotropic filtering to trilinear. `cap >= 2`: caps `MaxAnisotropy`.
fn capped(raw: D3D12_SAMPLER_DESC, cap: u32, finer: (u32, bool)) -> D3D12_SAMPLER_DESC {
    if cap == 0 {
        return raw;
    }
    let mut d = sharpened(raw, finer);
    let filter = d.Filter.0;
    let looks = filter >> 7 == 0 && d.ComparisonFunc.0 <= 1 && d.MinLOD < d.MaxLOD;
    if looks && filter & 0x40 != 0 {
        if cap == 1 {
            d.Filter = D3D12_FILTER_MIN_MAG_MIP_LINEAR;
            d.MaxAnisotropy = 1;
        } else {
            d.MaxAnisotropy = d.MaxAnisotropy.min(cap.min(16));
        }
    }
    d
}

/// The picture setting of every game on the PC: surfaces seen at a slant are read with up to `texels` samples. (Not where a sampler compares, or takes
/// the least or greatest, or reads one level alone: those are for calculations.)
fn sharpened(mut d: D3D12_SAMPLER_DESC, (texels, all): (u32, bool)) -> D3D12_SAMPLER_DESC {
    let filter = d.Filter.0;
    let looks = filter >> 7 == 0 && d.ComparisonFunc.0 <= 1 && d.MinLOD < d.MaxLOD;
    let (several, two_levels) = (filter & 0x40 != 0, filter & 0x15 == 0x15);
    if texels >= 2 && looks && (several || two_levels && all) {
        d.Filter = D3D12_FILTER_ANISOTROPIC;
        d.MaxAnisotropy = d.MaxAnisotropy.max(texels).min(16);
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn described(filters: [u32; 3], makes: u32, compares: u32) -> [u32; 27] {
        let mut w = [0; 27];
        w[1..4].copy_from_slice(&filters);
        (w[5], w[16]) = (makes, compares);
        w[6..9].copy_from_slice(&[1, 2, 3]);
        (w[9], w[10], w[11], w[13]) = (0, 8f32.to_bits(), (-0.5f32).to_bits(), 1);
        w[17..21].copy_from_slice(&[1f32, 0.5, 0.25, 1.0].map(f32::to_bits));
        w
    }

    #[test]
    fn a_sampler_is_the_same_on_the_pc() {
        let filter = |filters, makes, compares| plain(&described(filters, makes, compares)).Filter;
        assert_eq!(filter([0, 0, 1], 0, 0), D3D12_FILTER_MIN_MAG_MIP_POINT);
        assert_eq!(filter([1, 1, 2], 0, 0), D3D12_FILTER_MIN_MAG_MIP_LINEAR);
        assert_eq!(filter([1, 0, 1], 0, 0), D3D12_FILTER_MIN_POINT_MAG_LINEAR_MIP_POINT);
        assert_eq!(filter([1, 1, 1], 0, 4), D3D12_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT);
        assert_eq!(filter([1, 1, 1], 0, 8), D3D12_FILTER_MIN_MAG_LINEAR_MIP_POINT, "always is no comparison");
        assert_eq!(filter([1, 1, 2], 1, 0), D3D12_FILTER_MINIMUM_MIN_MAG_MIP_LINEAR);
        assert_eq!(filter([0, 0, 1], 2, 0), D3D12_FILTER_MAXIMUM_MIN_MAG_MIP_POINT);
        assert_eq!(filter([3, 3, 2], 0, 0), D3D12_FILTER_ANISOTROPIC);
        let d = plain(&described([3, 3, 2], 0, 0));
        assert_eq!((d.AddressU.0, d.AddressV.0, d.AddressW.0, d.MaxAnisotropy, d.ComparisonFunc.0), (1, 2, 3, 1, 1));
        assert_eq!((d.MipLODBias, d.MinLOD, d.MaxLOD, d.BorderColor), (-0.5, 0.0, 8.0, [1.0, 0.5, 0.25, 1.0]));
        assert_eq!(plain(&described([1, 1, 0], 0, 0)).MaxLOD, 0.0, "only the first level");
    }

    #[test]
    fn slanted_surfaces_are_read_with_more_texels() {
        let of = |filters, makes, compares, finer| {
            let d = sharpened(plain(&described(filters, makes, compares)), finer);
            (d.Filter, d.MaxAnisotropy)
        };
        assert_eq!(of([3, 3, 2], 0, 0, (16, false)), (D3D12_FILTER_ANISOTROPIC, 16));
        assert_eq!(of([3, 3, 2], 0, 0, (0, false)), (D3D12_FILTER_ANISOTROPIC, 1));
        assert_eq!(of([1, 1, 2], 0, 0, (16, false)), (D3D12_FILTER_MIN_MAG_MIP_LINEAR, 1));
        assert_eq!(of([1, 1, 2], 0, 0, (8, true)), (D3D12_FILTER_ANISOTROPIC, 8));
        assert_eq!(of([1, 1, 2], 0, 4, (8, true)), (D3D12_FILTER_COMPARISON_MIN_MAG_MIP_LINEAR, 1));
        assert_eq!(of([3, 3, 2], 2, 0, (8, true)), (D3D12_FILTER_MAXIMUM_ANISOTROPIC, 1));
        assert_eq!(of([3, 3, 0], 0, 0, (8, true)), (D3D12_FILTER_ANISOTROPIC, 1), "one level");
    }

    #[test]
    fn surfaces_are_read_finer_or_coarser() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} {b}");
        let (auto, soft) = (MIP_AUTO as f32, MIP_AUTO_SOFT as f32);
        near(added(auto, Some(0.5)), -2.0);
        near(added(auto, Some(2.0 / 3.0)), -1.585);
        near(added(soft, Some(0.5)), -1.0);
        assert_eq!([added(auto, None), added(soft, None), added(-1.5, None), added(0.5, Some(0.5))], [0.0, 0.0, -1.5, 0.5]);
        let of = |filters, makes, compares, by| moved(plain(&described(filters, makes, compares)), by).MipLODBias;
        assert_eq!(of([1, 1, 2], 0, 0, -1.0), -1.5, "on top of the engine's own");
        assert_eq!(of([3, 3, 2], 0, 0, -20.0), D3D12_MIP_LOD_BIAS_MIN);
        for kept in [of([1, 1, 2], 0, 4, -1.0), of([1, 1, 2], 1, 0, -1.0), of([1, 1, 0], 0, 0, -1.0), of([0, 0, 2], 0, 0, -1.0), of([1, 1, 2], 0, 0, 0.0)] {
            assert_eq!(kept, -0.5);
        }
    }

    /// Without it the glass of a window was solid to every ray (its texture is 1024 texels wide, of which 128 are loaded).
    #[test]
    fn what_the_engine_adds_for_its_upscaler_is_kept_unless_the_player_chose() {
        let level = |second: f32, bias: fn() -> Option<f32>| {
            let all = Samplers { numbers: Numbers::new(1), origins: None, finer: (16, true), bias, follows: false, calm: || 0.0, aniso_cap: None, calm_mip: 0.0, seen: None };
            let mut w = described([1, 1, 2], 0, 0);
            w[12] = second.to_bits();
            let d: D3D12_SAMPLER_DESC = as_desc(all.read(&all.record(&w).unwrap()).unwrap());
            d.MipLODBias
        };
        assert_eq!(level(-1.75, || None), -2.25, "on top of its first number");
        assert_eq!([level(0.0, || None), level(f32::NAN, || None)], [-0.5; 2]);
        assert_eq!(level(-9.0, || None), -2.5, "no more than the console's card can");
        assert_eq!(level(-1.75, || Some(-1.0)), -1.5, "the player's stands in its place, not on top");
        assert_eq!(level(-1.75, || Some(added(MIP_NONE as f32, Some(0.5)))), -0.5, "neither");
    }

    #[test]
    fn samplers_go_with_the_size_that_is_drawn() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 2e-3, "{a} {b}");
        let all = |follows, bias: fn() -> Option<f32>| Samplers { numbers: Numbers::new(8), origins: None, finer: (16, true), bias, follows, calm: || 0.0, aniso_cap: None, calm_mip: 0.0, seen: None };
        let of = |second: f32| {
            let mut w = described([1, 1, 2], 0, 0);
            w[12] = second.to_bits();
            w
        };
        let level = |d: &Desc| as_desc::<D3D12_SAMPLER_DESC, 13>(d).MipLODBias;
        let on = all(true, || None);
        let quality = on.record(&of(-1.585)).unwrap();
        near(level(on.read(&quality).unwrap()), -2.085);
        // To native size, to half and to a third of it, and back: always as after a start in that size.
        for (part, second) in [(1.0, 0.0), (0.5, -2.0), (1.0 / 3.0, -2.0), (0.58, -1.786), (2.0 / 3.0, -1.585), (0.0, 0.0), (f32::NAN, 0.0)] {
            near(level(&on.again(&quality, part).unwrap()), -0.5 + second);
        }
        let d: D3D12_SAMPLER_DESC = as_desc(&on.again(&quality, 0.5).unwrap());
        assert_eq!((d.Filter, d.MaxAnisotropy, d.MaxLOD), (D3D12_FILTER_ANISOTROPIC, 16, 8.0), "nothing else is another");
        // What the engine adds nothing to, what the player chose, and without the switch: the same at every size, and the same record as ever.
        assert!(on.again(&on.record(&of(0.0)).unwrap(), 0.5).is_none() && on.again(&on.record(&of(f32::NAN)).unwrap(), 0.5).is_none());
        let chosen = all(true, || Some(-1.0));
        assert!(chosen.again(&chosen.record(&of(-1.585)).unwrap(), 0.5).is_none());
        let off = all(false, || None);
        let r = off.record(&of(-1.585)).unwrap();
        assert_eq!((r, off.again(&r, 0.5)), ([TAG, 0, 0, 0], None));
        // No room for the second description: it stays as it was made.
        let full = Samplers { numbers: Numbers::new(1), origins: None, finer: (16, true), bias: || None, follows: true, calm: || 0.0, aniso_cap: None, calm_mip: 0.0, seen: None };
        assert_eq!(full.record(&of(-1.585)).map(|r| r[2]), Some(0));
        assert!(on.again(&[0, 0, 1, 0], 0.5).is_none(), "none of ours");
    }

    #[test]
    fn textures_are_calmer_within_what_the_makers_allow() {
        assert_eq!(["1", " On ", "0.25", "3", "-1", "0", "off", "", "nan", "much"].map(calm_of), [0.5, 0.5, 0.25, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        for part in [2.0 / 3.0, 0.58, 0.5, 1.0 / 3.0] {
            let (engine, most) = (second_at(part), part.log2());
            assert_eq!(calmer(engine, 0.0), engine);
            assert!(engine < calmer(engine, 0.5) && calmer(engine, 0.5) < most && calmer(engine, 1.0) <= most + 1e-6, "{part}");
        }
        assert_eq!([calmer(0.0, 1.0), calmer(0.5, 1.0), calmer(-0.25, 1.0), calmer(f32::NEG_INFINITY, 1.0)], [0.0, 0.5, 0.0, f32::NEG_INFINITY]);
        assert!(calmer(f32::NAN, 1.0).is_nan());
        let level = |second: f32, bias: fn() -> Option<f32>| {
            let all = Samplers { numbers: Numbers::new(8), origins: None, finer: (16, true), bias, follows: true, calm: || 0.5, aniso_cap: None, calm_mip: 0.0, seen: None };
            let mut w = described([1, 1, 2], 0, 0);
            w[12] = second.to_bits();
            let r = all.record(&w).unwrap();
            let of = |d: &Desc| as_desc::<D3D12_SAMPLER_DESC, 13>(d).MipLODBias;
            (of(all.read(&r).unwrap()), all.again(&r, 0.5).map(|d| of(&d)))
        };
        assert_eq!(level(-1.75, || None), (-1.75, Some(-2.0)), "at half the width it is -2 + 0.5, on top of the first number");
        assert_eq!(level(0.0, || None), (-0.5, None), "what is no material of the scene is left alone");
        assert_eq!(level(-1.75, || Some(-1.0)), (-1.5, None), "the player's own choice counts");
    }

    #[test]
    fn a_record_says_which_sampler_it_is() {
        let all = Samplers { numbers: Numbers::new(2), origins: None, finer: (16, false), bias: || None, follows: false, calm: || 0.0, aniso_cap: None, calm_mip: 0.0, seen: None };
        let (a, b) = (described([1, 1, 2], 0, 0), described([0, 0, 1], 0, 0));
        let (first, second) = (all.record(&a).unwrap(), all.record(&b).unwrap());
        assert_ne!(first, second);
        assert_eq!(all.record(&a), Some(first));
        let d: D3D12_SAMPLER_DESC = as_desc(all.read(&second).unwrap());
        assert_eq!((d.Filter, d.MaxLOD), (D3D12_FILTER_MIN_MAG_MIP_POINT, 8.0));
        assert!(all.record(&described([3, 3, 2], 0, 0)).is_none(), "there is no room");
        assert!(all.read(&[0; 4]).is_none() && all.read(&[TAG, 7, 0, 0]).is_none());
    }

    #[test]
    fn live_aniso_cap_and_calm_mip_switch_cleanly_and_compose() {
        assert_eq!([None, Some("0"), Some("1"), Some("4"), Some("8"), Some("99"), Some("bad")].map(aniso_cap_of), [4, 0, 1, 4, 8, 16, 4]);
        assert_eq!([None, Some("0.25"), Some("0.75"), Some("2.0"), Some("-1"), Some("nan"), Some("bad")].map(calm_mip_of), [0.5, 0.25, 0.75, 1.0, 0.0, 0.5, 0.5]);

        let make = |finer, cap, calm_mip, follows, bias: fn() -> Option<f32>| Samplers {
            numbers: Numbers::new(16),
            origins: Some(Numbers::new(16)),
            finer,
            bias,
            follows,
            calm: || 0.0,
            aniso_cap: Some(cap),
            calm_mip,
            seen: None,
        };
        let mut tri = described([1, 1, 2], 0, 0);
        tri[12] = (-1.585f32).to_bits();
        let mut aniso8 = described([3, 3, 2], 0, 0);
        aniso8[13] = 8;
        aniso8[12] = (-1.585f32).to_bits();
        let cmp = described([1, 1, 2], 0, 4);

        // With 16x forced aniso, trilinear and aniso8 share the same baseline `made` (r[1]), but get distinct origins (r[3]).
        let s4 = make((16, true), 4, 0.5, true, || None);
        let (r_tri, r_a8, r_cmp) = (s4.record(&tri).unwrap(), s4.record(&aniso8).unwrap(), s4.record(&cmp).unwrap());
        assert_eq!(r_tri[1], r_a8[1], "same baseline descriptor");
        assert_ne!(r_tri[3], r_a8[3], "distinct engine-own origins");

        let of = |s: &Samplers, r: &Record, part, aniso_on, calm_on| -> D3D12_SAMPLER_DESC { as_desc(&s.live(0, r, part, u8::from(aniso_on) * CAP | u8::from(calm_on) * CALM | SEEN).unwrap()) };
        let near = |a: f32, b: f32| assert!((a - b).abs() < 2e-3, "{a} vs {b}");

        // Baseline (both off): 16x aniso and -2.085 bias (-0.5 + -1.585).
        let base = of(&s4, &r_tri, None, false, false);
        assert_eq!((base.Filter, base.MaxAnisotropy), (D3D12_FILTER_ANISOTROPIC, 16));
        near(base.MipLODBias, -2.085);

        // aniso_cap on alone: 4x aniso, bias unchanged.
        let a_only = of(&s4, &r_tri, None, true, false);
        assert_eq!((a_only.Filter, a_only.MaxAnisotropy), (D3D12_FILTER_ANISOTROPIC, 4));
        near(a_only.MipLODBias, -2.085);

        // calm_mip on alone: 16x aniso, bias softened by +0.5 to -1.585 (-0.5 + -1.085).
        let c_only = of(&s4, &r_tri, None, false, true);
        assert_eq!((c_only.Filter, c_only.MaxAnisotropy), (D3D12_FILTER_ANISOTROPIC, 16));
        near(c_only.MipLODBias, -1.585);

        // Both on + live resolution change to 0.5 (second_at(0.5) = -2.0, calmed +0.5 = -1.5, plus -0.5 = -2.0).
        let both = of(&s4, &r_a8, Some(0.5), true, true);
        assert_eq!((both.Filter, both.MaxAnisotropy), (D3D12_FILTER_ANISOTROPIC, 4));
        near(both.MipLODBias, -2.0);

        // Comparison sampler is untouched in all states.
        let cmp_on = of(&s4, &r_cmp, Some(0.5), true, true);
        assert_eq!((cmp_on.Filter, cmp_on.MaxAnisotropy, cmp_on.MipLODBias), (D3D12_FILTER_COMPARISON_MIN_MAG_MIP_LINEAR, 1, -0.5));

        // cap == 0 restores each sampler's distinct engine-own origin (trilinear 1x vs engine aniso 8x).
        let s0 = make((16, true), 0, 0.0, false, || None);
        let (rt0, ra0) = (s0.record(&tri).unwrap(), s0.record(&aniso8).unwrap());
        let (dt0, da0) = (of(&s0, &rt0, None, true, false), of(&s0, &ra0, None, true, false));
        assert_eq!((dt0.Filter, dt0.MaxAnisotropy), (D3D12_FILTER_MIN_MAG_MIP_LINEAR, 1));
        assert_eq!((da0.Filter, da0.MaxAnisotropy), (D3D12_FILTER_ANISOTROPIC, 8));

        // cap == 1 downgrades anisotropic samplers to trilinear 1x.
        let s1 = make((16, true), 1, 0.0, false, || None);
        let ra1 = s1.record(&aniso8).unwrap();
        let da1 = of(&s1, &ra1, None, true, false);
        assert_eq!((da1.Filter, da1.MaxAnisotropy), (D3D12_FILTER_MIN_MAG_MIP_LINEAR, 1));

        // Monotonicity: when forced aniso is off (finer = (0, false)), cap == 4 never upgrades trilinear to 4x, only caps engine 8x -> 4x.
        let sm = make((0, false), 4, 0.0, false, || None);
        let (rtm, ram) = (sm.record(&tri).unwrap(), sm.record(&aniso8).unwrap());
        let (dtm, dam) = (of(&sm, &rtm, None, true, false), of(&sm, &ram, None, true, false));
        assert_eq!((dtm.Filter, dtm.MaxAnisotropy), (D3D12_FILTER_MIN_MAG_MIP_LINEAR, 1));
        assert_eq!((dam.Filter, dam.MaxAnisotropy), (D3D12_FILTER_ANISOTROPIC, 4));

        // Explicit player mip bias overrides calm_mip.
        let sb = make((16, true), 4, 0.5, true, || Some(-1.0));
        let rtb = sb.record(&tri).unwrap();
        let dtb = of(&sb, &rtb, Some(0.5), true, true);
        assert_eq!(dtb.MaxAnisotropy, 4);
        near(dtb.MipLODBias, -1.5);
    }

    #[test]
    fn only_surfaces_keep_the_many_samples() {
        assert_eq!(places_of(" 66, 75,x,"), [66, 75]);
        let make = |marks, but: &[u32], cap| Samplers {
            numbers: Numbers::new(64),
            origins: Some(Numbers::new(64)),
            finer: (16, true),
            bias: || None,
            follows: false,
            calm: || 0.0,
            aniso_cap: cap,
            calm_mip: 0.0,
            seen: Some(Seen { marks, but: but.to_vec() }),
        };
        // (1 repeats, 2 mirrors, 3 clamps, 4 has a colour past the edges.)
        let sampler = |filters, edges: [u32; 2], second: f32, last: f32| {
            let mut w = described(filters, 0, 0);
            w[6..8].copy_from_slice(&edges);
            (w[10], w[12]) = (last.to_bits(), second.to_bits());
            w
        };
        let samples = |s: &Samplers, w: &[u32; 27], on| {
            let d: D3D12_SAMPLER_DESC = as_desc(&s.live(5, &s.record(w).unwrap(), None, on).unwrap());
            (d.Filter, d.MaxAnisotropy)
        };
        let (many, own) = ((D3D12_FILTER_ANISOTROPIC, 16), (D3D12_FILTER_MIN_MAG_MIP_LINEAR, 1));
        let s = make(true, &[], None);
        for (edges, second, last, wanted) in [
            ([1, 1], -1.585, 13.0, many),
            ([1, 1], 0.0, 13.0, many),
            ([3, 2], 0.0, 13.0, many),
            ([3, 3], -1.585, 13.0, many),
            ([4, 4], -1.585, 13.0, many),
            ([3, 3], 0.0, 13.0, own),
            ([3, 3], f32::NAN, 13.0, own),
            ([4, 4], 0.0, 13.0, own),
            ([1, 1], 0.0, 0.5, own),
        ] {
            let w = sampler([1, 1, 2], edges, second, last);
            assert_eq!(samples(&s, &w, SEEN), wanted, "{edges:?} {second} {last}");
            assert_eq!(samples(&s, &w, 0), many, "held off: as ever");
        }
        // The title's own wish for several counts, and without an upscaler nothing is marked: only a map's goes back.
        assert_eq!(samples(&s, &sampler([3, 3, 2], [3, 3], 0.0, 13.0), SEEN), many);
        let bare = make(false, &[], None);
        assert_eq!([[3, 3], [4, 4]].map(|edges| samples(&bare, &sampler([1, 1, 2], edges, 0.0, 13.0), SEEN)), [many, own]);
        // A place that is named goes back whatever it is; the level stays the title's; and the cap goes on top of both.
        let (w, but) = (sampler([1, 1, 2], [1, 1], -1.585, 13.0), make(true, &[5], Some(8)));
        assert_eq!([0, SEEN, CAP].map(|on| samples(&but, &w, on)), [many, own, (D3D12_FILTER_ANISOTROPIC, 8)]);
        assert_eq!(samples(&but, &w, SEEN | CAP), own);
        let r = but.record(&w).unwrap();
        let bias = |on| as_desc::<D3D12_SAMPLER_DESC, 13>(&but.live(5, &r, None, on).unwrap()).MipLODBias;
        assert_eq!(bias(0), bias(SEEN));
        assert!(but.says(5, &r).unwrap().ends_with("goes back") && but.says(6, &r).unwrap().ends_with("keeps them"));
        // What compares, or takes the least, was never another.
        for (makes, compares) in [(0, 4), (1, 0)] {
            let w = described([1, 1, 2], makes, compares);
            assert_eq!(samples(&s, &w, SEEN), samples(&s, &w, 0));
        }
    }
}
