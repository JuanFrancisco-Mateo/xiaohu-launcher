//! Views of buffers that draws describe themselves, kept from frame to frame ([`crate::engine::parts::KEPT_VIEWS`]).
//!
//! A draw's own view of a buffer took a slot of the ring each time: two views written, a shift, a stride. Most of them show in every frame what they
//! showed in the last one. Here such a view has a place with a slot of its own, found again by what it shows ([`KeptViews::slot`]), and nothing is written
//! for it but the first time.
//!
//! What a place shows may change only when no list can name its slot any more. A list names it only behind a look here, and each look stamps the place
//! with the frame of the views; a place goes to another view [`AGE`] of those frames after its last stamp, and never while frames count by their number
//! alone ([`super::ends`]). That is the rule of everything that goes back by the number of frames: a frame counts once the card is through with what was
//! begun three before it, and the list that looked was begun before its look. (The recorder keeps the slot no longer than its list: a table's cells are
//! looked up anew in each.)
//!
//! Nobody waits here. Who finds no place takes a slot of the ring, as ever; two threads that want the same view at once may make it twice.

use std::sync::atomic::{AtomicU64, Ordering::AcqRel, Ordering::Acquire, Ordering::Relaxed, Ordering::Release, fence};

use super::apart::Apart;

const SETS: usize = 2048;
const WAYS: usize = 4;
/// So many views are kept at the most, each in a slot.
pub(super) const PLACES: u32 = (SETS * WAYS) as u32;
/// So many frames after its last use a place may show another view: as long as anything is kept that a slot showed.
pub(super) const AGE: u64 = super::views::FRAMES;
/// A place's state: nothing, somebody is writing it, or (from [`FIRST`] on) the frame of its last use, counted from there.
const EMPTY: u64 = 0;
const BUSY: u64 = 1;
const FIRST: u64 = 2;

/// (Two on a line of the processor's cache, a set on two.)
#[derive(Default)]
struct Place {
    state: AtomicU64,
    key: [AtomicU64; 3],
}

pub(super) struct KeptViews {
    /// The slot of the first place.
    first: u32,
    places: Box<[Place]>,
    found: Apart,
    made: Apart,
    /// Views that got no place (all four they could have were in use), that could not be shown, and that are not kept at all (the frames' data).
    full: Apart,
    failed: Apart,
    left: Apart,
}

impl KeptViews {
    pub(super) fn new(first: u32) -> Self {
        let places = (0..PLACES).map(|_| Place::default()).collect();
        Self { first, places, found: Apart::default(), made: Apart::default(), full: Apart::default(), failed: Apart::default(), left: Apart::default() }
    }

