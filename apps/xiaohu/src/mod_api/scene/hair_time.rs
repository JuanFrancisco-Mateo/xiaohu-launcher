//! The time that hair and loose clothes get while the title's time is not what is shown.
//!
//! The title swings them by the step of its own clock. That is right for a world that plays. In
//! a freeze the clock stands, and so do they. But a scene of recorded people is paused, played
//! slowly or put into a film picture by picture while the title's clock runs on: their joints
//! stand or creep, and hair and clothes fell and flew on in real time.
//!
//! So the people of a scene get the scene's own time. Each of their poses says how far the scene
//! went since the one before (the upper half of its flags, in tenths of a millisecond and one
//! more, [`CUT`] for a jump). Each piece that swings gets what it has not had of that yet, however
//! many pictures the title makes meanwhile. A mod that says nothing of it: a person whose pose has
//! not changed for [`STANDS_AFTER`] stands, and any other goes by the title's clock.
//!
//! `XIAOHU_EDITOR_STILL_HAIR=0`: the title's clock for all, to compare.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Where the scene's step begins in a pose's flags, and what is left for the flags themselves.
const STEP_SHIFT: u32 = 16;
pub const FLAGS: u32 = (1 << STEP_SHIFT) - 1;
/// The scene jumped, or begins: what swings gets [`SETTLE_US`] to hang as it should.
const CUT: u32 = 0xFFFF;
const UNIT_US: u32 = 100;
const SETTLE_US: u64 = 500_000;
/// The most that is given in one go.
const GIVEN_US: u64 = 33_333;
/// A recording has 18 to 30 poses a second, so the same one twice is no pause yet.
const STANDS_AFTER: Duration = Duration::from_millis(120);
const PEOPLE: usize = super::pose::MAX_OVERRIDE_PUPPETS;
/// Hair, shirt, trousers and more of each of them.
const PIECES: usize = 1024;
/// So many entries are looked at for one piece.
const LOOKED_AT: usize = 32;

static ON: LazyLock<bool> = LazyLock::new(|| {
    std::env::var("XIAOHU_EDITOR_STILL_HAIR").as_deref().map(str::trim) != Ok("0")
});

/// `id` 0: nobody. Written where poses are staged, read by the title's workers.
struct Person {
    id: AtomicU64,
    /// The scene's time for them, counted on and on.
    clock_us: AtomicU64,
    by_the_title: AtomicBool,
}

/// A piece that swings, by its address (0: none), and how much of that time it has had.
struct Piece {
    at: AtomicU64,
    had_us: AtomicU64,
}

struct Book {
    people: [Person; PEOPLE],
    pieces: [Piece; PIECES],
}

static ALL: Book = Book::new();

impl Book {
    const fn new() -> Self {
        Self {
            people: [const {
                Person {
                    id: AtomicU64::new(0),
                    clock_us: AtomicU64::new(0),
                    by_the_title: AtomicBool::new(true),
                }
            }; PEOPLE],
            pieces: [const {
                Piece {
                    at: AtomicU64::new(0),
                    had_us: AtomicU64::new(0),
                }
            }; PIECES],
        }
    }

    fn person(&self, id: u64) -> Option<&Person> {
        self.people
            .iter()
            .find(|p| id != 0 && p.id.load(Ordering::Acquire) == id)
    }

    /// A pose of `id` is staged. `stands`: how long it has been the same.
    fn staged(&self, id: u64, pose_flags: u32, stands: Duration) {
        let person = match self.person(id) {
            Some(person) => person,
            None => {
                let free = self.people.iter().find(|p| p.id.load(Ordering::Acquire) == 0);
                let Some(free) = free else { return };
                // Whatever hangs on them has time to settle.
                free.clock_us.store(SETTLE_US, Ordering::Release);
                free.by_the_title.store(true, Ordering::Release);
                free.id.store(id, Ordering::Release);
                free
            }
        };
        let on = match pose_flags >> STEP_SHIFT {
            0 => {
                person.by_the_title.store(stands < STANDS_AFTER, Ordering::Release);
                return;
            }
            CUT => SETTLE_US,
            said => u64::from((said - 1) * UNIT_US),
        };
        person.clock_us.fetch_add(on, Ordering::AcqRel);
        person.by_the_title.store(false, Ordering::Release);
    }

    fn keep(&self, ids: impl Fn(u64) -> bool) {
        for person in &self.people {
            let id = person.id.load(Ordering::Acquire);
            if id != 0 && !ids(id) {
                person.id.store(0, Ordering::Release);
            }
        }
    }

    fn forget(&self) {
        self.keep(|_| false);
        for piece in &self.pieces {
            piece.at.store(0, Ordering::Release);
        }
    }

