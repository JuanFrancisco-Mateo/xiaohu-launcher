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
//!   for a Radeon. A fourth waits in `test`. The rest of that set stays out: by AMD's compiler it is
//!   no shorter than what the translator makes with `fast`. 3.10 had these switches on by itself, but
//!   the three programs are shorter builds since 3.11: to compare with 3.10, take 3.10.
//!
//! - `new`: `all`, and what came after it: mesh programs that write each output once
//!   (`XIAOHU_MESH_OUTPUTS_ONCE=1`), joins in loops copied where AMD's compiler makes detours of
//!   them (`XIAOHU_AMD_TAILS=1`), the translation where our replacement is longer in a Radeon's code
//!   (`XIAOHU_REPLACE_LEAVE_LONGER=1`), and on an RX 9000 no more than ten lists on a command
//!   allocator (`XIAOHU_AMD_ALLOC_CAP=card`).
//! - `wide`: `new`, and narrower waits between the card's pieces of work
//!   (`XIAOHU_SCOPED_BARRIERS=1`, `XIAOHU_BARRIER_NARROW_BUFFERS=1`). For a tester only: on an
//!   RTX 4070 they gained nothing.
//! - `test`: `new`, and what no Radeon has run and what would have to be promised for it: see
//!   [`TESTED`]. Also by `XIAOHU_RADEON_TEST=1`, with the row's net: it is not taken again once the
//!   card was lost with it.
//!
//! `new`, `wide` and `test` hold besides, on a card of less than 10 GB, smaller heaps and fewer
//! textures thrown away at once, and on one of less than 13 GB a bound on what pipelines made ahead
//! take of it ([`UNDER_10_GB`], [`UNDER_13_GB`]).
//!
//! The row "Faster on Radeon" of the F1 menu and the launcher (`XIAOHU_RADEON_FAST`, alias
//! `VICTORY_RADEON_FAST`) is the step `new` on a Radeon and nothing on another card. Where nobody
//! has chosen, the card's series says (`xiaohu_core::menu_defaults`): on with an RX 6000, 7000 and
//! 9000, until the card was lost or a start of the game ended with it on this PC
//! (`xiaohu_gpu::dred_after_hang`), then off (after a lost card for good, after an ended start for as
//! long as the version is the same), but for FSR 3.1, which has nothing to do with either; frame
//! generation is by FSR 3.1 then too. `XIAOHU_AMD_TRY` wins.
//!
//! An RX 6000 that was lost has one thing more from then on, whatever the row says
//! ([`AFTER_A_LOSS`]): its next start is not to be the one that hung.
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

/// The step `all`: `fast` and these programs of `shader_replace`'s safe set, each in its `radeon/`
/// build. Another project's players run its versions of the same three, and of the fourth in
/// [`TESTED`], on Radeon cards by default.
const ALL: usize = 6;
const PROBES: &[(&str, &str)] = &[("XIAOHU_REPLACE_AMD_SET", "2dc364df,940c2635,f0c91b4d")];

/// The step `new`: `all` and these. `wide`: those and [`NARROWER`].
const NEW: usize = 7;
const SINCE_3_10: &[(&str, &str)] =
    &[
        ("XIAOHU_MESH_OUTPUTS_ONCE", "1"),
        ("XIAOHU_AMD_TAILS", "1"),
        ("XIAOHU_AMD_NEST_JOINS", "1"),
        ("XIAOHU_AMD_WHOLE_WAVES", "1"),
        ("XIAOHU_REPLACE_LEAVE_LONGER", "1"),
        ("XIAOHU_AMD_ALLOC_CAP", "card"),
    ];
