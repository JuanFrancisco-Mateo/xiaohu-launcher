//! Whether the menu of VISE is open (docs/VISE.md): then the player's hands are its, and not the game's.
//!
//! Only where VISE was loaded ([`crate::set_vise_enabled`]); for everybody else a frame reads one flag here. VISE's menu is a plugin
//! (`vise-menu.asi`) that says so itself since version 1.1 of its table for other plugins. It can be taken out and loaded anew while the game runs, so
//! nothing of it is kept from one frame to the next.
//!
//! By AryanPatelx (pull request 15), changed here.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleExW, GetProcAddress};

/// `vise-menu.asi`, as Windows takes names.
const MENU: [u16; 14] = {
    let (name, mut wide, mut i) = (b"vise-menu.asi\0", [0; 14], 0);
    while i < wide.len() {
        wide[i] = name[i] as u16;
        i += 1;
    }
    wide
};
/// So long nobody looks again after a frame that found no menu: the question goes through the lock of Windows' loader.
const ABSENT: Duration = Duration::from_millis(500);

static ENABLED: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(false);

type IsOpen = unsafe extern "C" fn() -> i32;
type GetTable = unsafe extern "C" fn() -> *const Table;

/// The beginning of the menu's table `vise_menu_ext_v1`; later versions only add to its end.
#[repr(C)]
struct Table {
    size: u32,
    major: u16,
    minor: u16,
    _since_1_0: [usize; 6],
    is_open: Option<IsOpen>,
}

const _: () = assert!(size_of::<Table>() == 64 && std::mem::offset_of!(Table, is_open) == 56);

/// The menu's own answer, if its table is one that has it.
///
/// # Safety
/// `table` is null or points at a table that is as long as it says.
unsafe fn answer_of(table: *const Table) -> Option<IsOpen> {
    if table.is_null() {
        return None;
    }
    // SAFETY: the caller's; the first eight bytes are in every version, and the rest is read only if the table says it is there.
    unsafe {
        let (size, major, minor) = ((&raw const (*table).size).read(), (&raw const (*table).major).read(), (&raw const (*table).minor).read());
        (major == 1 && minor >= 1 && size as usize >= size_of::<Table>()).then(|| (&raw const (*table).is_open).read())?
    }
}

/// What a frame remembers for the next.
struct Looked {
    /// No menu was there: not before this again.
    next: Option<Instant>,
    /// It was said that the menu does not tell.
    said: bool,
}

static LOOKED: Mutex<Looked> = Mutex::new(Looked { next: None, said: false });

impl Looked {
    fn look(&mut self, now: Instant) -> bool {
        if self.next.is_some_and(|next| now < next) {
            return false;
        }
        let mut menu: HMODULE = std::ptr::null_mut();
        // SAFETY: a name that ends in nought, and room for the handle. The library cannot go before it is let go of below.
        if unsafe { GetModuleHandleExW(0, MENU.as_ptr(), &mut menu) } == 0 {
            *self = Looked { next: Some(now + ABSENT), said: false };
            return false;
        }
        self.next = None;
        // SAFETY: the library is held, and the two functions are as VISE declares them; it may be asked from any thread.
        let open = unsafe {
            let table = GetProcAddress(menu, c"vise_menu_get_ext_v1".as_ptr().cast())
                .map(|get| std::mem::transmute::<unsafe extern "system" fn() -> isize, GetTable>(get)());
            let open = table.and_then(|table| answer_of(table)).map(|is_open| is_open() != 0);
            FreeLibrary(menu);
            open
        };
        if open.is_none() && !std::mem::replace(&mut self.said, true) {
            tracing::warn!("mods: this version of VISE's menu does not say when it is open: the game hears what is pressed for it");
        }
        open.unwrap_or(false)
    }
}

/// VISE was loaded, and its menu is to be asked.
pub(crate) fn set_enabled(on: bool) {
    ENABLED.store(on, Relaxed);
}

/// Whether the menu was open as this frame began. From any thread.
pub(crate) fn open() -> bool {
    OPEN.load(Relaxed)
}

/// Looks once, as a frame begins and before anything of it is read.
pub(crate) fn frame() {
    if !ENABLED.load(Relaxed) {
        return;
    }
    let began = Instant::now();
    let open = LOOKED.lock().unwrap_or_else(PoisonError::into_inner).look(began);
    // (The one call into a mod that a frame of ours makes.)
    xiaohu_native_loader::mod_cost::called(began);
    if OPEN.swap(open, Relaxed) != open {
        tracing::debug!("input: VISE's menu is {}", if open { "open and has the input" } else { "closed" });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" fn is_open() -> i32 {
        1
    }

    fn table(size: u32, major: u16, minor: u16, is_open: Option<IsOpen>) -> Table {
        Table { size, major, minor, _since_1_0: [0; 6], is_open }
    }

    #[test]
    fn a_table_is_asked_only_if_it_has_the_answer() {
        let has = |table: Table| unsafe { answer_of(&raw const table) }.is_some_and(|is_open| unsafe { is_open() } == 1);
        assert!(has(table(64, 1, 1, Some(is_open))) && has(table(144, 1, 2, Some(is_open))));
        assert!(!has(table(64, 2, 1, Some(is_open))), "another table altogether");
        assert!(!has(table(64, 1, 0, Some(is_open))) && !has(table(56, 1, 1, Some(is_open))), "from before there was an answer");
        assert!(!has(table(64, 1, 1, None)));
        assert!(unsafe { answer_of(std::ptr::null()) }.is_none());
    }

    #[test]
    fn without_the_menu_it_is_closed_and_seldom_looked_for() {
        // (Its own, not the frame's: other tests ask whether something has the input.)
        let mut looked = Looked { next: None, said: false };
        let now = Instant::now();
        assert!(!looked.look(now));
        assert_eq!(looked.next, Some(now + ABSENT));
        assert!(!looked.look(now + ABSENT / 2));
        assert_eq!(looked.next, Some(now + ABSENT), "not looked for in between");
        assert!(!looked.look(now + ABSENT));
        assert_eq!(looked.next, Some(now + ABSENT * 2));
        assert!(!open());
    }

    #[test]
    fn the_name_is_the_menus() {
        assert_eq!(String::from_utf16_lossy(&MENU), "vise-menu.asi\0");
    }
}
