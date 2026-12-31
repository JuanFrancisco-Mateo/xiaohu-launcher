//! Rows of the menu's own file that a part of this program reads when it begins, from the variable that is its switch: the menu's file says it unless
//! somebody has said it outside. They count from the next start on.
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// The rows, the variables, and what the variable gets for a value of the row where that is another text.
const ROWS: &[(&str, &str, &[(&str, &str)])] = &[
    ("hdr_paper_white", "XIAOHU_NATIVE_HDR_PAPER_WHITE", &[]),
    ("hdr_max_nits", "XIAOHU_NATIVE_HDR_MAX_NITS", &[]),
    ("perf_overlay", "XIAOHU_NATIVE_PERF_OVERLAY", &[]),
    ("cutscene_bars", "XIAOHU_NATIVE_CUTSCENE_BARS", &[]),
    ("aniso", "XIAOHU_NATIVE_ANISO", &[]),
    ("tearing", "XIAOHU_NATIVE_NO_TEARING", &[("0", "1"), ("1", "0")]),
    ("achievements", "XIAOHU_NATIVE_ACHIEVEMENTS", &[]),
    ("pause_entries", "XIAOHU_NATIVE_PAUSE_ENTRIES", &[]),
    ("phone_photos", "XIAOHU_NATIVE_PHONE_PHOTOS", &[]),
    ("record_guard", "XIAOHU_NATIVE_RECORD_GUARD", &[]),
    ("recording_threads", "XIAOHU_NATIVE_SUBRENDER_WORKERS", &[("title", "5")]),
    ("light_halves", crate::engine::light_halves::SWITCH, &[]),
    ("second_queue", "XIAOHU_NATIVE_SECOND_QUEUE", &[]),
    ("rt_faster", "XIAOHU_NATIVE_RT_FASTER", &[]),
    ("eight_gb", "XIAOHU_NATIVE_EIGHT_GB_MODE", &[]),
    ("faster_rays", crate::render::faster_rays::SWITCH, &[]),
    ("leaner_objects", crate::render::leaner_objects::SWITCH, &[]),
    ("sharp_at_speed", "XIAOHU_NATIVE_SHARP_AT_SPEED", &[]),
    ("far_detail", "XIAOHU_NATIVE_FAR_DETAIL", &[]),
    ("shorter_waits", "XIAOHU_NATIVE_PC_RENDER_RELATIVES", &[]),
    ("stream_budget", "XIAOHU_NATIVE_STREAM_BUDGET_MB", &[]),
    ("texture_store", "XIAOHU_NATIVE_DSTORAGE_CACHE_GB", &[]),
    ("more_shaders", "XIAOHU_NATIVE_PC_RENDER_AHEAD_COMPLETE", &[]),
    ("prompts", "XIAOHU_NATIVE_PROMPTS", &[]),
    ("pc_controls", "XIAOHU_NATIVE_PC_CONTROLS", &[]),
    ("dualsense", "XIAOHU_NATIVE_DUALSENSE", &[]),
    ("ds_triggers", "XIAOHU_NATIVE_DS_TRIGGERS", &[]),
    ("ds_haptics", "XIAOHU_NATIVE_DS_HAPTICS", &[]),
    ("map_key_speed", "XIAOHU_NATIVE_KEY_STICK_MENU", &[]),
    ("picture_grade", "XIAOHU_NATIVE_PICTURE_GRADE", &[]),
    ("fg_backend", "XIAOHU_NATIVE_FG_BACKEND", &[("auto", ""), ("ngx", ""), ("xiaohu-native", "ngx")]),
];

/// The choice "60 fps" (`XIAOHU_NATIVE_FPS60`, the row `fps60`; off by itself): what it says for one start on an RTX 4070 at 2560x1440; by itself it goes by
/// the card and the picture ([`super::sixty`]). Nothing of it is written into the player's files, so without it every row is again as it was. The window's
/// size, frame generation and Reflex itself stay as they are, and here ray tracing too. What costs less already stays too ([`costs_less`]).
pub(super) const SIXTY: &[(&str, &str)] = &[(MODEL, "k"), (SCALE, "balanced"), ("XIAOHU_NATIVE_OPTIMISED", SIXTY_SET), ("XIAOHU_NATIVE_REFLEX_OWN_LEAD", "1")];
pub(super) const MODEL: &str = "XIAOHU_NATIVE_DLSS_PRESET";
pub(super) const SCALE: &str = "XIAOHU_NATIVE_UPSCALER_SCALE";
/// Which set of "Simpler far things" it takes: `1` (trees and fog too) or `2` (those stay, small things go sooner).
pub(super) const SIXTY_SET: &str = "1";

/// `XIAOHU_NATIVE_FPS60_SHARP=1`, off by itself: where a DLSS model makes the pictures, and not Ray Reconstruction, "60 fps" draws them at Quality and takes
/// the set that leaves trees and fog alone. Model K takes about 1.1 ms for either size at 2560x1440, the world 1.4 ms more (RTX 4070); low trees
/// and fog had given 0.03 ms in the city.
static SHARP: AtomicBool = AtomicBool::new(false);
const FAR: &str = "XIAOHU_NATIVE_OPTIMISED";

