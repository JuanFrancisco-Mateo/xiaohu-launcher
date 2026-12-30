//! What the engine aims to have of each kind of thing on a card with little memory ("Streamed resources" in docs/PC_SYSTEM.md).
//!
//! The engine shows less of a kind that is over its budget: of textures, up to half of their size in both directions. For a card with less than
//! 10 GiB the budgets begin at a part of the console's. From there on they follow the room the card really has: while some is left, a kind the game
//! wants more of gets it, a little each second, up to what the console gives it; when the card comes near its limit, all of them give some back.
//!
//! On a card with more they are the console's ([`Aim::falling`]) and stay so, unless that card is full too: with rays, a high resolution or generated
//! pictures one of 12 GB can be, and then Windows moves things out of it, which costs far more than some detail of textures.
use std::sync::OnceLock;

use super::memory::PAGE;

pub(super) const KINDS: usize = 10;
/// Textures. The engine takes 200 MiB off their budget before it compares, and makes them no larger while less than 50 are left.
pub(super) const TEXTURES: usize = 0;
pub(super) const TEXTURES_LEFT: u64 = 250 << 20;
/// From this kind's budget the engine also works out the size of something else: it stays what it was at the start.
const FIXED: usize = 2;
/// So many steps lead from the least to the most.
const STEPS: u64 = 16;
/// Bytes the card has to have left for another step: what the last ones asked for is still on its way.
const ROOM: i64 = 128 << 20;
/// Deficit past the card's headroom margin that unlocks the tight small-card floor (`XIAOHU_NATIVE_SMALL_CARD_FLOOR=1`, off by itself).
const SEVERE_DEFICIT: i64 = 256 << 20;
/// Least textures budget under that tight floor (safely above the engine's 250 MiB stall limit).
const TEXTURES_EMERGENCY_MIN: u64 = 320 << 20;
/// Least total streamed target under that tight floor.
const EMERGENCY_MIN_TARGET: u64 = 1280 << 20;
/// On a larger card: the least of each, in eighths, and for so many seconds it has to have been full.
const LEAST: u64 = 5;
const FULL: u32 = 3;
/// Deep overflow floor (in eighths) on a larger card when `XIAOHU_NATIVE_VRAM_HEADROOM=1` and active + demoted memory exceeds
/// the card budget by 256 MiB (`FREE_HEADROOM` 512 MiB + 256 MiB over-budget = 768 MiB below the headroom line).
const DEEP_LEAST: u64 = 3;
const DEEP_DEFICIT: i64 = 768 << 20;
const TEXTURES_FLOOR: u64 = 320 << 20;
/// Seconds in a row there has to have been room before a larger card gets any back: what it gave up goes over some seconds, so it gives up more than it
/// had to, and would take that back at once and be full again.
const ROOMY: u32 = 10;
/// Headroom past `guard::FREE` required before a large card recovers past the engine's texture stall margin (768 MiB active free, matching `SHORT`).
const RECOVER_ROOM: i64 = 512 << 20;
/// Maximum recovery debounce on a card at the edge after repeated drop-recover swings (`10 -> 20 -> 40 -> 80 -> 160` s).
const ROOMY_MAX: u32 = 160;
/// Calm seconds after a recovery before the backoff wait resets to [`ROOMY`].
const RECOVER_CALM: u32 = 120;

/// A budget of the engine's for one kind, when it is to aim for `target` instead of the `pool` it has.
pub(super) fn lowered(share: u64, target: u64, pool: u64) -> u64 {
    lowered_with(share, target, pool, false)
}

/// Small streaming categories (<= 16 MiB: UI/Scaleform/phone/menu/script assets) stay unshrunk when
/// `XIAOHU_NATIVE_KEEP_SMALL_STREAMS=1` and the target budget is at least [`SMALL_KEEP_MIN_TARGET`]
/// (from upstream PR #1022, beTheOne, GPL-3.0-or-later).
const SMALL_CATEGORY: u64 = 16 << 20;
const SMALL_KEEP_MIN_TARGET: u64 = 1024 << 20;

fn keep_small_streams_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on("XIAOHU_NATIVE_KEEP_SMALL_STREAMS");
        if on {
            tracing::info!("streamed memory: keeping <=16 MiB UI/menu categories unshrunk (XIAOHU_NATIVE_KEEP_SMALL_STREAMS=1)");
        }
        on
    })
}

