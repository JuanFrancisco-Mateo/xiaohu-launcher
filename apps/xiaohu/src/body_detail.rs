//! `XIAOHU_BODY_DETAIL` (alias `VICTORY_BODY_DETAIL`), off by default, title build 1.0.2.1 only: people a few
//! steps away are moved and drawn with less detail, for processors with few cores. `60` is 60 %, `1` or `on` the
//! same, from `40` up; `100` and an off word leave the title alone.
//!
//! **What the title does.** Every person has one of five levels for the joints that are worked out in each frame
//! (some 820, 290, 200 or 75 of them; fingers, face, folds) and one for the look. The level comes from the distance,
//! by four steps, and then from a count: only so many people may have each level, nearest first, and whoever is
//! over it gets the next one (`+0x10E4630`). Steps and counts are a setting of the title's. One function
//! (`+0x2BC2DC0`) loads them, at the start and whenever the title goes from play to a cutscene or back.
//!
//! **What this does.** Behind that function the steps and the counts for people are multiplied by the player's
//! share. The title does the rest as always, so nobody gets a level the title does not know. In a street in the
//! city with 250 people the title had 8 with all their joints, up to 16 m, and 18 with the next level, up to
//! 37 m. No step comes nearer than [`NEAREST_M`]: who is spoken to stays whole. Cutscenes keep the title's own.
//!
//! `XIAOHU_STREETS_SWAP` measures it too: see [`crate::streets`].

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::streets::{RETAIL_BUILD, Site, Turns, asked, counts, now_us, swap_us};

