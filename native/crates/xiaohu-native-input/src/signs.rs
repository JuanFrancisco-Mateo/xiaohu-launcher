//! Whether something has the screen in place of play, for what must not lie over it: a notice of a trophy won.
//!
//! The game keeps stacks of input contexts, one for each thing that takes keys now, and the top of each says what that is: Photo Mode, the map, a shop, a
//! cutscene, a script that has taken the controls away. Nothing is changed and no hook is needed. What the game could let go of meanwhile is read in the
//! way that fails and does not crash. (Places and names from Classic's `mousehook.rs` and `moment_feed.rs`, GPL-3.0-or-later.)

/// The player's controls, and in them the stacks: how many, then for each how many contexts it holds and where they are. A context there is 16 bytes and
/// begins with its place in the table of records.
const CONTROLS: usize = 0x0AB7_78D0;
const STACKS: u64 = 0x0F44;
const STACK: u64 = 0x0F6C;
const STACK_BYTES: u64 = 0x60;
const TABLE: u64 = 0x27D8;
const RECORD_BYTES: u64 = 0x98;
const RECORD_HASH: u64 = 0x84;
const MOST: u32 = 64;
/// So many under the top one are looked at: what a warning lies on is not over.
const BELOW: u32 = 7;

/// The game's hash of a name (one-at-a-time, of small letters).
const fn named(name: &str) -> u32 {
    let (bytes, mut hash, mut i) = (name.as_bytes(), 0u32, 0);
    while i < bytes.len() {
        hash = hash.wrapping_add(bytes[i].to_ascii_lowercase() as u32);
        hash = hash.wrapping_add(hash << 10);
        hash ^= hash >> 6;
        i += 1;
    }
    hash = hash.wrapping_add(hash << 3);
    hash ^= hash >> 11;
    hash.wrapping_add(hash << 15)
}

/// The group of a cutscene's contexts, which has no names.
const CUTSCENES: [u32; 4] = [0xC7F3_B67E, 0xE4CC_AC93, 0x06A2_084F, 0x7191_72B0];
const PHOTO: [u32; 3] = [named("PhotoMode"), named("CellPhoneCamera"), named("CellPhoneCameraThirdPerson")];
/// The game's screens that let the mouse go, its map, and its page of photos.
const MENUS: [u32; 16] = [
    named("ShopMenu"),
    named("GenericMenu"),
    named("StorageManagementMenu"),
    named("TaskLogMenu"),
    named("ATM_UI"),
    named("LaptopUI"),
    named("SocialMenu"),
    named("ReadOverlayMenu"),
    named("ShootingRangeMenu"),
    named("ArcadeGameMenuUi"),
    named("StatusFeedMessage"),
    named("FrontendMenu"),
    named("Map"),
    named("PhotoFeed"),
    named("PhotoFeedFullscreen"),
    named("PhotoFeedOptions"),
];
const NO_CONTROL: u32 = named("NoPlayerControl");

/// What a context is, if it is none of play. `covered`: another lies on it.
fn sign(context: u32, covered: bool) -> Option<&'static str> {
    match context {
        c if PHOTO.contains(&c) => Some("a camera"),
        c if CUTSCENES.contains(&c) => Some("a cutscene"),
        // (The bottom of a stack may stay for ever.)
        _ if covered => None,
        c if MENUS.contains(&c) => Some("a screen of the game's"),
        NO_CONTROL => Some("a script has the controls"),
        _ => None,
    }
}

