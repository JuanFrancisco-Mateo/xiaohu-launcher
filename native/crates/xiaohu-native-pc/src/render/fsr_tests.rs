//! What the library gets for what the engine says: a library of our own keeps it.
use std::sync::Mutex;

use super::super::generate::plain;
use super::super::passes::{Is, texture, turn};
use super::super::testgpu::{Gpu, committed};
use super::generated::old;
use super::*;

/// The kinds of a chain, the version in it, and the device; a picture.
static MADE: Mutex<(Vec<u64>, u32, usize)> = Mutex::new((Vec::new(), 0, 0));
static PICTURE: Mutex<Vec<(usize, u32, u32)>> = Mutex::new(Vec::new());
static GONE: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" fn create(to: *mut *mut c_void, desc: *mut Header, _: *const c_void) -> u32 {
    let (mut kinds, mut version, mut device, mut next) = (Vec::new(), 0, 0, desc);
    while !next.is_null() {
        // SAFETY: the chain under test.
        unsafe {
            kinds.push((*next).kind);
            match (*next).kind {
                VERSION => version = (*next.cast::<Version>()).version,
                BACKEND => device = (*next.cast::<Backend>()).device as usize,
                _ => assert!((*next.cast::<Create>()).message.is_some()),
            }
            next = (*next).next;
        }
    }
    *MADE.lock().unwrap() = (kinds, version, device);
    // SAFETY: the place for the answer.
    unsafe { to.write(0x77 as *mut c_void) };
    0
}

unsafe extern "C" fn destroy(context: *mut *mut c_void, _: *const c_void) -> u32 {
    // SAFETY: what was given out above.
    GONE.fetch_add(unsafe { *context } as u64, Relaxed);
    0
}

unsafe extern "C" fn query(_: *mut *mut c_void, desc: *mut Header) -> u32 {
    // SAFETY: a question under test.
    unsafe {
        assert!((*desc).next.is_null());
        if (*desc).kind != 0x1_0004 {
            return 2;
        }
        desc.cast::<u64>().add(3).cast::<*mut i32>().read().write(18);
    }
    0
}

unsafe extern "C" fn dispatch(_: *mut *mut c_void, desc: *const Header) -> u32 {
    // SAFETY: the picture under test.
    let picture = unsafe { &*desc.cast::<Picture>() };
    assert!(picture.header.next.is_null() && !picture.list.is_null());
    assert_eq!((picture.render, picture.output, picture.sharpen, picture.sharpness), ([64, 32], [128, 64], 1, 0.5));
    *PICTURE.lock().unwrap() = picture.textures.iter().map(|t| (t.resource as usize, t.format, t.state)).collect();
    0
}

unsafe extern "C" fn configure(_: *mut *mut c_void, _: *const Header) -> u32 {
    unreachable!("nothing is configured for an upscaler")
}

