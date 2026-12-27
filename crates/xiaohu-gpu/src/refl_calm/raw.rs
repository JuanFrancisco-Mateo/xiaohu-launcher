//! What DLSS Ray Reconstruction gets of the title's ray-traced reflections
//! (`crate::dlss_rr`, `crate::reflections` at reconstructed), laid behind
//! [`after`](super::after) while it runs.
//!
//! Its network cleans a noisy picture and wants it that way: what a cleaner of
//! ours or the title's has been over is soft where a mirror moves, and it keeps
//! the softness. So there each pixel gets a ray of the frame as it is. A mirror
//! that stands and every rough surface keep the calmed picture: that holds the
//! rays of many frames, while the title's come in a pattern that begins anew
//! every eight frames, and what does not change the network takes for detail
//! (NVIDIA's guide, 3.5: samples that are independent of one another).
//! On a grainy mirror (wet asphalt) half of the pixel stays the calmed picture's
//! and a ray that met a lamp by chance is held to what is around it: the network
//! keeps such points, and they jump about.
//!
//! Besides the picture it wants to know, without noise:
//! - how far behind the surface what is mirrored lies ([`Guides::lengths`]),
//!   from which it reckons how that moves when the camera does. What a rough
//!   surface shows is told to lie on it: its rays are of another length every
//!   frame, and the picture would boil;
//! - the normal and the roughness the rays had ([`Guides::lobes`]). Of car paint
//!   the title sends them off the clear coat, while the G-buffer's roughness is
//!   the paint's below it: with that it would blur the mirror.
//!
//! The calmed picture and its history go on underneath, and the title's own
//! image is put back ahead of its next resolve as ever ([`restore`](super::restore)):
//! a frame without this pass shows the calmed picture again.
//!
//! Glass comes without guides of its own: those of what lies behind it stay.

