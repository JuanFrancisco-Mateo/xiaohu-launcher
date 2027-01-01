//! No two lamps of a frame draw their shadows into one map: only with `XIAOHU_NATIVE_LAMP_MAPS=1`.
//!
//! A frame has shadow maps for lamps in three sizes, and a table of four 16-bit numbers says how many of each
//! (`+0x84A59F8`: second the small ones, third the middle ones, fourth the large ones; 8, 10 and 2 on the consoles).
//! They lie in a row: large, middle, small. A lamp's place in the row is "the end of its size, less its number
//! among the lamps of that size" (`+0x15199DD` and `+0x3281864`; the end of the small ones is `+0x3281770`, which
//! adds up all three). The ninth small lamp so gets the place just before the small ones, and that is the last
//! middle map, which the first middle lamp has: both draw into it and both read it, so one of the two lamps is
//! lit through a stranger's shadows, and which one changes as lamps come and go beside a car at night.
//!
//! Here a small lamp past the last small map takes the middle maps from their other end: the first one, the second
//! one and on. The title gives a frame 17 lamps at the most, by EngineHook's reading, and a small and a middle lamp
//! would need 19 to meet. Every other lamp keeps the place the title gives it, and with more small lamps than small
//! and middle maps together the title's own number stays.
//!
//! The finding is EngineHook's (`title_fixes/lamp_maps.rs`, 3.4.0); see `CREDITS.md`. The places were read again in
//! the title here, with every caller of the two functions; the code is our own. It is off by itself: nobody has
//! seen it in the game with this engine yet. Lamps whose shadows are ray traced have no maps and nothing changes
//! for them.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

use xiaohu_native_loader::DetourError;

use super::{Mend, Site};

pub(super) const MEND: Mend = Mend {
    switch: "XIAOHU_NATIVE_LAMP_MAPS",
    by_itself: false,
    does: "a small lamp past the small shadow maps takes a middle map that no other lamp has",
    sites: &SITES,
    place,
};

/// `u32 (u8 size)`: how many lamps of this size the frame has so far, the one that asks among them.
const COUNT: usize = 0x4FC_4FE0;
/// `[u16; 4]`: how many maps there are of each size.
const MAPS: usize = 0x84A_59F8;
/// The two calls of [`COUNT`] whose answer is taken from the end of the lamp's size.
const ASKS: [(usize, [u8; 5]); 2] = [(0x151_99DD, [0xE8, 0xFE, 0xB5, 0xAA, 0x03]), (0x328_1864, [0xE8, 0x77, 0x37, 0xD4, 0x01])];

/// The size of the small maps, as the title numbers it.
const SMALL: u8 = 1;

static SITES: [Site; 7] = [
    // mov ecx, r12d; mov r15d, eax; call count; sub r15d, eax
    (0x151_99D7, &[0x44, 0x89, 0xE1, 0x41, 0x89, 0xC7, 0xE8, 0xFE, 0xB5, 0xAA, 0x03, 0x41, 0x29, 0xC7]),
    // mov ecx, ebx; add r14, rax; call count; sub ebp, eax
    (0x328_185F, &[0x89, 0xD9, 0x49, 0x01, 0xC6, 0xE8, 0x77, 0x37, 0xD4, 0x01, 0x29, 0xC5]),
    // The count: movzx eax, cl; lea rdx, [the counts]; mov eax, [rdx + rax*4]; ret
    (COUNT, &[0x0F, 0xB6, 0xC1, 0x48, 0x8D, 0x15, 0xB6, 0x6C, 0x4D, 0x03, 0x8B, 0x04, 0x82, 0xC3]),
    // The end of the small ones: the third number, and the second, and the fourth.
    (0x328_1770, &[0x0F, 0xB7, 0x05, 0x85, 0x42, 0x22, 0x05, 0x66, 0x03, 0x05, 0x7C, 0x42, 0x22, 0x05, 0x66, 0x03, 0x05, 0x79, 0x42, 0x22, 0x05, 0xC3]),
    // The end of the middle ones: the fourth number and the third.
    (0x10_BA00, &[0x0F, 0xB7, 0x05, 0xF7, 0x9F, 0x39, 0x08, 0x66, 0x03, 0x05, 0xEE, 0x9F, 0x39, 0x08, 0xC3]),
    // The end of the large ones: the fourth number.
    (0x328_1760, &[0x0F, 0xB7, 0x05, 0x97, 0x42, 0x22, 0x05, 0xC3]),
    // "Are there maps at all": cmp word [the table], 0
    (0x4FC_5000, &[0x66, 0x83, 0x3D, 0xF0, 0x09, 0x4E, 0x03, 0x00]),
];

/// Where the title is (nought: the mend is not in).
static BASE: AtomicUsize = AtomicUsize::new(0);
/// How often a lamp got another map than the title's.
static TIMES: AtomicU32 = AtomicU32::new(0);

/// What lamp `n` of `size` takes from the end of its size, with `maps` of each size: the title's `n`, but for a
/// small lamp past the small maps, which goes to the middle maps' far end while one is left there.
fn number(size: u8, n: u32, maps: [u16; 4]) -> u32 {
    let [_, small, middle, _] = maps.map(u32::from);
    if size != SMALL || n <= small || n > small + middle {
        return n;
    }
    // The end of the small ones is large + middle + small; the place wanted is large + (n - small - 1).
    2 * small + middle + 1 - n
}

