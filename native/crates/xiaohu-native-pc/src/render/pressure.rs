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

/// Whether the dynamic distance-band VRAM pressure guard is enabled (`XIAOHU_NATIVE_VRAM_PRESSURE=1`, off by default), in either form.
pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on(SWITCH);
        if on && !steady() {
            tracing::info!("PC renderer: distance-band VRAM pressure guard active ({SWITCH}=1)");
        }
        on || steady()
    })
}

// ---- The steady form -----------------------------------------------------------------------------------------------------------------------

/// `XIAOHU_NATIVE_VRAM_PRESSURE_STEADY=1` (off by itself until a run on a full card has shown it): the guard in a form that does not take the textures'
/// detail for nothing, and does not swing. It turns the guard on by itself. What is other than with `XIAOHU_NATIVE_VRAM_PRESSURE=1`:
///
/// * it goes by the bytes in use, without the textures that are only kept for whoever wants them next: those fill every card up to its last gigabyte and
///   go the moment it is short, so with them a card of 8 GB counted as nearly full all the time;
/// * the lines are those of what Windows gives us, or of the player's limit: far textures lose a level within [`near`] of it, more within [`full`]. (Not
///   85 % of the card as it is sold, and a card of 12 GB held to 8 is a card of 8.)
/// * what Windows moved out is what Windows itself says it moved (`strayed.rs`, `by_rank`), over two looks, and counts only while the card is nearly full.
///   The estimate from Task Manager's counter said 700 to 900 MiB in the first half minute of every run of 31 Dec 2026 while Windows said none: the third
///   level at every start;
/// * a level goes down only when what it gave has room besides ([`Steady::gave`]); when it has to come back at once, how much came back is what it gave from
///   then on. Without that the same line let it down and brought it back, for ever.
const STEADY: &str = "XIAOHU_NATIVE_VRAM_PRESSURE_STEADY";

pub(super) fn steady() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on(STEADY);
        if on {
            tracing::info!("PC renderer: distance-band VRAM pressure guard active in its steady form ({STEADY}=1)");
        }
        on
    })
}

/// `XIAOHU_NATIVE_VRAM_PRESSURE_NEAR_STAYS=1` (off by itself until a run on a full card has shown it), for the steady form: the nearest textures lose a level
/// only once Windows has in fact moved things out. Without it two seconds with more in use than we may have bring the third level, and that is sooner than the
/// first two can show what they give: a texture is made coarser when the engine next asks for it, its old place is then a hole in a heap, and Windows counts the
/// heap until what is left in it has moved together (`files_card.rs`, `choose`). A card that enters the world over its line (a player's RTX 3060 Ti had 7,247
/// MiB of 6,602 in the world's first frame, 1 Jan 2027) would have all three levels within 127 frames, whatever the first two gave. With it the count of frames
/// brings the second level at the most, and the third and fourth come as before when Windows says it moved 256 MiB and a gigabyte out of a card that is nearly full.
const NEAR_STAYS: &str = "XIAOHU_NATIVE_VRAM_PRESSURE_NEAR_STAYS";

fn near_stays() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on(NEAR_STAYS);
        if on {
            tracing::info!("PC renderer: VRAM pressure: the nearest textures lose a level only once Windows has moved things out ({NEAR_STAYS}=1)");
        }
        on
    })
}

/// A step up waits so many frames for what the one before brought, unless Windows has moved things out already.
const SETTLE_FRAMES: u32 = 90;
/// A step up so soon after a step down is the textures coming back: the level was worth what came.
const BACK_FRAMES: u32 = 900;
/// What a level is taken to give until that is known, and the least ever.
const GAVE_LEAST: u64 = 256 * MIB;
/// After so many frames without a step, what the levels are taken to give is a quarter less: the scene it was learnt in is behind us.
const FORGET_FRAMES: u32 = 18_000;

/// So much below what we may have, far textures are a level coarser.
fn near(room: u64) -> u64 {
    room.saturating_sub((room / 16).max(512 * MIB))
}

/// The card is as good as full from here.
fn full(room: u64) -> u64 {
    room.saturating_sub(128 * MIB)
}

