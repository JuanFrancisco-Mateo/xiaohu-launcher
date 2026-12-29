//! The engine's allocators for command lists, which nothing of ours records into but the engine still hands around ("Lists" in
//! docs/PC_RENDER.md).
//!
//! The engine has as many of them as pages of the frames' memory. One is noted on the page its context uses as it is taken, and comes back
//! when that page is used again; nobody looks whether one is left, and the one after the last is a null pointer that is called. So a page
//! must not get a second one. The engine sees to it at a segment's end: the context's allocator stays for the next segment as long as the
//! page stays. But only where a list is open at that moment, which one always was; with our lists in place of its own a segment often ends
//! without one, and each time the context would take another allocator on the same page.
use std::cell::Cell;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

use super::engine::{block, rva};
use super::room_left::Limit;
use crate::title::get;

/// In a page's record: how often it was taken into use, where it begins, and the last note on it. (A note says where the one before it lies, the allocator, and
/// how often that had been used. +0x4e9b480 gives back what the notes say, as the page is taken into use again.)
const PAGE_TURNS: usize = 0x24;
const PAGE_FROM: usize = 0x10;
const NOTES: usize = 0x48;
/// The bytes of a note.
const NOTE: usize = 0x18;
/// In an allocator: 0 for the graphics queue, 2 for a compute queue.
const KIND: usize = 0x28;

/// What a context's block says: the open list, the allocator, the page with the allocator's note, and the page in use.
///
/// # Safety
/// `b` is the block of a context of the engine's, on the thread that has it.
unsafe fn says(b: usize) -> [usize; 4] {
    // SAFETY: the caller's.
    [block::LIST, block::OBJECT, block::NOTED, block::PAGE].map(|at| unsafe { get(b + at) })
}

/// The allocator of a context whose segment ended without an open list. One for each context.
#[derive(Default)]
pub(super) struct Kept(Cell<Option<(usize, usize, u32)>>);

/// How often an allocator stayed that the engine would have let go of.
static STAYED: AtomicU64 = AtomicU64::new(0);

impl Kept {
    /// The segment is about to end.
    ///
    /// # Safety
    /// As [`says`].
    pub(super) unsafe fn ends(&self, b: usize) {
        // SAFETY: the caller's; a page's record is there for good.
        self.0.set(match unsafe { says(b) } {
            // (Nothing was recorded since the last end either: what stayed then still does.)
            [0, 0, ..] => return,
            [0, object, noted, page] if page != 0 && noted == page => Some((object, page, unsafe { get(page + PAGE_TURNS) })),
            _ => None,
        });
    }

    /// The engine is about to take a list.
    ///
    /// # Safety
    /// As [`says`].
    pub(super) unsafe fn takes(&self, b: usize) {
        let Some((object, page, turns)) = self.0.take() else { return };
        // SAFETY: as above. (A page with other turns came back in between, and the object with it.)
        unsafe {
            if let [_, 0, noted, now] = says(b)
                && (noted, now) == (page, page)
                && get::<u32>(page + PAGE_TURNS) == turns
            {
                ((b + block::OBJECT) as *mut usize).write(object);
                STAYED.fetch_add(1, Relaxed);
            }
        }
    }
}

/// How many objects the engine has left, by kind of queue.
pub(super) struct Left {
    base: usize,
    least: [AtomicU32; 2],
    /// How often a page got a second one, and how often it had its own again instead ([`Left::takes`]).
    twice: AtomicU64,
    again: AtomicU64,
}

impl Left {
    pub(super) fn new(base: usize) -> Left {
        Left { base, least: [const { AtomicU32::new(u32::MAX) }; 2], twice: AtomicU64::new(0), again: AtomicU64::new(0) }
    }

    /// Goes through the free ones, which the engine chains by number. (Others take and give meanwhile: the count is about right.)
    ///
    /// # Safety
    /// The engine's image, past the setting up of its lists.
    unsafe fn free(&self, kind: usize) -> Option<(u32, u32)> {
        // SAFETY: the caller's: the engine's variables, its objects one after the other, never given back; numbers past the end are the end.
        unsafe {
            let all = get::<u32>(self.base + rva::OBJECTS_NUMBER);
            let (first, mut at) = (get::<usize>(self.base + rva::OBJECTS[kind]), get::<u32>(self.base + rva::OBJECTS[kind] + 8));
            if first == 0 {
                return None;
            }
            let mut n = 0;
            while at < all && n < all {
                at = get(first + 0x30 * at as usize + 0x2c);
                n += 1;
            }
            Some((n, all))
        }
    }

