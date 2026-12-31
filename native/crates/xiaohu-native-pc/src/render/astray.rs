//! Detects when Windows keeps GPU upload heaps off the card despite abundant free VRAM, causing
//! the world to crawl (e.g. 0.5-3 FPS on affected Windows Insider builds).
//!
//! Opt-in behind `XIAOHU_NATIVE_ASTRAY_UPLOAD=1` (off by default). Requires all three conditions
//! concurrently across `>= 8` frames and `>= 10 s`:
//! - `>= 512 MiB` of card memory moved outside the card,
//! - `>= 1024 MiB` free on the card even if all demoted memory returned (distinguishing stray
//!   upload-heap placement from a genuinely full card), and
//! - slow frame times (`100 ms .. 5 s`, ignoring fast menus and long pauses/loading screens).
//!
//! When detected, records the copy-staging note via [`super::crawl`] so the next start copies
//! buffers to the card instead of using GPU upload heaps.
//!
//! Credits are in `native/NOTICE.md` and `CREDITS.md`.

use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

const MIB: u64 = 1 << 20;
const AWAY: u64 = 512 * MIB;
const ROOM: u64 = 1024 * MIB;
const SLOW: Duration = Duration::from_millis(100);
const PAUSE: Duration = Duration::from_secs(5);
const LASTS: Duration = Duration::from_secs(10);
const FRAMES: u32 = 8;

const SWITCH: &str = "XIAOHU_NATIVE_ASTRAY_UPLOAD";

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on(SWITCH);
        if on {
            tracing::info!("PC renderer: stray GPU upload-heap detection active ({SWITCH}=1)");
        }
        on
    })
}

#[derive(Default)]
struct Astray {
    last: Option<Instant>,
    since: Option<Instant>,
    frames: u32,
    found: bool,
}

impl Astray {
    const fn new() -> Self {
        Self { last: None, since: None, frames: 0, found: false }
    }

    /// Observes one frame end. `memory` is `(demoted_bytes, free_if_returned_bytes)`.
    /// Returns `true` once when stray GPU upload-heap demotion is confirmed.
    fn step(&mut self, now: Instant, memory: Option<(u64, u64)>) -> bool {
        let Some(last) = self.last.replace(now) else { return false };
        let took = now.saturating_duration_since(last);
        let away = memory.is_some_and(|(away, free)| away >= AWAY && free >= ROOM);
        if self.found || !away || !(SLOW..PAUSE).contains(&took) {
            (self.since, self.frames) = (None, 0);
            return false;
        }
        let since = *self.since.get_or_insert(last);
        self.frames += 1;
        self.found = self.frames >= FRAMES && now.saturating_duration_since(since) >= LASTS;
        self.found
    }
}

/// Called once per frame from `card::look`.
pub(super) fn observe(now: Instant, memory: Option<[u64; 2]>, outside: u64) {
    if !enabled() || crate::panels::on_wine() || super::card::shares() {
        return;
    }
    let Some(card) = super::card::get() else { return };
    if !super::cvv::by_windows(&card.device) {
        return;
    }
    // DXGI `used` already accounts for our demoted local memory, so `room - used` is what stays free if it all returns.
    let pair = memory.filter(|&[_, room]| room != 0).map(|[used, room]| (outside, room.saturating_sub(used)));
    static STATE: Mutex<Astray> = Mutex::new(Astray::new());
    let detected = STATE.lock().unwrap_or_else(PoisonError::into_inner).step(now, pair);
    if detected {
        let (away, free) = pair.unwrap_or_default();
        super::crawl::record_stray_copies(away, free);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(ms: u64, away: u64, free: u64, seconds: u64) -> bool {
        let (mut astray, start) = (Astray::default(), Instant::now());
        (0..=seconds * 1000 / ms).any(|i| astray.step(start + Duration::from_millis(i * ms), Some((away * MIB, free * MIB))))
    }

    #[test]
    fn switch_is_off_by_default_and_crawling_world_with_room_is_found() {
        if std::env::var_os(SWITCH).is_none() {
            assert!(!enabled());
        }
        assert!(found(1400, 2455, 13757, 20));
        assert!(found(325, 2343, 15048, 20));
        assert!(found(274, 885, 1600, 20));
    }

    #[test]
    fn fast_menus_full_cards_and_pauses_are_ignored() {
        assert!(!found(8, 2199, 17429, 60));
        assert!(!found(300, 2000, 300, 60));
        assert!(!found(300, 34, 13607, 60));
        assert!(!found(300, 2343, 15048, 8));
        assert!(!found(6000, 2343, 15048, 120));
    }

    #[test]
    fn requires_unbroken_window_and_fires_once() {
        let (mut astray, mut now) = (Astray::default(), Instant::now());
        let bad = Some((2343 * MIB, 15048 * MIB));
        let mut run = |ms: u64, memory, frames: u32| {
            (0..frames)
                .filter(|_| {
                    now += Duration::from_millis(ms);
                    astray.step(now, memory)
                })
                .count()
        };
        assert_eq!(run(300, bad, 30), 0);
        assert_eq!((run(8, bad, 1), run(300, bad, 30)), (0, 0));
        assert_eq!((run(300, None, 1), run(300, bad, 30)), (0, 0));
        assert_eq!(run(300, bad, 200), 1);
    }
}