/// What the variable gets then, in the place of `value`.
fn sharper(variable: &str, value: &'static str) -> &'static str {
    match variable {
        SCALE => "quality",
        FAR => "2",
        _ => value,
    }
}

/// Whether so large a part of the width is no more than that.
fn is_quality_or_less(scale: Option<f64>) -> bool {
    scale.is_some_and(|part| part <= 0.671)
}

/// The most of the width it lets the render scale have, in percent.
pub(in crate::panels::f1) fn sixty_ends_at() -> u32 {
    super::sixty::ends_at().unwrap_or(if SHARP.load(Relaxed) { 67 } else { 58 })
}

/// Where Ray Reconstruction makes the pictures there is no DLSS model beside it, so the K of "60 fps" does nothing: an RTX 5070 took 3.8 ms a frame for it at
/// 2560x1440 (Quality), and 1.1 for K. With `XIAOHU_NATIVE_FPS60_RR_RESTS=1` it rests while "60 fps" is on; off by itself, and the log says what it costs.
pub(super) const RECONSTRUCTION: &str = "XIAOHU_NATIVE_RR";
static RESTS: AtomicBool = AtomicBool::new(false);

/// What becomes of Ray Reconstruction beside "60 fps".
#[derive(Clone, Copy, Debug, PartialEq)]
enum Beside {
    /// The player does not have it on.
    NotThere,
    /// It goes on, and costs what K would have saved.
    GoesOn,
    Rests,
}

/// `outside`: what a variable of the player's or the launcher's says of it, which goes before all of this.
fn beside_sixty(wanted: bool, rests: bool, outside: bool) -> Beside {
    match (wanted, rests && !outside) {
        (false, _) => Beside::NotThere,
        (true, false) => Beside::GoesOn,
        (true, true) => Beside::Rests,
    }
}

/// Whether what the player or the launcher chose costs the card no more than what "60 fps" would put in its place. `scale`: the part of the width that is
/// drawn. `model`: DLSS's, by its number.
pub(super) fn costs_less(variable: &str, scale: Option<f64>, model: Option<f64>) -> bool {
    /// Balanced, and model E: on older cards K takes much longer than that one.
    const BALANCED: f64 = 0.58;
    const E: f64 = 5.0;
    match variable {
        SCALE => scale.is_some_and(|part| part <= BALANCED),
        MODEL => model == Some(E),
        _ => false,
    }
}

/// Whether "60 fps" is for the card that draws: every RTX and every Radeon RX 6000, 7000 and 9000 has a row in the table of [`super::sixty`]; without that
/// (`clever`) an RTX 40 or 50 alone.
static FITS: OnceLock<bool> = OnceLock::new();

fn fits(card: Option<&str>, clever: bool) -> bool {
    card.is_some_and(if clever { super::sixty::is_for } else { crate::render::is_rtx_40_or_50 })
}

pub(crate) fn sixty_fits() -> bool {
    *FITS.get_or_init(|| fits(crate::render::card_to_be().map(|(_, name, _)| name).as_deref(), super::sixty::is_clever()))
}

/// Whether the row "Shorter shader waits" is for the card that will draw: every one but a Radeon. (AMD's compiler makes nothing more ahead for it, see
/// `crate::render`'s `relative.rs`, and nobody has tried the rest there.)
pub(crate) fn waits_fit() -> bool {
    static HERE: OnceLock<bool> = OnceLock::new();
    *HERE.get_or_init(|| !matches!(crate::render::first_card(), Some((0x1002, _))))
}

/// Rows of the menu's own file whose switch is asked for while the settings are read, so before [`rows`].
const EARLY: &[(&str, &str)] = &[("optimised", "XIAOHU_NATIVE_OPTIMISED"), ("reflex_own_lead", "XIAOHU_NATIVE_REFLEX_OWN_LEAD")];

/// "60 fps" counts in this run.
static SIXTY_ON: AtomicBool = AtomicBool::new(false);

/// Whether "60 fps" says what this variable is: the menu shows its row, and does not change it.
pub(crate) fn of_sixty(variable: &str) -> bool {
    if super::sixty::is_clever() {
        return SIXTY_ON.load(Relaxed) && super::sixty::says(variable);
    }
    SIXTY_ON.load(Relaxed) && (SIXTY.iter().any(|(of, _)| *of == variable) || (variable == RECONSTRUCTION && RESTS.load(Relaxed)))
}

/// Whether "60 fps" counts in this run, whatever was clicked since it began.
pub(crate) fn sixty_runs() -> bool {
    SIXTY_ON.load(Relaxed)
}

/// Whether "60 fps" is chosen: the variable goes before the menu's file.
fn is_sixty(outside: Option<&str>, kept: Option<&str>) -> bool {
    let said = outside.filter(|v| !v.trim().is_empty()).or(kept).unwrap_or_default();
    ["1", "on", "true", "yes"].contains(&said.trim().to_ascii_lowercase().as_str())
}

/// The last run lost a Radeon with "60 fps" on, so it is off since this start.
static SIXTY_LEFT_OUT: AtomicBool = AtomicBool::new(false);

/// Of these rows, those whose switch chooses the programs that pipelines are made with: what is compiled before play has to be what play draws with.
const CHOOSE_PROGRAMS: [&str; 8] = [
    crate::render::faster_rays::SWITCH,
    crate::render::faster_rays::SUN,
    "XIAOHU_NATIVE_LIGHT_FORMS",
    "XIAOHU_NATIVE_SKIP_HIDDEN",
    crate::render::leaner_objects::SWITCH,
    "XIAOHU_NATIVE_PAIR_PACK",
    "XIAOHU_NATIVE_MESH_TRIM",
    "XIAOHU_NATIVE_WIDE_PAIRS",
];

/// The betas that are on where nobody chose since 4.2.3, each on the PCs [`is_by_itself`] says. Either choice of the player's is written into the menu's file. (Until
/// 4.2.2 an Off left no line there. So an Off from then cannot be told from a row nobody ever touched, and is an On now, until the player chooses again.)
pub(crate) const BY_THEMSELVES: [&str; 4] = ["more_shaders", "faster_rays", "shorter_waits", "light_halves"];

/// What [`is_by_itself`] goes by.
#[derive(Clone, Copy, Debug)]
struct Here {
    nvidia: bool,
    radeon: bool,
    /// 16 GB of memory or less.
    little_memory: bool,
    wine: bool,
}

/// Whether the row is on on such a PC where nobody chose.
fn is_by_itself(row: &str, here: Here) -> bool {
    match row {
        "more_shaders" => here.nvidia && !here.little_memory,
        // (Without rays it does nothing, chosen or not: `crate::render`'s `faster_rays.rs` asks. So this row does not change with the one for rays.)
        "faster_rays" => here.nvidia,
        "shorter_waits" => !here.radeon && !here.wine,
        "light_halves" => crate::engine::light_halves::BY_ITSELF,
        _ => false,
    }
}

/// The same for this PC, once it is known which card the player chose. (`apps/start` has the rule for "Faster ray tracing on NVIDIA" too: `native.rs`,
/// `faster_rays`.)
pub(crate) fn by_itself(row: &str) -> bool {
    static HERE: OnceLock<Here> = OnceLock::new();
    let here = || Here { nvidia: nvidia_draws(), radeon: !waits_fit(), little_memory: crate::system::ram::is_careful(), wine: crate::panels::on_wine() };
    BY_THEMSELVES.contains(&row) && is_by_itself(row, *HERE.get_or_init(here))
}

/// The variable of a row.
#[cfg(test)]
pub(crate) fn variable_of(row: &str) -> Option<&'static str> {
    ROWS.iter().find(|r| r.0 == row).map(|r| r.1)
}

