//! What the card writes into a buffer and the engine's processor reads ("What the processor reads" in docs/PC_RENDER.md).
//!
//! The engine keeps such a buffer several times over, in a ring: the card writes one, the engine notes the frame when the card's work on it is all
//! recorded ([`stamped`]), and looks into it some frames later. Here both see the title's own memory where that is shown to the card in place, so the
//! card's programs reach over the bus for every word. For most of these buffers that is nothing; but the bounds of the particles' emitters (512 of 28
//! bytes, three times) take seven atomic additions and comparisons for each particle, and in a storm the program that moves the particles
//! (`660814153af43185`) waits for the bus longer than it works.
//!
//! So those three get memory of the card's ([`alone`]), and their bytes come back: a copy in our list right behind the engine's note, and from there to the
//! engine's memory when the card is through with that list. That is no later than the engine could count on: it has no fence for them, only frames
//! that passed. The same is done for a buffer of such a ring that has memory of the card's because it shares 64 KiB with some; nothing came back of those.
//!
//! **Off until it is measured** (`XIAOHU_NATIVE_PC_RINGS=1`): it is chosen when a buffer is made, so it does not take turns in a run.
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use windows::Win32::Graphics::Direct3D12::*;

use super::{hooks, sheet};
use crate::engine::parts::RINGS;
use crate::title::get;

/// Bytes of a place for one copy, and how many there are: a few rings, three or four frames each until the card is through with them.
const PLACE: usize = 64 << 10;
const PLACES: usize = 64;

/// Whether a buffer both use is better off in the card's memory: the bounds of the particles' emitters. (The engine keeps other things in the upper
/// bits of a stride.)
pub(super) fn alone(count: u32, stride: u16, bind: u16) -> bool {
    // (Only where [`stamped`] is in place: without it nothing would come back.)
    ORIGINAL.load(Acquire) != 0 && bounds(count, stride, bind)
}

fn bounds(count: u32, stride: u16, bind: u16) -> bool {
    (count, stride & 0xfff, bind) == (512, 28, 0x88)
}

/// A copy on its way.
struct Going {
    list: usize,
    place: usize,
    /// None: nobody wants it any more. The card may still write its place, so that is free only when the list is through.
    object: Option<usize>,
    to: usize,
    len: usize,
}

struct Places {
    free: Vec<usize>,
    going: Vec<Going>,
}

struct Rings {
    /// Memory the card copies into and the processor reads.
    buffer: Option<ID3D12Resource>,
    seen: usize,
    places: Mutex<Places>,
    /// How many are going: nearly every list and every buffer that goes has none of them, and looks here alone.
    going: AtomicUsize,
    back: AtomicU64,
    /// Those that had no place, or do not fit in one: the engine keeps what it had.
    left_out: AtomicU64,
}

impl Rings {
    fn over(buffer: Option<ID3D12Resource>, seen: usize) -> Rings {
        let places = Mutex::new(Places { free: (0..PLACES).rev().collect(), going: Vec::with_capacity(PLACES) });
        Rings { buffer, seen, places, going: AtomicUsize::new(0), back: AtomicU64::new(0), left_out: AtomicU64::new(0) }
    }

    fn new(device: &ID3D12Device) -> Result<Rings, String> {
        let buffer = sheet::buffer(device, (PLACE * PLACES) as u64, D3D12_HEAP_TYPE_READBACK)?;
        let mut seen = std::ptr::null_mut();
        // SAFETY: a buffer of ours in memory the processor reads; it stays mapped as long as it lives.
        unsafe { buffer.Map(0, None, Some(&mut seen)) }.map_err(crate::d3d::err("what the card wrote, for the processor"))?;
        Ok(Rings::over(Some(buffer), seen as usize))
    }

    fn places(&self) -> MutexGuard<'_, Places> {
        self.places.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A place for the bytes of `object` that list number `list` copies, as an offset. A copy to the same address in the same list before it is not
    /// wanted any more: what the card wrote last counts.
    fn take(&self, list: usize, object: usize, to: usize, len: usize) -> Option<usize> {
        let mut p = self.places();
        let place = if len <= PLACE { p.free.pop() } else { None };
        let Some(place) = place else {
            self.left_out.fetch_add(1, Relaxed);
            return None;
        };
        p.going.iter_mut().filter(|g| g.list == list && g.to == to).for_each(|g| g.object = None);
        p.going.push(Going { list, place, object: Some(object), to, len });
        self.going.store(p.going.len(), Release);
        Some(place * PLACE)
    }

    /// Nothing is written to the memory of `object` from here on.
    fn gone(&self, object: usize) {
        if self.going.load(Acquire) != 0 {
            self.places().going.iter_mut().filter(|g| g.object == Some(object)).for_each(|g| g.object = None);
        }
    }

