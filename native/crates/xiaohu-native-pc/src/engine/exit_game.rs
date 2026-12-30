//! "Exit Game" in the game's own pause menu, which ends the game as closing its window does
//! (`XIAOHU_NATIVE_EXIT_GAME=1`; off by itself until a run has shown the row, its question and a clean end: the menu stays as on a console, and
//! the sidebar's own entry ends the game).
//!
//! The pause menu already has the row, its localized strings in every language, and its confirmation dialog.
//! When it opens, it checks the platform (+0x2356CC2, `mov edx, r14d`) and passes the result to the row's
//! visibility setter (+0x23AD380); here the answer is forced to 1. Once the player confirms, the menu raises
//! the `EXIT_GAME` script event, which a console leaves to its system. The function pointer that receives
//! script events (+0x62F1010) is redirected here to handle `EXIT_GAME` and pass every other event on.
//!
//! The pointer, target function, visibility setter, and platform-check call are all verified byte-for-byte
//! before anything is written: the row only shows if choosing it works.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};

/// The pointer to the function that takes script events, that function, and how it begins.
const EVENT_SLOT: usize = 0x062f_1010;
const ENTER: usize = 0x027d_d320;
const ENTER_CODE: [u8; 11] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x38, 0x48, 0x8d, 0x7c, 0x24, 0x20];
/// Where an event's state holds the hash of its name.
const HASH_AT: usize = 0x20;

/// `mov edx, r14d; call` the setter below: whether the row is shown.
const ARGUMENT: usize = 0x0235_6cc2;
const ARGUMENT_CODE: [u8; 8] = [0x44, 0x89, 0xf2, 0xe8, 0xb6, 0x66, 0x05, 0x00];
/// `mov dl, 1; nop`, and the same call.
const ALWAYS: [u8; 8] = [0xb2, 0x01, 0x90, 0xe8, 0xb6, 0x66, 0x05, 0x00];
/// `add rcx, 12; mov r8d, "pause_menu"; jmp` to the visibility setter.
const SETTER: usize = 0x023a_d380;
const SETTER_CODE: [u8; 15] = [0x48, 0x83, 0xc1, 0x0c, 0x41, 0xb8, 0xd2, 0x6a, 0xc4, 0x01, 0xe9, 0xb1, 0xfe, 0xff, 0xff];

/// The hash of `EXIT_GAME`.
const EXIT_GAME: u32 = 0xf352_993a;

type Enter = unsafe extern "system" fn(*mut u8);
/// The engine's own function for script events.
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// Whether the native pause-menu Exit Game row was installed cleanly.
static INSTALLED: AtomicBool = AtomicBool::new(false);

pub(crate) fn installed() -> bool {
    INSTALLED.load(Acquire)
}

