//! Rows of the menu's own file that a part of this program reads when it begins, from the variable that is its switch: the menu's file says it unless
//! somebody has said it outside. They count from the next start on.
use std::collections::BTreeMap;
use std::path::Path;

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

/// What the row "Controls" asks of the parts that read pads and keys.
const CONTROLS: &[(&str, &[(&str, &str)])] =
    &[("mnk", &[("XIAOHU_NATIVE_MNK", "1"), ("XIAOHU_NATIVE_NO_PADS", "1")]), ("pad", &[("XIAOHU_NATIVE_MNK", "0")]), ("dualsense", &[("XIAOHU_NATIVE_MNK", "0"), ("XIAOHU_NATIVE_DUALSENSE", "1"), ("XIAOHU_NATIVE_PROMPTS", "playstation")])];

pub(crate) fn has(row: &str) -> bool {
    row == "controls" || ROWS.iter().any(|r| r.0 == row)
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
