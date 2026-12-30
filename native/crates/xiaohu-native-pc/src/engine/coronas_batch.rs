//! Thread-local batching for light corona additions (`+0x50E_9100`), behind
//! `XIAOHU_NATIVE_PC_CORONAS_BATCH=1` (off by default).
//!
//! During lighting and scene passes with many lamps, threads contend on the
//! shared corona counter (`+0x9F3_61F4`) once per corona. This hook buffers
//! up to 16 packed corona records per thread between open (`+0x4E3_AD10`) and
//! close (`+0x4E3_AF50`), reserving slots in one atomic update per batch.

use std::arch::x86_64::*;
use std::cell::{Cell, UnsafeCell};
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

const SWITCH: &str = "XIAOHU_NATIVE_PC_CORONAS_BATCH";

const ADD: usize = 0x50E_9100;
const ADD_END: usize = 0x50E_932A;
const ADD_BLAKE3: &str = "763ef15ac6f1672bfdf874caf85ccfa2388d5829f2ab8e3bb5f092f7e790d530";

const LOOP_START: usize = 0x25F_60C0;
const LOOP_END: usize = 0x25F_6236;
const LOOP_BLAKE3: &str = "fd4059d29ab98503c7a1fbe4301113bc2b62b68cb5c7abf3ea2b4658e9120a30";

const OPEN: usize = 0x4E3_AD10;
const CLOSE: usize = 0x4E3_AF50;

const CALL_OPEN: usize = 0x25F_6168;
const CALL_CLOSE: usize = 0x25F_621D;
const CALL_ADD_STRIP: usize = 0x50E_8726;
const CALL_ADD_SINGLE: usize = 0x35C_BD10;

const ROOM: usize = 0x9F3_61F0;
const COUNT: usize = 0x9F3_61F4;
const ITEMS: usize = 0x9F3_6200;
const STRIDE: usize = 0x50;
const BATCH: usize = 16;

const CONST_HALF: usize = 0x5FC_6F08;
const CONST_MOST: usize = 0x615_9CA8;
const CONST_LEAST: usize = 0x615_9EF4;

static BASE: AtomicUsize = AtomicUsize::new(0);

#[repr(C)]
#[derive(Clone, Copy)]
struct Corona {
    place: [f32; 3],
    tint: u32,
    facing: [f32; 4],
    glow: f32,
    color: u32,
    size: f32,
    haze: f32,
    pull: f32,
    group: u32,
    marks: u32,
    owner: [u32; 2],
}

const _: () = assert!(std::mem::size_of::<Corona>() == 0x44);

type AddFn = unsafe extern "win64" fn(
    *const f32,
    f32,
    u32,
    f32,
    f32,
    *const f32,
    f32,
    f32,
    f32,
    u16,
    f32,
    u32,
    u32,
    u64,
);
type ActFn = unsafe extern "win64" fn(usize);

thread_local! {
    static HELD: UnsafeCell<[MaybeUninit<Corona>; BATCH]> =
        const { UnsafeCell::new([MaybeUninit::uninit(); BATCH]) };
    static COUNTED: Cell<usize> = const { Cell::new(0) };
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
}

const fn call_bytes(at: usize, target: usize) -> [u8; 5] {
    let disp = (target as isize - (at as isize + 5)) as i32;
    let [a, b, c, d] = disp.to_le_bytes();
    [0xE8, a, b, c, d]
}

fn reserve_slots(count: &AtomicU32, room: u32, want: u32) -> (u32, u32) {
    let mut first = count.load(Ordering::Relaxed);
    loop {
        let taken = room.saturating_sub(first).min(want);
        if taken == 0 {
            return (first, 0);
        }
        match count.compare_exchange_weak(
            first,
            first + taken,
            Ordering::AcqRel,
            Ordering::Relaxed,
        ) {
            Ok(_) => return (first, taken),
            Err(now) => first = now,
        }
    }
}

unsafe fn read_global<T: Copy>(rva: usize) -> T {
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: `rva` is a verified global in the mapped retail image.
    unsafe { ((base + rva) as *const T).read() }
}

unsafe fn hold(corona: Corona) {
    let count = COUNTED.get();
    HELD.with(|held| {
        // SAFETY: thread-local buffer, unique access on this thread.
        unsafe { (*held.get())[count % BATCH].write(corona) };
    });
    COUNTED.set(count + 1);
    if count + 1 == BATCH {
        // SAFETY: `BATCH` entries were initialized in `HELD`.
        unsafe { publish() };
    }
}

