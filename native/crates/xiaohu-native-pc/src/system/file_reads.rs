//! Whether somebody else in this process has a hand in what is read from files.
//!
//! Such a library puts a function of its own where `kernelbase.dll` keeps the address of `NtReadFile`, through which every `ReadFile` goes, or where this
//! library of ours keeps those of `CreateFileW` and `ReadFile`, and changes what was read before it returns. It can do that only to a read that has ended by
//! then, as all of ours have (`files.rs`). With one there, textures kept from a start without it, or with it, are left alone. (An overlay may be there from
//! the start; mods come later, and are looked for again: [`look_again`].)

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW, GetModuleHandleW, GetProcAddress,
};
use windows_sys::core::w;

static CHANGED: AtomicBool = AtomicBool::new(false);
/// Where this library keeps the addresses of the functions it opens and reads files with, and which they were before there were mods.
static OWN: OnceLock<Vec<(usize, usize)>> = OnceLock::new();

/// Somebody changes what is read ([`look`]).
pub(crate) fn changed() -> bool {
    CHANGED.load(Relaxed)
}

/// Whether `NtReadFile` is somebody else's.
fn windows_changed() -> bool {
    // SAFETY: plain questions; the slot is one of a library that stays loaded.
    unsafe {
        let Some(slot) = slot() else { return false };
        GetProcAddress(GetModuleHandleW(w!("ntdll.dll")), c"NtReadFile".as_ptr().cast()).is_some_and(|own| slot.read_volatile() != own as usize)
    }
}

/// Looks for one, before anything is read.
pub(crate) fn look() {
    let changed = windows_changed();
    CHANGED.store(changed, Relaxed);
    if changed {
        tracing::info!("files: another library in this process changes what is read: no unpacked textures are kept or taken from before");
    }
}

/// Mods are about to come: notes what is ours.
pub(crate) fn before_mods() {
    _ = OWN.set(own());
}

/// Looks for one among the mods, which may take a while to do so: when they are in, and again before the game opens its first texture file. (Nothing
/// without [`before_mods`].)
pub(crate) fn look_again() {
    if let Some(own) = OWN.get()
        && !changed()
        && (windows_changed() || is_another(own))
        && !CHANGED.swap(true, Relaxed)
    {
        tracing::info!("files: a mod changes what is read: each read is done by itself, and no unpacked textures are kept or taken from before");
    }
}

/// Whether a mod has put itself before the functions this library opens and reads files with. It means the game's files then, and may show longer ones.
pub(crate) fn is_in_ours() -> bool {
    OWN.get().is_some_and(|own| is_another(own))
}

/// Whether one of these places has another address by now.
fn is_another(own: &[(usize, usize)]) -> bool {
    // SAFETY: places in the import table of this library, which stays loaded (or a test's own words).
    own.iter().any(|&(place, was)| unsafe { (place as *const usize).read_volatile() } != was)
}

/// The places where this library keeps the addresses of `CreateFileW` and `ReadFile`, with what is there.
fn own() -> Vec<(usize, usize)> {
    let mut library = std::ptr::null_mut();
    let mut found = Vec::new();
    // SAFETY: asks whose an address of our own is; that library is there for good, and its headers and import table say what is in it.
    unsafe {
        let how = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        if GetModuleHandleExW(how, own as *const () as *const u16, &mut library) == 0 || library.is_null() {
            return found;
        }
        let base = library as usize;
        let word = |at: usize| ((base + at) as *const u32).read_unaligned() as usize;
        let text = |at: usize| std::ffi::CStr::from_ptr((base + at) as *const _).to_bytes();
        // (As in [`slot`].)
        let mut entry = word(word(0x3C) + 0x90);
        while entry != 0 && word(entry + 12) != 0 {
            let (names, places) = (word(entry), word(entry + 16));
            if names != 0 && is_of_files(text(word(entry + 12))) {
                for i in 0.. {
                    let name = ((base + names) as *const u64).add(i).read_unaligned();
                    if name == 0 {
                        break;
                    }
                    if name >> 63 == 0 && [&b"CreateFileW"[..], b"ReadFile"].contains(&text(name as usize + 2)) {
                        let place = ((base + places) as *const usize).add(i);
                        found.push((place as usize, place.read_volatile()));
                    }
                }
            }
            entry += 20;
        }
    }
    found
}

/// Whether Windows has its functions for files under this name.
fn is_of_files(library: &[u8]) -> bool {
    let library = library.to_ascii_lowercase();
    library == b"kernel32.dll" || library == b"kernelbase.dll" || library.starts_with(b"api-ms-win-core-")
}

/// Where `kernelbase.dll` keeps the address of `NtReadFile`.
pub(crate) fn slot() -> Option<*mut usize> {
    // SAFETY: a library of Windows' that is loaded for good, whose headers and import table say what is in it.
    unsafe {
        let base = GetModuleHandleW(w!("kernelbase.dll")) as usize;
        if base == 0 {
            return None;
        }
        let word = |at: usize| ((base + at) as *const u32).read_unaligned() as usize;
        let text = |at: usize| std::ffi::CStr::from_ptr((base + at) as *const _).to_bytes();
        // (A 64-bit header's second directory; entries of five words: the names, two we do not need, the library's name, the addresses.)
        let mut entry = word(word(0x3C) + 0x90);
        while entry != 0 && word(entry + 12) != 0 {
            let (names, places) = (word(entry), word(entry + 16));
            if names != 0 && text(word(entry + 12)).eq_ignore_ascii_case(b"ntdll.dll") {
                for i in 0.. {
                    let name = ((base + names) as *const u64).add(i).read_unaligned();
                    if name == 0 {
                        break;
                    }
                    // (By name, not by number; the name stands behind two bytes.)
                    if name >> 63 == 0 && text(name as usize + 2) == b"NtReadFile" {
                        return Some(((base + places) as *mut usize).add(i));
                    }
                }
            }
            entry += 20;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mod_in_our_own_reads_is_seen() {
        assert!(is_of_files(b"KERNEL32.dll") && is_of_files(b"api-ms-win-core-file-l1-1-0.dll") && !is_of_files(b"ntdll.dll"));
        let ours = own();
        assert!(ours.len() >= 2 && !is_another(&ours), "this program opens and reads files: {ours:x?}");
        let mut words = [1usize, 2];
        let noted = words.each_ref().map(|word| (std::ptr::from_ref(word) as usize, *word));
        assert!(!is_another(&noted));
        words[1] = 3;
        std::hint::black_box(&mut words);
        assert!(is_another(&noted));
    }
}
