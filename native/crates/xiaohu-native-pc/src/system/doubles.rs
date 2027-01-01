//! What is streamed for the card lies there and in the PC's memory ("Memory goes back" in docs/PC_SYSTEM.md, part `cold_doubles`).
//!
//! The engine has the corners and indices of its models read into the pool ([`super::streamed`]), and the renderer copies them to the card at the same address.
//! From then on hardly anybody reads the first copy, but it stays in the game's working set as long as the model is there. While the PC is short of memory these
//! pages leave the working set, a few at a time ([`super::trim::take`]). What is in them stays: Windows has them until it needs the room and writes them down
//! then, and whoever does read one again (the engine makes another buffer over the same bytes) has it back, a page at a time. So nothing has to be known about
//! who reads them, and nothing can be missing. What Windows has promised (the commit) does not get less.
//!
//! **Nothing leaves that somebody is about to read, and nothing leaves twice.** Once Windows has written a page down, reading it again waits for the drive, on
//! the thread that reads. So:
//! 1. A chunk leaves when it has been in the pool for [`OLD`] seconds, not before: until then the drive's threads fill it, the renderer copies it and the rays'
//!    structures are made of it. (The pool writes down when each came, [`streamed::OfTheCard::born`].)
//! 2. A chunk leaves once. What somebody reads of it after that comes back and stays, for as long as the chunk is there ([`Book`]).
//! 3. In each round the log says how much of what went before is there again: if that is most of it, the part is worth nothing.
use std::collections::HashMap;
use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use super::{ram, streamed, trim};
use crate::engine::parts::COLD_DOUBLES;

const GIB: u64 = 1 << 30;
/// So many bytes at a time, and so long between: as for the driver's files.
const AT_A_TIME: usize = 4 << 20;
const BETWEEN: Duration = Duration::from_millis(16);
/// So long after a look at which nothing went: the pool's lock and Windows' own are others' as well.
const PAUSE: Duration = Duration::from_millis(1);
/// After all of them were looked at it begins again so much later: for what was streamed since.
const REST: Duration = Duration::from_secs(60);
const LOOKS: Duration = Duration::from_secs(1);
/// For so many seconds a chunk is left alone after it came. (The seconds are counted here, once in each, and a look takes up to one: so a minute at the least.)
const OLD: u32 = 90;

/// Rounds that came to an end; bytes that went in the last one, and since the start.
static ROUNDS: AtomicU64 = AtomicU64::new(0);
static LAST: AtomicU64 = AtomicU64::new(0);
static WENT: AtomicU64 = AtomicU64::new(0);
/// Of the chunks that went before the last round and were still in use in it: their bytes, and how many of those were in the working set again.
static AWAY: AtomicU64 = AtomicU64::new(0);
static AGAIN: AtomicU64 = AtomicU64::new(0);

/// Whether the PC is short enough of memory for it: with less than a quarter free, 4 GiB at the least and 8 at the most. (Sooner than for the driver's files:
/// Windows needs a while to write down what it is given.) `on`: it was so the last time, and goes on until there is some more room.
fn short(total: u64, free: u64, on: bool) -> bool {
    free < (total / 4).clamp(4 * GIB, 8 * GIB) + if on { GIB } else { 0 }
}

/// What is done with a chunk at a look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    /// It leaves the working set, this once.
    Goes,
    /// It went before.
    Went,
    /// It came too short a time ago.
    Stays,
}

/// The chunks that went: by their first page in the pool, the second they came in (what came there later is another chunk) and the round they were seen in last.
#[derive(Default)]
struct Book {
    went: HashMap<u32, (u32, u32)>,
    round: u32,
}

impl Book {
    /// What is done with the chunk at `page` that came in second `born`, now that it is second `now`.
    fn does(&mut self, page: u32, born: u32, now: u32) -> Does {
        let before = self.went.get(&page).is_some_and(|&(its, _)| its == born);
        if !before && now.saturating_sub(born) < OLD {
            return Does::Stays;
        }
        self.went.insert(page, (born, self.round));
        if before { Does::Went } else { Does::Goes }
    }

    /// All chunks were looked at: those that were not among them are gone.
    fn round_ends(&mut self) {
        let round = self.round;
        self.went.retain(|_, (_, seen)| *seen == round);
        self.round += 1;
    }
}

/// Whether the part is in place: for whoever makes the pool, which writes down when a chunk came only then. (Not under Wine, where nothing leaves a working set
/// this way.)
pub(super) fn in_place() -> bool {
    let _ = COLD_DOUBLES.on();
    COLD_DOUBLES.is_in_place() && !crate::panels::on_wine()
}

