//! When everything in the world moves at the title's own rate again: while another camera than that of play has the picture, in the title's scenes and in
//! cutscenes, while a fade covers the picture, and [`BEHIND`] frames from a cut on. Whoever was far away or out of sight may stand before the camera then.
//!
//! And in missions: a script may wait for how far somebody out of sight is in what he does, and looks for a moment that steps of 0.2 to 0.8 seconds pass
//! over. `XIAOHU_NATIVE_FAR_RATES=2` holds back there too, for a test. (Outside missions scripts wait for people as well, in chance meetings: with `1` nobody's
//! steps are longer than 0.2 seconds.)
//!
//! And while the part `far_rates` is held off (`engine/parts.rs`: a turn of `XIAOHU_NATIVE_PC_PARTS`, or a scene that compares two pictures).
use super::{LENS, SECTOR, THE_CAMERA, Title, read};
use crate::engine::parts::FAR_RATES;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const FRAME: usize = 0xabb_ef44;
/// The director of the camera of play, and the one that counts most now.
const PLAYS: usize = 0x99f_ece8;
const FIRST: usize = 0x98c_14e8;
/// The title's scenes with cameras of their own: the bit is set while one plays.
const SCENES: usize = 0xab4_4324;
const SCENE: u32 = 1 << 1;
/// A byte the scripts set while the player is on a mission (`on_mission_flag` of `xiaohu-native-game`'s table for the weather).
const MISSION: usize = 0x9e4_0e38;
/// How much of the picture a fade covers, as it runs and as it is drawn.
const FADE: [usize; 2] = [0x98c_143c, 0x98c_144c];
/// In the camera's frame: with one of these it has cut.
const FLAGS: usize = 0xe4;
const CUT: u8 = 0xc;

const BEHIND: u32 = 30;
/// A camera that is so many metres, or so many degrees of its lens, from where it was a frame ago has cut, whatever its flags say.
const METRES: f32 = 5.0;
const DEGREES: f32 = 6.0;
/// A lens as narrow as this (sniper scope, binoculars) holds the full rate so distant people and cars do not stutter.
const SCOPE: f32 = 20.0;
/// Above this camera speed (180 km/h: fast car or plane), texture mip requests are not cached across frames.
const FAST_MPS: f32 = 50.0;

/// (Until the first look nothing is held back.)
static NOW: AtomicBool = AtomicBool::new(true);
static FAST: AtomicBool = AtomicBool::new(false);
static UNTIL: AtomicU32 = AtomicU32::new(0);
static CUTS: AtomicU32 = AtomicU32::new(1);
static LAST: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];

/// What [`look`] found a frame to be.
pub(super) struct Look {
    /// Everything moves at the title's own rate in it.
    pub(super) whole: bool,
    /// Something is looked at closely in it ([`close`]).
    pub(super) close: bool,
}

/// Whether everything moves at the title's own rate in this frame.
pub(super) fn now() -> bool {
    NOW.load(Ordering::Acquire)
}

/// Whether the camera is moving fast enough that delaying texture requests would show pop-in.
pub(super) fn fast_move() -> bool {
    FAST.load(Ordering::Acquire)
}

/// Another number behind each cut: what was kept under the one before counts for nothing any more.
pub(super) fn cuts() -> u32 {
    CUTS.load(Ordering::Acquire)
}

fn in_missions_too(asked: Option<&str>) -> bool {
    asked == Some("2")
}

/// Whether the player is on a mission, and that counts.
///
/// # Safety
/// The title's program of this build lies at `base`.
unsafe fn on_mission(base: usize) -> bool {
    static TOO: OnceLock<bool> = OnceLock::new();
    let too = *TOO.get_or_init(|| in_missions_too(std::env::var("XIAOHU_NATIVE_FAR_RATES").ok().as_deref()));
    // SAFETY: by contract; the title writes it meanwhile.
    !too && unsafe { ((base + MISSION) as *const u8).read_volatile() } != 0
}

/// Whether the camera is zoomed into a narrow scope (sniper rifle, binoculars).
fn is_scoped(view: f32) -> bool {
    (1.0..=SCOPE).contains(&view)
}

/// Whether something is looked at closely: another camera than that of play has the picture, one of the title's scenes or a cutscene plays, or the lens is a
/// scope's. Whoever is far away may fill the picture then. (Also for [`crate::engine::far_beat`], which asks nothing else of this.)
///
/// # Safety
/// The title's program of this build lies at `base`.
pub(in crate::engine) unsafe fn close(base: usize) -> bool {
    // SAFETY: by contract; the title writes these meanwhile.
    let (another, scene, view) = unsafe {
        let director = |rva: usize| ((base + rva) as *const u64).read_volatile();
        (director(FIRST) != director(PLAYS), ((base + SCENES) as *const u32).read_volatile() & SCENE != 0, read::<f32>((base + THE_CAMERA) as *const u8, LENS))
    };
    another || scene || is_scoped(view) || crate::script_watch::cutscene_plays()
}

