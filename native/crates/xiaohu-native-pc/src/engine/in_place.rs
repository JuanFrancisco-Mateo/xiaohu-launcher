//! Four in-place changes of the title's own code behind `XIAOHU_NATIVE_TITLE_IN_PLACE=1` (off by
//! default). Each site is verified by FNV-1a 64-bit hash before writing; any mismatch leaves the
//! title's bytes untouched.
//!
//! - **Plain batch-list fill (`+0x25d_88cd`)**: replaces masked AVX2 stores (`vpmaskmovd`, ~40
//!   micro-ops per iteration on AMD Zen CPUs writing to card memory) with plain `vmovdqu`/`vmovd`
//!   stores in the same 50 bytes.
//! - **Unlimited buffered file blocks (`+0x15d_bed3`, `+0x9d_f7c3`)**: allocates 64 KiB blocks
//!   from the process heap so the title does not hit `int3` at a seventeenth open file.
//! - **More pipeline/file queue threads (`+0x618_8d44`)**: scales the title's 5-thread queue to
//!   `clamp(logical - 2, 5, 8)` (the limit of its tables), only when heap file blocks succeeded.
//! - **Worker sleep-mark order (`+0x221_c381`)**: clears the worker's awake flag before checking
//!   the helped pool so a job posted in between does not miss its wakeup.
//!
//! Ported from GPL-3.0-or-later sources (OreoFR and prior GPL-3.0-or-later contributors; see
//! `native/NOTICE.md`).

use std::alloc::{Layout, alloc, dealloc};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const SWITCH: &str = "XIAOHU_NATIVE_TITLE_IN_PLACE";

/// FNV-1a 64-bit hash over `bytes`.
const fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut i = 0;
    while i < bytes.len() {
        hash = (hash ^ bytes[i] as u64).wrapping_mul(0x0000_0100_0000_01b3);
        i += 1;
    }
    hash
}

#[derive(Clone, Copy)]
struct Code {
    len: usize,
    fnv: u64,
}

impl Code {
    const fn new(len: usize, fnv: u64) -> Self {
        Self { len, fnv }
    }

    /// Reads `self.len` bytes at `at` if their FNV-1a hash matches `self.fnv`.
    ///
    /// # Safety
    /// `self.len` bytes must be readable at `at`.
    unsafe fn read(self, at: usize) -> Option<Vec<u8>> {
        // SAFETY: by contract.
        let slice = unsafe { std::slice::from_raw_parts(at as *const u8, self.len) };
        (fnv1a(slice) == self.fnv).then(|| slice.to_vec())
    }
}

/// The batch-fill loop with what comes before it and its exit, whole.
const FILL_AROUND: [(usize, Code); 3] = [
    (0x25d_8888, Code::new(58, 0x5bbd_69ce_b537_78c3)),
    (0x25d_88c2, Code::new(61, 0xd88b_1d47_d6f7_58e5)),
    (0x25d_88ff, Code::new(38, 0x0679_d4e0_7bc6_9f1b)),
];
/// Its first instructions, whole ones, over which the new loop is written.
const FILL: (usize, Code) = (0x25d_88cd, Code::new(50, 0xba6f_1cf4_7997_bfe9));
/// Writes `rcx` copies of `ymm0[0]` to `[r14+rax*4]` using plain `vmovdqu` (8 at a time) then
/// `vmovd` (1 at a time), exiting 88 bytes past `FILL.0`.
const PLAIN_FILL: [u8; 50] = {
    let new = [
        0x48, 0x89, 0xca, // mov rdx, rcx
        0x48, 0x83, 0xe2, 0xf8, // and rdx, -8
        0x74, 0x0f, // je the rest
        0xc4, 0xc1, 0x7e, 0x7f, 0x04, 0x86, // eight: vmovdqu [r14+rax*4], ymm0
        0x48, 0x83, 0xc0, 0x08, // add rax, 8
        0x48, 0x39, 0xd0, // cmp rax, rdx
        0x75, 0xf1, // jne eight
        0x48, 0x39, 0xc8, // the rest: cmp rax, rcx
        0x74, 0x3b, // je the end
        0xc4, 0xc1, 0x79, 0x7e, 0x04, 0x86, // one: vmovd [r14+rax*4], xmm0
        0x48, 0xff, 0xc0, // inc rax
        0x48, 0x39, 0xc8, // cmp rax, rcx
        0x75, 0xf2, // jne one
        0xeb, 0x2b, // jmp the end
    ];
    let (mut all, mut i) = ([0xcc; 50], 0);
    while i < new.len() {
        all[i] = new[i];
        i += 1;
    }
    all
};

