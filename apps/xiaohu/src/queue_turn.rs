//! `XIAOHU_QUEUE_TURN` (alias `VICTORY_QUEUE_TURN`), off by default, title build 1.0.2.1 only: a thread that
//! waits for its turn in one of the title's queues does not keep its processor from the thread it waits for.
//!
//! **What the title does.** Whoever puts something into such a queue (`+0x2425D0`) takes a place with one counter,
//! fills it, and opens it with a second counter, in the order of the places. A thread whose neighbour is not
//! done yet tries again and again, without a pause (`+0x2426C3`). On the console each of those threads has a
//! processor. On a PC the neighbour can have lost its own for a moment, and those that turn for it, at the same
//! priority or above it, keep it from getting one back until Windows steps in: the picture can stand still for
//! some tenths of a second. Processors with few threads and busy PCs are where it can happen (GUESS: how
//! often it does in play has not been measured here; the log below says so).
//!
//! **What this does.** The wait turns 64 times with a pause, lets others go first 8 times, and sleeps then until
//! a place is opened, 2 ms at most before it looks again. Places and their order are the title's.
//!
//! The finding is in `CREDITS.md`. Read again in the title here; the code is our own.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::time::Instant;

use windows_sys::Win32::System::Threading::{WaitOnAddress, WakeByAddressAll};
use xiaohu_core::few_cores::live;

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const SWITCH: &str = "XIAOHU_QUEUE_TURN";
const SWITCH_ALIAS: &str = "VICTORY_QUEUE_TURN";

/// `mov eax, edi`; `lock cmpxchg [rsi + 14h], dx`; `jne` back to the first: the second counter from the place
/// before (`di`) to this one (`dx`).
const WAIT: usize = 0x24_26C3;
const WAIT_CODE: [u8; 10] = [0x89, 0xF8, 0x66, 0xF0, 0x0F, 0xB1, 0x56, 0x14, 0x75, 0xF6];

#[rustfmt::skip]
const SITES: [(usize, &[u8]); 4] = [
    // push r14, rsi, rdi, rbp, rbx; sub rsp, 20h; movzx edi, [rcx + 16h]; mov ax, [rcx + 12h]
    (0x24_25D0, &[
        0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x0F, 0xB7, 0x79, 0x16, 0x66, 0x8B, 0x41, 0x12,
    ]),
    // movzx eax, [rsi + 10h]; cmp ax, dx; jne to the wait; int3
    (0x24_26B9, &[0x0F, 0xB7, 0x46, 0x10, 0x66, 0x39, 0xD0, 0x75, 0x01, 0xCC]),
    (WAIT, &WAIT_CODE),
    // add rsp, 20h; pop rbx, rbp, rdi, rsi, r14; ret: nothing but the stack is read behind the wait.
    (0x24_26CD, &[0x48, 0x83, 0xC4, 0x20, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5E, 0xC3]),
];

const TURNS: u32 = 64;
/// Behind so many it sleeps.
const AWAKE: u32 = TURNS + 8;
const LOOK_AGAIN_MS: u32 = 2;

/// Threads that sleep for a turn, or are about to.
static SLEEPERS: AtomicU32 = AtomicU32::new(0);
/// Waits that slept, and the longest of them.
static SLEPT: AtomicU64 = AtomicU64::new(0);
static LONGEST_US: AtomicU64 = AtomicU64::new(0);

/// Sleeps while the counter holds `seen`.
fn sleep(counter: &AtomicU16, seen: u16) {
    // Counted before Windows compares the counter, both in the one order of `SeqCst`: who opens a place
    // afterwards sees this thread, or this thread sees the place opened.
    SLEEPERS.fetch_add(1, Ordering::SeqCst);
    // SAFETY: two live 16-bit values, which are only read.
    unsafe { WaitOnAddress(counter.as_ptr().cast::<c_void>(), (&raw const seen).cast(), 2, LOOK_AGAIN_MS) };
    SLEEPERS.fetch_sub(1, Ordering::SeqCst);
}

