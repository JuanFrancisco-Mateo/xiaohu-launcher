//! Counts that many threads add to all the time, each on lines of the processor's cache of its own (`docs/PC_RENDER.md`, "The recorder").
//!
//! A line that several threads write goes from one's cache to the next one's with every write, which costs more than what is counted there. The engine
//! writes some 5,000 entries and records of views a frame, and each was counted two to four times in one place. Here a thread has a line, which it
//! shares only when there are more threads than lines; who wants to know the sum adds them up, once every some hundred frames.
//!
//! On by default. `XIAOHU_NATIVE_RENDER_APART=0` shares one cache line across threads.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering, Ordering::Relaxed};

/// Lines (a power of two: more than there are threads of the engine's that write views).
const LINES: usize = 32;

#[repr(align(64))]
#[derive(Default)]
struct Line(AtomicU64);

/// A sum since the start, with [`AtomicU64`]'s names for what is done with it.
#[derive(Default)]
pub(crate) struct Apart([Line; LINES]);

/// Whether threads keep out of each other's way here.
#[inline]
fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::default_on("XIAOHU_NATIVE_RENDER_APART");
        if on {
            tracing::info!("PC renderer: every thread counts its views on a line of its own (XIAOHU_NATIVE_RENDER_APART=0: not)");
        } else {
            tracing::info!("PC renderer: view counters share a cache line (XIAOHU_NATIVE_RENDER_APART=0)");
        }
        on
    })
}

/// The line of the calling thread.
#[inline]
fn line() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    thread_local!(static MINE: usize = if on() { NEXT.fetch_add(1, Relaxed) % LINES } else { 0 });
    MINE.with(|&n| n)
}

impl Apart {
    #[inline]
    pub(crate) fn fetch_add(&self, n: u64, _: Ordering) {
        self.fetch_add_at(line(), n);
    }

    #[inline]
    fn fetch_add_at(&self, slot: usize, n: u64) {
        self.0[slot % LINES].0.fetch_add(n, Relaxed);
    }

    pub(crate) fn load(&self, _: Ordering) -> u64 {
        self.0.iter().fold(0, |sum, l| sum.wrapping_add(l.0.load(Relaxed)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_defaults_on_and_zero_turns_it_off() {
        use std::ffi::OsStr;
        use xiaohu_native_core::switch::default_on_in;
        if std::env::var_os("XIAOHU_NATIVE_RENDER_APART").is_none() {
            assert!(on());
        }
        assert!(default_on_in("XIAOHU_NATIVE_RENDER_APART", None));
        assert!(default_on_in("XIAOHU_NATIVE_RENDER_APART", Some(OsStr::new("1"))));
        assert!(!default_on_in("XIAOHU_NATIVE_RENDER_APART", Some(OsStr::new("0"))));
        assert!(!default_on_in("XIAOHU_NATIVE_RENDER_APART", Some(OsStr::new("off"))));
    }

    #[test]
    fn nothing_is_lost_whoever_counts() {
        let count = Apart::default();
        std::thread::scope(|s| {
            for n in 1..=2 * LINES as u64 {
                let count = &count;
                s.spawn(move || (0..1000).for_each(|_| count.fetch_add(n, Relaxed)));
            }
        });
        let lines = 2 * LINES as u64;
        assert_eq!(count.load(Relaxed), 1000 * lines * (lines + 1) / 2);
        assert_eq!((align_of::<Apart>(), size_of::<Apart>()), (64, 64 * LINES));

        // Verify summing across all distinct cache-line slots regardless of env switch.
        let spread = Apart::default();
        for slot in 0..LINES {
            spread.fetch_add_at(slot, slot as u64 + 1);
        }
        assert_eq!(spread.load(Relaxed), (LINES as u64) * (LINES as u64 + 1) / 2);
    }
}
