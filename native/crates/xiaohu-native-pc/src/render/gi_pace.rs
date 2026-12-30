//! World-space GI cache pacing (`XIAOHU_NATIVE_GI_CHECK_HZ`, `XIAOHU_NATIVE_GI_CACHE_HZ`,
//! `XIAOHU_NATIVE_GI_SURFACE_CELLS`; all off by default).
//!
//! Licensed under GPL-3.0-or-later.
//!
//! The title keeps bounced light around the camera in two world-space caches:
//! - the ray-hit irradiance cache (`CS_IrradianceCache_Schedule`, `29cb081b31c4db70`;
//!   `CS_IrradianceCache_ShadeVerify`, `5a51983c7d66607b`),
//! - the primary-surface cache (`CS_Primary_Schedule`, `321cc098721d9ca3`;
//!   `CS_Primary_ShadeVerify`, `ba8d7e9186d13c60`).
//!
//! Both run once per rendered frame with a fixed root-constant turnover budget (`BUDGET = 256`
//! cells per work kind) and a per-frame change check across every active cell. On console at
//! 30 fps that is 30 checks and 7,680 scheduled renewals per second; at 52-60 fps on PC the
//! caches run ~1.8-2x faster than designed.
//!
//! - `XIAOHU_NATIVE_GI_CHECK_HZ=<10..120>`: runs each cache's indirect `ShadeVerify` check at
//!   most this many times per second (staggered by half a period between the two caches so both
//!   do not drop on the same frame, and held at full rate for `SETTLE` frames at startup and
//!   after loads/pauses). A skipped check writes nothing to the dirty-cell list, identical to
//!   finding zero changed cells on that frame; scheduled renewals and new cells continue normally.
//! - `XIAOHU_NATIVE_GI_CACHE_HZ=<20..120>`: scales the schedule root constant (`BUDGET = 256`)
//!   proportionally to smoothed frame duration so cells turn over at this frame rate's pace
//!   (clamped to `LEAST = 96` so cells always renew well before the engine's 255-frame age cap).
//! - `XIAOHU_NATIVE_GI_SURFACE_CELLS=<24..255>`: caps the primary-surface schedule budget
//!   directly (its active cell list is small enough that rate scaling alone rarely binds it).
//! - `XIAOHU_NATIVE_GI_CONSOLE_PACE=1`: `GI_CHECK_HZ` and `GI_CACHE_HZ` at the console's 30, wherever
//!   the variable itself is unset (one that is set wins, `0` too). `GI_SURFACE_CELLS` stays unset:
//!   24 cells are far below the console's pace.
//!
//! In a cutscene all of them stand down and the title's own pace holds: lamps are switched there with
//! the camera's cuts.
use std::sync::{Mutex, Once, OnceLock};
use std::time::Instant;

use super::plan::Source;

/// The title's per-frame schedule budget (cells per kind of work).
const BUDGET: u32 = 256;
/// Floor for rate-scaled budgets: with ~20,000 active hit cells, 96/frame turns over in ~208
/// frames, staying below the engine's 255-frame forced-renewal age.
const LEAST: u32 = 96;
/// Floor for `XIAOHU_NATIVE_GI_SURFACE_CELLS` (~2,100 active surface cells -> ~88 frames).
const LEAST_SURFACES: u32 = 24;
/// Frames of full `BUDGET` and full check rate at startup and after a load or long hitch.
const SETTLE: u32 = 60;
/// Frame delta above this (250 ms) is treated as a load or pause, resetting `SETTLE`.
const LONG_US: u64 = 250_000;
/// Recording threads can lag a few frames behind the newest frame index; ignore small backward
/// steps instead of resetting `SETTLE`.
const LATE_MOST: u64 = 4;
/// Grace margin (1.5 ms) so frame rates at or just above the target rate never drop checks due
/// to small timing jitter.
const EARLY_US: u64 = 1_500;
/// Sentinel rate that never reduces `BUDGET` (used when only `SURFACE_CELLS` is set).
const EVERY_FRAME: u32 = 1_000_000;