#[target_feature(enable = "avx,fma")]
unsafe fn pack_corona(
    place: *const f32,
    glow: f32,
    color: u32,
    size: f32,
    haze: f32,
    facing: *const f32,
    spread: f32,
    inner: f32,
    outer: f32,
    kind: u16,
    pull: f32,
    group: u32,
    marks: u32,
    owner: u64,
) -> Corona {
    // SAFETY: constants and caller pointers match the retail `ADD` contract; AVX/FMA verified at install.
    unsafe {
        let (most, least) = (read_global::<f32>(CONST_MOST), read_global::<f32>(CONST_LEAST));
        let outside = inner < 0.0 || outer < 0.0 || most < inner || most < outer;
        let (mut glow, mut inner, mut outer) = (glow, inner, outer);
        if outside || !(glow > least) {
            glow = if glow > least { glow } else { least };
            let clamp_angle = |angle: f32| {
                if angle < 0.0 {
                    0.0
                } else if most < angle {
                    most
                } else {
                    angle
                }
            };
            inner = clamp_angle(inner);
            outer = clamp_angle(outer);
        }
        let aim = _mm_loadu_ps(facing);
        let squares = _mm_blend_ps::<8>(_mm_mul_ps(aim, aim), _mm_setzero_ps());
        let length = _mm_hadd_ps(squares, squares);
        let length = _mm_hadd_ps(length, length);
        let rough = _mm_rsqrt_ps(length);
        let half = _mm_set1_ps(read_global::<f32>(CONST_HALF));
        let error = _mm_mul_ps(_mm_mul_ps(rough, rough), length);
        let error = _mm_fmsub_ps(half, error, half);
        let scale = _mm_fmadd_ps(error, rough, rough);
        let mut unit = [0.0f32; 4];
        _mm_storeu_ps(unit.as_mut_ptr(), _mm_mul_ps(scale, aim));
        unit[3] = spread;
        let whole = |angle: f32| _mm_cvttss_si32(_mm_set_ss(angle)) as u32;
        Corona {
            place: place.cast::<[f32; 3]>().read_unaligned(),
            tint: (whole(inner) << 24) | ((whole(outer) & 0xFF) << 16) | u32::from(kind),
            facing: unit,
            glow,
            color,
            size,
            haze,
            pull,
            group,
            marks,
            owner: [owner as u32, (owner >> 32) as u32],
        }
    }
}

unsafe extern "win64" fn add(
    place: *const f32,
    glow: f32,
    color: u32,
    size: f32,
    haze: f32,
    facing: *const f32,
    spread: f32,
    inner: f32,
    outer: f32,
    kind: u16,
    pull: f32,
    group: u32,
    marks: u32,
    owner: u64,
) {
    if !ACTIVE.get() {
        let base = BASE.load(Ordering::Relaxed);
        // SAFETY: forwarding to the verified retail `ADD` function.
        let orig: AddFn = unsafe { std::mem::transmute(base + ADD) };
        unsafe {
            orig(
                place, glow, color, size, haze, facing, spread, inner, outer, kind, pull, group,
                marks, owner,
            );
        }
        return;
    }
    if glow == 0.0 || size <= 0.0 {
        return;
    }
    // SAFETY: AVX/FMA verified at install; caller pointers follow retail `ADD`.
    let packed = unsafe {
        pack_corona(
            place, glow, color, size, haze, facing, spread, inner, outer, kind, pull, group, marks,
            owner,
        )
    };
    // SAFETY: thread-local queue access.
    unsafe { hold(packed) };
}

unsafe fn publish() {
    let held_len = COUNTED.replace(0);
    if held_len == 0 {
        return;
    }
    let base = BASE.load(Ordering::Relaxed);
    HELD.with(|list| {
        // SAFETY: `held_len <= BATCH` entries were written to `HELD`, and `COUNT`/`ROOM`/`ITEMS` are verified retail globals.
        unsafe {
            let held = std::slice::from_raw_parts((*list.get()).as_ptr().cast::<Corona>(), held_len);
            let count = AtomicU32::from_ptr((base + COUNT) as *mut u32);
            let room = AtomicU32::from_ptr((base + ROOM) as *mut u32).load(Ordering::Relaxed);
            let (first, taken) = reserve_slots(count, room, held.len() as u32);
            if taken == 0 {
                return;
            }
            let to = (base + ITEMS) as *mut u8;
            let next = to.addr() + (first + taken) as usize * STRIDE;
            let prefetch_count = BATCH.min(room.saturating_sub(first + taken) as usize);
            for line in (0..prefetch_count * STRIDE).step_by(64) {
                _mm_prefetch::<_MM_HINT_T0>((next + line) as *const i8);
            }
            for (at, corona) in held[..taken as usize].iter().enumerate() {
                to.add((first as usize + at) * STRIDE)
                    .cast::<Corona>()
                    .write_unaligned(*corona);
            }
        }
    });
}

