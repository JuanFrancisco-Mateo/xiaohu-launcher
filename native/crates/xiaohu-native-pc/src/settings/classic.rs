//! What a player set in Classic, under everything they set here ([`xiaohu_native_core::classic`], which reads Classic's files and has the table).
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use xiaohu_native_core::classic::{self, BY_RAYS, BY_SAVES};
use xiaohu_native_game::settings::{Ours, Setting, Target, size, size_of};

/// Reads Classic's files, says in the log what came of them, and sets the variables among it that nobody set outside. Once, before anything asks for a
/// setting, on the program's first thread.
pub fn begin() {
    let carried = classic::begin();
    for line in carried.says() {
        tracing::info!("{line}");
    }
    for (name, value) in carried.variables() {
        if std::env::var_os(name).is_some_and(|is| !is.is_empty()) {
            continue;
        }
        // SAFETY: Windows has a lock of its own for these.
        unsafe { std::env::set_var(name, value) };
        // (When the game starts itself anew it asks Classic again.)
        crate::panels::set_by_menu(name.to_owned().leak());
    }
}

/// What the words of the table that depend on this PC are here.
pub(super) struct Here<'a> {
    /// The graphics cards by name, as the option for one counts them.
    pub(super) cards: &'a dyn Fn() -> Vec<String>,
    pub(super) saves: &'a dyn Fn() -> bool,
}

/// The value `word` has for an option (nothing: it has none, and the option is as it is by itself).
pub(super) fn value(of: &Setting, word: &str, here: &Here) -> Option<f64> {
    let named = |word: &str| super::choice(of, word).map_or_else(|| super::meant(of, word), |pick| pick.map(|i| of.choices[i].value));
    match (word, of.target) {
        (BY_SAVES, _) => named(if (here.saves)() { "on" } else { "off" }),
        // (That is known once the card is: `rays`.)
        (BY_RAYS, _) => None,
        // (Classic asks for a card by a part of its name.)
        (_, Target::Ours(Ours::Adapter)) => {
            let place = classic::card_place(&(here.cards)(), word);
            if place.is_none() {
                tracing::warn!("settings: Classic draws with a card named {word}, which this PC does not have: Windows' choice draws");
            }
            place.map(|i| (i + 1) as f64)
        }
        _ => named(word),
    }
}

/// Whether a card with so many bytes of its own is too small for the larger console's settings, a picture beyond 1920x1080 and generated pictures besides:
/// one of 8 GB or less. (0: nobody knows.)
pub(crate) fn is_small(memory: u64) -> bool {
    const MOST: u64 = (8 * 1024 + 512) << 20;
    (1..=MOST).contains(&memory)
}

/// The card that draws, of those a player can choose. `chosen`: its number.
pub(super) fn drawing(chosen: Option<f64>, cards: &[(String, u64)]) -> Option<&(String, u64)> {
    let place = chosen.map_or(0, |n| (n as usize).saturating_sub(1));
    cards.get(place).or(cards.first())
}

/// Ray tracing where nobody chose: on with an RTX 50, as in Classic, off with every other card, and off as well where its memory is less than 12 GB. (What
/// rays find lies beside everything else here: one with 8 GB was full with them, and lost the device.) With whether that is why.
pub(super) fn rays(card: Option<&(String, u64)>) -> (f64, bool) {
    /// (A card "of 12 GB" says a little less.)
    const LEAST: u64 = 11 << 30;
    let Some((name, memory)) = card else { return (0.0, false) };
    match (is_rtx_50(name), *memory == 0 || *memory >= LEAST) {
        (true, true) => (1.0, false),
        (true, false) => (0.0, true),
        (false, _) => (0.0, false),
    }
}

/// What an option is on a small card in the place of what the launcher's mode has; nothing: the mode's stays.
pub(super) fn instead(key: &str, by_mode: f64) -> Option<f64> {
    let (width, height) = size_of(by_mode);
    match key {
        "frame_generation" if by_mode > 0.0 => Some(0.0),
        "resolution" if u64::from(width) * u64::from(height) > 1920 * 1080 => Some(size(1920, 1080)),
        _ => None,
    }
}

/// What the card's own limit changed, for the player ([`crate::advice`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Held {
    Console,
    Resolution,
    FrameGeneration,
    Rays,
}

static HELD: Mutex<BTreeSet<Held>> = Mutex::new(BTreeSet::new());

