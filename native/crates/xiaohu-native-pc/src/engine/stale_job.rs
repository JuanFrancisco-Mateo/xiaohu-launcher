//! A guard in the title's job worker. The worker takes the lock of the object
//! a job is about, calls the object's method through its table and gives the
//! lock back. An object destroyed while its job was queued has had its memory
//! used again: its table is no table any more, and the call ends the run
//! (0xC0000005 at +0x27EFBE).
//!
//! The call that takes the lock goes through [`take_lock`]. An object whose
//! table lies in the title's constant data, where all its classes have theirs,
//! has its lock taken as before. For any other the worker goes on behind the
//! place where it gives the lock back, as after a job that is done: the lock
//! is as little one as the table.
//!
//! An object destroyed after that look is not noticed.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

const SWITCH: &str = "XIAOHU_NATIVE_STALE_JOB_GUARD";

/// Where the title's job worker takes the lock of the object its job is about,
/// calls the object's method and gives the lock back.
#[derive(Debug, Clone, Copy)]
struct JobLock {
    /// The code from the lock's argument to behind the unlock, and the call of
    /// the lock in it.
    rva: usize,
    code: [u8; 32],
    call_at: usize,
    /// `lock(object + 0x10)` and its first bytes.
    lock: usize,
    lock_entry: [u8; 8],
}

impl JobLock {
    /// The bytes of the call of the lock.
    fn call(&self) -> &[u8] {
        &self.code[self.call_at..self.call_at + 5]
    }
}

#[rustfmt::skip]
const SITE: JobLock = JobLock {
    rva: 0x27_EFA9,
    code: [
        0x4C, 0x89, 0xE9, 0xE8, 0x8F, 0x5B, 0xD8, 0xFF, 0x41, 0x83, 0x7F, 0x0C, 0x03, 0x74, 0x09, 0x49, 0x8B, 0x07, 0x4C,
        0x89, 0xF9, 0xFF, 0x50, 0x08, 0x4C, 0x89, 0xE9, 0xE8, 0xE7, 0xEA, 0xB1, 0x04,
    ],
    call_at: 3,
    lock: 0x4B40,
    lock_entry: [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53],
};

/// The title's constant data (`.rdata`): offset and bytes.
const CONSTANTS: (usize, usize) = (0x5F4_1000, 0x8A_0C0C);

/// Address and bytes of the title's constant data, and addresses of its lock
/// function and of the place behind the unlock. Written before the title's
/// call is changed, which a relaxed store is enough for: no title thread is
/// there yet.
static TABLES: AtomicUsize = AtomicUsize::new(0);
static TABLES_LEN: AtomicUsize = AtomicUsize::new(0);
static LOCK: AtomicUsize = AtomicUsize::new(0);
static BEHIND: AtomicUsize = AtomicUsize::new(0);

/// In place of the title's `lock(object + 10h)`. RAX and the flags apart, the
/// lock function finds every register and the stack as from the title.
#[unsafe(naked)]
extern "system" fn take_lock(_lock: usize) {
    core::arch::naked_asm!(
        "mov rax, [rcx - 0x10]",
        "sub rax, [rip + {tables}]",
        "cmp rax, [rip + {len}]",
        "jae 2f",
        "jmp [rip + {lock}]",
        "2:",
        "mov rdx, [rcx - 0x10]",
        "sub rsp, 0x28",
        "call {said}",
        // The frame above and the return address, which nothing returns to.
        "add rsp, 0x30",
        "jmp [rip + {behind}]",
        tables = sym TABLES,
        len = sym TABLES_LEN,
        lock = sym LOCK,
        said = sym left_out,
        behind = sym BEHIND,
    )
}

/// A job was left out: its object's lock is at `lock`, what stands where the
/// object had its table is `table`.
extern "system" fn left_out(lock: usize, table: u64) {
    static LEFT_OUT: AtomicU64 = AtomicU64::new(0);
    // Relaxed: only a count.
    let n = LEFT_OUT.fetch_add(1, Ordering::Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::warn!(
            "stale jobs: {n} so far left out, the last one's object at {:#x} is gone ({table:#x} for its table)",
            lock.wrapping_sub(0x10)
        );
    }
}

