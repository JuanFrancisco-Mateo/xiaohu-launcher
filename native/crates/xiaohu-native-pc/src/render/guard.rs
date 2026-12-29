//! What happens when the card's memory is full (`docs/PC_RENDER.md`, "A full card").
//!
//! Once there is more on the card than Windows gives us, Windows moves some of it into ordinary memory, and a frame that needs that takes many times as
//! long. So whoever can do with less gives some back before that, in this order: what is only kept for later ([`super::files`]); textures of less detail
//! ([`crate::system`], `streamed`); and at last the generated pictures, which take 270 to 530 MiB. They come back by themselves when there is room.
//!
//! None of this does anything on a card with room. `XIAOHU_NATIVE_CARD_GUARD=0`: only what cards of less than 10 GiB have besides.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

const MIB: u64 = 1 << 20;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::system::ram::on("XIAOHU_NATIVE_CARD_GUARD"))
}

// ---- What Windows gives us -----------------------------------------------------------------------------------------------------------------

/// What Windows gives goes up and down by some 50 MiB all the time: the mean of the last frames' answers counts.
struct Steady {
    last: [u64; Steady::MANY],
    n: usize,
    at: usize,
}

impl Steady {
    const MANY: usize = 32;

    const fn new() -> Steady {
        Steady { last: [0; Self::MANY], n: 0, at: 0 }
    }

    fn mean(&self) -> u64 {
        self.last[..self.n].iter().sum::<u64>() / (self.n as u64).max(1)
    }

    /// (Another program that takes or leaves much of the card counts at once.)
    fn is(&mut self, now: u64) -> u64 {
        if now == 0 {
            return self.mean();
        }
        if self.n > 0 && self.mean().abs_diff(now) > self.mean() / 16 {
            *self = Self::new();
        }
        self.last[self.at] = now;
        self.at = (self.at + 1) % Self::MANY;
        self.n = (self.n + 1).min(Self::MANY);
        self.mean()
    }
}

static STEADY: Mutex<Steady> = Mutex::new(Steady::new());
/// Its last answer. 0: nobody asked yet.
static GIVEN: AtomicU64 = AtomicU64::new(0);

/// What we may have of the card, where Windows says `now`.
pub(super) fn given(now: u64) -> u64 {
    match GIVEN.load(Relaxed) {
        0 => now,
        steady => steady,
    }
}

/// How much more has to be free than what makes the card short of memory before it is no longer so. (Else it would be short in every other frame, and
/// heaps go back and come anew. But textures that are only kept fill the card up to its last gigabyte, less what is free in their heaps
/// ([`super::files`]): it has to be over well before that.)
const BETWEEN: u64 = 64 * MIB;

/// Whether the card is short of memory with `free` bytes left, when that begins below `line`; `was`: whether it was.
pub(super) fn is_short(free: u64, line: u64, was: bool) -> bool {
    free < line + if was && on() { BETWEEN } else { 0 }
}

// ---- The generated pictures ----------------------------------------------------------------------------------------------------------------

/// So far beyond what Windows gives us, and for so long, before they go. (A player's 8 GB card ran on without harm at 105 MiB beyond.)
const OVER: u64 = 128 * MIB;
const OVER_FOR: u64 = 10_000;
/// The rest after that, in milliseconds, doubled up to so many times when they had been back for less than so long: making them anew takes the driver a
/// third of a second.
const REST: u64 = 30_000;
const DOUBLED: u32 = 4;
const SOON: u64 = 120_000;
/// How long there has to have been room.
const ROOMY: u64 = 5_000;
/// The same while Windows still has more than a little of ours outside: that comes back first.
const ROOMY_OUTSIDE: u64 = 60_000;
/// When what they left behind is read off the card, and what is believed of it (or a quarter more than by their size, if that is more).
const FREED: std::ops::Range<u64> = 3_000..10_000;
const MOST: u64 = 768 * MIB;
/// What they take at the least where nobody knows better.
const TAKE: u64 = 384 * MIB;

/// What the generated pictures are like that were made last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Like {
    /// Pixels of one, and bytes of a pixel.
    pub(super) pixels: u64,
    pub(super) texel: u64,
    /// Bytes of the interface beside each frame's.
    pub(super) over: u64,
    /// DLSS makes them, which has much memory of its own.
    pub(super) dlss: bool,
}

static LIKE: Mutex<Like> = Mutex::new(Like { pixels: 0, texel: 0, over: 0, dlss: false });