pub(super) fn holds(what: Held) {
    HELD.lock().unwrap_or_else(PoisonError::into_inner).insert(what);
}

pub(crate) fn held() -> Vec<Held> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner).iter().copied().collect()
}

/// The console a small card has in the place of the mode's; nothing: as it is. `memory` of the card that will draw.
pub(crate) fn console_instead(by_mode: &str, memory: u64) -> Option<&'static str> {
    (is_small(memory) && by_mode.eq_ignore_ascii_case("series-x")).then(|| {
        holds(Held::Console);
        "series-s"
    })
}

/// By its name (Classic's `hwrt_policy.rs`).
fn is_rtx_50(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    let older = ["QUADRO", "RTX 5000"].iter().any(|word| name.contains(word)) || name.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| word == "ADA");
    name.contains("BLACKWELL") || (name.contains("RTX 50") && !older)
}

/// Whether there is a save beside these settings: of the first player, or of another profile.
pub(super) fn a_save_is_there(settings: &Path) -> bool {
    fn a_file_is_in(folder: &Path, deep: u32) -> bool {
        let Ok(all) = std::fs::read_dir(folder) else { return false };
        all.flatten().any(|entry| match entry.file_type() {
            Ok(kind) if kind.is_file() => true,
            Ok(kind) if kind.is_dir() && deep > 0 => a_file_is_in(&entry.path(), deep - 1),
            _ => false,
        })
    }
    const DEEP: u32 = 6;
    let Some(folder) = settings.parent() else { return false };
    let others = std::fs::read_dir(folder.join("profiles")).into_iter().flatten().flatten().map(|profile| profile.path().join("saves"));
    std::iter::once(folder.join("saves")).chain(others).any(|saves| a_file_is_in(&saves, DEEP))
}

#[cfg(test)]
mod tests {
    use xiaohu_native_core::classic::{Means, To, table, words};
    use xiaohu_native_game::settings::SETTINGS;

    use super::*;

    const HERE: Here = Here { cards: &|| vec!["NVIDIA GeForce RTX 4070".into(), "AMD Radeon RX 9060 XT".into()], saves: &|| true };

