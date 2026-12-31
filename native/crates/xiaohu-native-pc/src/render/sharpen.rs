//! The picture DLSS made, sharpened: with AMD's RCAS or CAS or NVIDIA's Image Scaling (NIS), small programs of public sources (`shaders/rcas.hlsl`,
//! `cas.hlsl`, `nis.hlsl`). DLSS has no
//! sharpening any more. It writes into a texture of ours then, and the program from that into the engine's. From Xiaohu Native (GPL-3.0-or-later).
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;

use super::passes::{Is, Pass, plain, texture, turn};
use super::textures::Tex;

#[path = "sharpen_last.rs"]
pub(crate) mod last;

/// How strong if nothing is said.
pub(crate) const USUAL: f32 = 0.2;
static STRENGTH: AtomicU32 = AtomicU32::new(USUAL.to_bits());
static KIND: AtomicU32 = AtomicU32::new(Kind::Rcas as u32);

/// By their numbers in the settings, and in [`PROGRAMS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Rcas,
    Cas,
    Nis,
}

impl Kind {
    fn now() -> Kind {
        match KIND.load(Relaxed) {
            1 => Kind::Cas,
            2 => Kind::Nis,
            _ => Kind::Rcas,
        }
    }
}

/// How strong, 0 (not at all) to 1; none: as usual.
pub(crate) fn ask(strength: Option<f64>) {
    STRENGTH.store((strength.map_or(USUAL, |s| s as f32)).clamp(0.0, 1.0).to_bits(), Relaxed);
}

/// With which: 0 RCAS, 1 CAS, 2 NIS.
pub(crate) fn ask_kind(kind: u32) {
    KIND.store(kind, Relaxed);
}

pub(super) fn strength() -> f32 {
    f32::from_bits(STRENGTH.load(Relaxed))
}

/// How strong AMD's library is to sharpen its own picture; 0 as well where the window's last draw does ([`last`]).
pub(super) fn of_fsr() -> f32 {
    if super::present_hook::hold_back_sharpen() {
        return 0.0;
    }
    let strength = strength();
    if last::leaves(last::of_amds(strength)) { 0.0 } else { strength }
}

/// For the menu: what sharpens the picture now, and how strongly.
pub(crate) fn status() -> String {
    use xiaohu_native_core::i18n::{format, text};
    let strength = strength();
    let key = says(super::upscaler::will_be_own(), super::upscaler::is_dlss(), strength, Kind::now());
    if key.ends_with("_mode") { format(key, &[&strength]) } else { text(key).to_owned() }
}

/// The name of the text for that.
fn says(own: bool, dlss: bool, strength: f32, kind: Kind) -> &'static str {
    match kind {
        _ if own => "status.sharpen_title_unsupported",
        _ if strength <= 0.0 => "status.sharpen_off",
        _ if !dlss => "status.sharpen_fsr",
        Kind::Rcas => "status.sharpen_rcas_mode",
        Kind::Cas => "status.sharpen_cas_mode",
        Kind::Nis => "status.sharpen_nis_mode",
    }
}

/// RCAS, CAS, NIS; each for a picture of numbers from 0 to 1 and for one of light.
const PROGRAMS: [&[u8]; 6] = [
    include_bytes!("../../shaders/rcas.dxil"),
    include_bytes!("../../shaders/rcas_hdr.dxil"),
    include_bytes!("../../shaders/cas.dxil"),
    include_bytes!("../../shaders/cas_hdr.dxil"),
    include_bytes!("../../shaders/nis.dxil"),
    include_bytes!("../../shaders/nis_hdr.dxil"),
];

/// What the programs take for a strength, and the size: RCAS a part of its most, CAS what a neighbour weighs (a fifth less than nothing at the most),
/// NIS a good deal more ([`of_nis`]).
fn constants(kind: Kind, strength: f32, size: [u32; 2], hdr: bool) -> Vec<u32> {
    let of = |first: f32| vec![first.to_bits(), size[0], size[1]];
    match kind {
        Kind::Rcas => of(strength),
        Kind::Cas => of(-0.2 * strength),
        Kind::Nis => of_nis(strength, size, hdr).to_vec(),
    }
}

/// How many pixels a group of a program does, in each direction.
fn block(kind: Kind) -> u32 {
    if kind == Kind::Nis { 32 } else { 8 }
}

/// The constants of NVIDIA's program in its order, as its `NVSharpenUpdateConfig` (`NIS_Config.h`) reckons them for all of a picture; `hdr`: of light.
fn of_nis(strength: f32, size: [u32; 2], hdr: bool) -> [u32; 28] {
    let slider = strength.clamp(0.0, 1.0) - 0.5;
    // (Nought sharpens nothing, and one not too much.)
    let (most, least, limit) = if slider >= 0.0 { (1.25, 1.25, 1.25) } else { (1.75, 1.0, 1.0) };
    let (threshold, contrast, contrast_most, start, end) = if hdr { (32.0 / 1024.0, 1.5, 5.0, 0.3, 0.5) } else { (64.0 / 1024.0, 2.0, 10.0, 0.45, 0.9) };
    let ([low, high], [limit_low, limit_high]): ([f32; 2], [f32; 2]) = if hdr {
        ([(0.4 + slider * least * 1.1f32).max(0.0), 2.2 + slider * most * 1.8], [(0.10 + slider * limit * 0.28f32).max(0.06), 0.6 + slider * limit * 0.6])
    } else {
        ([(0.4 + slider * least * 1.2f32).max(0.0), 1.6 + slider * most * 1.8], [(0.14 + slider * limit * 0.32f32).max(0.1), 0.5 + slider * limit * 0.6])
    };
    let [w, h] = size.map(|n| 1.0 / n as f32);
    #[rustfmt::skip]
    let numbers: [f32; 18] = [
        2.0 * 1127.0 / 1024.0, threshold, contrast, 1.0 / (contrast_most - contrast),
        1.0, 1.0 / 255.0, start, 1.0 / (end - start),
        low, high - low, limit_low, limit_high - limit_low,
        1.0, 1.0, w, h, w, h,
    ];
    let mut all = [0; 28];
    all[..18].copy_from_slice(&numbers.map(f32::to_bits));
    all[20..22].copy_from_slice(&size);
    // (The program writes up to and with this column and row.)
    all[24..26].copy_from_slice(&size.map(|n| n.saturating_sub(1)));
    all
}

