//! By itself (`XIAOHU_NATIVE_SHARPEN_LAST=0`: not): the window's last draw ([`crate::render::screen`]) sharpens what it reads anyway, with AMD's RCAS, in place of a pass of
//! its own behind DLSS or FSR. That pass read and wrote the whole picture once more, and had a texture of the picture's size for it.
//!
//! Only on an ordinary screen, with the interface in a picture of its own, texel for pixel, and while nobody makes pictures out of the engine's (generated
//! ones, Frame Warp, the neural pass). The screen says at each present whether it can; the upscaler asks, and sharpens as ever where it cannot.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Once, OnceLock};

use crate::render::frames;

/// So many frames after the last one that was left to the screen there is still one. (Lists are recorded ahead of what the window shows.)
const LATELY: u64 = 4;
/// At so many presents one after the other the screen has to say that it can before a picture is left to it. (Each time it takes over and gives back, the
/// upscaler's texture goes and is made again, and an old one stays for five seconds: a screen that changed its mind in every other frame would fill the card.)
const STEADY: u32 = 30;

struct Turn {
    /// At how many presents up to the last one the screen could without a pause.
    can: AtomicU32,
    broken: AtomicBool,
    /// How many frames had been shown when a picture was last left to the screen, and one more; 0: the last one was not.
    left: AtomicU64,
    /// RCAS's part of its most for those, the bits of it.
    share: AtomicU32,
}

impl Turn {
    const fn new() -> Turn {
        Turn { can: AtomicU32::new(0), broken: AtomicBool::new(false), left: AtomicU64::new(0), share: AtomicU32::new(0) }
    }

    fn leaves(&self, share: f32, frame: u64) -> bool {
        let leaves = share > 0.0 && self.can.load(Relaxed) >= STEADY && !self.broken.load(Relaxed);
        if leaves {
            self.share.store(share.min(1.0).to_bits(), Relaxed);
        }
        self.left.store(if leaves { frame + 1 } else { 0 }, Relaxed);
        leaves
    }

    fn takes(&self, can: bool, frame: u64) -> f32 {
        let can = can && !self.broken.load(Relaxed);
        // (One thread presents.)
        self.can.store(if can { self.can.load(Relaxed).saturating_add(1) } else { 0 }, Relaxed);
        let left = self.left.load(Relaxed);
        if can && left != 0 && frame <= left + LATELY { f32::from_bits(self.share.load(Relaxed)) } else { 0.0 }
    }
}

static TURN: Turn = Turn::new();

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::default_on("XIAOHU_NATIVE_SHARPEN_LAST"))
}

/// Whether the picture that is recorded now is left to the screen as it is. `share`: what RCAS is to have of its most; 0: it is not to be sharpened by it.
pub(crate) fn leaves(share: f32) -> bool {
    on() && !crate::render::present_hook::hold_back_sharpen() && TURN.leaves(share, frames::so_far())
}

/// The screen at a present: whether it `can`. Gives what RCAS has of its most in this draw; 0: nothing is sharpened.
pub(crate) fn takes(can: bool) -> f32 {
    if !on() || crate::render::present_hook::hold_back_sharpen() {
        return 0.0;
    }
    let share = TURN.takes(can, frames::so_far());
    if share > 0.0 {
        static FIRST: Once = Once::new();
        FIRST.call_once(|| tracing::info!("sharpening: RCAS at {share:.2} in the window's last draw, with no pass of its own (XIAOHU_NATIVE_SHARPEN_LAST=0: not)"));
    }
    share
}

/// The screen has no program for it: the upscaler sharpens again.
pub(crate) fn breaks(why: &str) {
    if !TURN.broken.swap(true, Relaxed) {
        tracing::warn!("sharpening: not in the window's last draw: {why}");
    }
}

/// AMD's library takes a strength by stops: RCAS's part of its most is 2 to the power of twice the strength less 2.
pub(super) fn of_amds(strength: f32) -> f32 {
    if strength > 0.0 { (2.0 * strength.min(1.0) - 2.0).exp2() } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen that could for long enough.
    fn steady() -> Turn {
        let turn = Turn::new();
        for _ in 0..STEADY {
            assert!(!turn.leaves(0.2, 0), "not yet: the upscaler does it");
            assert_eq!(turn.takes(true, 1), 0.0, "that one is sharp already");
        }
        turn
    }

    #[test]
    fn a_picture_is_sharpened_once_or_the_old_way() {
        let turn = steady();
        assert!(turn.leaves(0.2, 1));
        assert_eq!(turn.takes(true, 2), 0.2);
        // Generated pictures come: from the next one on the upscaler has it again.
        assert_eq!(turn.takes(false, 3), 0.0);
        assert!(!turn.leaves(0.2, 3));
        assert_eq!(turn.takes(true, 4), 0.0);
        assert!(!turn.leaves(0.2, 4), "it has to be steady again");
        // The player turns it off.
        let turn = steady();
        assert!(turn.leaves(0.5, 4) && !turn.leaves(0.0, 5));
        assert_eq!(turn.takes(true, 5), 0.0);
    }

    #[test]
    fn a_film_or_a_menu_without_the_upscaler_stays_as_it_is() {
        let turn = steady();
        assert!(turn.leaves(0.2, 10));
        assert_eq!((turn.takes(true, 11 + LATELY), turn.takes(true, 12 + LATELY)), (0.2, 0.0));
    }

    #[test]
    fn a_program_that_is_missing_gives_it_back() {
        let turn = steady();
        assert!(turn.leaves(0.2, 1));
        turn.broken.store(true, Relaxed);
        assert!(turn.takes(true, 2) == 0.0 && !turn.leaves(0.2, 2));
    }

    /// A screen that can and cannot in turn: the upscaler keeps it, and its texture stays the same one.
    #[test]
    fn a_screen_that_changes_its_mind_is_left_nothing() {
        let turn = Turn::new();
        for frame in 0..500 {
            assert!(!turn.leaves(0.2, frame));
            assert_eq!(turn.takes(frame % 2 == 0, frame + 1), 0.0);
        }
    }

    #[test]
    fn amds_strength_is_a_part_of_the_most() {
        assert_eq!((of_amds(1.0), of_amds(0.5), of_amds(0.0)), (1.0, 0.5, 0.0));
        assert!((of_amds(0.2) - 0.33).abs() < 0.01);
    }
}
