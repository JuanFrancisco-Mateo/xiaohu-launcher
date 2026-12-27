//! `phases`: room for every recording job of a frame.
//!
//! **What goes wrong.** The render thread puts a frame's recording jobs into a ring of 128 places, and behind
//! them an empty one for each recording thread, which ends its turn. Where the ring is full it goes on without
//! the entry, at all three places that put one (`+0x43C3B46`, `+0x43C3C7C`, `+0x43C3155`). A job that was left
//! out is waited for without end, and after 30 seconds the title's watchdog ends the run. We have more
//! recording threads than the title came with, so more of the empty ones.
//!
//! **What this does.** Where the title reads how many are in the ring, with the ring's lock held, a full ring is
//! waited for: the lock is given back, the recording threads get a moment to take one out, and it is taken
//! again. (Our order of the jobs, `XIAOHU_REA_SCHED`, wakes those threads at once when a frame's jobs are more
//! than the ring holds.) After ten seconds the title goes its own way. With room in the ring nothing is any different. The
//! log says how full it got.
//!
//! The finding is in `CREDITS.md`. Read again in the title here; the code is our own.

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use xiaohu_loader::DetourError;

use super::{Guard, Site, said};

pub(super) const GUARD: Guard = Guard {
    name: "phases",
    ends: "a frame with more recording jobs than the ring has places for stands still",
    sites: &SITES,
    place,
};

/// How many are in the ring, and the functions that take and give back its lock (`fn(lock)`).
const COUNT: usize = 0x9C3_BE50;
const LOCK: usize = 0x4E9_B640;
const UNLOCK: usize = 0x4E9_B630;
const PLACES: u32 = 128;
/// Said when so many are in it for the first time.
const MARKS: [u32; 3] = [96, 112, 124];
const PATIENCE: Duration = Duration::from_secs(10);

/// The three reads, `mov eax, [COUNT]`, right behind the lock's call; `cmp eax, 80h` and `je` follow. The
/// lock's address is in `rbx` in the first two and in `rdi` in the third.
const EMPTY: usize = 0x43C_3B46;
const EMPTY_CODE: [u8; 6] = [0x8B, 0x05, 0x04, 0x83, 0x87, 0x05];
const JOB: usize = 0x43C_3C7C;
const JOB_CODE: [u8; 6] = [0x8B, 0x05, 0xCE, 0x81, 0x87, 0x05];
const LAST: usize = 0x43C_3155;
const LAST_CODE: [u8; 6] = [0x8B, 0x05, 0xF5, 0x8C, 0x87, 0x05];
const MOV_RCX_RBX: [u8; 3] = [0x48, 0x89, 0xD9];
const MOV_RCX_RDI: [u8; 3] = [0x48, 0x89, 0xF9];

#[rustfmt::skip]
static SITES: [Site; 11] = [
    // mov rcx, rbx; (the lock's call, which `XIAOHU_REA_SCHED` puts its own in place of); the read;
    // cmp eax, 80h; je
    Site { at: 0x43C_3B3E, code: &[0x48, 0x89, 0xD9, 0xE8] },
    Site { at: EMPTY, code: &EMPTY_CODE },
    Site { at: 0x43C_3B4C, code: &[0x3D, 0x80, 0x00, 0x00, 0x00, 0x0F, 0x84] },
    Site { at: 0x43C_3C74, code: &[0x48, 0x89, 0xD9, 0xE8, 0xC4, 0x79, 0xAD, 0x00] },
    Site { at: JOB, code: &JOB_CODE },
    Site { at: 0x43C_3C82, code: &[0x3D, 0x80, 0x00, 0x00, 0x00, 0x0F, 0x84] },
    // mov rcx, rdi; shl r15, 6; mov byte [r15 + r12 + 38h], 0; call the lock; ..
    Site { at: 0x43C_3143, code: &[
        0x48, 0x89, 0xF9, 0x49, 0xC1, 0xE7, 0x06, 0x43, 0xC6, 0x44, 0x27, 0x38, 0x00, 0xE8, 0xEB, 0x84, 0xAD, 0x00,
    ] },
    Site { at: LAST, code: &LAST_CODE },
    Site { at: 0x43C_315B, code: &[0x3D, 0x80, 0x00, 0x00, 0x00, 0x0F, 0x84] },
    // lock dec [rcx + 8]; and mov eax, 1; lock xadd [rcx + 8], eax
    Site { at: UNLOCK, code: &[0xF0, 0xFF, 0x49, 0x08] },
    Site { at: LOCK, code: &[0xB8, 0x01, 0x00, 0x00, 0x00, 0xF0, 0x0F, 0xC1, 0x41, 0x08] },
];

static BASE: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicU32 = AtomicU32::new(0);
static WAITS: AtomicU64 = AtomicU64::new(0);

/// How many are in the ring as soon as there is room, or [`PLACES`] when there was none for `patience`. `count`
/// reads it with the lock held, `apart` gives the lock back for a moment.
fn room(count: impl Fn() -> u32, apart: impl Fn(u32), patience: Duration) -> u32 {
    let mut now = count();
    if now < PLACES {
        return now;
    }
    let began = Instant::now();
    let mut turns = 0;
    while now >= PLACES && began.elapsed() < patience {
        apart(turns);
        turns += 1;
        now = count();
    }
    now
}