/// The pool is there. (Without the part no thread is.)
pub(super) fn begin() {
    static THREAD: Once = Once::new();
    if !in_place() {
        return;
    }
    THREAD.call_once(|| {
        if let Err(e) = std::thread::Builder::new().name("pc-doubles".into()).spawn(work) {
            tracing::warn!("system: what the card has a copy of stays in memory: {e}");
        }
    });
}

fn work() {
    let began = Instant::now();
    let (mut book, mut on) = (Book::default(), false);
    let mut rests: Option<Instant> = None;
    // Where the round under way goes on; what went in it; of what went before it, how much is still in use and how much of that is there again.
    let (mut from, mut went, mut away, mut again) = (0, 0, 0, 0);
    loop {
        std::thread::sleep(LOOKS);
        // (The pool hears each second which one it is, also while nothing goes: by that it knows how old a chunk is.)
        let now = began.elapsed().as_secs() as u32;
        streamed::time_is(now);
        on = COLD_DOUBLES.works() && ram::now().is_some_and(|ram| short(ram.all, ram.free, on));
        if rests.is_some_and(|since| since.elapsed() < REST) {
            continue;
        }
        let looks = Instant::now();
        while on && looks.elapsed() < LOOKS {
            let (chunks, next) = streamed::of_the_card(from, AT_A_TIME, now);
            let mut taken = 0;
            for chunk in chunks {
                match book.does(chunk.page, chunk.born, now) {
                    Does::Goes => taken += trim::take(chunk.at, chunk.bytes),
                    Does::Went => {
                        away += chunk.bytes as u64;
                        again += trim::there(chunk.at, chunk.bytes);
                    }
                    Does::Stays => {}
                }
            }
            went += taken;
            WENT.fetch_add(taken, Relaxed);
            let Some(next) = next else {
                book.round_ends();
                LAST.store(went, Relaxed);
                AWAY.store(away, Relaxed);
                AGAIN.store(again, Relaxed);
                ROUNDS.fetch_add(1, Relaxed);
                (from, went, away, again) = (0, 0, 0, 0);
                rests = Some(Instant::now());
                break;
            };
            from = next;
            std::thread::sleep(if taken > 0 { BETWEEN } else { PAUSE });
        }
    }
}

/// For the log; nothing without the part. (What is there again is what somebody read after it went: that much was taken in vain.)
pub(super) fn line() -> String {
    if !COLD_DOUBLES.is_in_place() {
        return String::new();
    }
    let mib = |bytes: &AtomicU64| bytes.load(Relaxed) >> 20;
    format!(
        "; what the card has a copy of: {} MiB left the working set, {} of them in the last of {} rounds; of {} MiB that went before it and are still in use {} are \
         there again",
        mib(&WENT),
        mib(&LAST),
        ROUNDS.load(Relaxed),
        mib(&AWAY),
        mib(&AGAIN)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_begins_where_memory_is_short_and_goes_on_a_little() {
        let of = |total: u64, free: u64, on| short(total * GIB, free * GIB, on);
        assert_eq!([of(16, 3, false), of(16, 4, false), of(16, 4, true), of(16, 5, true)], [true, false, true, false]);
        assert_eq!([of(32, 7, false), of(32, 8, false), of(8, 3, false), of(128, 9, false), of(128, 7, false)], [true, false, true, false, true]);
    }

    #[test]
    fn a_chunk_leaves_once_and_not_while_it_is_new() {
        let mut book = Book::default();
        // One that came in second 100 stays until it is old enough, goes then, and never again.
        assert_eq!([100, 100 + OLD - 1, 100 + OLD, 100 + OLD + 1, 5000].map(|now| book.does(7, 100, now)), [Does::Stays, Does::Stays, Does::Goes, Does::Went, Does::Went]);
        // (Before the clock had gone on: it is not older than nothing.)
        assert_eq!(book.does(8, 100, 50), Does::Stays);
        // Another one at the same place is another chunk: new, then old enough once.
        assert_eq!([5001, 5000 + OLD, 5001 + OLD].map(|now| book.does(7, 5000, now)), [Does::Stays, Does::Goes, Does::Went]);
        // What a round does not see is forgotten: a chunk that comes to its place with the same second is taken for new.
        assert_eq!(book.does(9, 0, OLD), Does::Goes);
        book.round_ends();
        assert_eq!((book.does(9, 0, OLD + 1), book.went.len()), (Does::Went, 2));
        book.round_ends();
        assert_eq!(book.went.len(), 1);
        book.round_ends();
        assert!(book.went.is_empty() && book.does(9, 0, OLD + 2) == Does::Goes);
    }
}
