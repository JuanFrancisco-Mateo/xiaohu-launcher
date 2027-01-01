//! Of which textures the title's processor can read what the card wrote ("What the processor reads" in docs/PC_RENDER.md).
//!
//! What the card writes into a texture that the title lays out row by row goes back to the title's memory at the frame's end
//! ([`super::recorder::Recorder::rows_in_place`]), over the bus, because there the title's processor reads it: the water's heights, the exposure, the
//! map of tracks. Most of it nobody reads: the working textures of the water's simulation have that layout only because the engine chose it.
//!
//! Who reads needs the address, and there are three ways to one:
//! * Whoever has the texture made gives the memory. Then he knows it, and the engine writes it down in its texture (+0x18).
//! * The engine takes the memory itself while it makes the object, and writes it down nowhere. Then only the object knows, which is ours, and it hears
//!   who asks it (`resources.rs`: the method for the address, and the one that opens it for the processor).
//! * The object is another texture's as well: then so is what is known of it.
//!
//! So every object counts as one whose address somebody has, except where the engine's function for a texture's memory took that itself. This is seen here,
//! behind the two calls of that function that make the engine's own textures. (Its third caller, `+0x325141`, counts as one who knows.)
//!
//! **On by itself** (`XIAOHU_NATIVE_PC_ROWS_ASKED=0`: off): the three ways are read out of the engine's code (`0x193_DE10` and all CPU texture readers
//! through `0x4fd2940`/`Map`/`GetGPUVirtualAddress`). [`super::textures::InPlace::wanted`] always copies tiny targets (<= 4 KiB) and the first 64 copies
//! of every target, and a texture somebody asks for later is brought at the next frame's end.
//!
//! **Who reads what is left** nobody knows: of memory that was given to the engine we see no reader, only that somebody may be one. `XIAOHU_NATIVE_PC_ROWS_LEDGER=1`
//! (off by itself; it changes neither copy nor picture) has the textures' line name what still goes back: size, format, how often it was copied since the line
//! before, how its address got out, and how often the object was asked for it since then ([`super::textures::Textures::line`]).
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use super::resources;
use crate::engine::parts::ROWS_ASKED;
use crate::title::get;

/// `bool create(texture, from)`: makes the object of a texture. `from`: what it begins with, its memory (+0x10) and how much that is, or nothing at all.
const CREATE: usize = 0x193_DE10;
/// How it begins, up to where it writes the memory it was given into the texture.
const CREATE_CODE: [u8; 60] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xE0, 0x00, 0x00, 0x00, 0x0F, 0xB7, 0x69, 0x0E, 0x48, 0x89, 0xD7, 0x48, 0x89, 0xCE, 0x48, 0x85, 0xD2,
    0x74, 0x3B, 0x48, 0x8B, 0x47, 0x10, 0x48, 0x85, 0xC0, 0x74, 0x0D, 0x48, 0x83, 0x7F, 0x18, 0x00, 0x74, 0x06, 0xF6, 0x46, 0x10, 0x10, 0x75, 0x02, 0x31, 0xC0, 0x48, 0x89, 0x46, 0x18,
];
/// Its calls where the engine makes textures and where it makes its targets.
const CALLS: [(usize, [u8; 5]); 2] = [(0x34_BFFC, [0xE8, 0x0F, 0x1E, 0x5F, 0x01]), (0x131_A288, [0xE8, 0x83, 0x3B, 0x62, 0x00])];

const LEDGER: &str = "XIAOHU_NATIVE_PC_ROWS_LEDGER";

/// Whether the log names what goes back to the title's memory, and who asks is counted.
#[inline]
pub(super) fn ledger() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    #[cfg(test)]
    if TEST_LEDGER.get() {
        return true;
    }
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on(LEDGER);
        if on {
            tracing::info!("PC renderer: the log names the rows that go back to the title's memory ({LEDGER}=1)");
        }
        on
    })
}

