//! The usual keys lie where they do on a US keyboard, whatever the layout prints on them: Z/Q/S/D to walk on AZERTY, and the key left of X on
//! QWERTZ. (As Classic's `gameinput/key_places.rs`.)
//!
//! The usual files name their letters as a US keyboard has them, and Windows reports the letter the layout prints. A file that holds the usual
//! letters says so with a line of its own, `letters = place`, and only its letters are turned into the ones at the same places ([`here`]). A file
//! without the line means its letters as they are written. The first key the player sets in the menu writes the letters out ([`written_out`]).
//!
//! Only for a layout that has the same letters in another order. On one that moves other keys among them (Dvorak) the letters stay as they are
//! written.

use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, MAPVK_VSC_TO_VK, MapVirtualKeyExW};
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
use xiaohu_native_core::pad::{LETTER_POSITIONS, letter_in_layout};

/// The line in a file of keys, and what it says.
pub(crate) const KEY: &str = "Letters";
pub(crate) const PLACE: &str = "place";
const WRITTEN: &str = "written";

/// `XIAOHU_NATIVE_KEY_PLACES`, on by itself.
fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = std::env::var("XIAOHU_NATIVE_KEY_PLACES").unwrap_or_default();
        !matches!(asked.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
    })
}

/// For each letter of the US layout, the one at its place.
type Letters = [u8; 26];

const US: Letters = *b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// The letters of the layout in use, as last looked up.
static LETTERS: Mutex<Letters> = Mutex::new(US);

#[cfg(not(test))]
fn letters() -> Letters {
    *LETTERS.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
fn letters() -> Letters {
    tests::LETTERS.get()
}

fn turned(letters: &Letters, vk: u8) -> u8 {
    match vk {
        b'A'..=b'Z' => letters[usize::from(vk - b'A')],
        _ => vk,
    }
}

/// The key at the place where a US keyboard has `vk`.
pub(crate) fn here(vk: u8) -> u8 {
    turned(&letters(), vk)
}

/// What a file's line about its letters says, if it has one.
pub(crate) fn said(text: &str) -> Option<&str> {
    text.trim_start_matches('\u{FEFF}').lines().find_map(|line| {
        let (name, what) = line.split('#').next()?.split_once('=')?;
        name.trim().eq_ignore_ascii_case(KEY).then(|| what.trim())
    })
}

/// Whether a file's letters are places.
pub(crate) fn marked(text: &str) -> bool {
    said(text).is_some_and(|what| what.eq_ignore_ascii_case(PLACE))
}

/// A `bindings.ini` with the letters this keyboard has at their places, if its letters are places.
pub(crate) fn read(text: &str) -> Cow<'_, str> {
    if on() && marked(text) { Cow::Owned(with_letters(text, here)) } else { Cow::Borrowed(text) }
}

/// The same for a file that the player gives a key of their own: from now on its letters are meant as they are written.
pub(crate) fn written_out(text: &str) -> Cow<'_, str> {
    if on() && marked(text) { Cow::Owned(mark(&with_letters(text, here), false)) } else { Cow::Borrowed(text) }
}

/// `text` with the line that says what its letters are: places, or as they are written.
pub(crate) fn mark(text: &str, places: bool) -> String {
    let what = if places { PLACE } else { WRITTEN };
    if said(text).is_some_and(|says| says.eq_ignore_ascii_case(what)) {
        return text.to_owned();
    }
    crate::mnk::upsert_ini_key(text, KEY, &[], what)
}

/// Every key of a line `name = key, key` that is a letter, turned. Everything else stays as it is, to the last blank.
fn with_letters(text: &str, turn: impl Fn(u8) -> u8) -> String {
    let one = |word: &str| match word.trim().as_bytes() {
        [letter] if letter.is_ascii_alphabetic() => {
            let to = char::from(turn(letter.to_ascii_uppercase()));
            word.chars().map(|c| if c.is_ascii_alphabetic() { to } else { c }).collect()
        }
        _ => word.to_owned(),
    };
    text.split_inclusive('\n')
        .map(|line| {
            let (says, note) = line.split_at(line.find('#').unwrap_or(line.len()));
            let Some((name, keys)) = says.split_once('=') else { return line.to_owned() };
            format!("{name}={}{note}", keys.split(',').map(one).collect::<Vec<String>>().join(","))
        })
        .collect()
}

/// The letters of a layout (its scan code to virtual key), if it has the usual letters in another order; else those of the US layout.
fn of_layout(scan_to_vk: impl Fn(u32) -> u32) -> Letters {
    let mut letters = US;
    let (mut ours, mut theirs) = (0u32, 0u32);
    for (_, letter) in LETTER_POSITIONS {
        let at_its_place = letter_in_layout(letter, &scan_to_vk);
        letters[usize::from(letter - b'A')] = at_its_place;
        ours |= 1 << (letter - b'A');
        theirs |= 1 << (at_its_place - b'A');
    }
    if ours == theirs { letters } else { US }
}

