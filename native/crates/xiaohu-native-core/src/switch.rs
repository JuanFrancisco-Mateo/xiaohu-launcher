//! On/off switches, and variables that take one of a few words, read from
//! the environment.
//!
//! The switch words: `1`, `on`, `true` and `yes` turn a switch on; `0`,
//! `off`, `false`, `no` and an empty value turn it off. Any other value turns
//! the switch on, with a warning. A word variable ([`word`]) takes one of the
//! words its reader lists. Both ignore case, and surrounding whitespace,
//! which cmd keeps: `set XIAOHU_NATIVE_X=0 && ...` stores `"0 "`.

use std::ffi::OsStr;
use std::sync::OnceLock;

/// `XIAOHU_NATIVE_LESS_WORK=1` (off until whole starts have shown what it is worth): one word for the remaining opt-in parts of [`LESS`], what gives a frame less to do on the processor and
/// changes nothing that is seen or heard. (`PC_DRAW_FAST`, `PC_RECORDER_V2` and `RENDER_APART` are on by themselves; each turns off with `=0`.) What only hands a processor from one thread to another is not among them: on a full one the engine's tick and the
/// recording take equally long, and what one of them gains the other loses.
const LESS_WORK: &str = "XIAOHU_NATIVE_LESS_WORK";
/// The remaining opt-in parts: the engine's busy loops and used-counts skipping. (`PC_DRAW_FAST`, `PC_RECORDER_V2` and `RENDER_APART` are on by themselves. Not among them: `PC_WARM_WAKES`, which changes how the
/// engine's workers sleep, and `PC_BARRIERS_IN_PLACE` and `PC_VIEWS_V2`, which spare little. Each of these waits for runs of its own. Nor, since they were read once
/// more: `PC_WORLD_JOBS`, whose results nobody checks in a player's game, and `PC_FRAME_HEAP_FAST`, where a thread may take a piece of the frame before while a heap turns.)
const LESS: [&str; 2] = [
    "XIAOHU_NATIVE_PC_HOT_LOOPS",
    "XIAOHU_NATIVE_PC_USED_COUNTS",
];

/// Whether the switch `name` is one of [`LESS`] and all of them are asked for. (Who asks has looked for a word of its own: that goes first.)
pub fn less_work(name: &str) -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    LESS.contains(&name)
        && *ON.get_or_init(|| {
            let on = value_on(LESS_WORK, std::env::var_os(LESS_WORK).as_deref());
            if on {
                tracing::info!("processors: a frame has less to do, {} parts together ({LESS_WORK}=1; each has a switch of its own that goes first)", LESS.len());
            }
            on
        })
}

/// Read the switch `name` from the environment: off when unset or an off
/// word, on for an on word, and on with a warning for any other value. Each
/// call reads the variable again and warns again, so a caller that needs a
/// fixed answer caches it. (One of [`LESS`] without a word of its own is on
/// if all of them are.)
pub fn on(name: &str) -> bool {
    let value = std::env::var_os(name);
    if value.is_none() {
        return less_work(name);
    }
    value_on(name, value.as_deref())
}

/// Read a switch that is on by itself: on when unset or an on word, off for
/// an off word (`0`, `off`, `false`, `no`, empty), and on with a warning for
/// any other value.
pub fn default_on(name: &str) -> bool {
    default_on_in(name, std::env::var_os(name).as_deref())
}

/// Read a default-on switch from a value already read, as [`default_on`] does.
pub fn default_on_in(name: &str, value: Option<&OsStr>) -> bool {
    match value {
        None => true,
        Some(_) => value_on(name, value),
    }
}

/// Read a switch from a value already read, as [`on`] does; `name` is only
/// for the warning.
fn value_on(name: &str, value: Option<&OsStr>) -> bool {
    match said(value) {
        Said::Unset | Said::Off => false,
        Said::On => true,
        Said::Unknown(value) => {
            tracing::warn!("{name}: {value:?} is not a switch word, read as on; use 1 or 0");
            true
        }
    }
}

/// Read the word variable `name` from the environment: the one of `words`
/// it is set to, `None` when unset or empty, and `None` with a warning for
/// any other value (the caller decides what `None` means). Each call reads the variable again and warns again, so
/// a caller that needs a fixed answer caches it.
pub fn word<'a>(name: &str, words: &[&'a str]) -> Option<&'a str> {
    word_in(name, std::env::var_os(name).as_deref(), words)
}

/// Read a word variable from a value already read, as [`word`] does; `name`
/// is only for the warning. For a reader that keeps its own value parser.
pub fn word_in<'a>(name: &str, value: Option<&OsStr>, words: &[&'a str]) -> Option<&'a str> {
    let raw = value?;
    let lossy = raw.to_string_lossy();
    let said = lossy.trim();
    if said.is_empty() {
        return None;
    }
    let found = words.iter().copied().find(|w| w.eq_ignore_ascii_case(said));
    if found.is_none() {
        let list = words.join(", ");
        tracing::warn!("{name}: {raw:?} is none of {list}; ignored");
    }
    found
}

/// What a switch's raw value says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said<'a> {
    Unset,
    Off,
    On,
    Unknown(&'a OsStr),
}

