//! Panels of ours over the picture (`docs/PC_RENDER.md`, "Panels"): how the game runs (F3, F9: [`overlay`]) and the player's settings (F1, or F10).
//!
//! A thread of its own has them. The settings are Xiaohu Native's menu ([`f1`]). The thread hears the keys from the window, reads the pads, does what the
//! player wants, and paints a panel anew when something on it has changed. The renderer asks with every picture what lies over it: a look at one number as long as nothing does.
pub(crate) mod awards;
mod awards_glyphs;
pub(crate) mod brand;
pub(crate) mod building;
mod f1;
pub(crate) use f1::{benchmark_goes_on, extra_fps_notice, fg_memory_tip, keep_vise, memory_notice, mods_kept, refresh_fg_memory_tip, set_by_menu, set_by_rows, vise_is_said};
#[cfg(test)]
pub(crate) use f1::{ON_BY_THEMSELVES, menu_has, variable_of};
pub(crate) use f1::base::begin::nvidia_draws;
pub(crate) use f1::base::rig::{on_wine, windows_build};
pub(crate) use f1::menu_open;
mod figures;
mod limits;
mod load;
mod notice;
mod overlay;
/// Has the log say what the card itself does (`overlay/temps.rs`).
pub(crate) use overlay::temps::for_the_log as card_in_the_log;
pub(crate) mod trophy;
pub(crate) mod waiting;

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::*};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use xiaohu_native_input::{Asked, OwnKey, mnk, own_keys, pad};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VSC_TO_VK_EX, MapVirtualKeyW};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, HTCLIENT, IDC_ARROW, LoadCursorW, SetCursor, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_MOUSEWHEEL, WM_SETCURSOR, WM_SYSCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::{render, rows, screenshot, settings};
use crate::achievements::page::{self as awards_page, Go};
use figures::Figures;
use load::Load;
use notice::Notices;
pub(crate) use notice::{brief, lasting as lasting_notice, show as notice, strip};

/// A panel as it lies over a picture.
pub(crate) struct Pane {
    /// Its upper left corner in the picture.
    pub(crate) at: [u32; 2],
    pub(crate) size: [u32; 2],
    /// Row by row: blue in the lowest byte, green, red, and how much it covers. The colours are multiplied by that.
    pub(crate) texels: Vec<u32>,
}

/// The menu is open, or what closed it is still held.
static OPEN: AtomicBool = AtomicBool::new(false);
/// How much there is of the figures: none, how fast the game runs, all.
static FIGURES: AtomicU8 = AtomicU8::new(0);
/// The size of the pictures the panels lie over: width, height.
static PICTURE: AtomicU64 = AtomicU64::new(0);
/// Something lies over them.
static ANY: AtomicBool = AtomicBool::new(false);
static PANES: Mutex<Vec<Arc<Pane>>> = Mutex::new(Vec::new());
static THREAD: OnceLock<Sender<Event>> = OnceLock::new();
/// The thread ended, since its panels broke too often: nobody closes anything any more, so nothing counts as open.
static GONE: AtomicBool = AtomicBool::new(false);
/// Whether the menu is open is there once in a program: the tests that open it, or say that it is closed, take turns.
#[cfg(test)]
static ALONE: Mutex<()> = Mutex::new(());
/// Whoever reads the panels' words in a test has this for reading, and the test that changes their language for writing.
#[cfg(test)]
pub(crate) static WORDS: std::sync::RwLock<()> = std::sync::RwLock::new(());