pub(super) fn lowered_with(share: u64, target: u64, pool: u64, keep_small: bool) -> u64 {
    if share == 0 || pool == 0 {
        return 0;
    }
    if keep_small && share <= SMALL_CATEGORY && target >= SMALL_KEEP_MIN_TARGET {
        return share & !(PAGE as u64 - 1);
    }
    ((u128::from(share) * u128::from(target) / u128::from(pool)) as u64) & !(PAGE as u64 - 1)
}

fn lowered_fraction(share: u64, num: u64, den: u64, keep_small: bool) -> u64 {
    if keep_small && share <= SMALL_CATEGORY {
        return share & !(PAGE as u64 - 1);
    }
    lowered(share, num, den)
}

fn emergency_floor_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on("XIAOHU_NATIVE_SMALL_CARD_FLOOR");
        if on {
            tracing::info!("streamed memory: small-card tight VRAM floor active (XIAOHU_NATIVE_SMALL_CARD_FLOOR=1)");
        }
        on
    })
}

fn recover_full_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = super::ram::on("XIAOHU_NATIVE_AIM_RECOVER");
        if !on {
            tracing::info!("streamed memory: large-card budget recovery keeps engine texture stall margin (XIAOHU_NATIVE_AIM_RECOVER=0)");
        }
        on
    })
}

/// The budgets of all kinds.
#[derive(Clone, Debug)]
pub(super) struct Aim {
    least: [u64; KINDS],
    emergency: [u64; KINDS],
    deep_least: [u64; KINDS],
    most: [u64; KINDS],
    pub(super) now: [u64; KINDS],
    /// Seconds in a row the card was full, of a larger one ([`Self::falling`]).
    full: Option<u32>,
    /// Seconds in a row a small card had a severe deficit while allowed to step down to `emergency`.
    severe: u32,
    /// And seconds in a row it had room.
    roomy: u32,
    /// Whether a real `< 10 GiB` card may step below `least` down to `emergency` under sustained severe deficit.
    allow_emergency: bool,
    /// Whether a larger card may go down to [`Self::deep_least`] when it overflows even past [`Self::least`].
    deep: bool,
    /// Whether a larger card ([`Self::falling`]) recovers back to `most` after sustained clear headroom even when `used[i] + near < now`.
    recover_full: bool,
    /// Consecutive seconds with clear recovery headroom (`recover_left >= RECOVER_ROOM`, PC RAM spare, FG not resting).
    recover_roomy: u32,
    /// Current wait in seconds before unconditional recovery starts; doubles up to [`ROOMY_MAX`] on rapid re-drops.
    recover_wait: u32,
    /// Seconds since the last unconditional recovery step (`None` once [`RECOVER_CALM`] elapses or after a drop).
    since_recover: Option<u32>,
}

impl Aim {
    /// `most`: the engine's own; `small_card`: whether the physical card has less than 10 GiB.
    pub(super) fn new(most: [u64; KINDS], target: u64, pool: u64, small_card: bool) -> Aim {
        let keep_small = keep_small_streams_on();
        let least = most.map(|share| lowered_with(share, target.min(pool), pool, keep_small));
        let tight = ((u128::from(target) * 55 / 100) as u64).max(EMERGENCY_MIN_TARGET).min(target).min(pool);
        let mut emergency = most.map(|share| lowered_with(share, tight, pool, keep_small));
        emergency[TEXTURES] = emergency[TEXTURES].max(TEXTURES_EMERGENCY_MIN.min(least[TEXTURES]));
        emergency[FIXED] = least[FIXED];
        Aim {
            least,
            emergency,
            deep_least: least,
            most,
            now: least,
            full: None,
            severe: 0,
            roomy: 0,
            allow_emergency: small_card && emergency_floor_on(),
            deep: false,
            recover_full: false,
            recover_roomy: 0,
            recover_wait: ROOMY,
            since_recover: None,
        }
    }

    /// Of a card with room for all of them: they begin at the most.
    pub(super) fn falling(most: [u64; KINDS]) -> Aim {
        let keep_small = keep_small_streams_on();
        let least = most.map(|share| lowered_fraction(share, LEAST, 8, keep_small));
        let mut deep_least = most.map(|share| lowered_fraction(share, DEEP_LEAST, 8, keep_small));
        deep_least[TEXTURES] = deep_least[TEXTURES].max(TEXTURES_FLOOR.min(least[TEXTURES]));
        let deep = crate::render::soft_headroom();
        Aim {
            least,
            emergency: least,
            deep_least,
            most,
            now: most,
            full: Some(0),
            severe: 0,
            roomy: 0,
            allow_emergency: false,
            deep,
            recover_full: recover_full_on(),
            recover_roomy: 0,
            recover_wait: ROOMY,
            since_recover: None,
        }
    }