/// In place of the read: `lock` is held, and is held again at the return.
extern "system" fn count(lock: usize) -> u32 {
    let base = BASE.load(Relaxed);
    // SAFETY: the title's own count, which changes under this lock alone.
    let count = || unsafe { ((base + COUNT) as *const u32).read_volatile() };
    // SAFETY: the title's own two functions, with the lock they are for.
    let [lock_it, give_back] =
        [LOCK, UNLOCK].map(|at| unsafe { std::mem::transmute::<usize, extern "system" fn(usize)>(base + at) });

    let found = count();
    let most = MOST.fetch_max(found, Relaxed);
    if let Some(mark) = MARKS.iter().rfind(|mark| most < **mark && found >= **mark) {
        tracing::info!("title ends: phases: {mark} of the ring's {PLACES} places were taken at once");
    }
    if found < PLACES {
        return found;
    }
    let began = Instant::now();
    let now = room(
        count,
        |turns| {
            give_back(lock);
            if turns < 64 { std::thread::yield_now() } else { std::thread::sleep(Duration::from_millis(1)) }
            lock_it(lock);
        },
        PATIENCE,
    );
    let times = WAITS.fetch_add(1, Relaxed) + 1;
    if said(times) {
        tracing::info!(
            "title ends: phases: the ring was full, {} after {:.1} ms ({times} times)",
            if now < PLACES { "a place was free" } else { "and still is" },
            began.elapsed().as_secs_f64() * 1000.0
        );
    }
    now
}

/// `call` over the read: `count` with the lock's address, its answer in `eax` as the read has it. The title
/// called its lock just before, so nothing else is in a register a call may change.
fn stub(lock_to_rcx: [u8; 3]) -> Vec<u8> {
    // (In rcx; sub rsp, 28h; mov rax, count; call rax; add rsp, 28h; ret.)
    let mut code = lock_to_rcx.to_vec();
    code.extend([0x48, 0x83, 0xEC, 0x28, 0x48, 0xB8]);
    code.extend((count as *const () as u64).to_le_bytes());
    code.extend([0xFF, 0xD0, 0x48, 0x83, 0xC4, 0x28, 0xC3]);
    code
}

/// # Safety
/// [`Guard::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    BASE.store(base, Relaxed);
    for (at, code, lock) in
        [(EMPTY, EMPTY_CODE, MOV_RCX_RBX), (JOB, JOB_CODE, MOV_RCX_RBX), (LAST, LAST_CODE, MOV_RCX_RDI)]
    {
        // SAFETY: one whole instruction, just compared. Each read is right by itself.
        unsafe { xiaohu_loader::call_stub(base + at, &code, &stub(lock))? };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn each_read_is_of_the_count_and_behind_the_lock() {
        for (at, code) in [(EMPTY, EMPTY_CODE), (JOB, JOB_CODE), (LAST, LAST_CODE)] {
            assert_eq!(at + 6 + u32::from_le_bytes(code[2..].try_into().unwrap()) as usize, COUNT, "{at:#x}");
            if at != EMPTY {
                let before = SITES.iter().find(|site| site.at + site.code.len() == at).unwrap();
                let call = &before.code[before.code.len() - 5..];
                assert_eq!(call[0], 0xE8);
                assert_eq!(at + u32::from_le_bytes(call[1..].try_into().unwrap()) as usize, LOCK, "{at:#x}");
            }
            assert!(SITES.iter().any(|site| site.at == at + 6 && site.code[..5] == [0x3D, PLACES as u8, 0, 0, 0]));
        }
        assert_eq!(SITES[0].code[..3], MOV_RCX_RBX);
        assert_eq!(SITES[3].code[..3], MOV_RCX_RBX);
        assert_eq!(SITES[6].code[..3], MOV_RCX_RDI);
    }

    #[test]
    fn a_full_ring_is_waited_for_and_not_for_good() {
        let (left, turns) = (Cell::new(130), Cell::new(0));
        let apart = |turn| {
            assert_eq!(turn, turns.replace(turn + 1));
            left.set(left.get() - 1);
        };
        assert_eq!(room(|| 57, |_| panic!("there is room"), PATIENCE), 57);
        assert_eq!(room(|| left.get(), apart, PATIENCE), 127);
        assert_eq!(turns.get(), 3);
        assert_eq!(room(|| PLACES, |_| {}, Duration::from_millis(2)), PLACES);
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn the_title_reads_its_count_through_the_guard() {
        use std::sync::atomic::AtomicU32;
        // The title's lock is one of these: taken as often as it was given back.
        static HELD: AtomicU32 = AtomicU32::new(0);
        #[rustfmt::skip]
        let image = super::super::tests::Image::of(&[], &[
            // push rbx; mov rbx, rcx; (the title's lines); pop rbx; ret
            (0x43C_3B38, &[0x53, 0x48, 0x89, 0xCB, 0x90, 0x90]),
            (0x43C_3B3E, &[0x48, 0x89, 0xD9, 0xE8, 0xFA, 0x7A, 0xAD, 0x00]),
            (EMPTY, &EMPTY_CODE),
            (0x43C_3B4C, &[0x5B, 0xC3]),
            (LOCK, &[0xB8, 0x01, 0x00, 0x00, 0x00, 0xF0, 0x0F, 0xC1, 0x41, 0x08, 0xC3]),
            (UNLOCK, &[0xF0, 0xFF, 0x49, 0x08, 0xC3]),
            (COUNT, &77u32.to_le_bytes()),
        ]);
        BASE.store(image.base, Relaxed);
        // SAFETY: the test's own pages with the title's instructions in them.
        let read = unsafe {
            xiaohu_loader::call_stub(image.base + EMPTY, &EMPTY_CODE, &stub(MOV_RCX_RBX)).unwrap();
            let read: extern "system" fn(usize) -> u32 = std::mem::transmute(image.base + 0x43C_3B38);
            read(HELD.as_ptr() as usize - 8)
        };
        assert_eq!((read, HELD.load(Relaxed)), (77, 1));
    }
}