/// Whether "60 fps" will take the rays away in the game, as [`before_settings`] finds it there. Writes nothing.
fn sixty_takes_the_rays(settings: &Path) -> bool {
    let outside = std::env::var("XIAOHU_NATIVE_FPS60").ok();
    is_sixty(outside.as_deref(), super::super::menu_value(settings, "fps60").as_deref())
        && super::sixty::is_clever()
        && super::sixty::find(settings).is_some()
        && super::sixty::says(super::sixty::RAYS)
}

/// For the process that only compiles, before it opens the card: [`CHOOSE_PROGRAMS`], and whether the game will have rays. Writes nothing.
pub(crate) fn before_compiling(settings: &Path) {
    let kept = super::super::menu_values(settings);
    for (i, &(row, variable, _)) in ROWS.iter().enumerate().filter(|(_, row)| CHOOSE_PROGRAMS.contains(&row.1)) {
        match kept.get(row) {
            Some(value) => give(variable, &said(i, value), &format!("{row} is kept")),
            None if by_itself(row) => give(variable, "1", &format!("{row} is on by itself")),
            None => {}
        }
    }
    if !crate::settings::has_rays(settings) || sixty_takes_the_rays(settings) {
        crate::render::faster_rays::without_rays();
    }
}

/// The rows for NVIDIA's cards alone: "Faster ray tracing on NVIDIA" (with another `crate::render`'s `faster_rays.rs` leaves all as it is), "Leaner drawing
/// of objects on NVIDIA" (whose `leaner_objects.rs` does the same), and "Load more shaders at the start", which nobody has tried with another maker's
/// driver ([`rows`] leaves it out there).
pub(crate) const NVIDIA_ALONE: [&str; 3] = ["faster_rays", "leaner_objects", "more_shaders"];

/// Whether [`NVIDIA_ALONE`] are for the card that will draw.
pub(crate) fn nvidia_draws() -> bool {
    static HERE: OnceLock<bool> = OnceLock::new();
    *HERE.get_or_init(|| matches!(crate::render::first_card(), Some((0x10de, _))))
}

/// Whether that was at this start: the player is told in the row.
pub(crate) fn sixty_left_out() -> bool {
    SIXTY_LEFT_OUT.load(Relaxed)
}

/// Whether "60 fps" goes off because the last run with it lost a Radeon: whether it was why or not, it is off from here on, in the menu's file too, until the
/// player turns it on again. `chosen`: it would count in this start, by a click and not by a variable from outside, which goes first as ever.
/// `safe`: a safe start has neither it nor the rays, writes nothing, and leaves the note for the start after it. What comes back: whether the last run was such
/// a one, and whether it goes off.
fn sixty_off_after_a_loss(settings: &Path, chosen: bool, safe: bool) -> (bool, bool) {
    let lost = !safe && crate::settings::was_lost_with_sixty(settings);
    if !lost || !chosen {
        return (lost, false);
    }
    tracing::warn!("menu: the last run lost the card with \"60 fps\" on: it is off until somebody turns it on again");
    match super::super::menu_file(settings) {
        Ok(mut file) => {
            file.insert("fps60".into(), "0".into());
            write(settings, &file);
        }
        // (It must not be written over then.)
        Err(why) => tracing::warn!("menu: its file cannot be read, so \"60 fps\" is off for this start alone: {why}"),
    }
    (true, true)
}

