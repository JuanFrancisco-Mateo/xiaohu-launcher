//! What the player held when a mod stopped the world, kept for the film made of it.
//!
//! In a frozen shot the editor has the pad and the title gets one at rest. While its film is made
//! the world may go on by small steps ("World speed", `xiaohu_frozen_step_v1`), and with the first
//! of them the player lowered the gun they were firing. So what the title was given last before the
//! world stopped is kept here, and the title gets it again while the editor says that such a film
//! is being made (`xiaohu_frozen_hold_v1`).
//!
//! - Taken at the stop of the clock, once: both triggers and the left stick (aim, fire, throttle,
//!   brake, steering, walking) and the buttons of [`buttons_kept`]. Nothing that opens a menu, the
//!   phone or the weapon wheel, or that gets in or out of a car. The right stick stays at rest.
//! - Handed out only on the editor's word, which holds for [`LEASE`] ticks of the title: a film
//!   that ends in whatever way ends it, too. The editor itself always sees the pad as it is.
//! - Gone for good, until the next freeze: when the world runs again, the window loses the focus,
//!   a pad goes, our own menu opens, or the title is no longer in play, the player dead or in
//!   another seat ([`Seen`]).
//!
//! `XIAOHU_EDITOR_KEEP_HOLDING=0`: none of it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

use super::{A, DEVICES, LEFT_STICK, PadState, RIGHT_SHOULDER, mouse};
use crate::vehicle::Seat;

/// Ticks of the title one word of the editor holds for. It says it for each view of its film.
const LEASE: u32 = 30;
/// A pad the title has not read for so long (microseconds) is none it plays with.
const READ_WITHIN_US: u64 = 500_000;
/// Less than this is no hand on a trigger or a stick.
const TRIGGER_PULLED: f32 = 0.1;
const STICK_PUSHED: f32 = 0.25;

static ON: LazyLock<bool> = LazyLock::new(|| {
    std::env::var("XIAOHU_EDITOR_KEEP_HOLDING").as_deref().map(str::trim) != Ok("0")
});

/// Something is held for this freeze: read ahead of the lock.
static ARMED: AtomicBool = AtomicBool::new(false);
/// It was handed out in this freeze.
static HANDED: AtomicBool = AtomicBool::new(false);
static LATCH: Mutex<Latch> = Mutex::new(Latch::new());

fn latch() -> MutexGuard<'static, Latch> {
    super::lock(&LATCH)
}

/// The world stands on a mod's word.
fn stands() -> bool {
    xiaohu_core::mod_api::mod_clock_command() >> 32 == 1
}

/// How the player is, as the title keeps it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    /// No menu, map, pause or loading screen, and there is a player.
    pub in_play: bool,
    pub dead: bool,
    pub seat: Seat,
}

/// Why what was held is let go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Why {
    WorldRuns,
    Focus,
    PadGone,
    OwnMenu,
    NotInPlay,
    Dead,
    Seat,
}

struct Latch {
    /// What the title was given last on each device, and when.
    given: [Option<(PadState, u64)>; DEVICES],
    held: [Option<PadState>; DEVICES],
    seat: Seat,
    lease: u32,
}

impl Latch {
    const fn new() -> Self {
        Self {
            given: [None; DEVICES],
            held: [None; DEVICES],
            seat: Seat::None,
            lease: 0,
        }
    }

    fn take(&mut self, now: u64, seen: Seen, wheel_open: bool, sprints: u32) -> bool {
        self.let_go();
        self.seat = seen.seat;
        // (In the open weapon wheel the triggers and the stick choose, they do not fire.)
        if seen.in_play && !seen.dead && !wheel_open {
            for (held, given) in self.held.iter_mut().zip(self.given) {
                *held = given
                    .filter(|&(_, at)| now.saturating_sub(at) <= READ_WITHIN_US)
                    .and_then(|(pad, _)| kept(pad, seen.seat, sprints));
            }
        }
        self.holds()
    }

    fn holds(&self) -> bool {
        self.held.iter().any(Option::is_some)
    }

    /// The editor's word. Whether something is handed out from now on.
    fn ask(&mut self, hold: bool) -> bool {
        self.lease = if hold && self.holds() { LEASE } else { 0 };
        self.lease != 0
    }

