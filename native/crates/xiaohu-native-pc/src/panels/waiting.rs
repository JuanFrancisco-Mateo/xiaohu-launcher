//! What the player sees while something takes minutes before the game's own window is there (docs/PC_RENDER.md, "Pipelines before play"): what is being
//! done, how far it is, how long that takes, and a button to go on without waiting.
//!
//! It is a small window of its own, painted like a panel and with a thread of its own, so that it answers while the rest works. It stays until the
//! game's window is in front. If it went before that, Windows would hand the foreground to another program, and the game would begin behind that one.
use std::ptr::{null, null_mut};
use std::sync::atomic::Ordering::{Acquire, Release};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8};
use std::sync::mpsc::channel;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, ScreenToClient, SelectObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_RETURN, VK_SPACE};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::brand::font::Weight;
use super::brand::pen::{NONE, Pen};
use super::brand::{self, Picture, ink};

/// What the player wants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Wish {
    Wait,
    /// To play now.
    GoOn,
    /// Not to play at all: the window was closed.
    End,
}

/// What stands in the window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Now {
    /// How far it is: all of it is one.
    part: f32,
    left: Option<Duration>,
    /// It is over, and the game is starting.
    begins: bool,
}

/// What the pointer can be over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Spot {
    None,
    Button,
    Close,
}

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static WISH: AtomicU8 = AtomicU8::new(Wish::Wait as u8);
/// What stands there, and since when it says how long it takes.
static NOW: Mutex<(Now, Option<Instant>)> = Mutex::new((Now { part: 0.0, left: None, begins: false }, None));
static OVER: AtomicU8 = AtomicU8::new(Spot::None as u8);
static DOWN: AtomicU8 = AtomicU8::new(Spot::None as u8);
/// It is to be painted anew, and has been told so.
static STALE: AtomicBool = AtomicBool::new(false);

/// Messages of ours: something in it is new; it is not needed any more.
const NEW: u32 = WM_APP + 1;
const GOES: u32 = WM_APP + 2;
/// Windows': the pointer went.
const WM_MOUSELEAVE: u32 = 0x02A3;

fn now() -> MutexGuard<'static, (Now, Option<Instant>)> {
    NOW.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- What others say to it ---------------------------------------------------------------------------------------------------------------

