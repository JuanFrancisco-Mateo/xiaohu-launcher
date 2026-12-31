//! Dynamic distance-band VRAM pressure guard driven by DXGI usage and WDDM demotion.
//!
//! Opt-in behind `XIAOHU_NATIVE_VRAM_PRESSURE=1` (off by default).
//! - Thins distant texture distance bands (`0..=2`) first before touching the nearest band (`3`),
//!   helping constrained (`< 10 GiB`) cards and high-resolution native + ray-traced 12 GB setups
//!   reclaim streamed texture VRAM without blurring near surfaces.
//! - Escalates on sustained DXGI budget overshoot (`120` frames), zero free VRAM (`30` frames),
//!   or WDDM demotion (`> 256 MiB` -> level 3, `> 1024 MiB` -> level 4), with a `64 MiB` hold
//!   threshold on constrained cards and exponential bounce backoff (`150 << bounces` frames).
//!
//! Credits are in `native/NOTICE.md` and `CREDITS.md`.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};

const MIB: u64 = 1 << 20;

/// Physical dedicated VRAM threshold below which constrained-VRAM caps apply (`< 10 GiB`).
pub(super) const TIGHT_DEDICATED: u64 = 10 << 30;
pub(super) const MOST_PRESSURE: u32 = 4;

const CARD_OVER_MOST: u32 = 2;
const RAISE_FRAMES: u32 = 8;
const LOWER_FRAMES: u32 = 150;
const BOUNCE_FRAMES: u32 = 300;
const MOST_BOUNCES: u32 = 3;
const DEMOTED_LEVEL_THREE: u64 = 256 * MIB;
const DEMOTED_LEVEL_FOUR: u64 = 1024 * MIB;
const DEMOTED_HOLD: u64 = 64 * MIB;
const SUSTAINED_OVERSHOOT_FRAMES: u32 = 120;
const ZERO_FREE_FRAMES: u32 = 30;

const SWITCH: &str = "XIAOHU_NATIVE_VRAM_PRESSURE";

/// Whether the dynamic distance-band VRAM pressure guard is enabled (`XIAOHU_NATIVE_VRAM_PRESSURE=1`, off by default).
pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on(SWITCH);
        if on {
            tracing::info!("PC renderer: distance-band VRAM pressure guard active ({SWITCH}=1)");
        }
        on
    })
}

#[inline]
pub(super) fn is_tight_card(dedicated: u64, room: u64) -> bool {
    if dedicated != 0 {
        dedicated < TIGHT_DEDICATED
    } else {
        room != 0 && room < TIGHT_DEDICATED
    }
}

/// Computes `(effective_ceiling, target)` for streaming mip pressure.
/// On `< 10 GiB` cards, caps the streaming ceiling at 85% of physical dedicated VRAM with a
/// `max(effective / 12, 384 MiB)` margin; on `>= 10 GiB` cards, uses `max(room / 32, 256 MiB)`.
pub(super) fn target_for(room: u64, dedicated: u64) -> (u64, u64) {
    if room == 0 {
        return (0, 0);
    }
    if is_tight_card(dedicated, room) {
        let effective = if dedicated != 0 { room.min(dedicated.saturating_mul(85) / 100) } else { room };
        let margin = (effective / 12).max(384 * MIB);
        (effective, effective.saturating_sub(margin))
    } else {
        let margin = (room / 32).max(256 * MIB);
        (room, room.saturating_sub(margin))
    }
}

/// Distance-band mip drops for pressure `level` (`0..=4`) and distance `band` (`0` farthest .. `3` nearest).
const DROPS: [[u32; 4]; 5] = [
    [0, 0, 0, 0],
    [1, 1, 0, 0],
    [2, 1, 1, 0],
    [3, 2, 1, 1],
    [3, 2, 2, 2],
];