/// With `new` on a card of less than 10 GB (`dedicated_vram_mb`): the card's buffers in heaps of 32 MB
/// as on 12 GB cards, not of 128, where one in use keeps the whole; and of the textures kept in
/// case they are asked for again only as many thrown away as makes a place.
const UNDER_10_GB: &[(&str, &str)] = &[("XIAOHU_CARD_HEAP_MB", "32"), ("XIAOHU_KEPT_TRIM_BOUND", "1")];
/// With `new` on one of less than 13 GB: pipelines made ahead of their first draw take no more than
/// six tenths of it.
const UNDER_13_GB: &[(&str, &str)] = &[("XIAOHU_PIPELINE_CARD_CAP", "60")];
const WIDE: usize = 8;
const NARROWER: &[(&str, &str)] = &[("XIAOHU_SCOPED_BARRIERS", "1"), ("XIAOHU_BARRIER_NARROW_BUFFERS", "1")];

/// The step `test`: `new` and what no Radeon has run and nobody can promise. The picture is the same
/// by what each is meant to do. Work the depth textures' second copies need not do, structures of
/// ray tracing not built again unchanged, narrower waits for buffers, and the second queue, tried
/// by turns and kept only where it is faster (`XIAOHU_RADEON_TRIES`); about 2 % less vector and 5 %
/// less scalar work in the compute programs; and a fourth program of the light probes.
const TEST: usize = 10;
const TESTED: &[(&str, &str)] = &[
    ("XIAOHU_LAZY_DEPTH_TWINS", "1"),
    ("XIAOHU_FULL_VIEW_CLEAR", "1"),
    ("XIAOHU_TWIN_WHOLE_RANGE", "1"),
    ("XIAOHU_TWIN_ONE_PLANE", "1"),
    ("XIAOHU_RT_KEEP_TOPS", "1"),
    ("XIAOHU_BARRIER_NARROW_BUFFERS", "1"),
    ("XIAOHU_RADEON_TRIES", "1"),
    ("XIAOHU_RETIRE_HOLD", "1"),
    ("XIAOHU_FUSE_GROUPS", "1"),
    // (Three passes that take work out of the translated programs and nothing out of what comes of
    // it, by an interpreter's runs of 171 of them; a rule about tiny numbers is by AMD's compiler
    // for the RX 7000 and 9000, and no card has shown it. They prepare all shaders anew.)
    ("XIAOHU_DXIL_OPT", "mul"),
    ("XIAOHU_SHADER_KNOWN_BITS", "1"),
    ("XIAOHU_SHADER_FP_CLEAN", "1"),
    // ([`PROBES`] and `34fb51b8`, which blends the probes' light over the frames: until a player has
    // run it. Without it that program runs as translated.)
    ("XIAOHU_REPLACE_AMD_SET", "2dc364df,940c2635,34fb51b8,f0c91b4d"),
    // (The programs that trace rays as the game has them: shorter in a Radeon's code, and exact.)
    ("XIAOHU_REPLACE_LEAVE_LONGER", "rays"),
];
/// The same on a card of less than 10 GB: room for the world's textures (`small_card_room.rs`).
const TESTED_UNDER_10_GB: &[(&str, &str)] = &[
    ("XIAOHU_SMALL_CARD_ROOM", "1"),
    ("XIAOHU_RT_SMALL_HEAPS", "auto"),
    ("XIAOHU_PIECES_CHUNK_KB", "2048"),
    ("XIAOHU_CARDMEM_FAST_LOWER", "1"),
];
/// The row takes the step `test` in place of `new` with this switch.
const ROW_TEST: &str = "XIAOHU_RADEON_TEST";
const ROW_TEST_ALIAS: &str = "VICTORY_RADEON_TEST";

/// What stays of the row where it is off by itself after a lost card or an ended start.
const FSR_ALONE: usize = 9;
/// With it frame generation by FSR 3.1, which no network makes: what an RX 9000 had running when
/// it lost its card may have been version 4.
const FSR: &[(&str, &str)] = &[("XIAOHU_FSR_VERSION", "card"), ("XIAOHU_FSR_FG_VERSION", "3.1")];