/// In place of the title's count at the two calls.
extern "system" fn count(size: u8) -> u32 {
    let base = BASE.load(Relaxed);
    // SAFETY: the mend is in, so `base` is the title whose code was compared: its own function of this signature,
    // and its table, which lives as long as the title.
    let (n, maps) = unsafe {
        let own = std::mem::transmute::<usize, extern "system" fn(u8) -> u32>(base + COUNT);
        (own(size), ((base + MAPS) as *const [u16; 4]).read_unaligned())
    };
    let ours = number(size, n, maps);
    if ours != n {
        let times = TIMES.fetch_add(1, Relaxed) + 1;
        if times.is_power_of_two() {
            tracing::info!("the engine: small lamp {n} of a frame with {} small shadow maps got a middle map of its own (time {times})", maps[1]);
        }
    }
    ours
}

/// # Safety
/// [`Mend::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    BASE.store(base, Relaxed);
    for (n, (at, code)) in ASKS.iter().enumerate() {
        // SAFETY: a direct call, just compared, before the title runs; `count` has the signature of what it
        // stands in for, and what follows both calls loads every register anew that a function may change.
        if let Err(e) = unsafe { xiaohu_native_loader::call_site(base + at, code, count as *const () as usize) } {
            if n == 1 {
                // One call alone must not answer otherwise than the other: the first one goes back.
                // SAFETY: the same place, which holds our call now; the title does not run yet.
                unsafe { back(base + ASKS[0].0, &ASKS[0].1) };
            }
            return Err(e);
        }
    }
    Ok(())
}

/// Writes the title's own call back at `at`.
///
/// # Safety
/// `at` is the call that [`place`] has just changed; no thread runs it.
unsafe fn back(at: usize, own: &[u8; 5]) {
    let mut ours = [0u8; 5];
    // SAFETY: five bytes of mapped code, by contract.
    unsafe { std::ptr::copy_nonoverlapping(at as *const u8, ours.as_mut_ptr(), 5) };
    // SAFETY: as this function's contract.
    if let Err(e) = unsafe { xiaohu_native_loader::patch(at, &ours, own) } {
        tracing::warn!("the engine: the first call of the lamps' maps stays ours though the second one could not be changed: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The consoles' maps: none of the first size, 8 small, 10 middle, 2 large.
    const MAPS: [u16; 4] = [0, 8, 10, 2];
    const MIDDLE: u8 = 2;
    const LARGE: u8 = 3;

    /// The end of a size in the row of maps, as the title's three functions add it up.
    fn end(size: u8, maps: [u16; 4]) -> u32 {
        let [_, small, middle, large] = maps.map(u32::from);
        match size {
            LARGE => large,
            MIDDLE => large + middle,
            _ => large + middle + small,
        }
    }

    /// The places of `small` small and `middle` middle lamps: the title's, and ours.
    fn places(small: u32, middle: u32) -> (Vec<u32>, Vec<u32>) {
        let lamps = || (1..=small).map(|n| (SMALL, n)).chain((1..=middle).map(|n| (MIDDLE, n)));
        (lamps().map(|(size, n)| end(size, MAPS) - n).collect(), lamps().map(|(size, n)| end(size, MAPS) - number(size, n, MAPS)).collect())
    }

    fn all_apart(places: &[u32]) -> bool {
        places.iter().enumerate().all(|(n, place)| !places[..n].contains(place))
    }

    #[test]
    fn the_ninth_small_lamp_meets_the_first_middle_one_in_the_title_and_not_here() {
        let (title, ours) = places(9, 1);
        assert_eq!(title[8], title[9], "the title: both in the last middle map");
        assert_eq!(title[8], 11);
        assert_eq!(ours[8], 2, "ours: the first middle map");
        assert!(all_apart(&ours));
    }

    #[test]
    fn no_17_lamps_share_a_map_and_none_leaves_its_size_for_nothing() {
        for small in 0..=17 {
            // (The title refuses an eleventh middle lamp.)
            for middle in 0..=(17 - small).min(10) {
                let (title, ours) = places(small, middle);
                assert!(all_apart(&ours), "{small} small, {middle} middle: {ours:?}");
                assert_eq!(all_apart(&title), small <= 8 || middle == 0, "the title, {small} small, {middle} middle");
                // The first eight small lamps and all middle ones are where the title has them.
                let kept = |n: &usize| *n < 8 || *n >= small as usize;
                assert!((0..ours.len()).filter(kept).all(|n| ours[n] == title[n]));
                // No small lamp is in a large map.
                assert!(ours[..small as usize].iter().all(|place| *place >= 2));
            }
        }
    }

    #[test]
    fn other_sizes_other_tables_and_too_many_lamps_keep_the_titles_number() {
        for n in 0..40 {
            for size in [0, MIDDLE, LARGE, 7] {
                assert_eq!(number(size, n, MAPS), n);
            }
            // No maps at all (the lamps' shadows are off), or no middle ones to go to.
            assert_eq!(number(SMALL, n, [0; 4]), n);
            assert_eq!(number(SMALL, n, [0, 8, 0, 2]), n);
            // Past the middle maps too: the title's own.
            if n > 18 {
                assert_eq!(number(SMALL, n, MAPS), n);
            }
        }
        // The last one that has a map: small lamp 18 takes the last middle map.
        assert_eq!(end(SMALL, MAPS) - number(SMALL, 18, MAPS), 11);
    }

    #[test]
    fn both_calls_name_the_count() {
        for (at, code) in ASKS {
            let to = i32::from_le_bytes(code[1..].try_into().unwrap());
            assert_eq!((at + 5).wrapping_add_signed(to as isize), COUNT);
            // Each is inside one of the compared pieces.
            assert!(SITES.iter().any(|(from, bytes)| *from <= at && at + 5 <= from + bytes.len() && bytes[at - from..at - from + 5] == code));
        }
    }
}
