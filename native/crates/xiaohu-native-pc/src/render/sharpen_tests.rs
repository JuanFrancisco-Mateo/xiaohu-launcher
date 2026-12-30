//! AMD's two programs on the card: a step gets steeper, a plain picture stays as it is, and nothing gets far too bright.
use windows::Win32::Graphics::Dxgi::Common::*;

use super::super::testgpu::{Gpu, committed};
use super::*;

const SIZE: [u32; 2] = [32, 16];
const PITCH: u32 = 256;

#[test]
fn the_menu_says_what_sharpens() {
    let of = |own, dlss, strength| says(own, dlss, strength, Kind::Rcas);
    // With the engine's own upscaler nothing does, however strong it is to be.
    assert_eq!([of(true, false, 0.2), of(false, true, 0.0), of(false, false, 0.2)], ["status.sharpen_title_unsupported", "status.sharpen_off", "status.sharpen_fsr"]);
    let names = [Kind::Rcas, Kind::Cas, Kind::Nis].map(|kind| says(false, true, 0.2, kind));
    assert_eq!(names, ["status.sharpen_rcas_mode", "status.sharpen_cas_mode", "status.sharpen_nis_mode"]);
    assert!(names.iter().all(|key| xiaohu_native_core::i18n::lookup(key).is_some_and(|text| text.contains("{0}"))));
}

/// What a program makes of a picture of halves, `[red, green, blue, alpha]` by the place.
fn made(gpu: &Gpu, code: &[u8], constants: &[u32], picture: impl Fn(u32, u32) -> [u16; 4]) -> impl Fn(u32, u32) -> u16 {
    let places = (0..SIZE[1]).flat_map(|y| (0..PITCH / 8).map(move |x| [x, y]));
    let bytes: Vec<u8> = places.flat_map(|[x, y]| picture(x, y)).flat_map(u16::to_le_bytes).collect();
    let upload = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.len() as u64, D3D12_RESOURCE_FLAG_NONE);
    gpu.write_buffer(&upload, 0, &bytes);
    const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
    let [from, to] = [(); 2].map(|_| texture(&gpu.device, SIZE, FORMAT).unwrap());
    gpu.copy_rows(&from, &upload, FORMAT, SIZE, PITCH, true);
    let mut pass = Pass::new(&gpu.device, code, 3, 1, 1).unwrap();
    gpu.run(|l| {
        turn(l, &from, Is::Home, Is::Read);
        turn(l, &to, Is::Home, Is::Written);
        pass.run(&gpu.device, l, constants, &[Some((&from, FORMAT))], &[(&to, FORMAT)], SIZE.map(|s| s.div_ceil(8)));
        turn(l, &from, Is::Read, Is::Home);
        turn(l, &to, Is::Written, Is::Home);
    });
    let back = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.len() as u64, D3D12_RESOURCE_FLAG_NONE);
    gpu.copy_rows(&to, &back, FORMAT, SIZE, PITCH, false);
    let got = gpu.read_buffer(&back, 0, bytes.len() as u64);
    move |x, y| {
        let i = (y * PITCH + 8 * x) as usize;
        u16::from_le_bytes([got[i], got[i + 1]])
    }
}

/// 1 as a half.
const ONE: u16 = 0x3C00;

#[test]
fn a_step_gets_steeper_and_a_plain_picture_stays() {
    let Some(gpu) = Gpu::get() else { return };
    // (0.25 and 0.5; a step in the middle of the upper rows, all the same in the lower ones.)
    let (low, high) = (0x3400u16, 0x3800u16);
    for (n, code) in PROGRAMS.iter().take(4).enumerate() {
        let constants = constants(if n >= 2 { Kind::Cas } else { Kind::Rcas }, 1.0, SIZE, n % 2 == 1);
        let at = made(&gpu, code, &constants, |x, y| {
            let v = if y < 8 && x >= 16 { high } else { low };
            [v, v, v, ONE]
        });
        // (Halves above nought are in the order of their bits; the last of them may differ by the way through [0, 1].)
        assert!(at(15, 4) + 8 < low && at(16, 4) > high + 8, "program {n}: {:#x} {:#x}", at(15, 4), at(16, 4));
        assert!(at(4, 12).abs_diff(low) <= 2 && at(24, 4).abs_diff(high) <= 2, "program {n}: {:#x} {:#x}", at(4, 12), at(24, 4));
    }
    assert!(gpu.complaints().is_empty(), "{:?}", gpu.complaints());
}