/// Shows it. Whether it is there: without it all goes on the same, only nobody sees it.
pub(crate) fn open() -> bool {
    *now() = Default::default();
    WISH.store(Wish::Wait as u8, Release);
    let (tell, there) = channel();
    let lives = move || {
        let window = make();
        let _ = tell.send(window.is_some());
        if window.is_some() {
            // SAFETY: messages for this thread's window, with room for one.
            unsafe {
                let mut message: MSG = std::mem::zeroed();
                while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    };
    std::thread::Builder::new().name("pc-waiting".into()).spawn(lives).is_ok() && there.recv() == Ok(true)
}

/// This part of it is done (all is one), and the rest takes so long.
pub(crate) fn at(part: f32, left: Option<Duration>) {
    /// (Or it would jump to and fro between two numbers.)
    const STAYS: Duration = Duration::from_secs(3);
    let mut n = now();
    let (was, since) = *n;
    let left = if was.left.is_none() || since.is_none_or(|s| s.elapsed() >= STAYS) { left } else { was.left };
    let is = Now { part: part.clamp(0.0, 1.0), left, ..was };
    if is != was {
        *n = (is, if left == was.left { since } else { Some(Instant::now()) });
        drop(n);
        anew();
    }
}

pub(crate) fn wish() -> Wish {
    match WISH.load(Acquire) {
        1 => Wish::GoOn,
        2 => Wish::End,
        _ => Wish::Wait,
    }
}

/// There is nothing to wait for any more but the game's own window.
pub(crate) fn begins() {
    now().0.begins = true;
    anew();
}

/// The game's window is in front.
pub(crate) fn over() {
    post(GOES);
}

fn post(message: u32) {
    let window = WINDOW.load(Acquire);
    if window != 0 {
        // SAFETY: a message with nothing in it, for a window of ours. (If that has gone, Windows says no.)
        unsafe { PostMessageW(window as HWND, message, 0, 0) };
    }
}

fn anew() {
    if !STALE.swap(true, Release) {
        post(NEW);
    }
}

// ---- What stands in it -------------------------------------------------------------------------------------------------------------------

/// Its size on a screen that shows everything as large as it is; and where one can press: left, top, right, bottom.
const SIZE_OF: [f32; 2] = [576.0, 262.0];
const BUTTON: [f32; 4] = [28.0, 194.0, 168.0, 230.0];
const CLOSE: [f32; 4] = [528.0, 10.0, 564.0, 44.0];

/// What it says: how far it is, and what follows.
fn says(now: &Now) -> [String; 2] {
    if now.begins { ["The game is starting\u{2026}".into(), String::new()] } else { [format!("{} %", (now.part * 100.0) as u32), how_long(now.left)] }
}

/// It at `k` texels a unit, in the look of the menu.
fn picture(now: &Now, over: Spot, k: f32) -> Picture {
    brand::pen::boxed(SIZE_OF, k, |p| {
        let [wide, _] = SIZE_OF;
        let end = wide - 28.0;
        head(p, "PREPARING");
        let cross = if over == Spot::Close { ink::ICON_PICKED } else { ink::ICON };
        p.sign(brand::canvas::MenuIcon::Close, 546.0, 27.0, 8.0, cross);
        p.words(28.0, 76.0, "Preparing graphics programs", 20.0, Weight::Bold, ink::TITLE, end);
        let why = "This happens at the first start and after a new graphics driver. It keeps the game from stuttering while you play.";
        for (n, line) in p.lines(why, 13.5, end - 28.0, 2).iter().enumerate() {
            p.words(28.0, 102.0 + 19.0 * n as f32, line, 13.5, Weight::Regular, ink::KEY_DOES, end);
        }
        let part = if now.begins { 1.0 } else { now.part };
        p.round([28.0, 145.0, end, 153.0], 4.0, ink::OFF_GROUND, 0.0, NONE);
        if part > 0.0 {
            p.across([28.0, 145.0, 28.0 + ((end - 28.0) * part).max(8.0), 153.0], 4.0, ink::BAR_BOTTOM, ink::BAR_TOP, 0.0, NONE);
        }
        let [far, left] = says(now);
        p.words(28.0, 171.0, &far, 13.5, Weight::SemiBold, ink::VALUE, end);
        p.words_to(end, 171.0, &left, 13.5, Weight::Regular, ink::KEY_DOES);
        if now.begins {
            return;
        }
        p.round(BUTTON, 5.5, if over == Spot::Button { ink::BUTTON } else { ink::BUTTON_PICKED }, 1.2, ink::BUTTON_EDGE);
        p.middle([BUTTON[0], BUTTON[2]], 212.0, "Play now", 14.5, Weight::SemiBold, if over == Spot::Button { ink::ACTION_AGAIN } else { ink::ACTION });
        let then = "The game may stutter where it is new to you. The rest is prepared at the next start.";
        for (n, line) in p.lines(then, 12.0, end - 186.0, 2).iter().enumerate() {
            p.words(186.0, 204.0 + 17.0 * n as f32, line, 12.0, Weight::Regular, ink::STRIP, end);
        }
    })
}

/// The emblem and the names over a window of ours, as over the menu.
pub(super) fn head(p: &mut Pen, what: &str) {
    let (x, y, k) = (p.at(27.0), p.at(27.0), p.k);
    p.c.draw_emblem(x, y, k * 0.96);
    let end = SIZE_OF[0] - 50.0;
    let mut x = 48.0;
    x += p.words(x, 27.0, &format!("{} {}", brand::HEAD, brand::version()), 16.0, Weight::Bold, ink::BRAND, end) + 7.0;
    x += p.words(x, 27.0, "//", 16.0, Weight::Regular, ink::STROKES, end) + 7.0;
    p.words(x, 27.0, what, 16.0, Weight::Regular, ink::TITLE, end);
    p.rule([1.0, SIZE_OF[0] - 1.0], 54.0, ink::RULE_HEAD);
}

fn how_long(left: Option<Duration>) -> String {
    match left.map(|l| l.as_secs()) {
        None => "working out how long it takes".into(),
        Some(0..60) => "less than a minute left".into(),
        Some(seconds) => {
            let minutes = seconds.div_ceil(60);
            format!("about {minutes} minute{} left", if minutes == 1 { "" } else { "s" })
        }
    }
}

/// What of it a place in the window belongs to, at `k` texels a unit.
fn spot(at: [f32; 2], k: f32, begins: bool) -> Spot {
    let on = |[x0, y0, x1, y1]: [f32; 4]| at[0] >= x0 * k && at[0] < x1 * k && at[1] >= y0 * k && at[1] < y1 * k;
    if on(CLOSE) {
        Spot::Close
    } else if on(BUTTON) && !begins {
        Spot::Button
    } else {
        Spot::None
    }
}

// ---- The window --------------------------------------------------------------------------------------------------------------------------

/// Texels a unit on the screen the window is on.
pub(super) fn scale(window: HWND) -> f32 {
    // SAFETY: a plain question.
    unsafe { GetDpiForWindow(window) }.max(96) as f32 / 96.0
}

fn make() -> Option<HWND> {
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (class, name) = (wide("xiaohu-native-waiting"), wide(brand::NAME));
    // SAFETY: plain creations, with texts that have an end; the window belongs to this thread.
    unsafe {
        let module = GetModuleHandleW(null());
        let of = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: module,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        // (It may be there from the last time.)
        RegisterClassExW(&of);
        let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut screen: MONITORINFO = std::mem::zeroed();
        screen.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut screen);
        let r = crate::system::screens::first().map_or(screen.rcWork, |s| s.free);
        let (more, style) = (WS_EX_LAYERED | WS_EX_APPWINDOW, WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX);
        // (How large everything is shown is the screen's: the window is there first, and then as large as that makes it.)
        let window = CreateWindowExW(more, class.as_ptr(), name.as_ptr(), style, r.left, r.top, 1, 1, null_mut(), null_mut(), module, null());
        if window.is_null() {
            return None;
        }
        let size = SIZE_OF.map(|n| (n * scale(window)).round() as i32);
        let at = [(r.left + r.right - size[0]) / 2, (r.top + r.bottom - size[1]) / 2];
        SetWindowPos(window, null_mut(), at[0], at[1], 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        WINDOW.store(window as isize, Release);
        crate::system::iconed(window);
        show(window);
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);
        Some(window)
    }
}

/// Paints it, and makes it as large as that is.
fn show(window: HWND) {
    STALE.store(false, Release);
    let is = now().0;
    let over = [Spot::None, Spot::Button, Spot::Close][usize::from(OVER.load(Acquire).min(2))];
    put(window, &picture(&is, over, scale(window)));
}

/// Lays a picture into a layered window of this thread, which gets its size.
pub(super) fn put(window: HWND, picture: &Picture) {
    let size = SIZE { cx: picture.width as i32, cy: picture.height as i32 };
    let texels = picture.texels();
    // SAFETY: a window of this thread; a bitmap as large as the picture, which is filled before Windows is asked to show it, and what is made here
    // is given back here.
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let mut info: BITMAPINFO = std::mem::zeroed();
        // (Upside down for Windows: the first row is the top one.)
        info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: size.cx, biHeight: -size.cy, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..std::mem::zeroed() };
        let mut to = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut to, null_mut(), 0);
        if !bitmap.is_null() && !to.is_null() {
            GdiFlush();
            std::ptr::copy_nonoverlapping(texels.as_ptr(), to.cast::<u32>(), texels.len());
            let before = SelectObject(dc, bitmap);
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            UpdateLayeredWindow(window, null_mut(), null(), &size, dc, &POINT { x: 0, y: 0 }, 0, &blend, ULW_ALPHA);
            SelectObject(dc, before);
        }
        DeleteObject(bitmap);
        DeleteDC(dc);
    }
}

