//! A thread of ours that looks at blocks of a walk while the walk's thread commits them in order. After EngineHook's (see [`super`]).
//!
//! It sleeps between walks, is woken as one begins, and reads the engine's memory only inside a walk, between the board's opening and its closing. It never
//! asks the engine what goes by the thread that asks: how strands fade is worked out for the walk's thread, whose kind comes with the job; what is left makes
//! the entry's look void, and the walk's thread looks itself at its turn.
//!
//! It stands at the ordinary priority, below the threads of the engine's frame: where no processor is free it does not run, and the walk is the walk alone.
//! Only while the walk's thread sleeps for it at the walk's end does it stand above them, for the few entries it is still at. Should it ever end by an
//! error, it leaves its walk first, what it was at is looked at by the walk's thread, and later walks go without it.
use std::cell::UnsafeCell;
use std::os::windows::io::AsRawHandle;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::thread::JoinHandle;
use std::time::Duration;

use windows_sys::Win32::System::Threading::{SetThreadPriority, THREAD_PRIORITY_NORMAL, THREAD_PRIORITY_TIME_CRITICAL};
use xiaohu_native_ray_gather::handover::{Board, From};
use xiaohu_native_ray_gather::head::Head;
use xiaohu_native_ray_gather::mem::Process;
use xiaohu_native_ray_gather::title::Elsewhere;
use xiaohu_native_ray_gather::walk::{Looks, look_block_while};
use xiaohu_native_ray_gather::world::World;

use super::asked::Asked;
use super::place;
use super::walk::BLOCK;

/// One helper: EngineHook measured two and three beside it, and the second took 2 % more off the walk.
const ME: usize = 0;
/// With fewer the walk goes alone: some sixteen threads of the engine's frame want a processor. (Reasoned by EngineHook, not measured.)
pub(super) const PROCESSORS: usize = 12;
/// So many walks can have it at once: the engine may walk its scenes on more than one thread.
const DESKS: usize = 2;
/// The blocks a board holds. A longer walk goes alone.
const ROOM: usize = 256;

static TAKEN: AtomicBool = AtomicBool::new(false);

/// Whether walks are to have it, from now on.
pub(super) fn take(taken: bool) {
    TAKEN.store(taken, Release);
}

pub(super) fn is_taken() -> bool {
    TAKEN.load(Acquire)
}

/// What it needs to know of the walk it is inside.
#[derive(Clone, Copy)]
struct Job {
    scene: u64,
    world: World,
    head: Head,
    /// No entry from here on is read.
    end: u32,
    /// How the walk's thread rounds and what it does with the smallest numbers, and its kind.
    mxcsr: u32,
    kind: u32,
}

/// One walk's board.
struct Desk {
    held: AtomicBool,
    board: Board<Looks>,
    job: UnsafeCell<Option<Job>>,
}

// SAFETY: the job is written by the walk that holds the desk, while its board is closed and no helper inside; the helper reads it only inside.
unsafe impl Sync for Desk {}

fn mxcsr() -> u32 {
    let mut value = 0u32;
    // SAFETY: puts the register into the local.
    unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut value, options(nostack, preserves_flags)) };
    value
}

fn set_mxcsr(value: u32) {
    // SAFETY: a value read from the same register on another thread.
    unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &raw const value, options(nostack, preserves_flags, readonly)) };
}

fn desks() -> &'static [Desk; DESKS] {
    static ALL: OnceLock<[Desk; DESKS]> = OnceLock::new();
    ALL.get_or_init(|| std::array::from_fn(|_| Desk { held: AtomicBool::new(false), board: Board::new(ROOM, 1, Looks::default), job: UnsafeCell::new(None) }))
}

