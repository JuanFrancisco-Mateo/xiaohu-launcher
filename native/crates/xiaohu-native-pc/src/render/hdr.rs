//! The picture for a screen in HDR (`docs/PC_RENDER.md`, "HDR").
//!
//! The engine asks once, as it starts, whether its picture goes out in high dynamic range, and how dark and bright the screen gets. It is told so if
//! the player wants it (`hdr`) and Windows has HDR on for the screen the window is on; Windows' own switch is only read. From then on the window's
//! buffers have ten bits a colour in PQ over BT.2020, for as long as the program runs: what the engine makes for an ordinary screen is brought there by
//! the present's shader. From Xiaohu Native's `hdr.rs` (GPL-3.0-or-later).
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;

use crate::system::window;

static WANTED: AtomicBool = AtomicBool::new(false);
/// What the engine was told: the screen's darkest, its brightest, and that all over, in nits; none: an ordinary screen.
static TOLD: OnceLock<Option<[f32; 3]>> = OnceLock::new();

/// What the player wants. It counts if it comes before the engine asks.
pub(crate) fn set(on: bool) {
    WANTED.store(on, Relaxed);
}

/// The engine asks. The first answer stays.
pub(crate) fn asked() -> Option<[f32; 3]> {
    *TOLD.get_or_init(|| {
        if !WANTED.load(Relaxed) {
            tracing::info!("HDR: off (the setting `hdr`)");
            return None;
        }
        match its_screen().and_then(|screen| range(&screen)) {
            Ok(all) => {
                let [least, most, whole] = all;
                tracing::info!("HDR: on; the screen goes from {least} to {most} nits, {whole} all over");
                if let Err(e) = std::thread::Builder::new().name("pc-hdr".into()).spawn(watches) {
                    tracing::warn!("HDR: nobody looks whether the screen stays in HDR: {e}");
                }
                Some(all)
            }
            Err(why) => {
                tracing::warn!("HDR: the picture stays an ordinary one: {why}");
                None
            }
        }
    })
}

fn told() -> Option<[f32; 3]> {
    TOLD.get().copied().flatten()
}

/// Whether the window shows it.
pub(super) fn on() -> bool {
    told().is_some()
}

/// The format of the window's buffers for a picture of `format`.
pub(super) fn buffers(format: DXGI_FORMAT) -> DXGI_FORMAT {
    if told().is_some() { DXGI_FORMAT_R10G10B10A2_UNORM } else { format }
}

/// Tells Windows what is in the window's new buffers. How bright white is there that nobody made for such a screen (nits); 0: they are ordinary ones.
pub(super) fn dress(swap: &IDXGISwapChain3) -> f32 {
    let Some(range) = told() else { return 0.0 };
    // SAFETY: plain calls on the window's buffers; the description lives for the call.
    unsafe {
        if let Err(e) = swap.SetColorSpace1(DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020) {
            tracing::warn!("HDR: the window does not take its colours: {e}; they will look wrong until `hdr` is off");
            return 0.0;
        }
        let of = metadata(range);
        let bytes = std::slice::from_raw_parts((&raw const of).cast::<u8>(), size_of_val(&of));
        // (Without it the screen goes by what it is itself.)
        if let Err(e) = swap.cast::<IDXGISwapChain4>().and_then(|swap| swap.SetHDRMetaData(DXGI_HDR_METADATA_TYPE_HDR10, Some(bytes))) {
            tracing::warn!("HDR: Windows is not told how bright the picture gets: {e}");
        }
    }
    let white = white();
    tracing::info!("HDR: the window shows HDR10 (PQ, BT.2020), white of the interface at {white} nits");
    white
}

/// The screens changed, or the PC woke up.
static CHANGED: AtomicBool = AtomicBool::new(false);

pub(crate) fn display_changed() {
    CHANGED.store(true, Relaxed);
}

/// The engine makes its picture for a screen in HDR, and the one the window is on is not in HDR now.
static GONE: AtomicBool = AtomicBool::new(false);