/// Before the settings are read: the rows that count from then on, and the choice "60 fps". What somebody has said outside stays.
pub(crate) fn before_settings(settings: &Path) {
    let kept = |row: &str| super::super::menu_value(settings, row);
    let outside = std::env::var("XIAOHU_NATIVE_FPS60").ok().filter(|v| !v.trim().is_empty());
    let mut sixty = is_sixty(outside.as_deref(), kept("fps60").as_deref());
    let (lost, off) = sixty_off_after_a_loss(settings, sixty && outside.is_none(), crate::safe_start::is_safe());
    if lost {
        // (It held the rays off. Without it a player who chose them would have the heavier start right behind the loss.)
        crate::settings::rays_rest();
    }
    if off {
        SIXTY_LEFT_OUT.store(true, Relaxed);
        sixty = false;
    }
    if super::sixty::is_clever() {
        let plan = super::sixty::find(settings);
        let _ = FITS.set(plan.is_some());
        if sixty && plan.is_none() {
            tracing::info!("menu: the choice \"60 fps\" is not for the card that draws: everything stays as chosen");
        }
        sixty &= plan.is_some();
        for &(variable, value) in plan.filter(|_| sixty).map_or(&[][..], |plan| plan.rows.as_slice()) {
            give(variable, value, "60 fps");
        }
    } else if sixty {
        let chosen = crate::settings::before_load(settings, |_| false);
        if !*FITS.get_or_init(|| fits(chosen.card.as_deref(), false)) {
            tracing::info!("menu: the choice \"60 fps\" is for an RTX 40 or 50 alone (XIAOHU_NATIVE_FPS60_CLEVER=0), and {} draws: everything stays as chosen", chosen.card.as_deref().unwrap_or("no card known"));
            sixty = false;
        } else {
            tracing::info!("menu: the choice \"60 fps\" is on: DLSS model K, Balanced, simpler far things (set {SIXTY_SET}), our own lead with Reflex (F1 > Picture > 60 fps, or XIAOHU_NATIVE_FPS60=0: off)");
            let outside = std::env::var_os(RECONSTRUCTION).is_some_and(|v| !v.is_empty()) && !super::super::by_menu(RECONSTRUCTION);
            let beside = beside_sixty(chosen.reconstruction, xiaohu_native_core::switch::on("XIAOHU_NATIVE_FPS60_RR_RESTS"), outside);
            let sharp = xiaohu_native_core::switch::on("XIAOHU_NATIVE_FPS60_SHARP") && !(beside == Beside::GoesOn && chosen.rays);
            if sharp {
                tracing::info!("menu: 60 fps: sharper, Quality in the place of Balanced and trees and fog as they are (XIAOHU_NATIVE_FPS60_SHARP=1)");
            }
            SHARP.store(sharp, Relaxed);
            for &(variable, value) in SIXTY {
                if costs_less(variable, chosen.scale, chosen.model) || (sharp && variable == SCALE && is_quality_or_less(chosen.scale)) {
                    tracing::info!("menu: 60 fps: {variable} stays as chosen, which costs no more");
                } else {
                    give(variable, if sharp { sharper(variable, value) } else { value }, "60 fps");
                }
            }
            match beside {
                Beside::NotThere => {}
                Beside::GoesOn => tracing::info!(
                    "menu: 60 fps: Ray Reconstruction is on. With ray tracing it makes the pictures in place of DLSS model K and takes about 1 to 3 ms of each frame more at 2560x1440 on an RTX 4070 or 5070 and faster ones, more on smaller ones (F1 > Picture > Ray Reconstruction, or XIAOHU_NATIVE_FPS60_RR_RESTS=1: it rests)"
                ),
                Beside::Rests => give(RECONSTRUCTION, "0", "60 fps, and Ray Reconstruction rests"),
            }
            RESTS.store(beside == Beside::Rests, Relaxed);
        }
    }
    SIXTY_ON.store(sixty, Relaxed);
    if sixty {
        return;
    }
    for &(row, variable) in EARLY {
        if let Some(value) = kept(row).as_deref().and_then(|value| early(row, value)) {
            give(variable, value, &format!("{row} is kept"));
        }
    }
}

/// What the variable of such a row gets; none: the row is off.
fn early(row: &str, value: &str) -> Option<&'static str> {
    match (row, value) {
        (_, "1") => Some("1"),
        ("optimised", "2") => Some("2"),
        _ => None,
    }
}

/// What the row "Controls" asks of the parts that read pads and keys.
const CONTROLS: &[(&str, &[(&str, &str)])] =
    &[("mnk", &[("XIAOHU_NATIVE_MNK", "1"), ("XIAOHU_NATIVE_NO_PADS", "1")]), ("pad", &[("XIAOHU_NATIVE_MNK", "0")]), ("dualsense", &[("XIAOHU_NATIVE_MNK", "0"), ("XIAOHU_NATIVE_DUALSENSE", "1"), ("XIAOHU_NATIVE_PROMPTS", "playstation")])];

pub(crate) fn has(row: &str) -> bool {
    row == "controls" || row == "fps60" || EARLY.iter().any(|r| r.0 == row) || ROWS.iter().any(|r| r.0 == row)
        && (!NVIDIA_ALONE.contains(&row) || nvidia_draws())
}

/// What the row's variable gets.
fn said(row: usize, value: &str) -> String {
    let (.., texts) = ROWS[row];
    texts.iter().find(|(of, _)| *of == value).map_or(value, |(_, text)| text).to_owned()
}

/// Sets a variable that nobody has set outside.
fn give(variable: &'static str, value: &str, why: &str) {
    if std::env::var_os(variable).is_some_and(|v| !v.is_empty()) && !super::super::by_menu(variable) {
        return;
    }
    tracing::info!("menu: {why}: {variable}={value}");
    // SAFETY: Windows has a lock of its own for these.
    unsafe { std::env::set_var(variable, value) };
    super::super::set_by_menu(variable);
}

/// The switch for tears has two names: the row reads `XIAOHU_NATIVE_TEARING`, and who shows the picture `XIAOHU_NATIVE_NO_TEARING`. Where only one of them is
/// said, the other one gets the same. What that is: which, and its value.
fn tears(tearing: Option<&str>, none: Option<&str>) -> Option<(&'static str, &'static str)> {
    let is = |text: &str, words: &[&str]| words.contains(&text.trim().to_ascii_lowercase().as_str());
    let [tearing, none] = [tearing, none].map(|text| text.filter(|t| !t.trim().is_empty()));
    match (tearing, none) {
        (Some(text), None) => Some(("XIAOHU_NATIVE_NO_TEARING", if is(text, &["0", "off", "false", "no"]) { "1" } else { "0" })),
        (None, Some(text)) => Some(("XIAOHU_NATIVE_TEARING", if is(text, &["1", "on", "true"]) { "0" } else { "1" })),
        _ => None,
    }
}