    /// One tick of the frozen world while it is handed out.
    fn tick(&mut self, seen: Seen) -> Option<Why> {
        self.lease = self.lease.saturating_sub(1);
        if !self.holds() {
            return None;
        }
        let why = if !seen.in_play {
            Why::NotInPlay
        } else if seen.dead {
            Why::Dead
        } else if seen.seat != self.seat {
            // The same trigger would now do something else.
            Why::Seat
        } else {
            return None;
        };
        self.let_go();
        Some(why)
    }

    fn let_go(&mut self) {
        self.held = [None; DEVICES];
        self.lease = 0;
    }

    fn handed(&self, device: usize) -> Option<PadState> {
        self.held[device].filter(|_| self.lease != 0)
    }
}

/// The part of `pad` that is kept; `None` if nothing of it is held.
fn kept(pad: PadState, seat: Seat, sprints: u32) -> Option<PadState> {
    let trigger = |v: f32| if v > TRIGGER_PULLED { v } else { 0.0 };
    let pushed = pad.left_x.hypot(pad.left_y) > STICK_PUSHED;
    let stick = |v: f32| if pushed { v } else { 0.0 };
    let kept = PadState {
        buttons: pad.buttons & buttons_kept(seat, pushed, sprints),
        left_trigger: trigger(pad.left_trigger),
        right_trigger: trigger(pad.right_trigger),
        left_x: stick(pad.left_x),
        left_y: stick(pad.left_y),
        right_x: 0.0,
        right_y: 0.0,
    };
    (kept != PadState::default()).then_some(kept)
}

/// At the wheel or beside it: A (handbrake) and RB (fire). On foot RB takes cover, and only who
/// runs sprints: A or the left stick's click, by the title's pad layout (`sprints`); with the
/// stick at rest the same buttons jump and crouch.
fn buttons_kept(seat: Seat, pushed: bool, sprints: u32) -> u32 {
    match seat {
        Seat::None if pushed => sprints & (A | LEFT_STICK),
        Seat::None => 0,
        _ => A | RIGHT_SHOULDER,
    }
}

/// The buttons that may be the sprint. The title's pad layout is known only for the keyboard's
/// stand-in pad (`layout_default`: there it is the left stick's click). Of a pad in the hand it is
/// what that pad holds itself (`own`): the click may also be the keyboard's Ctrl, of Ctrl+F2.
fn sprint_buttons(own: u32, layout_default: Option<bool>) -> u32 {
    let keys = match layout_default {
        Some(true) => LEFT_STICK,
        Some(false) => A,
        None => 0,
    };
    keys | (own & (A | LEFT_STICK))
}

/// The title has read `pad` on `device`. Not called without a mod that takes input.
pub(super) fn note(device: usize, pad: PadState) {
    if *ON && !stands() {
        latch().given[device] = Some((pad, super::now()));
    }
}

/// What the title gets on `device` in place of a pad at rest.
pub(super) fn handed(device: usize) -> Option<PadState> {
    if !ARMED.load(Ordering::Acquire) {
        return None;
    }
    if !stands() {
        let_go(Why::WorldRuns);
        return None;
    }
    latch().handed(device)
}

/// Whether the motors are to rest: what the player does in the film would shake the pad for as
/// long as the film takes to make.
pub(super) fn quiet() -> bool {
    HANDED.load(Ordering::Relaxed) && stands()
}

pub(super) fn let_go(why: Why) {
    if ARMED.load(Ordering::Relaxed) && ARMED.swap(false, Ordering::AcqRel) {
        latch().let_go();
        tracing::info!(?why, "frozen shot: what was held at the freeze is let go");
    }
}

