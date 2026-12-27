//! Builds what a person wears once more, as a whole (`XIAOHU_EDITOR_CLOTHES_LOOK=1`, off).
//!
//! In that step the title fits the pieces over each other and hides the skin below. The copy of
//! the player should not need it: `CLONE_PED` does it itself when the player wears pieces of
//! their own (`[C]` `0x4bc89c0` -> `0x4bedf60` -> `0x1e703f0` -> `0x1ad8a60`, `0x27993d0`).
//!
//! The calls and their order are those of the title's own mirror (`[C]` `0x384fa70`). Where they
//! were learned from: `CREDITS.md`.

use super::{natives, snapshot};

/// `() -> collection`, `(ped, collection) -> bool`, `(collection)`.
const NATIVE_NEW_COLLECTION: usize = 0x03E8_F4A0;
const NATIVE_COPY_PED_TO_COLLECTION: usize = 0x03E8_36B0;
const NATIVE_FREE_COLLECTION: usize = 0x03E8_EE50;
/// `(ped*, collection) -> bool`: ties the collection to the ped.
const FN_TIE: usize = 0x01AD_8A60;
/// `(collection, u8 1, built*, failed*) -> bool`: builds it over the next frames.
const FN_BUILD: usize = 0x0279_93D0;
/// The title's own ends of it: put on and let go; or only let go. Both live as long as the image.
const FN_BUILT: usize = 0x0384_FD20;
const FN_COPY_BUILT: usize = 0x02FA_9450;
const FN_FAILED: usize = 0x0279_9220;
const FN_COPY_FAILED: usize = 0x013B_41F0;
const FN_NOTHING: usize = 0x0000_4380;

/// What stands at those places in the known title.
#[rustfmt::skip]
const CODE: &[(usize, &[u8])] = &[
    (NATIVE_NEW_COLLECTION, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x83, 0x79, 0x10, 0x00, 0x48]),
    (NATIVE_COPY_PED_TO_COLLECTION, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x38, 0x83, 0x79, 0x10, 0x00, 0x48, 0x89]),
    (NATIVE_FREE_COLLECTION, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x83, 0x79, 0x10, 0x00, 0x48, 0x89]),
    (FN_TIE, &[0x41, 0xB0, 0x02, 0xE9, 0xA8, 0x03, 0x00, 0x00]),
    (FN_BUILD, &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0x98, 0x00, 0x00, 0x00, 0x89, 0xCE]),
    (FN_BUILT, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x78, 0x44, 0x8B, 0x01, 0x49, 0x81, 0xF8, 0xFF, 0xFF, 0x01]),
    (FN_COPY_BUILT, &[0x48, 0x85, 0xC9, 0x74, 0x0E, 0x8B, 0x02, 0x89, 0x01]),
    (FN_FAILED, &[0x8B, 0x09, 0xE9, 0x99, 0x92, 0xFD, 0xFF]),
    (FN_COPY_FAILED, &[0x48, 0x85, 0xC9, 0x74, 0x04, 0x8B, 0x02, 0x89, 0x01, 0xC3]),
    (FN_NOTHING, &[0xC3]),
];

/// A routine of the title with what it is called with; the title copies both.
#[repr(C, align(16))]
struct Call {
    with: *const u32,
    run: usize,
    copy: usize,
    free: usize,
}

/// What `FN_BUILT` is called with: `[+0]` the ped's place in the pool, `[+4]` the collection,
/// the rest is for a script that waits for it. 0x14 bytes.
type BuiltWith = [u32; 5];

/// The place of a ped in the title's pool with the count of its uses (`[C]` `0x1e70740`).
unsafe fn place_in_pool(base: usize, ped: usize) -> Option<u32> {
    let pool = unsafe { natives::read_u64(base + snapshot::PED_POOL_PTR_RVA) } as usize;
    if !natives::plausible_ptr(pool) {
        return None;
    }
    let first = unsafe { natives::read_u64(pool) } as usize;
    let size = unsafe { natives::read_u32(pool + 8) } as usize;
    let marks = unsafe { natives::read_u64(pool + 0x28) } as usize;
    if size == 0 || ped < first || !natives::plausible_ptr(first) || !natives::plausible_ptr(marks) {
        return None;
    }
    let at = (ped - first) / size;
    if at > 0x1_FFFF || (ped - first) % size != 0 {
        return None;
    }
    let mark = unsafe { natives::read_u32(marks + at * 4) };
    Some((mark & 0xFFFE_0000) | at as u32)
}