/// What an RX 6000 has under Windows once it was lost: in every pixel program a killed lane leaves at
/// the kill, and does not go on with its group of four. An RX 6700 XT hung 2 of 2 times within seconds
/// in the world, with the row on and with it off (29 Dec 2026); our native engine, which has it so on
/// each RX 6000, ran on the same card. Not on by itself for all of them: it makes every shader anew.
const AFTER_A_LOSS: &[(&str, &str)] = &[("XIAOHU_AMD_NO_LIVE_QUADS", "all")];
/// All names of that switch: whoever has said one of them has chosen.
const LIVE_QUADS: [&str; 4] =
    ["XIAOHU_NO_LIVE_QUADS", "VICTORY_NO_LIVE_QUADS", "XIAOHU_AMD_NO_LIVE_QUADS", "VICTORY_AMD_NO_LIVE_QUADS"];

/// [`AFTER_A_LOSS`], where it is to be.
fn after_a_loss(lost: bool, is_set: impl Fn(&str) -> bool) -> &'static [(&'static str, &'static str)] {
    if lost && !LIVE_QUADS.iter().any(|name| is_set(name)) { AFTER_A_LOSS } else { &[] }
}

/// The lists of switches of `step`.
fn lists(step: usize) -> Vec<&'static [(&'static str, &'static str)]> {
    match step {
        BESIDE => vec![STEPS[0], QUEUE_BESIDE],
        RT => vec![STEPS[0], RAY_TRACING],
        FAST => vec![FAST_CARD],
        ALL => vec![FAST_CARD, PROBES],
        NEW => vec![FAST_CARD, PROBES, SINCE_3_10],
        WIDE => vec![FAST_CARD, PROBES, SINCE_3_10, NARROWER],
        TEST => vec![FAST_CARD, PROBES, SINCE_3_10, TESTED],
        FSR_ALONE => vec![FSR],
        _ => STEPS.iter().take(step).copied().collect(),
    }
}

/// What `step` has besides on a card with `mb` of its own memory (0: not known, or part of the
/// processor).
fn lists_by_memory(step: usize, mb: u64) -> Vec<&'static [(&'static str, &'static str)]> {
    let mut lists = Vec::new();
    if !matches!(step, NEW | WIDE | TEST) || mb == 0 {
        return lists;
    }
    if mb < 10_000 {
        lists.push(UNDER_10_GB);
    }
    if mb < 13_000 {
        lists.push(UNDER_13_GB);
    }
    if step == TEST && mb < 10_000 {
        lists.push(TESTED_UNDER_10_GB);
    }
    lists
}