/// Calls that take and return a buffered-file block, and their targets.
const TAKE_AT: (usize, Code) = (0x15d_bed3, Code::new(5, 0xb48c_5900_0d2c_6a0f));
const GIVE_AT: (usize, Code) = (0x9d_f7c3, Code::new(5, 0x7d5b_0fb0_6dc6_7392));
const TAKES: usize = 0x13_77e0;
const GIVES: usize = 0x4ea_5b80;
const BLOCK: usize = 0x1_0030;
const FRONT: usize = 16;
const OURS: u64 = 0x6b63_6f6c_6245_4c46;

/// Queue startup descriptor: thread count is the second u32 (5 in retail).
const QUEUE: (usize, Code) = (0x618_8d40, Code::new(24, 0x3d0c_f575_d7e4_8834));
const QUEUE_THREADS: (usize, u32) = (QUEUE.0 + 4, 5);
const THREADS_MOST: usize = 8;
const LEFT_FREE: usize = 2;

/// Worker idle sequence: check helped pool `[rdi+30h]`, mark sleeping `[rsi+10h]=0`, check own
/// pool `rdi`.
const SLEEP: (usize, Code) = (0x221_c381, Code::new(51, 0x8eb0_7954_7f26_158c));
/// Same instructions with the sleep mark placed before both pool checks.
const SAYS_IT_FIRST: [u8; 51] = [
    0x31, 0xc0, 0x87, 0x46, 0x10, // xor eax, eax; xchg [rsi+10h], eax
    0x48, 0x8b, 0x4f, 0x30, 0x48, 0x85, 0xc9, 0x74, 0x0e, // mov rcx, [rdi+30h]; test rcx, rcx; je own
    0xe8, 0x5c, 0x16, 0xb8, 0x02, 0x48, 0x85, 0xc0, 0x0f, 0x85, 0x0d, 0x00, 0x00, 0x00, // call; test; jne found
    0x48, 0x89, 0xf9, 0xe8, 0x4b, 0x16, 0xb8, 0x02, 0x48, 0x85, 0xc0, 0x74, 0x0f, // own: mov rcx, rdi; call; test; je wait
    0x48, 0x89, 0xc3, 0xc7, 0x46, 0x10, 0x01, 0x00, 0x00, 0x00, // found: mov rbx, rax; mov dword [rsi+10h], 1
];

static TITLE_TAKES: AtomicUsize = AtomicUsize::new(0);
static TITLE_GIVES: AtomicUsize = AtomicUsize::new(0);