/// The first sign the contexts give. `read` copies bytes from an address, or says that it cannot.
fn of_contexts(controls: u64, read: impl Fn(u64, &mut [u8]) -> bool) -> Option<&'static str> {
    let u32_at = |at: u64| {
        let mut bytes = [0; 4];
        read(at, &mut bytes).then(|| u32::from_le_bytes(bytes))
    };
    let u64_at = |at: u64| {
        let mut bytes = [0; 8];
        read(at, &mut bytes).then(|| u64::from_le_bytes(bytes))
    };
    let table = u64_at(controls + TABLE)?;
    for n in 0..u64::from(u32_at(controls + STACKS)?.min(MOST)) {
        let stack = controls + STACK + n * STACK_BYTES;
        let (Some(count), Some(entries)) = (u32_at(stack), u64_at(stack + 4)) else { continue };
        if !(1..=1024).contains(&count) {
            continue;
        }
        for entry in (count.saturating_sub(BELOW + 1)..count).rev() {
            let mut index = [0; 2];
            if !read(entries + u64::from(entry) * 16, &mut index) || index == [0xFF; 2] {
                continue;
            }
            let hash = u32_at(table + u64::from(u16::from_le_bytes(index)) * RECORD_BYTES + RECORD_HASH);
            if let Some(sign) = hash.and_then(|hash| sign(hash, entry + 1 < count)) {
                return Some(sign);
            }
        }
    }
    None
}

/// What has the screen now, if anything has.
///
/// # Safety
/// `base` is where the program of this build is mapped.
pub(crate) unsafe fn in_the_way(base: usize) -> Option<&'static str> {
    use windows_sys::Win32::System::{Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess};
    let read = |at: u64, out: &mut [u8]| {
        let mut got = 0;
        // SAFETY: into `out`; an address that is not there only fails.
        let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const _, out.as_mut_ptr().cast(), out.len(), &mut got) };
        ok != 0 && got == out.len()
    };
    // SAFETY: the caller's promise.
    unsafe { crate::mouselook::screen_shown(base) }.or_else(|| of_contexts((base + CONTROLS) as u64, read))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Memory of a made-up game: each stack with its contexts, the top one last.
    fn seen(stacks: &[&[u32]]) -> Option<&'static str> {
        const TABLE_AT: u64 = 0x10_0000;
        const ENTRIES_AT: u64 = 0x20_0000;
        let mut memory = std::collections::HashMap::new();
        let mut put = |at: u64, bytes: &[u8]| bytes.iter().enumerate().for_each(|(i, b)| _ = memory.insert(at + i as u64, *b));
        put(TABLE, &TABLE_AT.to_le_bytes());
        put(STACKS, &(stacks.len() as u32).to_le_bytes());
        let mut index = 0u16;
        for (n, stack) in (0u64..).zip(stacks) {
            let entries = ENTRIES_AT + n * 0x1000;
            put(STACK + n * STACK_BYTES, &(stack.len() as u32).to_le_bytes());
            put(STACK + n * STACK_BYTES + 4, &entries.to_le_bytes());
            for (i, hash) in (0u64..).zip(*stack) {
                put(entries + i * 16, &index.to_le_bytes());
                put(TABLE_AT + u64::from(index) * RECORD_BYTES + RECORD_HASH, &hash.to_le_bytes());
                index += 1;
            }
        }
        of_contexts(0, |at, out| out.iter_mut().enumerate().all(|(i, b)| memory.get(&(at + i as u64)).map(|v| *b = *v).is_some()))
    }

    #[test]
    fn what_has_the_screen_is_seen_in_the_contexts() {
        // The hash as others give it for a name of the game's.
        assert_eq!(named("adder"), 0xB779_A091);
        let play = [named("OnFoot"), named("InVehicle"), named("PrecisionAimContext")];
        assert_eq!(seen(&[&play[..1], &play[1..]]), None);
        assert_eq!(seen(&[&play, &[named("PhotoMode")]]), Some("a camera"));
        assert_eq!(seen(&[&play, &[named("map")]]), Some("a screen of the game's"));
        assert_eq!(seen(&[&[NO_CONTROL]]), Some("a script has the controls"));
        // Under another one a cutscene goes on, and a menu may be long over.
        assert_eq!(seen(&[&[CUTSCENES[1], play[0]]]), Some("a cutscene"));
        assert_eq!(seen(&[&[named("ShopMenu"), play[0]]]), None);
        // Nothing there, or nothing that can be read: nothing is in the way.
        assert_eq!(seen(&[&[], &[]]), None);
        assert_eq!(of_contexts(0, |_, _| false), None);
    }
}