/// Looks once a second whether the window's screen is in HDR still: the player turns that off in Windows, or moves the window. (Windows need not send a
/// message for the first. A list of its screens says that it is an old one.)
fn watches() {
    const EVERY: Duration = Duration::from_secs(1);
    let mut known: Option<(IDXGIFactory1, usize)> = None;
    loop {
        std::thread::sleep(EVERY);
        // (A window that is put away lies on no screen: what it is on is asked when it comes back.)
        if window::handle().is_none() || window::put_away(Duration::ZERO) {
            continue;
        }
        let on = super::outputrate::place().0;
        // SAFETY: a plain question.
        if known.as_ref().is_some_and(|(list, at)| *at == on && unsafe { list.IsCurrent() }.as_bool()) {
            continue;
        }
        // (The list first: a change while the screen is looked at makes that an old one.)
        // SAFETY: a plain creation.
        let list = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }.ok();
        // (While screens are switched over there may be none: it is asked again.)
        let Ok(screen) = its_screen() else { continue };
        known = list.map(|list| (list, on));
        let gone = screen.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
        if GONE.swap(gone, Relaxed) == gone {
            continue;
        }
        if gone {
            let then = if follows() { ": it is made darker for it" } else { "" };
            tracing::warn!("HDR: the screen the window is on is not in HDR any more, and the picture is made for one that is{then}");
        } else {
            tracing::info!("HDR: the screen the window is on is in HDR again");
        }
    }
}

/// `XIAOHU_NATIVE_HDR_FOLLOWS=1`: the picture is made to fit a screen that is not in HDR any more.
fn follows() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_HDR_FOLLOWS"))
}

/// How bright the interface's white is, and what the light of the engine's own picture is multiplied by. `gone`: the screen is not in HDR any more.
/// Windows shows 80 nits there as the screen's white and cuts off all above: what is as bright as the interface's white is to be that then.
fn on_screen(gone: bool, wish: f32) -> (f32, f32) {
    const WHITE_THERE: f32 = 80.0;
    if gone { (WHITE_THERE, WHITE_THERE / wish) } else { (wish, 1.0) }
}

/// What the light of a picture the engine made for a screen in HDR is multiplied by. Exactly 1: it stays as it is.
pub(super) fn times() -> f32 {
    on_screen(GONE.load(Relaxed) && follows(), wished()).1
}

/// What [`dress`] says, where Windows did not take the colours before (`white`: what it said then) and the screens have changed since. Else nothing:
/// buffers keep theirs over such changes, and on a screen that is not in HDR any more Windows cuts off what is brighter than its white ([`on_screen`]).
pub(super) fn again(swap: &IDXGISwapChain3, white: f32) -> Option<f32> {
    let due = CHANGED.load(Relaxed) && CHANGED.swap(false, Relaxed) && refused(told().is_some(), white);
    due.then(|| dress(swap))
}

fn refused(told: bool, white: f32) -> bool {
    told && white <= 0.0
}

/// For the menu's row: that HDR is wanted and is not there. (The engine asks once, as it starts.)
pub(crate) fn status() -> String {
    said(WANTED.load(Relaxed), TOLD.get().map(Option::is_some), GONE.load(Relaxed)).into()
}

/// `gone`: as [`GONE`].
fn said(wanted: bool, on: Option<bool>, gone: bool) -> &'static str {
    match (wanted, on) {
        (true, Some(true)) if gone => "The screen the game is on is not in HDR now, and the picture is made for HDR: bright parts may look burnt out. Turn HDR on in Windows for this screen (Windows + Alt + B), or turn it off here and start the game again.",
        (true, Some(false)) => "HDR is not in use now. It begins with the next start if HDR is on in Windows for the screen the game is on (Windows + Alt + B turns it on).",
        (false, Some(true)) => "The picture stays in HDR until the next start.",
        _ => "",
    }
}

fn metadata([least, most, whole]: [f32; 3]) -> DXGI_HDR_METADATA_HDR10 {
    // BT.2020's colours, in parts of 50000.
    DXGI_HDR_METADATA_HDR10 {
        RedPrimary: [35400, 14600],
        GreenPrimary: [8500, 39850],
        BluePrimary: [6550, 2300],
        WhitePoint: [15635, 16450],
        // Whole nits, but the darkest in parts of 10000.
        MaxMasteringLuminance: most.round() as u32,
        MinMasteringLuminance: (least * 10_000.0).round() as u32,
        MaxContentLightLevel: most.round() as u16,
        MaxFrameAverageLightLevel: whole.round() as u16,
    }
}

/// How bright the interface's white is since the player changed it in the menu, the bits of it; 0: as it was at the start.
static WHITE: AtomicU32 = AtomicU32::new(0);

/// How bright the interface's white is from the next present on. (The game's world stays as it is: the engine makes it for the screen.)
pub(crate) fn set_white(value: &str) {
    if let Some(white) = as_white(value) {
        WHITE.store(white.to_bits(), Relaxed);
    }
}

fn as_white(value: &str) -> Option<f32> {
    nits(Some(value), 80.0, 500.0)
}

/// How bright the interface's white is now.
pub(super) fn white() -> f32 {
    on_screen(GONE.load(Relaxed) && follows(), wished()).0
}

