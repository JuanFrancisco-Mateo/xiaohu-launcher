//! More textures get finer in a frame where what the game asks for was prepared (`XIAOHU_NATIVE_PREPARED_SOONER=1`, off until a run has shown it).
//!
//! The engine has a number for how many of its textures get finer in a frame at the most (`texture_upgrades_a_frame`, 5 by itself). It is the same whether each has to
//! be unpacked or lies there ready, so whoever prepared his textures sees nothing of it; and it counts by the frame, so with fewer frames they come slower.
//! In Classic the same street was sharp some 20 seconds after loading with 40, and after 35 to 45 with 5 (`docs/faq.md`; one pair).
//!
//! Here it goes up to 10 and then to 20, a step each time, while enough of what is asked for was prepared, the card and the engine's own budget for textures
//! have room and reads come in time ([`Lift`]), and Windows has moved nothing in use out of the card. As soon as one of these is over, or frames take longer, it is
//! the engine's own again, and stays so for a while. A card with less than 10 GiB keeps the engine's own: there the memory holds textures back, not this number.
//!
//! The number goes the way of a chosen one, like the frame rate's ([`super::by_screen`]). What the player chose for that row is never touched, `own` included.
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use super::{Opt, State};
use crate::engine::finer::Lift;

const SWITCH: &str = "XIAOHU_NATIVE_PREPARED_SOONER";
pub(super) const ROW: &str = "texture_upgrades_a_frame";
/// How many get finer in a frame at each step (0: as many as the engine has it), and of a hundred pieces so many have to have been prepared for it.
const STEPS: [(u32, u64); 3] = [(0, 0), (10, 25), (20, 50)];

/// The number that counts now.
static NOW: AtomicU32 = AtomicU32::new(0);

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on(SWITCH);
        if on {
            tracing::info!("settings: more textures may get finer in a frame while they are prepared and there is room ({SWITCH}=1)");
        }
        on
    })
}

/// Whether the last frames took clearly longer than those of the seconds before.
#[derive(Debug, Default)]
struct Frames {
    /// Milliseconds: over some eight frames, and over some 250.
    few: f64,
    many: f64,
}

impl Frames {
    fn longer(&mut self, ms: f64) -> bool {
        // (One pause is not to count as the usual for seconds.)
        let ms = ms.min(100.0);
        if self.many == 0.0 {
            (self.few, self.many) = (ms, ms);
        }
        self.few += (ms - self.few) / 8.0;
        let longer = self.few > self.many * 1.25 + 1.0;
        self.many += (ms - self.many) / 256.0;
        longer
    }
}

/// How many of a hundred pieces of textures were prepared, of the last thousand or so that were asked for.
#[derive(Debug, Default)]
struct Share {
    from: [u64; 2],
    percent: u64,
}

impl Share {
    const ENOUGH: u64 = 1024;

    /// `so_far`: how many were asked for and how many of them were there, since the start; nothing: none is used.
    fn look(&mut self, so_far: Option<[u64; 2]>) {
        let Some([asked, there]) = so_far else {
            self.percent = 0;
            return;
        };
        let n = asked.saturating_sub(self.from[0]);
        if n >= Self::ENOUGH {
            self.percent = there.saturating_sub(self.from[1]) * 100 / n;
            self.from = [asked, there];
        }
    }
}

/// Which of the [`STEPS`] counts. (Seconds since the first frame.)
#[derive(Debug, Default)]
struct Sooner {
    at: usize,
    /// Since when it is so, or since when all fits.
    since: f64,
    /// Not before, and how long that was.
    again: f64,
    rest: f64,
}

impl Sooner {
    /// So long all has to fit before the next step.
    const CALM: f64 = 2.0;
    /// So long it is the engine's own once something did not fit: twice as long each time, but for a step that stood long enough.
    const REST: [f64; 2] = [10.0, 160.0];
    const STOOD: f64 = 120.0;
    /// What stands goes on with so many of a hundred fewer.
    const LESS: u64 = 10;

    fn look(&mut self, now: f64, fits: bool, percent: u64) -> u32 {
        let enough = |step: &usize| percent + if self.at >= *step { Self::LESS } else { 0 } >= STEPS[*step].1;
        let most = (1..STEPS.len()).rev().find(enough).unwrap_or(0);
        if !fits {
            if self.at > 0 {
                self.rest = if now - self.since >= Self::STOOD { Self::REST[0] } else { (2.0 * self.rest).clamp(Self::REST[0], Self::REST[1]) };
                self.again = now + self.rest;
            }
            (self.at, self.since) = (0, now);
        } else if self.at > most {
            (self.at, self.since) = (most, now);
        } else if self.at < most && now >= self.again && now - self.since >= Self::CALM {
            (self.at, self.since) = (self.at + 1, now);
        }
        STEPS[self.at].0
    }
}

struct Look {
    began: Instant,
    last: f64,
    looked: f64,
    frames: Frames,
    lift: Lift,
    share: Share,
    sooner: Sooner,
}