/// One pixel of light 2, 4 or 16 among some of 0.5 or 1: brighter afterwards, but not twice as bright.
#[test]
fn a_bright_pixel_does_not_become_a_white_dot() {
    let Some(gpu) = Gpu::get() else { return };
    for (n, kind) in [(1, Kind::Rcas), (3, Kind::Cas)] {
        for strength in [0.2, 0.5, 1.0] {
            let constants = constants(kind, strength, SIZE, true);
            for around in [0x3800, ONE] {
                // (Twice as much is one more in a half's exponent.)
                let bright = [0x4000u16, 0x4400, 0x4C00];
                let at = made(&gpu, PROGRAMS[n], &constants, |x, y| {
                    let v = if y == 8 && x % 8 == 4 { bright[(x as usize / 8) % 3] } else { around };
                    [v, v, v, ONE]
                });
                for (i, was) in bright.into_iter().enumerate() {
                    let is = at(8 * i as u32 + 4, 8);
                    assert!(is > was && is < was + 0x400, "{kind:?} at {strength}: {was:#x} became {is:#x}");
                }
            }
        }
    }
}

/// The sun, a small round of light 2048 to 61440 in a sky of 1: it stays as bright as it was, for its flare is made of what is brightest.
#[test]
fn the_sun_keeps_its_light() {
    let Some(gpu) = Gpu::get() else { return };
    let light = |half: u16| f64::from(half & 0x3FF | 0x400) * 2f64.powi(i32::from(half >> 10) - 25);
    for (n, kind) in [(1, Kind::Rcas), (3, Kind::Cas)] {
        for strength in [0.2, 0.5, 1.0] {
            for sun in [0x6800u16, 0x7000, 0x7800, 0x7B80] {
                let sky = |x, y| {
                    let v = if (14..18).contains(&x) && (6..10).contains(&y) { sun } else { ONE };
                    [v, v, v, ONE]
                };
                let given = constants(kind, strength, SIZE, true);
                let at = made(&gpu, PROGRAMS[n], &given, sky);
                for (x, y) in [(14, 6), (15, 7), (16, 8), (17, 9)] {
                    let is = light(at(x, y)) / light(sun);
                    assert!((0.9..=5.0 / 3.0 + 0.1).contains(&is), "{kind:?} at {strength}: {is:.3} of {} at {x}, {y}", light(sun));
                }
                assert!(light(at(4, 4)) < 1.01 && light(at(13, 7)) <= 1.01, "{kind:?} at {strength}: the sky is {} and {}", light(at(4, 4)), light(at(13, 7)));
            }
        }
    }
    assert!(gpu.complaints().is_empty(), "{:?}", gpu.complaints());
}

#[test]
fn a_strength_is_what_each_program_takes_for_it() {
    let first = |kind, strength| f32::from_bits(constants(kind, strength, SIZE, false)[0]);
    assert_eq!([first(Kind::Rcas, 0.5), first(Kind::Cas, 0.5), first(Kind::Cas, 0.0)], [0.5, -0.1, 0.0]);
    let nis = of_nis(0.5, SIZE, false);
    assert_eq!((f32::from_bits(nis[8]), &nis[18..]), (0.4, &[0, 0, 32, 16, 0, 0, 31, 15, 0, 0][..]));
}

/// What the pass takes by itself, with what stands before and behind it in a frame; the other half is `the_last_draw_with_and_without_sharpening` in
/// `screen_tests.rs`.
#[test]
#[ignore = "a measurement, for by hand"]
fn sharpening_by_itself() {
    let Some(gpu) = Gpu::get() else { return };
    const TIMES: u32 = 400;
    const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
    for size in [[2560u32, 1440], [3840, 2160]] {
        let [from, to] = [(); 2].map(|_| texture(&gpu.device, size, FORMAT).unwrap());
        let mut pass = Pass::new(&gpu.device, PROGRAMS[1], 3, 1, 1).unwrap();
        let constants = constants(Kind::Rcas, 0.2, size, true);
        for round in 0..3 {
            let began = Instant::now();
            gpu.run(|l| {
                for _ in 0..TIMES {
                    turn(l, &from, Is::Home, Is::Read);
                    turn(l, &to, Is::Home, Is::Written);
                    pass.run(&gpu.device, l, &constants, &[Some((&from, FORMAT))], &[(&to, FORMAT)], size.map(|s| s.div_ceil(8)));
                    turn(l, &from, Is::Read, Is::Home);
                    turn(l, &to, Is::Written, Is::Home);
                }
            });
            if round > 0 {
                println!("{size:?}: {:.4} ms a pass", began.elapsed().as_secs_f64() * 1000.0 / f64::from(TIMES));
            }
        }
    }
}