/// `fn()`: the setting for the title's mode goes into the places below. Its first two instructions are what the
/// detour moves.
const LOAD: Site = Site {
    at: 0x2BC_2DC0,
    code: &[
        0x56, 0x48, 0x83, 0xEC, 0x20, // push rsi; sub rsp, 0x20
        0x8B, 0x15, 0x05, 0xEF, 0x68, 0x06, // mov edx, [MODE]
        0x8A, 0x0D, 0xFB, 0xEE, 0x68, 0x06, 0xE8, 0xEA, 0x5C, 0xCE, 0x02,
    ],
};
const LOAD_ENTRY: usize = 5;
/// In it, where the counts are written: `mov eax, [rsi + n]; mov [place], eax` twelve times.
#[rustfmt::skip]
const COUNTS: Site = Site {
    at: 0x2BC_2DE9,
    code: &[
        0x8B, 0x46, 0x20, 0x89, 0x05, 0x9E, 0xEE, 0x68, 0x06, 0x8B, 0x46, 0x24, 0x89, 0x05, 0x99, 0xEE, 0x68, 0x06,
        0x8B, 0x46, 0x28, 0x89, 0x05, 0x94, 0xEE, 0x68, 0x06, 0x8B, 0x46, 0x2C, 0x89, 0x05, 0x8F, 0xEE, 0x68, 0x06,
        0x8B, 0x46, 0x30, 0x89, 0x05, 0x8A, 0xEE, 0x68, 0x06, 0x8B, 0x46, 0x34, 0x89, 0x05, 0x99, 0xEE, 0x68, 0x06,
        0x8B, 0x46, 0x38, 0x89, 0x05, 0x7C, 0xEE, 0x68, 0x06, 0x8B, 0x46, 0x3C, 0x89, 0x05, 0x77, 0xEE, 0x68, 0x06,
        0x8B, 0x46, 0x40, 0x89, 0x05, 0x72, 0xEE, 0x68, 0x06, 0x8B, 0x46, 0x44, 0x89, 0x05, 0x6D, 0xEE, 0x68, 0x06,
        0x8B, 0x46, 0x48, 0x89, 0x05, 0x68, 0xEE, 0x68, 0x06, 0x8B, 0x46, 0x4C, 0x89, 0x05, 0x67, 0xEE, 0x68, 0x06,
    ],
};
/// It calls these two, `fn(setting)`: the steps, as parts of [`METRES`], for joints and for looks.
#[rustfmt::skip]
const JOINT_STEPS_SET: Site = Site {
    at: 0x5EC_3ED0,
    code: &[
        0xC5, 0xFA, 0x10, 0x01, 0xC4, 0xE2, 0x79, 0x18, 0x15, 0xAF, 0x6F, 0x29, 0x00, 0xC5, 0xFA, 0x5E, 0x05, 0xAF,
        0xDC, 0x38, 0x03, 0xC5, 0xFA, 0x11, 0x05, 0xF7, 0xDC, 0x38, 0x03, 0xC5, 0xFA, 0x10, 0x41, 0x04, 0xC5, 0xFA,
        0x5E, 0x05, 0x9E, 0xDC, 0x38, 0x03, 0xC5, 0xFA, 0x11, 0x05, 0xE6, 0xDC, 0x38, 0x03, 0xC5, 0xFA, 0x10, 0x41,
        0x08, 0xC5, 0xFA, 0x5E, 0x05, 0x8D, 0xDC, 0x38, 0x03, 0xC5, 0xFA, 0x11, 0x05, 0xD5, 0xDC, 0x38, 0x03, 0xC5,
        0xFA, 0x10, 0x49, 0x0C, 0xC5, 0xFB, 0x10, 0x05, 0x7C, 0xDC, 0x38, 0x03, 0xC5, 0xF0, 0x14, 0xCA, 0xC5, 0xF0,
        0x5E, 0xC0, 0xC5, 0xF8, 0x13, 0x05, 0xBC, 0xDC, 0x38, 0x03,
    ],
};
#[rustfmt::skip]
const LOOK_STEPS_SET: Site = Site {
    at: 0x5EC_3FF0,
    code: &[
        0xC5, 0xFA, 0x10, 0x41, 0x10, 0xC5, 0xFA, 0x5E, 0x05, 0x97, 0xDB, 0x38, 0x03, 0xC5, 0xFA, 0x11, 0x05, 0x2F,
        0xDC, 0x38, 0x03, 0xC5, 0xFA, 0x10, 0x41, 0x14, 0xC5, 0xFA, 0x5E, 0x05, 0x86, 0xDB, 0x38, 0x03, 0xC5, 0xFA,
        0x11, 0x05, 0x1E, 0xDC, 0x38, 0x03, 0xC5, 0xFA, 0x10, 0x41, 0x18, 0xC5, 0xFA, 0x5E, 0x05, 0x75, 0xDB, 0x38,
        0x03, 0xC5, 0xFA, 0x11, 0x05, 0x0D, 0xDC, 0x38, 0x03, 0xC5, 0xFA, 0x10, 0x49, 0x1C, 0xC5, 0xFB, 0x10, 0x05,
        0x64, 0xDB, 0x38, 0x03, 0xC4, 0xE3, 0x71, 0x0C, 0x0D, 0xDA, 0x24, 0x2A, 0x00, 0x0E, 0xC5, 0xF0, 0x5E, 0xC0,
        0xC5, 0xF8, 0x13, 0x05, 0xEE, 0xDB, 0x38, 0x03, 0xC3,
    ],
};
/// Where the counts are taken from for a frame.
const COUNTS_READ: Site = Site { at: 0x10E_4E18, code: &[0xC5, 0xF9, 0x6F, 0x05, 0x70, 0xCE, 0x16, 0x08] };
/// `fn() -> bool`, once a frame: whether the setting is to be loaded again. Nothing in the title asks for it; for
/// turns we do. Its first instruction is what the detour moves.
const AGAIN: Site =
    Site { at: 0x31B_7F00, code: &[0x8A, 0x05, 0xC6, 0x9D, 0x09, 0x06, 0xC6, 0x05, 0xBF, 0x9D, 0x09, 0x06, 0x00, 0xC3] };
const AGAIN_ENTRY: usize = 6;
const SITES: [&Site; 6] = [&LOAD, &COUNTS, &JOINT_STEPS_SET, &LOOK_STEPS_SET, &COUNTS_READ, &AGAIN];

/// Metres (`f32`) that the steps for people are parts of.
const METRES: usize = 0x925_1B94;
const JOINT_STEPS: usize = 0x925_1BE4;
const LOOK_STEPS: usize = 0x925_1C34;
const STEPS: usize = 4;
/// How many (`i32`) may have the levels 0 to 3, and how many any of them. Negative: as many as there are.
const JOINT_COUNTS: usize = 0x925_1C90;
const JOINTS_ALL: usize = 0x925_1CB8;
const LOOK_COUNTS: usize = 0x925_1CA4;
const LOOKS_ALL: usize = 0x925_1CBC;
/// 0 and 1 are play. In 2 and 3 a level changes at once, without the leeway it has in play: cutscenes and the
/// like (read in the code; which moments they are, the log of a run says).
const MODE: usize = 0x925_1CD0;

