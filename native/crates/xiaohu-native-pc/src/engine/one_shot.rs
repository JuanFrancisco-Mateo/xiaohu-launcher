//! Two threads the frame waits for keep their processor (`XIAOHU_NATIVE_PC_KEEP_YIELD`, on by itself with twelve usable processors or fewer and not on Wine; `0`: off).
//!
//! Twice a frame the engine marks a stretch of its work as begun and then gives its processor away once, with `Sleep(0)`, waiting for nothing
//! ([`CLAIMS`]): the update's thread and one recording job. On the console somebody of the game's own gets it. On a PC with a free processor the call comes
//! back within two microseconds. With every processor taken it hands ours to whatever waits, another program's thread too, for up to a time slice in
//! the middle of the frame: beside busy programs a thread of usual rank came back after 80 ms on average, a time critical one after 1.2 (measured outside the
//! game, for our other engine).
//!
//! Here the mark is made and the thread goes on. The engine calls the same function while it loads, and has loops around `Sleep(0)`: those stay.
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering::*};

use super::parts::KEEP_YIELD;
use crate::title::put;

/// `fn(stretch)`: puts the number where the thread keeps it, marks the stretch, and gives the processor away if nobody had marked it.
const CLAIMS: usize = 0x11_FA20;
const CLAIMS_CODE: [u8; 45] = [
    0x65, 0x48, 0x8B, 0x04, 0x25, 0x58, 0x00, 0x00, 0x00, // mov rax, gs:[58h]
    0x48, 0x8D, 0x15, 0xEC, 0xA6, 0x87, 0x09, // lea rdx, [the marks]
    0x41, 0xB0, 0x01, // mov r8b, 1
    0x48, 0x8B, 0x00, // mov rax, [rax]
    0x89, 0x88, 0xF0, 0x0F, 0x00, 0x00, // mov [rax + ff0h], ecx
    0x89, 0xC9, // mov ecx, ecx
    0x31, 0xC0, // xor eax, eax
    0xF0, 0x44, 0x0F, 0xB0, 0x04, 0x11, // lock cmpxchg [rcx + rdx], r8b
    0x0F, 0x84, 0x44, 0x14, 0xE9, 0x04, // je to Sleep(0)
    0xC3, // ret
];
const NUMBER: usize = 0xFF0;
const MARKS: usize = 0x999_A11C;
/// Its calls that come in every frame: the update's thread, and a recording job.
const CALLS: [usize; 2] = [0x32B_59A3, 0x98_6AFE];

const fn call(at: usize) -> [u8; 5] {
    let away = (CLAIMS as i64 - (at as i64 + 5)) as i32;
    let [a, b, c, d] = away.to_le_bytes();
    [0xE8, a, b, c, d]
}

static BASE: AtomicUsize = AtomicUsize::new(0);

extern "system" fn claims(stretch: u32) {
    let (base, own) = (BASE.load(Acquire), super::thread_block());
    if own == 0 || !KEEP_YIELD.works() {
        // SAFETY: the function this stands in for, with its argument.
        return unsafe { std::mem::transmute::<usize, extern "system" fn(u32)>(base + CLAIMS)(stretch) };
    }
    // SAFETY: the thread's own place for the number, and a mark, which others change by such an exchange alone.
    unsafe {
        put(own + NUMBER, stretch);
        let _ = (*((base + MARKS + stretch as usize) as *const AtomicU8)).compare_exchange(0, 1, SeqCst, SeqCst);
    }
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    if !KEEP_YIELD.wanted() {
        return;
    }
    // SAFETY: mapped code of the program.
    if unsafe { std::slice::from_raw_parts((base + CLAIMS) as *const u8, CLAIMS_CODE.len()) } != CLAIMS_CODE {
        return KEEP_YIELD.is_not(&format!("the program is another at +{CLAIMS:#x}"));
    }
    BASE.store(base, Release);
    for at in CALLS {
        // SAFETY: by contract; the bytes are compared, and ours takes what the engine's does. (Each call is right with and without the other.)
        if let Err(e) = unsafe { xiaohu_native_loader::call_site(base + at, &call(at), claims as *const () as usize) } {
            return KEEP_YIELD.is_not(&e.to_string());
        }
    }
    KEEP_YIELD.is_there("its update and a recording job keep their processor in the middle of a frame");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_places_belong_together() {
        let there = |at: usize, end: usize| {
            let away = i32::from_le_bytes(CLAIMS_CODE[at..at + 4].try_into().unwrap());
            (CLAIMS + end).wrapping_add_signed(away as isize)
        };
        assert_eq!((there(12, 16), there(40, 44)), (MARKS, 0x4FB_0E90));
        assert_eq!(CLAIMS_CODE[24..28], (NUMBER as u32).to_le_bytes());
        assert_eq!([call(CALLS[0]), call(CALLS[1])], [[0xE8, 0x78, 0xA0, 0xE6, 0xFC], [0xE8, 0x1D, 0x8F, 0x79, 0xFF]]);
    }
}
