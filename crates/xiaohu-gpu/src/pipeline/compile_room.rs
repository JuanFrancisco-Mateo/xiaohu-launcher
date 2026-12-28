//! A driver's compile starts only while Windows can still promise the memory
//! it may take (`XIAOHU_COMPILE_ROOM`, alias `VICTORY_COMPILE_ROOM`, default
//! off).
//!
//! The driver compiles inside this process. Where its compiler finds no memory
//! it may end the process, and nothing outside it can catch that: the tries
//! after an `E_OUTOFMEMORY` (`super::refused`) come only after a driver that
//! answers. So the memory is looked at before: what Windows can still promise,
//! with what the page files may still grow by, must hold what this compile and
//! those under way are reckoned to take, and leave [`FLOOR`].
//!
//! Where it does, nothing is changed: one question to the system (a few
//! microseconds) before a compile that takes milliseconds to seconds. Where it
//! does not, a worker waits for the others to end, [`WORKER_WAIT`] at most. If
//! a thread of the title stands still for this pipeline it is [`TITLE_WAIT`],
//! which is less than most of the compiles it waits for otherwise. After that
//! the pipeline is refused as the driver refuses one, "out of memory": what it
//! draws is left out, and `super::refused` has it made once there is room
//! again. (So it needs `XIAOHU_PIPELINE_LATER`, which is on.)
//!
//! A try made later is never turned away for a small PC's sake: `super::refused`
//! starts one with 1.5 GB to spare, which is [`FLOOR`] and the most one compile
//! is reckoned to take ([`MOST`]).

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Left for everything else once all compiles have what they are reckoned to take.
const FLOOR: u64 = 512 << 20;
/// The most a compile is reckoned to take.
const MOST: u64 = 1 << 30;
/// The longest a title thread waits here for one pipeline.
const TITLE_WAIT: Duration = Duration::from_millis(200);
/// The longest a worker waits that nobody waits for.
const WORKER_WAIT: Duration = Duration::from_secs(10);
const LOOK_AGAIN: Duration = Duration::from_millis(20);
/// How many pipelines put off are each said in a line of their own; past it, every power of two.
const SAID: u64 = 32;

/// What the compiles under way are reckoned to take.
static UNDER_WAY: Mutex<u64> = Mutex::new(0);
/// Compiles that waited and then began, and those put off.
static WAITED: AtomicU64 = AtomicU64::new(0);
static PUT_OFF: AtomicU64 = AtomicU64::new(0);

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = xiaohu_core::switch::on_either("XIAOHU_COMPILE_ROOM", "VICTORY_COMPILE_ROOM");
        let on = asked && crate::perf_flags::pipeline_later();
        if asked {
            tracing::info!(on, "pipelines: a compile starts only while Windows can promise it memory (XIAOHU_COMPILE_ROOM)");
        }
        on
    })
}

/// `XIAOHU_COMPILE_ROOM_TEST_MB` (test only): no more than so much is there to be promised.
fn pretended() -> u64 {
    static MOST_THERE: OnceLock<u64> = OnceLock::new();
    *MOST_THERE.get_or_init(|| {
        let mb = std::env::var("XIAOHU_COMPILE_ROOM_TEST_MB").ok().and_then(|v| v.trim().parse::<u64>().ok());
        if let Some(mb) = mb {
            tracing::info!(mb, "test: compiles go by no more memory than this (XIAOHU_COMPILE_ROOM_TEST_MB)");
        }
        mb.map_or(u64::MAX, |mb| mb.saturating_mul(1 << 20))
    })
}

/// What Windows can still promise, `enough` or more told without the page files' growth.
pub(super) fn promised(enough: u64) -> Option<u64> {
    let now = xiaohu_core::commit::system_commit()?;
    let live = now.limit.saturating_sub(now.used);
    let free = if live >= enough {
        live
    } else {
        super::commit_ceiling_cached(now.limit).max(now.limit).saturating_sub(now.used)
    };
    Some(free.min(pretended()))
}

/// Whether one that takes `own` may begin beside those that take `under_way`. What is not known
/// stands in no compile's way.
fn fits(free: Option<u64>, under_way: u64, own: u64) -> bool {
    free.is_none_or(|free| free >= needed(under_way, own))
}

fn needed(under_way: u64, own: u64) -> u64 {
    FLOOR.saturating_add(under_way).saturating_add(own)
}

/// Whether to go on waiting after `waited`.
fn waits_on(waited: Duration, title_waits: bool) -> bool {
    waited < if title_waits { TITLE_WAIT } else { WORKER_WAIT }
}

/// A compile under way; over when it is dropped.
pub(in crate::pipeline) struct UnderWay(u64);

