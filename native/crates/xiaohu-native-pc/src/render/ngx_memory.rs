//! What NVIDIA's library takes of the card for DLSS and its generated pictures, 300 to 700 MiB, stays there as long as what the engine draws into
//! (`docs/PC_RENDER.md`, "What goes first when the card is full").
//!
//! The library makes its textures itself, and they count as every texture does by itself: as those of the files, which Windows moves out of a full card
//! first. But they are read and written in every frame. Its public header has two functions a program may give it, which it then calls to make and to
//! let go its memory. Ours make the same, and it counts as pictures do.
//!
//! Off until a run has shown it (`XIAOHU_NATIVE_NGX_PRIORITY=1`).
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{IUnknown, Interface};

use super::card;
use super::dlss::Map;

type Allocate = unsafe extern "C" fn(*mut D3D12_RESOURCE_DESC, i32, *mut D3D12_HEAP_PROPERTIES, *mut *mut c_void);
type Release = unsafe extern "C" fn(*mut c_void);

static MADE: AtomicU64 = AtomicU64::new(0);
static GONE: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static SIZES: Mutex<Option<HashMap<usize, u64>>> = Mutex::new(None);

/// Exact bytes of card memory currently held by NGX resources allocated through our callbacks (`0` when callbacks are off).
pub(super) fn bytes() -> u64 {
    BYTES.load(Relaxed)
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on("XIAOHU_NATIVE_NGX_PRIORITY");
        if on {
            tracing::info!("DLSS: what it takes of the card counts as the game's pictures do");
        }
        on
    })
}

/// The feature that is about to be made with these parameters asks us for its memory.
pub(super) fn give(map: Map) {
    if on() {
        let (make, free): (Allocate, Release) = (allocate, release);
        map.pointer(c"ResourceAllocCallback", make as *const c_void);
        map.pointer(c"ResourceReleaseCallback", free as *const c_void);
    }
}

/// Makes what the library asks for as it would itself; nothing where the card refuses, which it takes as its own failure.
unsafe extern "C" fn allocate(desc: *mut D3D12_RESOURCE_DESC, state: i32, heap: *mut D3D12_HEAP_PROPERTIES, out: *mut *mut c_void) {
    if out.is_null() {
        return;
    }
    // SAFETY: the library's place for the answer, and its descriptions, which live for the call.
    let (desc, heap) = unsafe {
        out.write(std::ptr::null_mut());
        (desc.as_ref(), heap.as_ref())
    };
    let (Some(desc), Some(heap), Some(card)) = (desc, heap, card::get()) else { return };
    let make = || {
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: a plain creation by the library's own descriptions.
        unsafe { card.device.CreateCommittedResource(heap, D3D12_HEAP_FLAG_NONE, desc, D3D12_RESOURCE_STATES(state), None, &mut made) }.map(|()| made)
    };
    let made = match super::promise::again(make) {
        Ok(Some(made)) => made,
        refused => {
            tracing::warn!("DLSS: {}x{} of its own memory were refused: {:?}", desc.Width, desc.Height, refused.err());
            return;
        }
    };
    if heap.Type == D3D12_HEAP_TYPE_DEFAULT {
        card::stays_as_pictures(&card.device, &[&made]);
    }
    let size = if heap.Type == D3D12_HEAP_TYPE_DEFAULT || heap.Type == D3D12_HEAP_TYPE_GPU_UPLOAD {
        // SAFETY: plain size query on a valid description.
        unsafe { card.device.GetResourceAllocationInfo(0, &[*desc]) }.SizeInBytes
    } else {
        0
    };
    let raw = made.into_raw();
    if size > 0 {
        SIZES.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_with(HashMap::new).insert(raw as usize, size);
        BYTES.fetch_add(size, Relaxed);
    }
    MADE.fetch_add(1, Relaxed);
    // SAFETY: as above; the reference is the library's from here on.
    unsafe { out.write(raw) };
}

/// What it let go, and in which frame.
static LEFT: Mutex<VecDeque<(u64, Left, u64)>> = Mutex::new(VecDeque::new());
static FRAME: AtomicU64 = AtomicU64::new(0);
/// Frames after which no list uses it any more, as for textures of the engine's.
const FRAMES: u64 = 6;

struct Left(#[allow(dead_code, reason = "it is let go with this")] IUnknown);
// SAFETY: a resource of Direct3D's, which any thread may let go.
unsafe impl Send for Left {}

/// A frame ended, and the card is through with those before the last ones ([`super::ends`]).
pub(super) fn frame() {
    let now = FRAME.fetch_add(1, Relaxed) + 1;
    let gone: Vec<_> = {
        let mut left = LEFT.lock().unwrap_or_else(PoisonError::into_inner);
        let count = left.iter().take_while(|(since, ..)| since + FRAMES <= now).count();
        left.drain(..count).collect()
    };
    let freed: u64 = gone.iter().map(|(_, _, size)| *size).sum();
    if freed > 0 {
        BYTES.fetch_sub(freed, Relaxed);
    }
    GONE.fetch_add(gone.len() as u64, Relaxed);
}

/// The library asks while a feature is let go, some seconds behind the last list that used it, or whenever it likes: so the card is waited for.
unsafe extern "C" fn release(object: *mut c_void) {
    if !object.is_null() {
        let size = SIZES.lock().unwrap_or_else(PoisonError::into_inner).as_mut().and_then(|m| m.remove(&(object as usize))).unwrap_or(0);
        // SAFETY: the reference [`allocate`] gave it, given back.
        let left = Left(unsafe { IUnknown::from_raw(object) });
        LEFT.lock().unwrap_or_else(PoisonError::into_inner).push_back((FRAME.load(Relaxed), left, size));
    }
}

/// For the log; nothing where it made none.
pub(super) fn line() -> Option<String> {
    let [made, gone, bytes] = [&MADE, &GONE, &BYTES].map(|n| n.load(Relaxed));
    (made > 0).then(|| format!("DLSS has {} objects of ours ({} MiB, {made} made)", made.saturating_sub(gone), bytes >> 20))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_without_descriptions_makes_nothing() {
        let mut out = std::ptr::without_provenance_mut::<c_void>(8);
        // SAFETY: neither reads a description that is not there, nor writes to no place.
        unsafe {
            allocate(std::ptr::null_mut(), 0, std::ptr::null_mut(), &mut out);
            allocate(std::ptr::null_mut(), 0, std::ptr::null_mut(), std::ptr::null_mut());
            release(std::ptr::null_mut());
        }
        assert!(out.is_null());
    }
}
