//! `XIAOHU_TROPHIES` (alias `VICTORY_TROPHIES`): the title's 54 trophies on the
//! player's own PC, with a notice in the game when one is won.
//!
//! The title counts them itself, also offline. One function of build 1.0.2.1
//! ([`COUNTED`], called from one place) takes each new count into its own table:
//! its second argument is the trophy's entry there, with its number and the
//! percentage reached. That function is looked at on its way in, and only read:
//! no count of the title's is changed and none is made up. What the title goes
//! on to do with it, its online service, has no part in this.
//!
//! The counts go to the worker of `crate::achievements`, which keeps the highest
//! of each in `achievements.txt`, whatever save they came from. A trophy that
//! reaches 100 there is won. Not announced are
//! - those that come until somebody has played [`TAKE_OVER`] with the file for
//!   the first time: the save had them before;
//! - more than [`AT_ONCE`] together: that is another save, not one moment of play.
//!
//! The notice ([`Line`]) waits while something else has the screen
//! ([`in_the_way`]), and one follows the other. The worker sleeps for good while
//! there is nothing to say.
//!
//! `XIAOHU_TROPHY_SAMPLE=1` shows a few notices as a sample and takes nothing down.
//!
//! The place in the title, that the first minute is the save's, and the list of
//! names in `locales/*.json` are other projects' finds (GPL-3.0-or-later,
//! `CREDITS.md`). The code here is our own.

mod sound;

use std::collections::VecDeque;
use std::ffi::OsString;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

use xiaohu_core::switch;
use xiaohu_gpu::overlay;
use xiaohu_gpu::overlay::trophy::{Look, Metal, Size, Spot, Trophy};
use xiaohu_loader::callhook::{self, Regs};

use crate::achievements::Notes;

/// What `XIAOHU_TROPHIES` is when nobody sets it. `docs/environment-variables.md`
/// and `$TrophiesOnByDefault` in `scripts/launcher-trophies.ps1` say the same.
const ON_BY_DEFAULT: bool = false;

/// How many the title has: their numbers are 1 to this. (Its table has one entry
/// more, number 1000, for all of them.)
const COUNT: u32 = 54;

/// `(which, its entry in the title's table, flags)`: puts a new count into the
/// list the title sends off and into the one it keeps.
const COUNTED: usize = 0x220_C530;
/// Its first instructions: eight registers saved (what the hook moves), then room
/// on the stack and the reads of the entry's percentage (+0x14), count and goal.
const COUNTED_HEAD: [u8; 28] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28,
    0x44, 0x8B, 0x62, 0x14, 0x44, 0x8B, 0x7A, 0x18, 0x44, 0x8B, 0x72, 0x1C,
];
/// How much of it the hook moves.
const MOVED: usize = 12;
/// Where the title takes a trophy's number out of its entry (+0x10) to send it.
const NUMBER_READ: usize = 0x220_C1AB;
const NUMBER_READ_BYTES: [u8; 5] = [0x45, 0x8B, 0x44, 0xC6, 0x10];
const NUMBER: u64 = 0x10;
const PERCENT: u64 = 0x14;

/// `XIAOHU_TROPHY_SAMPLE` (alias `VICTORY_TROPHY_SAMPLE`): only show how it looks.
pub(crate) fn sample() -> bool {
    static SAMPLE: OnceLock<bool> = OnceLock::new();
    *SAMPLE.get_or_init(|| {
        switch::asked_either("XIAOHU_TROPHY_SAMPLE", "VICTORY_TROPHY_SAMPLE") == Some(true)
    })
}

/// Whether the title's counts are taken down.
fn wanted() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| {
        !sample()
            && switch::asked_either("XIAOHU_TROPHIES", "VICTORY_TROPHIES").unwrap_or(ON_BY_DEFAULT)
    })
}

/// The hook is in the title.
static HOOKED: AtomicBool = AtomicBool::new(false);

