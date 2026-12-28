//! What the player sees while the picture stands still because the driver has pipelines to make: where a world is entered for the first time, one frame
//! waits for hundreds. The renderer cannot say so itself, for it draws nothing then. So this is a small window of its own over the game's, with a
//! thread of its own ([`turns`]). It hears neither keys nor pointer, and never comes to the front.
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::brand::font::Weight;
use super::brand::{self, Picture, ink};
use super::f1::i18n;
use super::waiting;

/// How often it is looked how far it is.
pub(crate) const LOOK: Duration = Duration::from_millis(250);
/// So many looks in a row draws waited before the window comes, and none did before it goes.
const COMES: u32 = 4;
const GOES: u32 = 4;

/// Whether the player wants to be told.
static TELLS: AtomicBool = AtomicBool::new(true);

pub(crate) fn tell(on: bool) {
    TELLS.store(on, Relaxed);
}

pub(crate) fn tells() -> bool {
    TELLS.load(Relaxed)
}

/// What the renderer knows, each from the start on but the first.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Counts {
    /// Threads of the engine's whose draw waits for its pipeline now.
    pub standing: u64,
    /// How long draws waited, in microseconds (each when its wait is over).
    pub waited: u64,
    /// Pipelines the driver compiled, and those it only had to be given back.
    pub compiled: u64,
    pub loaded: u64,
}

/// What stands in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Says {
    /// They are compiled. Else they are there already, and only go to the card.
    builds: bool,
    done: u64,
}

#[derive(Default)]
struct Looks {
    last: Counts,
    /// What was there when draws began to wait.
    began: Counts,
    /// Looks in a row of which draws waited in each, and in none.
    waits: u32,
    quiet: u32,
    shown: Option<Says>,
}

impl Looks {
    /// One look: what is to be seen now, if anything.
    fn look(&mut self, now: Counts) -> Option<Says> {
        // (Of short waits, as there are during play now and then, half of the time has to come together.)
        let waits = now.standing > 0 || now.waited - self.last.waited >= LOOK.as_micros() as u64 / 2;
        if waits {
            if self.waits == 0 && self.shown.is_none() {
                self.began = self.last;
            }
            (self.waits, self.quiet) = (self.waits + 1, 0);
        } else {
            (self.waits, self.quiet) = (0, self.quiet + 1);
        }
        let (compiled, loaded) = (now.compiled - self.last.compiled, now.loaded - self.last.loaded);
        self.last = now;
        if self.waits >= COMES || (self.shown.is_some() && self.quiet < GOES) {
            // (One that takes long counts as compiled: what is there already never does.)
            let builds = if compiled + loaded == 0 { self.shown.is_none_or(|s| s.builds) } else { compiled > 0 };
            self.shown = Some(Says { builds, done: now.compiled + now.loaded - self.began.compiled - self.began.loaded });
        } else {
            self.shown = None;
        }
        self.shown
    }
}

const SIZE_OF: [f32; 2] = [470.0, 112.0];

/// It at `k` texels a unit, in the look of a trophy's card.
fn picture(says: Says, k: f32) -> Picture {
    brand::pen::card(SIZE_OF, k, |p| {
        let end = SIZE_OF[0] - 18.0;
        p.sign(brand::canvas::MenuIcon::Restart, 34.0, 24.0, 8.0, ink::AMBER_ICON);
        p.words(56.0, 24.0, i18n::text(if says.builds { "building.build" } else { "building.load" }), 16.0, Weight::Bold, ink::HEADING, end);
        for (n, line) in p.lines(i18n::text("building.why"), 13.0, end - 56.0, 2).iter().enumerate() {
            p.words(56.0, 48.0 + 17.5 * n as f32, line, 13.0, Weight::Regular, ink::TROPHY_ABOUT, end);
        }
        p.words(56.0, 91.0, &i18n::format("building.done", &[&says.done]), 13.0, Weight::SemiBold, ink::NOTICE, end);
    })
}