/// Compute program hashes (verified in `xiaohu-native-pack` and the engine's shader table).
const CHECK_HITS: u64 = 0x5a51_983c_7d66_607b; // CS_IrradianceCache_ShadeVerify
const CHECK_SURFACES: u64 = 0xba8d_7e91_86d1_3c60; // CS_Primary_ShadeVerify
const SCHED_HITS: u64 = 0x29cb_081b_31c4_db70; // CS_IrradianceCache_Schedule
const SCHED_SURFACES: u64 = 0x321c_c098_721d_9ca3; // CS_Primary_Schedule

fn parse_check_hz(raw: &str) -> Option<u32> {
    raw.trim().parse::<u32>().ok().filter(|hz| (10..=120).contains(hz))
}

fn parse_cache_hz(raw: &str) -> Option<u32> {
    raw.trim().parse::<u32>().ok().filter(|hz| (20..=120).contains(hz))
}

fn parse_surface_cells(raw: &str) -> Option<u32> {
    raw.trim().parse::<u32>().ok().filter(|cells| (LEAST_SURFACES..BUDGET).contains(cells))
}

/// Both rates at the console's frame rate, where nobody set one.
const CONSOLE_PACE: &str = "XIAOHU_NATIVE_GI_CONSOLE_PACE";
const CONSOLE_HZ: &str = "30";

fn console_pace() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on(CONSOLE_PACE);
        if on {
            tracing::info!("PC renderer: the two light caches run at the console's pace, {CONSOLE_HZ} Hz, except in cutscenes ({CONSOLE_PACE}=1)");
        }
        on
    })
}

/// What a rate's variable says; the console's rate where it is unset and `console` is on.
fn rate_said(var: Option<String>, console: impl Fn() -> bool) -> Option<String> {
    var.filter(|said| !said.trim().is_empty()).or_else(|| console().then(|| CONSOLE_HZ.to_owned()))
}

/// Whether the title's own pace holds now, or that of `XIAOHU_NATIVE_PC_PROBE_REST`, which leaves whole frames out: cells taken away from the runs that are
/// left would make both slower than the console. (Asked only where a rate is set.)
fn stands_down() -> bool {
    crate::script_watch::cutscene_plays() || crate::engine::probe_rest::paces()
}

fn check_hz() -> Option<u32> {
    static HZ: OnceLock<Option<u32>> = OnceLock::new();
    *HZ.get_or_init(|| {
        let raw = rate_said(std::env::var("XIAOHU_NATIVE_GI_CHECK_HZ").ok(), console_pace)?;
        let hz = parse_check_hz(&raw);
        if let Some(hz) = hz {
            tracing::info!(hz, "PC renderer: GI cache change checks capped at {hz} Hz (XIAOHU_NATIVE_GI_CHECK_HZ)");
        } else if !raw.trim().is_empty() && !matches!(raw.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no") {
            tracing::warn!(value = %raw, "XIAOHU_NATIVE_GI_CHECK_HZ must be 10..=120; ignored");
        }
        hz
    })
}

fn cache_hz() -> Option<u32> {
    static HZ: OnceLock<Option<u32>> = OnceLock::new();
    *HZ.get_or_init(|| {
        let raw = rate_said(std::env::var("XIAOHU_NATIVE_GI_CACHE_HZ").ok(), console_pace)?;
        let hz = parse_cache_hz(&raw);
        if let Some(hz) = hz {
            tracing::info!(hz, "PC renderer: GI cache scheduled turnover paced to {hz} Hz (XIAOHU_NATIVE_GI_CACHE_HZ)");
        } else if !raw.trim().is_empty() && !matches!(raw.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no") {
            tracing::warn!(value = %raw, "XIAOHU_NATIVE_GI_CACHE_HZ must be 20..=120; ignored");
        }
        hz
    })
}

fn surface_cells() -> Option<u32> {
    static CELLS: OnceLock<Option<u32>> = OnceLock::new();
    *CELLS.get_or_init(|| {
        let raw = std::env::var("XIAOHU_NATIVE_GI_SURFACE_CELLS").ok()?;
        let cells = parse_surface_cells(&raw);
        if let Some(cells) = cells {
            tracing::info!(cells, "PC renderer: primary GI cache schedule capped at {cells} cells/frame (XIAOHU_NATIVE_GI_SURFACE_CELLS)");
        } else if !raw.trim().is_empty() && !matches!(raw.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no") {
            tracing::warn!(value = %raw, "XIAOHU_NATIVE_GI_SURFACE_CELLS must be 24..=255; ignored");
        }
        cells
    })
}