/// What the thread hears of.
enum Event {
    /// The menu was opened or closed, there are more or fewer figures, or the picture has another size.
    Changed,
    /// A key went down or up.
    Key { vk: u8, down: bool },
    /// The player's input method has finished these words.
    Text(String),
    /// A pad asks for the menu, or to have it closed.
    Menu,
    /// The window is no longer in front: no key is held any more as far as it hears.
    Away,
    /// The achievements' page is to be looked at again.
    Page,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

fn tell(event: Event) {
    if let Some(thread) = THREAD.get() {
        let _ = thread.send(event);
    }
}

/// Something that a panel shows was turned on or off elsewhere.
pub(crate) fn changed() {
    tell(Event::Changed);
}

/// Begins the thread that has the panels. Without it there are none, and the game runs as well.
pub fn install() {
    let (say, heard) = channel();
    match std::thread::Builder::new().name("pc-panels".into()).spawn(move || Panels::default().run(&heard)) {
        Ok(_) => _ = THREAD.set(say),
        Err(e) => tracing::warn!("panels: there are none: {e}"),
    }
    let begins = std::env::var("XIAOHU_NATIVE_PERF_OVERLAY").unwrap_or_default();
    let figures = match begins.trim().to_ascii_lowercase().as_str() {
        "" | "0" | "off" => 0,
        "mini" | "small" | "simple" => 1,
        _ => 2,
    };
    FIGURES.store(figures, Relaxed);
    if figures > 0 || rows::limits() || rows::fps_line() || notice::waits() {
        tell(Event::Changed);
    }
}

/// What this PC is, in a line for the log.
pub(crate) fn pc() -> String {
    let mut memory = windows_sys::Win32::System::SystemInformation::MEMORYSTATUSEX { dwLength: 64, ..Default::default() };
    // SAFETY: a structure of the size it says.
    unsafe { windows_sys::Win32::System::SystemInformation::GlobalMemoryStatusEx(&mut memory) };
    let gib = |bytes: u64| bytes as f64 / f64::from(1 << 30);
    let windows = f1::base::rig::windows_build().map_or("?".into(), |build| build.to_string());
    let (all, free, kept) = (gib(memory.ullTotalPhys), gib(memory.ullAvailPhys), gib(memory.ullTotalPageFile));
    format!("{}; {all:.1} GiB of memory, {free:.1} free, {kept:.1} with the page file; Windows build {windows}", overlay::pc())
}

/// The menu or the achievements' page is open: pads, keys and the mouse are its own.
pub fn open() -> bool {
    (OPEN.load(Relaxed) || awards_page::is_open()) && !GONE.load(Relaxed)
}

/// Whether there is anybody to paint panels and to close them again.
pub(crate) fn there_are_any() -> bool {
    THREAD.get().is_some() && !GONE.load(Relaxed)
}

/// Opens the menu.
pub(crate) fn open_menu() {
    if there_are_any() {
        // (The thread opens it, as for the pad's combination.)
        if !OPEN.load(Relaxed) {
            tell(Event::Menu);
        }
    }
}

/// The same, with closing the game chosen.
pub(crate) fn open_menu_to_quit() {
    if there_are_any() && !OPEN.load(Relaxed) {
        f1::asks_to_quit();
        tell(Event::Menu);
    }
}

/// The achievements' page was opened, or shows something else.
pub(crate) fn page_changed() {
    tell(Event::Page);
}

fn more_figures() {
    FIGURES.store((FIGURES.load(Relaxed) + 1) % 3, Relaxed);
    tell(Event::Changed);
}

/// Does what the player asked with a pad.
pub(crate) fn asked(what: Asked) {
    // (Photo Mode has the pads: nothing opens over it, the view stays, and a picture asked for there is one without our panels.)
    if crate::scene::photo::active() {
        if matches!(what, Asked::Screenshot) {
            screenshot::take_bare();
        }
        return;
    }
    match what {
        // (Without the thread nobody would close it again.)
        Asked::Menu if THREAD.get().is_some() => tell(Event::Menu),
        Asked::Figures => more_figures(),
        Asked::FirstPerson => settings::change_first_person(),
        Asked::Screenshot => screenshot::take(),
        Asked::Menu => tracing::warn!("panels: {what:?} was asked for, which is not here"),
    }
}

/// What lies over a picture of this size.
pub(crate) fn over(size: [u32; 2]) -> Vec<Arc<Pane>> {
    let picture = u64::from(size[0]) << 32 | u64::from(size[1]);
    if PICTURE.load(Relaxed) != picture {
        PICTURE.store(picture, Relaxed);
        tell(Event::Changed);
    }
    if ANY.load(Acquire) { lock(&PANES).clone() } else { Vec::new() }
}

/// Has our texts in the player's language, for a question that comes before the menu is there.
pub(crate) fn speaks(settings: &std::path::Path) {
    f1::speaks(settings);
}

/// Before the settings in this file are read: what the menu keeps that counts for them.
pub fn before_settings(settings: &std::path::Path) {
    f1::before_settings(settings);
}

/// The same for the process that only compiles, which reads no more of them.
pub(crate) fn before_compiling(settings: &std::path::Path) {
    f1::before_compiling(settings);
}

/// Whether "60 fps" counts in this run.
pub(crate) fn sixty_runs() -> bool {
    f1::base::begin::sixty_runs()
}

/// The menu reads what the player chose in it. (`settings`: the file they are in, which has been read.)
pub fn load(settings: std::path::PathBuf) {
    f1::load(settings);
}

/// The key that opens the menu beside F1 and F10, which always do, so that nobody is locked out; nought: none.
static MENU_KEY: AtomicU8 = AtomicU8::new(0);

/// The player chose that key. The game hears nothing of it any more.
pub(crate) fn set_menu_key(vk: u8) {
    MENU_KEY.store(vk, Relaxed);
    xiaohu_native_input::keep_key_back(vk);
}

fn is_menu_key(vk: usize) -> bool {
    matches!(MENU_KEY.load(Relaxed), key if key != 0 && usize::from(key) == vk)
}

/// Whether the key of a message toggles first-person view: F7 (when `view_key` allows it), or whatever key the player bound to `ToggleFirstPerson`.
pub(crate) fn is_first_person_key(wparam: usize, lparam: isize) -> bool {
    (wparam != 0x76 || crate::settings::f7_counts()) && mnk::is_own_key(mnk::Own::FirstPerson, which(wparam, lparam))
}

/// Alt+F4: it closes the game whatever is open. (Windows makes that wish of the key, so the message has to come to it.)
fn closes(message: u32, wparam: usize, lparam: isize) -> bool {
    const F4: usize = 0x73;
    const ALT: isize = 1 << 29;
    message == WM_SYSKEYDOWN && wparam == F4 && lparam & ALT != 0
}

/// `XIAOHU_NATIVE_REBIND_PANEL_KEYS=1` reads `show_menu`/`show_limits`/`show_stats`/`show_fps`/`show_panels` from `controls.ini` (OFF by default).
/// Panel hotkey rebinding (sher1y, GPL-3.0).
fn rebind_panel_keys() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_REBIND_PANEL_KEYS"))
}