/// What the end of a frame knows.
#[derive(Clone, Copy, Debug)]
struct Seen {
    /// Bytes on the card that somebody uses, and how many we may have.
    active: u64,
    room: u64,
    /// Bytes in use that Windows says it moved out.
    demoted: u64,
}

/// The level that is asked for at the least; `over`: for so many frames in a row more was in use than we may have; `near_stays`: [`NEAR_STAYS`].
fn floor_of(s: Seen, over: u32, near_stays: bool) -> u32 {
    let tight = s.active >= near(s.room);
    if tight && s.demoted > DEMOTED_LEVEL_FOUR {
        MOST_PRESSURE
    } else if (tight && s.demoted > DEMOTED_LEVEL_THREE) || (over >= SUSTAINED_OVERSHOOT_FRAMES && !near_stays) {
        3
    } else if s.active >= full(s.room) {
        2
    } else {
        u32::from(tight)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Steady {
    level: u32,
    hot: u32,
    calm: u32,
    over: u32,
    since_raise: u32,
    since_lower: u32,
    /// Frames without a step.
    quiet: u32,
    /// The level the last step down left, and the bytes in use then.
    lowered: Option<(u32, u64)>,
    /// The bytes each level is taken to give: so much has to fit under the level's line before it goes down.
    gave: [u64; 5],
}

impl Steady {
    const NEW: Self = Self { level: 0, hot: 0, calm: 0, over: 0, since_raise: u32::MAX, since_lower: u32::MAX, quiet: 0, lowered: None, gave: [GAVE_LEAST; 5] };

    /// A frame ended. The new level, if it changed.
    fn step(&mut self, s: Seen) -> Option<u32> {
        self.step_by(s, near_stays())
    }

    /// The same, with [`NEAR_STAYS`] as it is said.
    fn step_by(&mut self, s: Seen, near_stays: bool) -> Option<u32> {
        self.since_raise = self.since_raise.saturating_add(1);
        self.since_lower = self.since_lower.saturating_add(1);
        self.over = if s.active > s.room { self.over.saturating_add(1) } else { 0 };
        self.quiet += 1;
        if self.quiet >= FORGET_FRAMES {
            self.quiet = 0;
            self.gave = self.gave.map(|gave| (gave - gave / 4).max(GAVE_LEAST));
        }
        let floor = floor_of(s, self.over, near_stays);
        if self.level < floor {
            self.calm = 0;
            self.hot += 1;
            if self.hot < RAISE_FRAMES || (self.since_raise < SETTLE_FRAMES && floor < 3) {
                return None;
            }
            (self.hot, self.since_raise, self.quiet) = (0, 0, 0);
            self.level += 1;
            // (Back at the level that was left a moment ago: what came back since is what it gives, and never less than twice what was thought.)
            if let Some((_, had)) = self.lowered.take().filter(|&(left, _)| left == self.level && self.since_lower <= BACK_FRAMES) {
                let level = self.level as usize;
                let came = s.active.saturating_sub(had).saturating_add(GAVE_LEAST);
                self.gave[level] = came.max(self.gave[level].saturating_mul(2)).min((s.room / 4).max(GAVE_LEAST));
            }
            return Some(self.level);
        }
        self.hot = 0;
        // (Each level's line is the one that would bring it back: the first two are their own, the others the full card's.)
        let line = if self.level <= 1 { near(s.room) } else { full(s.room) };
        if self.level == floor || s.active.saturating_add(self.gave[self.level as usize]) > line {
            self.calm = 0;
            return None;
        }
        self.calm += 1;
        if self.calm < LOWER_FRAMES {
            return None;
        }
        (self.calm, self.since_lower, self.quiet) = (0, 0, 0);
        self.lowered = Some((self.level, s.active));
        self.level -= 1;
        Some(self.level)
    }
}

static STEADY_STATE: Mutex<Steady> = Mutex::new(Steady::NEW);

/// The steady form's look at a frame's end (from `card::look`): `[used, room]` as the other form has it, the bytes of textures that are only `kept` for
/// whoever wants them next, the bytes set aside for generated pictures that are not made yet, and the bytes in use that Windows says it moved out.
pub(super) fn observe_steady(memory: Option<[u64; 2]>, kept: u64, set_aside: u64, demoted: u64) {
    let Some([used, room]) = memory.filter(|&[_, room]| room != 0) else { return };
    let seen = Seen { active: used.saturating_sub(kept), room: room.saturating_sub(set_aside.min(room / 2)), demoted };
    let mut state = STEADY_STATE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(level) = state.step(seen) {
        LEVEL.store(level, Relaxed);
        tracing::info!(
            "PC renderer: VRAM pressure level -> {level} ({} MiB in use and {} only kept, of {}; {} MiB moved out by Windows; level {} goes down with {} MiB to spare; {STEADY}=1)",
            seen.active >> 20,
            kept >> 20,
            seen.room >> 20,
            demoted >> 20,
            level.max(1),
            state.gave[level.clamp(1, MOST_PRESSURE) as usize] >> 20
        );
    }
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

    /// The steady form on a card of 8 GB as Windows gives it, 7,200 MiB: far textures lose a level from 6,688 MiB in use on, more from 7,072.
    #[test]
    fn the_steady_form_takes_no_detail_for_nothing_and_does_not_swing() {
        if std::env::var_os(STEADY).is_none() {
            assert!(!steady(), "off by itself");
        }
        let room = 7_200 * MIB;
        assert_eq!([near(room), full(room), near(16_000 * MIB)], [6_688 * MIB, 7_072 * MIB, 15_000 * MIB]);
        let seen = |active: u64, demoted: u64| Seen { active: active * MIB, room, demoted: demoted * MIB };
        let run = |s: &mut Steady, frames: u32, seen: Seen| (0..frames).filter_map(|_| s.step(seen)).collect::<Vec<u32>>();

        // Three quarters full, where the other form began, and up to the line: nothing, however long. What Windows moved out counts for nothing with room left,
        // as in the first half minute of a run and behind another window.
        let mut s = Steady::NEW;
        assert!(run(&mut s, 2_000, seen(5_900, 0)).is_empty() && run(&mut s, 2_000, seen(6_687, 0)).is_empty());
        assert!(run(&mut s, 2_000, seen(5_000, 900)).is_empty() && s == Steady { quiet: 6_000, since_raise: u32::MAX, since_lower: u32::MAX, ..Steady::NEW });

        // Over the line: one level after eight frames, and no second one, for the card is not full.
        assert_eq!((run(&mut s, RAISE_FRAMES - 1, seen(6_800, 0)), run(&mut s, 1, seen(6_800, 0)), run(&mut s, 2_000, seen(6_800, 0))), (vec![], vec![1], vec![]));
        // The far textures gave 300 MiB. With the old rule the level went after 150 frames below the line and was back eight frames later, for ever. Here
        // it stays until what it gave has room besides.
        assert!(run(&mut s, 5_000, seen(6_500, 0)).is_empty());
        assert_eq!(run(&mut s, LOWER_FRAMES, seen(6_300, 0)), vec![0]);
        // They come back, and more with them than was thought: the level is worth that from now on, and the same 6,300 MiB do not let it go again.
        assert_eq!(run(&mut s, 200, seen(6_800, 0)), vec![1]);
        assert_eq!(s.gave[1], (500 + 256) * MIB);
        assert!(run(&mut s, 5_000, seen(6_300, 0)).is_empty() && s.level == 1);
        assert_eq!(run(&mut s, LOWER_FRAMES, seen(5_900, 0)), vec![0]);
        // Much later the lesson fades by a quarter at a time, never below the least.
        assert!(run(&mut s, 2 * FORGET_FRAMES, seen(5_000, 0)).is_empty());
        assert_eq!(s.gave, [GAVE_LEAST, (756 * MIB - 756 * MIB / 4 - (756 * MIB - 756 * MIB / 4) / 4).max(GAVE_LEAST), GAVE_LEAST, GAVE_LEAST, GAVE_LEAST]);

        // A full card: a second level, but only after the first has had a second and a half to show what it brings.
        let mut s = Steady::NEW;
        assert_eq!(run(&mut s, RAISE_FRAMES + SETTLE_FRAMES - 1, seen(7_100, 0)), vec![1]);
        assert_eq!(run(&mut s, 1, seen(7_100, 0)), vec![2]);
        // More in use than there is, for two seconds: the third. Windows moves a gigabyte of it out: the last, at once.
        assert!(run(&mut s, SUSTAINED_OVERSHOOT_FRAMES - 1, seen(7_300, 0)).is_empty());
        assert_eq!(run(&mut s, RAISE_FRAMES, seen(7_300, 0)), vec![3]);
        assert_eq!(run(&mut s, RAISE_FRAMES, seen(7_300, 1_100)), vec![4]);
        assert!(run(&mut s, 1_000, seen(7_300, 1_100)).is_empty() && s.level == MOST_PRESSURE);
        // With room again it comes down a level at a time, each when what it gave fits under the full card's line; what Windows left outside holds nothing.
        assert_eq!(run(&mut s, 3 * LOWER_FRAMES, seen(6_000, 1_100)), vec![3, 2, 1]);
        assert_eq!((run(&mut s, 2 * LOWER_FRAMES, seen(6_000, 1_100)), s.level), (vec![0], 0));

        // What Windows moved out of a card that is nearly full: three levels without waiting between them.
        let mut s = Steady::NEW;
        assert_eq!(run(&mut s, 3 * RAISE_FRAMES, seen(6_700, 300)), vec![1, 2, 3]);
        assert!(run(&mut s, 1_000, seen(6_700, 300)).is_empty());
    }

    /// A card that enters the world over its line, as a player's RTX 3060 Ti did: 7,247 MiB where Windows gave 6,602, and later 7,374 of 6,942.
    #[test]
    fn the_nearest_textures_stay_until_windows_has_moved_things_out() {
        if std::env::var_os(NEAR_STAYS).is_none() {
            assert!(!near_stays(), "off by itself");
        }
        let room = 6_942 * MIB;
        let seen = |active: u64, demoted: u64| Seen { active: active * MIB, room, demoted: demoted * MIB };
        let run = |s: &mut Steady, stays: bool, frames: u32, seen: Seen| (0..frames).filter_map(|_| s.step_by(seen, stays)).collect::<Vec<u32>>();
        // As it is: the three levels within 127 frames (the 8th, the 98th and the 127th), the third half a second behind the second, whatever those two are
        // about to give.
        let mut s = Steady::NEW;
        assert_eq!(run(&mut s, false, SUSTAINED_OVERSHOOT_FRAMES + RAISE_FRAMES - 2, seen(7_374, 0)), vec![1, 2]);
        assert_eq!(run(&mut s, false, 1, seen(7_374, 0)), vec![3]);
        // With the switch: the first two as fast as before, and no third however long the card is over its line with nothing moved out (that player stood at
        // 7,374 of 6,942 for a minute with none of it outside, at 60 frames a second).
        let mut s = Steady::NEW;
        assert_eq!(run(&mut s, true, RAISE_FRAMES + SETTLE_FRAMES, seen(7_374, 0)), vec![1, 2]);
        assert!(run(&mut s, true, 10_000, seen(7_374, 0)).is_empty() && s.level == 2);
        // What Windows had outside there, 231 MiB, is not enough for the third either; 300 MiB are, at once, and a gigabyte brings the last.
        assert!(run(&mut s, true, 1_000, seen(7_374, 231)).is_empty());
        assert_eq!(run(&mut s, true, RAISE_FRAMES, seen(7_374, 300)), vec![3]);
        assert_eq!(run(&mut s, true, RAISE_FRAMES, seen(7_374, 1_100)), vec![4]);
        // Under the line again it comes down as ever.
        assert_eq!(run(&mut s, true, 3 * LOWER_FRAMES, seen(6_000, 0)), vec![3, 2, 1]);
        // And with the card under its line the switch changes nothing: the same levels at the same frames.
        let (mut a, mut b) = (Steady::NEW, Steady::NEW);
        for active in [5_900, 6_500, 6_900, 6_500, 6_100] {
            assert_eq!(run(&mut a, false, 400, seen(active, 0)), run(&mut b, true, 400, seen(active, 0)), "{active}");
        }
        assert_eq!(a, b);
    }

    #[test]
    fn switch_is_off_by_default_and_drops_thin_far_bands_first() {
        if std::env::var_os(SWITCH).is_none() && std::env::var_os(STEADY).is_none() {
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
