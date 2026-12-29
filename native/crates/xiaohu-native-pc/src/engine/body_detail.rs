//! People a few steps away are moved with fewer joints and drawn with a simpler look (`XIAOHU_NATIVE_BODY_DETAIL=1`; off by itself, for nobody has run it).
//!
//! **What the engine does.** Each person has one of five levels for the joints (some 820, 290, 200 or 75 of them) and one for the look. It comes from the
//! distance, by four steps, and from a count: only so many people may have each level, nearest first. One function (`+0x2BC2DC0`) loads the steps and the
//! counts, at the start and between play and a cutscene. (Which of a crowd's dispatches, skinning, strands of hair, nets for faces, go by them: a run has to say.)
//!
//! **What this does.** Behind that function both are multiplied by a share, `XIAOHU_NATIVE_BODY_DETAIL_SHARE` (percent, 40 to 99; 60). No step comes nearer
//! than [`NEAREST_M`], and cutscenes keep the engine's own. It can take turns ([`super::parts`]). From our other engine (`apps/xiaohu/src/body_detail.rs`).
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*};

use super::parts::BODY_DETAIL;

/// The function: `push rsi; sub rsp, 20h; mov edx, [MODE]; ...`. The first two instructions are what the detour moves.
const LOAD: (usize, &str) = (0x2BC_2DC0, "564883EC20 8B1505EF6806 8A0DFBEE6806 E8EA5CCE02");
const LOAD_ENTRY: usize = 5;
/// In it, twelve times: `mov eax, [rsi + n]; mov [a count], eax`.
const COUNTS: (usize, &str) = (
    0x2BC_2DE9,
    "8B462089059EEE6806 8B4624890599EE6806 8B4628890594EE6806 8B462C89058FEE6806 8B463089058AEE6806 8B4634890599EE6806 \
     8B463889057CEE6806 8B463C890577EE6806 8B4640890572EE6806 8B464489056DEE6806 8B4648890568EE6806 8B464C890567EE6806",
);
/// It calls these two: the steps, as parts of [`METRES`], for joints and for looks.
const JOINTS_SET: (usize, &str) = (
    0x5EC_3ED0,
    "C5FA1001 C4E2791815AF6F2900 C5FA5E05AFDC3803 C5FA1105F7DC3803 C5FA104104 C5FA5E059EDC3803 C5FA1105E6DC3803 C5FA104108 C5FA5E058DDC3803 \
     C5FA1105D5DC3803 C5FA10490C C5FB10057CDC3803 C5F014CA C5F05EC0 C5F81305BCDC3803",
);
const LOOKS_SET: (usize, &str) = (
    0x5EC_3FF0,
    "C5FA104110 C5FA5E0597DB3803 C5FA11052FDC3803 C5FA104114 C5FA5E0586DB3803 C5FA11051EDC3803 C5FA104118 C5FA5E0575DB3803 C5FA11050DDC3803 \
     C5FA10491C C5FB100564DB3803 C4E3710C0DDA242A000E C5F05EC0 C5F81305EEDB3803 C3",
);
const COUNTS_READ: (usize, &str) = (0x10E_4E18, "C5F96F0570CE1608");
/// `fn() -> bool`, once a frame: whether they are to be loaded again. Nobody in the engine asks for it; for turns we do. `mov al, [x]; mov byte [x], 0; ret`.
const AGAIN: (usize, &str) = (0x31B_7F00, "8A05C69D0906 C605BF9D090600 C3");
const AGAIN_ENTRY: usize = 6;
const SITES: [(usize, &str); 6] = [LOAD, COUNTS, JOINTS_SET, LOOKS_SET, COUNTS_READ, AGAIN];

/// Metres (`f32`) the steps are parts of; the four steps of each kind; how many (`i32`, below nought: all) may have the levels 0 to 3, and any of them.
const METRES: usize = 0x925_1B94;
const JOINT_STEPS: usize = 0x925_1BE4;
const LOOK_STEPS: usize = 0x925_1C34;
const JOINT_COUNTS: usize = 0x925_1C90;
const JOINTS_ALL: usize = 0x925_1CB8;
const LOOK_COUNTS: usize = 0x925_1CA4;
const LOOKS_ALL: usize = 0x925_1CBC;
/// 0 and 1 are play, the others cutscenes and the like.
const MODE: usize = 0x925_1CD0;
/// No step comes nearer than this, if the engine's own does not: who is spoken to stays whole.
const NEAREST_M: f32 = 6.0;

