//! `XIAOHU_AMD_TRY` (alias `VICTORY_AMD_TRY`, default off): one line in
//! `victory-settings.txt` that turns on the switches worth comparing on a
//! Radeon card, so that a tester needs one line a start instead of five.
//!
//! - unset, `0`: nothing is set, nothing is logged.
//! - `1`: the light form of the indirect record check wherever the check is on
//!   (`XIAOHU_INDIRECT_BATCH_CLAMP_LIGHT=auto`; after a recorded hang that is
//!   the default, so it only matters with `XIAOHU_INDIRECT_BATCH_CLAMP=1`), and
//!   trace-quality builds of the static ray tracing structures
//!   (`XIAOHU_RT_FAST_TRACE=1`).
//! - `2`: `1`, and the title's own async compute on a compute queue beside the
//!   graphics queue (`XIAOHU_SUBRENDER_WORKERS=5`, with which the title keeps
//!   its async compute, and `XIAOHU_NATIVE_COMPUTE_QUEUE=1`).
//! - `3`: `1`, and the same async compute in the form that came after `2`: with
//!   all of the title's recording threads, and without the waits between the two
//!   queues that are the layer's own (`XIAOHU_QUEUE_BESIDE=1`, with
//!   `XIAOHU_LET_GO_JOINED=1` and `XIAOHU_CLEAR_BARS_ONLY=1` as it was measured).
//!   On an RTX 4070 the form of `2` won in one bench and lost in the next, this
//!   one took about 1 ms off a frame of 21. Not run on a Radeon yet.
//! - `rt`: `1`, and the cheaper builds of the top-level ray tracing structures:
//!   built for speed (`XIAOHU_RT_TLAS_FAST_BUILD=1`), with waits that do not
//!   stop the drawing (`XIAOHU_RT_FAST_BARRIERS=1`), and not built again while
//!   nothing in them changed (`XIAOHU_RT_KEEP_TOPS=1`).
//! - `fast`: what costs a Radeon time by AMD's own compiler and papers, and nothing of the steps
//!   above: the card's own float operations (`XIAOHU_AMD_FAST_FLOAT=1`), tests of floats made as
//!   such (`XIAOHU_SHADER_FP_CLASS=1`), the values one program works out many times worked out
//!   once (`XIAOHU_AMD_PLACE_VALUES=1`), and FSR 3.1 on cards before the RX 9000
//!   (`XIAOHU_FSR_VERSION=card`). The first three change translated shaders: the first start with
//!   them translates and compiles anew.
//! - `all`: `fast`, and three replacement shaders of the light probes and the material marks that
//!   run on NVIDIA cards only by default (`XIAOHU_REPLACE_AMD_SET`, [`PROBES`]), in their builds
//!   for a Radeon. The rest of that set stays out: by AMD's compiler it is no shorter than what
//!   the translator makes with `fast`.
//!
//! The row "Faster on Radeon" of the F1 menu and the launcher (`XIAOHU_RADEON_FAST`, alias
//! `VICTORY_RADEON_FAST`) is the step `all` on a Radeon and nothing on another card. Where nobody
//! has chosen, the card's series says (`xiaohu_core::menu_defaults`): on with an RX 6000, 7000 and
//! 9000, until the card was lost or a start of the game ended with it on this PC
//! (`xiaohu_gpu::dred_after_hang`), then off for as long as the version is the same.
//! `XIAOHU_AMD_TRY` wins.
//!
//! It only fills in switches that are not set: a switch the player or the
//! launcher names, under either prefix, keeps its value. It asks for no
//! vendor, so that every step can be run on any card before a tester gets
//! them. Of these switches only the first three of `fast` are part of a shader's key.
//!
//! What a step sets is set in this process's environment, which "Save &
//! Restart" in the menu hands to the next start. There it would look as if the
//! player had set it, and keep its value whatever the step is by then. So the
//! names go along in [`FILLED`], and the next start takes them back first.

use std::time::{Duration, Instant};