fn active_own_keys(which: OwnKey) -> Vec<u8> {
    if rebind_panel_keys() { own_keys(which) } else { which.usual().to_vec() }
}

/// The keys that open the menu now: those of `controls.ini`, or F10 when no key at all is set (so the menu cannot be lost).
fn menu_keys() -> Vec<u8> {
    menu_keys_for(active_own_keys(OwnKey::Menu))
}

fn menu_keys_for(mut keys: Vec<u8>) -> Vec<u8> {
    if keys.is_empty() {
        keys.push(0x79);
    }
    keys
}

/// Which of the panel hotkeys besides the menu `key` is, with the bindings the caller gives.
fn own_key(key: usize, keys: impl Fn(OwnKey) -> Vec<u8>) -> Option<OwnKey> {
    [OwnKey::Limits, OwnKey::Stats, OwnKey::Fps, OwnKey::Panels]
        .into_iter()
        .find(|&which| keys(which).iter().any(|&vk| usize::from(vk) == key))
}

/// Whether `vk` is a key that types in a text box: space, letters, digits, the number pad's and punctuation keys.
fn typing_key(vk: u8) -> bool {
    matches!(vk, 0x20 | 0x30..=0x39 | 0x41..=0x5A | 0x60..=0x6F | 0xBA..=0xC0 | 0xDB..=0xDF | 0xE2)
}

fn own_key_for(key: usize, keys: impl Fn(OwnKey) -> Vec<u8>, typing: bool) -> Option<OwnKey> {
    if typing && u8::try_from(key).is_ok_and(typing_key) { None } else { own_key(key, keys) }
}

fn keys_for_menu(keys: &[u8], typing: bool) -> Vec<u8> {
    if !typing { return keys.to_vec(); }
    keys.iter().copied().filter(|&vk| !typing_key(vk)).collect()
}