    #[cfg(test)]
    fn with_emergency(mut self, on: bool) -> Aim {
        self.allow_emergency = on;
        self
    }

    #[cfg(test)]
    fn with_deep(mut self) -> Aim {
        self.deep = true;
        self
    }

    #[cfg(test)]
    fn with_recover(mut self, on: bool) -> Aim {
        self.recover_full = on;
        self
    }

    pub(super) fn falls(&self) -> bool {
        self.full.is_some()
    }

    pub(super) fn has_emergency(&self) -> bool {
        self.allow_emergency
    }

    /// A second has passed. `used`: bytes there are of each kind; `left`: what the card has left before it is near its limit (below nought: what is
    /// over), nothing if nobody knows; `severe_left`: the same with reclaimable file-heap holes counted (used only to gate small-card emergency entry);
    /// `recover_left`: large-card headroom less uncounted demoted bytes (nothing while frame generation rests for memory); `spare`: whether the PC has
    /// memory left for more; `may_drop`: whether the tight small-card floor may fire (false while F1 `card_budget` or `rrb` overrides normal VRAM
    /// accounting). Whether a budget is another one now.
    pub(super) fn step(
        &mut self,
        used: [u64; KINDS],
        left: Option<i64>,
        severe_left: Option<i64>,
        recover_left: Option<i64>,
        spare: bool,
        may_drop: bool,
    ) -> bool {
        let before = self.now;
        if let Some(full) = &mut self.full {
            // (While a world loads, the card may be full for a moment.)
            *full = if left.is_some_and(|left| left < 0) { *full + 1 } else { 0 };
            self.roomy = if left.is_some_and(|left| left >= ROOM) { self.roomy.saturating_add(1) } else { 0 };
            if self.recover_full {
                if let Some(since) = &mut self.since_recover {
                    *since = since.saturating_add(1);
                    if *since >= RECOVER_CALM {
                        self.since_recover = None;
                        self.recover_wait = ROOMY;
                    }
                }
                let clear = spare && recover_left.is_some_and(|left| left >= RECOVER_ROOM);
                self.recover_roomy = if clear { self.recover_roomy.saturating_add(1) } else { 0 };
            }
            if (1..FULL).contains(full) || (1..ROOMY).contains(&self.roomy) {
                return false;
            }
        } else if self.allow_emergency {
            // Debounce entry (`FULL` s) and recovery (`ROOMY` s) across `least`, and ignore deficits under F1 `card_budget` or `rrb`.
            self.severe = if may_drop && severe_left.is_some_and(|left| left < -SEVERE_DEFICIT) {
                self.severe.saturating_add(1)
            } else {
                0
            };
            self.roomy = if left.is_some_and(|left| left >= ROOM) { self.roomy.saturating_add(1) } else { 0 };
        }
        let severe = self.allow_emergency && self.full.is_none() && may_drop && self.severe >= FULL;
        let recover = self.recover_full && self.full.is_some() && self.recover_roomy >= self.recover_wait;
        // (What Windows has outside wants that room first, and so do generated pictures that rest.)
        let may_grow = !(self.recover_full && self.full.is_some()) || recover_left.is_some_and(|left| left >= ROOM);
        for (i, now) in self.now.iter_mut().enumerate().filter(|&(i, _)| i != FIXED) {
            let (least, emergency, most) = (self.least[i], self.emergency[i], self.most[i]);
            let floor = if severe {
                emergency
            } else if self.deep && left.is_some_and(|left| left < -DEEP_DEFICIT) {
                self.deep_least[i]
            } else {
                least
            };
            let step = ((most - least) / STEPS).next_multiple_of(PAGE as u64);
            let step = if self.allow_emergency && step == 0 {
                ((least - emergency) / STEPS).next_multiple_of(PAGE as u64).max(PAGE as u64)
            } else {
                step
            };
            let near = if i == TEXTURES { TEXTURES_LEFT } else { *now / 8 };
            let wants = recover || used[i] + near >= *now;
            match left {
                Some(left) if left < 0 => {
                    if *now > floor {
                        *now = now.saturating_sub(2 * step).max(floor);
                    }
                }
                Some(left) if left >= ROOM && spare && ((*now < least && self.roomy >= ROOMY) || (*now >= least && wants && may_grow)) => {
                    let cap = if wants { most } else { least };
                    *now = (*now + step).min(cap);
                }
                _ => {}
            }
        }
        if self.recover_full && self.full.is_some() {
            let dropped = (0..KINDS).filter(|&i| i != FIXED).any(|i| self.now[i] < before[i]);
            let rose = (0..KINDS).filter(|&i| i != FIXED).any(|i| self.now[i] > before[i]);
            if dropped {
                if self.since_recover.take().is_some() {
                    self.recover_wait = self.recover_wait.saturating_mul(2).min(ROOMY_MAX);
                }
            } else if rose && recover {
                self.since_recover = Some(0);
            }
        }
        self.now != before
    }

