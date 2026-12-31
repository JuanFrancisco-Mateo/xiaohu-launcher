//! `veh_contacts`: vehicle wheel contacts are let go of once, whichever thread arrives first.
//!
//! **What goes wrong.** What a vehicle's wheels touch lives in an object pointed to at `+0xC0` of the
//! vehicle's wheels. `+0x518_D310` reads that pointer, destroys the object through its vtable, and only
//! then clears `[rcx + 0xC0]` to 0. Both the vehicle physics task and `FREEZE_ENTITY_POSITION` call it
//! without a common lock: if both threads read the same non-null pointer, the second frees already-freed
//! memory and hits the title's `int3` (`+0x3BF4`, `0x80000003`).
//!
//! **What this does.** Atomically swaps `[wheels + 0xC0]` to 0 before calling the destructor (vtable +8)
//! and chaining to the original function, so only the first thread destroys the object and the second
//! sees null. On by default; `XIAOHU_NATIVE_VEH_CONTACTS=0` or `XIAOHU_NATIVE_TITLE_ENDS=0` turns it off.
//!
//! Credits are in `native/NOTICE.md` and `CREDITS.md`.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use xiaohu_native_loader::DetourError;

use super::{Guard, Site, left_out, said};

const SWITCH: &str = "XIAOHU_NATIVE_VEH_CONTACTS";
const LET_GO: usize = 0x518_D310;
const CONTACTS: usize = 0xC0;

/// `push rsi; push rdi; push rbx; sub rsp, 0x20`.
const ENTRY: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20];
/// `mov rax, [rcx + 0xC0]; test rax, rax; jne +0x55; mov qword ptr [rcx + 0xC0], 0`.
const REST: [u8; 23] = [
    0x48, 0x8B, 0x81, 0xC0, 0x00, 0x00, 0x00,
    0x48, 0x85, 0xC0,
    0x75, 0x55,
    0x48, 0xC7, 0x81, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

static SITES: [Site; 2] = [
    Site { at: LET_GO, code: &ENTRY },
    Site { at: LET_GO + ENTRY.len(), code: &REST },
];

pub(super) const GUARD: Guard = Guard {
    name: "veh_contacts",
    ends: "freezing a vehicle while its physics runs can end the game",
    sites: &SITES,
    place,
};

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static BUSY: [AtomicUsize; 64] = [const { AtomicUsize::new(0) }; 64];
static MET: AtomicU64 = AtomicU64::new(0);

type LetGo = unsafe extern "system" fn(usize);
type End = unsafe extern "system" fn(usize, u32) -> usize;

/// Atomically takes and clears `[wheels + CONTACTS]`.
///
/// # Safety
/// `wheels` points to a valid vehicle wheel structure with an aligned pointer at `+0xC0`.
unsafe fn take(wheels: usize) -> usize {
    // SAFETY: caller's contract; aligned 8-byte field live for the duration of the call.
    unsafe { &*((wheels + CONTACTS) as *const AtomicUsize) }.swap(0, Ordering::AcqRel)
}

unsafe extern "system" fn let_go(wheels: usize) {
    let busy = &BUSY[(wheels >> 4) % BUSY.len()];
    if busy.swap(wheels, Ordering::AcqRel) == wheels {
        let times = MET.fetch_add(1, Ordering::Relaxed) + 1;
        if said(times) {
            tracing::info!(times, "title ends: veh_contacts: two threads released one vehicle's contacts together");
        }
    }
    // SAFETY: `wheels` is the title's object; its contacts object destructor sits at vtable +8, and `ORIGINAL` is the verified entry.
    unsafe {
        let object = take(wheels);
        if object != 0 {
            let vtable = *(object as *const usize);
            let end: End = std::mem::transmute(*((vtable + 8) as *const usize));
            end(object, 1);
        }
        let original: LetGo = std::mem::transmute(ORIGINAL.load(Ordering::Acquire));
        original(wheels);
    }
    let _ = busy.compare_exchange(wheels, 0, Ordering::AcqRel, Ordering::Relaxed);
}

/// # Safety
/// [`Guard::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    if left_out(SWITCH) {
        tracing::info!("title ends: veh_contacts is left as the title has it ({SWITCH}=0)");
        return Ok(());
    }
    // SAFETY: entry and following 23 bytes were just verified; no title thread runs yet.
    unsafe { xiaohu_native_loader::detour(base.wrapping_add(LET_GO), &ENTRY, &[], let_go as *const () as usize, &ORIGINAL) }
}

#[cfg(test)]
mod tests {
    use super::*;

    static ENDED: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "system" fn end(_: usize, _: u32) -> usize {
        ENDED.fetch_add(1, Ordering::Relaxed)
    }

    unsafe extern "system" fn nothing(_: usize) {}

    #[test]
    fn of_two_threads_one_ends_the_object() {
        ENDED.store(0, Ordering::Relaxed);
        ORIGINAL.store(nothing as *const () as usize, Ordering::Release);
        let table = [0usize, end as *const () as usize];
        let object = [table.as_ptr() as usize];
        let wheels: [AtomicUsize; 0x20] = std::array::from_fn(|_| AtomicUsize::new(0));
        let (at, gate) = (wheels.as_ptr() as usize, std::sync::Barrier::new(3));
        std::thread::scope(|s| {
            for _ in 0..2 {
                s.spawn(|| {
                    for _ in 0..2000 {
                        gate.wait();
                        // SAFETY: synthetic wheel buffer with valid destructor vtable.
                        unsafe { let_go(at) };
                        gate.wait();
                    }
                });
            }
            for n in 0..2000 {
                wheels[CONTACTS / 8].store(object.as_ptr() as usize, Ordering::Release);
                gate.wait();
                gate.wait();
                assert_eq!(
                    (ENDED.load(Ordering::Relaxed), wheels[CONTACTS / 8].load(Ordering::Acquire)),
                    (n + 1, 0)
                );
            }
        });
    }
}