/// A message for the game's window. True: it was for a panel, and Windows has nothing more to do with it.
pub(crate) fn message(message: u32, wparam: usize, lparam: isize) -> bool {
    const STILL_DOWN: isize = 1 << 30;
    const IN_THE_MAKING: usize = 0xE5;
    if THREAD.get().is_none() || closes(message, wparam, lparam) {
        return false;
    }
    // (The input method has the key: what comes of it is [`typed`]. When it goes up it is an ordinary one.)
    if message == WM_KEYDOWN && wparam == IN_THE_MAKING {
        return open();
    }
    let again = lparam & STILL_DOWN != 0;
    let key = |down| tell(Event::Key { vk: which(wparam, lparam), down });
    // (While the menu waits for a key, any may be it.)
    let ours = !mnk::capturing_rebind();
    let key_message = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP);
    // (Not asked without the switch: this is the game's window's thread, and whoever paints the menu holds what the answer lies behind.)
    let typing = key_message && rebind_panel_keys() && open() && f1::takes_text();
    let menu = if key_message { menu_keys() } else { Vec::new() };
    let is_menu = |k: usize| menu.iter().any(|&vk| usize::from(vk) == k) || is_menu_key(k);
    let own = if key_message { own_key_for(wparam, active_own_keys, typing) } else { None };
    let own = own.filter(|&k| !(k == OwnKey::Stats && mnk::control_on(which(wparam, lparam))));
    match message {
        WM_KEYDOWN | WM_SYSKEYDOWN if ours && own == Some(OwnKey::Limits) => {
            if !again {
                rows::turn_limits();
            }
            true
        }
        // (With Alt it closes the window, which is Windows' affair.)
        WM_KEYDOWN if ours && own == Some(OwnKey::Fps) => {
            if !again {
                rows::turn_fps_line();
            }
            true
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if ours && own == Some(OwnKey::Panels) => {
            if !again {
                more_figures();
            }
            true
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if ours && own == Some(OwnKey::Stats) => {
            if !again {
                FIGURES.store(overlay::shown_or_not(FIGURES.load(Relaxed)), Relaxed);
                tell(Event::Changed);
            }
            true
        }
        // (Photo Mode, `scene/photo.rs`: its key opens and closes it; while it is open every other key is its own, and none the game's.)
        WM_KEYDOWN | WM_SYSKEYDOWN if ours && !open() && !is_menu(wparam) && crate::scene::photo::is_key(wparam, lparam & (1 << 24) != 0) => {
            if !again {
                crate::scene::photo::asked(false);
            }
            true
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if crate::scene::photo::active() => {
            if !again {
                crate::scene::photo::key_down(which(wparam, lparam));
            }
            true
        }
        WM_KEYUP | WM_SYSKEYUP | WM_CHAR | WM_SYSCHAR if crate::scene::photo::active() => true,
        WM_KEYUP | WM_SYSKEYUP if !open() && !is_menu(wparam) && crate::scene::photo::is_key(wparam, lparam & (1 << 24) != 0) => true,
        WM_KEYDOWN | WM_SYSKEYDOWN if ours && screenshot::is_key(wparam) => {
            if !again {
                screenshot::take();
            }
            true
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if open() || is_menu(wparam) => {
            if !again {
                key(true);
            }
            true
        }
        WM_KEYUP if own == Some(OwnKey::Fps) => {
            key(false);
            true
        }
        WM_KEYUP | WM_SYSKEYUP if open() || is_menu(wparam) || matches!(own, Some(OwnKey::Limits | OwnKey::Stats | OwnKey::Panels)) => {
            key(false);
            true
        }
        WM_CHAR | WM_SYSCHAR => open(),
        // (The game has its cursor hidden. The low half says what part of the window the mouse is over.)
        WM_SETCURSOR if open() && lparam as u16 == HTCLIENT as u16 => {
            // SAFETY: Windows' own arrow, on the window's thread.
            unsafe { SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_ARROW)) };
            true
        }
        WM_KILLFOCUS => {
            crate::scene::photo::lost_focus();
            tell(Event::Away);
            false
        }
        _ => false,
    }
}

/// Words the player's input method has finished, for the box that takes text.
pub(crate) fn typed(text: String) {
    if open() {
        tell(Event::Text(text));
    }
}

/// The mouse over the game's window: its clicks and its wheel are the menu's while that is open.
pub(crate) fn pointer(window: HWND, message: u32, wparam: usize, lparam: isize) {
    if !open() {
        return;
    }
    use f1::base::mouse;
    match message {
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let at = (i32::from(lparam as u16 as i16), i32::from((lparam >> 16) as u16 as i16));
            let mut inside = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            // SAFETY: a plain question about the window whose message this is.
            if unsafe { GetClientRect(window, &mut inside) } != 0 {
                mouse::clicked((at, (inside.right, inside.bottom)));
            }
        }
        WM_MOUSEWHEEL => mouse::wheel(i32::from((wparam >> 16) as u16 as i16)),
        _ => {}
    }
}

/// The key that went down: of those there are two of, which one.
fn which(wparam: usize, lparam: isize) -> u8 {
    const EXTENDED: isize = 1 << 24;
    const SHIFT: usize = 0x10;
    const CONTROL: usize = 0x11;
    const ALT: usize = 0x12;
    let right = lparam & EXTENDED != 0;
    match wparam {
        // SAFETY: a plain question.
        SHIFT => match unsafe { MapVirtualKeyW((lparam >> 16 & 0xff) as u32, MAPVK_VSC_TO_VK_EX) } {
            0xa1 => 0xa1,
            _ => 0xa0,
        },
        CONTROL => 0xa2 + u8::from(right),
        ALT => 0xa4 + u8::from(right),
        other => other as u8,
    }
}

