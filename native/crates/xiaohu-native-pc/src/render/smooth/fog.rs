//! The engine traces one point in four of its fog and smoke in a frame, and takes the others from the frames before. Where the light in them moves,
//! new and old differ in a pattern that comes again every four points. This evens it out (`shaders/fog_even.hlsl`) in the picture the engine goes
//! on with, not in the one it keeps for the next frame: what is wrong for one frame stays out of the next.
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::super::clock;
use super::super::engine::Pipe;
use super::super::passes::{Is, Pass, texture, turn};
use super::super::rays;
use super::super::recorder::Recorder;
use super::super::records::Says;
use super::super::textures::Tex;
use super::{held, size};

/// The engine's programs that put a frame's fog together, and how many places further each has its textures: the whole picture at once (two
/// qualities), or its tiles by what is in them. Of those two kinds of tiles this is the one the engine does last.
const REBUILT: [(u64, u32); 3] = [(0xdb96_7f7b_25eb_a39a, 0), (0xe1a4_af1d_3785_a7ab, 0), (0x982f_3ccc_d5c0_4294, 1)];
/// In the table of the first: how far away things are, the light in the fog, and how much is seen through it.
const DEPTH: u32 = 14;
const LIGHT: u32 = 21;
const CLEAR: u32 = 24;

/// The last of the engine's 32 programs that trace the sun's and the sky's light in the fog, one for each kind of tile.
const TRACES: u64 = 0xc7fe_ccae_4e01_e454;
/// In its table: depth, light, and transmittance for main fog and for fog in front of transparents, with each depth format.
const TRACED: [([u32; 3], DXGI_FORMAT); 2] = [([5, 16, 10], DXGI_FORMAT_R32G32_FLOAT), ([8, 14, 9], DXGI_FORMAT_R32_FLOAT)];

const PROGRAM: &[u8] = include_bytes!("../../../shaders/fog_even.dxil");
const DOTS: &[u8] = include_bytes!("../../../shaders/fog_dots.dxil");
const TRACED_FORMATS: [DXGI_FORMAT; 2] = [DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R10G10B10A2_UNORM];

fn early_dots_for(said: Option<&str>, rx_9000: bool) -> bool {
    match said.map(str::trim) {
        Some("1") => rx_9000,
        Some("all") => true,
        _ => false,
    }
}

/// Whether pre-spread lone-dot removal runs behind [`TRACES`]: `XIAOHU_NATIVE_PC_RENDER_FOG_DOTS_EARLY=1` (on RX 9000) or `=all` (any card); off by default.
pub(super) fn early_dots() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| early_dots_for(std::env::var("XIAOHU_NATIVE_PC_RENDER_FOG_DOTS_EARLY").ok().as_deref(), crate::render::card::rx_9000()))
}
/// Two-round depth-aware variant (`shaders/fog_even_two.hlsl`, `XIAOHU_NATIVE_FOG_TWO_ROUNDS=1`, off by default; after sher1y, GPL-3.0-or-later).
const PROGRAM_TWO: &[u8] = include_bytes!("../../../shaders/fog_even_two.dxil");
const FORMATS: [DXGI_FORMAT; 2] = [DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R10G10B10A2_UNORM];
/// How many rounds of the two runs (along rows, then down columns) and the depth tolerance for each round.
const ROUNDS_TWO: usize = 2;
const TOLERANCE: [f32; 2] = [0.02, 0.02];

/// `XIAOHU_NATIVE_FOG_TWO_ROUNDS=1` (off by default): run two depth-aware rounds with a smooth 2% depth falloff to remove beam beading and silhouette bleed.
fn two_rounds() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_FOG_TWO_ROUNDS"))
}

struct Between {
    size: [u32; 2],
    /// Light and clearness after the first of the two runs.
    textures: [ID3D12Resource; 2],
}

struct Kept {
    pass: Option<Pass>,
    pass_two: Option<Pass>,
    dots: Option<Pass>,
    between: Option<Between>,
    /// Those that lists on their way may still use.
    left: Vec<(Instant, Between)>,
}

// SAFETY: D3D12's objects are free-threaded.
unsafe impl Send for Kept {}

static KEPT: Mutex<Kept> = Mutex::new(Kept { pass: None, pass_two: None, dots: None, between: None, left: Vec::new() });

/// All there are, for [`super::takes`].
pub(super) fn takes() -> Vec<ID3D12Resource> {
    let all = crate::render::reset::at_once(&KEPT, |kept| {
        kept.between.take().into_iter().chain(kept.left.drain(..).map(|(_, old)| old)).flat_map(|b| b.textures).collect::<Vec<_>>()
    });
    all.unwrap_or_default()
}

/// Whether fog is ready behind a program with this sum: how many places further its textures are.
pub(super) fn after(hash: u64) -> Option<u32> {
    REBUILT.iter().find(|(of, _)| *of == hash).map(|(_, moved)| *moved)
}