/// Looks at the title's own counts from now on, if the switch is on and the image
/// is build 1.0.2.1 (`blake3_hex`) with every byte as it is known.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    if !wanted() {
        return;
    }
    if !crate::vehicle::knows_build(blake3_hex) {
        tracing::warn!("trophies: not for this build of the game, none are taken down");
        return;
    }
    // SAFETY: both places lie in that build's code, which is mapped.
    let as_known = unsafe {
        *std::slice::from_raw_parts((base + COUNTED) as *const u8, COUNTED_HEAD.len())
            == COUNTED_HEAD
            && *std::slice::from_raw_parts(
                (base + NUMBER_READ) as *const u8,
                NUMBER_READ_BYTES.len(),
            ) == NUMBER_READ_BYTES
    };
    if !as_known {
        tracing::warn!("trophies: the game's code is not as it is known, none are taken down");
        return;
    }
    // SAFETY: the caller's promise; what is moved are whole instructions that name no place, and nothing jumps into them.
    match unsafe { callhook::hook_entry(base + COUNTED, &COUNTED_HEAD[..MOVED], counted) } {
        Ok(()) => {
            HOOKED.store(true, Ordering::Release);
            tracing::info!("trophies: the game's own counts are taken down (XIAOHU_TROPHIES)");
        }
        Err(e) => tracing::warn!(error = %e, "trophies: not hooked, none are taken down"),
    }
}

/// The title has a new count, on its own thread and under a lock of its own.
///
/// # Safety
/// `regs` are the registers [`COUNTED`] was called with.
unsafe extern "C" fn counted(regs: *mut Regs) {
    // SAFETY: by contract; the function itself reads the entry first of all, and the title wrote it just before.
    let (number, percent) = unsafe {
        let entry = (*regs).rdx;
        (
            ((entry + NUMBER) as *const u32).read_unaligned(),
            ((entry + PERCENT) as *const u32).read_unaligned(),
        )
    };
    if let Some((number, percent)) = news(&PASSED_ON, number, percent) {
        crate::achievements::noted(number, percent);
    }
}

type PassedOn = [AtomicU8; COUNT as usize + 1];
/// The highest percentage of each that went on to the worker in this run.
static PASSED_ON: PassedOn = [const { AtomicU8::new(0) }; COUNT as usize + 1];

/// A count worth going on: of one of the 54, and more than the last one. The
/// title may say the same again and again.
fn news(passed_on: &PassedOn, number: u32, percent: u32) -> Option<(u32, u8)> {
    if !(1..=COUNT).contains(&number) || !(1..=100).contains(&percent) {
        return None;
    }
    let percent = percent as u8;
    (passed_on[number as usize].fetch_max(percent, Ordering::Relaxed) < percent)
        .then_some((number, percent))
}

/// How the player wants the notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Wish {
    notice: bool,
    look: Look,
    /// Of its sound, 0 to 100.
    volume: u8,
}

/// The value of `name`, else of its alias `other`; an empty one counts as none.
fn value(name: &str, other: &str) -> Option<OsString> {
    [name, other]
        .into_iter()
        .filter_map(|name| std::env::var_os(name))
        .find(|v| !v.to_string_lossy().trim().is_empty())
}

impl Wish {
    fn asked() -> Wish {
        let size = value("XIAOHU_TROPHY_SIZE", "VICTORY_TROPHY_SIZE");
        let place = value("XIAOHU_TROPHY_PLACE", "VICTORY_TROPHY_PLACE");
        let volume = value("XIAOHU_TROPHY_VOLUME", "VICTORY_TROPHY_VOLUME");
        Wish {
            notice: switch::asked_either("XIAOHU_TROPHY_NOTICE", "VICTORY_TROPHY_NOTICE")
                .unwrap_or(true),
            look: Look {
                size: match switch::word_in(
                    "XIAOHU_TROPHY_SIZE",
                    size.as_deref(),
                    &["small", "normal", "large"],
                ) {
                    Some("small") => Size::Small,
                    Some("large") => Size::Large,
                    _ => Size::Normal,
                },
                spot: match switch::word_in(
                    "XIAOHU_TROPHY_PLACE",
                    place.as_deref(),
                    &["top", "top-left", "top-right", "left", "right"],
                ) {
                    Some("top-left") => Spot::TopLeft,
                    Some("top-right") => Spot::TopRight,
                    Some("left") => Spot::Left,
                    Some("right") => Spot::Right,
                    _ => Spot::Top,
                },
            },
            volume: switch::number_in::<u8>("XIAOHU_TROPHY_VOLUME", volume.as_deref())
                .unwrap_or(50)
                .min(100),
        }
    }
}