/// What the menu is asked by the keys that are held, as Xiaohu Native has them.
fn wanted(keys: &[u8]) -> u32 {
    wanted_with(&menu_keys(), keys)
}

fn wanted_with(menu: &[u8], keys: &[u8]) -> u32 {
    let of = |&vk: &u8| match vk {
        vk if menu.contains(&vk) => f1::TOGGLE,
        key if is_menu_key(key.into()) => f1::TOGGLE,
        0x26 => f1::UP,
        0x28 => f1::DOWN,
        0x25 => f1::LEFT,
        0x27 => f1::RIGHT,
        0x0d => f1::CONFIRM,
        0x1b => f1::BACK,
        0x21 | b'Q' => f1::PREV_PAGE,
        0x22 | 0x09 | b'E' => f1::NEXT_PAGE,
        b' ' => f1::RESET,
        b'F' => f1::RESET_ALL,
        _ => 0,
    };
    keys.iter().map(of).fold(0, |all, one| all | one)
}

/// ... and by a pad.
fn wanted_of_pad(now: &pad::PadState) -> u32 {
    let held = now.buttons;
    let far = |v: f32, less: u32, more: u32| match v {
        ..=-0.5 => less,
        0.5.. => more,
        _ => 0,
    };
    let of = [
        (pad::UP, f1::UP),
        (pad::DOWN, f1::DOWN),
        (pad::LEFT, f1::LEFT),
        (pad::RIGHT, f1::RIGHT),
        (pad::A, f1::CONFIRM),
        (pad::B, f1::BACK),
        (pad::X, f1::RESET),
        (pad::Y, f1::RESET_ALL),
        (pad::LEFT_SHOULDER, f1::PREV_PAGE),
        (pad::RIGHT_SHOULDER, f1::NEXT_PAGE),
    ];
    let buttons = of.iter().filter(|(button, _)| held & button != 0).fold(0, |all, (_, what)| all | what);
    buttons | far(now.left_y, f1::DOWN, f1::UP) | far(now.left_x, f1::LEFT, f1::RIGHT)
}

/// What a wish for the menu means on the achievements' page.
fn there(what: u32) -> Option<Go> {
    let of = [
        (f1::UP, Go::Up),
        (f1::DOWN, Go::Down),
        (f1::LEFT, Go::PageBefore),
        (f1::RIGHT, Go::PageAfter),
        (f1::CONFIRM, Go::Pin),
        (f1::BACK, Go::Back),
        (f1::PREV_PAGE, Go::TabBefore),
        (f1::NEXT_PAGE, Go::TabAfter),
        (f1::RESET, Go::Order),
    ];
    of.into_iter().find(|&(bit, _)| what & bit != 0).map(|(_, go)| go)
}

/// What the thread has.
#[derive(Default)]
struct Panels {
    /// The keys that are held, and the pad's buttons as they were.
    keys: Vec<u8>,
    pad: u32,
    /// A box in the menu takes text, and the window was told.
    typing: bool,
    /// What the menu was when it was painted last ([`f1::overlay::changed`]).
    menu: u64,
    /// The achievements' page as it was painted last.
    awards: Option<awards::HubView>,
    /// What the pad held there.
    held: u32,
    /// When a direction that is held on a pad counts again on that page.
    again: Option<Instant>,
    /// The figures: how much of them is painted, and when they are painted anew.
    figures: u8,
    load: Option<Load>,
    overlay: overlay::Overlay,
    next: Option<Instant>,
    notices: Notices,
    /// What limits the frames is painted, and how.
    limits: bool,
    why: overlay::line::Beside,
    /// The frame rate is, while there are no figures.
    rate: Option<overlay::line::Line>,
    /// The card of a trophy won.
    trophy: trophy::Seen,
    /// The panels as they were painted last: the menu, the figures, a notice, what limits the frames, the achievements' page, the frame rate or a trophy.
    painted: [Option<Arc<Pane>>; 7],
    /// The size of the picture they were painted for.
    picture: [u32; 2],
}

/// Whether `what` came to its end. (What broke stands in the panic's own message.)
fn survives(what: impl FnOnce()) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(what)).is_ok()
}

impl Panels {
    /// How often the menu looks at pads and the mouse while it is open, and at pads that might open it.
    const OPEN: Duration = Duration::from_millis(10);
    const CLOSED: Duration = Duration::from_millis(50);
    /// How often there are new figures.
    const FIGURES: Duration = overlay::EVERY;

