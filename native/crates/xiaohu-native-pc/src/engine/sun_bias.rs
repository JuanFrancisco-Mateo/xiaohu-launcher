//! Sun maps wider than High's keep High's depth bias (`XIAOHU_NATIVE_SUN_BIAS_HIGH=1`; off by itself, and then not one byte of the title changes).
//!
//! Against rings of shadow on cloth and round things in low sun, with "Sun shadow quality" Ultra (4096) or Crisp shadows on cards with room (3072, 4096).
//!
//! When the settings are applied the title works out one number, `1024 / the width of the sun's maps` ([`CALL`], the division right behind it), and
//! multiplies with it in two places:
//! - the slope and the clamp of the depth bias the four maps are drawn with (title+0x5766c40: the slopes 1.81, 2.08, 2.27, 2.27 and the clamps at
//!   title+0x616e4d0 and +0x616e4e0), which the card counts in points of the map already. So the slope of the first map is 0.91 of a point with High (2048),
//!   0.60 with 3072 and 0.45 with 4096: the finer the map, the less it is held off its own surface;
//! - what the lighting holds a surface off its map by (title+0x7b5830, times the map's reach and title+0x616e500).
//!
//! The width is asked for at that one call alone, always that of the whole form (`r9d` is nought there, [`ROUND`]), so maps of half the width have the
//! number of the whole ones, with and without this. The two words the call gets are read once, the first, for the division; the function returns at once.
//! So the first word is ours there: no wider than [`HIGH`]. Maps of 2048 and less are as before; wider ones are held off as far, in metres, as High's are.
//!
//! The pipelines are there already: the list has every cascade's bias for all four qualities, whatever the run that wrote it used
//! (`apps/start/src/pipeline_list.rs`, `other_sizes`), and with this a map of 3072 draws with High's, where it else draws with ones no list has.
//!
//! It does not take turns: the number is made when settings are applied, not in every frame.
use std::sync::OnceLock;

use super::parts::SUN_BIAS_HIGH;

/// High's width: wider maps count as this wide for the bias.
const HIGH: u32 = 2048;

/// `call size` in the function that works out the number (title+0x5ad09f0, called from one place when settings are applied).
const CALL: usize = 0x5AD_0AAE;
const CALL_WAS: [u8; 5] = [0xE8, 0xFD, 0x80, 0x21, 0xFC];
/// `size(out, quality, _, half, more)`: writes the width and four times the width to `out`. (Three other places call it, for the maps themselves; they stay.)
const SIZE: usize = 0x1CE_8BB0;

/// What has to be round the call for all this to be true.
#[rustfmt::skip]
static ROUND: [(usize, &[u8]); 5] = [
    // `xor r9d, r9d` (the whole form), then two bytes of settings, `mov edx, [rsi+50h]` (the quality), `mov r8d, [rsi+138h]`, `lea rsi, [rsp+28h]`,
    // `mov qword ptr [rsp+20h], 0`, `mov rcx, rsi`.
    (0x5AD_0A84, &[
        0x45, 0x31, 0xC9, 0x8A, 0x86, 0x59, 0x01, 0x00, 0x00, 0x88, 0x05, 0xA1, 0xC3, 0xA0, 0x02, 0x8B, 0x56, 0x50, 0x44, 0x8B, 0x86, 0x38, 0x01, 0x00, 0x00,
        0x48, 0x8D, 0x74, 0x24, 0x28, 0x48, 0xC7, 0x44, 0x24, 0x20, 0x00, 0x00, 0x00, 0x00, 0x48, 0x89, 0xF1,
    ]),
    // `vcvtsi2ss xmm0, xmm3, [rsi]`, `vmovss xmm1, [1024.0]`, `vdivss xmm0, xmm1, xmm0`: the only reading of what the call wrote.
    (0x5AD_0AB3, &[0xC5, 0xE2, 0x2A, 0x06, 0xC5, 0xFA, 0x10, 0x0D, 0x71, 0xC0, 0x68, 0x00, 0xC5, 0xF2, 0x5E, 0xC0]),
    // 1024.0.
    (0x615_CB30, &[0x00, 0x00, 0x80, 0x44]),
    // The function: the width by the quality, halved where `r9b` says so.
    (SIZE, &[
        0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0xBE, 0x00, 0x04, 0x00, 0x00, 0x83, 0xFA, 0x03, 0x77, 0x0D,
        0x89, 0xD0, 0x4C, 0x8D, 0x15, 0x2E, 0x64, 0x6F, 0x04, 0x41, 0x8B, 0x34, 0x82, 0x48, 0x8B, 0x7C, 0x24, 0x60,
        0x45, 0x84, 0xC9, 0x74, 0x15, 0xD1, 0xEE,
    ]),
    // Its end: `mov [rcx], esi`, `shl esi, 2`, `mov [rcx+4], esi`, and back.
    (0x1CE_8C15, &[0x89, 0x31, 0xC1, 0xE6, 0x02, 0x89, 0x71, 0x04, 0x48, 0x83, 0xC4, 0x20, 0x5B, 0x5F, 0x5E, 0xC3]),
];

/// Where the title is, once the call is ours.
static BASE: OnceLock<usize> = OnceLock::new();