    /// # Safety
    /// As [`Self::free`].
    pub(super) unsafe fn look(&self) {
        for (kind, least) in self.least.iter().enumerate() {
            // SAFETY: the caller's.
            if let Some((n, _)) = unsafe { self.free(kind) }
                // (Before the engine has chained them there are none, which is no want of them.)
                && (n != 0 || least.load(Relaxed) != u32::MAX)
            {
                least.fetch_min(n, Relaxed);
            }
        }
    }

    /// How many are noted on pages. All of them after a while, and that is no want of them: a page gives its own back as it is used again, and only then does
    /// its context take one. What would be one is [`Self::takes`]'s to say.
    ///
    /// # Safety
    /// As [`Self::free`].
    pub(super) unsafe fn limits(&self) -> [Option<Limit>; 2] {
        [("allocators_graphics", 0), ("allocators_compute", 1)].map(|(name, kind)| {
            let least = self.least[kind].load(Relaxed);
            // SAFETY: the caller's.
            let (n, all) = unsafe { self.free(kind) }?;
            (least != u32::MAX).then(|| Limit::new(name, (all - n).into(), all.saturating_sub(least).into(), all.into()).may_be_full())
        })
    }

    /// The allocator that was taken on page `page` for a queue of this kind since the page was last taken into use, if one was.
    ///
    /// # Safety
    /// As [`Self::free`]; `page` is the record of a page in use by a context this thread has. (Nobody else writes its notes then.)
    unsafe fn noted(&self, page: usize, kind: usize) -> Option<usize> {
        /// More notes than a page has. (Its record is the engine's, and so is what they say.)
        const MANY: usize = 16;
        // SAFETY: the caller's: a page's memory is there for good, and so are the allocators its notes name.
        unsafe {
            let from = get::<usize>(page + PAGE_FROM);
            if from == 0 {
                return None;
            }
            // (At the very end lies the note of one the context brought along from the page before. That one was taken there.)
            let brought = (from + get::<u32>(self.base + rva::PAGE_BYTES) as usize).checked_sub(NOTE)?;
            let mut at = get::<usize>(page + NOTES);
            for _ in 0..MANY {
                if !(from..=brought).contains(&at) {
                    return None;
                }
                let object = get::<usize>(at + 8);
                if object == 0 {
                    return None;
                }
                if at != brought && get::<u32>(object + KIND) == [0, 2][kind] {
                    return Some(object);
                }
                at = get(at);
            }
            None
        }
    }

    /// The engine is about to take a list, behind [`Kept::takes`]. If the context has no allocator now it takes one, and if its page has one already, that is one
    /// too many: there are as many as pages, so another page will find none and the engine calls nothing at all (+0x188430). That is counted. And
    /// where none is left right now, the page's own is taken again, as at a segment's end that lets the context keep it.
    ///
    /// # Safety
    /// As [`says`], and as [`Self::free`].
    pub(super) unsafe fn takes(&self, b: usize, compute: bool) {
        let kind = usize::from(compute);
        // SAFETY: the caller's.
        unsafe {
            let [_, 0, _, page] = says(b) else { return };
            if page == 0 {
                return;
            }
            let Some(object) = self.noted(page, kind) else { return };
            if self.twice.fetch_add(1, Relaxed) == 0 {
                tracing::warn!("PC renderer: a page of the frames' memory gets a second allocator, of which there are as many as pages");
            }
            if matches!(self.free(kind), Some((0, _))) {
                ((b + block::OBJECT) as *mut usize).write(object);
                ((b + block::NOTED) as *mut usize).write(page);
                self.again.fetch_add(1, Relaxed);
            }
        }
    }