    /// The card is through with a list, or it never `ran`. (The lock is held while bytes are written: [`Self::gone`] does not come back meanwhile, and
    /// behind it the engine may give the memory to somebody else.)
    fn finish(&self, list: usize, ran: bool) {
        if self.going.load(Acquire) == 0 {
            return;
        }
        let mut p = self.places();
        let Places { free, going } = &mut *p;
        going.retain(|g| {
            if g.list != list {
                return true;
            }
            if ran && g.object.is_some() {
                // SAFETY: the card is through with the place, and the engine's memory is there as long as its object is ([`Self::gone`]).
                unsafe { std::ptr::copy_nonoverlapping((self.seen + g.place * PLACE) as *const u8, g.to as *mut u8, g.len) };
                self.back.fetch_add(1, Relaxed);
            }
            free.push(g.place);
            false
        });
        self.going.store(going.len(), Release);
    }
}

static ALL: OnceLock<Option<Rings>> = OnceLock::new();

fn all() -> Option<&'static Rings> {
    ALL.get().and_then(Option::as_ref)
}

/// Where list number `list` copies the `len` bytes to that the engine's processor finds at `to` once the card is through with it. `None`: there is no room.
pub(super) fn place(device: &ID3D12Device, list: usize, object: usize, to: u64, len: u64) -> Option<(&'static ID3D12Resource, u64)> {
    let made = || Rings::new(device).inspect_err(|why| tracing::warn!("PC renderer: nothing comes back from the card's buffers: {why}")).ok();
    let r = ALL.get_or_init(made).as_ref()?;
    let at = r.take(list, object, to as usize, len as usize)?;
    Some((r.buffer.as_ref()?, at as u64))
}

/// The card is through with a list of ours.
pub(super) fn landed(list: usize) {
    if let Some(r) = all() {
        r.finish(list, true);
    }
}

/// A list of ours never ran.
pub(super) fn wasted(list: usize) {
    if let Some(r) = all() {
        r.finish(list, false);
    }
}

/// A buffer object is gone, or gets other memory.
pub(super) fn gone(object: usize) {
    if let Some(r) = all() {
        r.gone(object);
    }
}

/// For the log: how many came back, and how many found no room.
pub(super) fn line() -> String {
    all().map_or_else(String::new, |r| format!("; {} came back from the card for the processor, {} had no room", r.back.load(Relaxed), r.left_out.load(Relaxed)))
}

/// In a ring: its buffers, four at the most, and the number of the one in use, with more in the upper bits.
const BUFFERS: usize = 0;
const NOW: usize = 0x50;
/// How it is read; with this bit there is one buffer, and the engine waits for the card at once (`+0x53f19c6`).
const HOW: usize = 0x54;
const AT_ONCE: u8 = 8;

/// The engine's function [`stamped`] watches, and how it begins: whole instructions, none relative to where it lies.
const STAMPED: usize = 0x53F_1950;
const ENTRY: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28];

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// The engine's: the card's work on the buffer of the ring in use is recorded, all of it.
extern "system" fn stamped(ring: usize, ctx: usize) -> usize {
    let comes_back = || {
        // SAFETY: the engine's ring, alive for the call.
        let object = unsafe { get::<usize>(ring + BUFFERS + 8 * (get::<u32>(ring + NOW) & 3) as usize) };
        if object != 0 {
            hooks::ring_written(ctx, object);
        }
    };
    // Of a ring of one the engine sends the work off in there and waits for the card: the copy has to be recorded before.
    // SAFETY: as above.
    let at_once = unsafe { get::<u8>(ring + HOW) } & AT_ONCE != 0;
    if at_once {
        comes_back();
    }
    // SAFETY: what the detour left of the engine's function, called with what it was called with.
    let done = unsafe { std::mem::transmute::<usize, extern "system" fn(usize, usize) -> usize>(ORIGINAL.load(Acquire))(ring, ctx) };
    if !at_once {
        comes_back();
    }
    done
}

