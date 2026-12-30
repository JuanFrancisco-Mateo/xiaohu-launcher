//! What unpacking really costs the processor, and for which files (`XIAOHU_NATIVE_PC_UNPACK_COST=1`, off).
//!
//! `ms unpacking` in the line of the files is by the clock. Where the processor is full, the threads that unpack stand behind the game's, and most of that time they
//! are put aside. Here Windows' own count for the thread is asked before and after ([`QueryThreadCycleTime`]), so that one can say what is won if somebody else does it.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

use windows_sys::Win32::System::Threading::GetCurrentThread;
use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;

use super::reads::{Packing, Read, Source};

/// Whose bytes they are.
const WHOSE: [&str; 4] = ["pools' streams", "pools' blocks in the console's packing", "archives", "others"];

/// Of each: pieces, bytes unpacked, nanoseconds by the clock, and those of them the thread ran.
static SUMS: [[AtomicU64; 4]; WHOSE.len()] = [const { [const { AtomicU64::new(0) }; 4] }; WHOSE.len()];

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_PC_UNPACK_COST"))
}

/// Whose bytes a read brings: its number in [`WHOSE`]. (Asked of the read as the engine wants it. Later its bytes may lie in memory already.)
pub(super) fn whose(read: &Read) -> usize {
    match read.from {
        Source::File(file, _) if file.name.ends_with(".ttpf") => usize::from(matches!(read.packing, Packing::Blocks(_))),
        Source::File(file, _) if file.name.ends_with(".rpf") => 2,
        _ => 3,
    }
}

/// How far the clock, the processor's counter and this thread's are.
pub(super) struct Began(Instant, u64, u64);

fn counts() -> (u64, u64) {
    let mut ran = 0;
    // SAFETY: this thread's own count, and a counter every x64 processor has.
    unsafe {
        QueryThreadCycleTime(GetCurrentThread(), &mut ran);
        (std::arch::x86_64::_rdtsc(), ran)
    }
}

/// Before something is unpacked. Nothing without the switch.
pub(super) fn begins() -> Option<Began> {
    on().then(began)
}

fn began() -> Began {
    let (clock, ran) = counts();
    Began(Instant::now(), clock, ran)
}

/// It is unpacked, to so many bytes.
pub(super) fn is_over(began: Option<Began>, whose: usize, bytes: usize) {
    let Some(Began(when, clock, ran)) = began else { return };
    let nanos = when.elapsed().as_nanos() as u64;
    let (clock_now, ran_now) = counts();
    let share = (ran_now.wrapping_sub(ran) as f64 / clock_now.wrapping_sub(clock).max(1) as f64).min(1.0);
    for (sum, add) in SUMS[whose].iter().zip([1, bytes as u64, nanos, (nanos as f64 * share) as u64]) {
        sum.fetch_add(add, Relaxed);
    }
}

/// For the line of the files: what there was since the last one.
pub(super) fn line() -> String {
    let mut line = String::new();
    for (whose, sums) in WHOSE.iter().zip(&SUMS) {
        let [pieces, bytes, clock, ran] = sums.each_ref().map(|sum| sum.swap(0, Relaxed));
        if pieces > 0 {
            line += &format!("; {whose}: {pieces} pieces unpacked to {:.1} MiB, {:.1} ms at work in {:.1} by the clock", bytes as f64 / 1048576.0, ran as f64 / 1e6, clock as f64 / 1e6);
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::super::files::tests::{Folder, bytes};
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_read_is_somebodys() {
        let folder = Folder::new("unpack-cost");
        let whose = |name: &str, packing| whose(&Read { from: Source::File(folder.file(name, &bytes(100, 1)).file(), 0), stored: 1, packing, to: 0, bytes: 1, kept: None });
        assert_eq!([whose("a.ttpf", Packing::Stream), whose("a.ttpf", Packing::Blocks(1)), whose("a.rpf", Packing::Stream), whose("a.dat", Packing::Stream)], [0, 1, 2, 3]);
        assert_eq!(super::whose(&Read { from: Source::Memory(1), stored: 1, packing: Packing::Stream, to: 0, bytes: 1, kept: None }), 3);
    }

    /// A thread that stands for something is not at work, and one that works is. (Others may take the processor from it, so the bounds are wide.)
    #[test]
    fn the_time_a_thread_ran_is_told_from_the_time_that_went_by() {
        let sums = || SUMS[3].each_ref().map(|sum| sum.load(Relaxed));
        let before = sums();
        let one = began();
        std::thread::sleep(Duration::from_millis(60));
        is_over(Some(one), 3, 10);
        let stood = sums();
        assert_eq!([stood[0] - before[0], stood[1] - before[1]], [1, 10]);
        assert!(stood[2] - before[2] >= 50_000_000 && stood[3] - before[3] < 30_000_000, "{before:?} {stood:?}");
        let one = began();
        let until = Instant::now() + Duration::from_millis(60);
        while Instant::now() < until {
            std::hint::spin_loop();
        }
        is_over(Some(one), 3, 10);
        let worked = sums();
        assert!(worked[3] - stood[3] > 5_000_000 && worked[3] - stood[3] <= worked[2] - stood[2], "{stood:?} {worked:?}");
        is_over(None, 3, 10);
        assert_eq!(sums(), worked);
    }
}