fn check_cache(hash: u64) -> Option<usize> {
    match hash {
        CHECK_HITS => Some(0),
        CHECK_SURFACES => Some(1),
        _ => None,
    }
}

fn schedule_cache(hash: u64) -> Option<usize> {
    match hash {
        SCHED_HITS => Some(0),
        SCHED_SURFACES => Some(1),
        _ => None,
    }
}

#[derive(Debug)]
struct Rate {
    last_frame: Option<u64>,
    last_us: u64,
    steady: u32,
    due_us: u64,
    last_ran: bool,
}

impl Rate {
    const fn new() -> Self {
        Self { last_frame: None, last_us: 0, steady: 0, due_us: 0, last_ran: true }
    }

    /// Whether the check runs at `(frame, now_us)` for `period_us`, with an initial anti-phase
    /// offset `phase_us` (`0` for hits, `period_us / 2` for surfaces) after `SETTLE` frames.
    fn runs_now(&mut self, frame: u64, now_us: u64, period_us: u64, phase_us: u64) -> bool {
        let first_due = |now: u64| now.saturating_add(period_us.saturating_sub(phase_us));
        match self.last_frame {
            Some(last) if last == frame => return self.last_ran,
            Some(last) if frame < last && last - frame <= LATE_MOST => return self.last_ran,
            Some(last) if frame > last => {
                let took = now_us.saturating_sub(self.last_us) / (frame - last);
                self.last_frame = Some(frame);
                self.last_us = now_us;
                if took >= LONG_US {
                    self.steady = 0;
                    self.due_us = first_due(now_us);
                    self.last_ran = true;
                    return true;
                }
                self.steady = self.steady.saturating_add(1);
            }
            _ => {
                self.last_frame = Some(frame);
                self.last_us = now_us;
                self.steady = 0;
                self.due_us = first_due(now_us);
                self.last_ran = true;
                return true;
            }
        }
        if self.steady < SETTLE {
            self.due_us = first_due(now_us);
            self.last_ran = true;
            return true;
        }
        if now_us + EARLY_US < self.due_us {
            self.last_ran = false;
            return false;
        }
        // (Behind a pause, a cutscene or a long frame it goes on in its own beat: begun anew from now, the two caches would be left out in the same frames
        // from then on, and their work would come in every other frame together.)
        let over = now_us.saturating_sub(self.due_us) / period_us.max(1);
        self.due_us = self.due_us.saturating_add((over + 1).saturating_mul(period_us));
        self.last_ran = true;
        true
    }
}

#[derive(Debug)]
struct Pace {
    last: Option<(u64, u64)>,
    frame_us: u64,
    steady: u32,
}

impl Pace {
    const fn new() -> Self {
        Self { last: None, frame_us: 0, steady: 0 }
    }

    fn budget(&mut self, frame: u64, now_us: u64, hz: u32) -> u32 {
        match self.last {
            Some((last, _)) if last == frame => {}
            Some((last, _)) if frame < last && last - frame <= LATE_MOST => {}
            Some((last, at)) if frame > last => {
                let took = now_us.saturating_sub(at) / (frame - last);
                self.last = Some((frame, now_us));
                if took >= LONG_US {
                    self.frame_us = 0;
                    self.steady = 0;
                } else {
                    self.frame_us = if self.frame_us == 0 { took } else { (self.frame_us * 15 + took) / 16 };
                    self.steady = self.steady.saturating_add(1);
                }
            }
            _ => {
                self.last = Some((frame, now_us));
                self.frame_us = 0;
                self.steady = 0;
            }
        }
        if !self.settled() {
            return BUDGET;
        }
        let cells = (u64::from(BUDGET) * u64::from(hz) * self.frame_us).div_ceil(1_000_000);
        cells.clamp(u64::from(LEAST), u64::from(BUDGET)) as u32
    }

