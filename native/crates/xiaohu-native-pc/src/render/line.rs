//! Where Windows really begins to move things out of the card, and what is in view keeps clear of it (`XIAOHU_NATIVE_CARD_LINE=1`; off until it is measured).
//!
//! Windows says how much of the card this game may have. With other programs on the card it moves things out long before that: in four players' sessions
//! (29 and 30 Dec 2026, cards of 8 and 12 GB among them) with 325 to 775 MiB still free by its own word. What it moves out are the newest heaps of the files' textures, those in
//! view: the card reads them over the bus from then on. A player's RTX 5060 Ti took 13.8 ms for the pass that draws most things with 160 MiB outside, where
//! it took 1.6 to 3.8 before. Textures nobody shows give way then ([`super::unseen`]), but on a card of 8 GB there are none.
//!
//! So the place where it happened counts ([`Line`]): how much was free when it began, what went out, and a little. From then on the engine aims for so many
//! textures that this much stays free (`system/aim.rs`, by [`held`]), and once there is that room the textures move into new memory and what was
//! outside comes back ([`super::files_card`], `fetch_back_seldom`, unless `XIAOHU_NATIVE_FETCH_BACK=0`). When nothing was outside for two minutes the line
//! goes back, little by little, for the other program may be gone.
//!
//! Where nothing brings it back, that may never be: Windows leaves outside what it took, also when there is room again, and the textures would stay coarser until
//! the game ends. With the mode for cards that run full the textures do not move ([`super::strayed`], `comes_back`), so there is no line then ([`is_on`]).
//!
//! What it costs: on such a card textures far away can be a step coarser. Only cards with less than 10 GiB lose detail for it: on larger ones the budgets fall by
//! three eighths at once and come back slowly, which is too much for a hundred MiB; there the textures nobody shows make the room. The generated pictures do
//! not go by the line.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};

use super::strayed::{Back, WORTH_A_WORD};

const MIB: u64 = 1 << 20;
/// So much more than what was free and what went out.
const SPARE: u64 = 128 * MIB;
/// What is outside counts when it has been so for so long: two answers of the counter ([`super::strayed`]).
const HELD: u64 = 3_000;
/// So long nothing has to have been outside before the line goes back, and then so much at a time and so often.
const CALM: u64 = 120_000;
const BACK: u64 = 64 * MIB;
const BACK_EVERY: u64 = 30_000;

const SWITCH: &str = "XIAOHU_NATIVE_CARD_LINE";

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = super::limit::in_set(SWITCH);
        let on = is_on(asked, std::env::var_os(SWITCH).is_some(), super::limit::mode(), super::strayed::asked());
        if on {
            tracing::info!("PC renderer: textures in view keep clear of where Windows begins to move things out of the card (XIAOHU_NATIVE_CARD_LINE=1)");
        } else if asked {
            tracing::info!("PC renderer: {SWITCH} is left out of the mode for cards that run full: nothing brings back what Windows moved out then, and far textures could stay coarser ({SWITCH}=1: not left out)");
        }
        on
    })
}

/// Whether there is a line: `asked` for by its own switch (`own`) or by the set. The set's is not for the `mode` for cards that run full, unless the player has what
/// lies outside brought `back`.
fn is_on(asked: bool, own: bool, mode: bool, back: Back) -> bool {
    asked && (own || !mode || back != Back::No)
}

#[derive(Debug, Default)]
struct Line {
    /// So much is to stay free. Nought: Windows moved nothing out yet.
    free: u64,
    /// What was outside before there was a world, or the least since: that is none of the textures.
    stood: u64,
    /// Since when more than that is outside, and what was free then.
    out: Option<(u64, u64)>,
    /// Since when it is not.
    calm: Option<u64>,
}

impl Line {
    /// The card at `now` (milliseconds): `outside` bytes moved out, `free` ones of the `room` Windows gives. `world`: there is one.
    fn look(&mut self, now: u64, outside: u64, [free, room]: [u64; 2], world: bool) {
        self.stood = if world { self.stood.min(outside) } else { outside };
        let out = outside - self.stood;
        if out < WORTH_A_WORD {
            self.out = None;
            let since = *self.calm.get_or_insert(now);
            if self.free > 0 && now.saturating_sub(since) >= CALM {
                self.free = self.free.saturating_sub(BACK);
                self.calm = Some(now - CALM + BACK_EVERY);
            }
            return;
        }
        self.calm = None;
        // (What was free when it began: textures that go make more free, and that is not where Windows began.)
        let (since, began) = *self.out.get_or_insert((now, free));
        if now.saturating_sub(since) >= HELD {
            self.free = self.free.max((began + out + SPARE).min(room / 5));
        }
    }
}

static LINE: Mutex<Line> = Mutex::new(Line { free: 0, stood: 0, out: None, calm: None });
static FREE: AtomicU64 = AtomicU64::new(0);