/// Places the guard in the image at `base`.
///
/// # Safety
/// The image of the build known here is mapped at `base`, stays so, and no title thread runs yet.
pub(super) unsafe fn install(base: usize) {
    const WITHOUT: &str = "a job whose object is gone may end the title";
    if super::title_ends::left_out(SWITCH) {
        tracing::info!("stale jobs: the title's worker stays as it is ({SWITCH})");
        return;
    }
    let (site, (start, len)) = (SITE, CONSTANTS);
    for (rva, code) in [(site.rva, &site.code[..]), (site.lock, &site.lock_entry)] {
        // SAFETY: by contract, code of the image.
        if unsafe { std::slice::from_raw_parts((base + rva) as *const u8, code.len()) } != code {
            tracing::warn!("stale jobs: the code at title+{rva:#x} is not the code the table names: {WITHOUT}");
            return;
        }
    }
    TABLES.store(base + start, Ordering::Relaxed);
    TABLES_LEN.store(len, Ordering::Relaxed);
    LOCK.store(base + site.lock, Ordering::Relaxed);
    BEHIND.store(base + site.rva + site.code.len(), Ordering::Relaxed);
    let call = site.call().try_into().expect("five bytes");
    // SAFETY: a direct call, compared above; `take_lock` makes it, or goes on
    // where the worker holds no lock and has the same stack.
    match unsafe { xiaohu_native_loader::call_site(base + site.rva + site.call_at, call, take_lock as *const () as usize) } {
        Ok(()) => tracing::info!("stale jobs: a job whose object is gone is left out ({SWITCH}=0: not)"),
        Err(e) => tracing::warn!("stale jobs: title+{:#x} not guarded: {e}: {WITHOUT}", site.rva),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lock call names the lock function, the skip of an object in state 3
    /// ends at the unlock, and the unlock's call is the last of the code.
    #[test]
    fn the_table_is_what_the_titles_code_says() {
        let s = SITE;
        let call = s.call();
        assert_eq!(call[0], 0xE8);
        let to = i32::from_le_bytes(call[1..].try_into().unwrap());
        assert_eq!((s.rva + s.call_at + 5).wrapping_add_signed(to as isize), s.lock);
        let skip = s.code.windows(2).position(|w| w == [0x74, 0x09]).unwrap();
        // mov rcx, r13, as in front of the lock's call.
        assert_eq!(s.code[skip + 2 + 9..][..3], s.code[..3]);
        assert_eq!(s.code[skip + 2 + 9 + 3], 0xE8);
        assert_eq!(skip + 2 + 9 + 3 + 5, s.code.len());
    }

    /// The object's three words before its lock's end: table, state, lock.
    type Object = [u64; 3];

    static TABLE: [u64; 4] = [0; 4];

    extern "system" fn lock(lock: *mut u64) {
        // SAFETY: the test's own object.
        unsafe { *lock += 1 };
    }

    /// The worker around the lock's call: 1 where it holds the lock.
    #[unsafe(naked)]
    extern "system" fn worker(_lock: *mut u64) -> u64 {
        core::arch::naked_asm!(
            "push rbx",
            "sub rsp, 0x20",
            "mov ebx, 7",
            "call {take}",
            "lea rax, [rbx - 6]",
            "add rsp, 0x20",
            "pop rbx",
            "ret",
            take = sym take_lock,
        )
    }

    /// Behind the unlock, on the same stack: 2, with the worker's own RBX.
    #[unsafe(naked)]
    extern "system" fn behind() {
        core::arch::naked_asm!("lea rax, [rbx - 5]", "add rsp, 0x20", "pop rbx", "ret")
    }

    /// A live object's lock is taken; one without a table is left out, and
    /// what stands in its lock's place is not touched.
    #[test]
    fn only_an_object_with_a_table_has_its_lock_taken() {
        let start = TABLE.as_ptr() as usize;
        TABLES.store(start, Ordering::Relaxed);
        TABLES_LEN.store(size_of_val(&TABLE), Ordering::Relaxed);
        LOCK.store(lock as *const () as usize, Ordering::Relaxed);
        BEHIND.store(behind as *const () as usize, Ordering::Relaxed);
        let end = start + size_of_val(&TABLE);
        let run = |table: u64| {
            let mut object: Object = [table, 0, 40];
            let result = worker(&mut object[2]);
            (result, object[2])
        };
        for live in [start, start + 8, end - 8] {
            assert_eq!(run(live as u64), (1, 41), "{live:#x}");
        }
        for gone in [0, 0xFFFF_FFFF_0000_0000, start as u64 - 8, end as u64] {
            assert_eq!(run(gone), (2, 40), "{gone:#x}");
        }
    }
}
