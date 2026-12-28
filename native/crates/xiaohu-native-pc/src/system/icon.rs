//! The icon of the engine's windows, and so of their buttons on the taskbar: the program's own (`assets/xiaohu.ico` of the repository, which
//! `xiaohu-native.exe` has too), as Classic's window has it.
use windows_sys::Win32::Foundation::{HWND, WPARAM};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconFromResourceEx, ICON_BIG, ICON_SMALL, LR_DEFAULTCOLOR, PostMessageW, SM_CXICON, SM_CXSMICON, WM_SETICON};

const FILE: &[u8] = include_bytes!("../../../../../assets/xiaohu.ico");

/// The pictures in an icon file, each with how wide it is.
fn pictures(file: &[u8]) -> Vec<(u32, &[u8])> {
    let word = |at: usize| Some(u16::from_le_bytes(file.get(at..at + 2)?.try_into().ok()?) as usize);
    let long = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?) as usize);
    let one = |i: usize| {
        let at = 6 + 16 * i;
        // (Nought means 256.)
        let wide = match *file.get(at)? {
            0 => 256,
            n => u32::from(n),
        };
        let (size, from) = (long(at + 8)?, long(at + 12)?);
        Some((wide, file.get(from..from.checked_add(size)?)?))
    };
    (0..word(4).unwrap_or(0)).filter_map(one).collect()
}

/// Which of them to make smaller to `want`: the smallest that is not smaller, else the largest there is.
fn nearest<'a>(all: &[(u32, &'a [u8])], want: u32) -> Option<&'a [u8]> {
    let larger = all.iter().filter(|p| p.0 >= want).min_by_key(|p| p.0);
    larger.or_else(|| all.iter().max_by_key(|p| p.0)).map(|p| p.1)
}

/// The icon `want` pixels wide. (It is never destroyed: the windows have it for as long as the program runs.)
fn icon(want: u32) -> Option<isize> {
    const VERSION: u32 = 0x0003_0000;
    let picture = nearest(&pictures(FILE), want)?;
    // SAFETY: one picture of an icon file, as long as is said.
    let icon = unsafe { CreateIconFromResourceEx(picture.as_ptr(), picture.len() as u32, 1, VERSION, want as i32, want as i32, LR_DEFAULTCOLOR) };
    (!icon.is_null()).then_some(icon as isize)
}

/// The window gets it, in both of its sizes.
pub(crate) fn dress(window: HWND) {
    // SAFETY: plain questions; Windows takes any number for a window.
    let sizes = unsafe {
        let dpi = GetDpiForWindow(window).max(96);
        [SM_CXICON, SM_CXSMICON].map(|which| GetSystemMetricsForDpi(which, dpi).max(16) as u32)
    };
    for (which, size) in [ICON_BIG, ICON_SMALL].into_iter().zip(sizes) {
        match icon(size) {
            // SAFETY: posted, not sent: the engine's thread has the window and may be at work.
            Some(icon) => _ = unsafe { PostMessageW(window, WM_SETICON, which as WPARAM, icon) },
            None => tracing::warn!("window: Windows makes no icon {size} pixels wide of ours"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_programs_icon_is_there_in_every_size_a_screen_wants() {
        let all = pictures(FILE);
        assert!(all.len() > 1 && all.iter().any(|p| p.0 == 256), "{:?}", all.iter().map(|p| p.0).collect::<Vec<_>>());
        assert!([16, 20, 24, 32, 40, 48, 64, 96].iter().all(|&n| icon(n).is_some()));
        assert!(pictures(&FILE[..20]).is_empty() && pictures(&[]).is_empty());
    }

    #[test]
    fn a_larger_picture_is_made_smaller_before_a_smaller_one_is_made_larger() {
        let all = [(16, &[1u8][..]), (32, &[2]), (256, &[3])];
        assert_eq!([16, 20, 33, 300].map(|n| nearest(&all, n).unwrap()[0]), [1, 2, 3, 3]);
        assert!(nearest(&[], 16).is_none());
    }
}
