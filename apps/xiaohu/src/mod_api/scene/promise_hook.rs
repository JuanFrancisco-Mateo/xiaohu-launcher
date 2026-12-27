//! Synchronous 16-byte entity-handle capture at the title's promise completion
//! call site (`0x672280 -> 0xbccb60`).
//!
//! Solves the moving-nursery overlap quirk where reading `[promise + 0x28..+0x38]`
//! on a subsequent frame can observe the next GC object's header at `+0x30`.
//! At `0x672280`, `rcx` is the live GC-rooted `Promise<T>*`, `rdx` is the
//! `CompletionPacket*` whose first 16 bytes are the uncorrupted handle, and
//! `r8d` is the payload byte length (`16`). Because `0x671f60` already runs on
//! the main script thread inside `GC_EnterMutator`, resolving each pending
//! puppet's `gc_root` right inside the hook matches `rcx` with zero GC-move
//! window and zero heap allocation.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use super::natives;

/// `call 0xbccb60` inside the promise completion ring drainer (`0x671f60..0x67230e`).
const PROMISE_CALL_SITE_RVA: usize = 0x0067_2280;
const PROMISE_CALL_TARGET_RVA: usize = 0x00BC_CB60;
/// Exact stock 5-byte `call 0xbccb60`: `0x672285 + 0x0055a8db = 0xbccb60`.
const PROMISE_CALL_STOCK: [u8; 5] = [0xE8, 0xDB, 0xA8, 0x55, 0x00];

pub const MAX_PENDING_PROMISES: usize = 128;
const RECENT_RING_LEN: usize = 32;

static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);
static PROMISE_ORIG: AtomicUsize = AtomicUsize::new(0);
static HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);

static TOTAL_CALLS: AtomicU64 = AtomicU64::new(0);
static MATCHED_CAPTURES: AtomicU64 = AtomicU64::new(0);
static UNMATCHED_CALLS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Default)]
#[allow(dead_code)]
pub struct CapturedHandle {
    pub handle: [u64; 2],
    pub byte_len: u32,
    pub pkt_gc_root: i32,
    pub pkt_state: u8,
}

#[derive(Clone, Copy, Debug, Default)]
struct PendingSlot {
    in_use: bool,
    ticket: u64,
    gc_root: i32,
    promise_ptr: usize,
    /// Completions seen when the wait began: an older one is never ours.
    registered_seq: u64,
    captured: bool,
    result: CapturedHandle,
}

#[derive(Clone, Copy, Debug, Default)]
struct RecentEntry {
    promise_ptr: usize,
    seq: u64,
    result: CapturedHandle,
}

/// Fixed-capacity, allocation-free pending promise capture table.
pub struct PromiseCaptureTable {
    next_ticket: u64,
    complete_seq: u64,
    slots: [PendingSlot; MAX_PENDING_PROMISES],
    recent_head: usize,
    recent: [RecentEntry; RECENT_RING_LEN],
}

impl PromiseCaptureTable {
    pub const fn new() -> Self {
        Self {
            next_ticket: 1,
            complete_seq: 0,
            slots: [PendingSlot {
                in_use: false,
                ticket: 0,
                gc_root: -1,
                promise_ptr: 0,
                registered_seq: 0,
                captured: false,
                result: CapturedHandle {
                    handle: [0, 0],
                    byte_len: 0,
                    pkt_gc_root: -1,
                    pkt_state: 0,
                },
            }; MAX_PENDING_PROMISES],
            recent_head: 0,
            recent: [RecentEntry {
                promise_ptr: 0,
                seq: 0,
                result: CapturedHandle {
                    handle: [0, 0],
                    byte_len: 0,
                    pkt_gc_root: -1,
                    pkt_state: 0,
                },
            }; RECENT_RING_LEN],
        }
    }

    pub fn has_free_slot(&self) -> bool {
        self.slots.iter().any(|s| !s.in_use)
    }

    pub fn register(&mut self, gc_root: i32, promise_ptr: usize) -> Option<u64> {
        let slot = self.slots.iter_mut().find(|s| !s.in_use)?;
        let ticket = self.next_ticket;
        self.next_ticket = self.next_ticket.wrapping_add(1).max(1);
        *slot = PendingSlot {
            in_use: true,
            ticket,
            gc_root,
            promise_ptr,
            registered_seq: self.complete_seq,
            captured: false,
            result: CapturedHandle::default(),
        };
        Some(ticket)
    }