/// A mod has stopped the world, which ran until now.
pub fn freeze_begins(seen: Seen) {
    ARMED.store(false, Ordering::Release);
    HANDED.store(false, Ordering::Relaxed);
    if !*ON {
        return;
    }
    let own = super::STARTED.get().map_or(0, |hub| {
        let pads = hub.state().last_pads;
        pads.iter().flatten().fold(0, |all, pad| all | pad.buttons)
    });
    let sprints = sprint_buttons(own, mouse::stand_in_layout_is_default());
    let wheel_open = crate::mousehook::is_radial_wheel_active();
    let mut latch = latch();
    if latch.take(super::now(), seen, wheel_open, sprints) {
        let held = latch.held.iter().flatten().next().copied().unwrap_or_default();
        ARMED.store(true, Ordering::Release);
        drop(latch);
        tracing::info!(?held, seat = ?seen.seat, "frozen shot: held at the freeze");
    }
}

/// The world runs again.
pub fn freeze_ends() {
    let_go(Why::WorldRuns);
    HANDED.store(false, Ordering::Relaxed);
    latch().given = [None; DEVICES];
}

/// The editor's word for the next [`LEASE`] ticks. 1: it is handed out; 0: nothing is.
pub fn ask(hold: bool) -> i32 {
    if !ARMED.load(Ordering::Acquire) {
        return 0;
    }
    let handed = latch().ask(hold);
    if handed && !HANDED.swap(true, Ordering::AcqRel) {
        tracing::info!("frozen shot: the player keeps holding it while the film is made");
    }
    i32::from(handed)
}

/// One tick of the frozen world. `seen` is asked only while something is handed out.
pub fn frozen_tick(seen: impl FnOnce() -> Seen) {
    if !ARMED.load(Ordering::Acquire) || latch().lease == 0 {
        return;
    }
    let seen = seen();
    let why = latch().tick(seen);
    if let Some(why) = why {
        let_go(why);
    }
}

/// One tick of a world that runs: nothing outlives a freeze that ended without a word.
pub fn running_tick() {
    let_go(Why::WorldRuns);
}

#[cfg(test)]
mod tests {
    use super::super::{B, DOWN, FALLBACK, LEFT, LEFT_SHOULDER, MENU, RIGHT, RIGHT_STICK, UP, VIEW, X, Y};
    use super::*;

    const FOOT: Seen = Seen { in_play: true, dead: false, seat: Seat::None };
    const WHEEL: Seen = Seen { in_play: true, dead: false, seat: Seat::Driver };
    const EVERYTHING: PadState = PadState {
        buttons: u32::MAX,
        left_trigger: 1.0,
        right_trigger: 0.6,
        left_x: -0.5,
        left_y: 0.8,
        right_x: 0.9,
        right_y: -0.9,
    };

    fn taken(pad: PadState, seen: Seen) -> Latch {
        let mut latch = Latch::new();
        latch.given[FALLBACK] = Some((pad, 1_000));
        latch.take(2_000, seen, false, A);
        latch
    }

    fn film(pad: PadState, seen: Seen) -> Latch {
        let mut latch = taken(pad, seen);
        assert!(latch.ask(true));
        latch
    }

    #[test]
    fn a_burst_goes_on_only_while_the_film_is_made() {
        let fires = PadState { left_trigger: 1.0, right_trigger: 1.0, ..Default::default() };
        let mut latch = taken(fires, FOOT);
        // The world stands: as without all this.
        assert_eq!(latch.handed(FALLBACK), None);
        assert!(latch.ask(true));
        for _ in 0..1000 {
            assert_eq!(latch.tick(FOOT), None);
            assert_eq!(latch.handed(FALLBACK), Some(fires));
            assert!(latch.ask(true));
        }
        // Another device was not in use.
        assert_eq!(latch.handed(0), None);
        assert!(!latch.ask(false));
        assert_eq!(latch.handed(FALLBACK), None);
        // The next film of the same freeze.
        assert!(latch.ask(true));
        assert_eq!(latch.handed(FALLBACK), Some(fires));
    }

    #[test]
    fn a_film_that_says_nothing_more_lets_go_by_itself() {
        let mut latch = film(EVERYTHING, FOOT);
        for _ in 0..LEASE - 1 {
            assert_eq!(latch.tick(FOOT), None);
            assert!(latch.handed(FALLBACK).is_some());
        }
        assert_eq!(latch.tick(FOOT), None);
        assert_eq!(latch.handed(FALLBACK), None);
    }