/// `XIAOHU_NATIVE_HDR_PAPER_WHITE`: how bright the interface's white is to be, 80 to 500 nits.
fn wished() -> f32 {
    static AT_FIRST: OnceLock<f32> = OnceLock::new();
    match WHITE.load(Relaxed) {
        0 => *AT_FIRST.get_or_init(|| std::env::var("XIAOHU_NATIVE_HDR_PAPER_WHITE").ok().as_deref().and_then(as_white).unwrap_or(150.0)),
        bits => f32::from_bits(bits),
    }
}

fn nits(text: Option<&str>, least: f32, most: f32) -> Option<f32> {
    text?.trim().parse::<f32>().ok().filter(|n| n.is_finite()).map(|n| n.clamp(least, most))
}

/// What the engine is told of a screen, if that is in HDR.
fn range(screen: &DXGI_OUTPUT_DESC1) -> Result<[f32; 3], String> {
    if screen.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
        return Err(format!("HDR is not on in Windows for the screen the window is on (its colours are of kind {})", screen.ColorSpace.0));
    }
    let said = |name: &str, least, most| nits(std::env::var(name).ok().as_deref(), least, most);
    let wish = [said("XIAOHU_NATIVE_HDR_MIN_NITS", 0.0001, 10.0), said("XIAOHU_NATIVE_HDR_MAX_NITS", 200.0, 10_000.0)];
    Ok(usable([screen.MinLuminance, screen.MaxLuminance, screen.MaxFullFrameLuminance], wish))
}

/// Some screens leave these out, or say what cannot be: 0.001 and 1000 nits stand for that. `wish`: the darkest and the brightest, as the player has them.
fn usable([least, most, whole]: [f32; 3], wish: [Option<f32>; 2]) -> [f32; 3] {
    let bright = |v: f32| (v.is_finite() && v > 100.0).then_some(v.min(10_000.0));
    let its = bright(most).unwrap_or(1000.0);
    let most = wish[1].unwrap_or(its);
    let least = wish[0].unwrap_or(if least.is_finite() && least > 0.0 { least.min(1.0) } else { 0.001 });
    [least, most, bright(whole).unwrap_or(its).min(most)]
}

type Place = [i32; 4];

fn place(r: RECT) -> Place {
    [r.left, r.top, r.right, r.bottom]
}

/// The screen with most of the window; before there is one, the screen where it will be.
fn its_screen() -> Result<DXGI_OUTPUT_DESC1, String> {
    let first = crate::system::screens::first().map(|s| s.all);
    let mut at = first.unwrap_or(windows_sys::Win32::Foundation::RECT { left: 0, top: 0, right: 1, bottom: 1 });
    if let Some(window) = window::handle() {
        let mut its = at;
        // SAFETY: a plain question; Windows takes any number for a window.
        if unsafe { GetWindowRect(HWND(window as *mut _).0, &mut its) } != 0 {
            at = its;
        }
    }
    let mut all = Vec::new();
    // SAFETY: plain questions about what is plugged in.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(|e| format!("Windows does not name its screens: {e}"))?;
        for card in (0..).map_while(|i| factory.EnumAdapters1(i).ok()) {
            for screen in (0..).map_while(|i| card.EnumOutputs(i).ok()) {
                all.extend(screen.cast::<IDXGIOutput6>().and_then(|screen| screen.GetDesc1()).ok());
            }
        }
    }
    let places: Vec<_> = all.iter().map(|screen| place(screen.DesktopCoordinates)).collect();
    pick([at.left, at.top, at.right, at.bottom], &places).map(|i| all[i]).ok_or_else(|| "Windows names no screen".into())
}