    /// Called synchronously from `0x672280` with zero allocations.
    /// `resolve_root` maps a slot's `gc_root` to its live `Promise*`.
    pub fn on_complete<F>(
        &mut self,
        promise_ptr: usize,
        handle: [u64; 2],
        byte_len: u32,
        pkt_gc_root: i32,
        pkt_state: u8,
        mut resolve_root: F,
    ) -> bool
    where
        F: FnMut(i32) -> Option<usize>,
    {
        let res = CapturedHandle {
            handle,
            byte_len,
            pkt_gc_root,
            pkt_state,
        };
        self.complete_seq = self.complete_seq.wrapping_add(1);

        for slot in &mut self.slots {
            if !slot.in_use || slot.captured {
                continue;
            }
            // Where the root says it is now counts alone: the collector moves promises, and
            // the old address may belong to somebody else's by now.
            if slot.gc_root >= 0
                && let Some(live) = resolve_root(slot.gc_root)
            {
                slot.promise_ptr = live;
            }
            if slot.promise_ptr == promise_ptr {
                slot.captured = true;
                slot.result = res;
                return true;
            }
        }
        // Nobody waits for it (yet): kept for a wait that begins before it is overwritten.
        self.recent[self.recent_head] = RecentEntry {
            promise_ptr,
            seq: self.complete_seq,
            result: res,
        };
        self.recent_head = (self.recent_head + 1) % RECENT_RING_LEN;
        false
    }

    pub fn take_captured(&mut self, ticket: u64, live_ptr: Option<usize>) -> Option<CapturedHandle> {
        for slot in &mut self.slots {
            if slot.in_use && slot.ticket == ticket {
                if slot.captured {
                    let out = slot.result;
                    slot.in_use = false;
                    return Some(out);
                }
                if let Some(live) = live_ptr {
                    slot.promise_ptr = live;
                    let since = slot.registered_seq;
                    if let Some(entry) = self.recent.iter_mut().find(|r| {
                        r.promise_ptr == live && r.seq > since && r.result.handle != [0, 0]
                    }) {
                        let out = entry.result;
                        entry.promise_ptr = 0;
                        slot.in_use = false;
                        return Some(out);
                    }
                }
                return None;
            }
        }
        None
    }

    pub fn cancel(&mut self, ticket: u64) {
        for slot in &mut self.slots {
            if slot.in_use && slot.ticket == ticket {
                slot.in_use = false;
                break;
            }
        }
    }

    pub fn clear(&mut self) {
        for slot in &mut self.slots {
            slot.in_use = false;
            slot.captured = false;
        }
        for r in &mut self.recent {
            r.promise_ptr = 0;
        }
    }
}

/// Tiny spinlock guarding the fixed-size table (no OS wait, no heap alloc).
struct TableLock {
    locked: AtomicBool,
    table: std::cell::UnsafeCell<PromiseCaptureTable>,
}

// SAFETY: Access to `table` is serialized by `locked`.
unsafe impl Sync for TableLock {}

impl TableLock {
    const fn new() -> Self {
        Self {
            locked: AtomicBool::new(false),
            table: std::cell::UnsafeCell::new(PromiseCaptureTable::new()),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut PromiseCaptureTable) -> R) -> R {
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            std::hint::spin_loop();
        }
        // SAFETY: exclusive access guaranteed by the spinlock.
        let out = f(unsafe { &mut *self.table.get() });
        self.locked.store(false, Ordering::Release);
        out
    }
}

static TABLE: TableLock = TableLock::new();

unsafe extern "system" fn promise_complete_hook(
    promise: usize,
    packet: *const u8,
    byte_len: u32,
) {
    TOTAL_CALLS.fetch_add(1, Ordering::Relaxed);
    if !packet.is_null() && byte_len >= 16 && natives::plausible_ptr(promise) {
        // SAFETY: `packet` (`rdx`) is the live `CompletionPacket*` from `0x671f60`:
        // `[+0x00..+0x0f]` = 16-byte result payload, `[+0x18]` = packed GC root,
        // `[+0x20]` = completion state (5 = completed).
        let h0 = unsafe { (packet as *const u64).read_unaligned() };
        let h1 = unsafe { (packet.add(8) as *const u64).read_unaligned() };
        let pkt_gc_root = unsafe { (packet.add(0x18) as *const i32).read_unaligned() };
        let pkt_state = unsafe { *packet.add(0x20) };
        let base = IMAGE_BASE.load(Ordering::Acquire);
        let matched = TABLE.with(|t| {
            t.on_complete(promise, [h0, h1], byte_len, pkt_gc_root, pkt_state, |root| {
                // SAFETY: `0x672280` runs on the main script thread inside `GC_EnterMutator`.
                unsafe { natives::resolve_gc_root(base, root) }
            })
        });
        if matched {
            MATCHED_CAPTURES.fetch_add(1, Ordering::Relaxed);
        } else {
            UNMATCHED_CALLS.fetch_add(1, Ordering::Relaxed);
        }
    }
    let orig: unsafe extern "system" fn(usize, *const u8, u32) =
        unsafe { std::mem::transmute(PROMISE_ORIG.load(Ordering::Acquire)) };
    unsafe { orig(promise, packet, byte_len) };
}

