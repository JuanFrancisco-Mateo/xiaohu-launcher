//! With `rt_directional_shadows` above Low a ray of the sun's for each pixel: only with `XIAOHU_NATIVE_WHOLE_SUN_RAYS=1`. (Classic has the same, with
//! finer rays for far things beside it, as `XIAOHU_SUN_SHADOW_RATE=1`.)
//!
//! **What goes wrong.** Above Low the title sorts the picture's tiles into three kinds, which get a ray for two, four or eight pixels
//! (`RTShadowTrace32TemporalHQ_OneOver2RPP_Tiled` and its like); the program fills the pixels between from the rays beside them and from earlier frames.
//! Where a ray hits something that moved by more than 5 cm since the last frame (or by the soft edge's width there, if that is more), it takes nothing of
//! earlier frames and marks the tile, and in a marked tile the next frame's rays go through the same pixels with the same grain. The title means it so, and
//! asks for a wider filter there. Players see a grid of dots in the soft edges of shadows beside moving cars, and one who went to Low was rid of it. Which of
//! the two makes the dots, the pattern that stands or the earlier frames that are missing, is not proven.
//!
//! **What this does.** All three kinds of tiles get the program that the title has for a ray a pixel (`RTShadowTrace32TemporalHQ_Tiled`), and there are no
//! pixels between. It is the title's own program, and Native's pack has it. At Low the title does not trace these tiles: there the sun's shadows come from
//! its maps, and rays find those of far things alone. Medium goes the way of High: `+0x5D42AD0` asks only whether the setting is nought. (At Low the kind
//! of trace is 2, and `+0x3283F80` leaves before the sixth change where it is less than 5.)
//!
//! It costs two, four or eight times the rays in those tiles.
//!
//! **What to look for in a run.**
//! - Squares of 8 drawn pixels in the soft edge. For each the program writes down for the filter behind it how wide to filter, whether the light is even
//!   there, and whether something moved. With fewer rays one group of threads sees the whole square. Here a group sees 8x4 pixels, so two write the same
//!   square, and the last one counts for both halves.
//! - A drawn size above 1920x1080. A tile starts 8 groups in place of 4 at most, so more than 8191 tiles of one kind are more than the 65535 groups that
//!   Direct3D promises in one call. (At 3840x2160 the title can go past that by itself.) So not on a Radeon there before somebody has tried it.

use xiaohu_native_loader::DetourError;

use super::{Mend, Site};

pub(super) const MEND: Mend = Mend {
    switch: "XIAOHU_NATIVE_WHOLE_SUN_RAYS",
    by_itself: false,
    does: "above Low the sun's ray-traced shadows get a ray for each pixel",
    sites: &SITES,
    place,
};

/// Where, what stands there, and what does then: whole instructions of the same length.
type Change = (usize, &'static [u8], &'static [u8]);

const CHANGES: [Change; 6] = [
    // The first of the tiles' programs: lea ebx, [rax+rax*4+2] (the sparse ones, of all things or of far ones alone); then +1, the whole one before them.
    (0x15C_D691, &[0x8D, 0x5C, 0x80, 0x02], &[0x8D, 0x5C, 0x80, 0x01]),
    // add ecx, r13d: the kind of tile. All three take the first.
    (0x15C_D711, &[0x44, 0x01, 0xE9], &[0x90, 0x90, 0x90]),
    // How many groups a tile of each kind starts, by its place in a table: mov ecx, 6 (4 groups), 7 (2) and 8 (1); then 5 (8 groups of 32 pixels).
    (0x5A8_C7B0, &[0xB9, 0x06, 0x00, 0x00, 0x00], &[0xB9, 0x05, 0x00, 0x00, 0x00]),
    (0x5A8_C7BA, &[0xB9, 0x07, 0x00, 0x00, 0x00], &[0xB9, 0x05, 0x00, 0x00, 0x00]),
    (0x5A8_C7CC, &[0xB9, 0x08, 0x00, 0x00, 0x00], &[0xB9, 0x05, 0x00, 0x00, 0x00]),
    // The same where it goes without tiles: mov eax, [rdi+10h]; add eax, 7; then mov eax, 6; nop.
    (0x328_3FB0, &[0x8B, 0x47, 0x10, 0x83, 0xC0, 0x07], &[0xB8, 0x06, 0x00, 0x00, 0x00, 0x90]),
];

static SITES: [Site; 6] = [
    (CHANGES[0].0, CHANGES[0].1),
    (CHANGES[1].0, CHANGES[1].1),
    (CHANGES[2].0, CHANGES[2].1),
    (CHANGES[3].0, CHANGES[3].1),
    (CHANGES[4].0, CHANGES[4].1),
    (CHANGES[5].0, CHANGES[5].1),
];

/// Makes every change or none: a program that does not go with its number of groups would leave parts of the picture out.
fn all_or_none(mut write: impl FnMut(usize, &[u8], &[u8]) -> Result<(), DetourError>) -> Result<(), DetourError> {
    for (n, &(at, was, is)) in CHANGES.iter().enumerate() {
        if let Err(e) = write(at, was, is) {
            for &(at, was, is) in CHANGES[..n].iter().rev() {
                if let Err(e) = write(at, is, was) {
                    tracing::error!("the engine: title+{at:#x} could not be put back: {e}");
                }
            }
            return Err(e);
        }
    }
    Ok(())
}

/// # Safety
/// [`Mend::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    // SAFETY: whole instructions for whole instructions, just compared, which nothing runs yet.
    all_or_none(|at, was, is| unsafe { xiaohu_native_loader::patch(base + at, was, is) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_asked_for_and_each_change_keeps_its_length() {
        assert!(!MEND.by_itself);
        for (&(at, was, is), &site) in CHANGES.iter().zip(&SITES) {
            assert!(was.len() == is.len() && was != is, "{at:#x}");
            assert_eq!(site, (at, was));
        }
    }

    #[test]
    fn a_change_that_fails_takes_those_before_it_back() {
        for fails in 0..=CHANGES.len() {
            // Which of them stand changed.
            let mut changed = [false; CHANGES.len()];
            let mut tries = 0;
            let done = all_or_none(|at, from, to| {
                let n = CHANGES.iter().position(|change| change.0 == at).unwrap();
                let (_, was, is) = CHANGES[n];
                assert_eq!((from, to), if changed[n] { (is, was) } else { (was, is) });
                tries += 1;
                if tries == fails + 1 {
                    return Err(DetourError::OtherCode(at));
                }
                changed[n] = !changed[n];
                Ok(())
            });
            let all = fails == CHANGES.len();
            assert_eq!(done.is_ok(), all);
            assert_eq!(changed, [all; CHANGES.len()], "{fails}");
        }
    }
}
