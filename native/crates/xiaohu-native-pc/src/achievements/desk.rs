//! Which trophies the player is told of, and when. The rules are Classic's (`trophies.rs`, GPL-3.0-or-later).
//!
//! Not told of are those that come until somebody has played [`TAKE_OVER`] with the file for the first time: the save had them before; and more than
//! [`AT_ONCE`] together: that is another save, not one moment of play. A notice waits while something else has the screen, and one follows the other.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::kept::{Notes, unix};
use super::sound;
use crate::panels::trophy::{self as card, Card, Metal, Spot};
use xiaohu_native_core::switch;

/// How long somebody has to have played, the first time of all, until what comes is new. The game says what a save has within a minute of loading it.
const TAKE_OVER: Duration = Duration::from_secs(90);
/// How often the player is looked for until then.
const LOOK_FOR_PLAY: Duration = Duration::from_secs(5);
/// More than so many together are not won but loaded.
const AT_ONCE: usize = 3;
/// "Together": with less than this between one and the next.
const TOGETHER: Duration = Duration::from_secs(2);

/// How long a notice is there.
const LASTS: Duration = Duration::from_millis(5200);
/// Taken away sooner than this, it comes again later.
const READ: Duration = Duration::from_millis(2500);
/// From one to the next.
const BETWEEN: Duration = Duration::from_millis(700);
/// The screen has to be free for so long first.
const CALM: Duration = Duration::from_millis(900);
/// How often the screen is looked at while there is something to show.
const LOOK: Duration = Duration::from_millis(250);
/// A notice that waits longer is told of in the log.
const LONG: Duration = Duration::from_secs(60);

/// Tells what is won now from what a save had.
#[derive(Debug, Default)]
struct Judge {
    /// What a save has is still being taken over.
    open: bool,
    played: Duration,
    looked: Option<Instant>,
    /// At 100 since the last look, and when.
    fresh: Vec<(u32, u64)>,
    last: Option<Instant>,
}

impl Judge {
    /// Looks at the clock; true at the moment the taking over ends.
    fn plays(&mut self, now: Instant, plays: bool) -> bool {
        if !self.open {
            return false;
        }
        let since = self.looked.replace(now).map_or(Duration::ZERO, |last| now.duration_since(last));
        if plays {
            // (A PC that slept did not play.)
            self.played += since.min(2 * LOOK_FOR_PLAY);
        }
        self.open = self.played < TAKE_OVER;
        !self.open
    }

    /// `raised` went up in the file, which was `taken_over` before.
    fn raised(&mut self, raised: &[(u32, u8)], taken_over: bool, now: Instant, at: u64) {
        if !taken_over {
            return;
        }
        self.open = false;
        let won = raised.iter().filter(|&&(number, percent)| percent == 100 && super::is_one(number));
        for &(number, _) in won {
            self.fresh.push((number, at));
            self.last = Some(now);
        }
    }

    /// Those won, once no more come with them; none of them when they are too many.
    fn won(&mut self, now: Instant, ends: bool) -> Vec<(u32, u64)> {
        let coming = self.last.is_some_and(|last| now.duration_since(last) < TOGETHER);
        if self.fresh.is_empty() || (coming && !ends) {
            return Vec::new();
        }
        let all = std::mem::take(&mut self.fresh);
        if all.len() > AT_ONCE {
            tracing::info!("trophies: {} together are a save's: taken over without a notice", all.len());
            return Vec::new();
        }
        all
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Nothing,
    /// `again`: it was there before and had to go (no second sound).
    Show { number: u32, again: bool },
    Hide,
}

/// The notices, one after the other.
#[derive(Debug, Default)]
struct Line {
    waiting: VecDeque<u32>,
    shown: Option<(u32, Instant)>,
    /// The first one waiting was there already.
    again: bool,
    free_since: Option<Instant>,
    rests_until: Option<Instant>,
}

impl Line {
    fn busy(&self) -> bool {
        self.shown.is_some() || !self.waiting.is_empty()
    }