/// The memory of the card this run takes, in MB, for [`lists_by_memory`].
fn own_mb() -> u64 {
    if xiaohu_gpu::dxgi::selected_is_built_in() {
        return 0;
    }
    xiaohu_gpu::dxgi::selected_adapter().map_or(0, |card| card.dedicated_vram_mb)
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
    /// The row would be on by itself, but for this. Only FSR's versions are set ([`FSR_ALONE`]).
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
        "new" => Some(NEW),
        "wide" => Some(WIDE),
        "test" => Some(TEST),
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

/// The switches of `step` that are not set, and the names of those that are, on a card with `mb` of
/// its own memory.
fn plan_on(step: usize, mb: u64, is_set: impl Fn(&str) -> bool) -> (Vec<(&'static str, &'static str)>, Vec<&'static str>) {
    let (mut set, mut kept) = (Vec::new(), Vec::new());
    for &(name, v) in lists(step).into_iter().chain(lists_by_memory(step, mb)).flatten() {
        let alias = name.replacen("XIAOHU_", "VICTORY_", 1);
        if is_set(name) || is_set(&alias) {
            kept.push(name);
        } else if let Some(before) = set.iter_mut().find(|(had, _): &&mut (&str, &str)| *had == name) {
            // (A later list has the last word.)
            before.1 = v;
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
    let steps = steps.chain(FAST_CARD).chain(PROBES).chain(SINCE_3_10).chain(NARROWER).chain(&FSR[1..]);
    let steps = steps.chain(UNDER_10_GB).chain(UNDER_13_GB).chain(AFTER_A_LOSS);
    for &(name, v) in steps.chain(TESTED).chain(TESTED_UNDER_10_GB) {
        // (Some are in more than one list.)
        if filled.contains(&name) && value(name).as_deref() == Some(v) && !left.contains(&name) {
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
    let mut left_off = None;
    let mut lost = false;
    let asked = match value(SWITCH).or_else(|| value(ALIAS)) {
        Some(asked) => asked,
        None => {
            lost = xiaohu_gpu::selected_is_windows_rdna2()
                && dred_after_hang::radeon_fast_ended() == Some(RadeonFastEnded::Card);
            let said = value(ROW).or_else(|| value(ROW_ALIAS));
            let on = row_on(said.as_deref(), xiaohu_gpu::selected_is_radeon, xiaohu_gpu::radeon_faster_by_itself);
            if !on {
                let off = said.as_deref().map(|v| step_of(xiaohu_core::switch::unquoted(v))) == Some(Some(0));
                left_off = dred_after_hang::radeon_fast_ended()
                    .filter(|_| !off && xiaohu_gpu::radeon_faster_by_series());
                // (Nothing of the row, then, but maybe what a lost card has.)
                if left_off.is_some() { "" } else { "0" }.to_owned()
            } else {
                dred_after_hang::note_radeon_fast();
                // (Not again where the card was lost with it, though the row itself is asked for.)
                let test = value(ROW_TEST).or_else(|| value(ROW_TEST_ALIAS));
                let test = test.is_some_and(|v| step_of(xiaohu_core::switch::unquoted(&v)) == Some(1));
                if test && !dred_after_hang::radeon_fast_ended_with_this_version() { "test" } else { "new" }.to_owned()
            }
        }
    };
    let step = if left_off.is_some() { Some(FSR_ALONE) } else { step_of(&asked) };
    let more = after_a_loss(lost, |name| value(name).is_some());
    if step == Some(0) && more.is_empty() {
        return None;
    }
    let (mut set, kept) = plan_on(step.unwrap_or(0), own_mb(), |name| value(name).is_some());
    set.extend_from_slice(more);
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
    Some(Applied { asked, step, set, kept, left_off })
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
        if self.set.contains(&AFTER_A_LOSS[0]) {
            tracing::warn!(
                "the RX 6000 was lost in an earlier run: its pixel programs leave at the kill from now on, and all shaders are made anew once (XIAOHU_AMD_NO_LIVE_QUADS=all; =default takes it back)"
            );
        }
        if self.step == Some(0) {
            return;
        }
        if let Some(ended) = self.left_off {
            let why = match ended {
                RadeonFastEnded::Card => "the card was lost in an earlier run",
                RadeonFastEnded::Start => "the last start with it ended before the game ran",
            };
            tracing::warn!(
                "Faster on Radeon ({ROW}): off by itself, because {why}; the row in the F1 menu, or {ROW}=1, turns it on all the same"
            );
            return;
        }
        let Some(step) = self.step else {
            tracing::warn!(value = %self.asked, "{SWITCH}: not a value it takes (0, 1, 2, 3, rt, fast, all, new, wide or test); nothing set");
            return;
        };
        let set = self.set.iter().map(|(name, v)| format!("{name}={v}")).collect::<Vec<_>>().join(" ");
        tracing::info!(step, asked = %self.asked, set = %set, kept = ?self.kept, "Radeon comparison ({SWITCH}, or the row {ROW})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(step: usize, is_set: impl Fn(&str) -> bool) -> (Vec<(&'static str, &'static str)>, Vec<&'static str>) {
        plan_on(step, 0, is_set)
    }

    /// 8, 12 and 16 GB, and a card not known.
    #[test]
    fn a_small_card_gets_what_leaves_it_room() {
        let more = |step, mb| plan_on(step, mb, |_| false).0[plan(step, |_| false).0.len()..].to_vec();
        assert!(plan(TEST, |_| false).0.contains(&("XIAOHU_REPLACE_LEAVE_LONGER", "rays")));
        for step in [NEW, WIDE] {
            assert_eq!(more(step, 8_176), [UNDER_10_GB, UNDER_13_GB].concat());
            assert_eq!(more(step, 12_272), UNDER_13_GB);
            assert!(more(step, 16_368).is_empty() && more(step, 0).is_empty());
        }
        assert_eq!(more(TEST, 8_176), [UNDER_10_GB, UNDER_13_GB, TESTED_UNDER_10_GB].concat());
        assert!([FAST, ALL, RT, FSR_ALONE, 1, 2].iter().all(|&step| more(step, 8_176).is_empty()));
        // All of it is taken back at the next start.
        let (all, _) = plan_on(TEST, 8_176, |_| false);
        let filled = all.iter().map(|&(name, _)| name).collect::<Vec<_>>().join(" ");
        let held = |name: &str| all.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned());
        assert_eq!(left_over(&filled, held).len(), all.len());
    }

    /// Only where the card was lost, never over what the player said, and taken back at the next start.
    #[test]
    fn a_lost_rx_6000_leaves_at_the_kill_unless_the_player_said_otherwise() {
        assert!(after_a_loss(false, |_| false).is_empty());
        assert_eq!(after_a_loss(true, |_| false), AFTER_A_LOSS);
        for said in LIVE_QUADS {
            assert!(after_a_loss(true, |name| name == said).is_empty(), "{said}");
        }
        let held = |name: &str| (name == "XIAOHU_AMD_NO_LIVE_QUADS").then(|| "all".to_owned());
        assert_eq!(left_over("XIAOHU_AMD_NO_LIVE_QUADS", held), ["XIAOHU_AMD_NO_LIVE_QUADS"]);
        // (No step has it by itself.)
        assert!((0..=TEST).all(|step| lists(step).into_iter().flatten().all(|(name, _)| !LIVE_QUADS.contains(name))));
    }

    /// The blend of the probes' light over the frames, which no Radeon has run in our build.
    #[test]
    fn the_fourth_probe_program_is_in_the_test_set_alone() {
        let set_of = |step| plan(step, |_| false).0.into_iter().filter(|(name, _)| *name == "XIAOHU_REPLACE_AMD_SET");
        for step in [ALL, NEW, WIDE, TEST] {
            let sets: Vec<_> = set_of(step).map(|(_, v)| v).collect();
            assert_eq!(sets.len(), 1);
            assert_eq!(sets[0].contains("34fb51b8"), step == TEST, "{step}");
            assert!(["2dc364df", "940c2635", "f0c91b4d"].iter().all(|program| sets[0].contains(program)));
        }
    }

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
        assert_eq!((step_of("NEW"), step_of(" wide"), step_of("Test")), (Some(NEW), Some(WIDE), Some(TEST)));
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
        let (new, _) = plan(NEW, |_| false);
        assert_eq!((&new[..all.len()], &new[all.len()..]), (&all[..], SINCE_3_10));
        let (wide, _) = plan(WIDE, |_| false);
        assert_eq!((&wide[..new.len()], &wide[new.len()..]), (&new[..], NARROWER));
        assert_eq!(plan(FSR_ALONE, |_| false).0, FSR);
        // (each once, also after a lost card)
        let held = |name: &str| FSR.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned());
        assert_eq!(left_over("XIAOHU_FSR_VERSION XIAOHU_FSR_FG_VERSION", held), ["XIAOHU_FSR_VERSION", "XIAOHU_FSR_FG_VERSION"]);
        let all = wide;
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
