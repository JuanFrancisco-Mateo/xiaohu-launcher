//! One word for three things that make drawing the world's objects leaner on an NVIDIA card (`XIAOHU_NATIVE_LEANER_OBJECTS=1`, off by itself; F1's row
//! "Leaner drawing of objects on NVIDIA (beta)", from the next start on): [`PARTS`]. Each has a switch of its own, which goes first whatever it says.
//!
//! With another maker's card it asks for nothing: neither has such a card's pack the forms, nor is one looked for.
//!
//! All three choose other programs or trimmed interfaces (`render/nvidia.rs`, `render/meshtrim.rs`), so other pipelines. The process that compiles them
//! before play reads the same row (`panels/f1/base/begin.rs`, `before_compiling`), and `apps/start` looks for what is missing when it is turned on
//! (`native/prepare.rs`, `Job::leaner_objects`).
use std::ffi::OsStr;
use std::sync::OnceLock;

use xiaohu_native_core::switch;

use super::driver_profile::NVIDIA;

pub(crate) const SWITCH: &str = "XIAOHU_NATIVE_LEANER_OBJECTS";

/// The three: 16-bit values two in a number between a mesh and a pixel program (`XIAOHU_NATIVE_PAIR_PACK=1`, all packable pairs); mesh programs without
/// outputs their pixel program does not read (`XIAOHU_NATIVE_MESH_TRIM=1`); and the wide builds of our own pair programs (`XIAOHU_NATIVE_WIDE_PAIRS=1`).
pub(crate) const PARTS: [&str; 3] = ["XIAOHU_NATIVE_PAIR_PACK", "XIAOHU_NATIVE_MESH_TRIM", "XIAOHU_NATIVE_WIDE_PAIRS"];

/// Whether it is asked for and has an NVIDIA card. (Not known before [`drawn_with`]; none of the three is asked for earlier.)
static ON: OnceLock<bool> = OnceLock::new();

/// Why it does nothing here, if so.
fn refuses(maker: u32) -> Option<&'static str> {
    (maker != NVIDIA).then_some("it is for NVIDIA's cards alone")
}

/// The maker of the renderer's card is known. Before [`super::nvidia::drawn_with`] asks for any of the three.
pub(super) fn drawn_with(maker: u32) {
    let asked = switch::on(SWITCH);
    let why = refuses(maker);
    let _ = ON.set(asked && why.is_none());
    if let Some(why) = why.filter(|_| asked) {
        tracing::info!("PC renderer: leaner drawing of objects does nothing here: {why} ({SWITCH}=1)");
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

/// Which of the three are on, for the log.
pub(super) fn say() {
    if !is_on() {
        return;
    }
    let own = |switch: &str| std::env::var(switch).is_ok_and(|said| !matches!(&*said.trim().to_ascii_lowercase(), "" | "0" | "off" | "false" | "no"));
    let (on, off): (Vec<&str>, Vec<&str>) = PARTS.into_iter().partition(|&switch| asks(switch) || own(switch));
    let not = if off.is_empty() { String::new() } else { format!("; not {} (its own switch says so)", off.join(", ")) };
    tracing::info!("PC renderer: leaner drawing of objects: {} of {} are on: {}{not} ({SWITCH}=1)", on.len(), PARTS.len(), on.join(", "));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_of_its_own_goes_first() {
        for part in PARTS {
            assert!(asks_for(part, None) && asks_for(part, Some(OsStr::new(" "))), "{part}");
            assert!(["0", "off", "1", "cars,people"].iter().all(|said| !asks_for(part, Some(OsStr::new(said)))), "{part}");
        }
        assert!(!asks_for(SWITCH, None) && !asks_for("XIAOHU_NATIVE_WIDE_LOADS", None));
    }

    #[test]
    fn it_is_for_an_nvidia_card_alone() {
        assert_eq!(refuses(NVIDIA), None);
        assert!([0x1002, 0x8086, 0].iter().all(|&maker| refuses(maker).is_some()));
    }

    #[test]
    fn off_by_itself() {
        if std::env::var_os(SWITCH).is_none() {
            assert!(!is_on() && PARTS.iter().all(|part| !asks(part)));
        }
    }
}
