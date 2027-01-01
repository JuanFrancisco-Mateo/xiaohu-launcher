// SPDX-License-Identifier: GPL-3.0-or-later
//! Two-tier warm worker wakes for the engine's SysDependency worker pool
//! (`XIAOHU_NATIVE_PC_WARM_WAKES=1`, off by default).
//!
//! Prefers unparked user-space spinners (`parked == 0`, zero syscall) ahead of
//! kernel sleepers, and wakes kernel sleepers LIFO by RDTSC stamp so the worker
//! with the warmest L2/L3 cache runs next. Glances before parking default to 32
//! (`XIAOHU_NATIVE_PC_WARM_WAKES_GLANCES`, up to 4096).
//!
//! Licence: GPL-3.0-or-later. Authors and origin are listed in `native/NOTICE.md`.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering, fence};

use windows::Win32::System::Threading::{WaitOnAddress, WakeByAddressSingle};

/// `SysDependency::WakeWorkers(pool, count)`.
pub(super) const SYSDEP_WAKE: usize = 0x4DA_4240;
pub(super) const SYSDEP_WAKE_ENTRY: [u8; 16] =
    [0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x8B, 0x71, 0x14, 0x48, 0x85, 0xF6];
/// Worker sleep site: `mov rcx, [rsi+18h]; call 0x1784d0`.
const SYSDEP_WAIT: usize = 0x221_C3B9;
const SYSDEP_WAIT_OLD: [u8; 9] = [0x48, 0x8B, 0x4E, 0x18, 0xE8, 0x0E, 0xC1, 0xF5, 0xFD];

const SYSDEP_SLOT_STRIDE: usize = 0x40;
const SYSDEP_SLOT_AWAKE: usize = 0x10;
const SYSDEP_WAIT_TIMEOUT_MS: u32 = 50;
const MAX_EXACT_SLOTS: usize = 64;
const SLOT_POOL: usize = 0x08;
const POOL_QUEUES: usize = 0x08;
const POOL_TOP_PRIORITY: usize = 0x18;
const POOL_LINKED: usize = 0x30;
const QUEUE_STRIDE: usize = 0x6008;
const QUEUE_DEQUEUE: usize = 0x04;
const QUEUE_SEQS: usize = 0x08;
const QUEUE_MASK: u32 = 0x7FF;
const DEFAULT_GLANCES: u32 = 32;

static ORIG_SYSDEP_WAKE: AtomicUsize = AtomicUsize::new(0);
static READY: AtomicBool = AtomicBool::new(false);

#[repr(align(128))]
struct Alone<T>(T);

static PARKED: [Alone<AtomicU32>; 128] = [const { Alone(AtomicU32::new(0)) }; 128];
static PARK_SEQ: [Alone<AtomicU64>; 128] = [const { Alone(AtomicU64::new(0)) }; 128];

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_PC_WARM_WAKES"))
}

fn parse_glances(raw: Option<&str>) -> u32 {
    raw.and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|&v| v <= 4096)
        .unwrap_or(DEFAULT_GLANCES)
}

fn glances() -> u32 {
    static COUNT: OnceLock<u32> = OnceLock::new();
    *COUNT.get_or_init(|| parse_glances(std::env::var("XIAOHU_NATIVE_PC_WARM_WAKES_GLANCES").ok().as_deref()))
}

fn parked_at(awake: &AtomicU32) -> &'static AtomicU32 {
    &PARKED[(awake.as_ptr() as usize / SYSDEP_SLOT_STRIDE) % PARKED.len()].0
}

fn park_seq_at(awake: &AtomicU32) -> &'static AtomicU64 {
    &PARK_SEQ[(awake.as_ptr() as usize / SYSDEP_SLOT_STRIDE) % PARK_SEQ.len()].0
}

#[inline(always)]
fn stamp_seq() -> u64 {
    // SAFETY: every x86_64 processor running this title supports RDTSC.
    (unsafe { std::arch::x86_64::_rdtsc() }) >> 1
}

/// # Safety
/// `queue` is a live SysDependency ring.
unsafe fn published_head(queue: usize) -> Option<u32> {
    let dequeue = unsafe { &*((queue + QUEUE_DEQUEUE) as *const AtomicU32) }.load(Ordering::Acquire);
    let seq = unsafe { &*((queue + QUEUE_SEQS + 4 * (dequeue & QUEUE_MASK) as usize) as *const AtomicU32) };
    (seq.load(Ordering::Acquire) == dequeue.wrapping_add(1)).then_some(dequeue)
}

unsafe fn pool_has_published_job(pool: usize) -> bool {
    if pool == 0 {
        return false;
    }
    let top = unsafe { ((pool + POOL_TOP_PRIORITY) as *const i32).read_volatile() };
    let queues = unsafe { ((pool + POOL_QUEUES) as *const usize).read_volatile() };
    if top < 0 || queues == 0 {
        return false;
    }
    (0..=top as usize)
        .rev()
        .any(|priority| unsafe { published_head(queues + priority * QUEUE_STRIDE) }.is_some())
}