/// What the cup is made of: gold for what the title holds worth 50 points or
/// more, silver from 30 on.
fn metal(number: u32) -> Metal {
    match number {
        6 | 13 => Metal::Gold,
        14 | 16 | 24 | 29 | 30 | 39 => Metal::Silver,
        _ => Metal::Bronze,
    }
}

/// The words of a trophy in the player's language.
fn trophy(number: u32) -> Trophy {
    let word = |part: &str| {
        xiaohu_core::i18n::lookup(&format!("trophy.{number:02}.{part}"))
            .unwrap_or_default()
            .to_owned()
    };
    Trophy {
        heading: xiaohu_core::i18n::text("trophy.heading").to_owned(),
        name: word("name"),
        about: word("text"),
        metal: metal(number),
    }
}

/// How long somebody has to have played, the first time of all, until what comes
/// is new. The title says what a save has within a minute of loading it.
const TAKE_OVER: Duration = Duration::from_secs(90);
/// How often the player is looked for until then.
const LOOK_FOR_PLAY: Duration = Duration::from_secs(5);
/// More than so many together are not won but loaded.
const AT_ONCE: usize = 3;
/// "Together": with less than this between one and the next.
const TOGETHER: Duration = Duration::from_secs(2);

/// Tells what is won now from what a save had.
#[derive(Debug, Default)]
struct Judge {
    /// What a save has is still being taken over.
    open: bool,
    played: Duration,
    looked: Option<Instant>,
    /// At 100 since the last look, and when (seconds since 1970).
    fresh: Vec<(u32, u64)>,
    last: Option<Instant>,
}

impl Judge {
    /// Looks at the clock; true at the moment the taking over ends.
    fn plays(&mut self, now: Instant, plays: bool) -> bool {
        if !self.open {
            return false;
        }
        let since = self
            .looked
            .replace(now)
            .map_or(Duration::ZERO, |last| now.duration_since(last));
        if plays {
            // (A PC that slept did not play.)
            self.played += since.min(2 * LOOK_FOR_PLAY);
        }
        self.open = self.played < TAKE_OVER;
        !self.open
    }

    /// `raised` went up in the file, which was `taken_over` before.
    fn raised(&mut self, raised: &[(u32, u8)], taken_over: bool, now: Instant, unix: u64) {
        if !taken_over {
            return;
        }
        self.open = false;
        for &(number, percent) in raised {
            if percent == 100 && (1..=COUNT).contains(&number) {
                self.fresh.push((number, unix));
                self.last = Some(now);
            }
        }
    }

    /// Those won, once no more come with them; none of them when they are too many.
    fn won(&mut self, now: Instant, closing: bool) -> Vec<(u32, u64)> {
        let coming = self
            .last
            .is_some_and(|last| now.duration_since(last) < TOGETHER);
        if self.fresh.is_empty() || (coming && !closing) {
            return Vec::new();
        }
        let all = std::mem::take(&mut self.fresh);
        if all.len() > AT_ONCE {
            tracing::info!(
                count = all.len(),
                "trophies: so many together are a save's; taken over without a notice"
            );
            return Vec::new();
        }
        all
    }
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Nothing,
    /// `again`: it was there before and had to go (no second sound).
    Show {
        number: u32,
        again: bool,
    },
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
        self.free_since = if free {
            self.free_since.or(Some(now))
        } else {
            None
        };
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
        let calm = self
            .free_since
            .is_some_and(|since| now.duration_since(since) >= CALM);
        if !calm || self.rests_until.is_some_and(|until| now < until) {
            return Act::Nothing;
        }
        let Some(number) = self.waiting.pop_front() else {
            return Act::Nothing;
        };
        self.shown = Some((number, now));
        Act::Show {
            number,
            again: std::mem::take(&mut self.again),
        }
    }
}