fn wanted_of(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// Whether the event was the player's wish to leave, which then ends the game and does not reach the engine.
fn taken(hash: u32, end: impl FnOnce(&str)) -> bool {
    let ours = hash == EXIT_GAME;
    if ours {
        end("the player chose Exit Game in the pause menu");
    }
    ours
}

unsafe extern "system" fn entered(state: *mut u8) {
    if state.is_null() {
        return;
    }
    // SAFETY: the engine's state of an event, which its own function reads there too.
    let hash = unsafe { state.add(HASH_AT).cast::<u32>().read_unaligned() };
    if taken(hash, crate::system::end) {
        return;
    }
    let original = ORIGINAL.load(Acquire);
    if original != 0 {
        // SAFETY: the function that was in the pointer's place, with what the engine called us with.
        unsafe { std::mem::transmute::<usize, Enter>(original)(state) };
    }
}

/// # Safety
/// `at` can be read as `N` bytes.
unsafe fn is<const N: usize>(at: usize, code: &[u8; N]) -> bool {
    // SAFETY: by contract.
    unsafe { (at as *const [u8; N]).read_unaligned() == *code }
}

/// Both changes, or none.
///
/// # Safety
/// A program as large as this build's is mapped at `base` and nothing of it runs yet.
unsafe fn put(base: usize) -> Result<(), String> {
    let enter = base + ENTER;
    // SAFETY: by contract; all of these are in the program.
    let differs = unsafe {
        [
            ("the pointer for script events", !is(base + EVENT_SLOT, &enter.to_le_bytes())),
            ("the function for script events", !is(enter, &ENTER_CODE)),
            ("the setter of the row", !is(base + SETTER, &SETTER_CODE)),
            ("the menu's question for the platform", !is(base + ARGUMENT, &ARGUMENT_CODE)),
        ]
    };
    if let Some((what, _)) = differs.iter().find(|(_, differs)| *differs) {
        return Err(format!("{what} is not as in this build"));
    }
    ORIGINAL.store(enter, Release);
    let (theirs, ours) = (enter.to_le_bytes(), (entered as *const () as usize).to_le_bytes());
    // SAFETY: the bytes were compared, and nothing runs yet.
    unsafe {
        xiaohu_native_loader::patch(base + EVENT_SLOT, &theirs, &ours).map_err(|e| format!("the pointer for script events: {e}"))?;
        if let Err(e) = xiaohu_native_loader::patch(base + ARGUMENT, &ARGUMENT_CODE, &ALWAYS) {
            let _ = xiaohu_native_loader::patch(base + EVENT_SLOT, &ours, &theirs);
            return Err(format!("the menu's question for the platform: {e}"));
        }
    }
    INSTALLED.store(true, Release);
    Ok(())
}

/// Without it the menu stays as it is.
///
/// # Safety
/// As [`super::install`].
pub(super) unsafe fn install(base: usize) {
    // SAFETY: by contract.
    unsafe { install_if(wanted_of(std::env::var("XIAOHU_NATIVE_EXIT_GAME").ok().as_deref()), base) };
}

/// # Safety
/// As [`put`].
unsafe fn install_if(wanted: bool, base: usize) {
    if !wanted {
        INSTALLED.store(false, Release);
        return tracing::info!("the engine: no native Exit Game in the pause menu (XIAOHU_NATIVE_EXIT_GAME=1: with it)");
    }
    // SAFETY: by contract.
    match unsafe { put(base) } {
        Ok(()) => tracing::info!("the engine: Exit Game in the pause menu ends the game (XIAOHU_NATIVE_EXIT_GAME)"),
        Err(why) => {
            INSTALLED.store(false, Release);
            tracing::warn!("the engine: no native Exit Game in the pause menu: {why}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// [`ORIGINAL`] and [`INSTALLED`] are shared across tests.
    static ALONE: Mutex<()> = Mutex::new(());

    /// The places of the program; the rest is never touched.
    fn program() -> Vec<u8> {
        let mut image = vec![0u8; EVENT_SLOT + 8];
        let enter = image.as_ptr() as usize + ENTER;
        image[EVENT_SLOT..].copy_from_slice(&enter.to_le_bytes());
        image[ENTER..][..ENTER_CODE.len()].copy_from_slice(&ENTER_CODE);
        image[SETTER..][..SETTER_CODE.len()].copy_from_slice(&SETTER_CODE);
        image[ARGUMENT..][..ARGUMENT_CODE.len()].copy_from_slice(&ARGUMENT_CODE);
        image
    }

    /// The pointer and the call, as they are now.
    fn now(image: &[u8]) -> (usize, [u8; 8]) {
        let base = image.as_ptr() as usize;
        // SAFETY: in the test's own memory.
        unsafe { (((base + EVENT_SLOT) as *const usize).read_unaligned(), ((base + ARGUMENT) as *const [u8; 8]).read_volatile()) }
    }

    fn hash(text: &str) -> u32 {
        let mut h = 0u32;
        for b in text.bytes() {
            h = h.wrapping_add(b.to_ascii_lowercase().into());
            h = h.wrapping_add(h << 10);
            h ^= h >> 6;
        }
        h = h.wrapping_add(h << 3);
        h ^= h >> 11;
        h.wrapping_add(h << 15)
    }

    #[test]
    fn the_numbers_are_those_of_their_names() {
        assert_eq!(hash("EXIT_GAME"), EXIT_GAME);
        assert_eq!(SETTER_CODE[4..6], [0x41, 0xb8]);
        assert_eq!(SETTER_CODE[6..10], hash("pause_menu").to_le_bytes());
    }

    #[test]
    fn only_the_answer_changes_not_the_call() {
        assert_eq!(ALWAYS[..3], [0xb2, 1, 0x90]);
        assert_eq!(ALWAYS[3..], ARGUMENT_CODE[3..]);
        let to = i32::from_le_bytes(ALWAYS[4..].try_into().unwrap());
        assert_eq!((ARGUMENT + 8).wrapping_add_signed(to as isize), SETTER);
    }

    #[test]
    fn it_goes_into_this_build_once() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        INSTALLED.store(false, Release);
        let image = program();
        let base = image.as_ptr() as usize;
        // SAFETY: the test's own memory, of which nothing runs.
        unsafe { install_if(true, base) };
        let after = (entered as *const () as usize, ALWAYS);
        assert_eq!(now(&image), after);
        assert_eq!(ORIGINAL.load(Acquire), base + ENTER);
        assert!(installed());
        // SAFETY: as above.
        assert!(unsafe { put(base) }.is_err());
        assert_eq!(now(&image), after);
        INSTALLED.store(false, Release);
    }

    #[test]
    fn switched_off_nothing_is_written() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let image = program();
        let before = now(&image);
        for off in ["0", "0 ", "off", "false", "no"] {
            assert!(!wanted_of(Some(off)), "{off:?}");
            // SAFETY: the test's own memory, of which nothing runs.
            unsafe { install_if(wanted_of(Some(off)), image.as_ptr() as usize) };
            assert_eq!(now(&image), before, "{off:?}");
            assert!(!installed());
        }
        assert!(!wanted_of(None) && !wanted_of(Some("")), "off by itself");
        assert!(["1", " On ", "true", "yes"].iter().all(|on| wanted_of(Some(on))));
    }

    #[test]
    fn any_other_byte_leaves_the_program_alone() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut image = program();
        let places = [(EVENT_SLOT, 8), (ENTER, ENTER_CODE.len()), (SETTER, SETTER_CODE.len()), (ARGUMENT, ARGUMENT_CODE.len())];
        for at in places.into_iter().flat_map(|(at, bytes)| at..at + bytes) {
            image[at] ^= 1;
            let before = now(&image);
            // SAFETY: the test's own memory, of which nothing runs.
            assert!(unsafe { put(image.as_ptr() as usize) }.is_err(), "+{at:#x}");
            assert_eq!(now(&image), before, "+{at:#x}");
            image[at] ^= 1;
        }
    }

    #[test]
    fn only_exit_game_ends_the_game() {
        let mut said = Vec::new();
        assert!(taken(EXIT_GAME, |why| said.push(why.to_owned())));
        assert_eq!(said, ["the player chose Exit Game in the pause menu"]);
        for other in [0, 1, EXIT_GAME - 1, EXIT_GAME + 1, EXIT_GAME ^ 0x8000_0000, hash("pause_menu"), u32::MAX] {
            assert!(!taken(other, |_| panic!("{other:#x} ended the game")));
        }
    }

    #[test]
    fn every_other_event_reaches_the_engine() {
        static SEEN: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn theirs(state: *mut u8) {
            SEEN.store(state as usize, Release);
        }
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut state = [0u8; HASH_AT + 4];
        state[HASH_AT..].copy_from_slice(&(EXIT_GAME ^ 1).to_le_bytes());
        ORIGINAL.store(theirs as *const () as usize, Release);
        // SAFETY: an event's state as far as ours reads it.
        unsafe { entered(state.as_mut_ptr()) };
        ORIGINAL.store(0, Release);
        assert_eq!(SEEN.load(Acquire), state.as_ptr() as usize);
    }
}
