//! A thread that waits for one of the engine's locks looks before it reaches (`XIAOHU_NATIVE_PC_LOCK_LOOP=1`; off: as the engine has it).
//!
//! The engine's lock (`+0x4b40`, asked for at thousands of places) is tried as often as its own count says before the thread sleeps. Each try is a locked
//! exchange, and one takes the line with the lock away from whoever holds it, also when it fails: the holder has to fetch it back to let go, and all who
//! wait hand it round among them. Now the thread reads the word first, which leaves the line with everybody, and tries only when the lock is free. How often it
//! looks, the pause between two looks and what comes after them are the engine's own.
//!
//! It is the same loop in the same 29 bytes: nothing is called for it, and a lock that is free costs what it did. NOTICE#05 has a function of its own in
//! this place, by way of NOTICE#11, for the same reason; its text says that the engine does not pause there, but it does.
//!
//! How much it saves has not been measured. In samples of our other engine one look in two hundred found a thread in any such loop, so it is little, but
//! it is there where many threads share few cores.
use super::parts::LOCK_LOOP;

/// Behind the question whether the thread has the lock already: `rsi` is the lock, `r15` what the holder writes, `ebp` the count (not nought).
const AT: usize = 0x4B8E;
#[rustfmt::skip]
const IS: [u8; 29] = [
    0x49, 0xBE, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, // movabs r14, 0xffffffff00000000 (a free lock)
    0x4C, 0x89, 0xF0,                                           // again: mov rax, r14
    0xF0, 0x4C, 0x0F, 0xB1, 0x3E,                               // lock cmpxchg [rsi], r15
    0x74, 0x3D,                                                 // je taken
    0xE8, 0x79, 0x6A, 0xF4, 0x04,                               // call (pause; ret)
    0xFF, 0xCD,                                                 // dec ebp
    0x75, 0xED,                                                 // jne again
];
#[rustfmt::skip]
const TO_BE: [u8; 29] = [
    0x49, 0x83, 0xCE, 0xFF,                                     // or r14, -1
    0x49, 0xC1, 0xE6, 0x20,                                     // shl r14, 32
    0x48, 0x8B, 0x06,                                           // again: mov rax, [rsi]
    0x4C, 0x39, 0xF0,                                           // cmp rax, r14
    0x75, 0x07,                                                 // jne held
    0xF0, 0x4C, 0x0F, 0xB1, 0x3E,                               // lock cmpxchg [rsi], r15
    0x74, 0x3A,                                                 // je taken
    0xF3, 0x90,                                                 // held: pause
    0xFF, 0xCD,                                                 // dec ebp
    0x75, 0xEB,                                                 // jne again
];

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    if !LOCK_LOOP.wanted() {
        return;
    }
    // SAFETY: by contract; the bytes are compared. Nothing outside the loop jumps into it, and all it leaves behind is what it left before (`rax` and the
    // flags are nobody's behind either of its ends).
    match unsafe { xiaohu_native_loader::patch(base + AT, &IS, &TO_BE) } {
        Ok(()) => LOCK_LOOP.is_there("who waits for one of its locks looks before it reaches"),
        Err(e) => LOCK_LOOP.is_not(&e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};

    use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};

    use super::*;

    const FREE: u64 = 0xFFFF_FFFF_0000_0000;

    /// Where the short jump at `at` of the code goes.
    fn to(code: &[u8], at: usize) -> usize {
        (at + 2).wrapping_add_signed(code[at + 1] as i8 as isize)
    }

    #[test]
    fn the_jumps_lead_where_they_did() {
        let taken = 0x4BDF - AT;
        assert_eq!((to(&IS, 18), to(&IS, 27)), (taken, 10));
        assert_eq!((to(&TO_BE, 21), to(&TO_BE, 27)), (taken, 8));
        assert_eq!(to(&TO_BE, 14), 23, "held: the pause");
        let call = i32::from_le_bytes(IS[21..25].try_into().unwrap());
        assert_eq!((AT + 25).wrapping_add_signed(call as isize), 0x4F4_B620, "pause; ret");
    }

    /// The loop as a function of its own: 1 when it has the lock, 0 when the count is over.
    fn function() -> extern "system" fn(lock: *const AtomicU64, owner: u64, count: u32) -> u32 {
        #[rustfmt::skip]
        let mut code = vec![
            0x56, 0x55, 0x41, 0x56, 0x41, 0x57, // push rsi, rbp, r14, r15
            0x48, 0x89, 0xCE,                   // mov rsi, rcx
            0x49, 0x89, 0xD7,                   // mov r15, rdx
            0x44, 0x89, 0xC5,                   // mov ebp, r8d
        ];
        let start = code.len();
        code.extend(TO_BE);
        let over = [0x31, 0xC0, 0x41, 0x5F, 0x41, 0x5E, 0x5D, 0x5E, 0xC3]; // xor eax, eax; pop r15, r14, rbp, rsi; ret
        code.extend(over);
        code.resize(start + 0x4BDF - AT, 0xCC);
        code.extend([0xB8, 1, 0, 0, 0]); // mov eax, 1
        code.extend(&over[2..]);
        // SAFETY: a page of the test's own with whole instructions in it.
        unsafe {
            let page = VirtualAlloc(None, code.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            assert!(!page.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), page.cast(), code.len());
            std::mem::transmute(page)
        }
    }

    #[test]
    fn it_takes_a_free_lock_and_leaves_one_that_is_held() {
        let take = function();
        let lock = AtomicU64::new(FREE);
        assert_eq!((take(&lock, 7 << 32 | 1, 1), lock.load(SeqCst)), (1, 7 << 32 | 1));
        assert_eq!((take(&lock, 8 << 32 | 1, 1000), lock.load(SeqCst)), (0, 7 << 32 | 1));
        // Free, but somebody sleeps at it: the exchange is not for that, and the engine's slow way sees to it.
        lock.store(FREE | 1, SeqCst);
        assert_eq!((take(&lock, 8 << 32 | 1, 5), lock.load(SeqCst)), (0, FREE | 1));
    }

    #[test]
    fn one_at_a_time_has_it() {
        let take = function();
        let (lock, inside, times) = (AtomicU64::new(FREE), AtomicUsize::new(0), AtomicUsize::new(0));
        std::thread::scope(|s| {
            for owner in 1..=6u64 {
                let (lock, inside, times) = (&lock, &inside, &times);
                s.spawn(move || {
                    for _ in 0..5_000 {
                        while take(lock, owner << 32 | 1, 1000) == 0 {
                            std::thread::yield_now();
                        }
                        assert_eq!(inside.fetch_add(1, SeqCst), 0);
                        times.fetch_add(1, SeqCst);
                        inside.fetch_sub(1, SeqCst);
                        assert_eq!(lock.swap(FREE, SeqCst), owner << 32 | 1);
                    }
                });
            }
        });
        assert_eq!(times.load(SeqCst), 30_000);
    }
}
