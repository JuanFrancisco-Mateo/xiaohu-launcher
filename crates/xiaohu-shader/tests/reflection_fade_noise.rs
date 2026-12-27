//! The noise the reflections fade out by (`f0c91b4d2578f5bf`): the replacement takes the whole
//! frame number (low 8 bits after `+ 4`), and the table of code rules applies the same change at
//! all nine sites for hosts that run the translation.

use xiaohu_shader::gfx10;

const SHADER: &str = include_str!("../../../shaders/replace/f0c91b4d2578f5bf.compute.hlsl");

/// The frames after which the camera's shift per frame comes round again: `ceil(8 * r * r)` of
/// the upscaler's ratios (native, 1.33, 1.5, 1.72, 2).
const CAMERA_CYCLES: [u32; 5] = [8, 14, 18, 24, 32];

/// The title's noise for the frame's number `n`.
fn gradient_noise(x: u32, y: u32, n: u32) -> f32 {
    let at = |p: u32| f32::from_bits(0x40b2_d2d8) * n as f32 + (p as f32 + 0.5);
    let fract = |v: f32| v - v.floor();
    let line = f32::from_bits(0x3d89_7143) * at(x) + f32::from_bits(0x3bbf_4590) * at(y);
    fract(f32::from_bits(0x4253_ee82) * fract(line))
}

const PIXELS: [(u32, u32); 6] = [(0, 0), (1, 0), (17, 5), (640, 361), (1919, 1079), (2559, 1438)];

#[test]
fn replacement_takes_the_whole_frame_number() {
    assert!(
        SHADER.contains("float seed_f = float((frame_seed + 4u) & 255u);"),
        "f0c91b4d2578f5bf.compute.hlsl must use the whole frame number (& 255u) for reflection fade noise"
    );
    assert!(
        !SHADER.contains("frame_seed & 7u"),
        "f0c91b4d2578f5bf.compute.hlsl must not truncate frame_seed to 3 bits"
    );
}

#[test]
fn the_fade_averages_out_in_every_cycle_of_the_camera() {
    for cycle in CAMERA_CYCLES {
        for phase in [0, 3, cycle - 1] {
            for (x, y) in PIXELS {
                let met: Vec<f32> = (0..64)
                    .map(|round| gradient_noise(x, y, (phase + round * cycle + 4) & 255))
                    .collect();
                for fade in [0.25, 0.5, 0.75] {
                    let kept = met.iter().filter(|&&n| fade > n).count() as f32 / 64.0;
                    assert!(
                        (kept - fade).abs() <= 0.15,
                        "a cycle of {cycle} frames, pixel {x},{y}: a fade of {fade} \
                         keeps {kept} of the reflection"
                    );
                }
            }
        }
    }
}

struct Code {
    len: usize,
    fnv: u64,
    from: usize,
    to: usize,
    words: &'static [u32],
    every_host: bool,
}

// `code.rs` names this constant, so the file only compiles here with it in scope.
const DEFRAG_SCAN: &[u32] = include!("../src/emit/by_hash/defrag_scan.rs");
const CODE: &[Code] = include!("../src/emit/by_hash/code.rs");

#[test]
fn the_translation_takes_the_whole_frame_number_too() {
    let made: Vec<(usize, String)> = CODE
        .iter()
        .filter(|c| c.len == 16512 && c.fnv == 0xdba2_8495_e5b3_36c0)
        .map(|c| {
            assert!(c.every_host && c.to - c.from == 4 && c.words.len() == 1);
            let bytes: Vec<u8> =
                [c.words[0], 0xbf81_0000].into_iter().flat_map(u32::to_le_bytes).collect();
            (c.from, gfx10::decode(&bytes).unwrap()[0].text(true))
        })
        .collect();
    let want = [
        (0x32ac, "s23"), (0x3368, "s23"), (0x3428, "s23"),
        (0x3690, "s23"), (0x374c, "s23"), (0x37fc, "s23"),
        (0x39c8, "s20"), (0x3a84, "s20"), (0x3b34, "s4"),
    ]
    .map(|(at, to)| (at, format!("s_mov_b32 {to}, s48")));
    assert_eq!(made, want);
}