pub(super) fn they_are(like: Like) {
    *LIKE.lock().unwrap_or_else(PoisonError::into_inner) = like;
}

impl Like {
    /// What `each` to a frame take: four frames' own pictures, their generated ones and their interface; and what DLSS has besides, by what an RTX 5080 gave back at
    /// 3840x2160 and an RTX 4070 at less.
    fn takes(&self, each: u32) -> u64 {
        let own = if self.dlss && self.pixels > 0 { 96 * MIB + 48 * self.pixels } else { 0 };
        4 * (self.pixels * self.texel * (1 + u64::from(each)) + self.over) + own
    }
}

/// What one look finds, in bytes.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    used: u64,
    room: u64,
    /// Of what is used: textures nobody shows, which give way when they are asked to ([`Aside::wants`]).
    kept: u64,
    /// Ours that Windows has moved out.
    outside: u64,
    /// What the pictures take by their size.
    by_size: u64,
}

/// Whether generated pictures stand aside for want of memory. (The times are milliseconds.)
#[derive(Debug, Default)]
struct Aside {
    away: bool,
    over: Option<u64>,
    until: u64,
    roomy: Option<u64>,
    back: Option<u64>,
    times: u32,
    /// When they went and what was in use then, and what that freed.
    gave: Option<(u64, u64)>,
    freed: u64,
    /// What they took by their size when they went.
    was: u64,
    /// So much is to be free for them, if others make room.
    wants: Option<u64>,
}

impl Aside {
    /// So much has to be free before they come back: what they left behind, more or less by what is asked for now, and as much more as they may be over
    /// before they go. (With less they would be back in the same want of room, and making them anew takes a quarter of a second each time.)
    fn takes(&self, by_size: u64) -> u64 {
        let est = by_size.max(TAKE);
        OVER + if self.freed == 0 { est } else { (self.freed + est).saturating_sub(self.was).max(by_size).max(TAKE * 3 / 4) }
    }

    /// One look. Whether they are away.
    fn look(&mut self, now: u64, Seen { used, room, kept, outside, by_size }: Seen) -> bool {
        self.wants = None;
        if room == 0 {
            return self.away;
        }
        if !self.away {
            if used <= room + OVER {
                self.over = None;
            } else if now - *self.over.get_or_insert(now) >= OVER_FOR {
                if self.back.is_none_or(|back| now - back >= SOON) {
                    self.times = 0;
                }
                (self.away, self.over, self.roomy) = (true, None, None);
                self.until = now + (REST << self.times);
                self.times = (self.times + 1).min(DOUBLED);
                self.gave = Some((now, used));
                self.was = by_size.max(TAKE);
            }
            return self.away;
        }
        if let Some((at, had)) = self.gave
            && now - at >= FREED.start
        {
            self.gave = None;
            if FREED.contains(&(now - at)) {
                self.freed = had.saturating_sub(used).min(MOST.max(self.was / 4 * 5));
            }
        }
        let (free, takes) = (room.saturating_sub(used), self.takes(by_size));
        let roomy = if outside < super::strayed::WORTH_A_WORD { ROOMY } else { ROOMY_OUTSIDE };
        if now >= self.until && free + kept >= takes {
            self.wants = Some(takes);
        }
        if now < self.until || free < takes {
            self.roomy = None;
        } else if now - *self.roomy.get_or_insert(now) >= roomy {
            (self.away, self.back, self.wants) = (false, Some(now), None);
        }
        self.away
    }
}

/// None: nobody makes any.
static ASIDE: Mutex<Option<Aside>> = Mutex::new(None);
/// When that was looked at last.
static LOOKED: AtomicU64 = AtomicU64::new(0);
static AWAY: AtomicBool = AtomicBool::new(false);

/// Whether generated pictures give their memory to the rest of the game now.
pub(super) fn stands_aside() -> bool {
    AWAY.load(Relaxed)
}

/// Why there are none meanwhile.
pub(super) const WHY: &str = "the card's memory is full; they come back by themselves when there is room (less detail of textures, or a lower resolution, makes some)";

