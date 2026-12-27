//! `XIAOHU_FEW_CORES` (alias `VICTORY_FEW_CORES`), `auto` by default: what the layer has for processors with few cores,
//! behind one switch.
//!
//! - unset, `auto`: where the game may use 12 logical processors or fewer (six cores with two threads each): by the PC,
//!   an affinity mask or Windows' processor sets, counted at the start.
//! - `0`: nothing is set, nothing is logged.
//! - `1`: on any PC, for trying. The parts `XIAOHU_FEW_CORES_*` act with 12 or fewer alone even so.
//!
//! It only fills in switches that are not set: one the player or the launcher names, under either prefix, keeps its
//! value. What it set is taken back at a restart from the menu, and the new start decides anew.
//!
//! **What is in it** leaves the picture as it is, and no run has shown it to be slower. Turned on and off by turns in one
//! run for each PC (27 Dec 2026, ray tracing off, turning on the spot, a tenth of a millisecond is noise): with four cores
//! of 18.3 ms a frame `XIAOHU_RAY_SCENE_REST` took 0.76, `XIAOHU_FEW_CORES_FIRST` 0.63, `XIAOHU_RECORDER_FAST` with
//! `XIAOHU_DEDUP_READABLE` 0.25, `XIAOHU_SKIP_TITLE_CLWB` 0.21; with six of 14.8 the first 0.24 and the third 0.10. What
//! the others are for (`XIAOHU_QUEUE_TURN`, `XIAOHU_TEX_LEND` and so on) is a frame now and then, which such a run does
//! not show.
//!
//! **What is not**, each a switch of its own: `XIAOHU_FEED_RECORD_AHEAD` (0.04 and 0.09 ms slower in those runs),
//! `XIAOHU_FEED_LANE_NEAR` and `XIAOHU_SKIP_ZEROS` (nothing with six cores, 0.1 with four, no more than noise can be),
//! `XIAOHU_LEAN_RECORDER` (slower with four), `XIAOHU_WORLD_ON_TIME` (can cost while driving, not measured there), `XIAOHU_THIN_LISTS=lighting` (7 % shorter frames with 12 processors, but
//! less even ones, and worse at 8), `XIAOHU_FEW_CORES_RECORDERS` and `XIAOHU_REA_SCHED` (how many threads record, and in
//! what order: either can cost), `XIAOHU_FEW_CORES_COMPILERS` and `XIAOHU_FEW_CORES_READERS` (new things and sharp textures
//! can come a moment later), and so `XIAOHU_FEW_CORES_THREADS=auto`, which has these with the others;
//! `XIAOHU_FED_MAPPED` (the card reads its draws from slower memory).

use xiaohu_core::few_cores::FEW;

const SWITCH: &str = "XIAOHU_FEW_CORES";
const ALIAS: &str = "VICTORY_FEW_CORES";

/// What it is where nobody has said anything. `When::Never` here turns the default back.
const BY_ITSELF: When = When::WithFew;

const PARTS: [(&str, &str); 13] = [
    // The same work in fewer steps.
    ("XIAOHU_RECORDER_FAST", "1"),
    ("XIAOHU_DEDUP_READABLE", "1"),
    ("XIAOHU_SKIP_TITLE_CLWB", "1"),
    ("XIAOHU_RAY_SCENE_REST", "1"),
    ("XIAOHU_CARD_CLOCK_LEAN", "1"),
    ("XIAOHU_KEYS_ON_INPUT", "1"),
    // Who waits or is not urgent leaves its processor to the frame.
    ("XIAOHU_QUEUE_TURN", "1"),
    ("XIAOHU_FEW_CORES_QUIET", "1"),
    ("XIAOHU_FEW_CORES_BURSTS", "1"),
    ("XIAOHU_FEW_CORES_WAITS", "1"),
    // Who holds up the frame is let run.
    ("XIAOHU_FEW_CORES_FIRST", "1"),
    ("XIAOHU_FEW_CORES_LOCKS", "1"),
    ("XIAOHU_TEX_LEND", "1"),
];

/// Where it acts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum When {
    Never,
    WithFew,
    Always,
}

/// `None`: not a value it takes. Nothing at all is [`BY_ITSELF`].
fn when(value: &str) -> Option<When> {
    let value = xiaohu_core::switch::unquoted(value.trim()).trim();
    if value.is_empty() {
        return Some(BY_ITSELF);
    }
    match xiaohu_core::switch::on_off(value) {
        Some(true) => Some(When::Always),
        Some(false) => Some(When::Never),
        None if value.eq_ignore_ascii_case("auto") => Some(When::WithFew),
        None => None,
    }
}

/// The parts to set with `processors`, and the names of those somebody has set.
fn plan(
    when: When,
    processors: usize,
    is_set: impl Fn(&str) -> bool,
) -> (Vec<(&'static str, &'static str)>, Vec<&'static str>) {
    let acts = match when {
        When::Never => false,
        When::WithFew => (1..=FEW).contains(&processors),
        When::Always => true,
    };
    if acts { not_set(&PARTS, is_set) } else { (Vec::new(), Vec::new()) }
}

/// Those of `parts` that nobody has set, under either prefix, and the names of the others.
pub(crate) fn not_set(
    parts: &[(&'static str, &'static str)],
    is_set: impl Fn(&str) -> bool,
) -> (Vec<(&'static str, &'static str)>, Vec<&'static str>) {
    let (mut set, mut kept) = (Vec::new(), Vec::new());
    for &(name, value) in parts {
        if is_set(name) || is_set(&name.replacen("XIAOHU_", "VICTORY_", 1)) {
            kept.push(name);
        } else {
            set.push((name, value));
        }
    }
    (set, kept)
}