use xiaohu_gpu::dred_after_hang::{self, RadeonFastEnded};

const SWITCH: &str = "XIAOHU_AMD_TRY";
const ALIAS: &str = "VICTORY_AMD_TRY";

/// The menu's row.
const ROW: &str = "XIAOHU_RADEON_FAST";
const ROW_ALIAS: &str = "VICTORY_RADEON_FAST";

/// The names [`apply`] filled in, between spaces: for a start that inherits this
/// process's environment. Not a switch for anybody to set.
const FILLED: &str = "XIAOHU_AMD_TRY_FILLED";

/// What a step adds to the one before it.
const STEPS: [&[(&str, &str)]; 2] = [
    &[("XIAOHU_INDIRECT_BATCH_CLAMP_LIGHT", "auto"), ("XIAOHU_RT_FAST_TRACE", "1")],
    &[("XIAOHU_SUBRENDER_WORKERS", "5"), ("XIAOHU_NATIVE_COMPUTE_QUEUE", "1")],
];

/// The step `3`: the first step and [`QUEUE_BESIDE`], without the second, whose
/// fewer recording threads it does not need.
const BESIDE: usize = 3;
const QUEUE_BESIDE: &[(&str, &str)] =
    &[("XIAOHU_QUEUE_BESIDE", "1"), ("XIAOHU_LET_GO_JOINED", "1"), ("XIAOHU_CLEAR_BARS_ONLY", "1")];

/// The step `rt`: the first step and [`RAY_TRACING`], without the second.
const RT: usize = 4;
const RAY_TRACING: &[(&str, &str)] =
    &[("XIAOHU_RT_TLAS_FAST_BUILD", "1"), ("XIAOHU_RT_FAST_BARRIERS", "1"), ("XIAOHU_RT_KEEP_TOPS", "1")];

/// The step `fast`, alone.
const FAST: usize = 5;
const FAST_CARD: &[(&str, &str)] = &[
    ("XIAOHU_AMD_FAST_FLOAT", "1"),
    ("XIAOHU_SHADER_FP_CLASS", "1"),
    ("XIAOHU_AMD_PLACE_VALUES", "1"),
    ("XIAOHU_FSR_VERSION", "card"),
];

/// The step `all`: `fast` and these programs of `shader_replace`'s safe set. Another project's
/// players run its versions of the same three on Radeon cards by default.
const ALL: usize = 6;
const PROBES: &[(&str, &str)] = &[("XIAOHU_REPLACE_AMD_SET", "2dc364df,940c2635,f0c91b4d")];

/// The lists of switches of `step`.
fn lists(step: usize) -> Vec<&'static [(&'static str, &'static str)]> {
    match step {
        BESIDE => vec![STEPS[0], QUEUE_BESIDE],
        RT => vec![STEPS[0], RAY_TRACING],
        FAST => vec![FAST_CARD],
        ALL => vec![FAST_CARD, PROBES],
        _ => STEPS.iter().take(step).copied().collect(),
    }
}

/// A start came through once it lived this long and showed so many frames.
const THROUGH_AFTER: Duration = Duration::from_secs(180);
const THROUGH_FRAMES: u64 = 600;

/// What [`apply`] did, for [`Applied::report`] once logging runs.
pub(crate) struct Applied {
    asked: String,
    step: Option<usize>,
    set: Vec<(&'static str, &'static str)>,
    kept: Vec<&'static str>,
    /// The row would be on by itself, but for this. Nothing is set.
    left_off: Option<RadeonFastEnded>,
}

/// The value of a switch, blank counting as unset.
fn value(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// The step a value asks for: `Some(0)` off, `None` not a value it takes.
fn step_of(text: &str) -> Option<usize> {
    match text.trim().to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" => Some(0),
        "1" | "on" | "true" | "yes" => Some(1),
        "2" => Some(2),
        "3" => Some(BESIDE),
        "rt" => Some(RT),
        "fast" => Some(FAST),
        "all" => Some(ALL),
        _ => None,
    }
}