/// Starts it; the title puts the look on some frames later. `Err`: what it would not do.
///
/// # Safety
/// Script thread, GC mutator held, retail 1.0.2.1 mapped at `base`, `handle` a living ped.
pub unsafe fn build_again(base: usize, handle: natives::EntityHandle) -> Result<(), &'static str> {
    let known = CODE.iter().all(|&(at, bytes)| {
        // SAFETY: inside the mapped image.
        unsafe { std::slice::from_raw_parts((base + at) as *const u8, bytes.len()) == bytes }
    });
    if !known {
        return Err("the title's code differs");
    }
    let ped = unsafe { natives::handle_to_entity(base, handle) };
    if !natives::plausible_ptr(ped) {
        return Err("the person is gone");
    }
    let place = unsafe { place_in_pool(base, ped) }.ok_or("no place in the pool")?;
    // The native writes four of the eight bytes.
    let made = unsafe { natives::call_native(base, NATIVE_NEW_COLLECTION, &[], 1) };
    let collection = made[0] as u32;
    if collection == 0 || collection & 0xFFFF == 0xFFFF {
        return Err("no collection");
    }
    let let_go = || unsafe {
        natives::call_native(base, NATIVE_FREE_COLLECTION, &[u64::from(collection)], 0);
    };
    let copy_args = [handle[0], handle[1], u64::from(collection)];
    let copied = unsafe { natives::call_native(base, NATIVE_COPY_PED_TO_COLLECTION, &copy_args, 1) };
    if copied[0] == 0 {
        let_go();
        return Err("what it wears was not copied");
    }
    type Tie = unsafe extern "system" fn(usize, u32) -> u8;
    let tie: Tie = unsafe { std::mem::transmute(base + FN_TIE) };
    if unsafe { tie(ped, collection) } == 0 {
        let_go();
        return Err("the collection was not tied to it");
    }
    let built_with: BuiltWith = [place, collection, 0, 0, 0];
    let built = Call {
        with: built_with.as_ptr(),
        run: base + FN_BUILT,
        copy: base + FN_COPY_BUILT,
        free: base + FN_NOTHING,
    };
    let failed = Call {
        with: &collection,
        run: base + FN_FAILED,
        copy: base + FN_COPY_FAILED,
        free: base + FN_NOTHING,
    };
    type Build = unsafe extern "system" fn(u32, u8, *const Call, *const Call) -> u8;
    let build: Build = unsafe { std::mem::transmute(base + FN_BUILD) };
    if unsafe { build(collection, 1, &built, &failed) } == 0 {
        // Not let go: who holds the collection now is not known. It stays in its list.
        return Err("the build did not start");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_title_copies_is_laid_out_as_it_reads_it() {
        assert_eq!(size_of::<Call>(), 0x20);
        assert_eq!(align_of::<Call>(), 16);
        assert_eq!(std::mem::offset_of!(Call, run), 8);
        assert_eq!(std::mem::offset_of!(Call, copy), 0x10);
        assert_eq!(size_of::<BuiltWith>(), 0x14);
    }

    #[test]
    fn a_ped_is_named_by_its_place_and_the_count_of_its_uses() {
        let peds = [[0u64; 4]; 3];
        let marks = [0u32, 0x0044_0001, 0x0066_0002, 0];
        let mut pool = [0u64; 8];
        pool[0] = peds.as_ptr() as u64;
        pool[1] = 32;
        pool[5] = marks.as_ptr() as u64;
        let pool_at = [pool.as_ptr() as u64];
        let base = (pool_at.as_ptr() as usize).wrapping_sub(snapshot::PED_POOL_PTR_RVA);
        let ped = peds.as_ptr() as usize + 64;
        assert_eq!(unsafe { place_in_pool(base, ped) }, Some(0x0066_0002));
        assert_eq!(unsafe { place_in_pool(base, ped + 8) }, None);
        assert_eq!(unsafe { place_in_pool(base, 0) }, None);
    }
}
