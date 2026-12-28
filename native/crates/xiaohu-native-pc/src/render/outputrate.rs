//! How many pictures a second a screen shows, as Windows has it set, to the fraction: 59.94 is not 59. `EnumDisplaySettings` only has whole numbers,
//! and cuts 59.94, 74.97, 119.88 and 143.86. From Classic's `outputrate.rs` (GPL-3.0-or-later).
//!
//! Asked once for a screen, and again when Windows says that something about its screens changed ([`changed`]).
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::*;

static CHANGES: AtomicU64 = AtomicU64::new(0);

/// A screen came or went, or runs otherwise now.
pub(crate) fn changed() {
    CHANGES.fetch_add(1, Relaxed);
}

/// The rate of the screen a window is on (0: of the main one); none: Windows does not say.
pub(crate) fn of(window: usize) -> Option<f64> {
    static KNOWN: Mutex<Option<((usize, u64), f64)>> = Mutex::new(None);
    let which = if window == 0 { MONITOR_DEFAULTTOPRIMARY } else { MONITOR_DEFAULTTONEAREST };
    // SAFETY: a plain question; Windows takes any number for a window.
    let screen = unsafe { MonitorFromWindow(HWND(window as *mut _), which) };
    let key = (screen.0 as usize, CHANGES.load(Relaxed));
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((of, rate)) = *known
        && of == key
    {
        return Some(rate);
    }
    let rate = name(screen).and_then(|name| rate_of(&name));
    // (While screens are switched over Windows says nothing: it is asked again then.)
    *known = rate.map(|rate| (key, rate));
    rate
}

/// Which screen the game's window is on, and how often screens have changed: something else means that what was known of it may not hold any more.
pub(super) fn place() -> (usize, u64) {
    // SAFETY: a plain question; Windows takes any number for a window.
    let screen = unsafe { MonitorFromWindow(HWND(crate::system::window::handle().unwrap_or(0) as *mut _), MONITOR_DEFAULTTONEAREST) };
    (screen.0 as usize, CHANGES.load(Relaxed))
}

/// The rate of the screen the game's window is on, before there is one that of the main screen.
pub(crate) fn here() -> Option<f64> {
    of(crate::system::window::handle().unwrap_or(0))
}

/// Windows' name for a screen.
fn name(screen: HMONITOR) -> Option<[u16; 32]> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: the structure begins with a `MONITORINFO`, and says its whole size.
    unsafe { GetMonitorInfoW(screen, (&raw mut info).cast()) }.as_bool().then_some(info.szDevice)
}

fn same(a: &[u16; 32], b: &[u16; 32]) -> bool {
    let text = |name: &[u16; 32]| String::from_utf16_lossy(name.split(|&c| c == 0).next().unwrap_or_default());
    text(a).eq_ignore_ascii_case(&text(b))
}

fn rate_of(name: &[u16; 32]) -> Option<f64> {
    let (mut paths, mut modes) = (0u32, 0u32);
    // SAFETY: Windows says how many of each there are, and is told how much room there is.
    let all = unsafe {
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes).ok().ok()?;
        let mut all = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut ways = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths, all.as_mut_ptr(), &mut modes, ways.as_mut_ptr(), None).ok().ok()?;
        all.truncate(paths as usize);
        all
    };
    let path = all.into_iter().find(|path| {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            },
            ..Default::default()
        };
        // SAFETY: the structure its header names, which lives for the call.
        unsafe { DisplayConfigGetDeviceInfo((&raw mut source).cast()) == 0 && same(&source.viewGdiDeviceName, name) }
    })?;
    rate(path.targetInfo.refreshRate.Numerator, path.targetInfo.refreshRate.Denominator)
}

fn rate(numerator: u32, denominator: u32) -> Option<f64> {
    // (Windows says 0 or 1 where it does not know.)
    (denominator != 0).then(|| f64::from(numerator) / f64::from(denominator)).filter(|&hz| hz > 1.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_is_found_by_its_name_and_its_rate_is_a_fraction() {
        let name = |text: &str| {
            let mut name = [0u16; 32];
            name.iter_mut().zip(text.encode_utf16()).for_each(|(to, c)| *to = c);
            name
        };
        assert!(same(&name(r"\.\DISPLAY1"), &name(r"\.\display1")));
        assert!(!same(&name(r"\.\DISPLAY1"), &name(r"\.\DISPLAY12")));
        assert_eq!([(60_000, 1001), (144, 1), (0, 1), (60, 0), (1, 1)].map(|(n, d)| rate(n, d).map(|hz| (hz * 100.0).round())), [Some(5994.0), Some(14400.0), None, None, None]);
    }
}
