//! One word for five things that make ray tracing cheaper on an NVIDIA card (`XIAOHU_NATIVE_FASTER_RAYS=1`; F1's row "Faster ray tracing on
//! NVIDIA (beta)", from the next start on, which is on where nobody chose: `panels/f1/base/begin.rs`, `by_itself`): [`PARTS`].
//! Each has a switch of its own, which goes first whatever it says.
//!
//! With another maker's card it asks for nothing, nor without rays, though three of the five would do something there too: the row promises it so.
//!
//! The sun's program, the closer test and the programs of the light are other programs, so other pipelines. The process that compiles them before play
//! reads the same row (`panels/f1/base/begin.rs`, `before_compiling`), and `apps/start` looks for what is missing when it is turned on
//! (`native/prepare.rs`, `Job::faster_rays`).
use std::ffi::OsStr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use xiaohu_native_core::switch;

use super::driver_profile::NVIDIA;

pub(crate) const SWITCH: &str = "XIAOHU_NATIVE_FASTER_RAYS";
/// The sun's shadow through what lets light through in a colour ([`super::renewed`]).
pub(crate) const SUN: &str = "XIAOHU_NATIVE_FAST_SUN_ALPHA";

/// The five: the sun's program; the closer test for single things ([`super::nvidia`], and `engine/parts.rs`, `CLOSER_THINGS`); the programs of the light
/// ([`super::nvidia`]); the probes' light for every other point ([`super::half_gather`]); rays that rest between the console's frames (`engine/parts.rs`).
pub(crate) const PARTS: [&str; 5] =
    [SUN, "XIAOHU_NATIVE_SKIP_HIDDEN", "XIAOHU_NATIVE_LIGHT_FORMS", "XIAOHU_NATIVE_GI_HALF_GATHER", "XIAOHU_NATIVE_RT_FASTER"];

/// Whether it is asked for and has a card and rays. (Not known before [`drawn_with`]; none of the five is asked for earlier.)
static ON: OnceLock<bool> = OnceLock::new();
/// The process that only compiles has read that the game will have no rays. (It has no settings that would say so.)
static WITHOUT_RAYS: AtomicBool = AtomicBool::new(false);

pub(crate) fn without_rays() {
    WITHOUT_RAYS.store(true, Relaxed);
}

/// Why it does nothing here, if so.
fn refuses(maker: u32, rays: bool) -> Option<&'static str> {
    if maker != NVIDIA {
        Some("it is for NVIDIA's cards alone")
    } else if !rays {
        Some("ray tracing is off")
    } else {
        None
    }
}

/// The maker of the renderer's card is known, and whether rays will find anything. Before anybody asks for one of the five.
pub(super) fn drawn_with(maker: u32, rays: bool) {
    let asked = switch::on(SWITCH);
    let why = refuses(maker, rays && !WITHOUT_RAYS.load(Relaxed));
    let _ = ON.set(asked && why.is_none());
    if let Some(why) = why.filter(|_| asked) {
        tracing::info!("PC renderer: faster ray tracing does nothing here: {why} ({SWITCH}=1)");
    }
}

fn is_on() -> bool {
    ON.get().copied().unwrap_or(false)
}

/// Whether this one word asks for the part with this switch, whose own says nothing.
pub(crate) fn asks(switch: &str) -> bool {
    is_on() && asks_for(switch, std::env::var_os(switch).as_deref())
}

/// The same where it is on. `says`: what the switch of its own says.
pub(super) fn asks_for(switch: &str, says: Option<&OsStr>) -> bool {
    PARTS.contains(&switch) && says.is_none_or(|said| said.to_string_lossy().trim().is_empty())
}

/// Which of the five are on, for the log. `sun`: the sun's program is, which some drivers make wrong.
pub(super) fn say(sun: bool) {
    if !is_on() {
        return;
    }
    let own = |switch: &str| std::env::var(switch).is_ok_and(|said| !matches!(&*said.trim().to_ascii_lowercase(), "" | "0" | "off" | "false" | "no"));
    let (on, off): (Vec<&str>, Vec<&str>) = PARTS.into_iter().partition(|&switch| if switch == SUN { sun } else { asks(switch) || own(switch) });
    let not = if off.is_empty() { String::new() } else { format!("; not {} (its own switch says so, or this driver makes it wrong)", off.join(", ")) };
    tracing::info!("PC renderer: faster ray tracing: {} of {} are on: {}{not} ({SWITCH}=1)", on.len(), PARTS.len(), on.join(", "));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_of_its_own_goes_first() {
        for part in PARTS {
            assert!(asks_for(part, None) && asks_for(part, Some(OsStr::new(" "))), "{part}");
            assert!(["0", "off", "1", "turns"].iter().all(|said| !asks_for(part, Some(OsStr::new(said)))), "{part}");
        }
        assert!(!asks_for(SWITCH, None) && !asks_for("XIAOHU_NATIVE_SKIP_HIDDEN_PLANTS", None));
    }

    #[test]
    fn it_is_for_an_nvidia_card_with_rays() {
        assert_eq!(refuses(NVIDIA, true), None);
        assert!(refuses(NVIDIA, false).is_some());
        assert!([0x1002, 0x8086, 0].iter().all(|&maker| refuses(maker, true).is_some()));
    }

    #[test]
    fn off_by_itself() {
        if std::env::var_os(SWITCH).is_none() {
            assert!(!is_on() && PARTS.iter().all(|part| !asks(part)));
        }
    }
}
