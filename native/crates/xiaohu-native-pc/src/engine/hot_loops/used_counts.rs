//! Of the engine's table of counts only the blocks a job has a part in are written when it starts or ends (`XIAOHU_NATIVE_PC_USED_COUNTS=1`, only with the
//! loops of [`super`]; off until it is measured).
//!
//! The engine writes all of the table every time, though a job's row is mostly empty: so every thread that starts or ends one takes all of the table's lines
//! of the cache from the thread that did so before. A block that is left out holds what it held. That is right only if the last plane says of each job
//! whether it still waits for something, as every write leaves it. So once a frame each table is written whole, one time in [`ONE_IN`] it is
//! looked through, and if it is ever not so, every block is written from then on ([`still_in_step`]).
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use super::STRIDE;

const SWITCH: &str = "XIAOHU_NATIVE_PC_USED_COUNTS";
const SPREAD: u32 = 0x9E37_79B1;
const ONE_IN: u64 = 1024;
const PLACES: usize = 64;

static ASKED: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
thread_local!(pub(super) static LIT_FOR_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
static WRITTEN: Written = Written::NONE;
static LOOKS: AtomicU64 = AtomicU64::new(0);
static BLOCKS: AtomicU64 = AtomicU64::new(0);
static CHECKED: AtomicU64 = AtomicU64::new(0);

pub(super) fn ask() {
    let asked = xiaohu_native_core::switch::on(SWITCH);
    ASKED.store(asked, Relaxed);
    tracing::info!("the engine: a job that starts or ends writes {} ({SWITCH})", if asked { "only the blocks of counts it uses" } else { "every block of counts" });
}

#[inline]
fn is_asked() -> bool {
    #[cfg(test)]
    if LIT_FOR_TEST.get() {
        return true;
    }
    ASKED.load(Relaxed)
}

/// Whether the job that starts or ends now may leave out the blocks it has no part in.
///
/// # Safety
/// `graph` is a graph of jobs of the engine's, whose lock the caller holds.
pub(super) unsafe fn only(graph: *mut u8) -> bool {
    if !is_asked() {
        return false;
    }
    let image = crate::render::frames::now() as u32;
    if !WRITTEN.first_of(graph as usize, image) {
        // SAFETY: by contract; the clock can always be read.
        return unsafe { std::arch::x86_64::_rdtsc() } % ONE_IN != 0 || unsafe { still_in_step(graph) };
    }
    // SAFETY: by contract: the graph's rows, and how many there are.
    unsafe {
        let rows = graph.add(0x1aa0).cast::<*const [u8; STRIDE]>().read();
        let jobs = u32::from(graph.add(0x1aa8).cast::<u16>().read());
        if jobs != 0 {
            tell(blocks_used(&*rows.add((image.wrapping_mul(SPREAD) % jobs) as usize)));
        }
    }
    false
}

/// # Safety
/// As [`only`].
unsafe fn still_in_step(graph: *mut u8) -> bool {
    CHECKED.fetch_add(1, Relaxed);
    let counts = unsafe { &*graph.add(0x310).cast::<[[u8; STRIDE]; 8]>() };
    let kept = in_step(counts);
    if !kept {
        ASKED.store(false, Relaxed);
        tracing::warn!(
            "the engine: its table of counts is not what the starts and ends of jobs made it: every block is written from now on ({SWITCH})"
        );
    }
    kept
}

fn in_step(counts: &[[u8; STRIDE]; 8]) -> bool {
    let (waits, planes) = counts.split_last().expect("eight planes");
    (0..STRIDE).all(|at| waits[at] == planes.iter().fold(0, |any, plane| any | plane[at]))
}

struct Written([AtomicU64; PLACES]);

impl Written {
    const NONE: Written = Written([const { AtomicU64::new(u64::MAX) }; PLACES]);

    fn first_of(&self, graph: usize, image: u32) -> bool {
        let mixed = (graph as u64 >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let now = mixed << 32 | u64::from(image);
        let last = &self.0[(mixed >> 58) as usize];
        let first = last.load(Relaxed) != now;
        if first {
            last.store(now, Relaxed);
        }
        first
    }
}

fn blocks_used(row: &[u8; STRIDE]) -> u64 {
    row.chunks(32)
        .filter(|block| block.iter().any(|&byte| byte != 0))
        .count() as u64
}

fn tell(used: u64) {
    let blocks = BLOCKS.fetch_add(used, Relaxed) + used;
    let looks = LOOKS.fetch_add(1, Relaxed) + 1;
    if looks.is_power_of_two() && looks.trailing_zeros() % 3 == 0 {
        tracing::info!(
            "the engine: one job looked at {looks} times, once a frame in each graph: {:.1} of the {} blocks of counts are used; the table was right the {} times it was checked ({SWITCH})",
            blocks as f64 / looks as f64,
            STRIDE.div_ceil(32),
            CHECKED.load(Relaxed)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_the_counts_of_each_graph_are_written_once_an_image() {
        let written = Written::NONE;
        let graphs: Vec<usize> = (0..14).map(|n| 0x1_4000_0000 + n * 0x1ac0).collect();
        for image in [0, 1, 2, 7] {
            for &graph in &graphs {
                assert!(written.first_of(graph, image), "graph {graph:#x}, image {image}");
            }
        }
        let alone = Written::NONE;
        let firsts = [0, 0, 0, 1, 1, 2].map(|image| alone.first_of(graphs[3], image));
        assert_eq!(firsts, [true, false, false, true, false, true]);
    }

    #[test]
    fn two_graphs_in_one_place_are_written_more_often_never_less() {
        let place = |graph: usize| (graph as u64 >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 58;
        let one = 0x1_4000_0000;
        let other = (1..).map(|n| one + n * 0x1ac0).find(|&graph| place(graph) == place(one)).expect("another one there");
        let written = Written::NONE;
        for image in 0..3 {
            for graph in [one, other, one, other] {
                assert!(written.first_of(graph, image));
            }
        }
    }

    #[test]
    fn a_count_that_does_not_show_in_what_waits_is_seen() {
        let mut counts = [[0; STRIDE]; 8];
        assert!(in_step(&counts));
        for (plane, at) in [(0, 0), (3, 40), (6, STRIDE - 1)] {
            counts[plane][at] = 5;
            assert!(!in_step(&counts), "plane {plane}");
            counts[7][at] = 5;
            assert!(in_step(&counts));
        }
        counts[7][100] = 1;
        assert!(!in_step(&counts));
    }

    #[test]
    fn a_block_counts_once_and_the_last_is_half_a_block() {
        let mut row = [0; STRIDE];
        assert_eq!(blocks_used(&row), 0);
        for at in [0, 31, 32, STRIDE - 1] {
            row[at] = 1;
        }
        assert_eq!(blocks_used(&row), 3);
        assert_eq!(blocks_used(&[1; STRIDE]), STRIDE.div_ceil(32) as u64);
    }
}