/// The title's function. (What it leaves in `rax` nobody reads at [`CALL`]; it goes back as it came.)
type Size = unsafe extern "system" fn(*mut [u32; 2], u32, u32, u8, *mut u32) -> usize;

/// The width the bias is worked out for, in a map so wide.
fn counts_as(width: u32) -> u32 {
    width.min(HIGH)
}

/// What the title multiplies the bias with for a map so wide: its own division, with our width.
#[cfg(test)]
fn scale(width: u32) -> f32 {
    1024.0 / counts_as(width) as f32
}

/// In place of the title's function at [`CALL`]: the same, and the width for the division is no more than High's.
///
/// # Safety
/// Called by the title at [`CALL`] alone, with its own arguments: `out` is eight bytes of the caller's.
unsafe extern "system" fn size_for_bias(out: *mut [u32; 2], quality: u32, third: u32, half: u8, more: *mut u32) -> usize {
    let Some(&base) = BASE.get() else { return 0 };
    // SAFETY: the title's function, whose bytes were compared before the call became ours, with the arguments it was called with.
    let said = unsafe { std::mem::transmute::<usize, Size>(base.wrapping_add(SIZE))(out, quality, third, half, more) };
    // SAFETY: the function has just written both words there. The second (four times the width) stays the title's: nobody reads it here.
    unsafe { (*out)[0] = counts_as((*out)[0]) };
    said
}

/// # Safety
/// See [`super::install`]: `base` is the title's image, and none of it runs yet.
pub(super) unsafe fn install(base: usize) {
    if !SUN_BIAS_HIGH.wanted() {
        return;
    }
    // SAFETY: inside the image, by contract.
    let is = |at: usize, code: &[u8]| unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) == code };
    if !is(CALL, &CALL_WAS) || !ROUND.iter().all(|&(at, code)| is(at, code)) {
        SUN_BIAS_HIGH.is_not("the code is not what it should be");
        return;
    }
    let _ = BASE.set(base);
    // SAFETY: by contract; the call's bytes and what is round it were compared, the hook has the function's own arguments and lives as long as the process.
    // On an error the code is as it was.
    match unsafe { xiaohu_native_loader::call_site(base + CALL, &CALL_WAS, size_for_bias as *const () as usize) } {
        Ok(()) => SUN_BIAS_HIGH.is_there("sun maps wider than 2048 points keep the depth bias of 2048 (against rings of shadow in low sun)"),
        Err(e) => SUN_BIAS_HIGH.is_not(&e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wider_maps_count_as_highs_and_the_others_as_themselves() {
        // The title's four widths (Low, Medium, High, Ultra), and Crisp shadows' 3072.
        for (width, counts) in [(1536, 1536), (1280, 1280), (1024, 1024), (2048, 2048), (3072, 2048), (4096, 2048), (8192, 2048)] {
            assert_eq!(counts_as(width), counts, "{width}");
        }
        // High's number is a half; the title's own for the wider ones is a third and a quarter, which is what is mended.
        assert_eq!([scale(2048), scale(3072), scale(4096)], [0.5; 3]);
        assert_eq!([scale(1536), scale(1280)], [1024.0 / 1536.0, 0.8]);
        // The first map's slope in points of the map, as the title has it for High (title+0x616e4d0: 1.8125).
        assert_eq!(1.8125 * scale(4096), 0.90625);
    }

    #[test]
    fn the_call_is_the_one_to_the_size() {
        assert!(xiaohu_native_loader::callhook::is_call_to(&CALL_WAS, CALL, SIZE));
        // What is compared before lies round the call and does not reach into it.
        let (before, behind) = (ROUND[0], ROUND[1]);
        assert_eq!((before.0 + before.1.len(), behind.0), (CALL, CALL + CALL_WAS.len()));
        // The beginning of the function and its end are inside its 117 bytes.
        assert!(ROUND[3].0 == SIZE && ROUND[4].0 + ROUND[4].1.len() == SIZE + 117);
    }

    /// The title's function for the test: the width by the quality as the title has it, halved if asked, then both words; `more` gets a mark.
    unsafe extern "system" fn title_size(out: *mut [u32; 2], quality: u32, _third: u32, half: u8, more: *mut u32) -> usize {
        let width = [1536, 1280, 2048, 4096].get(quality as usize).copied().unwrap_or(1024) >> u32::from(half != 0);
        // SAFETY: the test's own words.
        unsafe {
            *out = [width, 4 * width];
            if !more.is_null() {
                *more = 7;
            }
        }
        77
    }

    #[test]
    fn the_hook_calls_the_title_and_holds_the_first_word_alone() {
        // (No test has the title's image: its function is this test's, where the hook looks for it.)
        let base = (title_size as *const () as usize).wrapping_sub(SIZE);
        assert_eq!(*BASE.get_or_init(|| base), base);
        let mut more = 0;
        for (quality, half, is) in [(0, 0, [1536, 6144]), (1, 0, [1280, 5120]), (2, 0, [2048, 8192]), (3, 0, [2048, 16384]), (3, 1, [2048, 8192]), (9, 0, [1024, 4096])] {
            let mut out = [0u32; 2];
            // SAFETY: the hook with words of this test's, and the function above behind it.
            let said = unsafe { size_for_bias(&mut out, quality, 0, half, &mut more) };
            assert_eq!((out, said, more), (is, 77, 7), "quality {quality}, half {half}");
        }
    }
}