/// Under this everybody within some metres would lose their fingers.
const LEAST: f32 = 0.4;
/// No step comes nearer than this, if the title's own does not.
const NEAREST_M: f32 = 6.0;

/// The title's own step, `metres` its unit, made smaller.
fn nearer(step: f32, metres: f32, share: f32) -> f32 {
    if !(step.is_finite() && step > 0.0 && metres.is_finite() && metres > 0.0) {
        return step;
    }
    (step * share).max(step.min(NEAREST_M / metres))
}

/// A count of the title's own made smaller: never none where there was one, and all stays all.
fn fewer(count: i32, share: f32) -> i32 {
    if count <= 1 { count } else { ((count as f32 * share).ceil() as i32).clamp(1, count) }
}

/// Behind the title's function: what it has just written, made smaller where there is a share. Answers what the
/// title's own is.
///
/// # Safety
/// The retail image is mapped at `base`, its data can be written, and this is the title's thread that has just
/// loaded the setting: nobody reads these places meanwhile.
unsafe fn lower(base: usize, share: Option<f32>) -> String {
    // SAFETY (both): places of the title's data, by the caller's promise.
    let float = |at: usize| unsafe { &*((base + at) as *const AtomicU32) };
    let whole = |at: usize| unsafe { &*((base + at) as *const AtomicI32) };
    let get = |at: usize| f32::from_bits(float(at).load(Ordering::Relaxed));
    let count = |at: usize| {
        let own = whole(at).load(Ordering::Relaxed);
        if let Some(share) = share {
            whole(at).store(fewer(own, share), Ordering::Relaxed);
        }
        own
    };
    let kind = |steps: usize, levels: usize, all: usize| {
        let metres: [f32; STEPS] = std::array::from_fn(|i| {
            let (unit, step) = (get(METRES + 4 * i), get(steps + 4 * i));
            if let Some(share) = share {
                float(steps + 4 * i).store(nearer(step, unit, share).to_bits(), Ordering::Relaxed);
            }
            unit * step
        });
        let many: [i32; STEPS] = std::array::from_fn(|i| count(levels + 4 * i));
        format!("steps at {metres:.1?} m, {many:?} people, {} together", count(all))
    };
    let joints = kind(JOINT_STEPS, JOINT_COUNTS, JOINTS_ALL);
    format!("joints {joints}; looks {}", kind(LOOK_STEPS, LOOK_COUNTS, LOOKS_ALL))
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static LOAD_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static AGAIN_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SHARE: OnceLock<f32> = OnceLock::new();
static OURS: AtomicBool = AtomicBool::new(true);
/// A bit for each mode the log has told of.
static TOLD: AtomicU32 = AtomicU32::new(0);
static TURNS: Mutex<Turns> = Mutex::new(Turns::new(0));

/// In place of the title's function: that, then ours.
extern "system" fn load() {
    // SAFETY: the function as it was; it takes nothing and answers nothing.
    let original: extern "system" fn() = unsafe { std::mem::transmute(LOAD_ORIGINAL.load(Ordering::Acquire)) };
    original();
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: a number of the title's data.
    let mode = unsafe { ((base + MODE) as *const i32).read_volatile() };
    let share = SHARE.get().copied().filter(|_| matches!(mode, 0 | 1) && OURS.load(Ordering::Acquire));
    // SAFETY: this is the title's thread behind its function.
    let own = unsafe { lower(base, share) };
    let bit = 1u32 << (mode & 31);
    if TOLD.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        let percent = share.map_or(100.0, |share| share * 100.0);
        tracing::info!("body detail: {percent:.0} % in the title's mode {mode}; its own there: {own}");
    }
}

/// In place of the title's question, only for turns: yes also where the side changes.
extern "system" fn again() -> u8 {
    // SAFETY: the function as it was; it takes nothing and answers a byte.
    let original: extern "system" fn() -> u8 = unsafe { std::mem::transmute(AGAIN_ORIGINAL.load(Ordering::Acquire)) };
    let title = original();
    let base = BASE.load(Ordering::Acquire);
    let mut turns = TURNS.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: the image mapped there; the title runs.
    let (ours, changed, line) = turns.frame(now_us(), || unsafe { counts(base) });
    drop(turns);
    OURS.store(ours, Ordering::Release);
    if let Some(line) = line {
        tracing::info!("body detail by turns: {line}");
    }
    title | u8::from(changed)
}