    fn setting(key: &str) -> &'static Setting {
        SETTINGS.iter().find(|s| s.key == key).unwrap_or_else(|| panic!("there is no option {key}"))
    }

    /// Through every row of the table: its place here exists, and each of its words is a value there.
    #[test]
    fn every_word_of_classics_is_a_value_here() {
        let mut of_settings = 0;
        for row in table() {
            for (&(to, name), values) in row.places.iter().zip(&row.values) {
                let native: Vec<_> = words(values).into_iter().filter_map(|(word, is)| if let Means::Word(is) = is { Some((word, is)) } else { None }).collect();
                match to {
                    To::Set => {
                        let of = setting(name);
                        for (word, is) in &native {
                            assert!(value(of, is, &HERE).is_some(), "{}: {word} is {is}, which {name} does not have", row.id);
                        }
                        of_settings += 1;
                    }
                    To::Menu => {
                        for (word, is) in &native {
                            assert!(crate::panels::menu_has(name, is), "{}: {word} is {is}, which the menu's {name} does not have", row.id);
                        }
                    }
                    To::Pad => {
                        for (word, is) in &native {
                            assert!(xiaohu_native_input::pad_bindings::entry_ok(name, is), "{}: {word} is {is}", row.id);
                        }
                        assert!(xiaohu_native_input::pad_bindings::entry_ok(name, "pad:b"), "{name}");
                    }
                    To::Keys => assert!(crate::panels::menu_has(name, "50"), "{}: {name}", row.id),
                    To::Var => assert!(name.starts_with("XIAOHU_NATIVE_"), "{name}"),
                }
            }
        }
        assert!(of_settings > 110, "{of_settings}");
    }

    #[test]
    fn numbers_between_the_menus_steps_count_too() {
        for (key, word, want) in [
            ("frame_rate", "90", 90.0),
            ("frame_rate", "unlimited", 1000.0),
            ("draw_distance", "110%", 1.1),
            ("draw_distance", "0.85", 0.85),
            ("upscaler_mode", "0.75", 0.75),
            ("upscaler_mode", "0.6667", 2.0 / 3.0),
            ("upscaler_sharpening", "0.25", 0.25),
            ("exposure", "-0.3", -0.3),
            ("dlss_preset", "e", 5.0),
            ("resolution", "3840x1080", size(3840, 1080)),
            ("resolution", "1280x960", size(1280, 960)),
            ("adapter", "radeon", 2.0),
            ("adapter", "#1", 1.0),
            ("skip_intro", BY_SAVES, 1.0),
        ] {
            assert_eq!(value(setting(key), word, &HERE), Some(want), "{key} = {word}");
        }
        for (key, word) in [("adapter", "Voodoo"), ("frame_rate", "fast"), ("hdr", "default"), ("ray_tracing", BY_RAYS), ("upscaler_mode", "0.1"), ("resolution", "9999x1")] {
            assert_eq!(value(setting(key), word, &HERE), None, "{key} = {word}");
        }
    }

    #[test]
    fn rays_are_on_by_themselves_with_a_large_rtx_50_alone() {
        let of = |name: &str, mib: u64| rays(Some(&(name.to_owned(), mib << 20)));
        for (name, mib) in [("NVIDIA GeForce RTX 5070 Ti", 16303), ("NVIDIA GeForce RTX 5070", 12227), ("NVIDIA RTX PRO 6000 Blackwell Workstation Edition", 97887), ("NVIDIA GeForce RTX 5080", 0)] {
            assert_eq!(of(name, mib), (1.0, false), "{name}");
        }
        for (name, mib) in [("NVIDIA GeForce RTX 5060", 8151), ("NVIDIA GeForce RTX 5060 Laptop GPU", 8151), ("NVIDIA GeForce RTX 5050 Laptop GPU", 6141)] {
            assert_eq!(of(name, mib), (0.0, true), "{name}");
        }
        for name in ["NVIDIA GeForce RTX 4070", "AMD Radeon RX 9070 XT", "AMD Radeon RX 5070", "Quadro RTX 5000", "NVIDIA RTX 5000 Ada Generation", "Intel(R) Arc(TM) B580 Graphics"] {
            assert_eq!([of(name, 16384), of(name, 6144)], [(0.0, false); 2], "{name}");
        }
        assert_eq!(rays(None), (0.0, false));
        let two = [("NVIDIA GeForce RTX 5080".to_owned(), 16 << 30), ("AMD Radeon 780M Graphics".to_owned(), 4 << 30)];
        assert_eq!([None, Some(1.0), Some(2.0), Some(7.0)].map(|chosen| rays(drawing(chosen, &two)).0), [1.0, 1.0, 0.0, 1.0]);
    }

    /// Cards as Windows says them, in MiB.
    #[test]
    fn a_small_cards_limit_goes_before_the_mode() {
        for (mib, small) in [(6141, true), (8188, true), (8151, true), (10053, false), (12282, false), (0, false)] {
            assert_eq!(is_small(mib << 20), small, "{mib}");
        }
        assert_eq!([0.0, 1.0, 3.0].map(|by_mode| instead("frame_generation", by_mode)), [None, Some(0.0), Some(0.0)]);
        let of = |w, h| instead("resolution", size(w, h)).map(size_of);
        assert_eq!([of(2560, 1440), of(3840, 2160), of(1920, 1080), of(1280, 720)], [Some((1920, 1080)), Some((1920, 1080)), None, None]);
        assert_eq!((instead("upscaler_mode", 0.58), instead("frame_rate", 1000.0)), (None, None));
        assert_eq!((console_instead("series-x", 8188 << 20), console_instead("series-s", 8188 << 20), console_instead("series-x", 12282 << 20)), (Some("series-s"), None, None));
    }

    #[test]
    fn a_save_is_a_file_somewhere_among_the_saves() {
        let folder = std::env::temp_dir().join(format!("xiaohu-native-a-save-{}", std::process::id()));
        let settings = folder.join("settings.ini");
        assert!(!a_save_is_there(&settings));
        let deep = folder.join("saves/0009000000000001/x/slot~1/v1");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir_all(folder.join("profiles/p2/saves/a")).unwrap();
        assert!(!a_save_is_there(&settings), "folders alone");
        std::fs::write(folder.join("profiles/p2/saves/a/0"), "x").unwrap();
        assert!(a_save_is_there(&settings));
        std::fs::remove_dir_all(folder.join("profiles")).unwrap();
        std::fs::write(deep.join("manifest"), "x").unwrap();
        assert!(a_save_is_there(&settings));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