    /// The slot that shows what `key` stands for in frame `now` of the views, written by `write` if no place has it yet (`false`: it cannot be shown, and
    /// the slot is nobody's). `may_go`: places that were not used for [`AGE`] frames may go to others. `None`: there is no place for it now.
    ///
    /// Whoever gets a slot may name it in the list he has open, and in no later one.
    pub(super) fn slot(&self, key: [u64; 3], now: u64, may_go: bool, write: impl FnOnce(u32) -> bool) -> Option<u32> {
        let stamp = now + FIRST;
        let mixed = (key[0] ^ key[1].rotate_left(29) ^ key[2].rotate_left(47)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let from = (mixed >> 32) as usize % SETS * WAYS;
        // The one that was used longest ago, or never.
        let mut oldest: Option<(u64, usize)> = None;
        for at in from..from + WAYS {
            let p = &self.places[at];
            loop {
                let was = p.state.load(Acquire);
                if was < FIRST || p.key.iter().zip(&key).any(|(a, b)| a.load(Relaxed) != *b) {
                    if was != BUSY && oldest.is_none_or(|(least, _)| was < least) {
                        oldest = Some((was, at));
                    }
                    break;
                }
                // The key was read whole only if the state is still the same: a place that went to another view was busy since, and has a later frame.
                // (A frame that is as late already is not written again: so the threads that find a place only read its line.)
                fence(Acquire);
                let same = if was >= stamp { p.state.load(Relaxed) == was } else { p.state.compare_exchange(was, stamp, AcqRel, Relaxed).is_ok() };
                if same {
                    self.found.fetch_add(1, Relaxed);
                    return Some(self.first + at as u32);
                }
            }
        }
        let free = oldest.filter(|&(was, _)| was == EMPTY || may_go && was.saturating_add(AGE) <= stamp);
        let Some((_, at)) = free.filter(|&(was, at)| self.places[at].state.compare_exchange(was, BUSY, AcqRel, Relaxed).is_ok()) else {
            self.full.fetch_add(1, Relaxed);
            return None;
        };
        let p = &self.places[at];
        fence(Release);
        p.key.iter().zip(key).for_each(|(to, word)| to.store(word, Relaxed));
        let slot = self.first + at as u32;
        let there = write(slot);
        // (A locked exchange: what was written into the card's memory has left this processor before another thread can find the place, and name the
        // slot in a list.)
        p.state.swap(if there { stamp } else { EMPTY }, AcqRel);
        let count = if there { &self.made } else { &self.failed };
        count.fetch_add(1, Relaxed);
        there.then_some(slot)
    }

    /// A view is not kept: it is one of the frames' data, which lies elsewhere in the next one.
    #[inline]
    pub(super) fn left_out(&self) {
        self.left.fetch_add(1, Relaxed);
    }

    pub(super) fn line(&self) -> String {
        let [found, made, full, failed, left] = [&self.found, &self.made, &self.full, &self.failed, &self.left].map(|n| n.load(Relaxed));
        let in_use = self.places.iter().filter(|p| p.state.load(Relaxed) >= FIRST).count();
        format!(
            "; views of draws kept from frame to frame: {found} found, {made} made, {full} without a place, {failed} that could not be shown, {left} of \
             the frames' data not kept; {in_use} of {PLACES} places have one"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_goes_to_another_view_only_when_no_list_reads_it() {
        let k = KeptViews::new(1000);
        let never = |_: u32| -> bool { panic!("it is there") };
        let one = k.slot([7, 8, 9], 0, true, |_| true).expect("a place");
        assert!((1000..1000 + PLACES).contains(&one));
        assert_eq!(k.slot([7, 8, 9], 3, true, never), Some(one));
        // A look with an older frame finds it, and leaves the later one.
        assert_eq!(k.slot([7, 8, 9], 1, true, never), Some(one));
        // Another view has another slot, and one that differs in any word.
        let others = [[7, 8, 10], [7, 9, 9], [8, 8, 9]].map(|key| k.slot(key, 3, true, |_| true).expect("a place"));
        assert!(others.iter().all(|slot| *slot != one) && others[0] != others[1] && others[1] != others[2] && others[0] != others[2]);
        // Until the place of the first is wanted by others it stays: in use since frame 3, for so many frames; and for good while frames only count.
        let fill = |now, may_go| (0..200_000u64).filter_map(|n| k.slot([n << 8, 1, 1], now, may_go, |_| true)).any(|slot| slot == one);
        assert!(!fill(3 + AGE - 1, true) && !fill(3 + 3 * AGE, false));
        assert_eq!(k.slot([7, 8, 9], 3 + AGE - 1, true, never), Some(one));
        assert!(!fill(3 + 2 * AGE - 2, true));
        assert!(fill(3 + 2 * AGE - 1, true));
        // The view is another's now: who wants the first one makes it again, elsewhere or not at all.
        let mut made = false;
        let again = k.slot([7, 8, 9], 3 + 2 * AGE - 1, true, |_| {
            made = true;
            true
        });
        assert!(again.is_none() || made);
        assert_ne!(again, Some(one));
    }

    #[test]
    fn what_cannot_be_shown_has_no_place() {
        let k = KeptViews::new(0);
        assert_eq!(k.slot([1, 2, 3], 100, true, |_| false), None);
        let mut written = None;
        let slot = k.slot([1, 2, 3], 100, true, |slot| {
            written = Some(slot);
            true
        });
        assert!(slot.is_some() && slot == written);
        assert_eq!(k.slot([1, 2, 3], 100, false, |_| panic!("it is there")), slot);
        let line = k.line();
        assert!(line.contains("1 found, 1 made, 0 without a place, 1 that could not be shown") && line.contains(&format!("1 of {PLACES} places")), "{line}");
    }

    /// Recorders look at once, on several threads.
    #[test]
    fn a_slot_shows_one_view_to_all_who_ask() {
        const KEYS: u64 = 3000;
        let k = KeptViews::new(0);
        // What each slot shows: written once, by one thread, before anybody is given the slot.
        let shows: Vec<AtomicU64> = (0..PLACES).map(|_| AtomicU64::new(0)).collect();
        std::thread::scope(|s| {
            for thread in 0..8u64 {
                let (k, shows) = (&k, &shows);
                s.spawn(move || {
                    for round in 0..4 {
                        for n in 0..KEYS {
                            // (Each thread in another order.)
                            let key = (n * (2 * thread + 1) + round) % KEYS + 1;
                            let slot = k.slot([key << 16, key, !key], 5, false, |slot| shows[slot as usize].swap(key, AcqRel) == 0);
                            if let Some(slot) = slot {
                                assert_eq!(shows[slot as usize].load(Acquire), key);
                            }
                        }
                    }
                });
            }
        });
        let [found, made, full, failed] = [&k.found, &k.made, &k.full, &k.failed].map(|n| n.load(Relaxed));
        assert_eq!((found + made + full, failed), (8 * 4 * KEYS, 0));
        assert!(made >= KEYS / 2 && found > made, "{}", k.line());
    }
}