use std::sync::atomic::{AtomicU8, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::s;

use super::{HISTORIES, KNOWN_ROUGHNESS, PACKED, Rays, Target, Textures, follows, run, written};
use crate::host::{HostList, host};

const SHADER: &str = include_str!("raw.hlsl");

/// The slots of the title's heap [`lay`] needs for the opaque surfaces beside
/// those of [`after`](super::after).
pub(crate) const SLOTS: usize = 2;

/// Which pixels get a ray (the shader's `feed`): none, those of mirrors that
/// move, every one.
const MOVING: u8 = 1;
static FEED: AtomicU8 = AtomicU8::new(MOVING);

/// For a comparison inside a run (`crate::frameplan`, `refl_feed`).
pub(crate) fn ask_feed(name: &str) -> bool {
    let Some(feed) = ["calm", "moving", "rays"].iter().position(|n| n.eq_ignore_ascii_case(name)) else {
        return false;
    };
    FEED.store(feed as u8, Relaxed);
    true
}

/// The shader's constants, in its packing.
#[repr(C)]
#[derive(Clone, Copy)]
struct Constants {
    size: [u32; 2],
    channel: u32,
    known: u32,
    feed: u32,
    frame: u32,
    unused: [u32; 2],
}
const CONSTANTS: u32 = (size_of::<Constants>() / 4) as u32;
/// The shader's `known` beside [`KNOWN_ROUGHNESS`].
const KNOWN_LENGTHS: u32 = 2;

struct Pass {
    root: ID3D12RootSignature,
    half_grid: ID3D12PipelineState,
    whole_grid: ID3D12PipelineState,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

static READY: OnceLock<Option<Pass>> = OnceLock::new();

fn make(device: &ID3D12Device) -> windows::core::Result<Pass> {
    let compile = |entry| crate::host::compile(SHADER, entry, s!("cs_5_1"));
    let half_grid = compile(s!("half_grid"))?;
    let whole_grid = compile(s!("whole_grid"))?;
    let root = crate::root_sig_fallback::create_root_signature_or_text(device, &half_grid, SHADER)?;
    let pipeline = |code: &[u8], what: &str| {
        let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            // SAFETY: a borrowed pointer the description never releases.
            pRootSignature: unsafe { std::mem::transmute_copy(&root) },
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
            ..Default::default()
        };
        // SAFETY: `root` and `code` live through the call.
        crate::host::own_pipeline(unsafe { device.CreateComputePipelineState(&desc) }, what)
    };
    Ok(Pass {
        half_grid: pipeline(&half_grid, "reflections, rays for Ray Reconstruction")?,
        whole_grid: pipeline(&whole_grid, "reflections, rays for Ray Reconstruction (glass)")?,
        root,
    })
}

/// Makes the pipelines on the calling thread, once (Ray Reconstruction's own
/// thread, `crate::dlss_rr`).
pub(crate) fn make_ahead(device: &ID3D12Device) {
    READY.get_or_init(|| {
        make(device)
            .inspect_err(|error| tracing::warn!(%error, "reflections: the pass for Ray Reconstruction is unavailable; it gets the calmed picture"))
            .ok()
    });
}

/// What the network is told of the opaque surfaces' reflections, of the
/// picture's size. Both rest in the common layout.
pub(crate) struct Guides {
    size: [u32; 2],
    /// Metres from the surface to what it mirrors, 16-bit floats: 0 where
    /// nothing is known, 65,504 where there is no surface.
    pub(crate) lengths: ID3D12Resource,
    /// The rays' normal and roughness as the title packs them (a byte each, the
    /// roughness highest), all ones where nothing is known.
    pub(crate) lobes: ID3D12Resource,
}
// SAFETY: D3D12 objects are free-threaded; the fields are never changed.
unsafe impl Send for Guides {}
// SAFETY: as above.
unsafe impl Sync for Guides {}

/// The guides and the frame they were last written in.
static GUIDES: Mutex<Option<(Arc<Guides>, u64)>> = Mutex::new(None);

/// This frame's guides for a picture of `size`, if a pass has written them.
pub(crate) fn guides(size: [u32; 2]) -> Option<Arc<Guides>> {
    let guides = GUIDES.lock().unwrap_or_else(|e| e.into_inner());
    let (guides, frame) = guides.as_ref()?;
    (guides.size == size && follows(*frame, crate::frame::current())).then(|| Arc::clone(guides))
}

/// Lets the guides go (the lists still running keep theirs).
pub(crate) fn release() {
    let gone = GUIDES.lock().unwrap_or_else(|e| e.into_inner()).take();
    drop(gone);
}

fn guides_to_write(device: &ID3D12Device, size: [u32; 2]) -> Option<Arc<Guides>> {
    let mut held = GUIDES.lock().unwrap_or_else(|e| e.into_inner());
    let frame = crate::frame::current();
    if let Some((guides, written)) = held.as_mut()
        && guides.size == size
    {
        *written = frame;
        return Some(Arc::clone(guides));
    }
    static FAILED: crate::later::Later = crate::later::Later::new();
    if FAILED.waits(frame) {
        return None;
    }
    let make = |format| Textures::one(device, size, format);
    let made = make(DXGI_FORMAT_R16_FLOAT).and_then(|lengths| Ok(Guides { size, lengths, lobes: make(PACKED)? }));
    let guides = made
        .inspect_err(|error| {
            if FAILED.failed(frame) {
                tracing::warn!(%error, "reflections: no memory for what Ray Reconstruction is told of them");
            }
        })
        .ok()?;
    FAILED.made();
    let guides = Arc::new(guides);
    *held = Some((Arc::clone(&guides), frame));
    Some(guides)
}

/// The textures of `target` if the pass just recorded on `list` had the frame's
/// own rays in them; said once a pass.
fn laid(target: Target, list: u64) -> Option<Arc<Textures>> {
    let mut histories = HISTORIES.lock().unwrap_or_else(|e| e.into_inner());
    let h = histories[target as usize].as_mut()?;
    (h.laid.take() == Some(list) && h.textures.mine.is_some()).then(|| Arc::clone(&h.textures))
}

/// Right behind [`after`](super::after) for `target` on `list`: the frame's rays
/// into the title's `image`, where they are the better picture, and for the
/// opaque surfaces the guides. The handles are the title's (as `after` has
/// them); `image_slot` and `mine_slot` are the slots `after` has put the image and the frame's
/// rays in, `free` two more of the same heap, for the opaque surfaces. Replaces
/// the list's compute root signature and pipeline; false if it recorded nothing.
pub(crate) fn lay(
    list: &HostList,
    heap: &crate::descriptor::host::HostHeap,
    target: Target,
    image: &ID3D12Resource,
    [depth, vectors]: [D3D12_GPU_DESCRIPTOR_HANDLE; 2],
    rays: Rays,
    [image_slot, mine_slot]: [u32; 2],
    free: Option<[u32; SLOTS]>,
) -> bool {
    let Some(textures) = laid(target, list.id()) else { return false };
    let Some(host) = host() else { return false };
    let Some(Some(pass)) = READY.get() else { return false };
    let whole = target.grid() == 1;
    // SAFETY: a live resource.
    let desc = unsafe { image.GetDesc() };
    let size = [desc.Width as u32, desc.Height];
    if textures.size != size || whole != (target == Target::Glass) {
        return false;
    }
    let guides = if whole {
        None
    } else {
        let (Some(guides), Some([lengths, lobes])) = (guides_to_write(&host.device, size), free) else { return false };
        heap.uav_2d_at(lengths, &guides.lengths, DXGI_FORMAT_R16_FLOAT, 0);
        heap.uav_2d_at(lobes, &guides.lobes, PACKED, 0);
        Some((guides, [lengths, lobes]))
    };
    let surfaces = rays.surfaces.filter(|_| rays.surfaces_size == size);
    static FRAME: AtomicU32 = AtomicU32::new(0);
    let constants = Constants {
        size,
        channel: target.depth().1,
        known: (if surfaces.is_some() { KNOWN_ROUGHNESS } else { 0 }) | (if rays.lengths.is_some() { KNOWN_LENGTHS } else { 0 }),
        feed: u32::from(FEED.load(Relaxed)),
        frame: FRAME.fetch_add(1, Relaxed),
        unused: [0; 2],
    };
    // (What is not known the shader does not read: any view of its kind.)
    let reads = [depth, vectors, surfaces.unwrap_or(depth), rays.lengths.map_or(depth, |(hits, _)| hits), heap.gpu_handle(mine_slot)];
    let used = guides.as_ref().map(|(g, _)| written([&g.lengths, &g.lobes]));
    crate::cardzones::own(list, "layer: rays for Ray Reconstruction");
    crate::barriers::drop_covered::opaque(list);
    if let Some([there, _]) = &used {
        crate::barriers::record_global(list, None, there);
    }
    let l = &list.list;
    // SAFETY: an open list with the title's heap set. The image is in the
    // layout `after` just wrote it in, what is read in one for reading; our
    // slots hold live textures the slots keep.
    unsafe {
        l.SetComputeRootSignature(&pass.root);
        l.SetComputeRoot32BitConstants(0, CONSTANTS, (&raw const constants).cast(), 0);
        for (at, table) in reads.into_iter().enumerate() {
            l.SetComputeRootDescriptorTable(1 + at as u32, table);
        }
        l.SetComputeRootDescriptorTable(6, heap.gpu_handle(image_slot));
        if let Some((_, slots)) = &guides {
            for (at, slot) in slots.iter().enumerate() {
                l.SetComputeRootDescriptorTable(7 + at as u32, heap.gpu_handle(*slot));
            }
        }
    }
    run(list, if whole { &pass.whole_grid } else { &pass.half_grid }, 8, size);
    if let Some([_, back]) = &used {
        crate::barriers::record_global(list, None, back);
    }
    static SAID: [std::sync::Once; 2] = [const { std::sync::Once::new() }; 2];
    SAID[target as usize].call_once(|| {
        tracing::info!(
            ?target,
            width = size[0],
            height = size[1],
            known = constants.known,
            feed = constants.feed,
            "reflections: the rays go to Ray Reconstruction as they are where a mirror moves"
        );
    });
    list.hold(Box::new((textures, guides.map(|(g, _)| g))));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shader_compiles_and_has_the_constants() {
        for entry in [s!("half_grid"), s!("whole_grid")] {
            let code = crate::host::compile(SHADER, entry, s!("cs_5_1"));
            assert!(code.is_ok(), "{:?}", code.err());
            crate::root_sig_fallback::assert_as_compiled(&code.unwrap(), SHADER);
        }
        let root = SHADER.lines().find(|l| l.starts_with("#define RS ")).expect("the root signature");
        assert!(root.contains(&format!("num32BitConstants={CONSTANTS},")));
        // The title's four views and the rays, the image, and [`SLOTS`] of the guides.
        assert_eq!(root.matches("DescriptorTable").count(), 6 + SLOTS);
    }

    #[test]
    fn the_feed_by_name() {
        assert!(!ask_feed("best"));
        for (number, name) in ["calm", "Moving", "rays"].into_iter().enumerate() {
            assert!(ask_feed(name));
            assert_eq!(usize::from(FEED.load(Relaxed)), number);
        }
        assert!(ask_feed("moving"));
        for (number, name) in ["CALM = 0", "MOVING = 1", "RAYS = 2"].into_iter().enumerate() {
            assert!(SHADER.contains(name), "{number} is the shader's");
        }
    }
}