/// Moves `counter` from `before` to `mine` once it is at `before`. How often it had to wait. Without `kind` it
/// turns as the title does, for comparing (`XIAOHU_AT`, `queue_turn=0`); it wakes the ones that sleep all the same.
fn open(counter: &AtomicU16, before: u16, mine: u16, kind: bool) -> u32 {
    let mut waits: u32 = 0;
    while let Err(seen) = counter.compare_exchange(before, mine, Ordering::SeqCst, Ordering::SeqCst) {
        if !kind {
            continue;
        }
        match waits {
            0..TURNS => std::hint::spin_loop(),
            TURNS..AWAKE => std::thread::yield_now(),
            _ => sleep(counter, seen),
        }
        waits += 1;
    }
    if SLEEPERS.load(Ordering::SeqCst) != 0 {
        // SAFETY: only the address counts.
        unsafe { WakeByAddressAll(counter.as_ptr().cast::<c_void>()) };
    }
    waits
}

/// In place of the wait: the second counter of the queue, the place before and the thread's own.
extern "system" fn turn(counter: *const AtomicU16, before: u32, mine: u32) {
    // SAFETY: the title's own counter, which its other threads change by atomic instructions alone.
    let counter = unsafe { &*counter };
    let (before, mine) = (before as u16, mine as u16);
    // (Nearly always it is this thread's turn: no clock is read then.)
    let kind = live::QUEUE_TURN.works();
    if counter.load(Ordering::Relaxed) == before {
        open(counter, before, mine, kind);
        return;
    }
    let began = Instant::now();
    if open(counter, before, mine, kind) <= AWAKE {
        return;
    }
    let us = began.elapsed().as_micros() as u64;
    let times = SLEPT.fetch_add(1, Ordering::Relaxed) + 1;
    let longest = LONGEST_US.fetch_max(us, Ordering::Relaxed).max(us);
    if times.is_power_of_two() {
        tracing::info!(
            "queue turn: a thread waited {:.1} ms for its turn in a queue of the title's and slept meanwhile ({times} \
             times so far, the longest {:.1} ms; said the 1st, 2nd, 4th... time)",
            us as f64 / 1000.0,
            longest as f64 / 1000.0
        );
    }
}

/// Called over the wait: `turn` with what the title has in `rsi`, `di` and `dx`. The function ends right behind
/// it and answers nothing, so no register but the ones a call keeps has to stay.
fn stub() -> Vec<u8> {
    let mut code = vec![
        0x48, 0x8D, 0x4E, 0x14, // lea rcx, [rsi + 14h]
        0x44, 0x0F, 0xB7, 0xC2, // movzx r8d, dx
        0x0F, 0xB7, 0xD7, // movzx edx, di
        0x48, 0x83, 0xEC, 0x28, // sub rsp, 28h
        0x48, 0xB8, // mov rax, turn
    ];
    code.extend((turn as *const () as u64).to_le_bytes());
    code.extend([0xFF, 0xD0, 0x48, 0x83, 0xC4, 0x28, 0xC3]); // call rax; add rsp, 28h; ret
    code
}