/// What the menu's file kept of a DualSense's triggers before they had numbers, and a strength for each trigger in each place, said the way it is said
/// now. The file is written once.
fn with_todays_names(settings: &Path, mut kept: BTreeMap<String, String>) -> BTreeMap<String, String> {
    if today(&mut kept) {
        write(settings, &kept);
    }
    kept
}

/// The menu's file is as `kept` from here on.
fn write(settings: &Path, kept: &BTreeMap<String, String>) {
    let text: String = kept.iter().map(|(k, x)| format!("{k} = {x}\n")).collect();
    if let Err(why) = super::super::save(&super::super::menu_path(settings), &text) {
        tracing::info!("menu: its file could not be written: {why}");
    }
}

/// The last run had the title's compute beside its draws, more detail far away or the lighting on two threads (`crate::engine::threads_async`), and was cut
/// short. Whether that was why or not, its row is off from here on, in the file too, until the player turns it on again. (What somebody says outside goes before the row, as ever.)
fn off_after_a_bad_end(settings: &Path, kept: &mut BTreeMap<String, String>) {
    use crate::engine::threads_async::{FAR_DETAIL, LIGHT_HALVES, are_left_out, ended_badly};
    let rows = ended_badly(settings);
    if rows.is_empty() {
        return;
    }
    let off = || rows.iter().map(|row| ((*row).to_owned(), "0".to_owned()));
    kept.extend(off());
    for &row in &rows {
        let (had, name) = match row {
            FAR_DETAIL => ("more detail far away", "More detail far away"),
            LIGHT_HALVES => ("the lighting on two threads", "Lighting on two threads"),
            _ => ("the game's compute beside its draws", "Light beside drawing"),
        };
        tracing::warn!("menu: the last run had {had} and did not end well: the row \"{name}\" is off until somebody turns it on again");
    }
    match super::super::menu_file(settings) {
        Ok(mut file) => {
            file.extend(off());
            write(settings, &file);
        }
        // (It must not be written over then.)
        Err(why) => tracing::warn!("menu: its file cannot be read, so the row is off for this start alone: {why}"),
    }
    are_left_out(rows);
}

/// Whether something of it was said in the old way.
fn today(kept: &mut BTreeMap<String, String>) -> bool {
    let number = |word: &str| match word {
        "strong" => Some("10"),
        "medium" => Some("7"),
        "weak" => Some("3"),
        "off" => Some("off"),
        _ => None,
    };
    let mut old = false;
    if let Some(level) = kept.get("ds_trigger_strength").filter(|word| *word != "off").and_then(|word| number(word)) {
        kept.insert("ds_trigger_strength".into(), level.into());
        old = true;
    }
    for (was, are) in [("ds_trigger_strength_left", ["ds_aim_trigger", "ds_brake_trigger"]), ("ds_trigger_strength_right", ["ds_shoot_trigger", "ds_gas_trigger"])] {
        let Some(word) = kept.remove(was) else { continue };
        old = true;
        for (row, level) in are.into_iter().filter_map(|row| Some((row, number(&word)?))) {
            kept.entry(row.into()).or_insert_with(|| level.into());
        }
    }
    old
}