/// Whether the row is on: what the player said (`said`), else what the card's series has by itself;
/// never on a card that is no Radeon.
fn row_on(said: Option<&str>, radeon: impl FnOnce() -> bool, by_itself: impl FnOnce() -> bool) -> bool {
    match said.map(|v| step_of(xiaohu_core::switch::unquoted(v))) {
        Some(Some(0)) => false,
        Some(Some(1)) => radeon(),
        // (a word it does not take is nothing said)
        _ => by_itself(),
    }
}

/// The switches of `step` that are not set, and the names of those that are.
fn plan(step: usize, is_set: impl Fn(&str) -> bool) -> (Vec<(&'static str, &'static str)>, Vec<&'static str>) {
    let (mut set, mut kept) = (Vec::new(), Vec::new());
    for &(name, v) in lists(step).into_iter().flatten() {
        let alias = name.replacen("XIAOHU_", "VICTORY_", 1);
        if is_set(name) || is_set(&alias) {
            kept.push(name);
        } else {
            set.push((name, v));
        }
    }
    (set, kept)
}

/// The switches among `filled` ([`FILLED`]) that still hold what a step gives
/// them: an earlier start's. One the launcher or the player has set to something
/// else since is theirs.
fn left_over(filled: &str, value: impl Fn(&str) -> Option<String>) -> Vec<&'static str> {
    let filled: Vec<&str> = filled.split_whitespace().collect();
    let mut left = Vec::new();
    let steps = STEPS.iter().copied().flatten().chain(QUEUE_BESIDE).chain(RAY_TRACING);
    for &(name, v) in steps.chain(FAST_CARD).chain(PROBES) {
        if filled.contains(&name) && value(name).as_deref() == Some(v) {
            left.push(name);
        }
    }
    left
}

/// Sets the switches of the step asked for, after taking back what an earlier
/// start of the game left in the environment ([`left_over`]). `None` when the
/// switch is unset or off, which is every ordinary start.
///
/// # Safety
/// Must be called on the main thread before any other thread exists and before
/// anything reads the switches.
pub(crate) unsafe fn apply() -> Option<Applied> {
    if let Some(filled) = value(FILLED) {
        for name in left_over(&filled, value).into_iter().chain([FILLED]) {
            // SAFETY: the caller guarantees a single-threaded start.
            unsafe { std::env::remove_var(name) };
        }
    }
    let asked = match value(SWITCH).or_else(|| value(ALIAS)) {
        Some(asked) => asked,
        None => {
            let said = value(ROW).or_else(|| value(ROW_ALIAS));
            let on = row_on(said.as_deref(), xiaohu_gpu::selected_is_radeon, xiaohu_gpu::radeon_faster_by_itself);
            if !on {
                let off = said.as_deref().map(|v| step_of(xiaohu_core::switch::unquoted(v))) == Some(Some(0));
                let ended = dred_after_hang::radeon_fast_ended()
                    .filter(|_| !off && xiaohu_gpu::radeon_faster_by_series())?;
                return Some(Applied {
                    asked: String::new(),
                    step: Some(0),
                    set: Vec::new(),
                    kept: Vec::new(),
                    left_off: Some(ended),
                });
            }
            dred_after_hang::note_radeon_fast();
            "all".to_owned()
        }
    };
    let step = step_of(&asked);
    if step == Some(0) {
        return None;
    }
    let (set, kept) = plan(step.unwrap_or(0), |name| value(name).is_some());
    for &(name, v) in &set {
        // SAFETY: the caller guarantees a single-threaded start.
        unsafe { std::env::set_var(name, v) };
    }
    if !set.is_empty() {
        let names = set.iter().map(|&(name, _)| name).collect::<Vec<_>>().join(" ");
        // SAFETY: as above.
        unsafe { std::env::set_var(FILLED, names) };
    }
    xiaohu_core::config::record_profile_env_keys(set.iter().map(|&(name, _)| name.to_owned()));
    Some(Applied { asked, step, set, kept, left_off: None })
}