#[test]
fn the_engine_s_calls_go_on_with_our_device_list_and_textures() {
    let Some(gpu) = Gpu::get() else { return };
    assert!(FSR.set(Library { create, destroy, query, dispatch, configure }).is_ok());
    // (The console's device is of a kind nobody here knows, and there is a version behind it.)
    let mut version = Version { header: alone(VERSION), version: 0x40_1000 };
    let mut console = Backend { header: Header { kind: 0x99, next: &mut version.header }, device: std::ptr::null_mut() };
    let desc = Create { header: Header { kind: CREATE, next: &mut console.header }, flags: 1, most: [64, 32], output: [128, 64], message: None };
    // SAFETY: a description as the engine's.
    let mut context = unsafe { Context::new(&gpu.device, (&raw const desc).cast()) }.unwrap();
    assert_eq!(*MADE.lock().unwrap(), (vec![CREATE, BACKEND, VERSION], 0x40_1000, gpu.device.as_raw() as usize));

    let mut count = 0i32;
    let ask = [0x1_0004u64, 0x1234, 64 | 128 << 32, &raw mut count as u64];
    // SAFETY: a question with a place for the answer; the chain in it is nobody's.
    assert_eq!((unsafe { context.query(ask.as_ptr().cast()) }, count), (Some(0), 18));

    let [color, out] = [[64, 32], [128, 64]].map(|size| texture(&gpu.device, size, DXGI_FORMAT_R16G16B16A16_FLOAT).unwrap());
    // SAFETY: a structure of plain numbers.
    let mut picture: Picture = unsafe { std::mem::zeroed() };
    (picture.header.kind, picture.render, picture.output) = (0x1_0001, [64, 32], [128, 64]);
    picture.textures[3].resource = 0x5555 as *mut c_void;
    gpu.run(|list| {
        turn(list, &color, Is::Home, Is::Read);
        turn(list, &out, Is::Home, Is::Written);
        // SAFETY: a description as the engine's, an open list.
        unsafe { context.record(list, (&raw const picture).cast(), [Some(&color), None, None, None, None, None, Some(&out)], 0.5) }.unwrap();
        turn(list, &color, Is::Read, Is::Home);
        turn(list, &out, Is::Written, Is::Home);
    });
    let mut want = vec![(0, 0, 0); 7];
    (want[0], want[OUT]) = ((color.as_raw() as usize, 4, READ), (out.as_raw() as usize, 4, WRITTEN));
    assert_eq!(*PICTURE.lock().unwrap(), want);
    drop(context);
    assert_eq!(GONE.load(Relaxed), 0x77);
}