/// Classify a switch's raw value (see the module docs).
fn said(value: Option<&OsStr>) -> Said<'_> {
    let Some(value) = value else {
        return Said::Unset;
    };
    match value.to_string_lossy().trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Said::On,
        "" | "0" | "off" | "false" | "no" => Said::Off,
        _ => Said::Unknown(value),
    }
}

#[cfg(test)]
mod tests {
    use super::{Said, default_on_in, said, value_on, word_in};
    use std::ffi::OsStr;

    fn said_str(value: &str) -> Said<'_> {
        said(Some(OsStr::new(value)))
    }

    #[test]
    fn what_is_asked_for_together_is_off_until_somebody_does() {
        use super::{LESS, LESS_WORK, less_work, on};
        assert!(LESS.iter().enumerate().all(|(n, name)| name.contains("_NATIVE_") && !LESS[..n].contains(name)));
        assert!(!less_work("XIAOHU_NATIVE_PC_OWN_CORE") && !less_work(LESS_WORK), "none of them");
        for name in LESS {
            if [LESS_WORK, name].iter().all(|n| std::env::var_os(n).is_none()) {
                assert!(!on(name), "{name}");
            }
        }
    }

    #[test]
    fn unset_is_unset() {
        assert_eq!(said(None), Said::Unset);
    }

    #[test]
    fn off_words() {
        for value in [
            "0", "", "off", "OFF", "false", "No", " 0", "0 ", "0\r", " off ",
        ] {
            assert_eq!(
                said_str(value),
                Said::Off,
                "{value:?} should be an off word"
            );
        }
    }

    #[test]
    fn on_words() {
        for value in ["1", "on", "yes", "TRUE", " 1 "] {
            assert_eq!(said_str(value), Said::On, "{value:?} should be an on word");
        }
    }

    #[test]
    fn other_values_are_unknown() {
        for value in ["2", "00", "offline", "disabled", "\"0\""] {
            assert_eq!(
                said_str(value),
                Said::Unknown(OsStr::new(value)),
                "{value:?} should not be a switch word"
            );
        }
    }

    #[test]
    fn on_reads_unset_and_off_words_as_off_and_anything_else_as_on() {
        let on = |value: Option<&str>| value_on("XIAOHU_NATIVE_TEST", value.map(OsStr::new));
        assert!(!on(None), "unset");
        assert!(!on(Some("0")), "\"0\", the documented off");
        assert!(!on(Some("")), "empty");
        assert!(on(Some("1")), "\"1\"");
        assert!(on(Some("garbage")), "an unknown word reads as on");
    }

    #[test]
    fn default_on_is_on_until_turned_off() {
        let on = |value: Option<&str>| default_on_in("XIAOHU_NATIVE_TEST", value.map(OsStr::new));
        assert!(on(None), "unset defaults to on");
        assert!(on(Some("1")), "\"1\"");
        assert!(on(Some("on")), "\"on\"");
        assert!(on(Some("garbage")), "an unknown word reads as on");
        for off in ["0", "", "off", "false", "no", " 0 "] {
            assert!(!on(Some(off)), "{off:?} should turn a default-on switch off");
        }
    }

    const WORDS: &[&str] = &["fast", "title", "free"];

    fn word_str(value: &str) -> Option<&'static str> {
        word_in("XIAOHU_NATIVE_TEST", Some(OsStr::new(value)), WORDS)
    }

    #[test]
    fn word_unset_and_empty_are_none() {
        assert_eq!(word_in("XIAOHU_NATIVE_TEST", None, WORDS), None, "unset");
        for value in ["", " ", "\r\n"] {
            assert_eq!(word_str(value), None, "{value:?} reads as unset");
        }
    }

    #[test]
    fn word_finds_each_listed_word_whatever_its_case_and_padding() {
        for (value, word) in [
            ("fast", "fast"),
            ("title", "title"),
            ("free", "free"),
            ("FREE", "free"),
            ("FAST", "fast"),
            ("Title", "title"),
            (" free ", "free"),
            ("free\r", "free"),
        ] {
            assert_eq!(word_str(value), Some(word), "{value:?} should be {word:?}");
        }
    }

    #[test]
    fn word_reads_other_values_as_unset() {
        // `fre` and `freely` are near the word `free`; `1` is a switch word,
        // not one of these.
        for value in ["fre", "freely", "fast title", "\"free\"", "1", "0"] {
            assert_eq!(word_str(value), None, "{value:?} should not be a word");
        }
    }

    #[cfg(unix)]
    #[test]
    fn word_reads_a_value_that_is_not_utf8_as_unset() {
        use std::os::unix::ffi::OsStrExt;
        let value = OsStr::from_bytes(b"fre\xffe");
        assert_eq!(word_in("XIAOHU_NATIVE_TEST", Some(value), WORDS), None);
    }

    #[cfg(windows)]
    #[test]
    fn word_reads_a_value_that_is_not_utf16_text_as_unset() {
        use std::os::windows::ffi::OsStringExt;
        // `free` with a lone surrogate in it.
        let value = std::ffi::OsString::from_wide(&[0x66, 0x72, 0xD800, 0x65, 0x65]);
        assert_eq!(word_in("XIAOHU_NATIVE_TEST", Some(&value), WORDS), None);
    }

    #[test]
    fn word_with_no_words_reads_everything_as_unset() {
        assert_eq!(word_in("XIAOHU_NATIVE_TEST", Some(OsStr::new("fast")), &[]), None);
    }
}