    /// The entry of the piece at `at`; a new one begins with `had`.
    fn piece(&self, at: u64, had: u64) -> &Piece {
        let first = ((at >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 48) as usize;
        for i in 0..LOOKED_AT {
            let piece = &self.pieces[(first + i) % PIECES];
            if piece.at.load(Ordering::Acquire) == at {
                return piece;
            }
            match piece.at.compare_exchange(0, at, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => {
                    piece.had_us.store(had, Ordering::Release);
                    return piece;
                }
                Err(there) if there == at => return piece,
                Err(_) => {}
            }
        }
        // Full here: of the pieces of people who are gone nobody tells us. One goes; if it was
        // still somebody's, it settles once more.
        let piece = &self.pieces[(first + at as usize / 16 % LOOKED_AT) % PIECES];
        piece.at.store(at, Ordering::Release);
        piece.had_us.store(had, Ordering::Release);
        piece
    }

    /// One job at a time works on a piece.
    fn seconds(&self, id: u64, at: u64) -> Option<f32> {
        let person = self.person(id)?;
        if at == 0 || person.by_the_title.load(Ordering::Acquire) {
            return None;
        }
        let clock = person.clock_us.load(Ordering::Acquire);
        let least = clock.saturating_sub(SETTLE_US);
        let piece = self.piece(at, least);
        let had = piece.had_us.load(Ordering::Acquire);
        // More than there was: the address was another's before.
        let had = if had > clock { least } else { had.max(least) };
        let now = (clock - had).min(GIVEN_US);
        piece.had_us.store(had + now, Ordering::Release);
        Some(now as f32 / 1e6)
    }
}

pub fn staged(id: u64, pose_flags: u32, stands: Duration) {
    if *ON && id != 0 {
        ALL.staged(id, pose_flags, stands);
    }
}

/// The seconds the scene went on since the pose before, as `pose_flags` say; `None`: not said.
pub fn said(pose_flags: u32) -> Option<f32> {
    match pose_flags >> STEP_SHIFT {
        0 => None,
        CUT => Some(0.0),
        said => Some(((said - 1) * UNIT_US) as f32 / 1e6),
    }
}

/// Only these are still in the scene.
pub fn keep(ids: impl Fn(u64) -> bool) {
    if *ON {
        ALL.keep(ids);
    }
}

/// The scene is over.
pub fn forget() {
    if *ON && ALL.people.iter().any(|p| p.id.load(Ordering::Acquire) != 0) {
        ALL.forget();
    }
}

/// What the piece at `at` of `id` (0: nobody of a scene) gets in place of the title's step;
/// `None`: that.
pub fn seconds(id: u64, at: usize) -> Option<f32> {
    if !*ON {
        return None;
    }
    if xiaohu_core::mod_api::mod_clock_command() >> 32 == 1 {
        return (!super::super::creep::creeps()).then_some(0.0);
    }
    ALL.seconds(id, at as u64)
}

/// Since when a pose has been the same.
#[derive(Clone, Copy, Debug)]
pub struct Since(Instant);

impl Since {
    /// `before`: of the last pose, if this one is the same.
    pub fn next(before: Option<Since>, now: Instant) -> (Self, Duration) {
        let since = before.unwrap_or(Since(now));
        (since, now.saturating_duration_since(since.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOVES: Duration = Duration::ZERO;
    const HAIR: u64 = 0x1_4000_0040;
    const SHIRT: u64 = 0x1_4000_0080;

    /// The flags of a pose `us` of the scene behind the last.
    fn step(us: u32) -> u32 {
        (us / UNIT_US + 1) << STEP_SHIFT | 1
    }

    /// After a jump each piece settles in small steps, and then stands.
    fn settled() -> Box<Book> {
        let all = Box::new(Book::new());
        all.staged(7, CUT << STEP_SHIFT, MOVES);
        for at in [HAIR, SHIRT] {
            let mut sum = 0.0;
            for _ in 0..40 {
                let now = all.seconds(7, at).unwrap();
                assert!(now <= 0.0334);
                sum += now;
            }
            assert!((sum - 0.5).abs() < 1e-3, "{sum}");
            assert_eq!(all.seconds(7, at), Some(0.0));
        }
        all
    }

    #[test]
    fn a_paused_scene_gives_no_time_and_a_slow_one_little() {
        let all = settled();
        all.staged(7, step(16_700), MOVES);
        for at in [HAIR, SHIRT] {
            assert!((all.seconds(7, at).unwrap() - 0.0167).abs() < 1e-6);
            // The title makes more pictures than the film: given once.
            assert_eq!(all.seconds(7, at), Some(0.0));
        }
        all.staged(7, step(0), MOVES);
        assert_eq!(all.seconds(7, HAIR), Some(0.0));
        // 5 percent of a picture of 16.7 ms.
        all.staged(7, step(800), MOVES);
        assert!((all.seconds(7, HAIR).unwrap() - 0.0008).abs() < 1e-6);
        assert_eq!(all.seconds(8, HAIR), None);
        assert_eq!(all.seconds(0, HAIR), None);
    }

    #[test]
    fn without_a_word_of_the_scenes_time_only_a_pose_that_stands_stops_it() {
        let all = Box::new(Book::new());
        for (stands, by_the_title) in [(0, true), (60, true), (120, false), (0, true)] {
            all.staged(7, 1, Duration::from_millis(stands));
            assert_eq!(all.seconds(7, HAIR).is_none(), by_the_title);
        }
    }

    #[test]
    fn an_address_used_again_settles_and_a_full_book_still_takes_everybody() {
        let all = settled();
        all.keep(|_| false);
        all.staged(9, step(0), MOVES);
        assert!(all.seconds(9, HAIR).unwrap() > 0.0);
        for at in 1..=4 * PIECES as u64 {
            assert!(all.seconds(9, at << 8).is_some());
        }
        // After many people came and went: a paused scene still gives the new ones no time.
        for _ in 0..40 {
            all.seconds(9, 0xFFFF_0000);
        }
        assert_eq!(all.seconds(9, 0xFFFF_0000), Some(0.0));
        all.forget();
        for id in 1..=PEOPLE as u64 + 1 {
            all.staged(id, step(0), MOVES);
        }
        assert!(all.seconds(1, HAIR).is_some());
        assert_eq!(all.seconds(PEOPLE as u64 + 1, HAIR), None);
    }
}