/// Looks the layout up: that of the game's window, since each thread has its own and only the one of the window in front follows the player's
/// switching. Without a window it is this thread's, which is what the player has as a rule.
fn look_up(window: Option<HWND>) -> Letters {
    // SAFETY: plain queries; thread 0 is this one.
    let layout = unsafe { GetKeyboardLayout(window.map_or(0, |window| GetWindowThreadProcessId(window, std::ptr::null_mut()))) };
    // SAFETY: a plain query of a layout the system gave.
    of_layout(|scan| unsafe { MapVirtualKeyExW(scan, MAPVK_VSC_TO_VK, layout) })
}

/// Takes the letters over; whether they are others than before.
fn take(new: Letters) -> bool {
    {
        let mut last = LETTERS.lock().unwrap_or_else(PoisonError::into_inner);
        if *last == new {
            return false;
        }
        *last = new;
    }
    crate::truekeys::set_letters(&new);
    let moved: Vec<String> = US.iter().zip(&new).filter(|(us, here)| us != here).map(|(&us, &here)| format!("{} is {}", char::from(us), char::from(here))).collect();
    let moved = if moved.is_empty() { "as on a US one".to_owned() } else { moved.join(", ") };
    tracing::info!("input: the usual keys are read by their place on this keyboard ({moved})");
    true
}

/// Before any file of keys is read.
pub(crate) fn begin() {
    if on() {
        take(look_up(crate::keys::window()));
    } else {
        tracing::info!("input: letters are read as this keyboard prints them (XIAOHU_NATIVE_KEY_PLACES=0)");
    }
}

/// Once a frame, with the game's window if it is in front: twice a second it looks whether the player switched to another layout.
pub(crate) fn frame(window: Option<HWND>) {
    static LOOKED: Mutex<Option<Instant>> = Mutex::new(None);
    /// `bindings.ini` is still to be read anew.
    static LATE: AtomicBool = AtomicBool::new(false);
    let Some(window) = window.filter(|_| on()) else { return };
    {
        let mut looked = LOOKED.lock().unwrap_or_else(PoisonError::into_inner);
        if looked.is_some_and(|at| at.elapsed() < Duration::from_millis(500)) {
            return;
        }
        *looked = Some(Instant::now());
    }
    let other = take(look_up(Some(window)));
    if other || LATE.load(Relaxed) {
        LATE.store(!crate::mnk::letters_changed(), Relaxed);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::Cell;

    use super::*;

    thread_local! {
        /// The layout's letters on this thread.
        pub(crate) static LETTERS: Cell<Letters> = const { Cell::new(US) };
    }

    /// A layout that differs from the US one in these places only.
    fn with(moved: &'static [(u32, u8)]) -> impl Fn(u32) -> u32 {
        move |scan| moved.iter().chain(&LETTER_POSITIONS).find(|(at, _)| *at == scan).map_or(0, |&(_, vk)| u32::from(vk))
    }

    pub(crate) fn azerty() -> Letters {
        of_layout(with(&[(0x10, b'A'), (0x11, b'Z'), (0x1E, b'Q'), (0x2C, b'W')]))
    }

    pub(crate) fn qwertz() -> Letters {
        of_layout(with(&[(0x15, b'Z'), (0x2C, b'Y')]))
    }

    #[test]
    fn a_layout_that_swaps_the_letters_gives_the_ones_at_the_same_places() {
        assert_eq!(b"WASDQZXCEFRM".map(|vk| turned(&azerty(), vk)), *b"ZQSDAWXCEFRM");
        assert_eq!(b"WASDQZXCEFRY".map(|vk| turned(&qwertz(), vk)), *b"WASDQYXCEFRZ");
        // Keys that are no letters stay.
        assert_eq!([0x01, 0x20, 0xBA, b'1'].map(|vk| turned(&azerty(), vk)), [0x01, 0x20, 0xBA, b'1']);
    }

    #[test]
    fn a_us_layout_and_one_that_moves_other_keys_change_nothing() {
        assert_eq!(of_layout(with(&[])), US);
        // Dvorak: punctuation where Q and W are, P where R is.
        assert_eq!(of_layout(with(&[(0x10, 0xDE), (0x11, 0xBC), (0x13, b'P'), (0x1F, b'O')])), US);
        // A layout that names nothing.
        assert_eq!(of_layout(|_| 0), US);
    }

    #[test]
    fn only_a_file_that_says_so_has_its_letters_turned() {
        let usual = "Letters = place\r\nMoveUp = W\r\nA = Shift, a # Q\r\nPrompts = auto\r\nX = Space,Q\r\n";
        LETTERS.set(azerty());
        assert_eq!(read(usual), "Letters = place\r\nMoveUp = Z\r\nA = Shift, Q # Q\r\nPrompts = auto\r\nX = Space,A\r\n");
        let own = usual.replace("place", "written");
        assert_eq!(read(&own), own);
        assert_eq!(read("MoveUp = W\n"), "MoveUp = W\n");
        // Written out it is the player's, with the same keys, on any layout.
        let out = written_out(usual).into_owned();
        assert_eq!(out, "Letters = written\r\nMoveUp = Z\r\nA = Shift, Q # Q\r\nPrompts = auto\r\nX = Space,A\r\n");
        LETTERS.set(qwertz());
        assert_eq!(read(&out), out);
        assert_eq!(written_out(&out), out);
        LETTERS.set(US);
        assert_eq!(read(usual), usual.replace("Shift, a", "Shift, A"));
    }
}
