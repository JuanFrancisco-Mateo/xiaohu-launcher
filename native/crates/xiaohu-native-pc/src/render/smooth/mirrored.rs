//! What surfaces and windows mirror by rays, held steadier. The engine sends a ray for one glossy pixel in eight or so and brings them to a picture over
//! time; where a pixel's own ray was sent, its light counts nearly alone until the next. So with a still camera the mirrored lights on floors, paint and
//! glass crawl and sparkle, and DLSS keeps that as detail. Here the finished picture goes into a history of ours that one ray does not throw over
//! (`shaders/mirrored_calm.hlsl`, which says what keeps it from smearing).
//!
//! The engine takes the picture of the frame before as its own history, and must not get ours: what is mirrored on curved things would run. So its picture is
//! kept aside, and put back behind its step for rays without a hit, which comes before it reads that history ([`Step::Misses`]). Should that step not run,
//! ours ends for this run and says so.
//!
//! From our own Classic engine (`crates/xiaohu-gpu/src/refl_calm.rs`, GPL-3.0-or-later): its form `on`, without the longer one for rough floors.
//! 28 bytes a pixel for each of the two pictures: at 1704x960 about 44 MiB each. With ray tracing alone, and not where Ray Reconstruction takes the rays.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, Weak};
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

/// Whose picture it is: floors, paint and walls, or what one sees through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Of {
    Surfaces = 0,
    Glass = 1,
}

/// What a program of the engine's says to us.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// Its table has how rough the surfaces are; their picture is finished by a later program.
    Rough,
    /// A picture is finished.
    Finished(Of),
    /// Rays without a hit got their light: nobody has read the picture before yet.
    Misses,
}

/// `CS_TemporalResolve2_Opaque_FrameStatistics`, `CS_Refl_PostFilter_B`, `CS_TemporalResolve1_Alpha`, `CS_RayMiss`.
const STEPS: [(u64, Step); 4] = [
    (0x7188_3e40_620a_567a, Step::Rough),
    (0x6fad_2980_c277_4c90, Step::Finished(Of::Surfaces)),
    (0x3499_2f2b_65a7_89a5, Step::Finished(Of::Glass)),
    (0x06bb_6e72_8c7c_99bf, Step::Misses),
];

pub(super) fn after(hash: u64) -> Option<Step> {
    STEPS.iter().find(|(of, _)| *of == hash).map(|(_, step)| *step)
}

/// Where things are, as a root parameter and an entry of its table: how rough the surfaces are (of the first program), and how all of them moved.
const ROUGH: (u8, u32) = (1, 11);
const MOVED: (u8, u32) = (0, 66);

impl Of {
    /// The picture, as its last program writes it.
    fn picture(self) -> (u8, u32) {
        match self {
            Of::Surfaces => (1, 6),
            Of::Glass => (1, 19),
        }
    }
    /// How far away things are: the scene, or the glass by itself, which has it in its second number.
    fn depth(self) -> (u8, u32) {
        match self {
            Of::Surfaces => (0, 94),
            Of::Glass => (0, 117),
        }
    }
}

const CALM: &[u8] = include_bytes!("../../../shaders/mirrored_calm.dxil");
const COPY: &[u8] = include_bytes!("../../../shaders/mirrored_calm_copy.dxil");
/// Of the constant `known` in the shader.
const KNOWS_ROUGH: u32 = 1;
const SECOND_NUMBER: u32 = 2;
const COLOUR: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
const WORD: DXGI_FORMAT = DXGI_FORMAT_R32_UINT;
/// The engine's light in 9, 9, 9 and 5 bits, as a word.
const PACKED: u32 = 42;
/// So many frames may lie between two pictures of which the second takes the light of the first. (The count goes on beside the recording.)
const APART: u64 = 2;
/// So many pictures may be ours without one put back between them.
const NEVER_BACK: u32 = 8;

/// The programs are there. (Their files are empty until somebody compiles them.)
pub(super) fn compiled() -> bool {
    !CALM.is_empty() && !COPY.is_empty()
}

struct Textures {
    /// Light, how far away it is and how many frames are in it, in turns.
    colour: [ID3D12Resource; 2],
    meta: [ID3D12Resource; 2],
    /// The engine's picture as it made it.
    kept: ID3D12Resource,
}

struct History {
    size: [u32; 2],
    textures: Textures,
    turn: usize,
    /// The frame of the last picture, and which texture of the engine's has ours.
    last: Option<u64>,
    image: Weak<Tex>,
    /// So many pictures since one was put back.
    alone: u32,
}

impl History {
    /// Whether `now` is the frame behind the last picture's, or as good as that.
    fn follows(&self, now: u64) -> bool {
        self.last.is_some_and(|last| now.checked_sub(last).is_some_and(|gap| gap <= APART))
    }
}