    /// How often a page got a second one, and how often it had its own again as none was left.
    pub(super) fn counts(&self) -> [(&'static str, u64); 2] {
        [("allocators_twice_on_a_page", self.twice.load(Relaxed)), ("allocators_taken_again", self.again.load(Relaxed))]
    }

    /// # Safety
    /// As [`Self::free`].
    pub(super) unsafe fn line(&self) -> String {
        // SAFETY: the caller's.
        let of = [0, 1].map(|k| match unsafe { self.free(k) } {
            Some((n, all)) => format!("{n} of {all} free, {} at the least", self.least[k].load(Relaxed)),
            None => "none".into(),
        });
        format!("the engine's allocators: graphics {}; compute {}; {} stayed over a segment's end", of[0], of[1], STAYED.load(Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_gets_no_second_object() {
        let mut memory = vec![0u64; 0x40];
        let (b, pages) = (memory.as_mut_ptr() as usize, [memory.as_mut_ptr() as usize + 0x100, memory.as_mut_ptr() as usize + 0x140]);
        // SAFETY: words of the test's memory.
        let put = |at: usize, what: usize| unsafe { ((b + at) as *mut usize).write(what) };
        let object = || unsafe { get::<usize>(b + block::OBJECT) };
        let kept = Kept::default();
        // A segment's end as the engine has it: an open list decides whether the object stays.
        let ends = || {
            // SAFETY: the test's block.
            unsafe { kept.ends(b) };
            if unsafe { get::<usize>(b + block::LIST) == 0 || get::<usize>(b + block::NOTED) != get::<usize>(b + block::PAGE) } {
                put(block::OBJECT, 0);
            }
            put(block::LIST, 0);
        };
        // Taking a list as the engine has it: without an object there is a new one, noted on the page in use.
        let new = Cell::new(0x1000);
        let takes = || {
            // SAFETY: as above.
            unsafe { kept.takes(b) };
            if object() == 0 {
                new.set(new.get() + 0x30);
                put(block::OBJECT, new.get());
                // SAFETY: as above.
                put(block::NOTED, unsafe { get(b + block::PAGE) });
            }
            put(block::LIST, 1);
            object()
        };
        put(block::PAGE, pages[0]);
        let first = takes();
        ends();
        assert_eq!(object(), first, "a list was open: it stays by itself");
        ends();
        assert_eq!((object(), takes()), (0, first), "an end without a list, on the same page");
        put(block::LIST, 0);
        (0..3).for_each(|_| ends());
        assert_eq!((object(), takes()), (0, first), "three of them");
        // Another page, before the end or after it: another object.
        put(block::LIST, 0);
        put(block::PAGE, pages[1]);
        ends();
        let third = takes();
        assert_ne!(third, first);
        put(block::LIST, 0);
        ends();
        put(block::PAGE, pages[0]);
        let fourth = takes();
        assert_ne!(fourth, third);
        // The same page, but it came back in between.
        put(block::LIST, 0);
        ends();
        // SAFETY: the test's page.
        unsafe { ((pages[0] + PAGE_TURNS) as *mut u32).write(7) };
        assert_ne!(takes(), fourth);
    }

    #[test]
    fn the_free_ones_are_counted() {
        let mut objects = [[0u32; 12]; 5];
        // 3 is free first, then 1 and 4; 5 is the end.
        for (at, next) in [(3, 1), (1, 4), (4, 5)] {
            objects[at][11] = next;
        }
        let mut image = vec![0u64; 24];
        let base = image.as_mut_ptr() as usize;
        let of = |rva: usize| base + rva - rva::OBJECTS_NUMBER;
        // SAFETY: words of the test's memory.
        unsafe {
            (of(rva::OBJECTS_NUMBER) as *mut u32).write(5);
            // (The number of changes stands above the first one's.)
            (of(rva::OBJECTS[0]) as *mut [usize; 2]).write([objects.as_ptr() as usize, 9 << 32 | 3]);
        }
        let left = Left::new(base.wrapping_sub(rva::OBJECTS_NUMBER));
        // SAFETY: the variables are there, by this base.
        unsafe {
            left.look();
            (of(rva::OBJECTS[0]) as *mut [usize; 2]).write([objects.as_ptr() as usize, 1]);
            assert_eq!(left.free(0), Some((2, 5)));
            left.look();
            (of(rva::OBJECTS[0]) as *mut [usize; 2]).write([objects.as_ptr() as usize, 3]);
            left.look();
            let line = left.line();
            assert!(line.contains("graphics 3 of 5 free, 2 at the least; compute none"), "{line}");
            assert_eq!(left.limits(), [Some(Limit::new("allocators_graphics", 2, 3, 5).may_be_full()), None]);
            // None at all before the first are chained is not the least there was.
            let left = Left::new(base.wrapping_sub(rva::OBJECTS_NUMBER));
            (of(rva::OBJECTS[0]) as *mut [usize; 2]).write([objects.as_ptr() as usize, 5]);
            left.look();
            assert_eq!(left.limits(), [None, None]);
        }
    }

    #[test]
    fn a_second_one_on_a_page_is_seen_and_with_none_left_the_first_is_taken_again() {
        const PAGE: usize = 0x100;
        // Two allocators: the first of the graphics queue's kind, the other of the compute queue's.
        let mut objects = [[0u32; 12]; 2];
        objects[1][KIND / 4] = 2;
        let object = |n: usize| objects.as_ptr() as usize + 0x30 * n;
        let (mut image, mut block, mut record, mut memory) = (vec![0u64; 24], vec![0u64; 0x20], vec![0u64; 11], vec![0u64; PAGE / 8]);
        let (base, b, page, from) = (image.as_mut_ptr() as usize, block.as_mut_ptr() as usize, record.as_mut_ptr() as usize, memory.as_mut_ptr() as usize);
        // SAFETY: words of the test's memory, here and below.
        let put = |at: usize, what: usize| unsafe { (at as *mut usize).write(what) };
        let of = |rva: usize| base + rva - rva::OBJECTS_NUMBER;
        // One of each kind, and of the graphics queue's one is free.
        put(of(rva::OBJECTS_NUMBER), 1 | PAGE << 32);
        put(of(rva::OBJECTS[0]), objects.as_ptr() as usize);
        put(b + block::PAGE, page);
        put(page + PAGE_FROM, from);
        let left = Left::new(base.wrapping_sub(rva::OBJECTS_NUMBER));
        let taken = || {
            let twice = left.twice.load(Relaxed);
            // SAFETY: a block, a page and variables as the engine has them.
            unsafe { left.takes(b, false) };
            // SAFETY: as above.
            (left.twice.load(Relaxed) - twice, unsafe { get::<usize>(b + block::OBJECT) })
        };
        assert_eq!(taken(), (0, 0), "a page without a note");
        // What is not filled in yet names nothing to look at.
        put(page + NOTES, from + 0x40);
        assert_eq!(taken(), (0, 0), "a note without an allocator");
        put(page + PAGE_FROM, 0);
        put(page + NOTES, 0);
        assert_eq!(taken(), (0, 0), "a page without memory");
        put(page + PAGE_FROM, from);
        // One the context brought along as it went on to this page (its note lies at the end), and one of the other kind.
        let (end, other, own) = (from + PAGE - NOTE, from + 0x20, from + 0x40);
        put(page + NOTES, other);
        put(other, end);
        put(other + 8, object(1));
        put(end, 0);
        put(end + 8, object(0));
        assert_eq!(taken(), (0, 0), "neither was taken on it for this queue");
        // One that was: it is seen, and with one left nothing else happens.
        put(page + NOTES, own);
        put(own, other);
        put(own + 8, object(0));
        assert_eq!(taken(), (1, 0));
        // With none left the page's own is taken again.
        put(of(rva::OBJECTS[0]) + 8, 1);
        assert_eq!(taken(), (1, object(0)));
        // SAFETY: as above.
        assert_eq!(unsafe { get::<usize>(b + block::NOTED) }, page);
        assert_eq!((taken(), left.again.load(Relaxed)), ((0, object(0)), 1), "who has one takes none");
        // A note that lies nowhere on the page ends the search.
        put(b + block::OBJECT, 0);
        put(page + NOTES, 0x10);
        assert_eq!(taken(), (0, 0));
    }
}