unsafe extern "win64" fn open(slot: usize) {
    COUNTED.set(0);
    ACTIVE.set(true);
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: forwarding to verified retail `OPEN`.
    let orig: ActFn = unsafe { std::mem::transmute(base + OPEN) };
    unsafe { orig(slot) };
}

unsafe extern "win64" fn close(slot: usize) {
    if ACTIVE.replace(false) {
        // SAFETY: flushes any buffered coronas before closing the slot.
        unsafe { publish() };
    }
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: forwarding to verified retail `CLOSE`.
    let orig: ActFn = unsafe { std::mem::transmute(base + CLOSE) };
    unsafe { orig(slot) };
}

/// # Safety
/// `base..base + end` is mapped readable code.
unsafe fn matches_hash(base: usize, start: usize, end: usize, expected: &str) -> bool {
    // SAFETY: caller guarantees the range is mapped.
    let code = unsafe { std::slice::from_raw_parts((base + start) as *const u8, end - start) };
    blake3::hash(code).to_hex().as_str() == expected
}

/// # Safety
/// `base` is the mapped title image and no title thread is running yet.
pub(super) unsafe fn install(base: usize) {
    if !xiaohu_native_core::switch::on(SWITCH) {
        return;
    }
    if !(is_x86_feature_detected!("avx") && is_x86_feature_detected!("fma")) {
        tracing::warn!("the engine: without {SWITCH}: CPU lacks AVX/FMA");
        return;
    }
    // SAFETY: by contract, `base` is the mapped retail image.
    let hashes_ok = unsafe {
        matches_hash(base, ADD, ADD_END, ADD_BLAKE3)
            && matches_hash(base, LOOP_START, LOOP_END, LOOP_BLAKE3)
    };
    if !hashes_ok {
        tracing::warn!("the engine: {SWITCH}: corona code differs, left as it is");
        return;
    }
    let calls = [
        (CALL_OPEN, call_bytes(CALL_OPEN, OPEN), open as *const () as usize),
        (CALL_CLOSE, call_bytes(CALL_CLOSE, CLOSE), close as *const () as usize),
        (CALL_ADD_STRIP, call_bytes(CALL_ADD_STRIP, ADD), add as *const () as usize),
        (CALL_ADD_SINGLE, call_bytes(CALL_ADD_SINGLE, ADD), add as *const () as usize),
    ];
    let sites_ok = calls.iter().all(|&(at, expected, _)| {
        // SAFETY: by contract, `base` is the mapped retail image.
        unsafe { std::slice::from_raw_parts((base + at) as *const u8, 5) == expected }
    });
    if !sites_ok {
        tracing::warn!("the engine: {SWITCH}: corona call sites differ, left as it is");
        return;
    }
    BASE.store(base, Ordering::Relaxed);
    for (at, expected, hook) in calls {
        // SAFETY: verified above and re-checked by `call_site`.
        if let Err(e) = unsafe { xiaohu_native_loader::call_site(base + at, &expected, hook) } {
            tracing::warn!("the engine: without {SWITCH} at +{at:#x}: {e}");
            return;
        }
    }
    tracing::info!("the engine: corona additions batched in blocks of {BATCH} ({SWITCH}=0: not)");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_displacements_reach_targets() {
        for (at, target) in [
            (CALL_OPEN, OPEN),
            (CALL_CLOSE, CLOSE),
            (CALL_ADD_STRIP, ADD),
            (CALL_ADD_SINGLE, ADD),
        ] {
            let bytes = call_bytes(at, target);
            assert_eq!(bytes[0], 0xE8);
            let disp = i32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
            assert_eq!((at + 5).wrapping_add_signed(disp as isize), target);
        }
    }

    #[test]
    fn reserve_slots_saturates_at_room() {
        let count = AtomicU32::new(0);
        assert_eq!(reserve_slots(&count, 20, 16), (0, 16));
        assert_eq!(count.load(Ordering::Relaxed), 16);
        assert_eq!(reserve_slots(&count, 20, 16), (16, 4));
        assert_eq!(count.load(Ordering::Relaxed), 20);
        assert_eq!(reserve_slots(&count, 20, 16), (20, 0));
    }
}