/// Once a frame, on the thread that looks after the engine's settings: whether it is another number now.
pub(super) fn due() -> bool {
    /// Seconds between two looks at how much room there is.
    const EVERY: f64 = 0.25;
    static LOOK: Mutex<Option<Look>> = Mutex::new(None);
    if !on() {
        return false;
    }
    let mut look = LOOK.lock().unwrap_or_else(PoisonError::into_inner);
    let look = look.get_or_insert_with(|| Look {
        began: Instant::now(),
        last: 0.0,
        looked: 0.0,
        frames: Frames::default(),
        lift: Lift::default(),
        share: Share::default(),
        sooner: Sooner::default(),
    });
    let now = look.began.elapsed().as_secs_f64();
    let longer = look.frames.longer((now - look.last) * 1000.0);
    look.last = now;
    if now - look.looked >= EVERY {
        look.looked = now;
        look.lift.look(now);
        look.share.look(crate::system::prepared_so_far());
    }
    let fits = look.lift.on && !longer && crate::render::strayed::demoted_active() == 0;
    let number = look.sooner.look(now, fits, look.share.percent);
    NOW.swap(number, Relaxed) != number
}

/// Nobody chose anything for that row, and the engine's own is less than the most there is here.
fn is_ours(o: &Opt) -> bool {
    o.def.key == ROW && o.value().is_none() && !o.alone && o.own.is_some_and(|own| own < f64::from(STEPS[STEPS.len() - 1].0))
}

/// Whether the engine is to hear of it.
pub(super) fn follow(s: &State) -> bool {
    if s.output.is_none() || !s.opts.iter().any(is_ours) {
        return false;
    }
    match NOW.load(Relaxed) {
        0 => tracing::info!("settings: as many textures get finer in a frame as the game has it: too few are prepared, or the card, the reads or the frames have no room for more"),
        n => tracing::info!("settings: up to {n} textures may get finer in a frame"),
    }
    true
}

/// What the row is to be where nobody chose anything for it; none: the engine's own.
pub(super) fn in_force(o: &Opt) -> Option<f64> {
    raised(o, NOW.load(Relaxed))
}

fn raised(o: &Opt, number: u32) -> Option<f64> {
    let number = f64::from(number);
    (is_ours(o) && o.own.is_some_and(|own| own < number)).then_some(number)
}

#[cfg(test)]
mod tests {
    use super::*;
    use xiaohu_native_game::settings::SETTINGS;

    #[test]
    fn a_step_at_a_time_and_back_at_once() {
        let mut it = Sooner::default();
        assert_eq!([0.0, 1.9, 2.0, 50.0].map(|now| it.look(now, true, 45)), [0, 0, 10, 10], "not half of them were prepared");
        assert_eq!([(60.0, 55), (70.0, 42), (80.0, 39)].map(|(now, percent)| it.look(now, true, percent)), [20, 20, 10], "a little less is enough for what stands");
        // No room: at once, and for ten seconds.
        assert_eq!([(90.0, false), (91.0, true), (99.9, true), (100.0, true)].map(|(now, fits)| it.look(now, fits, 45)), [0, 0, 0, 10]);
        // Soon again: for twice as long.
        assert_eq!([(103.0, false), (122.9, true), (123.0, true)].map(|(now, fits)| it.look(now, fits, 45)), [0, 0, 10]);
        // It had stood for long.
        assert_eq!([(243.0, false), (252.9, true), (253.0, true)].map(|(now, fits)| it.look(now, fits, 45)), [0, 0, 10]);
        // Nothing prepared, nothing more.
        assert_eq!([(260.0, 14), (300.0, 20), (301.0, 25)].map(|(now, percent)| it.look(now, true, percent)), [0, 0, 10]);
    }

    #[test]
    fn longer_frames_are_seen_and_one_a_little_longer_is_none() {
        let mut frames = Frames::default();
        assert!((0..500).all(|n| !frames.longer(if n % 60 == 30 { 45.0 } else { 20.0 })));
        assert!((0..8).any(|_| frames.longer(40.0)));
        let mut frames = Frames::default();
        assert!((0..500).all(|_| !frames.longer(20.0)) && frames.longer(3000.0));
        assert!((0..60).any(|_| !frames.longer(20.0)), "and it is over again");
    }

    #[test]
    fn the_share_is_that_of_the_last_ones() {
        let mut share = Share::default();
        let mut after = |so_far| {
            share.look(so_far);
            share.percent
        };
        assert_eq!([Some([1000, 900]), Some([2000, 900]), Some([2500, 1400]), Some([4000, 900]), None].map(&mut after), [0, 45, 45, 0, 0]);
    }

    #[test]
    fn what_the_player_chose_and_own_are_never_touched() {
        let def = SETTINGS.iter().find(|def| def.key == ROW).unwrap();
        let of = |pick, alone, own| Opt { def, pick, env: None, classic: None, by_mode: false, alone, own, begun: None };
        let raised = |o: Opt| [0, 10, 20].map(|number| raised(&o, number));
        assert_eq!(raised(of(None, false, Some(5.0))), [None, Some(10.0), Some(20.0)]);
        assert_eq!(raised(of(None, false, Some(10.0))), [None, None, Some(20.0)], "never fewer than the engine's");
        assert_eq!(raised(of(Some(0), false, Some(5.0))), [None; 3]);
        assert_eq!(raised(of(None, true, Some(5.0))), [None; 3]);
        assert_eq!(raised(of(None, false, None)), [None; 3], "the engine has none yet");
        let other = SETTINGS.iter().find(|def| def.key == "texture_streaming_quality").unwrap();
        assert_eq!(raised(Opt { def: other, ..of(None, false, Some(1.0)) }), [None; 3]);
    }
}