static BASE: AtomicUsize = AtomicUsize::new(0);
static LOAD_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static AGAIN_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SHARE: AtomicU32 = AtomicU32::new(0);
/// Whether the share was in what was loaded last.
static OURS: AtomicBool = AtomicBool::new(true);
static TOLD: AtomicU32 = AtomicU32::new(0);

fn bytes(hex: &str) -> Vec<u8> {
    let digits: Vec<u8> = hex.chars().filter_map(|c| c.to_digit(16)).map(|d| d as u8).collect();
    digits.chunks(2).map(|d| d[0] << 4 | d[1]).collect()
}

fn share(asked: Option<&str>) -> f32 {
    let percent = asked.and_then(|text| text.trim().trim_end_matches('%').parse::<f32>().ok()).filter(|p| p.is_finite());
    percent.unwrap_or(60.0).clamp(40.0, 99.0) / 100.0
}

fn nearer(step: f32, metres: f32, share: f32) -> f32 {
    if step.is_finite() && step > 0.0 && metres.is_finite() && metres > 0.0 { (step * share).max(step.min(NEAREST_M / metres)) } else { step }
}

/// A count of the engine's made smaller: never none where there was one, and all stays all.
fn fewer(count: i32, share: f32) -> i32 {
    if count <= 1 { count } else { ((count as f32 * share).ceil() as i32).clamp(1, count) }
}

/// What the engine's function has just written is made smaller, where there is a share. Answers what the engine's own is.
///
/// # Safety
/// The places above lie at `base` and can be written; this is the engine's thread that has just loaded them.
unsafe fn lower(base: usize, share: Option<f32>) -> String {
    // SAFETY: by contract.
    let place = |at: usize| unsafe { &*(base.wrapping_add(at) as *const AtomicU32) };
    let kind = |steps: usize, counts: usize, all: usize| {
        let metres: [f32; 4] = std::array::from_fn(|i| {
            let [unit, step] = [METRES, steps].map(|at| f32::from_bits(place(at + 4 * i).load(Relaxed)));
            if let Some(share) = share {
                place(steps + 4 * i).store(nearer(step, unit, share).to_bits(), Relaxed);
            }
            unit * step
        });
        let many = [counts, counts + 4, counts + 8, counts + 12, all].map(|at| {
            let own = place(at).load(Relaxed) as i32;
            if let Some(share) = share {
                place(at).store(fewer(own, share) as u32, Relaxed);
            }
            own
        });
        format!("steps at {metres:.1?} m, {many:?} people (the last: together)")
    };
    format!("joints {}; looks {}", kind(JOINT_STEPS, JOINT_COUNTS, JOINTS_ALL), kind(LOOK_STEPS, LOOK_COUNTS, LOOKS_ALL))
}

/// In place of the engine's function: that, then ours.
extern "system" fn load() {
    // SAFETY: the function as it was; it takes nothing and answers nothing.
    let engines = unsafe { std::mem::transmute::<usize, extern "system" fn()>(LOAD_ORIGINAL.load(Acquire)) };
    engines();
    let base = BASE.load(Acquire);
    // SAFETY (both): the engine's data, on its own thread, behind its function.
    let mode = unsafe { ((base + MODE) as *const i32).read_volatile() };
    let ours = BODY_DETAIL.works();
    OURS.store(ours, Release);
    let share = (ours && matches!(mode, 0 | 1)).then(|| f32::from_bits(SHARE.load(Relaxed)));
    let own = unsafe { lower(base, share) };
    let bit = 1u32 << (mode & 31);
    if TOLD.fetch_or(bit, Relaxed) & bit == 0 {
        tracing::info!("body detail: {:.0} % in the engine's mode {mode}; its own there: {own}", share.unwrap_or(1.0) * 100.0);
    }
}