/// The pointer is over something else.
fn over_is(window: HWND, spot: Spot) {
    if OVER.swap(spot as u8, Release) != spot as u8 {
        show(window);
    }
}

fn wants(what: Wish) {
    WISH.store(what as u8, Release);
}

extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    const STILL_DOWN: isize = 1 << 30;
    let place = |lparam: LPARAM| POINT { x: i32::from(lparam as i16), y: i32::from((lparam >> 16) as i16) };
    let on = |at: POINT| spot([at.x as f32, at.y as f32], scale(window), now().0.begins);
    match message {
        NEW => show(window),
        // SAFETY: this thread's window.
        GOES => _ = unsafe { DestroyWindow(window) },
        WM_DESTROY => {
            WINDOW.store(0, Release);
            // SAFETY: a plain call: this thread is done.
            unsafe { PostQuitMessage(0) };
        }
        WM_CLOSE => {
            wants(Wish::End);
            // (What is begun comes to its end first; nobody has to look at that.)
            // SAFETY: this thread's window.
            unsafe { ShowWindow(window, SW_HIDE) };
        }
        // Everywhere but where one can press it is held like by its title.
        WM_NCHITTEST => {
            let mut at = place(lparam);
            // SAFETY: a plain conversion.
            unsafe { ScreenToClient(window, &mut at) };
            return if on(at) == Spot::None { HTCAPTION } else { HTCLIENT } as LRESULT;
        }
        WM_MOUSEMOVE => {
            let mut leaves = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
            // SAFETY: a plain request.
            unsafe { TrackMouseEvent(&mut leaves) };
            over_is(window, on(place(lparam)));
        }
        WM_MOUSELEAVE => over_is(window, Spot::None),
        WM_LBUTTONDOWN => DOWN.store(on(place(lparam)) as u8, Release),
        WM_LBUTTONUP => {
            let was = DOWN.swap(Spot::None as u8, Release);
            match on(place(lparam)) {
                Spot::Button if was == Spot::Button as u8 => wants(Wish::GoOn),
                // SAFETY: a message for this thread's window.
                Spot::Close if was == Spot::Close as u8 => _ = unsafe { PostMessageW(window, WM_CLOSE, 0, 0) },
                _ => {}
            }
        }
        WM_KEYDOWN if lparam & STILL_DOWN == 0 && [VK_RETURN, VK_SPACE].contains(&(wparam as u16)) && !now().0.begins => wants(Wish::GoOn),
        WM_DPICHANGED if lparam != 0 => {
            // SAFETY: Windows sends the place it proposes along.
            let r = unsafe { *(lparam as *const RECT) };
            // SAFETY: this thread's window.
            unsafe { SetWindowPos(window, null_mut(), r.left, r.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
            show(window);
        }
        // SAFETY: as Windows gave them.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_how_far_it_is_and_how_long_it_takes() {
        let is = Now { part: 0.439, left: Some(Duration::from_secs(341)), begins: false };
        assert_eq!(says(&is), ["43 %", "about 6 minutes left"]);
        let long = |s| how_long(Some(Duration::from_secs(s)));
        assert_eq!([long(0), long(59), long(60), long(61)], ["less than a minute left", "less than a minute left", "about 1 minute left", "about 2 minutes left"]);
        // Nothing to press when the game starts, and everything is done.
        assert!(says(&Now { begins: true, ..is })[0].contains("is starting"));
        assert_eq!(says(&Now::default())[0], "0 %");
        for k in [1.0, 1.5, 2.0] {
            let drawn = picture(&is, Spot::Button, k);
            assert_eq!([drawn.width, drawn.height], SIZE_OF.map(|n| (n * k) as u32));
        }
    }

    #[test]
    fn one_can_press_the_button_and_the_cross() {
        let at = |x: f32, y: f32| spot([x * 1.5, y * 1.5], 1.5, false);
        assert_eq!((at(80.0, 210.0), at(80.0, 170.0), at(545.0, 24.0), at(320.0, 50.0)), (Spot::Button, Spot::None, Spot::Close, Spot::None));
        assert_eq!(spot([120.0, 315.0], 1.5, true), Spot::None);
    }

    /// The window itself, as Windows has it: what is pressed on it is heard, and it goes when it is told to.
    #[test]
    fn the_window_hears_what_is_pressed_and_goes_when_it_is_told_to() {
        assert!(open());
        let window = WINDOW.load(Acquire) as HWND;
        assert!(!window.is_null() && wish() == Wish::Wait);
        at(0.43, Some(Duration::from_secs(341)));
        let k = scale(window);
        let middle = |[x0, y0, x1, y1]: [f32; 4]| (((y0 + y1) / 2.0 * k) as isize) << 16 | ((x0 + x1) / 2.0 * k) as isize;
        // SAFETY: messages for a window of this process; they are answered before this goes on.
        let send = |message, wparam, lparam| unsafe { SendMessageW(window, message, wparam, lparam) };
        // Pressed beside the button and let go on it: that is nothing.
        send(WM_LBUTTONDOWN, 0, 0);
        send(WM_LBUTTONUP, 0, middle(BUTTON));
        assert_eq!(wish(), Wish::Wait);
        send(WM_LBUTTONDOWN, 0, middle(BUTTON));
        send(WM_LBUTTONUP, 0, middle(BUTTON));
        assert_eq!(wish(), Wish::GoOn);
        wants(Wish::Wait);
        // A key that was down before the window came is not for it.
        send(WM_KEYDOWN, usize::from(VK_RETURN), 1 << 30);
        assert_eq!(wish(), Wish::Wait);
        send(WM_CLOSE, 0, 0);
        assert_eq!(wish(), Wish::End);
        // SAFETY: plain questions.
        let there = || unsafe { IsWindow(window) } != 0;
        assert!(there());
        begins();
        over();
        let began = Instant::now();
        while there() && began.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!there() && WINDOW.load(Acquire) == 0);
        // (Nobody is there to hear it.)
        at(0.5, None);
        over();
    }
}