#[test]
fn the_player_s_upscaler_takes_the_place_of_amd_s_in_a_copy() {
    let root = std::env::temp_dir().join(format!("xiaohu-native-fsr-own-{}", std::process::id()));
    let (home, amd) = (root.join("home"), root.join("fsr"));
    std::fs::create_dir_all(&amd).unwrap();
    std::fs::write(amd.join(LIBRARY), "loader").unwrap();
    std::fs::write(amd.join(UPSCALER), "amd's").unwrap();
    assert!(with_own(&home, &amd).unwrap_err().contains("is not there"));
    std::fs::create_dir_all(home.join("fsr4-int8")).unwrap();
    // (Of the same length: it is the bytes that count.)
    for theirs in ["own 1", "own 2"] {
        std::fs::write(home.join("fsr4-int8").join(UPSCALER), theirs).unwrap();
        let made = with_own(&home, &amd).unwrap();
        assert_eq!([LIBRARY, UPSCALER].map(|n| std::fs::read_to_string(made.join(n)).unwrap()), ["loader", theirs]);
    }
    assert_eq!(std::fs::read_to_string(amd.join(UPSCALER)).unwrap(), "amd's");
    // From another folder of AMD's: nothing of the first one's stays. And from the copy itself, which stays as it is.
    let (other, made) = (root.join("other"), home.join("amd-fidelityfx-int8"));
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join(LIBRARY), "another").unwrap();
    std::fs::write(amd.join("amd_fidelityfx_more_dx12.dll"), "more").unwrap();
    with_own(&home, &amd).unwrap();
    assert!(made.join("amd_fidelityfx_more_dx12.dll").is_file());
    for from in [&other, &made] {
        assert_eq!(with_own(&home, from).unwrap(), made);
        assert_eq!([LIBRARY, UPSCALER].map(|n| std::fs::read_to_string(made.join(n)).unwrap()), ["another", "own 2"]);
        assert!(!made.join("amd_fidelityfx_more_dx12.dll").exists());
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// AMD's own library, where `XIAOHU_NATIVE_FSR_PATH` names a folder with it: a light square is as sharp and where it was in the larger picture. With
/// `XIAOHU_NATIVE_D3D_DEBUG=1` Direct3D's debug layer looks on.
#[test]
fn the_library_makes_a_picture_larger() {
    let Some(folder) = std::env::var_os("XIAOHU_NATIVE_FSR_PATH").map(PathBuf::from).filter(|f| [LIBRARY, UPSCALER].iter().all(|n| f.join(n).is_file())) else { return };
    let Some(gpu) = Gpu::get() else { return };
    let library: &'static Library = Box::leak(Box::new(load(&folder).unwrap().0));
    // (`XIAOHU_NATIVE_FSR_VERSION=3.1` has the older one do it.)
    let all = versions(library, &gpu.device, CREATE);
    let three = if wants_three(std::env::var("XIAOHU_NATIVE_FSR_VERSION").ok().as_deref(), None) { newest_three(&all) } else { None };
    println!("versions: {}; asked for: {three:?}", named(&all));
    const SMALL: [u32; 2] = [640, 360];
    const LARGE: [u32; 2] = [1280, 720];
    let format = DXGI_FORMAT_R16G16B16A16_FLOAT;
    let texture = |size, format, flags| generate::texture(&gpu.device, &plain(size, format, flags)).unwrap();
    let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, u64::from(LARGE[0] * 8 * LARGE[1]), D3D12_RESOURCE_FLAG_NONE);
    let filled = |t: &ID3D12Resource, size: [u32; 2], pitch: u32, format, value: &dyn Fn(u32, u32) -> Vec<u8>| {
        let rows = (0..size[1]).flat_map(|y| {
            let mut row: Vec<u8> = (0..size[0]).flat_map(|x| value(x, y)).collect();
            row.resize(pitch as usize, 0);
            row
        });
        gpu.write_buffer(&buffer, 0, &rows.collect::<Vec<u8>>());
        gpu.copy_rows(t, &buffer, format, size, pitch, true);
        // (That copy leaves it where a copy writes.)
        // SAFETY: an open list, a texture that is there.
        gpu.run(|list| unsafe { old(list, &[t], D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON) });
    };
    let color = texture(SMALL, format, D3D12_RESOURCE_FLAG_NONE);
    let depth = texture(SMALL, DXGI_FORMAT_R32_TYPELESS, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL);
    let vectors = texture(SMALL, DXGI_FORMAT_R16G16_FLOAT, D3D12_RESOURCE_FLAG_NONE);
    let exposure = texture([1, 1], DXGI_FORMAT_R32_FLOAT, D3D12_RESOURCE_FLAG_NONE);
    let mask = texture(SMALL, DXGI_FORMAT_R8_UNORM, D3D12_RESOURCE_FLAG_NONE);
    let out = texture(LARGE, format, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
    // (1.0 and an eighth, as half floats.)
    let inside = |x: u32, y: u32| (200..280).contains(&x) && (140..220).contains(&y);
    filled(&color, SMALL, SMALL[0] * 8, format, &|x, y| [if inside(x, y) { 0x3C00u16 } else { 0x3000 }; 3].into_iter().chain([0x3C00]).flat_map(u16::to_le_bytes).collect());
    filled(&depth, SMALL, SMALL[0] * 4, DXGI_FORMAT_R32_FLOAT, &|x, y| if inside(x, y) { 0.05f32 } else { 0.001 }.to_le_bytes().to_vec());
    filled(&vectors, SMALL, SMALL[0] * 4, DXGI_FORMAT_R16G16_FLOAT, &|_, _| vec![0; 4]);
    filled(&exposure, [1, 1], 256, DXGI_FORMAT_R32_FLOAT, &|_, _| 1f32.to_le_bytes().to_vec());
    filled(&mask, SMALL, SMALL[0], DXGI_FORMAT_R8_UNORM, &|_, _| vec![0]);

    let mut version = Version { header: alone(VERSION), version: 4 << 22 | 2 };
    // (Bright pictures, and depth that is greatest near by.)
    let desc = Create { header: Header { kind: CREATE, next: &mut version.header }, flags: 1 | 1 << 3, most: SMALL, output: LARGE, message: None };
    // SAFETY: a description as the engine's.
    let mut context = unsafe { Context::of(library, &gpu.device, (&raw const desc).cast(), three.map(|v| v.0)) }.unwrap();
    // SAFETY: a structure of plain numbers.
    let mut picture: Picture = unsafe { std::mem::zeroed() };
    (picture.header.kind, picture.render, picture.output) = (0x1_0001, SMALL, LARGE);
    (picture.vectors, picture.milliseconds, picture.pre_exposure) = ([1.0, 1.0], 20.0, 1.0);
    (picture.planes, picture.fov, picture.meters) = ([f32::MAX, 0.1], 1.0, 1.0);
    for n in 0..8 {
        picture.reset = u8::from(n == 0);
        gpu.run(|list| {
            // (One mask for both.)
            let textures = [Some(&color), Some(&depth), Some(&vectors), Some(&exposure), Some(&mask), Some(&mask), Some(&out)];
            // (As `dlss.rs` does it around the engine's call.)
            let reads = [&color, &depth, &vectors, &exposure, &mask];
            turn(list, &out, Is::Home, Is::Written);
            reads.iter().for_each(|t| turn(list, t, Is::Home, Is::Read));
            // SAFETY: a description as the engine's, an open list; the textures live until it has run.
            unsafe { context.record(list, (&raw const picture).cast(), textures, 0.0) }.unwrap();
            reads.iter().for_each(|t| turn(list, t, Is::Read, Is::Home));
            turn(list, &out, Is::Written, Is::Home);
        });
    }
    gpu.copy_rows(&out, &buffer, format, LARGE, LARGE[0] * 8, false);
    let row = gpu.read_buffer(&buffer, u64::from(LARGE[0] * 8 * 360), u64::from(LARGE[0] * 8));
    let light: Vec<usize> = row.chunks_exact(8).enumerate().filter(|(_, t)| u16::from_le_bytes([t[0], t[1]]) > 0x3800).map(|(x, _)| x).collect();
    let (from, to) = (light[0], light[light.len() - 1]);
    println!("the square lies from {from} to {to}");
    assert!(from.abs_diff(400) <= 3 && to.abs_diff(559) <= 3 && light.len() == to - from + 1, "{from} to {to}, not 400 to 559");
    drop(context);
    if std::env::var("XIAOHU_NATIVE_D3D_DEBUG").is_ok_and(|v| v == "1") {
        assert!(gpu.device.cast::<ID3D12InfoQueue>().is_ok(), "the debug layer is not there to complain");
    }
    let complaints = gpu.complaints();
    assert!(complaints.is_empty(), "{}", complaints.join(" | "));
}

#[test]
fn fsr_3_1_answers_only_where_it_is_asked_for() {
    let cards = [None, Some(Radeon::Rdna2), Some(Radeon::Rdna3), Some(Radeon::Later)];
    let on = |said| cards.map(|card| wants_three(said, card));
    for said in [None, Some(""), Some("auto"), Some("4"), Some("4.1"), Some("cards")] {
        assert_eq!(on(said), [false; 4], "{said:?}");
    }
    for said in ["3", "3.1", " 3.1 "] {
        assert_eq!(on(Some(said)), [true; 4], "{said:?}");
    }
    assert_eq!([on(Some("card")), on(Some(" Card"))], [[false, true, true, false]; 2]);
    let all = |names: &[&str]| names.iter().zip(1..).map(|(name, id)| (id, (*name).to_owned())).collect::<Vec<(u64, String)>>();
    let of = |names: &[&str]| newest_three(&all(names)).map(|v| v.0);
    assert_eq!(of(&["4.1.2", "3.1.6", "3.1.10", "2.3.4"]), Some(3));
    assert_eq!(of(&["FSR 3.1.6", "4.0.2"]), Some(1));
    assert_eq!(of(&["4.1.2", "3.0.9", "2.3.4", "?", ""]), None);
    assert_eq!(newest_three(&[(0, "3.1.6".to_owned())]), None, "a version without a number cannot be asked for");
}

#[test]
fn fsr_3_1_is_tried_after_a_refusal_only_by_auto() {
    for said in [None, Some(""), Some("3.1"), Some("card"), Some("4")] {
        assert!(!tries_three_next(said), "{said:?}");
    }
    assert!(tries_three_next(Some("auto")) && tries_three_next(Some(" Auto ")));
}

#[test]
fn sanitize_picture_guards_bad_scalars_and_applies_forced_reset() {
    // SAFETY: plain numeric struct.
    let mut pic: Picture = unsafe { std::mem::zeroed() };
    pic.jitter = [f32::NAN, -0.25];
    pic.vectors = [0.0, f32::NEG_INFINITY];
    pic.pre_exposure = -1.0;
    pic.milliseconds = 0.0;
    pic.reset = 0;
    sanitize_picture(&mut pic, true);
    assert_eq!(pic.jitter, [0.0, -0.25]);
    assert_eq!(pic.vectors, [1.0, 1.0]);
    assert_eq!(pic.pre_exposure, 1.0);
    assert_eq!(pic.milliseconds, 16.667);
    assert_eq!(pic.reset, 1);
    pic.reset = 0;
    pic.vectors = [-1.0, -1.0];
    pic.pre_exposure = 2.0;
    pic.milliseconds = 8.33;
    sanitize_picture(&mut pic, false);
    assert_eq!((pic.vectors, pic.pre_exposure, pic.milliseconds, pic.reset), ([-1.0, -1.0], 2.0, 8.33, 0));
}

unsafe extern "C" fn begins_with_nothing(_: *mut *mut c_void, _: *mut Header, _: *const c_void) -> u32 {
    3
}

unsafe extern "C" fn goes(_: *mut *mut c_void, _: *const c_void) -> u32 {
    0
}

/// Refuses each picture, and says in its answer whether that was to count nothing before it.
unsafe extern "C" fn refuses(_: *mut *mut c_void, desc: *const Header) -> u32 {
    // SAFETY: the picture under test.
    10 + u32::from(unsafe { &*desc.cast::<Picture>() }.reset)
}

#[test]
fn what_the_engine_wants_of_fsr_is_kept_for_another_try() {
    let mut version = Version { header: alone(VERSION), version: 0x40_1000 };
    let mut console = Backend { header: Header { kind: 0x99, next: &mut version.header }, device: std::ptr::null_mut() };
    let desc = Create { header: Header { kind: CREATE, next: &mut console.header }, flags: 9, most: [64, 32], output: [128, 64], message: None };
    // SAFETY: a description as the engine's.
    let kept = unsafe { Described::of((&raw const desc).cast()) };
    assert_eq!(kept, Described { flags: 9, most: [64, 32], output: [128, 64], version: Some(0x40_1000) });
    // The library gets the same again, and nothing of the console's.
    // SAFETY: as above.
    assert_eq!(kept.with(|desc| unsafe { Described::of(desc) }), kept);
    let without = Described { version: None, ..kept };
    // SAFETY: as above.
    assert_eq!(without.with(|desc| unsafe { Described::of(desc) }), without);
}

/// AMD's library refuses to begin, and refuses a picture: the player sees the engine's own, stretched, and neither the one before nor black.
#[test]
fn a_picture_fsr_refuses_is_stretched() {
    const FROM: [u32; 2] = [16, 8];
    const TO: [u32; 2] = [32, 16];
    const PITCH: u32 = 512;
    let format = DXGI_FORMAT_R32G32B32A32_FLOAT;
    let Some(gpu) = Gpu::get() else { return };
    let library: &'static Library = Box::leak(Box::new(Library { create: begins_with_nothing, destroy: goes, query, dispatch: refuses, configure }));
    let kept = Described { flags: 1, most: FROM, output: TO, version: None };
    // SAFETY: a description as the engine's.
    let why = kept.with(|desc| unsafe { Context::of(library, &gpu.device, desc, None) }).err().unwrap();
    assert!(why.contains("is refused (3)"), "{why}");

    let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, u64::from(PITCH * TO[1]), D3D12_RESOURCE_FLAG_NONE);
    let [color, out] = [FROM, TO].map(|size| texture(&gpu.device, size, format).unwrap());
    let filled = |into: &ID3D12Resource, size: [u32; 2], value: f32| {
        gpu.write_buffer(&buffer, 0, &value.to_le_bytes().repeat((PITCH * TO[1] / 4) as usize));
        gpu.copy_rows(into, &buffer, format, size, PITCH, true);
        // (That copy leaves it where a copy writes.)
        // SAFETY: an open list, a texture that is there.
        gpu.run(|list| unsafe { old(list, &[into], D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON) });
    };
    filled(&color, FROM, 3.5);
    // (The picture before.)
    filled(&out, TO, 1.0);
    let mut context = Context { library, made: 0x99 as *mut c_void };
    // SAFETY: a structure of plain numbers.
    let mut picture: Picture = unsafe { std::mem::zeroed() };
    (picture.header.kind, picture.render, picture.output) = (0x1_0001, FROM, TO);
    let mut missed = 0;
    gpu.run(|list| {
        // (As `dlss.rs` does it around the engine's call.)
        turn(list, &out, Is::Home, Is::Written);
        turn(list, &color, Is::Home, Is::Read);
        // SAFETY: a description as the engine's, an open list; the textures live until it has run.
        let mut asks = |force_reset| unsafe { context.record_clean(list, (&raw const picture).cast(), [Some(&color), None, None, None, None, None, Some(&out)], 0.0, false, force_reset) }.unwrap_err();
        let why = asks(false);
        assert!(why.contains("(10)"), "{why}");
        // The first one after it counts nothing before it, whether or not the numbers are cleaned.
        assert!(asks(true).contains("(11)"));
        turn(list, &color, Is::Read, Is::Home);
        super::super::dlss::without_fsr(why, &mut missed, || super::super::stretch::record(&gpu.device, list, (&color, format), FROM, (&out, format), TO, [0.0; 2])).unwrap();
        turn(list, &out, Is::Written, Is::Home);
    });
    assert_eq!(missed, 1);
    let (why, by_dlss) = super::super::dlss::fsr_makes_none().unwrap();
    assert!(why.contains("refuses a picture (10)") && !by_dlss, "{why}");
    gpu.copy_rows(&out, &buffer, format, TO, PITCH, false);
    let got = gpu.read_buffer(&buffer, 0, u64::from(PITCH * TO[1]));
    for (y, row) in got.chunks_exact(PITCH as usize).enumerate() {
        for (x, texel) in row[..16 * TO[0] as usize].chunks_exact(16).enumerate() {
            let red = f32::from_le_bytes(texel[..4].try_into().unwrap());
            assert!((red - 3.5).abs() < 1e-4, "{x} {y}: {red}");
        }
    }
    // Where that fails too the engine is told so.
    assert_eq!(super::super::dlss::without_fsr("no".into(), &mut missed, || Err("no program".into())), Err("no program".to_owned()));
    assert_eq!(missed, 2);
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

#[test]
fn radeon_fsr31_default_selects_3_1_on_rdna2_and_rdna3_only() {
    let cards = [None, Some(Radeon::Rdna2), Some(Radeon::Rdna3), Some(Radeon::Later)];
    assert_eq!(cards.map(|c| wants_three_with(None, c, false)), [false; 4]);
    assert_eq!(cards.map(|c| wants_three_with(None, c, true)), [false, true, true, false]);
    // Explicit override still wins when the default switch is on.
    assert_eq!(cards.map(|c| wants_three_with(Some("auto"), c, true)), [false; 4]);
    assert_eq!(cards.map(|c| wants_three_with(Some("3.1"), c, true)), [true; 4]);
    // The player's word "faster" does what the switch does, on the same cards, and a version that is named goes before it too.
    assert_eq!([prefers_three(false, false), prefers_three(true, false), prefers_three(false, true)], [false, true, true]);
    assert_eq!(cards.map(|c| wants_three_with(None, c, prefers_three(false, true))), [false, true, true, false]);
    assert_eq!(cards.map(|c| wants_three_with(Some("4"), c, prefers_three(false, true))), [false; 4]);
}