/// The helper, made with the first walk that takes one; it lives as long as the process. None: Windows gave no thread, or it has ended.
fn helper() -> Option<&'static JoinHandle<()>> {
    static IT: OnceLock<Option<JoinHandle<()>>> = OnceLock::new();
    let made = || {
        let desks = desks();
        std::thread::Builder::new()
            .name("ray gather".into())
            .spawn(move || run(desks))
            .inspect_err(|e| tracing::warn!("the engine: no thread to help gather what rays can hit: {e}"))
            .ok()
    };
    IT.get_or_init(made).as_ref().filter(|it| !it.is_finished())
}

/// Leaves the walk, however it goes: the walk's thread waits for that.
struct Inside<'a>(&'a Board<Looks>);

impl Drop for Inside<'_> {
    fn drop(&mut self) {
        self.0.leave(ME);
    }
}

fn run(desks: &'static [Desk; DESKS]) {
    // SAFETY: the engine's memory is read only inside a walk, where the walk's thread reads the same.
    let m = unsafe { Process::new() };
    loop {
        let mut looked = 0;
        for desk in desks {
            if !desk.board.enter(ME) {
                continue;
            }
            let _inside = Inside(&desk.board);
            // SAFETY: inside: the job is this walk's, and is not written until this thread has left.
            let Some(job) = (unsafe { *desk.job.get() }) else { continue };
            set_mxcsr(job.mxcsr);
            let title = Elsewhere::new(&Asked, job.kind);
            looked += desk.board.help(|k, rows, hold| {
                rows.clear();
                rows.afar = true;
                let from = k as u32 * BLOCK;
                look_block_while(&m, &title, &job.world, &job.head, job.scene, from, job.end.min(from + BLOCK), rows, || hold.on());
            });
        }
        if looked == 0 {
            std::thread::park();
        }
    }
}

/// While the walk's thread sleeps for it (`up`) it stands above all: the engine's threads wait for a processor by the dozen, and behind them it would wait for
/// turns of a time slice.
fn lift(helper: &JoinHandle<()>, up: bool) {
    // SAFETY: the handle of a thread of ours, which the handle keeps.
    unsafe { SetThreadPriority(helper.as_raw_handle(), if up { THREAD_PRIORITY_TIME_CRITICAL } else { THREAD_PRIORITY_NORMAL }) };
}

/// Since the last line: walks with it and without though they were to have it; their blocks, those the walk's thread looked at itself, and those of them the
/// helper had been too slow with; entries whose look was void; times the walk's thread slept for it.
static HELPED: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

fn note(now: [u64; 7]) {
    super::add(&HELPED, now);
}

/// For the log, behind what the walks took.
pub(super) fn said() -> String {
    let [walks, without, blocks, own, slow, void, slept] = super::taken(&HELPED);
    if walks + without == 0 {
        return String::new();
    }
    format!(
        "; the helper looked at {} of {blocks} blocks in {walks} walks ({slow} given up for it was slow, {void} things looked at again, slept for {slept} times); {without} walks without it",
        blocks.saturating_sub(own)
    )
}

/// Whether a walk of so many blocks has a board, and work for two.
fn fits(blocks: usize) -> bool {
    (2..=ROOM).contains(&blocks)
}

/// A walk with the helper, from the board's opening to its closing.
pub(super) struct Helped {
    helper: &'static JoinHandle<()>,
    desk: &'static Desk,
    blocks: usize,
    own: u64,
    slow: u64,
}

/// By the walk's thread, before its first block: the helper for a walk of `end` entries, if it can have it.
pub(super) fn open(scene: u64, world: World, head: Head, end: u32) -> Option<Helped> {
    if !is_taken() {
        return None;
    }
    let blocks = end.div_ceil(BLOCK) as usize;
    let opened = || {
        let (kind, helper) = (place::thread_kind().filter(|_| fits(blocks))?, helper()?);
        let desk = desks().iter().find(|desk| desk.held.compare_exchange(false, true, SeqCst, SeqCst).is_ok())?;
        // SAFETY: the desk is this walk's and its board is closed: nobody is inside.
        unsafe { *desk.job.get() = Some(Job { scene, world, head, end, mxcsr: mxcsr(), kind }) };
        desk.board.open(blocks);
        helper.thread().unpark();
        Some(Helped { helper, desk, blocks, own: 0, slow: 0 })
    };
    let it = opened();
    if it.is_none() {
        note([0, 1, 0, 0, 0, 0, 0]);
    }
    it
}