/// If it fails these buffers lie where they always did.
///
/// # Safety
/// `base` is where the game's program is mapped, of the build this is for, and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    if !RINGS.wanted() {
        return;
    }
    // SAFETY: the engine's function, compared with how it begins; ours takes and gives the same.
    match unsafe { xiaohu_native_loader::detour(base + STAMPED, ENTRY, &[], stamped as *const () as usize, &ORIGINAL) } {
        Ok(()) => RINGS.is_there("the bounds of the particles' emitters lie in the card's memory"),
        Err(e) => {
            ORIGINAL.store(0, Release);
            RINGS.is_not(&format!("the end of what the card writes for the processor, title+{STAMPED:#x}: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_bounds_of_the_particles_are_the_cards_alone() {
        assert!(bounds(512, 28, 0x88) && bounds(512, 0x1000 | 28, 0x88));
        for (count, stride, bind) in [(3584, 4, 0x88), (512, 28, 0x188), (511, 28, 0x88), (512, 32, 0x88)] {
            assert!(!bounds(count, stride, bind), "{count} of {stride}, {bind:#x}");
        }
    }

    #[test]
    fn bytes_come_back_when_their_list_is_through_and_only_then() {
        let mut card = vec![0u8; PLACE * PLACES];
        let r = Rings::over(None, card.as_mut_ptr() as usize);
        // SAFETY (both): memory of this test's.
        let write = |at: usize, value: u8| unsafe { std::ptr::write_bytes((r.seen + at) as *mut u8, value, 16) };
        let mut memory = [[0u8; 16]; 4];
        let to = memory.each_mut().map(|m| m.as_mut_ptr() as usize);
        let read = |n: usize| unsafe { *(to[n] as *const [u8; 16]) };
        // Two lists are on their way at once, and one of them ends.
        write(r.take(7, 1, to[0], 16).unwrap(), 1);
        write(r.take(8, 2, to[1], 16).unwrap(), 2);
        r.finish(7, true);
        assert_eq!((read(0), read(1)), ([1; 16], [0; 16]));
        // A list that never ran, and a buffer that went before the card was through: nothing is written.
        write(r.take(9, 3, to[2], 16).unwrap(), 3);
        write(r.take(10, 4, to[3], 16).unwrap(), 4);
        r.finish(9, false);
        r.gone(4);
        (8..=10).for_each(|list| r.finish(list, true));
        assert_eq!([1, 2, 3].map(read), [[2; 16], [0; 16], [0; 16]]);
        // The same address twice in a list: the later one counts, and each has a place of its own.
        let first = r.take(7, 1, to[0], 16).unwrap();
        let last = r.take(7, 1, to[0], 16).unwrap();
        assert_ne!(first, last);
        write(first, 5);
        write(last, 6);
        r.finish(7, true);
        assert_eq!((read(0), r.back.load(Relaxed), r.going.load(Relaxed)), ([6; 16], 3, 0));
        // Every place is free again. What finds none, or is too large, is left out.
        assert_eq!(r.places().free.len(), PLACES);
        assert_eq!(r.take(1, 1, to[0], PLACE + 1), None);
        for n in 0..PLACES {
            assert!(r.take(n, 1, to[0], PLACE).is_some());
        }
        assert_eq!((r.take(PLACES, 1, to[0], 16), r.left_out.load(Relaxed)), (None, 2));
    }

    /// Somebody else has the object and its address now; the old list still writes, but only its own place.
    #[test]
    fn a_place_is_nobody_elses_until_its_list_is_through() {
        let mut card = vec![0u8; PLACE * PLACES];
        let r = Rings::over(None, card.as_mut_ptr() as usize);
        let mut out = [0u8; 4];
        let to = out.as_mut_ptr() as usize;
        let old = r.take(1, 7, to, 4).unwrap();
        r.gone(7);
        let new = r.take(2, 7, to, 4).unwrap();
        assert_ne!(new, old);
        // SAFETY (both): memory of this test's.
        unsafe {
            std::ptr::write_bytes((r.seen + new) as *mut u8, 2, 4);
            std::ptr::write_bytes((r.seen + old) as *mut u8, 1, 4);
        }
        r.finish(2, true);
        r.finish(1, true);
        // SAFETY: as above.
        assert_eq!(unsafe { *(to as *const [u8; 4]) }, [2; 4]);
        assert_eq!((r.back.load(Relaxed), r.places().free.len()), (1, PLACES));
    }

    /// Behind [`Rings::gone`] nothing more is written, whatever ends at that moment.
    #[test]
    fn a_buffer_that_goes_is_left_alone_from_then_on() {
        let mut card = vec![7u8; PLACE * PLACES];
        let r = Rings::over(None, card.as_mut_ptr() as usize);
        let sync = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for list in 0..200 {
                    sync.wait();
                    r.finish(list, true);
                    sync.wait();
                }
            });
            let mut out = vec![0u8; PLACE];
            for list in 0..200 {
                assert!(r.take(list, 1, out.as_mut_ptr() as usize, PLACE).is_some());
                sync.wait();
                r.gone(1);
                out.fill(3);
                sync.wait();
                assert!(out.iter().all(|&b| b == 3), "{list}");
            }
        });
    }

    #[test]
    fn the_cards_copy_comes_back() {
        let Some(gpu) = crate::render::testgpu::Gpu::get() else { return };
        let r = Rings::new(&gpu.device).unwrap();
        let mut out = [0u8; 64];
        let to = out.as_mut_ptr() as usize;
        let at = r.take(7, 1, to, 64).unwrap();
        gpu.write_buffer(r.buffer.as_ref().unwrap(), at as u64, &[2; 64]);
        r.finish(7, true);
        // SAFETY: memory of this test's.
        assert_eq!(unsafe { *(to as *const [u8; 64]) }, [2; 64]);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}