/// What is in the way of a notice, by its name in the log: a menu, the map, a
/// cutscene, a load, Photo Mode, a film, or a scene of the camera suite.
fn in_the_way() -> Option<String> {
    let Some(signs) = crate::moment_feed::in_the_way_of_a_notice() else {
        return Some("the game cannot be read".to_owned());
    };
    if signs != 0 {
        return Some(xiaohu_gpu::guard::sign::text(signs));
    }
    let clock_stands = xiaohu_core::mod_api::mod_clock_command() >> 32 == 1;
    if clock_stands
        || xiaohu_core::mod_api::picture_filmed()
        || crate::modules::xgamesave::is_save_gate_closed()
    {
        return Some("a scene or a film of the camera suite".to_owned());
    }
    None
}

/// A notice that waits longer than this is told of in the log.
const LONG_WAIT: Duration = Duration::from_secs(60);

/// The part of the worker (`crate::achievements`) that talks to the player.
pub(crate) struct Desk {
    wish: Wish,
    judge: Judge,
    line: Line,
    /// Since when something is in the way of a notice, and whether the log has it.
    waits: Option<(Instant, bool)>,
}

/// Who tells the player, for the worker; none while nothing is taken down.
pub(crate) fn desk() -> Option<Desk> {
    if !sample() && !HOOKED.load(Ordering::Acquire) {
        return None;
    }
    let mut desk = Desk {
        wish: Wish::asked(),
        judge: Judge::default(),
        line: Line::default(),
        waits: None,
    };
    if sample() {
        desk.wish.notice = true;
        // One of each metal, for a minute or so.
        desk.line.waiting.extend([19, 14, 6].repeat(3));
        tracing::info!(
            "trophies: a few notices are shown as a sample (XIAOHU_TROPHY_SAMPLE); nothing is taken down"
        );
    } else {
        desk.judge.open = true;
    }
    Some(desk)
}

impl Desk {
    /// The file, as it was found at the start.
    pub(crate) fn begins(&mut self, taken_over: bool) {
        self.judge.open = !taken_over;
    }

    /// After what time [`Self::look`] is wanted; none: when a count comes.
    pub(crate) fn next_look(&self) -> Option<Duration> {
        if self.line.busy() {
            Some(LOOK)
        } else if !self.judge.fresh.is_empty() {
            Some(TOGETHER)
        } else if self.judge.open {
            Some(LOOK_FOR_PLAY)
        } else {
            None
        }
    }

    /// Shows and takes away what is due; what the file has to remember of it.
    /// `closing`: the game ends, and the title is not looked at any more.
    pub(crate) fn look(&mut self, now: Instant, closing: bool) -> Notes {
        let mut notes = Notes::default();
        if closing {
            notes.won.extend(self.judge.won(now, true));
            if self.line.shown.take().is_some() {
                overlay::hide_trophy();
            }
            return notes;
        }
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
        let free = why.is_none();
        if self.judge.plays(now, free) {
            notes.taken_over = true;
            tracing::info!(
                "trophies: what the save had is taken over; from now on each one won gets its notice"
            );
        }
        match self.line.step(now, free) {
            Act::Nothing => {}
            Act::Show { number, again } => self.show(number, again),
            Act::Hide => overlay::hide_trophy(),
        }
        match why {
            Some(why) if !self.line.waiting.is_empty() => {
                let (since, told) = self.waits.get_or_insert((now, false));
                if !*told && now.duration_since(*since) >= LONG_WAIT {
                    *told = true;
                    tracing::info!(why, "trophies: a notice waits until the screen is free");
                }
            }
            _ => self.waits = None,
        }
        notes
    }

    /// The file was written: `raised` went up in it.
    pub(crate) fn saved(
        &mut self,
        raised: &[(u32, u8)],
        was_taken_over: bool,
        now: Instant,
        unix: u64,
    ) {
        self.judge.raised(raised, was_taken_over, now, unix);
    }

