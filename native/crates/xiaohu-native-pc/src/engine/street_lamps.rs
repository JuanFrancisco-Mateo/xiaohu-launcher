//! Lights the road under distant street lamps from 60 m out to 850 m at dusk and night.
//!
//! By default the title only creates point lights for nearby street-lamp models (roughly out to 60 m), leaving
//! streets dark ahead of the camera and popping lights in as models stream. At dusk and night this scans the
//! engine's distant-light tile table, caches street-lamp entries per tile by light signature, fades each light
//! in where the close model ends (`52..66 m * draw_scale`) and out between `650..850 m`, and re-inserts city
//! lights after the engine's join pass so distant lamps never evict nearby shadow-casting lights.
//!
//! Off by default (`XIAOHU_NATIVE_STREET_LAMPS=1` enables it). Whom it is from stands in `native/NOTICE.md`.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

use crate::title::get;

const SWITCH: &str = "XIAOHU_NATIVE_STREET_LAMPS";

/// Where distant street-lamp light ends, and how far before that it fades out.
const END: f32 = 850.0;
const FADE: f32 = 200.0;
/// Range over which the close lamp hands off to the distant light (both scaled by `rva::DRAWN`).
const NEAR: [f32; 2] = [52.0, 66.0];

mod rva {
    /// Distant-lights ready flag and tile table `(capacity, count, rows_ptr)`.
    pub const READY: usize = 0x6b5_26ec;
    pub const TILES: usize = 0x898_2230;
    /// Frame draw-distance / zoom scale factor.
    pub const DRAWN: usize = 0xa15_e100;
    pub const CAMERA_AT: usize = 0x208_dc20;
    pub const CAMERA_TURN: usize = 0x3ce_1a50;
    pub const CAMERA_ANGLE: usize = 0x3ce_1a90;
    pub const LIGHT: usize = 0x3c3_4b80;
    /// Frame light list count, lock, lock/unlock helpers, and insertion routine.
    pub const LISTED: usize = 0x88c_d814;
    pub const LOCK: usize = 0x87b_a8c8;
    pub const TAKE: usize = 0x4b40;
    pub const GIVE: usize = 0x4d9_dab0;
    pub const PUT: usize = 0x22_8860;
    /// City light array count, base pointer, and distance table.
    pub const CITY: usize = 0x765_b054;
    pub const CITY_AT: usize = 0x765_b058;
    pub const CITY_FAR: usize = 0x765_a6f8;
    /// Call site that joins city lights into the frame light list, and its callee.
    pub const JOINS: (usize, [u8; 5]) = (0x3d7_5fa4, [0xe8, 0x77, 0x00, 0x88, 0xfe]);
    pub const JOIN: usize = 0x25f_6020;
}

/// Frame light-list capacity and headroom reserved for newly visible lights.
const PLACES: usize = 384;
const SPARE: usize = 40;
/// City light row stride and index field (`u32::MAX` means empty).
const ROW: usize = 0x3e0;
const NUMBER: usize = 0x3d0;

/// Single call site to the per-frame weather update (`call +0x2370F50`). Chains cleanly with function-entry detours.
const UPDATE: (usize, [u8; 5]) = (0xB0_C9BD, [0xE8, 0x8E, 0x45, 0x86, 0x01]);
const UPDATES: usize = 0x237_0F50;

const VERIFY_SITES: [(usize, &[u8]); 6] = [
    (rva::JOIN, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x48, 0x8d, 0x0d, 0x9a, 0x48, 0x1c, 0x06]),
    (rva::PUT, &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30]),
    (rva::TAKE, &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28, 0x8b, 0x69, 0x1c]),
    (rva::GIVE, &[0x48, 0x8b, 0x01, 0xff, 0x49, 0x10]),
    (UPDATE.0, &UPDATE.1),
    (rva::JOINS.0, &rva::JOINS.1),
];

/// Smoothed demand of non-street-lamp lights and how many distant street lamps we injected this frame.
static OTHERS: AtomicUsize = AtomicUsize::new(PLACES);
static OURS: AtomicUsize = AtomicUsize::new(0);
static BASE_OF_LIST: AtomicUsize = AtomicUsize::new(0);
static BASE: AtomicUsize = AtomicUsize::new(0);
static CLOCK: AtomicUsize = AtomicUsize::new(0);