unsafe fn linked_job_waiting(slot: usize) -> bool {
    fence(Ordering::SeqCst);
    let pool = unsafe { ((slot + SLOT_POOL) as *const usize).read_volatile() };
    if pool == 0 {
        return false;
    }
    let linked = unsafe { &*((pool + POOL_LINKED) as *const AtomicUsize) }.load(Ordering::Acquire);
    unsafe { pool_has_published_job(linked) }
}

/// # Safety
/// `slots` is a live worker array with more than `i` slots.
unsafe fn sysdep_awake<'a>(slots: usize, i: usize) -> &'a AtomicU32 {
    unsafe { &*((slots + i * SYSDEP_SLOT_STRIDE + SYSDEP_SLOT_AWAKE) as *const AtomicU32) }
}

fn wake_one(awake: &AtomicU32) {
    let parked = parked_at(awake).load(Ordering::SeqCst) != 0;
    super::gap::did(super::gap::Did::Wakes, u64::from(!parked), 1);
    if !parked {
        return;
    }
    super::jobs::note_wake((awake as *const AtomicU32) as usize, || {
        // SAFETY: only an address, by which the system finds who waits.
        unsafe { WakeByAddressSingle((awake as *const AtomicU32).cast()) };
    });
}

/// Two-tier warm wake: claims unparked user-space spinners (`parked == 0`, zero syscall)
/// ahead of kernel-parked sleepers, and orders sleepers LIFO by `seq` so the most recently
/// parked worker wakes first.
fn wake_mask_warm<'a>(
    n: usize,
    ask: i32,
    slot: impl Fn(usize) -> &'a AtomicU32,
    unparked: impl Fn(usize) -> bool,
    seq: impl Fn(usize) -> u64,
    mut wake: impl FnMut(usize),
) -> u32 {
    debug_assert!(n <= u64::BITS as usize);
    let mut need = ask.min(n as i32);
    if need <= 0 {
        return 0;
    }
    fence(Ordering::SeqCst);
    let mut sleepers = 0u64;
    for i in 0..n {
        if slot(i).load(Ordering::SeqCst) == 0 {
            sleepers |= 1u64 << i;
        } else {
            need -= 1;
            if need == 0 {
                return 0;
            }
        }
    }
    let mut woken = 0;
    while need > 0 && sleepers != 0 {
        let mut scan = sleepers;
        let mut best_i = scan.trailing_zeros() as usize;
        let mut best_score = 0u64;
        let mut first = true;
        while scan != 0 {
            let i = scan.trailing_zeros() as usize;
            scan &= scan - 1;
            let score = (u64::from(unparked(i)) << 63) | (seq(i) & ((1u64 << 63) - 1));
            if first || score > best_score {
                best_i = i;
                best_score = score;
                first = false;
            }
        }
        sleepers &= !(1u64 << best_i);
        if slot(best_i).compare_exchange(0, 1, Ordering::SeqCst, Ordering::Relaxed).is_ok() {
            wake(best_i);
            woken += 1;
        }
        need -= 1;
    }
    woken
}

extern "system" fn sysdep_wake_workers(pool: usize, count: i32) {
    if !READY.load(Ordering::Acquire) || pool == 0 {
        // SAFETY: the function as it was, stored by the detour.
        let original: extern "system" fn(usize, i32) =
            unsafe { std::mem::transmute(ORIG_SYSDEP_WAKE.load(Ordering::Acquire)) };
        original(pool, count);
        return;
    }
    // SAFETY: the title's own pool.
    unsafe { wake_workers(pool, count) };
}

unsafe fn wake_workers(pool: usize, mut count: i32) {
    // SAFETY: pool has worker array at +0 and count at +0x14.
    unsafe {
        let n = ((pool + 0x14) as *const u32).read() as usize;
        if n == 0 {
            return;
        }
        let slots = (pool as *const usize).read();
        if slots == 0 {
            return;
        }
        if n <= MAX_EXACT_SLOTS {
            wake_mask_warm(
                n,
                count,
                |i| sysdep_awake(slots, i),
                |i| parked_at(sysdep_awake(slots, i)).load(Ordering::Acquire) == 0,
                |i| park_seq_at(sysdep_awake(slots, i)).load(Ordering::Relaxed),
                |i| wake_one(sysdep_awake(slots, i)),
            );
            return;
        }
        if count > n as i32 {
            count = n as i32;
        }
        for i in 0..n {
            count -= sysdep_awake(slots, i).load(Ordering::Acquire) as i32;
            if count <= 0 {
                return;
            }
        }
        for i in 0..n {
            let awake = sysdep_awake(slots, i);
            if awake.load(Ordering::Relaxed) == 0
                && awake.compare_exchange(0, 1, Ordering::SeqCst, Ordering::Relaxed).is_ok()
            {
                wake_one(awake);
                count -= 1;
                if count <= 0 {
                    break;
                }
            }
        }
    }
}

extern "system" fn sysdep_worker_wait(slot: usize) {
    // SAFETY: `slot` is the waiting worker's own slot.
    unsafe { worker_wait(slot, SYSDEP_WAIT_TIMEOUT_MS) };
}