/// Puts it in place when asked for and the image (BLAKE3 `blake3_hex` at `base`) is the retail build.
///
/// # Safety
/// `base` is the mapped title image, never unmapped; no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    let Some(share) = asked("XIAOHU_BODY_DETAIL", LEAST) else { return };
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        tracing::info!("body detail: not for this build (1.0.2.1 only), nothing changed");
        return;
    }
    // SAFETY: the retail image, by its hash.
    if let Some(other) = SITES.iter().find(|site| !unsafe { site.stands(base) }) {
        tracing::warn!("body detail: title+{:#x} is not the code expected, nothing changed", other.at);
        return;
    }
    BASE.store(base, Ordering::Release);
    let _ = SHARE.set(share);
    let every_us = swap_us();
    if every_us != 0 {
        *TURNS.lock().unwrap_or_else(|e| e.into_inner()) = Turns::new(every_us);
        // SAFETY: the start of a function whose bytes are compared, one whole instruction of it that no branch
        // goes to, with its displacement at 2; `again` has its signature.
        let placed = unsafe {
            xiaohu_loader::detour(
                base + AGAIN.at,
                &AGAIN.code[..AGAIN_ENTRY],
                &[2],
                again as *const () as usize,
                &AGAIN_ORIGINAL,
            )
        };
        if let Err(e) = placed {
            tracing::warn!("body detail: no turns, it is always on: {e}");
        }
    }
    // SAFETY: as above, two whole instructions without a displacement; `load` has its signature.
    match unsafe {
        xiaohu_loader::detour(base + LOAD.at, &LOAD.code[..LOAD_ENTRY], &[], load as *const () as usize, &LOAD_ORIGINAL)
    } {
        Ok(()) => tracing::info!(
            swap_s = every_us / 1_000_000,
            "body detail: people a few steps away have {:.0} % of the title's detail",
            share * 100.0
        ),
        Err(e) => tracing::warn!("body detail: left as the title has it: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::streets::Stage;

    fn named(site: &Site, field: usize, behind: usize) -> usize {
        let rel = i32::from_le_bytes(site.code[field..field + 4].try_into().unwrap());
        (site.at + field + 4 + behind).wrapping_add_signed(rel as isize)
    }

    #[test]
    fn the_code_compared_names_the_places() {
        assert_eq!(named(&LOAD, 7, 0), MODE);
        // The twelve counts, in the order of the setting: five levels, all of them, five levels, all of them.
        let counts: Vec<usize> = (0..12).map(|i| named(&COUNTS, 9 * i + 5, 0)).collect();
        for i in 0..STEPS {
            assert_eq!((counts[i], counts[6 + i]), (JOINT_COUNTS + 4 * i, LOOK_COUNTS + 4 * i));
        }
        assert_eq!((counts[5], counts[11]), (JOINTS_ALL, LOOKS_ALL));
        assert_eq!(named(&COUNTS_READ, 4, 0), JOINT_COUNTS);
        // The first step of each kind: what it is a part of, and where it goes.
        assert_eq!((named(&JOINT_STEPS_SET, 17, 0), named(&JOINT_STEPS_SET, 25, 0)), (METRES, JOINT_STEPS));
        assert_eq!((named(&LOOK_STEPS_SET, 9, 0), named(&LOOK_STEPS_SET, 17, 0)), (METRES, LOOK_STEPS));
        // What is asked is what is taken back: the same byte.
        assert_eq!(named(&AGAIN, 2, 0), named(&AGAIN, 8, 1));
    }

    #[test]
    fn counts_and_steps_go_down_but_not_to_nothing() {
        assert_eq!([-1, 0, 1, 2, 3, 10, 40].map(|n| fewer(n, 0.6)), [-1, 0, 1, 2, 2, 6, 24]);
        // 16 m of a unit of 10 m: 9.6 m; 8 m would be 4.8 and stay at 6; 5 m is the title's own.
        assert_eq!(nearer(1.6, 10.0, 0.6), 0.96000004);
        assert_eq!(nearer(0.8, 10.0, 0.6), 0.6);
        assert_eq!(nearer(0.5, 10.0, 0.6), 0.5);
        for odd in [0.0, -1.0, f32::INFINITY] {
            assert_eq!(nearer(odd, 10.0, 0.6), odd);
        }
        assert!(nearer(f32::NAN, 10.0, 0.6).is_nan());
        // The order of the steps stays, whatever the share.
        for share in [0.4, 0.5, 0.75, 0.99] {
            let steps = [0.3, 0.7, 1.6, 3.7].map(|s| nearer(s, 10.0, share));
            assert!(steps.is_sorted(), "{steps:?}");
        }
    }

    /// The title's own two functions write the steps, run by the processor; then ours.
    #[test]
    fn what_the_title_wrote_is_made_smaller_once() {
        if !std::arch::is_x86_feature_detected!("avx2") {
            return;
        }
        let stage = Stage::new(&SITES, &[0x615_AE8C, 0x616_6520, METRES]);
        let base = stage.base;
        let put = |at: usize, v: f32| unsafe { ((base + at) as *mut f32).write_volatile(v) };
        let get = |at: usize| unsafe { ((base + at) as *const f32).read_volatile() };
        let many = |at: usize| unsafe { ((base + at) as *const i32).read_volatile() };
        // The rest of the first function is not in the stage: it would go on with things that are no people.
        unsafe { ((base + JOINT_STEPS_SET.at + JOINT_STEPS_SET.code.len()) as *mut u8).write_volatile(0xC3) };
        put(0x615_AE8C, 120.0);
        for (i, metres) in [10.0, 20.0, 60.0, 60.0, 120.0].into_iter().enumerate() {
            put(METRES + 4 * i, metres);
        }
        // A setting as the title has them: metres for joints, metres for looks.
        let setting: [f32; 8] = [16.0, 37.0, 56.0, 90.0, 9.0, 25.0, 50.0, 80.0];
        let title_loads = || {
            for site in [&JOINT_STEPS_SET, &LOOK_STEPS_SET] {
                let title: extern "system" fn(*const f32) = unsafe { std::mem::transmute(base + site.at) };
                title(setting.as_ptr());
            }
            for (at, n) in [(JOINT_COUNTS, [12, 20, 40, -1]), (LOOK_COUNTS, [8, 16, 30, 1])] {
                (0..4).for_each(|i| unsafe { ((base + at + 4 * i) as *mut i32).write_volatile(n[i]) });
            }
            unsafe {
                ((base + JOINTS_ALL) as *mut i32).write_volatile(70);
                ((base + LOOKS_ALL) as *mut i32).write_volatile(-1);
            }
        };
        let metres = |at: usize| [0, 1, 2, 3].map(|i| (get(at + 4 * i) * get(METRES + 4 * i) * 10.0).round() / 10.0);
        title_loads();
        assert_eq!((metres(JOINT_STEPS), metres(LOOK_STEPS)), ([16.0, 37.0, 56.0, 90.0], [9.0, 25.0, 50.0, 80.0]));
        // Loaded three times (a cutscene between), it is 60 % each time, not of 60 %.
        for _ in 0..3 {
            title_loads();
            let own = unsafe { lower(base, Some(0.6)) };
            assert!(own.starts_with("joints steps at [16.0, 37.0, 56.0, 90.0] m, [12, 20, 40, -1] people, 70"), "{own}");
            assert_eq!(metres(JOINT_STEPS), [9.6, 22.2, 33.6, 54.0]);
            // (9 m of looks would be 5.4.)
            assert_eq!(metres(LOOK_STEPS), [6.0, 15.0, 30.0, 48.0]);
            assert_eq!([0, 1, 2, 3].map(|i| many(JOINT_COUNTS + 4 * i)), [8, 12, 24, -1]);
            assert_eq!([0, 1, 2, 3].map(|i| many(LOOK_COUNTS + 4 * i)), [5, 10, 18, 1]);
            assert_eq!((many(JOINTS_ALL), many(LOOKS_ALL)), (42, -1));
        }
        // Without a share it only looks.
        title_loads();
        unsafe { lower(base, None) };
        assert_eq!((metres(JOINT_STEPS), many(JOINT_COUNTS), many(JOINTS_ALL)), ([16.0, 37.0, 56.0, 90.0], 12, 70));
    }
}