/// Which screen has most of the window, the first of equals; of a window on none, the one whose middle is nearest.
fn pick(window: Place, screens: &[Place]) -> Option<usize> {
    let shared = |s: &Place| {
        let [w, h] = [0, 1].map(|i| i64::from(window[i + 2].min(s[i + 2])) - i64::from(window[i].max(s[i])));
        w.max(0) * h.max(0)
    };
    // (Twice the middle.)
    let middle = |r: &Place| [0, 1].map(|i| i64::from(r[i]) + i64::from(r[i + 2]));
    let far = |s: &Place| {
        let ([x, y], [a, b]) = (middle(&window), middle(s));
        (x - a).pow(2) + (y - b).pow(2)
    };
    (0..screens.len()).min_by_key(|&i| match shared(&screens[i]) {
        0 => (0, far(&screens[i])),
        n => (-n, 0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_that_were_refused_are_named_again_and_the_menu_says_what_waits_for_a_start() {
        assert!(refused(true, 0.0) && !refused(true, 150.0) && !refused(false, 0.0));
        assert!(said(true, Some(false), false).contains("next start") && said(false, Some(true), false).contains("next start"));
        assert_eq!([(true, None), (true, Some(true)), (false, None), (false, Some(false))].map(|(wanted, on)| said(wanted, on, false)), [""; 4]);
        assert!(said(true, Some(true), true).contains("not in HDR now"));
        // What waits for a start is said first.
        assert!(said(false, Some(true), true).contains("next start") && said(true, Some(false), true).contains("next start"));
    }

    #[test]
    fn a_screen_that_left_hdr_shows_the_interfaces_white_as_its_own() {
        assert_eq!(on_screen(false, 150.0), (150.0, 1.0));
        let (white, times) = on_screen(true, 200.0);
        // What was as bright as the interface's white still is.
        assert!(white == 80.0 && (200.0 * times - white).abs() < 1e-3);
        assert_eq!(on_screen(true, 80.0), (80.0, 1.0));
        assert_eq!(super::times(), 1.0, "nobody left HDR here");
    }

    #[test]
    fn the_window_is_on_the_screen_that_has_most_of_it() {
        const A: Place = [0, 0, 1920, 1080];
        const B: Place = [1920, 0, 3840, 1080];
        let on = |window| pick(window, &[A, B]);
        assert_eq!([[100, 100, 1000, 900], [1500, 100, 2900, 900], [1500, 100, 2300, 900]].map(on), [Some(0), Some(1), Some(0)]);
        // As much on either; on none.
        assert_eq!([[1420, 0, 2420, 1080], [4000, 0, 4100, 100], [-500, 0, -400, 100]].map(on), [Some(0), Some(1), Some(0)]);
        // Before there is a window: the first screen, wherever it stands in the list.
        assert_eq!((pick([0, 0, 1, 1], &[B, A]), pick(A, &[])), (Some(1), None));
    }

    #[test]
    fn the_interfaces_white_keeps_within_its_bounds() {
        assert_eq!(["80", " 300 ", "20", "9000", "bright", ""].map(as_white), [Some(80.0), Some(300.0), Some(80.0), Some(500.0), None, None]);
    }

    #[test]
    fn a_screen_that_says_nothing_usable_gets_usual_values() {
        assert_eq!(usable([0.0; 3], [None; 2]), [0.001, 1000.0, 1000.0]);
        assert_eq!(usable([0.01, 800.0, 400.0], [None; 2]), [0.01, 800.0, 400.0]);
        assert_eq!(usable([0.01, 800.0, 0.0], [None; 2]), [0.01, 800.0, 800.0]);
        assert_eq!(usable([f32::NAN, f32::INFINITY, 50.0], [None; 2]), [0.001, 1000.0, 1000.0]);
        assert_eq!(usable([0.01, 800.0, 700.0], [None, Some(600.0)]), [0.01, 600.0, 600.0]);
        assert_eq!(usable([0.01, 800.0, 700.0], [Some(0.0005), None]), [0.0005, 800.0, 700.0]);
    }

    #[test]
    fn only_a_screen_in_hdr_counts() {
        let mut screen = DXGI_OUTPUT_DESC1 { MaxLuminance: 800.0, MaxFullFrameLuminance: 400.0, MinLuminance: 0.01, ..Default::default() };
        assert!(range(&screen).unwrap_err().contains("not on in Windows"));
        screen.ColorSpace = DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
        assert!(range(&screen).is_ok());
    }

    #[test]
    fn windows_is_told_in_its_own_units() {
        let of = metadata([0.005, 1000.0, 400.0]);
        assert_eq!((of.MaxMasteringLuminance, of.MinMasteringLuminance, of.MaxContentLightLevel, of.MaxFrameAverageLightLevel), (1000, 50, 1000, 400));
        assert_eq!((of.RedPrimary, of.WhitePoint), ([35400, 14600], [15635, 16450]));
    }

    #[test]
    fn a_number_of_nits_is_kept_in_its_range() {
        let of = |text| nits(text, 80.0, 500.0);
        assert_eq!([None, Some("x"), Some(" 250 "), Some("20"), Some("9000")].map(of), [None, None, Some(250.0), Some(80.0), Some(500.0)]);
    }

    /// (Nothing in the tests turns it on.)
    #[test]
    fn without_the_setting_everything_is_as_it_was() {
        assert_eq!(asked(), None);
        assert_eq!(buffers(DXGI_FORMAT_R8G8B8A8_UNORM), DXGI_FORMAT_R8G8B8A8_UNORM);
    }
}