    #[test]
    fn an_interruption_is_for_good() {
        for (seen, why) in [
            (Seen { in_play: false, ..FOOT }, Why::NotInPlay),
            (Seen { dead: true, ..FOOT }, Why::Dead),
            (WHEEL, Why::Seat),
        ] {
            let mut latch = film(EVERYTHING, FOOT);
            assert_eq!(latch.tick(seen), Some(why));
            assert_eq!(latch.handed(FALLBACK), None);
            // Neither the film's next word nor the end of what interrupted brings it back.
            assert!(!latch.ask(true));
            assert_eq!(latch.tick(FOOT), None);
            assert_eq!(latch.handed(FALLBACK), None);
        }
        let mut thrown_out = film(EVERYTHING, WHEEL);
        assert_eq!(thrown_out.tick(FOOT), Some(Why::Seat));
        // The focus, a pad that goes, our own menu, the end of the freeze.
        let mut latch = film(EVERYTHING, FOOT);
        latch.let_go();
        assert!(!latch.ask(true));
        assert_eq!(latch.handed(FALLBACK), None);
    }

    #[test]
    fn nothing_that_opens_or_leaves_something_is_kept() {
        const NEVER: u32 = MENU | VIEW | UP | DOWN | LEFT | RIGHT | LEFT_SHOULDER | B | X | Y | RIGHT_STICK;
        for seat in [Seat::None, Seat::Driver, Seat::BoatDriver, Seat::AircraftPilot, Seat::Passenger] {
            for sprints in [0, A, LEFT_STICK, u32::MAX] {
                let pad = kept(EVERYTHING, seat, sprints).unwrap();
                assert_eq!(pad.buttons & NEVER, 0, "{seat:?}");
                assert_eq!([pad.right_x, pad.right_y], [0.0, 0.0]);
                assert_eq!([pad.left_trigger, pad.right_trigger], [1.0, 0.6]);
                assert_eq!([pad.left_x, pad.left_y], [-0.5, 0.8]);
            }
        }
        assert_eq!(kept(EVERYTHING, Seat::Driver, 0).unwrap().buttons, A | RIGHT_SHOULDER);
        // On foot RB is the cover, and only who runs sprints.
        assert_eq!(kept(EVERYTHING, Seat::None, A).unwrap().buttons, A);
        let still = PadState { left_x: 0.0, left_y: 0.1, ..EVERYTHING };
        let still = kept(still, Seat::None, A | LEFT_STICK).unwrap();
        assert_eq!((still.buttons, still.left_y), (0, 0.0));
    }

    #[test]
    fn the_ctrl_of_the_freeze_key_is_no_sprint() {
        // Keys that sprint with A: there Ctrl presses the stick's click, and no pad does.
        assert_eq!(sprint_buttons(0, Some(false)), A);
        assert_eq!(sprint_buttons(0, Some(true)), LEFT_STICK);
        // A pad in the hand that clicks its stick itself.
        assert_eq!(sprint_buttons(LEFT_STICK | Y, Some(false)), A | LEFT_STICK);
        assert_eq!(sprint_buttons(0, None), 0);
    }

    #[test]
    fn a_pad_at_rest_or_not_read_or_in_a_menu_holds_nothing() {
        let rest = PadState { buttons: Y, left_trigger: 0.05, left_x: 0.2, right_x: 1.0, ..Default::default() };
        assert!(!taken(rest, FOOT).ask(true));
        for (now, seen, wheel_open) in [
            (1_000 + READ_WITHIN_US + 1, FOOT, false),
            (2_000, FOOT, true),
            (2_000, Seen { in_play: false, ..FOOT }, false),
            (2_000, Seen { dead: true, ..FOOT }, false),
        ] {
            let mut latch = Latch::new();
            latch.given[0] = Some((EVERYTHING, 1_000));
            assert!(!latch.take(now, seen, wheel_open, A));
            assert!(!latch.ask(true));
        }
        // What an earlier freeze held is not the next one's.
        let mut latch = film(EVERYTHING, FOOT);
        latch.given = [None; DEVICES];
        assert!(!latch.take(3_000, FOOT, false, A));
        assert_eq!(latch.handed(FALLBACK), None);
    }
}