/// Puts it in place when asked for and the image (BLAKE3 `blake3_hex` at `base`) is the retail build.
///
/// # Safety
/// `base` is the mapped title image, never unmapped; no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    let name = if std::env::var_os(SWITCH).is_some() { SWITCH } else { SWITCH_ALIAS };
    if !xiaohu_core::switch::on(name) {
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        tracing::info!("queue turn: not for this build (1.0.2.1 only), nothing changed");
        return;
    }
    let other = SITES.iter().find(|(at, code)| {
        // SAFETY: inside the retail image, by its hash.
        unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) != *code }
    });
    if let Some((at, _)) = other {
        tracing::warn!("queue turn: title+{at:#x} is not the code expected, nothing changed");
        return;
    }
    // SAFETY: whole instructions, just compared, entered at their first alone; the stub does what they did.
    match unsafe { xiaohu_loader::call_stub(base + WAIT, &WAIT_CODE, &stub()) } {
        Ok(()) => {
            live::QUEUE_TURN.set_up();
            tracing::info!("queue turn: a thread that waits for its turn in a queue lets the others run");
        }
        Err(e) => tracing::warn!("queue turn: left as the title has it: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// One at a time: both look at how many threads sleep.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn the_places_are_opened_in_their_order() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        // Past the end of 16 bits.
        const FROM: u16 = 65_300;
        let (taken, opened) = (AtomicU16::new(FROM), AtomicU16::new(FROM));
        let order = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..12 {
                s.spawn(|| {
                    for _ in 0..50 {
                        let before = taken.fetch_add(1, Ordering::SeqCst);
                        let now = before.wrapping_sub(FROM);
                        if now % 50 == 0 {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        // (Only one is here at a time.)
                        while opened.load(Ordering::SeqCst) != before {
                            std::thread::yield_now();
                        }
                        order.lock().unwrap().push(now);
                        open(&opened, before, before.wrapping_add(1), true);
                    }
                });
            }
        });
        assert_eq!(opened.load(Ordering::SeqCst), FROM.wrapping_add(600));
        assert!(order.lock().unwrap().iter().copied().eq(0..600));
        assert_eq!(SLEEPERS.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_thread_waits_as_long_as_the_place_before_is_shut() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let opened = AtomicU16::new(5);
        std::thread::scope(|s| {
            let late = [8, 7].map(|before| s.spawn({
                let opened = &opened;
                move || turn(&raw const *opened, before, before + 1)
            }));
            while SLEEPERS.load(Ordering::SeqCst) == 0 {
                std::thread::yield_now();
            }
            turn(&raw const opened, 5, 6);
            std::thread::sleep(Duration::from_millis(5));
            assert!(late.iter().all(|one| !one.is_finished()) && opened.load(Ordering::SeqCst) == 6);
            turn(&raw const opened, 6, 7);
        });
        assert_eq!(opened.load(Ordering::SeqCst), 9);
        assert!(SLEPT.load(Ordering::SeqCst) >= 1 && SLEEPERS.load(Ordering::SeqCst) == 0);
    }

    /// Held off for comparing: it turns as the title does, and a thread that went to sleep before still wakes.
    #[test]
    fn as_the_title_has_it_the_order_is_the_same_and_sleepers_wake() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let opened = AtomicU16::new(5);
        std::thread::scope(|s| {
            let sleeps = s.spawn(|| open(&opened, 6, 7, true));
            while SLEEPERS.load(Ordering::SeqCst) == 0 {
                std::thread::yield_now();
            }
            assert_eq!(open(&opened, 5, 6, false), 0);
            assert!(sleeps.join().unwrap() > AWAKE);
        });
        assert_eq!(opened.load(Ordering::SeqCst), 7);
        std::thread::scope(|s| {
            let turns = s.spawn(|| open(&opened, 8, 9, false));
            std::thread::sleep(Duration::from_millis(3));
            assert!(!turns.is_finished());
            open(&opened, 7, 8, true);
            assert_eq!(turns.join().unwrap(), 0, "no wait of ours is counted");
        });
        assert_eq!(opened.load(Ordering::SeqCst), 9);
    }

    /// The end of the title's function with the stub in it, run by the processor.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn the_stub_hands_over_the_titles_registers() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree,
        };
        // push rsi; push rdi; push rbx (the stack is even then); mov rsi, rcx; mov edi, edx; mov edx, r8d
        let mut code = vec![0x56, 0x57, 0x53, 0x48, 0x89, 0xCE, 0x89, 0xD7, 0x44, 0x89, 0xC2, 0xE8];
        // call the stub, which stands behind; pop rbx; pop rdi; mov rax, rsi; pop rsi; ret
        let rest = [0x5B, 0x5F, 0x48, 0x89, 0xF0, 0x5E, 0xC3];
        code.extend((rest.len() as u32).to_le_bytes());
        code.extend(rest);
        code.extend(stub());
        let mut queue = [0xFFFFu16; 16];
        queue[0x14 / 2] = 41;
        // SAFETY: a page of this test's own, whole instructions, and a queue as large as they reach.
        let kept = unsafe {
            let page = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            assert!(!page.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), page.cast::<u8>(), code.len());
            let run: extern "system" fn(*mut u16, u32, u32) -> usize = std::mem::transmute(page);
            // (Only 16 bits of each are the title's.)
            let kept = run(queue.as_mut_ptr(), 0xABCD_0029, 0x1234_002A);
            VirtualFree(page, 0, MEM_RELEASE);
            kept
        };
        assert_eq!(kept, queue.as_ptr() as usize);
        assert_eq!(queue[0x14 / 2], 42);
        assert!(queue.iter().enumerate().all(|(n, v)| n == 0x14 / 2 || *v == 0xFFFF));
    }
}