#[inline]
pub(super) fn adaptive_drop_for(level: u32, band: u32) -> u32 {
    DROPS[level.min(MOST_PRESSURE) as usize][band.min(3) as usize]
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    card_floor: Option<u32>,
    demoted: u64,
    overshoot: bool,
    zero_free: bool,
    tight_card: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct State {
    level: u32,
    hot: u32,
    calm: u32,
    bounces: u32,
    since_lower: u32,
    overshoot_frames: u32,
    zero_free_frames: u32,
}

impl State {
    const NEW: Self = Self {
        level: 0,
        hot: 0,
        calm: 0,
        bounces: 0,
        since_lower: u32::MAX,
        overshoot_frames: 0,
        zero_free_frames: 0,
    };

    fn step(&mut self, s: Sample) -> Option<u32> {
        self.since_lower = self.since_lower.saturating_add(1);
        self.overshoot_frames = if s.overshoot { self.overshoot_frames.saturating_add(1) } else { 0 };
        self.zero_free_frames = if s.zero_free { self.zero_free_frames.saturating_add(1) } else { 0 };

        let mut floor = s.card_floor.unwrap_or(0);
        let demotion_counts = s.tight_card || s.overshoot || floor > 0;
        if (demotion_counts && s.demoted > DEMOTED_LEVEL_FOUR) || self.zero_free_frames >= ZERO_FREE_FRAMES {
            floor = MOST_PRESSURE;
        } else if (demotion_counts && s.demoted > DEMOTED_LEVEL_THREE) || self.overshoot_frames >= SUSTAINED_OVERSHOOT_FRAMES {
            floor = floor.max(3);
        }

        if self.level < floor {
            self.calm = 0;
            self.hot += 1;
            if self.hot >= RAISE_FRAMES {
                self.hot = 0;
                if self.since_lower <= BOUNCE_FRAMES {
                    self.bounces = (self.bounces + 1).min(MOST_BOUNCES);
                }
                self.level += 1;
                return Some(self.level);
            }
            return None;
        }

        self.hot = 0;
        let full_holds = s.demoted >= DEMOTED_HOLD && (s.tight_card || s.card_floor != Some(0));
        if full_holds || self.level == floor {
            self.calm = 0;
            return None;
        }

        self.calm += 1;
        if self.level > 0 && self.calm >= LOWER_FRAMES << self.bounces {
            self.calm = 0;
            self.level -= 1;
            self.since_lower = 0;
            if self.level == 0 {
                self.bounces = self.bounces.saturating_sub(1);
            }
            return Some(self.level);
        }
        None
    }
}

#[inline]
fn over_budget_floor(tight_card: bool) -> u32 {
    if tight_card { CARD_OVER_MOST } else { MOST_PRESSURE }
}

static LEVEL: AtomicU32 = AtomicU32::new(0);
static STATE: Mutex<State> = Mutex::new(State::NEW);

/// Lock-free distance-band mip drop queried by `engine::small::level`.
#[inline]
pub(crate) fn band_drop(band: u32) -> u32 {
    if !enabled() {
        return 0;
    }
    adaptive_drop_for(LEVEL.load(Relaxed), band)
}

/// Samples current local VRAM `[used, room]`, physical dedicated memory, and WDDM demoted bytes
/// once per frame (from `card::look`).
pub(super) fn observe(memory: Option<[u64; 2]>, dedicated: u64, demoted: u64) {
    if !enabled() {
        return;
    }
    let Some([used, room]) = memory.filter(|&[_, room]| room != 0) else { return };
    let tight_card = is_tight_card(dedicated, room);
    let (effective, target) = target_for(room, dedicated);
    let card_floor = if used >= effective {
        Some(over_budget_floor(tight_card))
    } else if used >= target {
        Some(1)
    } else {
        Some(0)
    };
    let sample = Sample {
        card_floor,
        demoted,
        overshoot: used > effective,
        zero_free: used >= room,
        tight_card,
    };
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(level) = state.step(sample) {
        LEVEL.store(level, Relaxed);
        tracing::info!(
            "PC renderer: VRAM pressure level -> {level} ({} of {} MiB used, {} MiB demoted; {SWITCH}=1)",
            used >> 20,
            room >> 20,
            demoted >> 20
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_is_off_by_default_and_drops_thin_far_bands_first() {
        if std::env::var_os(SWITCH).is_none() {
            assert!(!enabled());
            assert_eq!(band_drop(0), 0);
        }
        assert_eq!([0, 1, 2, 3].map(|b| adaptive_drop_for(0, b)), [0, 0, 0, 0]);
        assert_eq!([0, 1, 2, 3].map(|b| adaptive_drop_for(1, b)), [1, 1, 0, 0]);
        assert_eq!([0, 1, 2, 3].map(|b| adaptive_drop_for(2, b)), [2, 1, 1, 0]);
        assert_eq!([0, 1, 2, 3].map(|b| adaptive_drop_for(3, b)), [3, 2, 1, 1]);
        assert_eq!([0, 1, 2, 3].map(|b| adaptive_drop_for(4, b)), [3, 2, 2, 2]);
    }

    #[test]
    fn tight_and_roomy_targets_preserve_headroom() {
        // 6 GB card (5920 MiB dedicated, 5152 MiB DXGI budget): 85% ceiling = 5032 MiB.
        let (eff6, tgt6) = target_for(5152 * MIB, 5920 * MIB);
        assert_eq!(eff6, (5920 * MIB) * 85 / 100);
        assert!(tgt6 < eff6 && eff6 - tgt6 >= 384 * MIB);
        // 12 GB card (12288 MiB dedicated, 11400 MiB DXGI budget): full room minus max(room/32, 256 MiB).
        let (eff12, tgt12) = target_for(11400 * MIB, 12288 * MIB);
        assert_eq!(eff12, 11400 * MIB);
        assert_eq!(eff12 - tgt12, (11400 * MIB) / 32);
    }

    #[test]
    fn wddm_demotion_escalates_and_roomy_cards_step_back_cleanly() {
        let mut s = State::NEW;
        // Constrained card with > 256 MiB demoted escalates up to level 3.
        let tight_demoted = Sample { card_floor: Some(0), demoted: 300 * MIB, overshoot: false, zero_free: false, tight_card: true };
        for _ in 0..(RAISE_FRAMES * 3) {
            s.step(tight_demoted);
        }
        assert_eq!(s.level, 3);
        // Residual 64 MiB demotion holds constrained card from stepping down.
        let residual = Sample { card_floor: Some(0), demoted: DEMOTED_HOLD, overshoot: false, zero_free: false, tight_card: true };
        for _ in 0..(LOWER_FRAMES * 2) {
            s.step(residual);
        }
        assert_eq!(s.level, 3);
        // Below 64 MiB demotion, steps down after LOWER_FRAMES.
        let calm = Sample { card_floor: Some(0), demoted: 32 * MIB, overshoot: false, zero_free: false, tight_card: true };
        for _ in 0..LOWER_FRAMES {
            s.step(calm);
        }
        assert_eq!(s.level, 2);

        // Roomy 12 GB card with post-alt-tab residual demotion but under target (`card_floor == Some(0)`) steps back down!
        let mut r = State::NEW;
        let over12 = Sample { card_floor: Some(4), demoted: 1200 * MIB, overshoot: true, zero_free: false, tight_card: false };
        for _ in 0..(RAISE_FRAMES * 2) {
            r.step(over12);
        }
        assert_eq!(r.level, 2);
        let roomy_residual = Sample { card_floor: Some(0), demoted: 300 * MIB, overshoot: false, zero_free: false, tight_card: false };
        for _ in 0..LOWER_FRAMES {
            r.step(roomy_residual);
        }
        assert_eq!(r.level, 1);
    }

    #[test]
    fn zero_free_and_sustained_overshoot_escalate_to_levels_three_and_four() {
        let mut s = State::NEW;
        let overshoot = Sample { card_floor: Some(2), demoted: 0, overshoot: true, zero_free: false, tight_card: true };
        for _ in 0..(SUSTAINED_OVERSHOOT_FRAMES + RAISE_FRAMES) {
            s.step(overshoot);
        }
        assert_eq!(s.level, 3);

        let zero = Sample { card_floor: Some(2), demoted: 0, overshoot: true, zero_free: true, tight_card: true };
        for _ in 0..(ZERO_FREE_FRAMES + RAISE_FRAMES) {
            s.step(zero);
        }
        assert_eq!(s.level, 4);
    }
}