fn enabled_from(raw: Option<&str>) -> bool {
    raw.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

fn needed(were: usize, are: usize) -> usize {
    are.max(were.saturating_sub(1)).min(PLACES)
}

fn until(distances: impl ExactSizeIterator<Item = f32>, room: usize) -> f32 {
    let some = room * 4 / 5;
    if distances.len() <= some { END } else { distances.skip(some).next().unwrap_or(END).min(END) }
}

/// After the engine's city-light join stops at a full list, re-insert remaining city lights via `PUT` so
/// closer city/hotel lights always displace farther distant street lamps rather than flickering.
extern "system" fn joins() {
    let base = BASE_OF_LIST.load(Relaxed);
    // SAFETY: engine functions and frame lists called on the engine's own thread at the exact call site.
    unsafe {
        let before = get::<u32>(base + rva::LISTED) as usize;
        std::mem::transmute::<usize, extern "system" fn()>(base + rva::JOIN)();
        let (many, first, far) = (get::<u32>(base + rva::CITY) as usize, get::<usize>(base + rva::CITY_AT), get::<usize>(base + rva::CITY_FAR));
        if first == 0 || far == 0 || many > PLACES {
            return;
        }
        let rows = (0..many).map(|i| first + i * ROW).filter(|row| get::<u32>(row + NUMBER) != u32::MAX);
        let others = before.saturating_sub(OURS.swap(0, Relaxed)) + rows.clone().count();
        OTHERS.store(needed(OTHERS.load(Relaxed), others), Relaxed);
        let mut left = rows.skip(PLACES.saturating_sub(before).max(1)).peekable();
        if left.peek().is_none() {
            return;
        }
        let take: extern "system" fn(usize) = std::mem::transmute(base + rva::TAKE);
        let give: extern "system" fn(usize) = std::mem::transmute(base + rva::GIVE);
        let put_in: extern "system" fn(usize, f32) -> i32 = std::mem::transmute(base + rva::PUT);
        take(base + rva::LOCK);
        for row in left {
            put_in(row, get::<f32>(far + get::<u32>(row + NUMBER) as usize * 8 + 4));
        }
        give(base + rva::LOCK);
    }
}

extern "system" fn updated() {
    // SAFETY: calls the verified weather update on the engine's thread, then appends distant lamps.
    unsafe {
        std::mem::transmute::<usize, extern "system" fn()>(BASE_OF_LIST.load(Relaxed) + UPDATES)();
        after();
    }
}

/// # Safety
/// The retail image for [`crate::title::BUILD`] is mapped at `base`; no title threads are running.
unsafe fn verify(base: usize) -> Result<(), String> {
    for (at, bytes) in VERIFY_SITES {
        // SAFETY: read-only byte check inside the mapped retail image.
        if unsafe { std::slice::from_raw_parts((base + at) as *const u8, bytes.len()) } != bytes {
            return Err(format!("unexpected code at +{at:#x}"));
        }
    }
    Ok(())
}

/// # Safety
/// Same as [`verify`].
unsafe fn all_join(base: usize) -> Result<(), String> {
    // SAFETY: forwarded from caller.
    unsafe { verify(base) }?;
    BASE_OF_LIST.store(base, Relaxed);
    // SAFETY: verified call sites patched before title threads start.
    unsafe {
        xiaohu_native_loader::call_site(base + rva::JOINS.0, &rva::JOINS.1, joins as *const () as usize).map_err(|e| e.to_string())?;
        xiaohu_native_loader::call_site(base + UPDATE.0, &UPDATE.1, updated as *const () as usize).map_err(|e| e.to_string())
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Evening/night intensity in `[0, 1]` from the title's `[hour, minute, second]` clock (0 by day).
fn evening([hour, minute, second]: [i32; 3]) -> f32 {
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0..60).contains(&second) {
        return 0.0;
    }
    let hour = hour as f32 + minute as f32 / 60.0 + second as f32 / 3600.0;
    smooth(((hour - 12.0).abs() - 5.0) / 2.0)
}

/// Distance weight for a lamp at squared distance `square` with current draw scale `drawn`.
fn share(square: f32, drawn: f32) -> f32 {
    let drawn = if drawn.is_finite() { drawn.clamp(0.25, 4.0) } else { 1.0 };
    let [from, to] = NEAR.map(|d| (d * drawn).powi(2));
    smooth((END - square.sqrt()) / FADE) * smooth((square - from) / (to - from))
}

/// Identifies street lamps in the distant-light table by `(rgb, power, preset)` signature.
fn is_lamp(rgb: u32, power: f32, preset: u16) -> bool {
    match (rgb, preset) {
        (0xffe5f2ff, 0) => matches!(power, 64.0 | 120.0 | 218.0 | 250.0 | 500.0),
        (0xffffddcb, 0) => (power - 368.63).abs() < 0.01,
        (0xff0e89ff, 7) => power == 800.0,
        (0xfff2e1ff, 7) => power == 160.0,
        (0xff57a7ff, 7) => power == 636.0,
        (0xff005aff, 6) | (0xffd7fff9, 0) => power == 325.0,
        (0xfff2e1ff, 4) => power == 500.0,
        (0xffd0fff0, 0) => power == 320.0,
        (0xffb5f6ff, 0) => power == 40.0,
        _ => false,
    }
}

#[repr(C, align(16))]
#[derive(Default)]
struct Vector([f32; 4]);

#[derive(Default)]
struct Tile {
    of: [usize; 4],
    lamps: Vec<u16>,
}

impl Tile {
    /// # Safety
    /// `data` points to an engine distant-light tile with `n` entries on the update thread.
    unsafe fn find(&mut self, data: usize, n: usize, id: usize) {
        // SAFETY: caller guarantees valid tile memory; every sub-array length and pointer is checked first.
        unsafe {
            let of = [data, get::<usize>(data), n, id];
            if self.of == of {
                return;
            }
            self.of = [0; 4];
            self.lamps.clear();
            let list = |k: usize| get::<usize>(data + 16 * k);
            if [0, 1, 2, 6, 8, 9, 10].iter().any(|&k| usize::from(get::<u16>(data + 16 * k + 8)) != n || list(k) == 0) {
                return;
            }
            let (rgb, power, flags, preset, kind, extra) = (list(1), list(2), list(6), list(8), list(9), list(10));
            self.lamps.extend(
                (0..n)
                    .filter(|&j| {
                        get::<u8>(kind + j) == 1
                            && get::<u8>(extra + j) == 0
                            && get::<u16>(flags + 2 * j) == 0
                            && is_lamp(get(rgb + 4 * j), get(power + 4 * j), get(preset + 2 * j))
                    })
                    .map(|j| j as u16),
            );
            self.of = of;
        }
    }
}

/// # Safety
/// Called once per frame on the engine's weather-update thread after the retail update.
unsafe fn after() {
    static TILES: Mutex<Vec<Tile>> = Mutex::new(Vec::new());
    static REACH: Mutex<f32> = Mutex::new(0.0);
    let base = BASE.load(Relaxed);
    OURS.store(0, Relaxed);
    if base == 0 {
        return;
    }
    // SAFETY: mapped title clock (`weekday, day, month, year, hour, minute, second`).
    let evening = evening(unsafe { get::<[i32; 3]>(CLOCK.load(Relaxed) + 16) });
    if evening == 0.0 {
        return;
    }
    // SAFETY: reads the engine's distant-light table and calls verified camera/light helpers on its thread.
    unsafe {
        let table = base + rva::TILES;
        let (most, count, rows) = (get::<u32>(table), get::<u32>(table + 4), get::<usize>(table + 8));
        if get::<u8>(base + rva::READY) != 1 || count == 0 || count > most || most > 65535 || rows == 0 {
            return;
        }
        let camera_at: extern "system" fn(&mut Vector) = std::mem::transmute(base + rva::CAMERA_AT);
        let camera_turn: extern "system" fn(&mut Vector, i32) = std::mem::transmute(base + rva::CAMERA_TURN);
        let camera_angle: extern "system" fn() -> f32 = std::mem::transmute(base + rva::CAMERA_ANGLE);
        let light: extern "system" fn(&Vector, i32, i32, i32, f32, f32) = std::mem::transmute(base + rva::LIGHT);
        let (mut eye, mut turn) = (Vector::default(), Vector::default());
        camera_at(&mut eye);
        camera_turn(&mut turn, 2);
        let [x, y, z, _] = eye.0;
        let ((sp, cp), (sy, cy)) = (turn.0[0].sin_cos(), turn.0[2].sin_cos());
        let half = (camera_angle().clamp(5.0, 160.0).to_radians() * 0.5).tan();
        let drawn = get::<f32>(base + rva::DRAWN);
        let mut tiles = TILES.lock().unwrap_or_else(PoisonError::into_inner);
        tiles.resize_with(count as usize, Tile::default);
        let mut seen: Vec<(f32, Vector, u32, f32)> = Vec::new();
        for (i, tile) in tiles.iter_mut().enumerate() {
            let row = rows + i * 64;
            let data = get::<usize>(row + 32);
            let n = if data == 0 { 0 } else { usize::from(get::<u16>(data + 88)) };
            if n == 0 {
                continue;
            }
            tile.find(data, n, get::<u32>(row + 48) as usize);
            for j in tile.lamps.iter().map(|&j| usize::from(j)) {
                let [a, b, c] = get::<[f32; 3]>(tile.of[1] + j * 12);
                let (dx, dy, dz) = (a - x, b - y, c - z);
                let dist_sq = dx * dx + dy * dy + dz * dz;
                let weight = share(dist_sq, drawn);
                if weight == 0.0 {
                    continue;
                }
                let ahead = dy * cy - dx * sy;
                let (depth, side, up) = (ahead * cp + dz * sp, dx * cy + dy * sy, dz * cp - ahead * sp);
                if depth < -15.0 || side * side + up * up > ((depth + 15.0) * half * 3.0 + 15.0).powi(2) {
                    continue;
                }
                let covers = 1.0 / (1.0 + dist_sq * half * half / 1_300_000.0);
                let rgb = get::<u32>(get::<usize>(data + 16) + 4 * j);
                let power = get::<f32>(get::<usize>(data + 32) + 4 * j);
                seen.push((dist_sq.sqrt(), Vector([a, b, c, 0.0]), rgb, power * 0.65 * weight * covers * evening));
            }
        }
        let room = (PLACES - SPARE).saturating_sub(OTHERS.load(Relaxed));
        seen.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut reach = REACH.lock().unwrap_or_else(PoisonError::into_inner);
        *reach += (until(seen.iter().map(|s| s.0), room) - *reach) * 0.08;
        let before = get::<u32>(base + rva::LISTED);
        for (far, at, rgb, power) in seen.iter().take(room) {
            let of = |shift: u32| (rgb >> shift & 255) as i32;
            let fades = if *reach > END - 1.0 { 1.0 } else { smooth((*reach - far) / (*reach * 0.3).max(1.0)) };
            if fades > 0.0 {
                light(at, of(0), of(8), of(16), 12.0, power * fades);
            }
        }
        OURS.store(get::<u32>(base + rva::LISTED).saturating_sub(before) as usize, Relaxed);
    }
}

/// Installs distant street-lamp lighting when `XIAOHU_NATIVE_STREET_LAMPS=1` (off by default).
///
/// # Safety
/// The retail image for [`crate::title::BUILD`] is mapped at `base`; no title threads are running.
pub(super) unsafe fn install(base: usize, clock: usize) {
    if !enabled_from(std::env::var(SWITCH).ok().as_deref()) || clock == 0 {
        return;
    }
    // SAFETY: forwarded from caller.
    if let Err(why) = unsafe { all_join(base) } {
        tracing::warn!("the engine: distant street lamps skipped ({why})");
        return;
    }
    CLOCK.store(clock, Relaxed);
    BASE.store(base, Relaxed);
    tracing::info!("the engine: distant street lamps light roads out to 850 m at night ({SWITCH}=1)");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_off_and_opt_in_enables_it() {
        for off in [None, Some(""), Some("0"), Some("off"), Some("false"), Some("no")] {
            assert!(!enabled_from(off), "{off:?}");
        }
        for on in [Some("1"), Some("on"), Some(" ON "), Some("true"), Some("yes")] {
            assert!(enabled_from(on), "{on:?}");
        }
    }

    #[test]
    fn close_handoff_and_far_fade_are_smooth() {
        let at = |far: f32| share(far * far, 1.0);
        assert_eq!([20.0, 40.0, 52.0].map(at), [0.0; 3]);
        assert!(at(60.0) > 0.4 && at(60.0) < 0.7);
        assert_eq!([66.5, 100.0, 650.0].map(at), [1.0; 3]);
        assert!(at(750.0) > 0.4 && at(750.0) < 0.6);
        assert_eq!(at(900.0), 0.0);
        assert_eq!([share(75.0 * 75.0, 1.5), share(105.0 * 105.0, 1.5), share(100.0 * 100.0, 2.0)], [0.0, 1.0, 0.0]);
        assert_eq!(share(100.0 * 100.0, f32::NAN), 1.0);
    }

    #[test]
    fn others_keep_priority_in_light_list() {
        assert_eq!([needed(100, 300), needed(300, 100), needed(0, 0), needed(384, 500)], [300, 299, 0, 384]);
        let lamps = |n: usize| (0..n).map(|i| i as f32);
        assert_eq!([until(lamps(80), 100), until(lamps(200), 100), until(lamps(200), 0), until(lamps(0), 0)], [END, 80.0, 0.0, END]);
    }

    #[test]
    fn evening_fade_is_zero_by_day_and_full_at_night() {
        assert_eq!([12, 17, 18, 19, 23, 2].map(|h| evening([h, 0, 0])), [0.0, 0.0, 0.5, 1.0, 1.0, 1.0]);
        assert_eq!(evening([99, 0, 0]), 0.0);
    }

    #[test]
    fn lamp_signature_filter_accepts_only_street_lamps() {
        assert!(is_lamp(0xffe5f2ff, 218.0, 0) && is_lamp(0xff0e89ff, 800.0, 7));
        assert!(!is_lamp(0xffe5f2ff, 0.0, 0) && !is_lamp(0xff0e89ff, 800.0, 0) && !is_lamp(0xff0000ff, 218.0, 0));
    }

    #[test]
    fn tile_cache_filters_and_rejects_mismatched_lengths() {
        let positions = [[1.0f32, 2.0, 3.0]; 3];
        let (rgb, power) = ([0xffe5f2ffu32, 0xffe5f2ff, 0xff0000ff], [218.0f32, 218.0, 218.0]);
        let (flags, preset, kind, extra) = ([0u16, 1, 0], [0u16; 3], [1u8; 3], [0u8; 3]);
        let mut data = [0u64; 24];
        let lists = [
            (0, positions.as_ptr() as u64),
            (1, rgb.as_ptr() as u64),
            (2, power.as_ptr() as u64),
            (6, flags.as_ptr() as u64),
            (8, preset.as_ptr() as u64),
            (9, kind.as_ptr() as u64),
            (10, extra.as_ptr() as u64),
        ];
        for (k, at) in lists {
            data[2 * k] = at;
            data[2 * k + 1] = 3;
        }
        let mut tile = Tile::default();
        // SAFETY: test-owned arrays matching the reported length.
        unsafe { tile.find(data.as_ptr() as usize, 3, 7) };
        assert_eq!(tile.lamps, [0]);
        // SAFETY: same test-owned arrays with mismatched count.
        unsafe { tile.find(data.as_ptr() as usize, 2, 7) };
        assert!(tile.lamps.is_empty());
    }

    #[test]
    fn call_site_displacements_and_strict_byte_check_match_retail() {
        for (rva, bytes, callee) in [(rva::JOINS.0, rva::JOINS.1, rva::JOIN), (UPDATE.0, UPDATE.1, UPDATES)] {
            assert_eq!(bytes[0], 0xE8);
            let rel = i32::from_le_bytes(bytes[1..5].try_into().unwrap());
            assert_eq!((rva + 5).wrapping_add_signed(rel as isize), callee);
        }
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_NOACCESS, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        // SAFETY: isolated test-only reserved range.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 0x0500_0000, MEM_RESERVE, PAGE_NOACCESS) } as usize;
        assert_ne!(base, 0);
        for &(rva, bytes) in &VERIFY_SITES {
            // SAFETY: committing pages inside our reserved range and writing expected bytes.
            unsafe {
                let page = (base + (rva & !0xFFF)) as *mut u8;
                assert!(!VirtualAlloc(page.cast(), 0x2000, MEM_COMMIT, PAGE_READWRITE).is_null());
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), (base + rva) as *mut u8, bytes.len());
            }
        }
        // SAFETY: all checked sites are populated.
        assert!(unsafe { verify(base) }.is_ok());
        for &(rva, bytes) in &VERIFY_SITES {
            // SAFETY: flip one byte inside our own test range and restore it.
            unsafe {
                let p = (base + rva + bytes.len() - 1) as *mut u8;
                *p ^= 1;
                assert!(verify(base).is_err(), "mismatch at +{rva:#x} must fail");
                *p ^= 1;
            }
        }
        // SAFETY: matching release of our reserved range.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
    }
}