    fn settled(&self) -> bool {
        self.steady >= SETTLE
    }
}

/// Whether an indirect compute dispatch for `hash` is a GI `ShadeVerify` check that is not due
/// yet and should be left out. Always `false` when `XIAOHU_NATIVE_GI_CHECK_HZ` is unset or RT is off.
pub(super) fn skip_check(hash: u64, frame: u64) -> bool {
    let Some(cache) = check_cache(hash) else { return false };
    let Some(hz) = check_hz() else { return false };
    if !super::light::rays() || stands_down() {
        return false;
    }
    static START: OnceLock<Instant> = OnceLock::new();
    static RATES: [Mutex<Rate>; 2] = [const { Mutex::new(Rate::new()) }; 2];
    let now_us = START.get_or_init(Instant::now).elapsed().as_micros() as u64;
    let period_us = 1_000_000 / u64::from(hz);
    let phase_us = if cache == 1 { period_us / 2 } else { 0 };
    let skip = !RATES[cache]
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .runs_now(frame, now_us, period_us, phase_us);
    if skip {
        static SAID: [Once; 2] = [const { Once::new() }; 2];
        SAID[cache].call_once(|| {
            tracing::info!(program = format_args!("{hash:016x}"), hz, "PC renderer: GI ShadeVerify skipped on non-due frame (first time)");
        });
    }
    skip
}

/// Reduced schedule cell budget for `hash` at `frame`, or `None` when `hash` is not a GI schedule,
/// no pacing switch is active, RT is off, or the title's own `BUDGET` applies.
pub(super) fn cells_for(hash: u64, frame: u64) -> Option<u32> {
    let _ = schedule_cache(hash)?;
    let hz = cache_hz();
    let limit = if hash == SCHED_SURFACES { surface_cells() } else { None };
    if hz.is_none() && limit.is_none() {
        return None;
    }
    if !super::light::rays() || stands_down() {
        return None;
    }
    static START: OnceLock<Instant> = OnceLock::new();
    static PACE: Mutex<Pace> = Mutex::new(Pace::new());
    let now_us = START.get_or_init(Instant::now).elapsed().as_micros() as u64;
    let mut pace = PACE.lock().unwrap_or_else(|e| e.into_inner());
    let cells = pace.budget(frame, now_us, hz.unwrap_or(EVERY_FRAME));
    let capped = match limit.filter(|_| pace.settled()) {
        Some(limit) => cells.min(limit),
        None => cells,
    };
    drop(pace);
    (capped < BUDGET).then_some(capped)
}

/// Finds the unique destination word index in `words` (built from `from`) holding `BUDGET` (256)
/// as a `Source::Constant`, preceded immediately (`dword - 1`) in the same root constant `slot` by
/// a small list index (`< 32`). Returns `None` if absent or ambiguous.
pub(super) fn budget_word_index(from: &[(u32, Source)], words: &[u32]) -> Option<usize> {
    let mut found = None;
    for &(dest, src) in from {
        let Source::Constant { slot, dword } = src else { continue };
        if dword == 0 || words.get(dest as usize).copied() != Some(BUDGET) {
            continue;
        }
        let prev_small = from.iter().any(|&(pdest, psrc)| {
            matches!(psrc, Source::Constant { slot: s, dword: d } if s == slot && d == dword - 1)
                && words.get(pdest as usize).copied().is_some_and(|v| v < 32)
        });
        if prev_small {
            if found.is_some() {
                return None;
            }
            found = Some(dest as usize);
        }
    }
    found
}