    /// Whether everything is at its most or at its least; neither: nothing.
    pub(super) fn end(&self) -> Option<bool> {
        let at = |of: &[u64; KINDS]| (0..KINDS).filter(|&i| i != FIXED).all(|i| self.now[i] == of[i]);
        if at(&self.least) || (self.allow_emergency && at(&self.emergency)) || (self.deep && at(&self.deep_least)) {
            Some(false)
        } else {
            at(&self.most).then_some(true)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;
    /// The smaller console's.
    const OWN: [u64; KINDS] = [1029 * MIB, 96 * MIB, 100 * MIB, 80 * MIB, 100 * MIB, 16 * MIB, 8 * MIB, 16 * MIB, MIB, 0];
    const POOL: u64 = 3977 * MIB;

    fn small() -> Aim {
        Aim::new(OWN, 2672 * MIB, POOL, false)
    }

    #[test]
    fn budgets_begin_lower_by_the_same_ratio() {
        assert_eq!(lowered(1000 * MIB, 2500 * MIB, 5000 * MIB), 500 * MIB);
        assert_eq!(lowered(MIB, MIB, 3 * MIB), 0x5_0000);
        assert_eq!(small().now[TEXTURES] / MIB, 691);
        assert_eq!(small().end(), Some(false));
        assert!(!small().has_emergency(), "a 12+ GiB card capped at start never enables the small-card floor");
        assert_eq!(Aim::new(OWN, 5000 * MIB, POOL, false).now, OWN, "never more than the engine's own");
    }

    #[test]
    fn a_kind_the_game_wants_more_of_gets_it_while_the_card_has_room() {
        let mut aim = small();
        let begin = aim.now;
        let mut used = [0; KINDS];
        used[TEXTURES] = 500 * MIB;
        assert!(aim.step(used, Some(ROOM), Some(ROOM), None, true, true));
        assert!(aim.now[TEXTURES] > begin[TEXTURES] && aim.now[TEXTURES] < begin[TEXTURES] + 25 * MIB);
        assert_eq!(aim.now[1..9], begin[1..9], "nobody wants more of the others");
        // The game takes what it gets.
        for _ in 0..STEPS {
            used = aim.now;
            used[TEXTURES] -= 200 * MIB;
            aim.step(used, Some(ROOM), Some(ROOM), None, true, true);
        }
        let mut most = OWN;
        most[FIXED] = begin[FIXED];
        assert_eq!(aim.now, most);
        assert_eq!(aim.end(), Some(true));
        assert!(!aim.step(used, Some(10 * ROOM), Some(10 * ROOM), None, true, true), "the console's are the most");
    }

    #[test]
    fn nothing_grows_without_room_or_want() {
        let mut aim = small();
        let full = OWN;
        assert!(!aim.step(full, Some(ROOM - 1), Some(ROOM - 1), None, true, true), "the card is nearly full");
        assert!(!aim.step(full, Some(ROOM), Some(ROOM), None, false, true), "the PC has no memory left");
        assert!(!aim.step(full, None, None, None, true, true), "nobody knows");
        assert!(!aim.step([0; KINDS], Some(10 * ROOM), Some(10 * ROOM), None, true, true), "nobody wants more");
    }

    #[test]
    fn a_larger_card_loses_detail_only_while_it_is_full() {
        let mut aim = Aim::falling(OWN);
        assert!(aim.falls() && !small().falls());
        assert_eq!((aim.now, aim.end()), (OWN, Some(true)));
        assert!(
            !aim.step(OWN, Some(ROOM), Some(ROOM), Some(ROOM), true, true)
                && !aim.step(OWN, None, None, None, true, true)
                && !aim.step(OWN, Some(0), Some(0), Some(0), true, true)
        );
        // Full for two seconds, and then not.
        assert!(
            !aim.step(OWN, Some(-1), Some(-1), Some(-1), true, true)
                && !aim.step(OWN, Some(-1), Some(-1), Some(-1), true, true)
                && !aim.step(OWN, Some(0), Some(0), Some(0), true, true)
        );
        for _ in 0..u64::from(FULL) + STEPS {
            aim.step(OWN, Some(-1), Some(-1), Some(-1), true, true);
        }
        assert_eq!(aim.now[TEXTURES] / MIB, 643);
        assert_eq!((aim.now[FIXED], aim.end()), (OWN[FIXED], Some(false)));
        // There is room again: all comes back, but not at once, and not where that was only for a moment.
        for _ in 1..ROOMY {
            assert!(!aim.step(OWN, Some(ROOM), Some(ROOM), Some(ROOM), true, true));
        }
        assert!(!aim.step(OWN, Some(0), Some(0), Some(0), true, true));
        for _ in 0..u64::from(ROOMY) + STEPS {
            aim.step(OWN, Some(ROOM), Some(ROOM), Some(ROOM), true, true);
        }
        assert_eq!(aim.now, OWN);
    }

    #[test]
    fn a_card_that_fills_up_gets_them_back_and_never_more_than_was_given() {
        let mut aim = small();
        let begin = aim.now;
        while aim.step(OWN, Some(ROOM), Some(ROOM), None, true, true) {}
        assert!(aim.step(OWN, Some(-1), Some(-1), None, true, true));
        assert_eq!(aim.end(), None);
        assert!(!aim.step(OWN, Some(0), Some(0), None, true, true), "it stays there until there is room");
        for _ in 0..STEPS {
            aim.step(OWN, Some(-1), Some(-1), None, true, true);
        }
        assert_eq!(aim.now, begin);
        assert!(!aim.step(OWN, Some(i64::MIN), Some(i64::MIN), None, true, true));
    }

    #[test]
    fn severe_deficit_debounces_recovers_and_respects_switch() {
        let mut off = small().with_emergency(false);
        let begin = off.now;
        for _ in 0..FULL + 2 {
            assert!(!off.step(OWN, Some(-SEVERE_DEFICIT - 1), Some(-SEVERE_DEFICIT - 1), None, true, true));
        }
        assert_eq!(off.now, begin);

        let mut aim = small().with_emergency(true);
        // Transient heap holes from `unseen` trims (`severe_left` non-severe) neither enter emergency nor inflate upward growth.
        for _ in 0..FULL + 2 {
            assert!(!aim.step(OWN, Some(-SEVERE_DEFICIT - 1), Some(-1), None, true, true));
        }
        assert!(!aim.step(OWN, Some(0), Some(ROOM), None, true, true), "uncompacted holes never inflate growth above `least`");
        assert_eq!(aim.now, begin);
        // Transient severe spikes (< FULL s) do not break below `least`, and a non-severe tick resets the pause.
        for _ in 1..FULL {
            assert!(!aim.step(OWN, Some(-SEVERE_DEFICIT - 1), Some(-SEVERE_DEFICIT - 1), None, true, true));
        }
        assert!(!aim.step(OWN, Some(0), Some(0), None, true, true));
        assert_eq!(aim.now, begin);
        for _ in 1..FULL {
            assert!(!aim.step(OWN, Some(-SEVERE_DEFICIT - 1), Some(-SEVERE_DEFICIT - 1), None, true, true));
        }
        assert!(aim.step(OWN, Some(-SEVERE_DEFICIT - 1), Some(-SEVERE_DEFICIT - 1), None, true, true), "fires on the {FULL}-th consecutive second");
        for _ in 0..STEPS {
            aim.step(OWN, Some(-SEVERE_DEFICIT - 1), Some(-SEVERE_DEFICIT - 1), None, true, true);
        }
        assert!(aim.now[TEXTURES] < begin[TEXTURES] && aim.now[TEXTURES] >= TEXTURES_EMERGENCY_MIN);
        assert_eq!(aim.now[FIXED], begin[FIXED]);
        assert_eq!(aim.end(), Some(false));
        assert!(!aim.step(OWN, Some(i64::MIN), Some(i64::MIN), None, true, true));
        // Mild negative headroom stays at the tight floor rather than jumping back up while still over budget.
        let floor = aim.now;
        assert!(!aim.step(OWN, Some(-1), Some(-1), None, true, true));
        assert_eq!(aim.now, floor);
        // Recovery below `least` waits `ROOMY` consecutive seconds of real headroom so eviction lag does not oscillate.
        for _ in 1..ROOMY {
            assert!(!aim.step([0; KINDS], Some(ROOM), Some(ROOM), None, true, true));
        }
        assert!(!aim.step([0; KINDS], Some(0), Some(ROOM), None, true, true), "a brief dip resets the roomy pause even with holes");
        for _ in 1..ROOMY {
            assert!(!aim.step([0; KINDS], Some(ROOM), Some(ROOM), None, true, true));
        }
        assert!(aim.step([0; KINDS], Some(ROOM), Some(ROOM), None, true, true), "recovers on the {ROOMY}-th consecutive roomy second");
        while aim.step([0; KINDS], Some(ROOM), Some(ROOM), None, true, true) {}
        assert_eq!(aim.now, begin, "low usage recovers to `least` without overshooting above it");
    }

    #[test]
    fn player_budget_or_rrb_blocks_emergency_floor_and_resets_debounce() {
        let mut aim = small().with_emergency(true);
        let begin = aim.now;
        for _ in 0..FULL + STEPS as u32 {
            assert!(!aim.step(OWN, Some(-SEVERE_DEFICIT - 1), Some(-SEVERE_DEFICIT - 1), None, true, false));
        }
        assert_eq!(aim.now, begin);
        // Once F1 `card_budget`/`rrb` is cleared, entry still needs `FULL` fresh consecutive seconds.
        for _ in 1..FULL {
            assert!(!aim.step(OWN, Some(-SEVERE_DEFICIT - 1), Some(-SEVERE_DEFICIT - 1), None, true, true));
        }
        assert_eq!(aim.now, begin);
        assert!(aim.step(OWN, Some(-SEVERE_DEFICIT - 1), Some(-SEVERE_DEFICIT - 1), None, true, true));
    }

    #[test]
    fn deep_overflow_reaches_three_eighths_only_past_budget_and_recovers() {
        let mut aim = Aim::falling(OWN).with_deep();
        // Shortfalls up to `-DEEP_DEFICIT` (including 0 free with 0 demoted) stop at the normal 5/8 floor and still report `end() == Some(false)`.
        for _ in 0..u64::from(FULL) + STEPS {
            aim.step(OWN, Some(-(512 * MIB as i64)), Some(-(512 * MIB as i64)), Some(-(512 * MIB as i64)), true, true);
        }
        assert_eq!((aim.now[TEXTURES] / MIB, aim.end()), (643, Some(false)));
        // Real over-budget overflow (< -DEEP_DEFICIT) steps down to 3/8 while keeping FIXED untouched.
        for _ in 0..STEPS {
            aim.step(OWN, Some(-(900 * MIB as i64)), Some(-(900 * MIB as i64)), Some(-(900 * MIB as i64)), true, true);
        }
        assert_eq!(aim.now[TEXTURES] / MIB, 385);
        assert_eq!((aim.now[FIXED], aim.end()), (OWN[FIXED], Some(false)));
        // Mild negative deficit holds at 3/8 rather than jumping up prematurely; ROOMY seconds of room restores to full.
        assert!(!aim.step(OWN, Some(-(64 * MIB as i64)), Some(-(64 * MIB as i64)), Some(-(64 * MIB as i64)), true, true));
        for _ in 0..u64::from(ROOMY) + 2 * STEPS {
            aim.step(OWN, Some(ROOM), Some(ROOM), Some(ROOM), true, true);
        }
        assert_eq!(aim.now, OWN);
    }

    /// A budget that is nearly used up grows with less room to spare. Not into what Windows has outside, nor while generated pictures rest.
    #[test]
    fn a_larger_card_grows_into_no_room_that_is_spoken_for() {
        for (on, outside, grows) in [(true, Some(ROOM - 1), false), (true, None, false), (true, Some(ROOM), true), (false, Some(ROOM - 1), true), (false, None, true)] {
            let mut aim = Aim::falling(OWN).with_recover(on);
            for _ in 0..u64::from(FULL) + STEPS {
                aim.step(OWN, Some(-1), Some(-1), Some(-1), true, true);
            }
            for _ in 0..u64::from(ROOMY) + STEPS {
                aim.step(OWN, Some(4 * ROOM), Some(4 * ROOM), outside, true, true);
            }
            assert_eq!(aim.now[TEXTURES] / MIB, if grows { 1029 } else { 643 }, "{on} {outside:?}");
        }
    }

    #[test]
    fn falling_recovers_safely_past_stall_margin_and_backs_off_at_the_edge() {
        if std::env::var_os("XIAOHU_NATIVE_AIM_RECOVER").is_none() {
            assert!(Aim::falling(OWN).recover_full);
        }
        let mut off = Aim::falling(OWN).with_recover(false);
        for _ in 0..u64::from(FULL) + STEPS {
            off.step(OWN, Some(-1), Some(-1), Some(-1), true, true);
        }
        assert_eq!(off.now[TEXTURES] / MIB, 643);
        // The engine stops enlarging textures 250 MiB below budget (`now - TEXTURES_LEFT`), so `used + TEXTURES_LEFT < now`.
        let mut stalled = [0; KINDS];
        stalled[TEXTURES] = off.now[TEXTURES] - TEXTURES_LEFT - MIB;
        for _ in 0..u64::from(ROOMY) + STEPS {
            assert!(!off.step(stalled, Some(RECOVER_ROOM), Some(RECOVER_ROOM), Some(RECOVER_ROOM), true, true));
        }
        assert_eq!(off.now[TEXTURES] / MIB, 643, "with XIAOHU_NATIVE_AIM_RECOVER=0, behavior matches today's deadlock");

        let mut on = Aim::falling(OWN).with_recover(true);
        for _ in 0..u64::from(FULL) + STEPS {
            on.step(OWN, Some(-1), Some(-1), Some(-1), true, true);
        }
        assert_eq!(on.now[TEXTURES] / MIB, 643);
        // Over for good: never climbs.
        for _ in 0..u64::from(ROOMY) + STEPS {
            assert!(!on.step(stalled, Some(-1), Some(-1), Some(-1), true, true));
        }
        assert_eq!(on.now[TEXTURES] / MIB, 643);
        // Tight / strayed headroom (< RECOVER_ROOM) or resting frame generation (`recover_left = None`): holds steady.
        for _ in 0..u64::from(ROOMY) + STEPS {
            assert!(!on.step(stalled, Some(RECOVER_ROOM), Some(RECOVER_ROOM), Some(RECOVER_ROOM - 1), true, true));
        }
        for _ in 0..u64::from(ROOMY) + STEPS {
            assert!(!on.step(stalled, Some(2 * RECOVER_ROOM), Some(2 * RECOVER_ROOM), None, true, true));
        }
        assert_eq!(on.now[TEXTURES] / MIB, 643);
        // Clear headroom waits ROOMY consecutive seconds and resets on tight PC RAM or headroom dips.
        for _ in 1..ROOMY {
            assert!(!on.step(stalled, Some(RECOVER_ROOM), Some(RECOVER_ROOM), Some(RECOVER_ROOM), true, true));
        }
        assert!(!on.step(stalled, Some(RECOVER_ROOM), Some(RECOVER_ROOM), Some(RECOVER_ROOM), false, true));
        for _ in 1..ROOMY {
            assert!(!on.step(stalled, Some(RECOVER_ROOM), Some(RECOVER_ROOM), Some(RECOVER_ROOM), true, true));
        }
        assert!(!on.step(stalled, Some(ROOM), Some(ROOM), Some(ROOM), true, true));
        for _ in 1..ROOMY {
            assert!(!on.step(stalled, Some(RECOVER_ROOM), Some(RECOVER_ROOM), Some(RECOVER_ROOM), true, true));
        }
        assert!(on.step(stalled, Some(RECOVER_ROOM), Some(RECOVER_ROOM), Some(RECOVER_ROOM), true, true));
        for _ in 0..STEPS {
            on.step(stalled, Some(RECOVER_ROOM), Some(RECOVER_ROOM), Some(RECOVER_ROOM), true, true);
        }
        assert_eq!((on.now, on.end()), (OWN, Some(true)));

        // Card at the edge: rapid drop after recovery backs off `10 -> 20 -> 40 -> 80 -> 160` s, then resets after calm.
        let mut edge = Aim::falling(OWN).with_recover(true);
        for _ in 0..u64::from(FULL) + STEPS {
            edge.step(OWN, Some(-1), Some(-1), Some(-1), true, true);
        }
        for wait in [ROOMY, 2 * ROOMY, 4 * ROOMY, 8 * ROOMY, ROOMY_MAX] {
            for _ in 1..wait {
                assert!(!edge.step(stalled, Some(RECOVER_ROOM), Some(RECOVER_ROOM), Some(RECOVER_ROOM), true, true));
            }
            assert!(edge.step(stalled, Some(RECOVER_ROOM), Some(RECOVER_ROOM), Some(RECOVER_ROOM), true, true));
            for _ in 0..u64::from(FULL) + STEPS {
                edge.step(stalled, Some(-1), Some(-1), Some(-1), true, true);
            }
        }
        assert_eq!(edge.recover_wait, ROOMY_MAX);
        for _ in 0..u64::from(ROOMY_MAX) + STEPS {
            edge.step(stalled, Some(RECOVER_ROOM), Some(RECOVER_ROOM), Some(RECOVER_ROOM), true, true);
        }
        assert_eq!(edge.now, OWN);
        for _ in 0..RECOVER_CALM {
            edge.step(stalled, Some(RECOVER_ROOM), Some(RECOVER_ROOM), Some(RECOVER_ROOM), true, true);
        }
        assert_eq!(edge.recover_wait, ROOMY);

        // Deep 3/8 overflow (`vram10/02`): recovers to 5/8 at ROOM, and all the way to `OWN` once clear headroom holds.
        let mut deep = Aim::falling(OWN).with_deep().with_recover(true);
        for _ in 0..u64::from(FULL) + 2 * STEPS {
            deep.step(OWN, Some(-(900 * MIB as i64)), Some(-(900 * MIB as i64)), Some(-(900 * MIB as i64)), true, true);
        }
        assert_eq!(deep.now[TEXTURES] / MIB, 385);
        for _ in 0..u64::from(ROOMY) + STEPS {
            deep.step([0; KINDS], Some(ROOM), Some(ROOM), Some(ROOM), true, true);
        }
        assert_eq!(deep.now[TEXTURES] / MIB, 643);
        for _ in 0..u64::from(ROOMY) + STEPS {
            deep.step([0; KINDS], Some(RECOVER_ROOM), Some(RECOVER_ROOM), Some(RECOVER_ROOM), true, true);
        }
        assert_eq!((deep.now, deep.end()), (OWN, Some(true)));

        // Small cards (`Aim::new`, 8 GB Series S) never use `recover_full`: low usage stays at `least`.
        let mut card8 = small().with_recover(true);
        let begin = card8.now;
        for _ in 0..u64::from(ROOMY) + STEPS {
            assert!(!card8.step([0; KINDS], Some(RECOVER_ROOM), Some(RECOVER_ROOM), Some(RECOVER_ROOM), true, true));
        }
        assert_eq!(card8.now, begin);
    }

    #[test]
    fn keep_small_streams_preserves_ui_categories_above_one_gib_target() {
        let own_pool = 3991 * MIB;
        let series_s = [1249, 250, 144, 520, 16, 8, 16, 1, 0, 80];
        // Off: small categories shrink proportionally as before.
        assert!(lowered_with(16 * MIB, 2048 * MIB, own_pool, false) < 16 * MIB);
        assert!(lowered_with(1 * MIB, 2048 * MIB, own_pool, false) < 1 * MIB);
        // On at 2048 MiB: large categories scale down while <= 16 MiB UI/menu categories stay unshrunk.
        let scaled: Vec<u64> = series_s
            .iter()
            .map(|&m| lowered_with(m * MIB, 2048 * MIB, own_pool, true))
            .collect();
        assert!(scaled[0] < 1249 * MIB && scaled[0] > 600 * MIB);
        assert!(scaled[9] < 80 * MIB && scaled[9] > 40 * MIB);
        assert_eq!((scaled[4], scaled[5], scaled[6], scaled[7], scaled[8]), (16 * MIB, 8 * MIB, 16 * MIB, 1 * MIB, 0));
        // Below 1024 MiB target, even small categories scale down.
        assert!(lowered_with(16 * MIB, 768 * MIB, own_pool, true) < 16 * MIB);
        assert_eq!(lowered_with(16 * MIB, 2048 * MIB, 0, true), 0);
        // Fractional scaling (`Aim::falling`) preserves <= 16 MiB categories when enabled.
        assert_eq!(lowered_fraction(16 * MIB, DEEP_LEAST, 8, true), 16 * MIB);
        assert!(lowered_fraction(16 * MIB, DEEP_LEAST, 8, false) < 16 * MIB);
    }
}