/// The game is about to start: with the row on, a start that ends before it came through leaves the
/// row off by itself at the next one. One the player ends in order does not count.
pub(crate) fn watch_start() {
    if !dred_after_hang::radeon_fast_starts() {
        return;
    }
    xiaohu_hle::modules::lifecycle::on_orderly_shutdown(Box::new(dred_after_hang::radeon_fast_came_through));
    let began = Instant::now();
    let _ = std::thread::Builder::new().name("radeon-start".to_owned()).spawn(move || {
        while began.elapsed() < THROUGH_AFTER || xiaohu_gpu::frame::current() < THROUGH_FRAMES {
            std::thread::sleep(Duration::from_secs(5));
        }
        dred_after_hang::radeon_fast_came_through();
        tracing::info!("Faster on Radeon ({ROW}): the start came through with it");
    });
}

impl Applied {
    /// One line, so that a tester's log says which step it was.
    pub(crate) fn report(&self) {
        if let Some(ended) = self.left_off {
            let why = match ended {
                RadeonFastEnded::Card => "the card was lost while it was on",
                RadeonFastEnded::Start => "the last start with it ended before the game ran",
            };
            tracing::warn!(
                "Faster on Radeon ({ROW}): off by itself, because {why}, with this version; the row in the F1 menu, or {ROW}=1, turns it on all the same"
            );
            return;
        }
        let Some(step) = self.step else {
            tracing::warn!(value = %self.asked, "{SWITCH}: not a value it takes (0, 1, 2, 3, rt, fast or all); nothing set");
            return;
        };
        let set = self.set.iter().map(|(name, v)| format!("{name}={v}")).collect::<Vec<_>>().join(" ");
        tracing::info!(step, asked = %self.asked, set = %set, kept = ?self.kept, "Radeon comparison ({SWITCH}, or the row {ROW})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_the_steps_and_the_switch_words() {
        for off in ["0", "off", "False", " no "] {
            assert_eq!(step_of(off), Some(0), "{off:?}");
        }
        for on in ["1", "on", "TRUE", " yes "] {
            assert_eq!(step_of(on), Some(1), "{on:?}");
        }
        assert_eq!(step_of("2"), Some(2));
        assert_eq!(step_of("3"), Some(BESIDE));
        assert_eq!(step_of(" RT "), Some(RT));
        assert_eq!((step_of("Fast"), step_of(" all ")), (Some(FAST), Some(ALL)));
        for bad in ["4", "-1", "5", "1,2"] {
            assert_eq!(step_of(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn each_step_holds_the_one_before_it() {
        let (none, kept) = plan(0, |_| false);
        assert!(none.is_empty() && kept.is_empty());
        let (one, _) = plan(1, |_| false);
        assert_eq!(one, STEPS[0]);
        let (two, kept) = plan(2, |_| false);
        assert_eq!(two[..one.len()], one[..]);
        assert_eq!(two[one.len()..], *STEPS[1]);
        assert!(kept.is_empty());
    }

    #[test]
    fn the_ray_tracing_step_leaves_the_async_compute_out() {
        let (set, kept) = plan(RT, |_| false);
        assert!(kept.is_empty());
        assert_eq!(set[..STEPS[0].len()], *STEPS[0]);
        assert_eq!(set[STEPS[0].len()..], *RAY_TRACING);
        assert!(STEPS[1].iter().all(|s| !set.contains(s)));
    }

    #[test]
    fn the_row_is_for_radeon_cards_and_the_players_word_goes_before_the_cards() {
        for by_itself in [false, true] {
            for on in ["1", "on", "true"] {
                assert!(row_on(Some(on), || true, || by_itself));
                assert!(!row_on(Some(on), || false, || false), "no Radeon");
            }
            for off in ["0", "off", "no"] {
                assert!(!row_on(Some(off), || true, || by_itself));
            }
            for nothing in [None, Some("some"), Some("2")] {
                assert_eq!(row_on(nothing, || true, || by_itself), by_itself);
            }
        }
    }

    /// `all` is `fast` and the replacements, neither has anything of the other steps, and a
    /// restart without them takes them back.
    #[test]
    fn the_fast_steps_stand_alone() {
        let (fast, kept) = plan(FAST, |_| false);
        assert!(kept.is_empty());
        assert_eq!(fast, FAST_CARD);
        let (all, _) = plan(ALL, |_| false);
        assert_eq!(all[..fast.len()], *FAST_CARD);
        assert_eq!(all[fast.len()..], *PROBES);
        let filled = all.iter().map(|&(name, _)| name).collect::<Vec<_>>().join(" ");
        let held = |name: &str| all.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned());
        assert_eq!(left_over(&filled, held).len(), all.len());
        let (all, kept) = plan(ALL, |name| name == "VICTORY_FSR_VERSION");
        assert_eq!((all.len(), kept), (4, vec!["XIAOHU_FSR_VERSION"]));
    }

    /// All recording threads stay, and an earlier step's fewer are taken back.
    #[test]
    fn the_second_queue_of_step_3_does_not_bring_step_2_along() {
        let (set, kept) = plan(BESIDE, |_| false);
        assert!(kept.is_empty());
        assert_eq!(set[..STEPS[0].len()], *STEPS[0]);
        assert_eq!(set[STEPS[0].len()..], *QUEUE_BESIDE);
        let held = |name: &str| lists(2).into_iter().flatten().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned());
        assert_eq!(left_over("XIAOHU_SUBRENDER_WORKERS XIAOHU_NATIVE_COMPUTE_QUEUE", held).len(), 2);
        let held = |name: &str| QUEUE_BESIDE.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned());
        assert_eq!(left_over("XIAOHU_QUEUE_BESIDE XIAOHU_CLEAR_BARS_ONLY", held), ["XIAOHU_QUEUE_BESIDE", "XIAOHU_CLEAR_BARS_ONLY"]);
    }

    /// Step 2 ran, the player asks for step 1 and restarts from the menu: the new
    /// start inherits all four switches and must not run the async compute of step 2.
    #[test]
    fn a_restart_from_the_menu_takes_back_what_the_step_before_set() {
        let (two, _) = plan(2, |_| false);
        let filled = two.iter().map(|&(name, _)| name).collect::<Vec<_>>().join(" ");
        let mut env: std::collections::HashMap<&str, &str> = two.iter().copied().collect();
        let left = left_over(&filled, |name| env.get(name).map(|v| (*v).to_owned()));
        assert_eq!(left, two.iter().map(|&(name, _)| name).collect::<Vec<_>>());
        env.retain(|name, _| !left.contains(name));
        let (one, kept) = plan(1, |name| env.contains_key(name));
        assert_eq!(one, STEPS[0]);
        assert!(kept.is_empty());

        // Set to something else since, or never filled in: the player's.
        let other = |name: &str| (name == "XIAOHU_RT_FAST_TRACE").then(|| "0".to_owned());
        assert!(left_over(&filled, other).is_empty());
        let same = |name: &str| (name == "XIAOHU_RT_FAST_TRACE").then(|| "1".to_owned());
        assert_eq!(left_over(&filled, same), ["XIAOHU_RT_FAST_TRACE"]);
        assert!(left_over("XIAOHU_SUBRENDER_WORKERS", same).is_empty());
        assert!(left_over("", same).is_empty());
    }

    #[test]
    fn a_switch_set_under_either_prefix_keeps_its_value() {
        for name in ["XIAOHU_RT_FAST_TRACE", "VICTORY_RT_FAST_TRACE"] {
            let (set, kept) = plan(2, |asked| asked == name);
            assert_eq!(kept, ["XIAOHU_RT_FAST_TRACE"], "{name}");
            assert_eq!(set.len(), 3, "{name}");
            assert!(set.iter().all(|(n, _)| *n != "XIAOHU_RT_FAST_TRACE"), "{name}");
        }
    }
}