/// Looks for ever, and shows and hides the window. `each` is asked at every look.
pub(crate) fn turns(each: &mut dyn FnMut() -> Counts) -> ! {
    let mut looks = Looks::default();
    let mut window: Option<HWND> = None;
    let mut painted = None;
    loop {
        std::thread::sleep(LOOK);
        let says = looks.look(each()).filter(|_| tells() && in_front());
        if let (Some(says), None) = (says, window) {
            window = make();
            painted = None;
            tracing::info!("the picture waits for pipelines: the player is told so ({} so far)", says.done);
        }
        let Some(w) = window else { continue };
        match says {
            Some(says) if painted != Some(says) => {
                painted = Some(says);
                waiting::put(w, &picture(says, waiting::scale(w)));
                // SAFETY: this thread's window.
                unsafe { ShowWindow(w, SW_SHOWNOACTIVATE) };
            }
            Some(_) => {}
            None => {
                // SAFETY: as above.
                unsafe { DestroyWindow(w) };
                window = None;
            }
        }
        // SAFETY: messages for this thread's windows, with room for one.
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&message);
            }
        }
    }
}

/// Whether the player looks at the game. (Windows puts one of its own in the place of a window that has not answered for a while.)
fn in_front() -> bool {
    // SAFETY: plain questions, with room for the answer.
    unsafe {
        let front = GetForegroundWindow();
        let mut class = [0u16; 16];
        let n = GetClassNameW(front, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
        !front.is_null() && (crate::system::window::handle() == Some(front as usize) || String::from_utf16_lossy(&class[..n]) == "Ghost")
    }
}

fn make() -> Option<HWND> {
    let class: Vec<u16> = "xiaohu-native-building".encode_utf16().chain([0]).collect();
    // SAFETY: plain creations, with texts that have an end; the window belongs to this thread.
    unsafe {
        let module = GetModuleHandleW(null());
        let of = WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(procedure), hInstance: module, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        // (It may be there from the last time.)
        RegisterClassExW(&of);
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(crate::system::window::handle().map_or(null_mut(), |w| w as HWND), &mut r);
        let more = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        let window = CreateWindowExW(more, class.as_ptr(), class.as_ptr(), WS_POPUP, r.left, r.top, 1, 1, null_mut(), null_mut(), module, null());
        if window.is_null() {
            return None;
        }
        // (How large everything is shown is the screen's, so the window is there first.)
        let [w, h] = SIZE_OF.map(|n| (n * waiting::scale(window)).round() as i32);
        let at = [(r.left + r.right - w) / 2, r.bottom - h - (r.bottom - r.top) / 12];
        SetWindowPos(window, null_mut(), at[0], at[1], 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        Some(window)
    }
}

extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: as Windows gave them.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_when_the_picture_stands_and_goes_when_that_is_over() {
        let mut l = Looks::default();
        let quiet = Counts { waited: 9_000_000, compiled: 10, loaded: 50, standing: 0 };
        l.last = quiet;
        assert_eq!(l.look(quiet), None);
        // A short wait, as during play, is not worth a window.
        let waits = Counts { standing: 1, ..quiet };
        assert_eq!([l.look(waits), l.look(waits), l.look(quiet)], [None; 3]);
        // A long one is, and what is only given back is not called building.
        assert_eq!([l.look(waits), l.look(waits), l.look(waits)], [None; 3]);
        assert_eq!(l.look(Counts { compiled: 13, ..waits }), Some(Says { builds: true, done: 3 }));
        assert_eq!(l.look(Counts { compiled: 13, loaded: 90, ..waits }), Some(Says { builds: false, done: 43 }));
        // A moment between two waits does not take it away.
        let after = Counts { compiled: 13, loaded: 90, ..quiet };
        assert!([l.look(after), l.look(after), l.look(after)].iter().all(Option::is_some));
        assert_eq!(l.look(after), None);
        // Many short ones after another count like a long one.
        let mut now = after;
        for n in 1..=COMES {
            now.waited += 200_000;
            assert_eq!(l.look(now).is_some(), n == COMES);
        }
    }

    #[test]
    fn it_is_as_large_as_its_window() {
        for (builds, k) in [(true, 1.0), (false, 1.5), (true, 2.25)] {
            let drawn = picture(Says { builds, done: 312 }, k);
            assert_eq!([drawn.width, drawn.height], SIZE_OF.map(|n| (n * k).round() as u32));
            assert!(["building.build", "building.load", "building.why"].iter().all(|key| i18n::lookup(key).is_some()));
        }
    }
}