/// Replaces the verified `BUDGET` root constant in `words` with `cells`, logging once on first
/// actual write or once if the expected constant layout was not found.
pub(super) fn apply_budget(hash: u64, cells: u32, from: &[(u32, Source)], words: &mut [u32]) {
    let Some(cache) = schedule_cache(hash) else { return };
    if let Some(dest) = budget_word_index(from, words)
        && let Some(to) = words.get_mut(dest)
    {
        *to = cells;
        static SAID: [Once; 2] = [const { Once::new() }; 2];
        SAID[cache].call_once(|| {
            tracing::info!(
                program = format_args!("{hash:016x}"),
                cells,
                dest,
                "PC renderer: GI schedule budget reduced (first time)"
            );
        });
    } else {
        static MISSED: [Once; 2] = [const { Once::new() }; 2];
        MISSED[cache].call_once(|| {
            tracing::warn!(
                program = format_args!("{hash:016x}"),
                "PC renderer: GI schedule budget constant not found in root words; left at stock 256"
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs_settled(frame_us: u64, frames: u64, hz: u64, phase_us: u64) -> Vec<bool> {
        let mut rate = Rate::new();
        let period = 1_000_000 / hz;
        let settle = u64::from(SETTLE) + 1;
        (0..settle + frames)
            .map(|i| rate.runs_now(i, i * frame_us, period, phase_us))
            .skip(settle as usize)
            .collect()
    }

    fn after(frame_us: u64, frames: u64, hz: u32) -> u32 {
        let mut pace = Pace::new();
        (0..frames).fold(BUDGET, |_, i| pace.budget(i, i * frame_us, hz))
    }

    #[test]
    fn switches_reject_invalid_and_off_values() {
        assert_eq!(parse_check_hz(" 30 "), Some(30));
        for off in ["", "0", "off", "9", "121", "-30", "30.5"] {
            assert_eq!(parse_check_hz(off), None, "{off}");
        }
        assert_eq!(parse_cache_hz(" 30 "), Some(30));
        for off in ["", "0", "off", "19", "121", "-30"] {
            assert_eq!(parse_cache_hz(off), None, "{off}");
        }
        assert_eq!(parse_surface_cells(" 24 "), Some(24));
        assert_eq!(parse_surface_cells("255"), Some(255));
        for off in ["", "0", "off", "23", "256", "-24"] {
            assert_eq!(parse_surface_cells(off), None, "{off}");
        }
    }

    #[test]
    fn the_consoles_pace_fills_in_only_what_is_unset() {
        let said = |var: Option<&str>, console| rate_said(var.map(str::to_owned), || console);
        assert_eq!(said(None, false), None);
        assert_eq!(said(None, true).as_deref().and_then(parse_check_hz), Some(30));
        assert_eq!(said(None, true).as_deref().and_then(parse_cache_hz), Some(30));
        assert_eq!(said(Some("45"), true).as_deref().and_then(parse_check_hz), Some(45));
        assert_eq!(said(Some("0"), true).as_deref().and_then(parse_check_hz), None, "switched off by hand");
        assert_eq!(said(Some(" "), true).as_deref().and_then(parse_check_hz), Some(30), "said without a word");
    }

    #[test]
    fn after_a_cutscene_the_pace_goes_on_without_a_burst() {
        // (While one plays nobody asks, so the next frame asked about is many frames later.)
        let mut rate = Rate::new();
        let settle = u64::from(SETTLE) + 10;
        for i in 0..settle {
            let _ = rate.runs_now(i, i * 16_667, 33_333, 0);
        }
        let ran = (settle + 6_000..settle + 6_600).filter(|&i| rate.runs_now(i, i * 16_667, 33_333, 0)).count();
        assert!((295..=310).contains(&ran), "{ran}");
        // The two caches still take turns behind it.
        let mut both = [Rate::new(), Rate::new()];
        for i in (0..settle).chain(settle + 6_001..settle + 6_600) {
            let [hits, surfaces] = [0, 1].map(|n| both[n].runs_now(i, i * 16_667, 33_333, 16_666 * n as u64));
            assert!(hits || surfaces, "frame {i}");
        }
        let mut pace = Pace::new();
        for i in 0..settle {
            pace.budget(i, i * 16_667, 30);
        }
        let later = settle + 6_000;
        assert!((96..=140).contains(&pace.budget(later, later * 16_667, 30)));
    }

    #[test]
    fn only_known_gi_programs_match() {
        assert_eq!(check_cache(CHECK_HITS), Some(0));
        assert_eq!(check_cache(CHECK_SURFACES), Some(1));
        assert_eq!(check_cache(SCHED_HITS), None);
        assert_eq!(schedule_cache(SCHED_HITS), Some(0));
        assert_eq!(schedule_cache(SCHED_SURFACES), Some(1));
        assert_eq!(schedule_cache(0xa53a_7977_fe76_2268), None);
    }

    #[test]
    fn check_cadence_matches_target_rate_and_staggers_caches() {
        assert!(runs_settled(33_333, 300, 30, 0).iter().all(|r| *r));
        assert!(runs_settled(40_000, 300, 30, 16_666).iter().all(|r| *r));
        let at_45 = runs_settled(22_222, 900, 30, 0);
        assert!((595..=610).contains(&at_45.iter().filter(|r| **r).count()));
        assert!(at_45.windows(2).all(|w| w[0] || w[1]));
        let hits_60 = runs_settled(16_667, 600, 30, 0);
        let surf_60 = runs_settled(16_667, 600, 30, 16_666);
        assert!((295..=310).contains(&hits_60.iter().filter(|r| **r).count()));
        assert!((295..=310).contains(&surf_60.iter().filter(|r| **r).count()));
        // Anti-phase stagger: both caches never skip on the same frame at 60 fps.
        assert!(hits_60.iter().zip(&surf_60).all(|(&a, &b)| a || b));
    }

    #[test]
    fn check_settles_at_startup_and_after_load_or_pause() {
        let mut rate = Rate::new();
        for i in 0..u64::from(SETTLE) {
            assert!(rate.runs_now(i, i * 16_667, 33_333, 0), "startup frame {i}");
        }
        let paused_frame = u64::from(SETTLE) + 10;
        for i in u64::from(SETTLE)..paused_frame {
            let _ = rate.runs_now(i, i * 16_667, 33_333, 0);
        }
        let after_load_us = 5_000_000;
        for j in 0..u64::from(SETTLE) {
            assert!(
                rate.runs_now(paused_frame + j, after_load_us + j * 16_667, 33_333, 0),
                "post-load settle frame {j}"
            );
        }
    }

    #[test]
    fn schedule_budget_scales_with_frame_time_and_respects_settle() {
        assert_eq!(after(20_000, 60, 30), BUDGET);
        assert_eq!(after(21_277, 300, 30), 164);
        assert_eq!(after(16_667, 300, 30), 129);
        assert_eq!(after(33_334, 300, 30), BUDGET);
        assert_eq!(after(5_000, 300, 30), LEAST);
        assert_eq!(after(16_667, 300, EVERY_FRAME), BUDGET);
        assert!(20_000 / LEAST < 255);
        assert!(2_112 / LEAST_SURFACES < 255);
    }

    #[test]
    fn schedule_budget_handles_loads_and_out_of_order_lists() {
        let mut pace = Pace::new();
        for i in 0..100 {
            pace.budget(i, i * 20_000, 30);
        }
        let steady = pace.budget(100, 2_000_000, 30);
        assert!(steady < BUDGET);
        assert_eq!(pace.budget(99, 2_001_000, 30), steady);
        assert_eq!(pace.budget(100, 2_015_000, 30), steady);
        assert_eq!(pace.budget(101, 2_400_000, 30), BUDGET);
    }

    #[test]
    fn budget_word_index_requires_unique_predecessor_in_same_slot() {
        let c = |slot, dword| Source::Constant { slot, dword };
        assert_eq!(budget_word_index(&[(0, c(1, 0)), (1, c(1, 1)), (2, c(1, 2))], &[12, 256, 18]), Some(1));
        assert_eq!(budget_word_index(&[(4, c(0, 3)), (3, c(0, 2))], &[0, 0, 0, 17, 256]), Some(4));
        // Wrong slot, no predecessor, large predecessor, or ambiguous pair.
        assert_eq!(budget_word_index(&[(0, c(0, 0)), (1, c(1, 1))], &[12, 256]), None);
        assert_eq!(budget_word_index(&[(0, c(1, 0))], &[256]), None);
        assert_eq!(budget_word_index(&[(0, c(1, 0)), (1, c(1, 1))], &[4096, 256]), None);
        assert_eq!(
            budget_word_index(
                &[(0, c(0, 0)), (1, c(0, 1)), (2, c(1, 0)), (3, c(1, 1))],
                &[12, 256, 17, 256],
            ),
            None,
        );
    }
}