/// In place of the engine's question, only for turns: yes also when the turn has changed.
extern "system" fn again() -> u8 {
    // SAFETY: the function as it was; it takes nothing and answers a byte.
    let engines = unsafe { std::mem::transmute::<usize, extern "system" fn() -> u8>(AGAIN_ORIGINAL.load(Acquire)) };
    engines() | u8::from(BODY_DETAIL.works() != OURS.load(Acquire))
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    if !BODY_DETAIL.wanted() {
        return;
    }
    // SAFETY: mapped code of the program.
    let is = |at: usize, code: &[u8]| unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) == code };
    if let Some((at, _)) = SITES.iter().find(|(at, hex)| !is(*at, &bytes(hex))) {
        return BODY_DETAIL.is_not(&format!("the program is another at +{at:#x}"));
    }
    let share = share(std::env::var("XIAOHU_NATIVE_BODY_DETAIL_SHARE").ok().as_deref());
    BASE.store(base, Release);
    SHARE.store(share.to_bits(), Release);
    let (load_code, again_code) = (bytes(LOAD.1), bytes(AGAIN.1));
    // SAFETY: two whole instructions without a displacement, just compared; `load` has the function's signature.
    let placed = unsafe { xiaohu_native_loader::detour(base + LOAD.0, &load_code[..LOAD_ENTRY], &[], load as *const () as usize, &LOAD_ORIGINAL) };
    if let Err(e) = placed {
        return BODY_DETAIL.is_not(&e.to_string());
    }
    BODY_DETAIL.is_there(&format!("people a few steps away have {:.0} % of the engine's detail", share * 100.0));
    if BODY_DETAIL.turns() {
        // SAFETY: a whole instruction, just compared, that no branch goes to, with its displacement at 2; `again` has the function's signature.
        let placed = unsafe { xiaohu_native_loader::detour(base + AGAIN.0, &again_code[..AGAIN_ENTRY], &[2], again as *const () as usize, &AGAIN_ORIGINAL) };
        if let Err(e) = placed {
            tracing::warn!("body detail: it cannot take turns, what \"parts:\" says of it is nothing: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_compared_names_the_places() {
        // (`behind`: what of the instruction comes after its displacement.)
        let named = |(at, hex): (usize, &str), field: usize, behind: usize| {
            let rel = i32::from_le_bytes(bytes(hex)[field..field + 4].try_into().unwrap());
            (at + field + 4 + behind).wrapping_add_signed(rel as isize)
        };
        let counts: Vec<usize> = (0..12).map(|i| named(COUNTS, 9 * i + 5, 0)).collect();
        for i in 0..4 {
            assert_eq!((counts[i], counts[6 + i]), (JOINT_COUNTS + 4 * i, LOOK_COUNTS + 4 * i));
        }
        assert_eq!((counts[5], counts[11], named(COUNTS_READ, 4, 0)), (JOINTS_ALL, LOOKS_ALL, JOINT_COUNTS));
        assert_eq!((named(JOINTS_SET, 17, 0), named(JOINTS_SET, 25, 0)), (METRES, JOINT_STEPS));
        assert_eq!((named(LOOKS_SET, 9, 0), named(LOOKS_SET, 17, 0)), (METRES, LOOK_STEPS));
        assert_eq!((named(LOAD, 7, 0), named(AGAIN, 2, 0)), (MODE, named(AGAIN, 8, 1)));
    }

    #[test]
    fn what_the_engine_wrote_is_made_smaller_and_only_with_a_share() {
        let places = [const { AtomicU32::new(0) }; 80];
        let base = (places.as_ptr() as usize).wrapping_sub(METRES);
        let at = |rva: usize| &places[(rva - METRES) / 4];
        for i in 0..4 {
            at(METRES + 4 * i).store([10f32, 20.0, 60.0, 60.0][i].to_bits(), Relaxed);
            at(JOINT_STEPS + 4 * i).store([1.6f32, 1.85, 1.0, 1.5][i].to_bits(), Relaxed);
            at(JOINT_COUNTS + 4 * i).store([12i32, 20, 1, -1][i] as u32, Relaxed);
        }
        let now = || [0, 1, 2, 3].map(|i| (f32::from_bits(at(JOINT_STEPS + 4 * i).load(Relaxed)), at(JOINT_COUNTS + 4 * i).load(Relaxed) as i32));
        // SAFETY: all places lie in the array.
        assert!(unsafe { lower(base, None) }.starts_with("joints steps at [16.0, 37.0, 60.0, 90.0] m, [12, 20, 1, -1, 0] people"));
        assert_eq!(now()[0], (1.6, 12));
        unsafe { lower(base, Some(0.5)) };
        assert_eq!(now(), [(0.8, 6), (0.925, 10), (0.5, 1), (0.75, -1)]);
        // Six metres stay, and a share has its bounds.
        assert_eq!([nearer(0.8, 10.0, 0.5), nearer(0.5, 10.0, 0.5), nearer(0.0, 10.0, 0.5)], [0.6, 0.5, 0.0]);
        assert_eq!([None, Some(" 75% "), Some("5"), Some("400"), Some("x")].map(share), [0.6, 0.75, 0.4, 0.99, 0.6]);
    }
}