    fn step(&mut self, now: Instant, free: bool) -> Act {
        self.free_since = if free { self.free_since.or(Some(now)) } else { None };
        if let Some((number, since)) = self.shown {
            let there = now.duration_since(since);
            if free && there < LASTS {
                return Act::Nothing;
            }
            self.shown = None;
            self.rests_until = Some(now + BETWEEN);
            if there < READ {
                self.waiting.push_front(number);
                self.again = true;
            }
            return Act::Hide;
        }
        let calm = self.free_since.is_some_and(|since| now.duration_since(since) >= CALM);
        if !calm || self.rests_until.is_some_and(|until| now < until) {
            return Act::Nothing;
        }
        let Some(number) = self.waiting.pop_front() else { return Act::Nothing };
        self.shown = Some((number, now));
        Act::Show { number, again: std::mem::take(&mut self.again) }
    }
}

/// How the player wants the notice.
#[derive(Clone, Copy, Debug)]
struct Wish {
    notice: bool,
    size: f32,
    spot: Spot,
    /// Of its sound, 0 to 100.
    volume: u8,
}

impl Wish {
    fn asked() -> Wish {
        let volume = std::env::var("XIAOHU_NATIVE_TROPHY_VOLUME").unwrap_or_default();
        Wish {
            notice: super::asked("XIAOHU_NATIVE_TROPHY_NOTICE").unwrap_or(true),
            size: match switch::word("XIAOHU_NATIVE_TROPHY_SIZE", &["small", "normal", "large"]) {
                Some("small") => 0.8,
                Some("large") => 1.3,
                _ => 1.0,
            },
            spot: match switch::word("XIAOHU_NATIVE_TROPHY_PLACE", &["top", "top-left", "top-right", "left", "right"]) {
                Some("top-left") => Spot::TopLeft,
                Some("top-right") => Spot::TopRight,
                Some("left") => Spot::Left,
                Some("right") => Spot::Right,
                _ => Spot::Top,
            },
            volume: volume.trim().parse().unwrap_or(50).min(100),
        }
    }
}

/// What the cup is made of: gold for what the game holds worth 50 points or more, silver from 30 on.
fn metal(number: u32) -> Metal {
    match super::worth(number) {
        50.. => Metal::Gold,
        30.. => Metal::Silver,
        _ => Metal::Bronze,
    }
}

/// The part of the worker that talks to the player.
pub(super) struct Desk {
    wish: Wish,
    judge: Judge,
    line: Line,
    /// Since when something is in the way of a notice, and whether the log has it.
    waits: Option<(Instant, bool)>,
}

impl Desk {
    /// `taken_over`: the file as it was found at the start.
    pub(super) fn new(taken_over: bool) -> Desk {
        Desk { wish: Wish::asked(), judge: Judge { open: !taken_over, ..Default::default() }, line: Line::default(), waits: None }
    }

    /// Only shows how it looks: a few of each metal, for a minute or so.
    pub(super) fn sample() -> Desk {
        let mut desk = Desk::new(true);
        desk.wish.notice = true;
        desk.line.waiting.extend([19, 14, 6].repeat(3));
        desk
    }

    /// After what time [`Self::look`] is wanted; none: when a count comes.
    pub(super) fn next_look(&self) -> Option<Duration> {
        if self.line.busy() {
            Some(LOOK)
        } else if !self.judge.fresh.is_empty() {
            Some(TOGETHER)
        } else {
            self.judge.open.then_some(LOOK_FOR_PLAY)
        }
    }

    /// Shows and takes away what is due; what the file has to remember of it. `in_the_way`: what has the screen now, if anything.
    pub(super) fn look(&mut self, now: Instant, in_the_way: impl FnOnce() -> Option<&'static str>) -> Notes {
        let mut notes = Notes::default();
        for (number, at) in self.judge.won(now, false) {
            notes.won.insert(number, at);
            if self.wish.notice {
                self.line.waiting.push_back(number);
            }
        }
        if !self.judge.open && !self.line.busy() {
            return notes;
        }
        let why = in_the_way();
        if self.judge.plays(now, why.is_none()) {
            notes.taken_over = true;
            tracing::info!("trophies: what the save had is taken over; from now on each one won gets its notice");
        }
        match self.line.step(now, why.is_none()) {
            Act::Nothing => {}
            Act::Show { number, again } => self.show(number, again),
            Act::Hide => card::hide(),
        }
        match why {
            Some(why) if !self.line.waiting.is_empty() => {
                let (since, told) = self.waits.get_or_insert((now, false));
                if !*told && now.duration_since(*since) >= LONG {
                    *told = true;
                    tracing::info!("trophies: a notice waits until the screen is free ({why})");
                }
            }
            _ => self.waits = None,
        }
        notes
    }

    /// The game ends, and is not looked at any more: what the file still has to remember.
    pub(super) fn ends(&mut self, now: Instant) -> Notes {
        if self.line.shown.take().is_some() {
            card::hide();
        }
        Notes { taken_over: false, won: self.judge.won(now, true).into_iter().collect() }
    }

    /// The file was written: `raised` went up in it.
    pub(super) fn saved(&mut self, raised: &[(u32, u8)], was_taken_over: bool, now: Instant) {
        self.judge.raised(raised, was_taken_over, now, unix());
    }