/// Before those parts begin: the rows as the menu's file has them.
pub(crate) fn rows(settings: &Path) {
    let mut kept = with_todays_names(settings, super::super::menu_values(settings));
    off_after_a_bad_end(settings, &mut kept);
    let mods = super::super::mods_of(&kept);
    crate::engine::threads_async::beside_mods(mods.plain || mods.vise);
    // (What the player has in Classic, where this menu's file says nothing. It stays out of that file.)
    for (row, value) in xiaohu_native_core::classic::carried().menu_rows() {
        kept.entry(row.to_owned()).or_insert_with(|| value.to_owned());
    }
    // (The file may be from another card, or from another player.)
    if !nvidia_draws() && kept.remove("more_shaders").is_some_and(|value| value == "1") {
        tracing::info!("menu: the row \"Load more shaders at the start\" is for NVIDIA's cards alone: it does nothing here");
    }
    // (The file may be from another card, or from another player.)
    if !waits_fit() && kept.remove("shorter_waits").is_some_and(|value| value == "1") {
        tracing::info!("menu: the row \"Shorter shader waits\" is not for a Radeon: it does nothing here");
    }
    let said_outside = |name: &str| std::env::var(name).ok();
    if let Some((name, value)) = tears(said_outside("XIAOHU_NATIVE_TEARING").as_deref(), said_outside("XIAOHU_NATIVE_NO_TEARING").as_deref()) {
        // SAFETY: Windows has a lock of its own for these.
        unsafe { std::env::set_var(name, value) };
    }
    for (i, &(row, variable, _)) in ROWS.iter().enumerate() {
        match kept.get(row) {
            Some(value) => give(variable, &said(i, value), &format!("{row} is kept")),
            // (What went off behind a bad end has an Off by now. Not in tests: others in the same process count on these switches as they are.)
            None if by_itself(row) && !cfg!(test) => give(variable, "1", &format!("{row} is on by itself")),
            None => {}
        }
    }
    let controls = kept.get("controls").and_then(|value| CONTROLS.iter().find(|(of, _)| of == value));
    for (variable, value) in controls.map_or(&[][..], |(_, all)| all) {
        give(variable, value, "controls is kept");
    }
    // (Without pads they stay on, or nothing would be left to play with.)
    if controls.is_none_or(|(of, _)| *of != "mnk") && xiaohu_native_input::kept_in_controls_ini("enabled").is_some_and(|on| matches!(on.trim(), "0" | "off" | "false")) {
        give("XIAOHU_NATIVE_MNK", "0", "mouse and keyboard are off");
    }
    crate::engine::budget::configure(kept.get("ultrawide").map(String::as_str), kept.get("ultrawide_scale").map(String::as_str));
    super::at_once::begins(&kept);
    crate::settings::say_the_view(kept.get("view_notice").is_none_or(|v| v != "0"));
    crate::panels::building::tell(kept.get("building_notice").is_none_or(|v| v != "0"));
    crate::settings::let_f7(kept.get("view_key").is_none_or(|v| v != "0"));
    super::super::look::quiet_behind(kept.get("quiet_behind").is_some_and(|v| v == "1"));
    crate::render::generate::rest_in_cutscenes(kept.get("cutscene_gate").is_some_and(|v| v == "1"));
    let keep_fg = match std::env::var("XIAOHU_NATIVE_FG_KEEP_FULL").ok().filter(|v| !v.trim().is_empty()) {
        Some(v) => matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"),
        None => kept.get("fg_keep_full").is_some_and(|v| v == "1"),
    };
    crate::render::generate::keep_when_full(keep_fg);
    let fg_room = match std::env::var("XIAOHU_NATIVE_FG_ROOM").ok().filter(|v| !v.trim().is_empty()) {
        Some(v) => matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"),
        None => kept.get("fg_room").is_some_and(|v| v == "1"),
    };
    crate::render::generate::keep_room(fg_room);
    crate::render::frames::set_few_real_warn(kept.get("fg_few_real_warn").is_some_and(|v| v == "1"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_kept_of_the_triggers_is_said_the_new_way_once() {
        let of = |lines: &[(&str, &str)]| lines.iter().map(|&(k, v)| (k.to_owned(), v.to_owned())).collect::<BTreeMap<_, _>>();
        let mut kept = of(&[("ds_trigger_strength", "medium"), ("ds_trigger_strength_left", "weak"), ("ds_trigger_strength_right", "off"), ("ds_gas_trigger", "4"), ("engine", "native")]);
        assert!(today(&mut kept));
        assert_eq!(kept, of(&[("ds_trigger_strength", "7"), ("ds_aim_trigger", "3"), ("ds_brake_trigger", "3"), ("ds_shoot_trigger", "off"), ("ds_gas_trigger", "4"), ("engine", "native")]));
        assert!(!today(&mut kept) && !today(&mut of(&[("ds_trigger_strength", "off")])) && !today(&mut of(&[])));
    }

    #[test]
    fn both_names_of_the_switch_for_tears_say_the_same() {
        let (shows, row) = ("XIAOHU_NATIVE_NO_TEARING", "XIAOHU_NATIVE_TEARING");
        assert_eq!([Some("0"), Some("off"), Some("1")].map(|t| tears(t, None)), [Some((shows, "1")), Some((shows, "1")), Some((shows, "0"))]);
        assert_eq!([Some("1"), Some("0")].map(|n| tears(None, n)), [Some((row, "0")), Some((row, "1"))]);
        assert_eq!([tears(None, None), tears(Some(" "), None), tears(Some("0"), Some("0"))], [None; 3]);
    }

    #[test]
    fn sixty_is_off_by_itself_and_names_what_the_menu_and_the_settings_have() {
        assert!(!is_sixty(None, None) && !is_sixty(Some(" "), None) && !is_sixty(None, Some("0")));
        assert!(is_sixty(None, Some("1")) && is_sixty(Some(" On "), None) && is_sixty(Some(""), Some("1")));
        // What is said outside goes before the menu.
        assert!(!is_sixty(Some("0"), Some("1")) && is_sixty(Some("1"), Some("0")));
        let rows = super::super::super::extra::STARTS;
        for (row, variable) in EARLY.iter().chain(&[("fps60", "XIAOHU_NATIVE_FPS60")]) {
            let of = rows.iter().find(|o| o.key == *row).unwrap_or_else(|| panic!("{row}"));
            assert_eq!((of.first, of.values[0].0, of.values[1].0), (Some(*variable), "0", "1"), "{row}");
            assert!(has(row));
        }
        for (variable, value) in SIXTY {
            let setting = xiaohu_native_game::settings::SETTINGS.iter().find(|s| s.env == Some(*variable));
            let there = setting.map_or_else(|| EARLY.iter().any(|r| r.1 == *variable && early(r.0, value) == Some(*value)), |s| s.choices.iter().any(|c| c.text == *value));
            assert!(there, "{variable}");
        }
        assert_eq!([early("optimised", "1"), early("optimised", "2"), early("optimised", "0"), early("reflex_own_lead", "2")], [Some("1"), Some("2"), None, None]);
    }

    #[test]
    fn sixty_never_raises_the_pictures_size_and_leaves_model_e() {
        // Native, Quality and nothing chosen go down to Balanced. Balanced, Performance and less stay.
        assert!([None, Some(1.0), Some(0.77), Some(2.0 / 3.0), Some(0.6)].iter().all(|&part| !costs_less(SCALE, part, None)));
        assert!([0.58, 0.5, 0.45, 1.0 / 3.0].iter().all(|&part| costs_less(SCALE, Some(part), None)));
        // M (13), L (12), J (10) and nothing chosen become K.
        assert!([None, Some(13.0), Some(12.0), Some(10.0)].iter().all(|&model| !costs_less(MODEL, None, model)));
        assert!(costs_less(MODEL, None, Some(5.0)));
        // Each looks at its own alone, and the other two always count.
        assert!(!costs_less(SCALE, None, Some(5.0)) && !costs_less(MODEL, Some(0.5), None));
        assert!(SIXTY[2..].iter().all(|(variable, _)| !costs_less(variable, Some(0.5), Some(5.0))));
        let choices = |env: &str| xiaohu_native_game::settings::SETTINGS.iter().find(|s| s.env == Some(env)).unwrap().choices;
        let value = |env: &str, text: &str| choices(env).iter().find(|c| c.text == text).map(|c| c.value);
        assert_eq!([value(SCALE, "balanced"), value(MODEL, "e")], [Some(0.58), Some(5.0)]);
    }

    #[test]
    fn ray_reconstruction_rests_beside_sixty_only_if_asked() {
        // Off by itself: it goes on, and the log says so.
        assert_eq!([(true, false), (false, false)].map(|(wanted, rests)| beside_sixty(wanted, rests, false)), [Beside::GoesOn, Beside::NotThere]);
        assert_eq!([(true, true), (false, true)].map(|(wanted, rests)| beside_sixty(wanted, rests, false)), [Beside::Rests, Beside::NotThere]);
        // What somebody says outside stays.
        assert_eq!(beside_sixty(true, true, true), Beside::GoesOn);
        // The variable is the setting's, and "0" is its "off".
        let setting = xiaohu_native_game::settings::SETTINGS.iter().find(|s| s.env == Some(RECONSTRUCTION)).unwrap();
        assert_eq!((setting.key, setting.choices[0].text, setting.choices[0].value), ("ray_reconstruction", "off", 0.0));
        // The other four stay what they are, whatever it does.
        assert!(SIXTY.iter().all(|(variable, _)| *variable != RECONSTRUCTION));
    }

    #[test]
    fn sixty_can_be_sharper_if_asked() {
        // Off by itself: the slider ends at Balanced.
        assert_eq!(sixty_ends_at(), 58);
        // Two of the four are others then, and both are choices there are.
        assert_eq!(SIXTY.iter().map(|&(variable, value)| sharper(variable, value)).collect::<Vec<_>>(), ["k", "quality", "2", "1"]);
        let quality = xiaohu_native_game::settings::SETTINGS.iter().find(|s| s.env == Some(SCALE)).unwrap().choices.iter().find(|c| c.text == "quality").unwrap().value;
        assert_eq!(early("optimised", sharper(FAR, SIXTY_SET)), Some("2"));
        // What is chosen and no larger stays.
        assert!(is_quality_or_less(Some(quality)) && is_quality_or_less(Some(0.62)) && !is_quality_or_less(Some(0.77)) && !is_quality_or_less(None));
    }

    #[test]
    fn sixty_is_for_every_rtx_and_newer_radeon_and_without_the_table_for_an_rtx_40_or_50_alone() {
        for card in ["NVIDIA GeForce RTX 4070", "NVIDIA GeForce RTX 4060 Laptop GPU", "NVIDIA GeForce RTX 5080"] {
            assert_eq!([true, false].map(|clever| fits(Some(card), clever)), [true, true], "{card}");
        }
        for card in ["NVIDIA GeForce RTX 3080", "NVIDIA GeForce RTX 2060", "Quadro RTX 4000", "Quadro RTX 5000", "AMD Radeon RX 6600", "AMD Radeon RX 7800 XT", "AMD Radeon RX 9070 XT"] {
            assert_eq!([true, false].map(|clever| fits(Some(card), clever)), [true, false], "{card}");
        }
        for card in ["NVIDIA GeForce GTX 1660 Ti", "Intel(R) Arc(TM) B580 Graphics", "AMD Radeon RX 5700 XT", "AMD Radeon(TM) Graphics"] {
            assert_eq!([true, false].map(|clever| fits(Some(card), clever)), [false, false], "{card}");
        }
        assert_eq!([true, false].map(|clever| fits(None, clever)), [false, false]);
    }

    /// Behind a run with the second queue that was cut short its row goes off, and nothing else in the file changes. Who turns it on again has it.
    #[test]
    fn a_bad_end_beside_the_draws_turns_that_row_off_once() {
        use super::super::super::{menu_path, menu_values};
        use crate::engine::threads_async::{BESIDE, FAR_DETAIL, LIGHT_HALVES, notes};
        let at = std::env::temp_dir().join(format!("xiaohu-native-beside-row-{}", std::process::id()));
        std::fs::create_dir_all(&at).unwrap();
        let settings = at.join("settings.ini");
        // What this start has of the row, and what the file says behind it.
        let start = |lines: &str| {
            std::fs::write(menu_path(&settings), lines).unwrap();
            let mut kept = menu_values(&settings);
            off_after_a_bad_end(&settings, &mut kept);
            let there = menu_values(&settings);
            [kept.get(BESIDE), there.get(BESIDE), there.get("language")].map(|value| value.cloned().unwrap_or_default())
        };
        let on = "language = de\nsecond_queue = 1\n";
        assert_eq!(start(on), ["1", "1", "de"], "nothing is noted");
        notes(&at, &[BESIDE]).unwrap();
        assert_eq!(start(on), ["0", "0", "de"]);
        // The note is gone with that: who turns it on again has it, and so has who never chose.
        assert_eq!([start(on), start("language = de\n")], [["1", "1", "de"], ["", "", "de"]]);
        // By itself it was on where nothing was written: then Off is written, too.
        notes(&at, &[BESIDE]).unwrap();
        assert_eq!(start("language = de\n"), ["0", "0", "de"]);
        // More detail far away goes off the same way, and alone if the run had that alone.
        let both = "far_detail = 1\nlanguage = de\nsecond_queue = 1\n";
        for (rows, beside) in [(&[FAR_DETAIL][..], "1"), (&[BESIDE, FAR_DETAIL][..], "0")] {
            notes(&at, rows).unwrap();
            assert_eq!(start(both), [beside, beside, "de"]);
            assert_eq!(menu_values(&settings).get(FAR_DETAIL).map(String::as_str), Some("0"));
        }
        assert_eq!(start(both), ["1", "1", "de"]);
        assert_eq!(menu_values(&settings).get(FAR_DETAIL).map(String::as_str), Some("1"), "once");
        // So does the lighting on two threads. Where nothing is written it may be on by itself, so an Off is.
        for lines in ["language = de\n", "language = de\nlight_halves = 1\n"] {
            notes(&at, &[LIGHT_HALVES]).unwrap();
            assert_eq!(start(lines), ["", "", "de"]);
            assert_eq!(menu_values(&settings).get(LIGHT_HALVES).map(String::as_str), Some("0"));
        }
        assert_eq!(start("language = de\nlight_halves = 1\n"), ["", "", "de"]);
        assert_eq!(menu_values(&settings).get(LIGHT_HALVES).map(String::as_str), Some("1"), "once");
        std::fs::remove_dir_all(&at).unwrap();
    }

    /// Behind a run that lost a Radeon with it "60 fps" goes off, once, and nothing else in the file changes. Who turns it on again has it.
    #[test]
    fn a_radeon_lost_with_sixty_turns_that_off_once() {
        use super::super::super::{menu_path, menu_values};
        let at = std::env::temp_dir().join(format!("xiaohu-native-lost-sixty-{}", std::process::id()));
        std::fs::create_dir_all(&at).unwrap();
        let settings = at.join("settings.ini");
        let start = |lines: &str, chosen| {
            std::fs::write(menu_path(&settings), lines).unwrap();
            let off = sixty_off_after_a_loss(&settings, chosen, false);
            let there = menu_values(&settings);
            (off, ["fps60", "language"].map(|row| there.get(row).cloned().unwrap_or_default()))
        };
        let says = |fps60: &str| [fps60.to_owned(), "de".to_owned()];
        let (on, by_the_launcher) = ("language = de\nfps60 = 1\n", "language = de\n");
        let (never, noted, goes_off) = ((false, false), (true, false), (true, true));
        assert_eq!(start(on, true), (never, says("1")), "nothing is noted");
        crate::settings::notes_sixty(&settings).unwrap();
        assert_eq!(start(on, true), (goes_off, says("0")));
        // The note is gone with that.
        assert_eq!(start(on, true), (never, says("1")));
        // Chosen in the launcher, whose word this file goes before.
        crate::settings::notes_sixty(&settings).unwrap();
        assert_eq!(start(by_the_launcher, true), (goes_off, says("0")));
        // Off since, or said outside: nothing is written, and the note says no more.
        crate::settings::notes_sixty(&settings).unwrap();
        assert_eq!([start(on, false), start(on, true)], [(noted, says("1")), (never, says("1"))]);
        // A safe start in between, which goes without it by a variable from outside: the note is there for the start behind it.
        crate::settings::notes_sixty(&settings).unwrap();
        std::fs::write(menu_path(&settings), on).unwrap();
        assert_eq!((sixty_off_after_a_loss(&settings, false, true), menu_values(&settings).get("fps60").map(String::as_str)), (never, Some("1")));
        assert_eq!(start(on, true), (goes_off, says("0")));
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn rows_are_there_and_say_what_the_parts_read() {
        assert!(super::super::super::extra::start("controls").is_some());
        for (row, ..) in ROWS {
            assert!(super::super::super::extra::start(row).is_some(), "{row}");
        }
        let of = |row: &str, value| said(ROWS.iter().position(|r| r.0 == row).unwrap(), value);
        // (`ngx` in the file is from builds whose automatic was called so.)
        assert_eq!(["auto", "ngx", "xiaohu-native", "streamline"].map(|v| of("fg_backend", v)), ["", "", "ngx", "streamline"]);
        assert_eq!((of("tearing", "0"), of("recording_threads", "title"), of("stream_budget", "3000")), ("1".into(), "5".into(), "3000".into()));
    }

    /// Each of the betas is on by itself where its row is for the PC, and nowhere else.
    #[test]
    fn the_betas_are_on_by_themselves_where_their_rows_are_open() {
        let nvidia = Here { nvidia: true, radeon: false, little_memory: false, wine: false };
        let (radeon, intel) = (Here { nvidia: false, radeon: true, ..nvidia }, Here { nvidia: false, ..nvidia });
        let of = |here: Here| ["more_shaders", "faster_rays", "shorter_waits"].map(|row| is_by_itself(row, here));
        assert_eq!([of(nvidia), of(radeon), of(intel)], [[true; 3], [false; 3], [false, false, true]]);
        assert_eq!([of(Here { little_memory: true, ..nvidia }), of(Here { wine: true, ..nvidia })], [[false, true, true], [true, true, false]]);
        for here in [nvidia, radeon, intel] {
            assert_eq!(is_by_itself("light_halves", here), crate::engine::light_halves::BY_ITSELF);
            assert!(["second_queue", "far_detail", "leaner_objects", "rt_faster"].iter().all(|row| !is_by_itself(row, here)));
        }
        // Their rows are Off and On, and name what the parts read.
        for row in BY_THEMSELVES {
            let of = &super::super::super::extra::STARTS[super::super::super::extra::start(row).unwrap()];
            assert_eq!((of.first, of.values[0].0, of.values[1].0, of.values.len()), (variable_of(row), "0", "1", 2), "{row}");
        }
    }

    /// The process that only compiles reads the same row and knows its parts.
    #[test]
    fn leaner_objects_is_read_before_compiling() {
        assert!(ROWS.iter().any(|r| r.0 == "leaner_objects" && r.1 == crate::render::leaner_objects::SWITCH));
        assert!(CHOOSE_PROGRAMS.contains(&crate::render::leaner_objects::SWITCH));
        assert!(crate::render::leaner_objects::PARTS.iter().all(|part| CHOOSE_PROGRAMS.contains(part)));
        assert!(NVIDIA_ALONE.contains(&"leaner_objects"));
    }
}