impl Drop for UnderWay {
    fn drop(&mut self) {
        let mut under_way = UNDER_WAY.lock().unwrap_or_else(|e| e.into_inner());
        *under_way = under_way.saturating_sub(self.0);
    }
}

fn begin(own: u64) -> Option<UnderWay> {
    let mut under_way = UNDER_WAY.lock().unwrap_or_else(|e| e.into_inner());
    if !fits(promised(needed(*under_way, own)), *under_way, own) {
        return None;
    }
    *under_way += own;
    Some(UnderWay(own))
}

/// Before the driver is asked to compile one of `kind` whose programs have `ir_bytes`: held until
/// it has. The error is what a driver without memory gives.
pub(in crate::pipeline) fn enter(kind: &str, ir_bytes: usize) -> windows::core::Result<Option<UnderWay>> {
    if !on() {
        return Ok(None);
    }
    let own = reckoned(kind, ir_bytes);
    if let Some(under_way) = begin(own) {
        return Ok(Some(under_way));
    }
    short(own)
}

/// What one is reckoned to take.
fn reckoned(kind: &str, ir_bytes: usize) -> u64 {
    use crate::pipeline::permits::{CompileKind, classify_compile};
    let ir_bytes = if ir_bytes > 0 { ir_bytes } else { super::current_making_ir_bytes() };
    classify_compile(ir_bytes, CompileKind::from_str(kind)).2.min(MOST)
}

#[cold]
#[inline(never)]
fn short(own: u64) -> windows::core::Result<Option<UnderWay>> {
    // Empty upload heaps are the memory that is let go soonest.
    crate::heaps::give_back_kept_uploads(0);
    let began = Instant::now();
    loop {
        if let Some(under_way) = begin(own) {
            WAITED.fetch_add(1, Relaxed);
            return Ok(Some(under_way));
        }
        if !waits_on(began.elapsed(), super::holds_up_the_title()) {
            break;
        }
        std::thread::sleep(LOOK_AGAIN);
    }
    let n = PUT_OFF.fetch_add(1, Relaxed) + 1;
    if n <= SAID || n.is_power_of_two() {
        let mb = |bytes: u64| bytes >> 20;
        tracing::warn!(
            n,
            waited_ms = began.elapsed().as_millis() as u64,
            title_waits = super::holds_up_the_title(),
            free_mb = promised(u64::MAX).map(mb),
            wanted_mb = mb(own),
            under_way_mb = mb(*UNDER_WAY.lock().unwrap_or_else(|e| e.into_inner())),
            began_after_a_wait = WAITED.load(Relaxed),
            "pipeline: its compile is put off, Windows has not the memory to promise (XIAOHU_COMPILE_ROOM)"
        );
    }
    Err(windows::core::Error::from(windows::Win32::Foundation::E_OUTOFMEMORY))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    #[test]
    fn a_compile_begins_only_with_room_for_all_and_a_rest() {
        // 512 MB stay, 300 are under way, 200 are asked for.
        assert!(fits(Some(1012 * MB), 300 * MB, 200 * MB));
        assert!(!fits(Some(1011 * MB), 300 * MB, 200 * MB));
        assert!(fits(None, 300 * MB, 200 * MB), "not known: as without the switch");
        assert!(!fits(Some(0), 0, 0));
    }

    /// `super::super::refused` tries again from 1.5 GB on: such a try must not be put off again
    /// for its size alone.
    #[test]
    fn the_largest_alone_fits_where_a_later_try_begins() {
        assert!(fits(Some(super::super::refused::ROOM), 0, MOST));
    }

    #[test]
    fn a_title_thread_waits_no_longer_than_200_ms() {
        assert!(waits_on(Duration::from_millis(199), true));
        assert!(!waits_on(Duration::from_millis(200), true));
        // It came to wait for one whose worker had waited already.
        assert!(waits_on(Duration::from_secs(3), false) && !waits_on(Duration::from_secs(3), true));
        assert!(!waits_on(Duration::from_secs(10), false));
    }

    #[test]
    fn what_is_under_way_is_given_back() {
        let before = *UNDER_WAY.lock().unwrap();
        let held = UnderWay(7 * MB);
        *UNDER_WAY.lock().unwrap() += 7 * MB;
        drop(held);
        assert_eq!(*UNDER_WAY.lock().unwrap(), before);
    }

    #[test]
    fn one_is_reckoned_to_take_a_gigabyte_at_most() {
        assert_eq!(reckoned("compute", 16 << 20), MOST);
        assert!((1..=128 * MB).contains(&reckoned("graphics", 16 << 10)));
    }
}