    fn show(&self, number: u32, again: bool) {
        let word = |part: &str| super::text(&format!("achievements.{number:02}.{part}"));
        let shown = Card { heading: super::text("achievements.unlocked"), name: word("name"), about: word("desc"), metal: metal(number), size: self.wish.size, spot: self.wish.spot };
        // (`look` takes it away; the time here is for the case that this thread is held up.)
        card::show(shown, LASTS + BETWEEN / 2);
        if !again && self.wish.volume > 0 {
            sound::play(metal(number), self.wish.volume);
        }
        tracing::info!("trophies: the notice of {number} is shown{}", if again { " again" } else { "" });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn the_metals_are_classics() {
        let of = |metal_of| (1..=54).filter(|&n| metal(n) == metal_of).collect::<Vec<_>>();
        assert_eq!((of(Metal::Gold), of(Metal::Silver)), (vec![6, 13], vec![14, 16, 24, 29, 30, 39]));
    }

    #[test]
    fn what_a_save_had_is_taken_over_in_silence() {
        let start = Instant::now();
        let mut judge = Judge { open: true, ..Default::default() };
        // The first burst of all, the file not taken over yet.
        judge.raised(&[(1, 100), (2, 100), (18, 40)], false, start, 1000);
        assert!(judge.won(after(start, 5000), false).is_empty());
        // Time in a menu does not count, nor does one long gap.
        assert!(!judge.plays(start, true));
        assert!(!judge.plays(after(start, 500_000), false));
        assert!(!judge.plays(after(start, 900_000), true));
        assert_eq!(judge.played, 2 * LOOK_FOR_PLAY);
        let ended = (1..=20).find(|i| judge.plays(after(start, 900_000 + 5000 * i), true));
        assert_eq!(ended, Some(16), "10 s and 16 looks of 5 s are 90 s");
        assert!(!judge.open && !judge.plays(after(start, 2_000_000), true), "said once");
        // From here on one is won.
        judge.raised(&[(3, 100), (18, 60), (1000, 100)], true, after(start, 2_000_000), 2000);
        assert!(judge.won(after(start, 2_001_000), false).is_empty(), "more may come with it");
        assert_eq!(judge.won(after(start, 2_002_000), false), [(3, 2000)]);
        assert!(judge.won(after(start, 2_009_000), false).is_empty(), "once");
    }

    #[test]
    fn many_together_are_another_save() {
        let start = Instant::now();
        let mut judge = Judge::default();
        judge.raised(&[(1, 100), (2, 100)], true, start, 1);
        judge.raised(&[(3, 100), (4, 100)], true, after(start, 1500), 2);
        assert!(judge.won(after(start, 3000), false).is_empty() && judge.fresh.len() == 4, "still coming");
        assert!(judge.won(after(start, 4000), false).is_empty(), "four: a save's");
        assert!(judge.fresh.is_empty());
        // Three can be one mission's; the end of the game does not wait for more.
        judge.raised(&[(5, 100), (6, 100), (7, 100)], true, after(start, 9000), 3);
        assert_eq!(judge.won(after(start, 9001), true).len(), 3);
    }

    #[test]
    fn notices_come_one_after_the_other_and_wait_for_the_screen() {
        let start = Instant::now();
        let mut line = Line::default();
        line.waiting.extend([19, 6]);
        // A menu, then the screen is free for a moment, then for good.
        assert_eq!(line.step(start, false), Act::Nothing);
        assert_eq!(line.step(after(start, 250), true), Act::Nothing);
        assert_eq!(line.step(after(start, 500), false), Act::Nothing);
        assert_eq!(line.step(after(start, 750), true), Act::Nothing);
        assert_eq!(line.step(after(start, 1750), true), Act::Show { number: 19, again: false });
        // The map opens after a second: it goes, and comes again as the same one.
        assert_eq!(line.step(after(start, 2750), false), Act::Hide);
        assert_eq!(line.waiting, [19, 6]);
        assert_eq!(line.step(after(start, 3000), true), Act::Nothing);
        assert_eq!(line.step(after(start, 4000), true), Act::Show { number: 19, again: true });
        assert_eq!(line.step(after(start, 9000), true), Act::Nothing, "about five seconds");
        assert_eq!(line.step(after(start, 9250), true), Act::Hide);
        assert_eq!(line.step(after(start, 9500), true), Act::Nothing, "a breath between");
        assert_eq!(line.step(after(start, 10_000), true), Act::Show { number: 6, again: false });
        // Long enough to be read: it does not come back.
        assert_eq!(line.step(after(start, 13_000), false), Act::Hide);
        assert!(!line.busy());
    }

    #[test]
    fn the_worker_sleeps_while_there_is_nothing_to_say() {
        let wish = Wish { notice: false, size: 1.0, spot: Spot::Top, volume: 0 };
        let mut desk = Desk { wish, judge: Judge { open: true, ..Default::default() }, line: Line::default(), waits: None };
        assert_eq!(desk.next_look(), Some(LOOK_FOR_PLAY));
        desk.judge.open = false;
        assert_eq!(desk.next_look(), None);
        // A player without notices has the list all the same.
        let start = Instant::now();
        desk.saved(&[(20, 100)], true, start);
        assert_eq!(desk.next_look(), Some(TOGETHER));
        let notes = desk.look(start + TOGETHER, || unreachable!("nothing is to be shown"));
        assert!(notes.won.contains_key(&20) && !notes.taken_over && !desk.line.busy());
        desk.saved(&[(19, 100)], true, start);
        assert!(desk.ends(start).won.contains_key(&19) && desk.next_look().is_none());
    }
}