    fn show(&self, number: u32, again: bool) {
        // (`look` takes it away; the time here is for the case that this thread is held up.)
        overlay::show_trophy(trophy(number), self.wish.look, LASTS + BETWEEN / 2);
        if !again && self.wish.volume > 0 {
            sound::play(metal(number), self.wish.volume);
        }
        tracing::info!(number, again, "trophies: notice shown");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn only_a_higher_count_of_one_of_the_54_goes_on() {
        let passed: PassedOn = [const { AtomicU8::new(0) }; COUNT as usize + 1];
        assert_eq!(news(&passed, 18, 5), Some((18, 5)));
        assert_eq!(news(&passed, 18, 5), None, "said again");
        assert_eq!(news(&passed, 18, 3), None, "another save, less far");
        assert_eq!(news(&passed, 18, 100), Some((18, 100)));
        assert_eq!(news(&passed, 54, 100), Some((54, 100)));
        for (number, percent) in [
            (0, 100),
            (55, 100),
            (1000, 100),
            (u32::MAX, 100),
            (7, 0),
            (7, 101),
            (7, u32::MAX),
        ] {
            assert_eq!(news(&passed, number, percent), None, "{number} {percent}");
        }
    }

    /// The hook's routine with registers of ours: it reads the entry and changes nothing.
    #[test]
    fn the_entry_is_only_read() {
        let mut entry = [0u32; 10];
        // (Number 1000 goes nowhere.)
        (entry[4], entry[5], entry[6], entry[7]) = (1000, 100, 1, 1);
        let before = entry;
        let mut regs = Regs {
            r11: 1,
            r10: 2,
            r9: 3,
            r8: 4,
            rdx: entry.as_mut_ptr() as u64,
            rcx: 6,
            rax: 7,
            flags: 8,
            ret: 9,
        };
        // SAFETY: `regs` and the entry are ours.
        unsafe { counted(&mut regs) };
        assert_eq!(entry, before);
        assert_eq!((regs.rcx, regs.r8, regs.ret), (6, 4, 9));
        assert_eq!((NUMBER, PERCENT), (4 * 4, 5 * 4));
    }

    #[test]
    fn what_is_moved_are_whole_instructions() {
        // Eight pushes: four with a prefix, four without; then room on the stack.
        assert!(
            COUNTED_HEAD[..8]
                .chunks(2)
                .all(|push| push[0] == 0x41 && (0x54..=0x57).contains(&push[1]))
        );
        assert!(
            COUNTED_HEAD[8..MOVED]
                .iter()
                .all(|push| (0x50..=0x57).contains(push))
        );
        assert_eq!(COUNTED_HEAD[MOVED..MOVED + 4], [0x48, 0x83, 0xEC, 0x28]);
        // The title reads both numbers from where the hook does.
        assert_eq!(u64::from(COUNTED_HEAD[19]), PERCENT);
        assert_eq!(u64::from(NUMBER_READ_BYTES[4]), NUMBER);
    }

    #[test]
    fn every_trophy_has_its_words_and_its_metal() {
        for number in 1..=COUNT {
            let t = trophy(number);
            assert!(!t.name.is_empty() && !t.about.is_empty(), "{number}");
        }
        assert!(!trophy(1).heading.is_empty() && trophy(1).heading != "trophy.heading");
        assert!(trophy(55).name.is_empty() && trophy(0).name.is_empty());
        let of = |m| (1..=COUNT).filter(|&n| metal(n) == m).count();
        assert_eq!(
            (of(Metal::Bronze), of(Metal::Silver), of(Metal::Gold)),
            (46, 6, 2)
        );
    }

    #[test]
    fn what_a_save_had_is_taken_over_in_silence() {
        let start = Instant::now();
        let mut judge = Judge {
            open: true,
            ..Default::default()
        };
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
        assert!(
            !judge.open && !judge.plays(after(start, 2_000_000), true),
            "said once"
        );
        // From here on one is won.
        judge.raised(
            &[(3, 100), (18, 60), (1000, 100)],
            true,
            after(start, 2_000_000),
            2000,
        );
        assert!(
            judge.won(after(start, 2_001_000), false).is_empty(),
            "more may come with it"
        );
        assert_eq!(judge.won(after(start, 2_002_000), false), [(3, 2000)]);
        assert!(judge.won(after(start, 2_009_000), false).is_empty(), "once");
    }

    #[test]
    fn many_together_are_another_save() {
        let start = Instant::now();
        let mut judge = Judge::default();
        judge.raised(&[(1, 100), (2, 100)], true, start, 1);
        judge.raised(&[(3, 100), (4, 100)], true, after(start, 1500), 2);
        assert!(
            judge.won(after(start, 3000), false).is_empty() && judge.fresh.len() == 4,
            "still coming"
        );
        assert!(
            judge.won(after(start, 4000), false).is_empty(),
            "four: a save's"
        );
        assert!(judge.fresh.is_empty());
        // Three can be one mission's; the end of the game does not wait for more.
        judge.raised(&[(5, 100), (6, 100), (7, 100)], true, after(start, 9000), 3);
        assert_eq!(judge.won(after(start, 9001), true).len(), 3);
    }

    #[test]
    fn notices_come_one_after_the_other_and_wait_for_the_screen() {
        let start = Instant::now();
        let mut line = Line::default();
        assert!(!line.busy());
        line.waiting.extend([19, 6]);
        // A menu, then the screen is free for a moment, then for good.
        assert_eq!(line.step(start, false), Act::Nothing);
        assert_eq!(line.step(after(start, 250), true), Act::Nothing);
        assert_eq!(line.step(after(start, 500), false), Act::Nothing);
        assert_eq!(line.step(after(start, 750), true), Act::Nothing);
        assert_eq!(
            line.step(after(start, 1750), true),
            Act::Show {
                number: 19,
                again: false
            }
        );
        // The map opens after a second: it goes, and comes again as the same one.
        assert_eq!(line.step(after(start, 2750), false), Act::Hide);
        assert_eq!(line.waiting, [19, 6]);
        assert_eq!(line.step(after(start, 3000), true), Act::Nothing);
        assert_eq!(
            line.step(after(start, 4000), true),
            Act::Show {
                number: 19,
                again: true
            }
        );
        assert_eq!(
            line.step(after(start, 9000), true),
            Act::Nothing,
            "about five seconds"
        );
        assert_eq!(line.step(after(start, 9250), true), Act::Hide);
        assert_eq!(
            line.step(after(start, 9500), true),
            Act::Nothing,
            "a breath between"
        );
        assert_eq!(
            line.step(after(start, 10_000), true),
            Act::Show {
                number: 6,
                again: false
            }
        );
        // Long enough to be read: it does not come back.
        assert_eq!(line.step(after(start, 13_000), false), Act::Hide);
        assert!(!line.busy());
    }

    #[test]
    fn the_worker_sleeps_while_there_is_nothing_to_say() {
        let mut desk = Desk {
            wish: Wish {
                notice: true,
                look: Look::default(),
                volume: 0,
            },
            judge: Judge::default(),
            line: Line::default(),
            waits: None,
        };
        assert_eq!(desk.next_look(), None);
        desk.begins(false);
        assert_eq!(desk.next_look(), Some(LOOK_FOR_PLAY));
        desk.begins(true);
        desk.saved(&[(19, 100)], true, Instant::now(), 5);
        assert_eq!(desk.next_look(), Some(TOGETHER));
        let notes = desk.look(Instant::now(), true);
        assert_eq!(notes.won.into_iter().collect::<Vec<_>>(), [(19, 5)]);
        assert_eq!(desk.next_look(), None);
        // A player without notices has the list all the same.
        desk.wish.notice = false;
        let start = Instant::now();
        desk.saved(&[(20, 100)], true, start, 6);
        let notes = desk.look(start + TOGETHER, false);
        assert!(notes.won.contains_key(&20) && !notes.taken_over && !desk.line.busy());
    }
}