/// Whether all of the sun's and the sky's light in the fog is traced behind a program with this sum.
pub(super) fn traced(hash: u64) -> bool {
    hash == TRACES
}

fn fits_traced([light, clear, depth]: [&Tex; 3], [lit, through, far]: [DXGI_FORMAT; 3]) -> Result<(), String> {
    let of = size(light);
    if size(clear) != of || size(depth) != of {
        return Err(format!("its light is {of:?}, what is seen through it {:?}, its depth {:?}", size(clear), size(depth)));
    }
    let as_is = |t: &Tex, format: DXGI_FORMAT, written: bool| t.view_format(format.0 as u32, written, 0) == Some(format.0 as u32);
    if !(as_is(light, lit, true) && as_is(clear, through, true) && as_is(depth, far, false)) {
        return Err("its textures are of other formats".into());
    }
    Ok(())
}

/// Takes lone blue dots out of a traced fog picture before the engine spreads them. All textures are at home before and after.
pub(super) fn undot(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, [light, clear, depth]: [&Tex; 3], far: DXGI_FORMAT) -> Result<(), String> {
    clock::part("dots taken out of fog");
    let mut kept = held(&KEPT);
    if kept.dots.is_none() {
        kept.dots = Some(Pass::new(device, DOTS, 1, 1, 2)?);
    }
    let Some(pass) = &mut kept.dots else { return Err("no program".into()) };
    let (theirs, [width, height]) = ([&light.resource, &clear.resource], size(light));
    let written = [(theirs[0], TRACED_FORMATS[0]), (theirs[1], TRACED_FORMATS[1])];
    theirs.iter().for_each(|t| turn(list, t, Is::Home, Is::Written));
    pass.run(device, list, &[(far == DXGI_FORMAT_R32G32_FLOAT).into()], &[Some((&depth.resource, far))], &written, [width.div_ceil(8), height.div_ceil(4)]);
    theirs.iter().for_each(|t| turn(list, t, Is::Written, Is::Home));
    Ok(())
}

/// Whether the textures are as large as each other, and of the kinds the program takes.
pub(super) fn fits(light: &Tex, clear: &Tex, depth: &Tex) -> Result<(), String> {
    let of = size(light);
    if size(clear) != of || size(depth) != of {
        return Err(format!("its light is {of:?}, what is seen through it {:?}, its depth {:?}", size(clear), size(depth)));
    }
    let as_is = |t: &Tex, format: u32, written: bool| t.view_format(format, written, 0) == Some(format);
    if !(as_is(light, 42, true) && as_is(clear, 24, true) && as_is(depth, 41, false)) {
        return Err("its textures are of other formats".into());
    }
    Ok(())
}

/// Records both runs; all textures are at home, before and after.
pub(super) fn record(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, light: &Tex, clear: &Tex, depth: &Tex) -> Result<(), String> {
    record_mode(device, list, light, clear, depth, two_rounds())
}

/// Records either the original single-round pass (`two == false`) or the two-round 2%-depth pass (`two == true`).
pub(super) fn record_mode(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, light: &Tex, clear: &Tex, depth: &Tex, two: bool) -> Result<(), String> {
    clock::part("fog and smoke evened out");
    let size = size(light);
    let mut kept = held(&KEPT);
    let kept = &mut *kept;
    kept.left.retain(|(since, _)| since.elapsed() < Duration::from_secs(5));
    if kept.between.as_ref().is_some_and(|b| b.size != size) {
        kept.left.extend(kept.between.take().map(|b| (Instant::now(), b)));
    }
    if kept.between.is_none() {
        let [a, b] = FORMATS.map(|f| texture(device, size, f));
        kept.between = Some(Between { size, textures: [a?, b?] });
    }
    let pass = if two {
        if kept.pass_two.is_none() {
            kept.pass_two = Some(Pass::new(device, PROGRAM_TWO, 3, 3, 2)?);
        }
        kept.pass_two.as_mut()
    } else {
        if kept.pass.is_none() {
            kept.pass = Some(Pass::new(device, PROGRAM, 2, 3, 2)?);
        }
        kept.pass.as_mut()
    };
    let (Some(pass), Some(Between { textures: between, .. })) = (pass, &kept.between) else { return Err("no program".into()) };
    let groups = size.map(|s| s.div_ceil(8));
    let theirs = [&light.resource, &clear.resource];
    let far = Some((&depth.resource, DXGI_FORMAT_R32_FLOAT));
    let with = |of: [_; 2]| [(of[0], FORMATS[0]), (of[1], FORMATS[1])];
    let ours = [&between[0], &between[1]];

    if two {
        for round in 0..ROUNDS_TWO {
            let strict = TOLERANCE[round.min(TOLERANCE.len() - 1)].to_bits();
            ours.iter().for_each(|t| turn(list, t, Is::Home, Is::Written));
            let [a, b] = with(theirs);
            pass.run(device, list, &[1, 0, strict], &[Some(a), Some(b), far], &with(ours), groups);
            ours.iter().for_each(|t| turn(list, t, Is::Written, Is::Read));
            theirs.iter().for_each(|t| turn(list, t, Is::Home, Is::Written));
            let [a, b] = with(ours);
            pass.run(device, list, &[0, 1, strict], &[Some(a), Some(b), far], &with(theirs), groups);
            ours.iter().for_each(|t| turn(list, t, Is::Read, Is::Home));
            theirs.iter().for_each(|t| turn(list, t, Is::Written, Is::Home));
        }
    } else {
        ours.iter().for_each(|t| turn(list, t, Is::Home, Is::Written));
        let [a, b] = with(theirs);
        pass.run(device, list, &[1, 0], &[Some(a), Some(b), far], &with(ours), groups);
        ours.iter().for_each(|t| turn(list, t, Is::Written, Is::Read));
        theirs.iter().for_each(|t| turn(list, t, Is::Home, Is::Written));
        let [a, b] = with(ours);
        pass.run(device, list, &[0, 1], &[Some(a), Some(b), far], &with(theirs), groups);
        ours.iter().for_each(|t| turn(list, t, Is::Read, Is::Home));
        theirs.iter().for_each(|t| turn(list, t, Is::Written, Is::Home));
    }
    Ok(())
}