unsafe fn worker_wait(slot: usize, timeout_ms: u32) {
    // SAFETY: by contract.
    let awake = unsafe { &*((slot + SYSDEP_SLOT_AWAKE) as *const AtomicU32) };
    if awake.load(Ordering::Acquire) != 0 {
        return;
    }
    if unsafe { linked_job_waiting(slot) } {
        awake.store(1, Ordering::SeqCst);
        return;
    }
    if awake.load(Ordering::Acquire) != 0 {
        return;
    }
    park_seq_at(awake).store(stamp_seq(), Ordering::Relaxed);
    for _ in 0..glances() {
        std::hint::spin_loop();
        if awake.load(Ordering::Acquire) != 0 {
            return;
        }
    }
    park_seq_at(awake).store(stamp_seq(), Ordering::Relaxed);
    let parked = parked_at(awake);
    parked.fetch_add(1, Ordering::SeqCst);
    if awake.load(Ordering::SeqCst) == 0 {
        let zero: u32 = 0;
        // SAFETY: both words outlive the call.
        let _ = unsafe { WaitOnAddress(awake.as_ptr().cast(), (&raw const zero).cast(), 4, Some(timeout_ms)) };
    }
    parked.fetch_sub(1, Ordering::SeqCst);
    if awake.compare_exchange(0, 1, Ordering::SeqCst, Ordering::Acquire).is_ok() {
        return;
    }
    super::jobs::note_slept(slot + SYSDEP_SLOT_AWAKE);
}

fn sysdep_wait_stub(wait: usize) -> Vec<u8> {
    let mut stub = vec![0x48, 0x89, 0xF1, 0xFF, 0x25, 0, 0, 0, 0];
    stub.extend((wait as u64).to_le_bytes());
    stub
}

/// Installs the warm LIFO futex wake/wait hooks when `XIAOHU_NATIVE_PC_WARM_WAKES=1`.
/// Returns `Ok(true)` if installed (caller skips `SLEEPS`/`WOKEN_AT` hooks), `Ok(false)` when off.
///
/// # Safety
/// The retail image is mapped at `base` and no title threads are running yet.
pub(super) unsafe fn install(base: usize) -> Result<bool, String> {
    if !enabled() {
        return Ok(false);
    }
    let stub = sysdep_wait_stub(sysdep_worker_wait as *const () as usize);
    // SAFETY: verified idle image sites.
    unsafe {
        if let Err(e) = xiaohu_native_loader::detour(
            base + SYSDEP_WAKE,
            &SYSDEP_WAKE_ENTRY,
            &[],
            sysdep_wake_workers as *const () as usize,
            &ORIG_SYSDEP_WAKE,
        ) {
            tracing::warn!("the engine: warm worker wakes skipped (wake detour at +{SYSDEP_WAKE:#x}: {e})");
            return Ok(false);
        }
        if let Err(e) = xiaohu_native_loader::call_stub(base + SYSDEP_WAIT, &SYSDEP_WAIT_OLD, &stub) {
            tracing::warn!("the engine: warm worker wakes skipped (wait stub at +{SYSDEP_WAIT:#x}: {e})");
            return Ok(false);
        }
    }
    READY.store(true, Ordering::Release);
    tracing::info!(
        glances = glances(),
        "the engine: warm LIFO worker wakes active (XIAOHU_NATIVE_PC_WARM_WAKES=1)"
    );
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warm_wake_prefers_unparked_spinners_then_lifo_warmest_sleepers() {
        let s: Vec<AtomicU32> = [0, 0, 0, 0, 0].into_iter().map(AtomicU32::new).collect();
        let unparked = [false, true, false, true, false];
        let seqs = [50u64, 100, 400, 250, 300];
        let mut woken_order = Vec::new();
        let count = wake_mask_warm(
            s.len(),
            4,
            |i| &s[i],
            |i| unparked[i],
            |i| seqs[i],
            |i| woken_order.push(i),
        );
        assert_eq!(count, 4);
        assert_eq!(woken_order, vec![3, 1, 2, 4]);
        assert_eq!(s[0].load(Ordering::SeqCst), 0);

        let s2: Vec<AtomicU32> = [0, 1, 0, 1, 0].into_iter().map(AtomicU32::new).collect();
        let mut hit2 = Vec::new();
        assert_eq!(wake_mask_warm(s2.len(), 2, |i| &s2[i], |_| true, |_| 1, |i| hit2.push(i)), 0);
        assert!(hit2.is_empty());
    }

    #[test]
    fn warm_wakes_is_off_by_default_and_parses_glances() {
        if std::env::var_os("XIAOHU_NATIVE_PC_WARM_WAKES").is_none() {
            assert!(!enabled());
        }
        assert_eq!(parse_glances(None), DEFAULT_GLANCES);
        assert_eq!(parse_glances(Some("0")), 0);
        assert_eq!(parse_glances(Some(" 64 ")), 64);
        assert_eq!(parse_glances(Some("9999")), DEFAULT_GLANCES);
        assert_eq!(parse_glances(Some("bad")), DEFAULT_GLANCES);
    }
}