struct Kept {
    calm: Option<Pass>,
    copy: Option<Pass>,
    histories: [Option<History>; 2],
    /// How rough the surfaces are, and of which frame.
    rough: Option<(Weak<Tex>, u64)>,
    /// Those that lists on their way may still use.
    left: Vec<(Instant, Textures)>,
}

// SAFETY: D3D12's objects are free-threaded.
unsafe impl Send for Kept {}

static KEPT: Mutex<Kept> = Mutex::new(Kept { calm: None, copy: None, histories: [None, None], rough: None, left: Vec::new() });
/// The engine's picture could not be put back: it stays the engine's from then on.
static GIVEN_UP: AtomicBool = AtomicBool::new(false);

/// All there are, for [`super::takes`].
pub(super) fn takes() -> Vec<ID3D12Resource> {
    let all = crate::render::reset::at_once(&KEPT, |kept| {
        let histories = kept.histories.iter_mut().filter_map(Option::take).map(|h| h.textures);
        histories.chain(kept.left.drain(..).map(|(_, old)| old)).flat_map(|t| t.colour.into_iter().chain(t.meta).chain([t.kept])).collect::<Vec<_>>()
    });
    all.unwrap_or_default()
}

pub(super) struct Mirrored<'a> {
    pub(super) of: Of,
    pub(super) image: &'a Arc<Tex>,
    pub(super) depth: &'a Tex,
    pub(super) moved: &'a Tex,
    pub(super) rough: Option<&'a Tex>,
    pub(super) frame: u64,
}

impl Mirrored<'_> {
    /// Whether the textures are as large as each other, and of the kinds the programs take.
    pub(super) fn fits(&self) -> Result<(), String> {
        let of = size(self.image);
        if of.contains(&0) || size(self.depth) != of || size(self.moved) != of {
            return Err(format!("the picture is {of:?}, its depth {:?} and how it moved {:?}", size(self.depth), size(self.moved)));
        }
        if [true, false].iter().any(|&written| self.image.view_format(PACKED, written, 0) != Some(PACKED)) {
            return Err("its picture is of another format".into());
        }
        Ok(())
    }
}

fn copies<'a>(copy: &'a mut Option<Pass>, device: &ID3D12Device) -> Result<&'a mut Pass, String> {
    if copy.is_none() {
        *copy = Some(Pass::new(device, COPY, 1, 1, 1)?);
    }
    copy.as_mut().ok_or_else(|| "no program".into())
}

/// Records it; all textures are at home, before and after.
pub(super) fn record(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, m: &Mirrored) -> Result<(), String> {
    clock::part("what surfaces mirror held steady");
    let (of, at) = (size(m.image), m.of as usize);
    let mut kept = held(&KEPT);
    let Kept { calm, copy, histories, left, .. } = &mut *kept;
    let history = &mut histories[at];
    left.retain(|(since, _)| since.elapsed() < Duration::from_secs(5));
    if history.as_ref().is_some_and(|h| h.size != of) {
        left.extend(history.take().map(|h| (Instant::now(), h.textures)));
    }
    if history.is_none() {
        let [a, b] = [(); 2].map(|()| texture(device, of, COLOUR));
        let [c, d, kept] = [(); 3].map(|()| texture(device, of, WORD));
        let textures = Textures { colour: [a?, b?], meta: [c?, d?], kept: kept? };
        *history = Some(History { size: of, textures, turn: 0, last: None, image: Weak::new(), alone: 0 });
    }
    if calm.is_none() {
        *calm = Some(Pass::new(device, CALM, 4, 6, 3)?);
    }
    let copy = copies(copy, device)?;
    let (Some(calm), Some(h)) = (calm, history) else { return Err("no program".into()) };
    if h.alone >= NEVER_BACK {
        GIVEN_UP.store(true, Relaxed);
        return Err("the engine's own picture is not asked for again where it should be".into());
    }

    let own = |t: &Tex| t.view_format(0, false, 0).map(|f| DXGI_FORMAT(f as i32));
    let (depth, moved) = (own(m.depth).ok_or("its depth cannot be read")?, own(m.moved).ok_or("how it moved cannot be read")?);
    let rough = m.rough.filter(|t| size(t) == of).and_then(|t| Some((&t.resource, own(t)?)));
    let known = if rough.is_some() { KNOWS_ROUGH } else { 0 } | if m.of == Of::Glass { SECOND_NUMBER } else { 0 };
    let words = [of[0], of[1], u32::from(h.follows(m.frame)), known];
    let (read, write) = (h.turn, 1 - h.turn);
    let (t, image) = (&h.textures, &m.image.resource);

    turn(list, &t.kept, Is::Home, Is::Written);
    copy.run(device, list, &[0], &[Some((image, WORD))], &[(&t.kept, WORD)], of.map(|s| s.div_ceil(8)));
    turn(list, &t.kept, Is::Written, Is::Read);
    let writes = [(image, WORD), (&t.colour[write], COLOUR), (&t.meta[write], WORD)];
    writes.iter().for_each(|t| turn(list, t.0, Is::Home, Is::Written));
    let reads = [Some((&m.depth.resource, depth)), Some((&m.moved.resource, moved)), rough, Some((&t.colour[read], COLOUR)), Some((&t.meta[read], WORD)), Some((&t.kept, WORD))];
    calm.run(device, list, &words, &reads, &writes, of.map(|s| s.div_ceil(16)));
    writes.iter().for_each(|t| turn(list, t.0, Is::Written, Is::Home));
    turn(list, &t.kept, Is::Read, Is::Home);
    h.turn = write;
    h.last = Some(m.frame);
    h.image = Arc::downgrade(m.image);
    h.alone += 1;
    Ok(())
}