/// A texture of ours that takes the picture, and what it was made for.
struct Between {
    texture: ID3D12Resource,
    size: [u32; 2],
    format: i32,
    bytes: u64,
}

#[derive(Default)]
struct All {
    passes: [Option<Pass>; 6],
    between: Option<Between>,
    /// Those that lists on their way may still use.
    left: Vec<(Instant, ID3D12Resource, u64)>,
    broken: bool,
    said: Option<usize>,
}

// SAFETY: D3D12's objects are free-threaded.
unsafe impl Send for All {}

static ALL: Mutex<Option<All>> = Mutex::new(None);
static BYTES: AtomicU64 = AtomicU64::new(0);

/// Card memory currently held by sharpening intermediate textures.
pub(super) fn bytes() -> u64 {
    BYTES.load(Relaxed)
}

/// All there are, for [`super::reset`].
pub(super) fn takes() -> Vec<ID3D12Resource> {
    let all = super::reset::at_once(&ALL, |all| {
        let mut taken = Vec::new();
        for all in all.iter_mut() {
            if let Some(b) = all.between.take() {
                BYTES.fetch_sub(b.bytes, Relaxed);
                taken.push(b.texture);
            }
            for (_, old, bytes) in all.left.drain(..) {
                BYTES.fetch_sub(bytes, Relaxed);
                taken.push(old);
            }
        }
        taken
    });
    all.unwrap_or_default()
}

/// Where a picture of `size` for `out` is to be made first, at home; none: it is made in its place, and not sharpened.
pub(super) fn between(device: &ID3D12Device, out: &Tex, size: [u32; 2]) -> Option<ID3D12Resource> {
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_default();
    all.left.retain(|(since, _, bytes)| {
        let stays = since.elapsed() < Duration::from_secs(5);
        if !stays {
            BYTES.fetch_sub(*bytes, Relaxed);
        }
        stays
    });
    // (Else a log has only the line of what Classic would have, which Native's own settings go before.)
    static OFF: AtomicBool = AtomicBool::new(false);
    let off = strength() <= 0.0;
    if OFF.swap(off, Relaxed) != off {
        tracing::info!("sharpening: {} (F1 > Picture > Sharpen amount)", if off { "off, as the settings say" } else { "on again" });
    }
    // (Or the window's last draw does it, with RCAS.)
    let left = last::leaves(if Kind::now() == Kind::Rcas { strength() } else { 0.0 });
    let wanted = strength() > 0.0 && !all.broken && !left && !super::present_hook::hold_back_sharpen();
    let format = plain(windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(out.format as i32));
    if all.between.as_ref().is_some_and(|b| !wanted || b.size != size || b.format != format.0) {
        all.left.extend(all.between.take().map(|b| (Instant::now(), b.texture, b.bytes)));
    }
    if wanted && all.between.is_none() {
        match texture(device, size, format) {
            Ok(texture) => {
                // SAFETY: plain query on a live texture.
                let bytes = unsafe { device.GetResourceAllocationInfo(0, &[texture.GetDesc()]) }.SizeInBytes;
                BYTES.fetch_add(bytes, Relaxed);
                all.between = Some(Between { texture, size, format: format.0, bytes });
            }
            Err(why) => all.fails(&why),
        }
    }
    all.between.as_ref().map(|b| b.texture.clone())
}

impl All {
    fn fails(&mut self, why: &str) {
        self.broken = true;
        tracing::warn!("sharpening: none from now on: {why}");
    }
}

/// Sharpens what [`between`] gave out, which shaders have just written, into `out`, which they write next. It is at home afterwards.
pub(super) fn record(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, from: &ID3D12Resource, out: &Tex, size: [u32; 2], hdr: bool) {
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_default();
    let kind = Kind::now();
    let which = 2 * kind as usize + usize::from(hdr);
    let constants = constants(kind, strength(), size, hdr);
    turn(list, from, Is::Written, Is::Read);
    if all.passes[which].is_none() {
        match Pass::new(device, PROGRAMS[which], constants.len() as u32, 1, 1) {
            Ok(pass) => all.passes[which] = Some(pass),
            Err(why) => all.fails(&why),
        }
    }
    if let Some(pass) = &mut all.passes[which] {
        let format = plain(windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(out.format as i32));
        pass.run(device, list, &constants, &[Some((from, format))], &[(&out.resource, format)], size.map(|s| s.div_ceil(block(kind))));
        if all.said.replace(which) != Some(which) {
            let of = if hdr { "light" } else { "colours" };
            tracing::info!("sharpening: {} at {:.1} on a picture of {of}, {}x{}", format!("{kind:?}").to_uppercase(), strength(), size[0], size[1]);
        }
    }
    turn(list, from, Is::Read, Is::Home);
}

#[cfg(test)]
#[path = "sharpen_tests.rs"]
mod tests;
