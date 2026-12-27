//! Better ray-traced reflections (`XIAOHU_REFL_RAYS_HIGH`: 0 normal, 1 better,
//! 2 best; off unless asked for), what belongs together on this side:
//!
//! - more rays, by the title's own numbers (the program that knows them hands
//!   in how to change them, [`install`]);
//! - mirrors that stand made of their pixels' own rays, not of the title's mix
//!   of the rays around ([`crate::refl_calm`], own rays);
//! - best: glass and water with a ray for every pixel. The title makes its
//!   images for that, so it is settled before it runs ([`whole_grid`]).
//!
//! A run that was started with `best` can be taken down to `normal` while it
//! runs and back ([`ask`]), and one started without can go to `better`; the
//! grid of glass and water stays as it was at the start.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

/// The words for 0 to 3.
const NAMES: [&str; 4] = ["normal", "better", "best", "reconstructed"];
/// The one that has DLSS Ray Reconstruction besides (`crate::dlss_rr`).
const RECONSTRUCTED: u8 = 3;

/// Puts a level (0 to 3) into the title's numbers; false if it does not know
/// them.
pub type Set = fn(u8) -> bool;

static SET: OnceLock<Set> = OnceLock::new();
static LEVEL: AtomicU8 = AtomicU8::new(0);
/// What was asked for where something less runs.
static LESS: OnceLock<&'static str> = OnceLock::new();

/// Whether the glass can have a ray for every pixel on this card and in this
/// run: the title's resolve cannot draw it then, so it has to be sure that ours
/// can. Asked once the host's device is there.
pub fn whole_glass_possible() -> bool {
    if crate::host::host().is_none() {
        tracing::warn!("reflections: no device to make the glass with; it keeps the title's grid");
        return false;
    }
    crate::refl_calm::can_make_the_glass()
}

/// Glass and water have a ray for every pixel from the start on.
pub fn whole_grid() {
    crate::refl_calm::glass_is_whole();
    crate::indirect::reflections_on_the_full_grid();
}

/// `level` for this run, set into the title's numbers by `set` before it runs.
/// `less`: why that is less than was asked for, for the menu.
pub fn install(set: Set, level: u8, less: Option<&'static str>) {
    let _ = SET.set(set);
    if let Some(why) = less {
        let _ = LESS.set(why);
    }
    ask(level);
}

/// Nothing was asked for: nothing is written, and a frame plan or the menu can
/// still ask ([`ask`]).
pub fn install_unasked(set: Set) {
    let _ = SET.set(set);
}

/// The memory of the card's own (MiB), 0 if it is not known.
pub fn card_mib() -> u64 {
    crate::dxgi::selected_adapter().map_or(0, |a| a.dedicated_vram_mb)
}

/// Asks for a level (0 to 3) from the next frame on. False if the title's
/// numbers are not known; then nothing changes.
pub fn ask(level: u8) -> bool {
    let level = level.min(RECONSTRUCTED);
    let Some(set) = SET.get() else { return false };
    let known = set(level);
    if known {
        LEVEL.store(level, Relaxed);
        crate::refl_calm::ask_own_rays(level != 0);
        crate::dlss_rr::reflections_now(level == RECONSTRUCTED);
    }
    tracing::info!(level = NAMES[usize::from(level)], known, "reflections (XIAOHU_REFL_RAYS_HIGH)");
    known
}

/// [`ask`] by the level's name or number.
pub(crate) fn ask_by_name(name: &str) -> bool {
    let is = |(n, word): (usize, &&str)| word.eq_ignore_ascii_case(name) || name == n.to_string();
    NAMES.iter().enumerate().position(is).is_some_and(|n| ask(n as u8))
}

/// The level that runs.
pub fn level() -> u8 {
    LEVEL.load(Relaxed)
}

/// The key of what the menu says if less runs than was asked for.
pub fn less() -> Option<&'static str> {
    LESS.get().copied().or_else(crate::dlss_rr::why_not)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_is_taken_only_where_the_numbers_are_known() {
        use std::sync::atomic::AtomicBool;
        static KNOWN: AtomicBool = AtomicBool::new(true);
        static GOT: AtomicU8 = AtomicU8::new(9);
        fn set(level: u8) -> bool {
            if KNOWN.load(Relaxed) {
                GOT.store(level, Relaxed);
            }
            KNOWN.load(Relaxed)
        }
        assert!(!ask(1) && level() == 0, "nobody knows the numbers yet");
        install(set, 2, None);
        assert_eq!((level(), GOT.load(Relaxed)), (2, 2));
        assert!(ask_by_name("Better") && level() == 1);
        assert!(ask_by_name("0") && level() == 0);
        assert!(!ask_by_name("ultra") && level() == 0);
        // (Without Ray Reconstruction asked for before NGX is prepared it is best.)
        assert!(ask_by_name("reconstructed") && level() == RECONSTRUCTED && !crate::dlss_rr::ready());
        assert!(ask(0));
        KNOWN.store(false, Relaxed);
        assert!(!ask(2));
        assert_eq!((level(), GOT.load(Relaxed)), (0, 0), "as it was");
        assert_eq!(less(), None);
    }
}