/// The engine's texture that has ours since the frame before.
fn to_put_back(of: Of, frame: u64) -> Option<Arc<Tex>> {
    held(&KEPT).histories[of as usize].as_ref().filter(|h| h.follows(frame))?.image.upgrade()
}

/// The engine's picture as it made it, into its texture again. (Twice is as good as once: nobody has written there since. By which thread and in which order lists
/// are recorded does not matter then.)
pub(super) fn put_back(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, of: Of, image: &Tex) -> Result<(), String> {
    let mut kept = held(&KEPT);
    let Kept { copy, histories, .. } = &mut *kept;
    let Some(h) = histories[of as usize].as_mut().filter(|h| h.size == size(image)) else { return Ok(()) };
    let copy = copies(copy, device)?;
    turn(list, &image.resource, Is::Home, Is::Written);
    copy.run(device, list, &[0], &[Some((&h.textures.kept, WORD))], &[(&image.resource, WORD)], h.size.map(|s| s.div_ceil(8)));
    turn(list, &image.resource, Is::Written, Is::Home);
    h.alone = 0;
    Ok(())
}

/// Nothing is known of a picture before.
#[cfg(test)]
pub(super) fn forget() {
    held(&KEPT).histories = [None, None];
}

/// Whether there is anything to do: with ray tracing, and until it was given up.
pub(super) fn may() -> bool {
    compiled() && super::super::light::rays() && !GIVEN_UP.load(Relaxed)
}

impl Recorder {
    /// Behind one of [`STEPS`]. None: there was nothing to record.
    ///
    /// # Safety
    /// As [`Recorder::smooth`].
    pub(super) unsafe fn hold_mirrored(&mut self, pipe: Pipe, step: Step) -> Option<Result<(), String>> {
        let r = self.shared();
        let frame = r.space.frames();
        let mut seen = |(slot, entry): (u8, u32)| {
            // SAFETY: the caller's.
            match unsafe { self.says(pipe, slot, entry) } {
                Some(Says::Shader { resource, .. } | Says::Unordered { resource, .. }) => r.textures.get(resource.object),
                _ => None,
            }
        };
        let mut done = Err("there is no list".to_owned());
        match step {
            Step::Rough => {
                held(&KEPT).rough = seen(ROUGH).map(|t| (Arc::downgrade(&t), frame));
                return None;
            }
            Step::Misses => {
                let of = match self.whose_misses(pipe) {
                    0 => Of::Surfaces,
                    1 => Of::Glass,
                    // (Water has its own, `water.rs`.)
                    _ => return None,
                };
                let image = to_put_back(of, frame)?;
                // SAFETY: the caller's.
                unsafe {
                    self.aside(std::slice::from_ref(&image), |list| {
                        rays::barrier(list);
                        done = put_back(&r.device, list, of, &image);
                    })
                };
            }
            Step::Finished(of) => {
                let Some(image) = seen(of.picture()) else { return Some(Err("its picture is not found".into())) };
                let Some(depth) = seen(of.depth()) else { return Some(Err("how far away things are is not found".into())) };
                let Some(moved) = seen(MOVED) else { return Some(Err("how things moved is not found".into())) };
                let rough = held(&KEPT).rough.as_ref().filter(|(_, of)| frame.abs_diff(*of) <= APART).and_then(|(t, _)| t.upgrade()).filter(|_| of == Of::Surfaces);
                let m = Mirrored { of, image: &image, depth: &depth, moved: &moved, rough: rough.as_deref(), frame };
                if let Err(why) = m.fits() {
                    return Some(Err(why));
                }
                let all: Vec<Arc<Tex>> = [Some(&image), Some(&depth), Some(&moved), rough.as_ref()].into_iter().flatten().cloned().collect();
                // SAFETY: the caller's.
                unsafe {
                    self.aside(&all, |list| {
                        rays::barrier(list);
                        done = record(&r.device, list, &m);
                    })
                };
            }
        }
        Some(done)
    }
}