fn clock() -> u64 {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    BEGAN.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// A frame ended. `raw`: what is in use of the card and what Windows gives us of it; `generates`: whether there are generated pictures, or would be if the
/// card had room; `kept`: the bytes of textures nobody shows, and who has them leave so much free.
pub(super) fn frame(raw: Option<[u64; 2]>, generates: fn() -> bool, (kept, leave): (fn() -> u64, fn(u64))) {
    const OFTEN: u64 = 250;
    if !on() {
        return;
    }
    let Some([used, room]) = raw else { return };
    GIVEN.store(STEADY.lock().unwrap_or_else(PoisonError::into_inner).is(room), Relaxed);
    let now = clock();
    let last = LOOKED.load(Relaxed);
    if now < last + OFTEN || LOOKED.compare_exchange(last, now, Relaxed, Relaxed).is_err() {
        return;
    }
    let generates = generates();
    let mut aside = ASIDE.lock().unwrap_or_else(PoisonError::into_inner);
    if !generates {
        if aside.take().is_some() {
            AWAY.store(false, Relaxed);
            leave(0);
        }
        return;
    }
    let is = aside.get_or_insert_with(Aside::default);
    let room = super::limit::of(given(room));
    let was = is.away;
    let by_size = LIKE.lock().unwrap_or_else(PoisonError::into_inner).takes(super::generate::times_to_be() - 1);
    let away = is.look(now, Seen { used, room, kept: if was { kept() } else { 0 }, outside: super::strayed::bytes(), by_size });
    leave(is.wants.unwrap_or(0));
    if away != was {
        AWAY.store(away, Relaxed);
        let [used, room, takes] = [used, room, is.takes(by_size)].map(|bytes| bytes >> 20);
        if away {
            tracing::warn!("PC renderer: the card is full ({used} of {room} MiB): frame generation gives its memory back for now, and comes back with {takes} MiB free");
        } else {
            tracing::info!("PC renderer: {used} of {room} MiB of the card are in use: there is room for frame generation again ({takes} MiB)");
        }
    }
}

// ---- Textures on a card with 10 GiB and more ------------------------------------------------------------------------------------------------

/// So much is free at the least on a full card before textures lose detail.
const FREE: u64 = 256 * MIB;

/// What is left of the card until they do; below nought: what is over.
pub(super) fn left([used, room]: [u64; 2]) -> i64 {
    room as i64 - FREE as i64 - used as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_waves_of_what_windows_gives_do_not_count_and_a_step_does() {
        let mut steady = Steady::new();
        assert_eq!((steady.is(0), steady.is(7_000 * MIB)), (0, 7_000 * MIB));
        for i in 0..100 {
            let is = steady.is((7_000 + if i % 2 == 0 { 40 } else { 0 }) * MIB);
            assert!(is.abs_diff(7_020 * MIB) <= 20 * MIB, "{}", is >> 20);
        }
        assert_eq!(steady.is(5_000 * MIB), 5_000 * MIB, "another program took much");
        assert_eq!(steady.is(0), 5_000 * MIB, "no answer");
    }

    #[test]
    fn a_card_is_short_until_there_is_some_more() {
        let line = 768 * MIB;
        assert!(is_short(700 * MIB, line, false) && is_short(800 * MIB, line, true));
        assert!(!is_short(800 * MIB, line, false) && !is_short(832 * MIB, line, true));
    }

    /// The title's use without generated pictures by the second, in MiB; they take `takes`. How often they went, and the seconds they were there.
    fn play(aside: &mut Aside, from: u64, takes: u64, seconds: u64, title: impl Fn(u64) -> u64) -> (u32, u64) {
        const ROOM: u64 = 7_083;
        let (mut went, mut there) = (0, 0);
        for quarter in 0..seconds * 4 {
            let was = aside.away;
            let used = title(quarter / 4) + if was { 0 } else { takes };
            let away = aside.look(from + quarter * 250, Seen { used: used * MIB, room: ROOM * MIB, ..Seen::default() });
            went += u32::from(away && !was);
            there += u64::from(!away);
        }
        (went, there / 4)
    }

    #[test]
    fn they_go_only_when_the_card_is_too_full_for_long() {
        assert_eq!(play(&mut Aside::default(), 1_000, 300, 600, |_| 6_700), (0, 600));
        // Up to 128 MiB beyond, or for less than ten seconds.
        assert_eq!(play(&mut Aside::default(), 1_000, 300, 600, |_| 6_900), (0, 600));
        assert_eq!(play(&mut Aside::default(), 1_000, 300, 600, |s| if s % 60 < 8 { 7_100 } else { 6_700 }), (0, 600));
        assert_eq!(play(&mut Aside::default(), 1_000, 300, 60, |_| 6_950), (1, 10));
    }

    #[test]
    fn they_come_back_when_there_is_room_and_not_again_and_again() {
        let mut aside = Aside::default();
        assert_eq!(play(&mut aside, 1_000, 300, 60, |_| 6_950).0, 1);
        assert_eq!(aside.freed, 300 * MIB);
        // A quieter place: back after five seconds.
        let (went, there) = play(&mut aside, 61_000, 300, 60, |_| 6_600);
        assert!(went == 0 && (54..=55).contains(&there), "{there}");
        // Full for twenty seconds of each minute, for an hour.
        let (went, _) = play(&mut Aside::default(), 1_000, 300, 3_600, |s| if s % 60 < 40 { 6_600 } else { 7_000 });
        assert!((1..=12).contains(&went), "{went}");
        // They take more than is free without them: once, and not for ever.
        assert_eq!(play(&mut Aside::default(), 1_000, 530, 3_600, |_| 6_693).0, 1);
    }

    /// As an RTX 5080 had it at 3840x2160: with 882 MiB free they came back to 857 MiB of their own, and Windows moved things out at once.
    #[test]
    fn they_come_back_only_with_room_to_spare_and_little_outside() {
        let like = Like { pixels: 3840 * 2160, texel: 4, over: 3840 * 2160 * 4, dlss: true };
        let by_size = like.takes(1);
        assert!((840..=870).contains(&(by_size >> 20)) && (1_340..=1_400).contains(&(like.takes(5) >> 20)), "{} {}", by_size >> 20, like.takes(5) >> 20);
        assert_eq!(Like::default().takes(3), 0);
        let mut aside = Aside::default();
        let mut now = 0;
        // So many seconds with so much used, kept and outside of 15,005 MiB. Whether they are away then, and how much they want free.
        let mut on = |aside: &mut Aside, seconds: u64, [used, kept, outside]: [u64; 3], by_size: u64| {
            for _ in 0..seconds * 4 {
                now += 250;
                aside.look(now, Seen { used: used * MIB, room: 15_005 * MIB, kept: kept * MIB, outside: outside * MIB, by_size });
            }
            (aside.away, aside.wants.map(|bytes| bytes >> 20))
        };
        assert_eq!(on(&mut aside, 11, [15_200, 0, 0], by_size), (true, None));
        assert_eq!(on(&mut aside, 40, [14_343, 0, 0], by_size), (true, None));
        assert_eq!((aside.freed >> 20, aside.takes(by_size) >> 20), (857, 985));
        assert_eq!(on(&mut aside, 60, [14_123, 0, 0], by_size), (true, None), "882 MiB are too few");
        // Textures nobody shows are asked to make room, and only what is free then counts.
        assert_eq!(on(&mut aside, 60, [14_123, 200, 0], by_size), (true, Some(985)));
        assert_eq!(on(&mut aside, 6, [14_000, 77, 0], by_size), (false, None));
        // Again, and Windows still has some of ours: a minute, not for ever.
        assert!(on(&mut aside, 11, [15_200, 0, 0], by_size).0 && on(&mut aside, 100, [14_343, 0, 0], by_size).0);
        assert!(on(&mut aside, 30, [13_900, 0, 167], by_size).0);
        assert!(!on(&mut aside, 31, [13_900, 0, 167], by_size).0);
        // More of them are asked for meanwhile: they want so much more.
        assert!(on(&mut aside, 11, [15_200, 0, 0], by_size).0);
        assert!(aside.takes(like.takes(5)) >= aside.takes(by_size) + 500 * MIB);
        // Concurrent streaming during the FREED window hides what they left: takes never drops below OVER + by_size.
        let six = like.takes(5);
        let mut streamed = Aside::default();
        let mut t = 0;
        for _ in 0..44 {
            t += 250;
            streamed.look(t, Seen { used: 15_200 * MIB, room: 15_005 * MIB, by_size: six, ..Seen::default() });
        }
        streamed.look(t + 4_000, Seen { used: 15_190 * MIB, room: 15_005 * MIB, by_size: six, ..Seen::default() });
        assert!(streamed.freed == 10 * MIB && streamed.takes(six) >= OVER + six, "{}", streamed.takes(six) >> 20);
    }

    #[test]
    fn textures_lose_detail_only_on_a_full_card() {
        assert!(left([10_000 * MIB, 11_000 * MIB]) > 0 && left([10_800 * MIB, 11_000 * MIB]) < 0);
    }
}
