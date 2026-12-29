//! The card keeps its clocks while the game draws next to nothing (`XIAOHU_NATIVE_CARD_AWAKE=1`; off until it is measured).
//!
//! Behind its pause menu and on a black screen the game gives the card a few draws a frame. The driver takes the card's clocks down within half a second,
//! and brings them back 200 to 300 ms after there is something to do again, so the first frames of the world come late: where this comes from (NOTICE.md)
//! they say 40 to 57 ms for the first four or five behind a menu, with 22 the usual (RTX 4080 SUPER). Nobody has measured it here.
//!
//! NVIDIA's low latency mode has a switch for the card's highest clocks, the setting's "boost". It is asked for while the frames are that light, and taken
//! back once the world was drawn for a while, whose own work keeps the clocks up. So nothing changes in play. In a menu the card takes some 20 W more, for
//! [`MOST`] at the longest, and not while the game rests because nobody touches it ([`super::idle`]).
//!
//! Only where the mode is "on" and the driver, or Streamline, sees to the wait ([`super::reflex::light`]): who chose "off" gets no boost, and beside our own
//! wait it held pictures back.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// A frame of fewer draws is a light one: menus have some 60 to 120, the world thousands.
const LIGHT: u64 = 500;
/// So many of them in a row begin a light stretch. (One alone is the frame between two shots of a film.)
const BEGINS: u32 = 4;
/// So long the frames have to be heavy before the card is let go.
const ENDS: Duration = Duration::from_millis(1500);
/// How long one light stretch keeps the card awake.
const MOST: Duration = Duration::from_secs(180);

struct Watch {
    light: u32,
    /// When the light stretch began, and the heavy one behind it.
    since: Option<Instant>,
    heavy: Option<Instant>,
    awake: bool,
}

impl Watch {
    const fn new() -> Watch {
        Watch { light: 0, since: None, heavy: None, awake: false }
    }

    /// A frame of `draws` ended at `now`: whether the card is to be kept awake from here on.
    fn frame(&mut self, draws: u64, now: Instant) -> bool {
        if draws < LIGHT {
            self.heavy = None;
            self.light = self.light.saturating_add(1);
            let since = *self.since.get_or_insert(now);
            self.awake = (self.awake || self.light >= BEGINS) && now.duration_since(since) < MOST;
        } else {
            self.light = 0;
            if now.duration_since(*self.heavy.get_or_insert(now)) >= ENDS {
                (self.awake, self.since) = (false, None);
            }
        }
        self.awake
    }
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_CARD_AWAKE"))
}

/// A frame of so many draws is over. (Not before the world was there for the first time: what loads then is no menu.)
pub(super) fn frame(draws: u64) {
    static WATCH: Mutex<Watch> = Mutex::new(Watch::new());
    static AWAKE: AtomicBool = AtomicBool::new(false);
    if !on() || !super::frames::world_drawn() {
        return;
    }
    let awake = WATCH.lock().unwrap_or_else(PoisonError::into_inner).frame(draws, Instant::now()) && !super::idle::rests();
    if AWAKE.swap(awake, Relaxed) != awake {
        super::reflex::light(awake);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames of `draws` for `ms` at 60 a second: what the last one says.
    fn play(w: &mut Watch, at: &mut Instant, draws: u64, ms: u64) -> bool {
        let end = *at + Duration::from_millis(ms);
        while *at < end {
            w.frame(draws, *at);
            *at += Duration::from_micros(16_667);
        }
        w.awake
    }

    #[test]
    fn a_menu_keeps_the_card_awake_and_the_world_lets_it_go() {
        let (mut w, mut at) = (Watch::new(), Instant::now());
        assert!(!play(&mut w, &mut at, 6000, 5000));
        assert!(play(&mut w, &mut at, 88, 100), "before the clocks have fallen");
        assert!(play(&mut w, &mut at, 6000, 1000), "still while the clocks come back");
        assert!(!play(&mut w, &mut at, 6000, 1000));
        for _ in 0..20 {
            assert!(!play(&mut w, &mut at, 9000, 700) && !play(&mut w, &mut at, 0, 17), "a frame between two shots");
        }
    }

    #[test]
    fn a_game_left_in_its_menu_gets_an_idle_card() {
        let (mut w, mut at) = (Watch::new(), Instant::now());
        assert!(play(&mut w, &mut at, 88, 179_000));
        assert!(!play(&mut w, &mut at, 88, 2000) && !play(&mut w, &mut at, 88, 600_000));
        assert!(!play(&mut w, &mut at, 6000, 3000) && play(&mut w, &mut at, 88, 1000), "the next menu");
    }
}
