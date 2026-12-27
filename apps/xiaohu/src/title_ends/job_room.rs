//! `jobs`: more room for the jobs that wait for a thread.
//!
//! **What goes wrong.** Whoever has work for the title's job threads takes a slot of 0x130 bytes from a pool
//! (`+0x548C0`, the pool at `+0x764A8F0`), and a job thread gives it back when the work is done. The pool has
//! the 448 slots that were enough on the console. With none left, whoever asks looks 10,000 times more, about
//! half a second, and then ends the game at a breakpoint (`+0x54A19`). The job threads ask too, in the middle of
//! their own work. When all of them stand there nobody gives a slot back, so the half second is a frozen
//! picture and then comes the end.
//!
//! **What this does.** The pool is made with 2,048 slots, 0.5 MB more. Its list counts slots in 17 bits, so it
//! has places for 131,070.
//!
//! The finding is in `CREDITS.md`. Read again in the title here; the code is our own.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use xiaohu_loader::DetourError;

use super::{Guard, Site};

pub(super) const GUARD: Guard = Guard {
    name: "jobs",
    ends: "too many jobs waiting at once freeze the picture and end the game",
    sites: &SITES,
    place,
};

/// `fn(table, its length, the pool's name, a size)`: the size the title's data has for a pool, or that size.
const POOL_SIZE: usize = 0x50C_EF40;
/// The call for this pool, as it is made.
const ASKS: usize = 0x5B7_B100;
const ASKS_CODE: [u8; 5] = [0xE8, 0x3B, 0x3E, 0x55, 0xFF];
const SLOTS: u32 = 2048;

#[rustfmt::skip]
static SITES: [Site; 5] = [
    // mov r8d, 0xD984B168; mov r9d, 1; mov rcx, [rax + 8]; mov edx, [rax + 0x10]
    Site { at: 0x5B7_B0ED, code: &[
        0x41, 0xB8, 0x68, 0xB1, 0x84, 0xD9, 0x41, 0xB9, 0x01, 0x00, 0x00, 0x00, 0x48, 0x8B, 0x48, 0x08, 0x8B, 0x50, 0x10,
    ] },
    Site { at: ASKS, code: &ASKS_CODE },
    // mov edx, esi (the size); mov r8d, 0x130
    Site { at: 0x5B7_B132, code: &[0x89, 0xF2, 0x41, 0xB8, 0x30, 0x01, 0x00, 0x00] },
    // The list's end is 0x1FFFE; the breakpoint.
    Site { at: 0x5_490C, code: &[0x3D, 0xFE, 0xFF, 0x01, 0x00, 0x74, 0x6F] },
    Site { at: 0x5_4A0A, code: &[
        0x81, 0xFF, 0x10, 0x27, 0x00, 0x00, 0x44, 0x89, 0xF7, 0x0F, 0x82, 0x75, 0xFF, 0xFF, 0xFF, 0xCC,
    ] },
];

static BASE: AtomicUsize = AtomicUsize::new(0);

type PoolSize = extern "system" fn(usize, u32, u32, u32) -> u32;

extern "system" fn slots(table: usize, len: u32, name: u32, size: u32) -> u32 {
    // SAFETY: the function this stands in for, with its arguments.
    let own = unsafe { std::mem::transmute::<usize, PoolSize>(BASE.load(Relaxed) + POOL_SIZE) }(table, len, name, size);
    let ours = own.max(SLOTS);
    tracing::info!("title ends: jobs: room for {ours}, the title's own is {own}");
    ours
}

/// # Safety
/// [`Guard::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    BASE.store(base, Relaxed);
    // SAFETY: a direct call, just compared, of a function with the signature of ours.
    unsafe { xiaohu_loader::call_site(base + ASKS, &ASKS_CODE, slots as *const () as usize) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_call_is_the_one_for_a_pools_size() {
        let to = i32::from_le_bytes(ASKS_CODE[1..].try_into().unwrap());
        assert_eq!((ASKS + 5).wrapping_add_signed(to as isize), POOL_SIZE);
        assert_eq!(SITES[0].at + SITES[0].code.len(), ASKS);
        assert!(SLOTS < 0x1_FFFE);
    }

    #[test]
    fn the_pool_is_no_smaller_than_the_titles() {
        extern "system" fn own(_: usize, _: u32, _: u32, size: u32) -> u32 {
            size
        }
        BASE.store((own as *const () as usize).wrapping_sub(POOL_SIZE), Relaxed);
        assert_eq!(slots(0, 0, 0, 448), SLOTS);
        assert_eq!(slots(0, 0, 0, 5000), 5000);
    }
}