impl Recorder {
    unsafe fn fog_at(&mut self, pipe: Pipe, entries: [u32; 3], formats: [DXGI_FORMAT; 3]) -> Result<[Arc<Tex>; 3], String> {
        let r = self.shared();
        let [depth, light, clear] = entries.map(|entry| {
            // SAFETY: the caller's.
            match unsafe { self.says(pipe, 1, entry) } {
                Some(Says::Shader { resource, .. } | Says::Unordered { resource, .. }) => r.textures.get(resource.object),
                _ => None,
            }
        });
        let light = light.ok_or("its light is not found")?;
        let clear = clear.ok_or("how much is seen through it is not found")?;
        let depth = depth.ok_or("how far away things are is not found")?;
        fits_traced([&light, &clear, &depth], formats)?;
        Ok([light, clear, depth])
    }

    /// Removes lone blue dots from both traced fog pictures behind [`TRACES`].
    ///
    /// # Safety
    /// As [`Recorder::smooth`].
    pub(super) unsafe fn undot_fog(&mut self, pipe: Pipe) -> Result<(), String> {
        let r = self.shared();
        let [lit, through] = TRACED_FORMATS;
        // SAFETY: the caller's.
        let found = TRACED.map(|(entries, far)| unsafe { self.fog_at(pipe, entries, [lit, through, far]) }.map(|p| (p, far)));
        let all: Vec<_> = found.iter().flatten().collect();
        let mut done = Err("there is no list".to_owned());
        if !all.is_empty() {
            // SAFETY: the caller's.
            unsafe {
                self.aside(&all.iter().flat_map(|(p, _)| p.clone()).collect::<Vec<_>>(), |list| {
                    rays::barrier(list);
                    done = all.iter().try_for_each(|(p, far)| undot(&r.device, list, p.each_ref().map(|t| &**t), *far));
                })
            };
        }
        found.into_iter().try_for_each(|p| p.map(drop)).and(done)
    }

    /// The fog the engine has just put together is evened out.
    ///
    /// # Safety
    /// As [`Recorder::smooth`].
    pub(super) unsafe fn even_fog(&mut self, pipe: Pipe, moved: u32) -> Result<(), String> {
        let r = self.shared();
        let mut seen = |entry: u32| {
            // SAFETY: the caller's.
            match unsafe { self.says(pipe, 1, entry + moved) } {
                Some(Says::Shader { resource, .. } | Says::Unordered { resource, .. }) => r.textures.get(resource.object),
                _ => None,
            }
        };
        let light = seen(LIGHT).ok_or("its light is not found")?;
        let clear = seen(CLEAR).ok_or("how much is seen through it is not found")?;
        let depth = seen(DEPTH).ok_or("how far away things are is not found")?;
        fits(&light, &clear, &depth)?;
        let mut done = Err("there is no list".to_owned());
        // SAFETY: the caller's.
        unsafe {
            self.aside(&[light.clone(), clear.clone(), depth.clone()], |list| {
                rays::barrier(list);
                done = record(&r.device, list, &light, &clear, &depth);
            })
        };
        done
    }
}

#[cfg(test)]
mod dots_tests {
    use super::*;

    #[test]
    fn early_fog_dots_switch_is_off_by_default_and_matches_traced_hash() {
        assert!(!early_dots_for(None, true) && !early_dots_for(Some("0"), true));
        assert!(early_dots_for(Some("1"), true) && !early_dots_for(Some("1"), false));
        assert!(early_dots_for(Some("all"), false) && early_dots_for(Some("all"), true));
        assert!(traced(0xc7fe_ccae_4e01_e454) && !traced(0x982f_3ccc_d5c0_4294));
        assert!(DOTS.starts_with(b"DXBC"));
    }
}