/// Installs the 5-byte `call_site` redirect at `0x672280 -> 0xbccb60`.
///
/// # Safety
/// `base` is the mapped retail 1.0.2.1 title image and no title thread is running yet.
pub unsafe fn install(base: usize, size: usize) -> bool {
    if size <= PROMISE_CALL_TARGET_RVA + 16 {
        tracing::warn!("scene-promise: image too small for 0x672280 hook");
        return false;
    }
    IMAGE_BASE.store(base, Ordering::Release);
    PROMISE_ORIG.store(base + PROMISE_CALL_TARGET_RVA, Ordering::Release);
    match unsafe {
        xiaohu_loader::call_site(
            base + PROMISE_CALL_SITE_RVA,
            &PROMISE_CALL_STOCK,
            promise_complete_hook as *const () as usize,
        )
    } {
        Ok(()) => {
            HOOK_INSTALLED.store(true, Ordering::Release);
            tracing::info!(
                site = format_args!("title+{PROMISE_CALL_SITE_RVA:#x}"),
                target = format_args!("title+{PROMISE_CALL_TARGET_RVA:#x}"),
                "scene-promise: installed 5-byte call_site handle-capture hook"
            );
            true
        }
        Err(err) => {
            tracing::warn!("scene-promise: 0x672280 hook unavailable: {err}");
            false
        }
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn is_installed() -> bool {
    HOOK_INSTALLED.load(Ordering::Acquire)
}

pub fn has_free_slot() -> bool {
    TABLE.with(|t| t.has_free_slot())
}

pub fn register_pending(gc_root: i32, promise_ptr: usize) -> Option<u64> {
    TABLE.with(|t| t.register(gc_root, promise_ptr))
}

pub fn take_captured(ticket: u64, live_ptr: Option<usize>) -> Option<CapturedHandle> {
    TABLE.with(|t| t.take_captured(ticket, live_ptr))
}

pub fn cancel(ticket: u64) {
    TABLE.with(|t| t.cancel(ticket));
}

pub fn clear_all() {
    TABLE.with(|t| t.clear());
}

pub fn counters() -> (u64, u64, u64) {
    (
        TOTAL_CALLS.load(Ordering::Relaxed),
        MATCHED_CAPTURES.load(Ordering::Relaxed),
        UNMATCHED_CALLS.load(Ordering::Relaxed),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn promise_table_captures_synchronously_even_after_gc_move() {
        let mut t = PromiseCaptureTable::new();
        // Register at nursery address 0x1000 with gc_root 7.
        let ticket = t.register(7, 0x1000).unwrap();
        // Simulate GC moving promise from 0x1000 -> 0x2000 before completion fires.
        let matched = t.on_complete(0x2000, [0xaaaa_bbbb, 0xcccc_dddd], 16, 7, 5, |root| {
            (root == 7).then_some(0x2000)
        });
        assert!(matched);
        let cap = t.take_captured(ticket, Some(0x2000)).unwrap();
        assert_eq!(cap.handle, [0xaaaa_bbbb, 0xcccc_dddd]);
        assert_eq!(cap.byte_len, 16);
        assert_eq!(cap.pkt_state, 5);
        // Consumed once.
        assert!(t.take_captured(ticket, Some(0x2000)).is_none());
    }

    #[test]
    fn a_stale_completion_is_never_taken_for_a_new_actor() {
        let mut t = PromiseCaptureTable::new();
        // The title's own promise at 0x3000 is done long before ours is made there.
        assert!(!t.on_complete(0x3000, [1, 1], 16, 3, 5, |_| None));
        let ours = t.register(9, 0x3000).unwrap();
        assert!(t.take_captured(ours, Some(0x3000)).is_none());
        // Ours has moved on; somebody else's promise is made at its old address and done.
        assert!(!t.on_complete(0x3000, [2, 2], 16, 4, 5, |_| Some(0x4000)));
        assert!(t.take_captured(ours, Some(0x4000)).is_none());
        assert!(t.on_complete(0x4000, [7, 8], 16, 9, 5, |_| Some(0x4000)));
        assert_eq!(t.take_captured(ours, Some(0x4000)).unwrap().handle, [7, 8]);
        // One that came through without a match is taken once, by whoever waited before it.
        let late = t.register(-1, 0x5000).unwrap();
        assert!(!t.on_complete(0x6000, [5, 6], 16, 9, 5, |_| None));
        assert_eq!(t.take_captured(late, Some(0x6000)).unwrap().handle, [5, 6]);
        let next = t.register(-1, 0x5000).unwrap();
        assert!(t.take_captured(next, Some(0x6000)).is_none());
    }

    #[test]
    fn promise_table_enforces_capacity_and_cancellation() {
        let mut t = PromiseCaptureTable::new();
        let mut tickets = Vec::new();
        for i in 0..MAX_PENDING_PROMISES {
            assert!(t.has_free_slot());
            tickets.push(t.register(i as i32, 0x1000 + i * 16).unwrap());
        }
        assert!(!t.has_free_slot());
        assert!(t.register(999, 0x9000).is_none());
        t.cancel(tickets[5]);
        assert!(t.has_free_slot());
        assert!(t.register(999, 0x9000).is_some());
    }
}
