//! Xiaohu Native's own addition: what the program that TrueKeys is linked into gives it. Its files lie in that program's folder, not in the game's; the
//! mouse and the keys are left alone while a panel of that program is open; and what it writes goes into that program's log as well.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicPtr, AtomicU8, AtomicUsize, Ordering};

use crate::lock::Lock;

static FOLDER: Lock<Option<Vec<u16>>> = Lock::new(None);
static HELD_OUT: AtomicUsize = AtomicUsize::new(0);
static SAYS: AtomicUsize = AtomicUsize::new(0);

/// Before anything else of TrueKeys. `folder` ends with a backslash.
pub fn set(folder: Vec<u16>, held_out: fn() -> bool, says: fn(&str)) {
    *FOLDER.lock() = Some(folder);
    HELD_OUT.store(held_out as usize, Ordering::Release);
    SAYS.store(says as usize, Ordering::Release);
}

pub(crate) fn folder() -> Option<Vec<u16>> {
    FOLDER.lock().clone()
}

/// Whom to tell what turns the camera (Xiaohu Native's Frame Warp foretells from it where the player will look).
pub struct Camera {
    /// The game's look ran on this input block, at this time of the engine's (milliseconds).
    pub looked: fn(usize, u32),
    /// The mouse moved by so many counts (right, down) while they are the camera's.
    pub counts: fn(i32, i32),
    /// The camera took all of them so far; by so many radians (right, up) one turns it now.
    pub taken: fn([f32; 2]),
    /// Those it did not take are lost.
    pub dropped: fn(),
}

static CAMERA: AtomicPtr<Camera> = AtomicPtr::new(core::ptr::null_mut());

pub fn tell_of_camera(to: &'static Camera) {
    CAMERA.store(core::ptr::from_ref(to).cast_mut(), Ordering::Release);
}

pub fn camera() -> Option<&'static Camera> {
    // SAFETY: null, or what [`tell_of_camera`] was given, which stays and is never changed.
    unsafe { CAMERA.load(Ordering::Acquire).as_ref() }
}

/// A panel of the program has the mouse and the keys.
pub fn held_out() -> bool {
    let f = HELD_OUT.load(Ordering::Acquire);
    // SAFETY: only ever a `fn() -> bool` ([`set`]).
    f != 0 && unsafe { core::mem::transmute::<usize, fn() -> bool>(f)() }
}

/// For each letter of a US keyboard, how far from it in the alphabet the one is that this keyboard has at its place (0: the same one), and how
/// often that changed.
static LETTERS: [AtomicU8; 26] = [const { AtomicU8::new(0) }; 26];
static LETTERS_CHANGED: AtomicUsize = AtomicUsize::new(0);

/// This keyboard has these letters at the places of a US one's A to Z.
pub fn set_letters(letters: &[u8; 26]) {
    for ((at, letter), us) in LETTERS.iter().zip(letters).zip(b'A'..) {
        at.store(letter.wrapping_sub(us), Ordering::Relaxed);
    }
    LETTERS_CHANGED.fetch_add(1, Ordering::Release);
}

/// The key this keyboard has at the place of `key` on a US one.
pub fn letter_here(key: u16) -> u16 {
    match key {
        0x41..=0x5A => u16::from((key as u8).wrapping_add(LETTERS[usize::from(key - 0x41)].load(Ordering::Relaxed))),
        _ => key,
    }
}

/// Whether the letters changed since this was last asked with `seen`.
pub fn letters_changed(seen: &AtomicUsize) -> bool {
    let now = LETTERS_CHANGED.load(Ordering::Acquire);
    seen.swap(now, Ordering::Relaxed) != now
}

pub fn says(line: &str) {
    let f = SAYS.load(Ordering::Acquire);
    if f != 0 {
        // SAFETY: only ever a `fn(&str)` ([`set`]).
        unsafe { core::mem::transmute::<usize, fn(&str)>(f)(line) }
    }
}