/// What [`super::strayed`] found: `outside` bytes, and of the card `used` of `room` bytes.
pub(super) fn look(outside: u64, [used, room]: [u64; 2]) {
    // (Under a limit of the player's, too: what counts is how much the game had when Windows began, and both numbers are taken from the same `room`.)
    if !on() || room == 0 {
        return;
    }
    let mut line = LINE.lock().unwrap_or_else(PoisonError::into_inner);
    let free = room.saturating_sub(used);
    line.look(super::unseen::now(), outside, [free, room], super::frames::world_drawn());
    let was = FREE.swap(line.free, Relaxed);
    if was != line.free {
        tracing::info!(
            "PC renderer: Windows has {} MiB outside the card, with {} of {} MiB free: textures in view leave {} MiB free from now on (it was {})",
            outside >> 20,
            free >> 20,
            room >> 20,
            line.free >> 20,
            was >> 20
        );
    }
}

/// So much is to stay free (nought: nothing is known).
pub(super) fn free() -> u64 {
    FREE.load(Relaxed)
}

/// What is `left` until textures lose detail, with `used` of `room` bytes, less where the line asks for more.
pub(super) fn held(left: i64, card: [u64; 2]) -> i64 {
    held_with(left, card, free())
}

fn held_with(left: i64, [used, room]: [u64; 2], free: u64) -> i64 {
    if free == 0 { left } else { left.min(room as i64 - used as i64 - free as i64) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: u64 = 6_938 * MIB;

    /// A look every three seconds from `from` on, with (outside, free) in MiB.
    fn play(line: &mut Line, from: u64, looks: &[(u64, u64)]) -> u64 {
        for (n, &(outside, free)) in looks.iter().enumerate() {
            line.look(from + n as u64 * 3_000, outside * MIB, [free * MIB, ROOM], true);
        }
        line.free / MIB
    }

    #[test]
    fn a_player_s_card_keeps_clear_of_where_windows_began() {
        // An RTX 5060 Ti, 30 Dec 2026, when frame generation came on.
        let mut line = Line::default();
        assert_eq!(play(&mut line, 0, &[(0, 896), (0, 820), (96, 632)]), 0, "one answer alone may be wrong");
        assert_eq!(play(&mut line, 9_000, &[(96, 700)]), 632 + 96 + 128);
        // More goes out: more is left free. That textures made room does not count as another beginning.
        assert_eq!(play(&mut line, 12_000, &[(160, 760), (160, 900)]), 632 + 160 + 128);
        assert_eq!(play(&mut line, 18_000, &[(32, 1_000), (0, 1_100)]), 920);
    }

    #[test]
    fn the_line_goes_back_when_nothing_is_outside_for_long() {
        let mut line = Line::default();
        assert_eq!(play(&mut line, 0, &[(64, 700), (64, 700)]), 892);
        let quiet = |n: usize| vec![(0, 1_000); n];
        assert_eq!(play(&mut line, 6_000, &quiet(40)), 892);
        assert_eq!(play(&mut line, 126_000, &quiet(1)), 828);
        assert_eq!(play(&mut line, 129_000, &quiet(9)), 828);
        assert_eq!(play(&mut line, 156_000, &quiet(1)), 764);
        assert_eq!(play(&mut line, 159_000, &quiet(1_000)), 0);
    }

    #[test]
    fn what_is_outside_at_a_start_does_not_count_and_no_more_than_a_fifth_stays_free() {
        let mut line = Line::default();
        (0..5).for_each(|n| line.look(n * 3_000, 656 * MIB, [5_000 * MIB, ROOM], false));
        assert_eq!(play(&mut line, 15_000, &[(656, 4_000), (640, 4_000), (640, 4_000)]), 0);
        assert_eq!(play(&mut line, 24_000, &[(740, 4_000), (740, 4_000)]), ROOM / 5 / MIB);
    }

    #[test]
    fn the_line_never_goes_back_while_something_stays_outside() {
        let mut line = Line::default();
        assert_eq!(play(&mut line, 0, &[(64, 700), (64, 700)]), 892);
        // An hour with room enough: Windows brings nothing back by itself.
        assert_eq!(play(&mut line, 6_000, &[(64, 1_000); 1_200]), 892);
    }

    #[test]
    fn with_the_mode_for_full_cards_there_is_a_line_only_where_something_comes_back() {
        assert!(!is_on(true, false, true, Back::No));
        assert!(is_on(true, false, true, Back::Seldom) && is_on(true, false, true, Back::Always));
        // Its own word goes first, and without the mode all is as it was.
        assert!(is_on(true, true, true, Back::No) && is_on(true, false, false, Back::No));
        assert!(!is_on(false, true, true, Back::Seldom) && !is_on(false, false, false, Back::Seldom));
    }

    #[test]
    fn it_only_ever_asks_for_more_room() {
        let card = [6_298 * MIB, ROOM];
        let left = |free: u64| held_with(-54 * MIB as i64, card, free * MIB) / MIB as i64;
        assert_eq!([left(0), left(300), left(920)], [-54, -54, 640 - 920]);
    }
}