fn enabled_for(said: Option<&str>) -> bool {
    said.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// Whether the change `name` is asked for: all of them with a word for yes, or each by its name, with
/// commas between them (`XIAOHU_NATIVE_TITLE_IN_PLACE=plain_fill`). Three of them give a frame less to
/// do or keep the title from an end; `more_threads` puts up to three more threads on the processor,
/// which is another thing to measure.
fn asks_for(said: Option<&str>, name: &str) -> bool {
    let named = |all: &str| all.split(',').any(|one| one.trim().eq_ignore_ascii_case(name));
    enabled_for(said) || said.is_some_and(named)
}

fn block_layout() -> Layout {
    Layout::from_size_align(FRONT + BLOCK, FRONT).expect("a small power of two")
}

/// # Safety
/// Called by the title alone, under its file-block lock.
unsafe extern "system" fn take(list: usize, size: usize) -> *mut u8 {
    // SAFETY: non-zero layout; tag sits in the first 16 bytes.
    let own = if size == BLOCK { unsafe { alloc(block_layout()) } } else { std::ptr::null_mut() };
    if own.is_null() {
        // SAFETY: stored before the call site was redirected.
        let title: unsafe extern "system" fn(usize, usize) -> *mut u8 = unsafe { std::mem::transmute(TITLE_TAKES.load(Relaxed)) };
        return unsafe { title(list, size) };
    }
    // SAFETY: inside our allocation.
    unsafe {
        own.cast::<u64>().write(OURS);
        own.add(FRONT)
    }
}

/// # Safety
/// As [`take`]; `given` was returned by `take` or the title's own allocator.
unsafe extern "system" fn give(list: usize, given: *mut u8) {
    // SAFETY: ours carry the tag at `-FRONT`; the title's live in its own block array.
    unsafe {
        let own = given.sub(FRONT);
        if own.cast::<u64>().read() == OURS {
            own.cast::<u64>().write(0);
            return dealloc(own, block_layout());
        }
        let title: unsafe extern "system" fn(usize, *mut u8) = std::mem::transmute(TITLE_GIVES.load(Relaxed));
        title(list, given);
    }
}

fn threads(logical: usize) -> u32 {
    logical.saturating_sub(LEFT_FREE).clamp(QUEUE_THREADS.1 as usize, THREADS_MOST) as u32
}

/// # Safety
/// `base` is the mapped retail title image.
unsafe fn there(base: usize, around: &[(usize, Code)]) -> Result<(), String> {
    // SAFETY: by contract.
    match around.iter().find(|(at, code)| unsafe { code.read(base + at) }.is_none()) {
        Some((at, _)) => Err(format!("title+{at:#x} is not the code known here")),
        None => Ok(()),
    }
}

unsafe fn plain_fill(base: usize) -> Result<String, String> {
    if !std::arch::is_x86_feature_detected!("avx2") {
        return Err("CPU lacks AVX2".into());
    }
    // SAFETY: by contract; whole instructions, entered at the first alone.
    unsafe {
        there(base, &FILL_AROUND)?;
        let old = FILL.1.read(base + FILL.0).ok_or("batch fill site mismatch")?;
        xiaohu_native_loader::patch(base + FILL.0, &old, &PLAIN_FILL).map_err(|e| e.to_string())?;
    }
    Ok("the lists of batches are filled with plain stores".into())
}

unsafe fn own_blocks(base: usize) -> Result<String, String> {
    // SAFETY: by contract; verified direct calls.
    unsafe {
        there(base, &[TAKE_AT, GIVE_AT])?;
        TITLE_TAKES.store(base + TAKES, Relaxed);
        TITLE_GIVES.store(base + GIVES, Relaxed);
        for (at, code, hook) in [(GIVE_AT.0, GIVE_AT.1, give as *const () as usize), (TAKE_AT.0, TAKE_AT.1, take as *const () as usize)] {
            let call: [u8; 5] = code.read(base + at).and_then(|c| c.try_into().ok()).ok_or("the call is gone")?;
            xiaohu_native_loader::call_site(base + at, &call, hook).map_err(|e| e.to_string())?;
        }
    }
    Ok("each open buffered file has a heap block of its own".into())
}

unsafe fn more_threads(base: usize) -> Result<String, String> {
    let (at, title) = QUEUE_THREADS;
    // SAFETY: by contract.
    unsafe { there(base, &[QUEUE]) }?;
    let wanted = threads(std::thread::available_parallelism().map_or(0, usize::from));
    if wanted != title {
        // SAFETY: constant read once at queue creation.
        unsafe { xiaohu_native_loader::patch(base + at, &title.to_le_bytes(), &wanted.to_le_bytes()) }.map_err(|e| e.to_string())?;
    }
    Ok(format!("the queue of pipelines and files has {wanted} threads (title: {title})"))
}

unsafe fn sleep_mark(base: usize) -> Result<String, String> {
    // SAFETY: by contract; whole instructions, entered at the first alone.
    unsafe {
        let old = SLEEP.1.read(base + SLEEP.0).ok_or("worker sleep site mismatch")?;
        xiaohu_native_loader::patch(base + SLEEP.0, &old, &SAYS_IT_FIRST).map_err(|e| e.to_string())?;
    }
    Ok("a worker marks itself sleeping before checking the helped pool".into())
}

/// Applies the four title-code optimizations when `XIAOHU_NATIVE_TITLE_IN_PLACE=1` (off by default).
///
/// # Safety
/// `base` is the mapped retail image ([`crate::title::BUILD`]); no title threads are running yet.
pub(super) unsafe fn install(base: usize) {
    let said = std::env::var(SWITCH).ok();
    // (Only where both calls were changed: the title has sixteen blocks of its own, and more threads open more files at once.)
    let mut blocks = false;
    // SAFETY: by contract.
    for (name, change) in [
        ("plain_fill", plain_fill as unsafe fn(usize) -> Result<String, String>),
        ("own_blocks", own_blocks),
        ("more_threads", more_threads),
        ("sleep_mark", sleep_mark),
    ] {
        if !asks_for(said.as_deref(), name) {
            continue;
        }
        if name == "more_threads" && !blocks {
            tracing::info!("the engine: skipping queue thread scaling without heap file blocks ({SWITCH}=1)");
            continue;
        }
        match unsafe { change(base) } {
            Ok(done) => {
                blocks |= name == "own_blocks";
                tracing::info!("the engine: {done} ({SWITCH}=1)");
            }
            Err(why) => tracing::warn!("the engine: {name} skipped ({why})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_can_be_asked_for_by_its_name() {
        const ALL: [&str; 4] = ["plain_fill", "own_blocks", "more_threads", "sleep_mark"];
        assert_eq!(ALL.map(|name| asks_for(Some("1"), name)), [true; 4]);
        assert_eq!(ALL.map(|name| asks_for(Some("0"), name) || asks_for(None, name)), [false; 4]);
        let some = Some("plain_fill, Own_Blocks");
        assert_eq!(ALL.map(|name| asks_for(some, name)), [true, true, false, false]);
    }

    fn run(code: &[u8], a: usize, b: usize, c: usize) {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};
        // SAFETY: test-owned executable page with valid Win64 ABI prologue/epilogue.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), code.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            assert!(!at.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), at.cast(), code.len());
            let f: unsafe extern "system" fn(usize, usize, usize) = std::mem::transmute(at);
            f(a, b, c);
            VirtualFree(at, 0, MEM_RELEASE);
        }
    }

    #[test]
    fn switch_defaults_off() {
        assert!(!enabled_for(None) && !enabled_for(Some("0")) && enabled_for(Some("1")));
    }

    #[test]
    fn the_plain_fill_writes_each_number_and_nothing_behind() {
        if !std::arch::is_x86_feature_detected!("avx2") {
            return;
        }
        let mut code = vec![0x41, 0x56, 0x49, 0x89, 0xce, 0x89, 0xd1, 0xc4, 0xc1, 0x79, 0x6e, 0xc0, 0xc4, 0xe2, 0x7d, 0x58, 0xc0, 0x31, 0xc0];
        code.extend(PLAIN_FILL);
        code.resize(19 + 88, 0xcc);
        code.extend([0xc5, 0xf8, 0x77, 0x41, 0x5e, 0xc3]);
        for many in 1..=70usize {
            let mut list = [0u32; 80];
            run(&code, list.as_mut_ptr() as usize, many, 0x8123_4567);
            // SAFETY: written by test code above.
            let list = unsafe { (&raw const list).read_volatile() };
            assert!(list.iter().enumerate().all(|(i, &n)| n == if i < many { 0x8123_4567 } else { 0 }), "{many}");
        }
    }

    #[test]
    fn a_block_is_whole_and_goes_back_where_it_came_from() {
        static GIVEN: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn title_gives(_: usize, given: *mut u8) {
            GIVEN.store(given as usize, Relaxed);
        }
        TITLE_GIVES.store(title_gives as *const () as usize, Relaxed);
        // SAFETY: blocks allocated here and a dummy non-heap pointer.
        unsafe {
            let blocks: Vec<_> = (0..40).map(|_| take(1, BLOCK)).collect();
            for &b in &blocks {
                assert_eq!(b as usize % 16, 0);
                b.write_bytes(0x33, BLOCK);
            }
            blocks.into_iter().for_each(|b| give(1, b));
            assert_eq!(GIVEN.load(Relaxed), 0);
            let mut title = [0u64; 8];
            let theirs = title.as_mut_ptr().add(2).cast::<u8>();
            give(1, theirs);
            assert_eq!(GIVEN.load(Relaxed), theirs as usize);
        }
    }

    #[test]
    fn the_queue_has_the_titles_threads_at_the_least_and_eight_at_the_most() {
        assert_eq!([0, 4, 7, 8, 9, 10, 32].map(threads), [5, 5, 5, 6, 7, 8, 8]);
    }

    #[test]
    fn the_word_comes_before_both_looks() {
        const LOOKS: usize = 0x4d9_d9f0;
        let to = |end: usize| (SLEEP.0 + end).wrapping_add_signed(i32::from_le_bytes(SAYS_IT_FIRST[end - 4..end].try_into().unwrap()) as isize);
        assert_eq!((SLEEP.1.len, to(19), to(36)), (SAYS_IT_FIRST.len(), LOOKS, LOOKS));
        assert_eq!((to(28), 14 + usize::from(SAYS_IT_FIRST[13])), (SLEEP.0 + 41, 28));
        assert_eq!(41 + usize::from(SAYS_IT_FIRST[40]), SAYS_IT_FIRST.len() + 5);
    }
}