/// Where the camera is, and the angle of its lens.
fn is_cut(before: [f32; 4], now: [f32; 4]) -> bool {
    if before.iter().chain(&now).any(|n| !n.is_finite()) || !(1.0..179.0).contains(&now[3]) {
        return true;
    }
    let apart: f32 = (0..3).map(|i| (now[i] - before[i]) * (now[i] - before[i])).sum();
    apart >= METRES * METRES || (now[3] - before[3]).abs() >= DEGREES
}

fn is_fast(before: [f32; 4], now: [f32; 4], step: f32) -> bool {
    if step <= 0.0 || before[..3].iter().chain(&now[..3]).any(|n| !n.is_finite()) {
        return false;
    }
    let apart: f32 = (0..3).map(|i| (now[i] - before[i]) * (now[i] - before[i])).sum();
    let limit = FAST_MPS * step;
    apart >= limit * limit
}

fn lasts(until: u32, frame: u32) -> bool {
    until.wrapping_sub(frame) as i32 > 0
}

/// Once a frame, before anything is held back.
///
/// # Safety
/// The title's program of this build lies at `title.base`.
pub(super) unsafe fn look(title: &Title, step: f32) -> Look {
    // SAFETY: by contract; the title writes these meanwhile.
    let (frame, close, faded, flagged, at) = unsafe {
        let word = |rva: usize| ((title.base + rva) as *const u32).read_volatile();
        let covers = |rva: &usize| {
            let part = f32::from_bits(word(*rva));
            part.is_nan() || part > 0.0
        };
        let view = title.view();
        let camera = title.camera();
        let [x, y, z]: [f32; 3] = read(camera, 0x70);
        let sector: [i16; 2] = read(camera, 0x7c);
        let at = [x + f32::from(sector[0]) * SECTOR, y + f32::from(sector[1]) * SECTOR, z, view];
        (word(FRAME), close(title.base), FADE.iter().any(covers), read::<u8>(camera, FLAGS) & CUT != 0, at)
    };
    let before = std::array::from_fn(|i| f32::from_bits(LAST[i].swap(at[i].to_bits(), Ordering::Relaxed)));
    let cut = is_cut(before, at) || flagged;
    FAST.store(is_fast(before, at, step), Ordering::Release);
    // SAFETY: by contract.
    let begins = cut || close || faded || unsafe { on_mission(title.base) };
    if begins {
        UNTIL.store(frame.wrapping_add(BEHIND), Ordering::Relaxed);
    }
    // (Held off, as a part: everything moves at the title's own rate too, and at once at the lower one again behind it. Where the part is not in place, the
    // rates came with `XIAOHU_NATIVE_FAST_SIM=1` and are not its to hold.)
    let held = FAR_RATES.is_in_place() && !FAR_RATES.works();
    let whole = begins || held || lasts(UNTIL.load(Ordering::Relaxed), frame);
    let was = NOW.swap(whole, Ordering::AcqRel);
    if cut || whole && !was {
        CUTS.fetch_add(1, Ordering::AcqRel);
    }
    Look { whole, close }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fast_car_is_no_cut_but_another_place_or_lens_is() {
        let camera = [100.0, 200.0, 10.0, 50.0];
        assert!(!is_cut(camera, [102.5, 200.0, 10.0, 51.0]), "75 m a second at 30 frames");
        assert!(is_cut(camera, [105.1, 200.0, 10.0, 50.0]));
        assert!(is_cut(camera, [100.0, 200.0, 10.0, 43.5]));
        assert!(is_cut(camera, [100.0, 200.0, 10.0, 0.0]), "no lens");
        assert!(is_cut(camera, [f32::NAN, 200.0, 10.0, 50.0]));
        assert!(is_scoped(5.0) && is_scoped(20.0) && !is_scoped(25.0) && !is_scoped(50.0) && !is_scoped(0.0));
        assert!(!is_fast(camera, [100.6, 200.0, 10.0, 50.0], 1.0 / 30.0) && is_fast(camera, [104.0, 200.0, 10.0, 50.0], 1.0 / 30.0) && is_fast(camera, [102.0, 200.0, 10.0, 50.0], 1.0 / 60.0));
    }

    #[test]
    fn missions_count_unless_a_test_says_otherwise() {
        assert_eq!([None, Some("1"), Some("2")].map(in_missions_too), [false, false, true]);
        let table = xiaohu_native_game::hooks::hooks(crate::title::BUILD).and_then(|h| h.weather).expect("the table of this build");
        assert_eq!(table.globals.on_mission_flag, MISSION);
        let mut image = vec![0u8; 16];
        let base = (image.as_mut_ptr().expose_provenance()).wrapping_sub(MISSION);
        for (flag, counts) in [(0, false), (1, true)] {
            image[0] = flag;
            if std::env::var("XIAOHU_NATIVE_FAR_RATES").as_deref() != Ok("2") {
                // SAFETY: the byte asked for is the first of `image`.
                assert_eq!(unsafe { on_mission(base) }, counts);
            }
        }
    }

    #[test]
    fn it_ends_behind_its_frames_also_where_their_number_begins_anew() {
        assert!(lasts(130, 100) && lasts(130, 129) && !lasts(130, 130) && !lasts(130, 5_000));
        assert!(lasts(5u32, u32::MAX) && !lasts(u32::MAX, 5));
    }
}