impl Helped {
    /// What was seen in block `k`, those before it having been fetched: in `own` where the walk's thread had to look for itself. `look` does that.
    pub(super) fn fetch<'a>(&mut self, k: usize, own: &'a mut Looks, mut look: impl FnMut(usize, &mut Looks)) -> &'a Looks {
        let mut looked = 0;
        let desk: &'static Desk = self.desk;
        let (rows, from) = desk.board.fetch(k, own, |k, rows| {
            looked += 1;
            look(k, rows);
        });
        self.own += looked;
        self.slow += u64::from(from == From::Own);
        rows
    }

    /// The walk's end. The helper is not inside any more when this comes back: what it reads is the engine's for the walk's time and no longer. (So there is no
    /// end to the waiting. All that is left to it is a few entries, and it leaves by whichever way it goes.) `late`: how many looks were void.
    pub(super) fn close(self, late: [u32; 4]) {
        let slept = match self.desk.board.close_within(Duration::MAX, |_, up| lift(self.helper, up)) {
            Ok(waited) | Err((_, waited)) => waited.sleeps,
        };
        self.desk.held.store(false, SeqCst);
        note([1, 0, self.blocks as u64, self.own, self.slow, late.iter().sum::<u32>().into(), slept.into()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walk_of_one_block_or_of_more_than_a_board_has_goes_alone() {
        assert_eq!([0, 1, 2, ROOM, ROOM + 1].map(fits), [false, false, true, true, false]);
    }

    #[test]
    fn it_stands_above_the_engine_only_while_it_is_slept_for() {
        use windows_sys::Win32::System::Threading::GetThreadPriority;
        let (send, wait) = std::sync::mpsc::channel::<()>();
        let helper = std::thread::spawn(move || wait.recv().unwrap_or(()));
        // SAFETY: the handle of the thread just made.
        let of = |helper: &JoinHandle<()>| unsafe { GetThreadPriority(helper.as_raw_handle()) };
        lift(&helper, true);
        assert_eq!(of(&helper), THREAD_PRIORITY_TIME_CRITICAL);
        lift(&helper, false);
        assert_eq!(of(&helper), THREAD_PRIORITY_NORMAL);
        drop(send);
        helper.join().unwrap();
    }

    /// One that ends by an error in the middle of a block: the walk ends all the same, and has every block.
    #[test]
    fn a_helper_that_ends_in_the_middle_holds_nobody_up() {
        let board = Board::new(4, 1, Looks::default);
        board.open(4);
        std::thread::scope(|s| {
            let helper = s.spawn(|| {
                assert!(board.enter(ME));
                let _inside = Inside(&board);
                board.help(|_, _, _| std::panic::resume_unwind(Box::new("on purpose")));
            });
            assert!(helper.join().is_err());
        });
        let mut looked = Vec::new();
        for k in 0..4 {
            board.fetch(k, &mut Looks::default(), |k, _| looked.push(k));
        }
        looked.sort_unstable();
        assert_eq!(looked, [0, 1, 2, 3]);
        board.close();
    }

    #[test]
    fn how_numbers_are_rounded_goes_from_thread_to_thread() {
        let own = mxcsr();
        std::thread::spawn(move || {
            let before = mxcsr();
            // (Flush to zero, as games set it.)
            set_mxcsr(own | 0x8000);
            assert_eq!(mxcsr() & 0x8000, 0x8000);
            set_mxcsr(before);
        })
        .join()
        .unwrap();
        assert_eq!(mxcsr() & 0x8000, own & 0x8000);
    }
}
