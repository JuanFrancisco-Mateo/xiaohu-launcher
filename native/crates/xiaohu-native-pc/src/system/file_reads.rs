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
    _ = FIRST.set(first_bytes());
    let changed = windows_changed();
    CHANGED.store(changed, Relaxed);
    if changed {
        tracing::info!("files: another library in this process changes what is read: no unpacked textures are kept or taken from before");
    }
}

/// Mods are about to come: notes what is ours, and how Windows' functions begin.
pub(crate) fn before_mods() {
    _ = OWN.set(own());
    _ = BEFORE_MODS.set(begin_with());
}

/// How `ReadFile` (both of that name) and `NtReadFile` began when mods were about to come. ([`FIRST`] is from the very beginning: an overlay may have come between.)
static BEFORE_MODS: OnceLock<[[u8; 8]; 3]> = OnceLock::new();

fn begin_with() -> [[u8; 8]; 3] {
    let [called, outer] = first_bytes();
    let inner = begins()[0];
    // SAFETY: the code of a function of Windows', which can be read and stays where it is.
    [called, outer, if inner == 0 { [0; 8] } else { unsafe { (inner as *const [u8; 8]).read_volatile() } }]
}

/// Whether somebody has come with the mods, or behind them, who may change what is read: by a jump over the beginning of Windows' functions, or by another address of theirs.
/// Asked anew each time, for a mod may do that long after it was loaded. (Cheap.) Nothing without [`before_mods`]; and a scanner for viruses that was there before does not count.
/// Once yes it stays yes: what such a mod has shown the game until it took its hand out again nobody knows.
pub(crate) fn came_with_mods() -> bool {
    static CAME: AtomicBool = AtomicBool::new(false);
    let Some(was) = BEFORE_MODS.get() else { return false };
    if CAME.load(Relaxed) {
        return true;
    }
    let came = has_come(was, &begin_with(), has_another_address());
    if came && !CAME.swap(true, Relaxed) {
        tracing::info!("files: a mod, or what came with it, has a hand in how files are read: no unpacked textures are kept or taken from before");
    }
    came
}

fn has_come(was: &[[u8; 8]; 3], now: &[[u8; 8]; 3], another_address: bool) -> bool {
    another_address || was != now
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

/// Where `NtReadFile` and `ReadFile` begin. (Noughts: nobody found them.)
fn begins() -> [usize; 2] {
    static AT: OnceLock<[usize; 2]> = OnceLock::new();
    *AT.get_or_init(|| {
        // SAFETY: plain questions about two libraries of Windows' that stay loaded.
        unsafe {
            let inner = GetProcAddress(GetModuleHandleW(w!("ntdll.dll")), c"NtReadFile".as_ptr().cast());
            let outer = GetProcAddress(GetModuleHandleW(w!("kernelbase.dll")), c"ReadFile".as_ptr().cast());
            [inner.map_or(0, |at| at as usize), outer.map_or(0, |at| at as usize)]
        }
    })
}

/// Whether somebody has written a jump over the beginning of `NtReadFile` or `ReadFile`: then what is read may be changed, though no address is another one. (Cheap: it is asked for each
/// piece of an archive, so one who comes late is seen as well. A scanner for viruses may do the same. Then archives are unpacked as ever, and nothing else is different.)
pub(crate) fn is_written_over() -> bool {
    // SAFETY: the code of two functions of Windows', which can be read and stays where it is.
    let first = |at: usize| (at != 0).then(|| unsafe { (at as *const [u8; 4]).read_volatile() });
    let [inner, outer] = begins();
    !are_own(first(inner), first(outer)) || has_another_address() || FIRST.get().is_some_and(|was| *was != first_bytes())
}

/// How the two functions by the name of `ReadFile` began when Native did, before there was any mod. (Ours calls the one of `kernel32.dll`, which goes on to the other. And there are more
/// ways to write a jump than [`are_own`] knows.)
static FIRST: OnceLock<[[u8; 8]; 2]> = OnceLock::new();

fn first_bytes() -> [[u8; 8]; 2] {
    static CALLED: OnceLock<usize> = OnceLock::new();
    // SAFETY: a plain question about a library of Windows' that stays loaded.
    let called = *CALLED.get_or_init(|| unsafe { GetProcAddress(GetModuleHandleW(w!("kernel32.dll")), c"ReadFile".as_ptr().cast()) }.map_or(0, |at| at as usize));
    // SAFETY: the code of two functions of Windows', which can be read and stays where it is.
    [called, begins()[1]].map(|at| if at == 0 { [0; 8] } else { unsafe { (at as *const [u8; 8]).read_volatile() } })
}

/// Whether one of the addresses these functions are called by is somebody else's by now: one who came behind the last [`look_again`] has written no jump, and is seen only here.
fn has_another_address() -> bool {
    static SLOT: OnceLock<usize> = OnceLock::new();
    let slot = *SLOT.get_or_init(|| slot().map_or(0, |slot| slot as usize));
    let inner = begins()[0];
    // SAFETY: a place in the import table of a library of Windows' that stays loaded.
    let windows = slot != 0 && inner != 0 && unsafe { (slot as *const usize).read_volatile() } != inner;
    windows || is_in_ours()
}

/// How the two begin where nobody has a hand in them: the one with the number of what it asks Windows for, the other not with a jump.
fn are_own(inner: Option<[u8; 4]>, outer: Option<[u8; 4]>) -> bool {
    let is_jump = |first: [u8; 4]| matches!(first, [0xE9 | 0xEB, ..] | [0xFF, 0x25, ..] | [0x48, 0xFF, 0x25, _]);
    inner == Some([0x4C, 0x8B, 0xD1, 0xB8]) && outer.is_some_and(|first| !is_jump(first))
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
    fn a_jump_over_windows_own_reads_is_seen() {
        let (inner, outer) = (Some([0x4C, 0x8B, 0xD1, 0xB8]), Some([0x48, 0x89, 0x5C, 0x24]));
        assert!(are_own(inner, outer));
        for jump in [[0xE9, 1, 2, 3], [0xEB, 5, 0x90, 0x90], [0xFF, 0x25, 0, 0], [0x48, 0xFF, 0x25, 0]] {
            assert!(!are_own(inner, Some(jump)) && !are_own(Some(jump), outer), "{jump:x?}");
        }
        assert!(!are_own(None, outer) && !are_own(inner, None));
        // (On a PC with such a scanner it says yes.)
        println!("on this PC somebody has written over them: {}", is_written_over());
    }

    #[test]
    fn whoever_came_before_the_mods_is_none_of_them() {
        let (own, jump) = ([0x4C, 0x8B, 0xD1, 0xB8, 6, 0, 0, 0], [0xE9, 1, 2, 3, 4, 0, 0, 0]);
        let clean = [[1; 8], [2; 8], own];
        assert!(!has_come(&clean, &clean, false) && has_come(&clean, &clean, true));
        for i in 0..3 {
            let mut now = clean;
            now[i] = jump;
            assert!(has_come(&clean, &now, false), "a jump over the function {i}");
            assert!(!has_come(&now, &now, false), "one that was there already");
            // (A jump of any kind: also one over another's, and one that begins behind the fourth byte.)
            let mut later = now;
            later[i][7] = 9;
            assert!(has_come(&now, &later, false), "one more over the function {i}");
        }
    }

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
