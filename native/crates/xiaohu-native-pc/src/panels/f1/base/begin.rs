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
    ("stream_budget", "XIAOHU_NATIVE_STREAM_BUDGET_MB", &[]),
    ("texture_store", "XIAOHU_NATIVE_DSTORAGE_CACHE_GB", &[]),
    ("prompts", "XIAOHU_NATIVE_PROMPTS", &[]),
    ("pc_controls", "XIAOHU_NATIVE_PC_CONTROLS", &[]),
    ("dualsense", "XIAOHU_NATIVE_DUALSENSE", &[]),
    ("ds_triggers", "XIAOHU_NATIVE_DS_TRIGGERS", &[]),
    ("ds_haptics", "XIAOHU_NATIVE_DS_HAPTICS", &[]),
    ("map_key_speed", "XIAOHU_NATIVE_KEY_STICK_MENU", &[]),
    ("fg_backend", "XIAOHU_NATIVE_FG_BACKEND", &[("auto", ""), ("ngx", ""), ("xiaohu-native", "ngx")]),
];

/// The choice "60 fps" (`XIAOHU_NATIVE_FPS60`, the row `fps60`; off by itself): what it says for one start. Nothing of it is written into the player's files,
/// so without it every row is again as it was. Ray tracing, the window's size, frame generation and Reflex itself stay as they are. What costs less already
/// stays too ([`costs_less`]).
const SIXTY: &[(&str, &str)] = &[(MODEL, "k"), (SCALE, "balanced"), ("XIAOHU_NATIVE_OPTIMISED", SIXTY_SET), ("XIAOHU_NATIVE_REFLEX_OWN_LEAD", "1")];
const MODEL: &str = "XIAOHU_NATIVE_DLSS_PRESET";
const SCALE: &str = "XIAOHU_NATIVE_UPSCALER_SCALE";
/// Which set of "Simpler far things" it takes: `1` (trees and fog too) or `2` (those stay, small things go sooner).
const SIXTY_SET: &str = "1";

/// Whether what the player or the launcher chose costs the card no more than what "60 fps" would put in its place. `scale`: the part of the width that is
/// drawn. `model`: DLSS's, by its number.
fn costs_less(variable: &str, scale: Option<f64>, model: Option<f64>) -> bool {
    /// Balanced, and model E: on older cards K takes much longer than that one.
    const BALANCED: f64 = 0.58;
    const E: f64 = 5.0;
    match variable {
        SCALE => scale.is_some_and(|part| part <= BALANCED),
        MODEL => model == Some(E),
        _ => false,
    }
}

/// Whether "60 fps" is for the card that draws: so far for an RTX 40 or 50 alone, for it was measured on no other.
static FITS: OnceLock<bool> = OnceLock::new();

fn fits(card: Option<&str>) -> bool {
    card.is_some_and(crate::render::is_rtx_40_or_50)
}

pub(crate) fn sixty_fits() -> bool {
    *FITS.get_or_init(|| fits(crate::render::card_to_be().map(|(_, name, _)| name).as_deref()))
}

/// Rows of the menu's own file whose switch is asked for while the settings are read, so before [`rows`].
const EARLY: &[(&str, &str)] = &[("optimised", "XIAOHU_NATIVE_OPTIMISED"), ("reflex_own_lead", "XIAOHU_NATIVE_REFLEX_OWN_LEAD")];

/// "60 fps" counts in this run.
static SIXTY_ON: AtomicBool = AtomicBool::new(false);

/// Whether "60 fps" says what this variable is: the menu shows its row, and does not change it.
pub(crate) fn of_sixty(variable: &str) -> bool {
    SIXTY_ON.load(Relaxed) && SIXTY.iter().any(|(of, _)| *of == variable)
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

/// Before the settings are read: the rows that count from then on, and the choice "60 fps". What somebody has said outside stays.
pub(crate) fn before_settings(settings: &Path) {
    let kept = |row: &str| super::super::menu_value(settings, row);
    let mut sixty = is_sixty(std::env::var("XIAOHU_NATIVE_FPS60").ok().as_deref(), kept("fps60").as_deref());
    if sixty {
        let chosen = crate::settings::before_load(settings);
        if !*FITS.get_or_init(|| fits(chosen.card.as_deref())) {
            tracing::info!("menu: the choice \"60 fps\" is for an RTX 40 or 50 so far, and {} draws: everything stays as chosen", chosen.card.as_deref().unwrap_or("no card known"));
            sixty = false;
        } else {
            tracing::info!("menu: the choice \"60 fps\" is on: DLSS model K, Balanced, simpler far things (set {SIXTY_SET}), our own lead with Reflex (F1 > Picture > 60 fps, or XIAOHU_NATIVE_FPS60=0: off)");
            for &(variable, value) in SIXTY {
                if costs_less(variable, chosen.scale, chosen.model) {
                    tracing::info!("menu: 60 fps: {variable} stays as chosen, which costs no more");
                } else {
                    give(variable, value, "60 fps");
                }
            }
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
    if !today(&mut kept) {
        return kept;
    }
    let text: String = kept.iter().map(|(k, x)| format!("{k} = {x}\n")).collect();
    if let Err(why) = super::super::save(&super::super::menu_path(settings), &text) {
        tracing::info!("menu: its file could not be written: {why}");
    }
    kept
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
    // (What the player has in Classic, where this menu's file says nothing. It stays out of that file.)
    for (row, value) in xiaohu_native_core::classic::carried().menu_rows() {
        kept.entry(row.to_owned()).or_insert_with(|| value.to_owned());
    }
    let said_outside = |name: &str| std::env::var(name).ok();
    if let Some((name, value)) = tears(said_outside("XIAOHU_NATIVE_TEARING").as_deref(), said_outside("XIAOHU_NATIVE_NO_TEARING").as_deref()) {
        // SAFETY: Windows has a lock of its own for these.
        unsafe { std::env::set_var(name, value) };
    }
    for (i, &(row, variable, _)) in ROWS.iter().enumerate() {
        if let Some(value) = kept.get(row) {
            give(variable, &said(i, value), &format!("{row} is kept"));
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
    fn sixty_is_for_an_rtx_40_or_50_alone() {
        for card in ["NVIDIA GeForce RTX 4070", "NVIDIA GeForce RTX 4060 Laptop GPU", "NVIDIA GeForce RTX 5080"] {
            assert!(fits(Some(card)), "{card}");
        }
        for card in ["NVIDIA GeForce RTX 3080", "NVIDIA GeForce RTX 2060", "Quadro RTX 4000", "Quadro RTX 5000", "NVIDIA GeForce GTX 1660 Ti", "AMD Radeon RX 7800 XT", "Intel(R) Arc(TM) B580 Graphics"] {
            assert!(!fits(Some(card)), "{card}");
        }
        assert!(!fits(None));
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
}