#[cfg(test)]
thread_local! {
    /// [`ledger`] on this thread.
    pub(super) static TEST_LEDGER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Where [`install`] looks into the program, for tests with an image of their own that has only some pages.
#[cfg(test)]
pub(super) fn looks_at() -> impl Iterator<Item = usize> {
    CALLS.into_iter().map(|(at, _)| at).chain([CREATE])
}

/// In a texture: its memory, if somebody gave it, and the object of the API. In what it is made from: the memory.
const MEMORY: usize = 0x18;
const OBJECT: usize = 0x20;
const GIVEN: usize = 0x10;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// In place of those two calls.
extern "system" fn made(texture: usize, from: usize) -> u64 {
    // SAFETY: the engine's function, which takes what its callers gave, and its texture.
    unsafe {
        let given = from != 0 && get::<u64>(from + GIVEN) != 0;
        let create = std::mem::transmute::<usize, extern "system" fn(usize, usize) -> u64>(ORIGINAL.load(Relaxed));
        let done = create(texture, from);
        // (A byte is the answer.)
        if done as u8 != 0 && !given && get::<u64>(texture + MEMORY) == 0 {
            resources::nobody_has(get(texture + OBJECT));
        }
        done
    }
}

/// From now on it is known which textures' addresses nobody has. If it fails all count as known, and all are copied.
///
/// # Safety
/// The image at `base` is the build [`crate::title::BUILD`], mapped for good, and none of its code runs yet.
pub(super) unsafe fn install(base: usize) {
    if !ROWS_ASKED.wanted() {
        return;
    }
    // SAFETY: the caller's.
    match unsafe { place(base) } {
        Ok(()) => ROWS_ASKED.is_there("rows go back to the title's memory only for textures whose address it has"),
        Err(why) => ROWS_ASKED.is_not(&why),
    }
}

/// # Safety
/// As for [`install`].
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: mapped code of the image.
    let there = |at: usize, code: &[u8]| unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) == code };
    if !there(CREATE, &CREATE_CODE) {
        return Err(format!("the engine's function at title+{CREATE:#x} is another"));
    }
    if let Some((at, _)) = CALLS.iter().find(|(at, code)| !there(*at, code)) {
        return Err(format!("there is no call of it at title+{at:#x}"));
    }
    ORIGINAL.store(base + CREATE, Relaxed);
    for (at, code) in CALLS {
        // SAFETY: calls of that function, compared just now; ours takes and gives the same. (One alone does no harm: it says only what is so.)
        unsafe { xiaohu_native_loader::call_site(base + at, &code, made as *const () as usize) }.map_err(|e| format!("the call at title+{at:#x}: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::resources::tests::plain;
    use super::super::resources::{Name, what};
    use super::*;
    use crate::title::put;

    #[test]
    fn the_calls_are_of_that_function() {
        for (at, code) in CALLS {
            let to = i32::from_le_bytes(code[1..].try_into().unwrap());
            assert_eq!((at + 5).wrapping_add_signed(to as isize), CREATE);
        }
    }

    /// Whose memory the engine took itself, nobody knows where it is; whose was given, somebody does; one without an object is nothing.
    #[test]
    fn only_memory_the_engine_took_itself_is_nobodys() {
        const PICTURE: [u32; 14] = [3, 0, 0, 0, 64, 0, 64, 1 | 1 << 16, 28, 1, 0, 0x100, 4, 0];
        /// The engine's, as far as this goes. (+0x20 of `from`: 1: it says no; 2: there is no object.)
        extern "system" fn create(texture: usize, from: usize) -> u64 {
            // SAFETY: the test's own.
            unsafe {
                let [data, given, bytes, fails] = if from == 0 { [0; 4] } else { [0, 0x10, 0x18, 0x20].map(|at| get::<u64>(from + at)) };
                put(texture + MEMORY, if data != 0 { data } else if bytes != 0 { given } else { 0 });
                put(texture + OBJECT, if fails == 2 { 0 } else { plain(PICTURE, if given != 0 { given } else { 0x5000 }) });
                // (Only the lowest byte counts.)
                if fails == 1 { 0xff00 } else { 0xff01 }
            }
        }
        ORIGINAL.store(create as *const () as usize, Relaxed);
        let known = |from: Option<[u64; 5]>| {
            let texture = [0u64; 8];
            let texture = std::hint::black_box(&texture).as_ptr() as usize;
            let done = made(texture, from.as_ref().map_or(0, |f| f.as_ptr() as usize));
            // SAFETY: as above.
            let object: usize = unsafe { get(texture + OBJECT) };
            (done, what(object).map(|_| Name::of(object).somebody_has()))
        };
        assert_eq!(known(None), (0xff01, Some(false)));
        assert_eq!(known(Some([0; 5])), (0xff01, Some(false)));
        // Given, with and without its length (then the engine does not write it down, but whoever gave it knows).
        assert_eq!(known(Some([0, 0, 0x7000, 64, 0])), (0xff01, Some(true)));
        assert_eq!(known(Some([0, 0, 0x7000, 0, 0])), (0xff01, Some(true)));
        // Written down all the same.
        assert_eq!(known(Some([0x8000, 0, 0, 0, 0])), (0xff01, Some(true)));
        assert_eq!(known(Some([0, 0, 0, 0, 1])), (0xff00, Some(true)));
        assert_eq!(known(Some([0, 0, 0, 0, 2])), (0xff01, None));
    }
}