    fn run(mut self, heard: &Receiver<Event>) {
        /// So often a panel may break before there are none any more.
        const BREAKS: u32 = 3;
        let mut broke = 0;
        loop {
            let look = if open() { Self::OPEN } else { Self::CLOSED };
            let next = self.next.into_iter().chain(self.notices.until()).min();
            let wait = next.map_or(look, |next| next.saturating_duration_since(Instant::now()).min(look));
            let event = heard.recv_timeout(wait);
            let event = match event {
                Ok(event) => Some(event),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if survives(|| self.turn(event, Instant::now())) {
                continue;
            }
            // (Nobody else closes the menu, and as long as it counts as open the game has neither keys nor pads.)
            OPEN.store(false, Relaxed);
            ANY.store(false, Release);
            lock(&PANES).clear();
            survives(f1::close_broken);
            // (The achievements' page counts as open too, and what is typed goes to whoever asked for it last.)
            survives(|| awards_page::go(awards_page::Go::Back, false));
            if self.typing {
                crate::system::window::takes_text(false);
            }
            self = Panels::default();
            broke += 1;
            tracing::error!("panels: one of them broke; the menu is closed{}", if broke == BREAKS { ", and there are none any more until the next start" } else { "" });
            if broke == BREAKS {
                GONE.store(true, Relaxed);
                return;
            }
        }
    }

    fn turn(&mut self, event: Option<Event>, now: Instant) {
        let packed = PICTURE.load(Relaxed);
        let picture = [(packed >> 32) as u32, packed as u32];
        let another = std::mem::replace(&mut self.picture, picture) != picture;
        let figures = FIGURES.load(Relaxed);
        let asked = matches!(event, Some(Event::Menu));
        let of_page = matches!(event, Some(Event::Page));
        let event_key = match event {
            Some(Event::Key { vk, down: true }) => Some((vk, self.keys.contains(&vk))),
            _ => None,
        };
        match event {
            Some(Event::Key { vk, down }) => {
                self.keys.retain(|&held| held != vk);
                if down {
                    self.keys.push(vk);
                }
            }
            Some(Event::Away) => self.keys.clear(),
            Some(Event::Text(text)) => f1::typed(&text),
            _ => {}
        }
        let limits = rows::limits();
        let rate = figures == 0 && rows::fps_line();
        let another_kind = figures != self.figures || limits != self.limits || rate != self.rate.is_some();
        let figures_due = (figures > 0 || limits || rate) && (another || another_kind || self.next.is_none_or(|next| now >= next));
        if awards_page::is_open() && !OPEN.load(Relaxed) {
            self.ask_awards(event_key, now);
        } else {
            self.ask_menu(asked);
        }
        if !open() {
            self.let_go();
        }
        // (Its pictures come later than the page.)
        let awards = awards_page::shown();
        let awards_changed = awards != self.awards || (awards.is_some() && (another || of_page));
        self.awards = awards;
        let menu = f1::overlay::changed();
        let menu_changed = std::mem::replace(&mut self.menu, menu) != menu || another && open();
        // (Without a picture nobody would see it: it waits.)
        let notice_changed = picture[0] != 0 && (self.notices.turn(now) || another);
        let trophy_changed = picture[0] != 0 && self.trophy.turn(now, another);
        if !menu_changed && !awards_changed && !figures_due && !notice_changed && !another_kind && !trophy_changed {
            return;
        }
        (self.figures, self.limits) = (figures, limits);
        if rate != self.rate.is_some() {
            (self.rate, self.painted[5]) = (rate.then(Default::default), None);
        }
        if picture[0] == 0 {
            return;
        }
        if menu_changed {
            let began = Instant::now();
            self.painted[0] = f1::overlay::painted((picture[0], picture[1])).map(Arc::new);
            tracing::debug!("panels: the menu is painted in {:.1} ms", began.elapsed().as_secs_f32() * 1000.0);
        }
        if awards_changed {
            self.painted[4] = self.awards.as_ref().and_then(|view| awards::paint(view, picture)).map(Arc::new);
        }
        if figures == 0 {
            (self.painted[1], self.overlay) = (None, Default::default());
        }
        if !limits {
            self.painted[3] = None;
        }
        if figures != 2 && !limits {
            self.load = None;
        }
        if figures == 0 && !limits && !rate {
            self.next = None;
        } else if figures_due {
            self.next = Some(now + Self::FIGURES);
            let all = figures == 2;
            let mut numbers = Figures::of_frames(&render::frames::last_minute());
            numbers.shown = render::frames::with_generated_to_a_tenth();
            numbers.less = render::streamline::less();
            numbers.by = render::generate::by();
            if all || limits {
                self.load.get_or_insert_with(Load::default).fill(&mut numbers, now);
            }
            if let Some(line) = &mut self.rate {
                self.painted[5] = line.pane(&numbers, picture);
            }
            if figures > 0 {
                self.painted[1] = self.overlay.pane(&numbers, all, picture, now);
            }
            if limits {
                self.painted[3] = self.why.pane(limits::panel(&numbers, &limits::Also::now()), picture);
            }
        }
        // (Below the figures, where those are in its way; so it is laid after them, and again when they come or go.)
        if notice_changed || self.notices.is_seen() && (figures_due || another_kind) {
            self.painted[2] = self.notices.pane(picture, &self.there(&[1, 3, 5]));
        }
        // (Last: it lies beside the others.)
        if trophy_changed {
            self.painted[6] = self.trophy.pane(picture, &self.there(&[1, 2, 3, 5])).map(Arc::new);
        }
        let panes: Vec<_> = self.painted.iter().rev().flatten().cloned().collect();
        let any = !panes.is_empty();
        *lock(&PANES) = panes;
        ANY.store(any, Release);
    }

    /// Nothing of ours is open: from here on [`message`] says of these keys alone when they go up. (The Esc that closed the achievements' page counted as
    /// held for good: the next one did not close the menu, and a key to be bound was waited for in vain.)
    fn let_go(&mut self) {
        let menu = menu_keys();
        self.keys.retain(|&vk| menu.contains(&vk) || own_key(vk.into(), active_own_keys).is_some() || is_menu_key(vk.into()));
    }

    /// The menu gets what is held, and does what comes of it.
    fn ask_menu(&mut self, by_pad: bool) {
        let pads = xiaohu_native_input::pads_now();
        // (The combination of buttons for it never comes here: `xiaohu_native_input` hears it, and keeps it from everyone else.)
        let held = wanted(&keys_for_menu(&self.keys, rebind_panel_keys() && f1::takes_text())) | wanted_of_pad(&pads) | if by_pad { f1::TOGGLE } else { 0 };
        let new = pads.buttons & !self.pad;
        self.pad = pads.buttons;
        if !self.keys.is_empty() || new != 0 || by_pad {
            f1::from_pad(self.keys.is_empty());
        }
        OPEN.store(f1::input_with_state(held, pads.buttons, &self.keys), Relaxed);
        let typing = f1::takes_text();
        if std::mem::replace(&mut self.typing, typing) != typing {
            crate::system::window::takes_text(typing);
        }
    }

    /// The keys and pads on the achievements' page. `key`: one that went down, and whether it was down already.
    fn ask_awards(&mut self, key: Option<(u8, bool)>, now: Instant) {
        const AROUND: u32 = f1::UP | f1::DOWN | f1::LEFT | f1::RIGHT;
        if let Some((vk, again)) = key
            && let Some(what) = there(if vk == 0x08 { f1::BACK } else { wanted(&[vk]) })
            && (!again || wanted(&[vk]) & AROUND != 0)
        {
            awards_page::go(what, false);
        }
        let pads = xiaohu_native_input::pads_now();
        let held = wanted_of_pad(&pads);
        // (What was held while the page opened was meant for the game.)
        let before = if self.awards.is_none() { held } else { self.held };
        self.held = held;
        self.pad = pads.buttons;
        let mut what = held & !before;
        if what & AROUND != 0 {
            self.again = Some(now + Duration::from_millis(350));
        } else if held & AROUND == 0 {
            self.again = None;
        } else if self.again.is_some_and(|at| now >= at) {
            self.again = Some(now + Duration::from_millis(90));
            what |= held & AROUND;
        }
        if let Some(what) = there(what) {
            awards_page::go(what, true);
        }
    }

    /// Where those of the panels lie that are painted: left, top, width, height.
    fn there(&self, which: &[usize]) -> Vec<[u32; 4]> {
        which.iter().filter_map(|&i| self.painted[i].as_deref()).map(|pane| [pane.at[0], pane.at[1], pane.size[0], pane.size[1]]).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_pads_ask_the_menu() {
        let _alone = lock(&ALONE);
        assert_eq!((wanted(&[0x70]), wanted(&[0x26, 0x0d]), wanted(b"W")), (f1::TOGGLE, f1::UP | f1::CONFIRM, 0));
        const RIGHT: isize = 1 << 24;
        assert_eq!([which(0x11, 0), which(0x11, RIGHT), which(0x12, RIGHT), which(b'Q'.into(), RIGHT)], [0xa2, 0xa3, 0xa5, b'Q']);
        // (The left and the right one have places of their own on every keyboard.)
        assert_eq!([which(0x10, 0x2a << 16), which(0x10, 0x36 << 16)], [0xa0, 0xa1]);
        // The player's own key, beside the two and never in their place.
        const INSERT: u8 = 0x2D;
        assert_eq!(wanted(&[INSERT]), 0);
        set_menu_key(INSERT);
        assert_eq!([wanted(&[INSERT]), wanted(&[0x70]), wanted(&[0x79]), wanted(&[0x24])], [f1::TOGGLE, f1::TOGGLE, f1::TOGGLE, 0]);
        set_menu_key(0);
        assert_eq!([wanted(&[INSERT]), wanted(&[0])], [0; 2]);
        // Without the thread nobody would close it again.
        assert!([0x70, 0x79].iter().all(|&key| !message(WM_KEYDOWN, key, 0)) && !open());
        asked(Asked::Menu);
        assert!(!open());
        // Nor when it has ended: whatever is still said to be open, the player has the keys.
        OPEN.store(true, Relaxed);
        assert!(open());
        GONE.store(true, Relaxed);
        let locked = open();
        GONE.store(false, Relaxed);
        OPEN.store(false, Relaxed);
        assert!(!locked);
    }

    #[test]
    fn alt_and_f4_is_never_a_panels_key_and_a_panel_that_breaks_is_heard_of() {
        const ALT: isize = 1 << 29;
        assert!(closes(WM_SYSKEYDOWN, 0x73, ALT));
        // F4 alone is the frame rate's, F10 comes as one of the system's keys without Alt, and Alt+F9 is ours.
        assert!(!closes(WM_KEYDOWN, 0x73, 0) && !closes(WM_SYSKEYDOWN, 0x79, 0) && !closes(WM_SYSKEYDOWN, 0x78, ALT));
        let mut done = false;
        assert!(survives(|| done = true) && done);
        assert!(!survives(|| panic!("the test's own: a panel broke")));
    }

    #[test]
    fn chosen_panel_keys_work_and_text_boxes_keep_letters() {
        let said = |which| match which {
            OwnKey::Limits => vec![0x78],
            OwnKey::Stats => vec![0x75],
            OwnKey::Fps => vec![0x76],
            OwnKey::Panels => vec![0x77],
            OwnKey::Menu => vec![0x70],
        };
        assert_eq!(
            [0x78, 0x75, 0x76, 0x77, 0x70].map(|key| own_key(key, said)),
            [Some(OwnKey::Limits), Some(OwnKey::Stats), Some(OwnKey::Fps), Some(OwnKey::Panels), None]
        );
        assert_eq!(menu_keys_for(vec![]), vec![0x79], "no key at all: F10 stays the way in");
        assert_eq!(wanted_with(&[0x78], &[0x78]), f1::TOGGLE);
        assert_eq!(wanted_with(&[0x78], &[0x70]), 0);
        let letter = |which| if which == OwnKey::Fps { vec![b'P'] } else { Vec::new() };
        assert_eq!(own_key_for(b'P' as usize, letter, true), None);
        assert_eq!(own_key_for(0x71, |_| vec![0x71], true), Some(OwnKey::Limits));
        assert_eq!(wanted_with(&[b'P'], &keys_for_menu(&[b'P'], true)), 0);
        assert_eq!(wanted_with(&[b'P'], &keys_for_menu(&[b'P'], false)), f1::TOGGLE);
    }

    #[test]
    fn a_key_that_goes_up_behind_closed_panels_is_not_held_for_good() {
        const ESC: u8 = 0x1B;
        let mut panels = Panels { keys: vec![ESC, 0x70, b'Q'], ..Default::default() };
        panels.let_go();
        assert_eq!(panels.keys, [0x70]);
    }

    #[test]
    fn a_pad_goes_through_the_menu() {
        let of = |buttons, left_x, left_y| wanted_of_pad(&pad::PadState { buttons, left_x, left_y, ..Default::default() });
        assert_eq!([of(pad::A, 0.0, 0.9), of(0, -0.7, 0.3)], [f1::CONFIRM | f1::UP, f1::LEFT]);
    }

    #[test]
    fn first_person_hotkey_respects_view_key_setting() {
        const F7: usize = 0x76;
        const F9: usize = 0x78;
        crate::settings::let_f7(true);
        assert!(is_first_person_key(F7, 0) && !is_first_person_key(F9, 0));
        crate::settings::let_f7(false);
        assert!(!is_first_person_key(F7, 0));
        crate::settings::let_f7(true);
    }
}