/// What [`apply`] did, for [`Applied::report`] once logging runs.
pub(crate) struct Applied {
    asked: String,
    when: Option<When>,
    processors: usize,
    set: Vec<(&'static str, &'static str)>,
    kept: Vec<&'static str>,
}

/// The value of a switch, blank counting as unset.
pub(crate) fn value(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// Sets `set`, marked as this start's own and not the player's: a restart from the menu decides on
/// them anew.
///
/// # Safety
/// Must be called on the main thread before any other thread exists and before
/// anything reads the switches.
pub(crate) unsafe fn fill(set: &[(&'static str, &'static str)]) {
    if set.is_empty() {
        return;
    }
    let mark = set.iter().fold(value(xiaohu_hle::settings::START_FILLED), |mark, (name, _)| {
        Some(xiaohu_hle::settings::start_filled_with(mark.as_deref(), name))
    });
    for &(name, v) in set {
        // SAFETY: the caller guarantees a single-threaded start.
        unsafe { std::env::set_var(name, v) };
    }
    if let Some(mark) = mark {
        // SAFETY: as above.
        unsafe { std::env::set_var(xiaohu_hle::settings::START_FILLED, mark) };
    }
    xiaohu_core::config::record_profile_env_keys(set.iter().map(|&(name, _)| name.to_owned()));
}

/// Sets the parts asked for. `None` when the switch is off, and when nobody has set it on a PC
/// with more processors.
///
/// # Safety
/// Must be called on the main thread before any other thread exists and before
/// anything reads the switches.
pub(crate) unsafe fn apply() -> Option<Applied> {
    let said = value(SWITCH).or_else(|| value(ALIAS));
    let when = when(said.as_deref().unwrap_or_default());
    if when == Some(When::Never) {
        return None;
    }
    let processors = xiaohu_core::few_cores::processors();
    let (set, kept) = plan(when.unwrap_or(When::Never), processors, |name| value(name).is_some());
    if said.is_none() && set.is_empty() && kept.is_empty() {
        return None;
    }
    // SAFETY: the caller's promise is `fill`'s.
    unsafe { fill(&set) };
    Some(Applied { asked: said.unwrap_or_else(|| "auto".to_owned()), when, processors, set, kept })
}

impl Applied {
    /// One line, so that a log says what a run was with.
    pub(crate) fn report(&self) {
        let processors = self.processors;
        if self.when.is_none() {
            tracing::warn!(value = %self.asked, "{SWITCH}: not a value it takes (0, 1 or auto); nothing set");
        } else if self.set.is_empty() && self.kept.is_empty() {
            tracing::info!(processors, "few cores ({SWITCH}): more than {FEW} logical processors, nothing set");
        } else {
            let set = self.set.iter().map(|(name, v)| format!("{name}={v}")).collect::<Vec<_>>().join(" ");
            tracing::info!(processors, asked = %self.asked, set = %set, kept = ?self.kept, "few cores ({SWITCH})");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_takes_its_words() {
        for (text, want) in [
            ("0", Some(When::Never)),
            (" Off ", Some(When::Never)),
            ("1", Some(When::Always)),
            ("\"on\"", Some(When::Always)),
            (" AUTO ", Some(When::WithFew)),
            ("", Some(BY_ITSELF)),
            ("6", None),
            ("few", None),
        ] {
            assert_eq!(when(text), want, "{text:?}");
        }
    }

    #[test]
    fn auto_goes_by_the_processors_the_game_may_use() {
        let count = |when, processors| plan(when, processors, |_| false).0.len();
        for few in [1, 4, 6, 8, 12] {
            assert_eq!(count(When::WithFew, few), PARTS.len(), "{few}");
        }
        for many in [0, 13, 16, 32] {
            assert_eq!(count(When::WithFew, many), 0, "{many}");
        }
        assert_eq!(count(When::Always, 16), PARTS.len());
        assert_eq!(count(When::Never, 4), 0);
    }

    #[test]
    fn what_somebody_set_stays_under_either_name() {
        let named = ["XIAOHU_RECORDER_FAST", "VICTORY_TEX_LEND"];
        let (set, kept) = plan(When::WithFew, 12, |name| named.contains(&name));
        assert_eq!(kept, ["XIAOHU_RECORDER_FAST", "XIAOHU_TEX_LEND"]);
        assert_eq!(set.len(), PARTS.len() - 2);
        assert!(set.iter().all(|(name, _)| !kept.contains(name)));
    }

    /// A part that is named twice would be set twice, and one that names this
    /// switch would never end; the ones left out on purpose stay out.
    #[test]
    fn the_parts_are_switches_of_their_own() {
        for (n, (name, value)) in PARTS.iter().enumerate() {
            assert!(name.starts_with("XIAOHU_") && *name != SWITCH && !value.is_empty(), "{name}");
            assert!(PARTS[..n].iter().all(|(other, _)| other != name), "{name}");
        }
        for out in [
            "THIN_LISTS", "REA_SCHED", "FED_MAPPED", "RECORDERS", "COMPILERS", "READERS", "THREADS", "DRIVER",
            "FEED_RECORD_AHEAD", "FEED_LANE_NEAR", "SKIP_ZEROS", "LEAN_RECORDER", "WORLD_ON_TIME",
        ] {
            assert!(PARTS.iter().all(|(name, _)| !name.ends_with(out)), "{out}");
        }
    }
}
