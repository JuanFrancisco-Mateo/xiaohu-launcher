//! Vertices of the game's files that no draw reaches rest (`docs/PC_RENDER.md`, "Memory", "Vertices that rest").
//!
//! The largest part of the card's memory for buffers that a frame never touches is the vertices of models the game has loaded and does not draw just now:
//! in six standing frames of a city 320 to 500 MiB of them lay on the card and a frame named 40 to 80 (`buffers census` in the log says it for a run). The
//! engine keeps their bytes in its own memory as long as the buffer lives, and never writes them again, so the card's copy can go and come back.
//!
//! What names vertices goes through few doors: a draw's root address, its vertex buffers, a view it makes for itself, a copy, a build for rays. All of
//! them ask here first ([`Rests::reached`]): that notes the frame, and says whether something there rests. Then it comes back before the draw is written
//! down ([`Rests::wake`]): memory as for a new buffer, and the title's bytes. A view that lasts (a place of the engine's heap, which a draw names by a
//! table nobody looks into) is no such door, so what one shows never rests ([`Rests::viewed`]); the engine writes some views before it says that it made
//! the buffer, so that is kept for the bytes and not for the buffer.
//!
//! What is known of the bytes is kept for every 4 KiB ([`CELL`]) in one word, so a draw that finds nothing to do loads one word and goes on.
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Mutex, MutexGuard, OnceLock};

use super::space::{SPAN, STEP};

/// The bytes one word stands for.
const CELL: u64 = 4 << 10;
/// Words in the table of one step of the space.
const CELLS: usize = (STEP / CELL) as usize;
/// In a word: something that rests has bytes here.
const REST: u32 = 1 << 31;
/// A view that lasts shows bytes here.
const PIN: u32 = 1 << 30;
/// Something that may rest has bytes here: only then is the frame noted.
const HERE: u32 = 1 << 29;
/// The rest of the word: the frame a draw reached these bytes in last, and one (0: never).
const STAMP: u32 = HERE - 1;
/// Smaller buffers stay: in the frames looked at, those of 64 KiB and more were a fourteenth of the vertex buffers nobody drew and had seven eighths of
/// the memory that could go.
pub(crate) const LEAST: u64 = 64 << 10;
/// Frames without a draw after which one rests: ten seconds at sixty a second. A list is on its way for two or three.
pub(crate) const AFTER: u64 = 600;
/// A view of more bytes than this is kept by itself, and not word for word.
const WIDE: u64 = 1 << 20;
/// So many of those are kept; with more, nothing rests any more.
const WIDES: usize = 4096;
/// With less than this free of what the card gives us, vertices rest.
pub(crate) const FREE: u64 = 1536 << 20;
/// The bind and memory flags of the vertices of the game's files, as the census found them: read as vertices and by programs, written once by the processor.
const VERTICES: u16 = 9;
const OF_FILES: u16 = 0x1601;

/// `XIAOHU_NATIVE_VERTICES_REST=1` (off by itself until a run has shown it): where the card's memory is short; `2`: wherever they are not drawn, for a run
/// on a card with room.
pub(crate) fn said() -> u8 {
    static SAID: OnceLock<u8> = OnceLock::new();
    *SAID.get_or_init(|| match std::env::var("XIAOHU_NATIVE_VERTICES_REST").ok().as_deref().map(str::trim) {
        Some("2" | "always") => 2,
        Some(_) if xiaohu_native_core::switch::on("XIAOHU_NATIVE_VERTICES_REST") => 1,
        _ => 0,
    })
}

/// `XIAOHU_NATIVE_VERTICES_REST_AFTER=<frames>`: after so many frames without a draw, for a run that is to show it sooner (60 at the least).
pub(crate) fn after() -> u64 {
    static AFTER_SAID: OnceLock<u64> = OnceLock::new();
    *AFTER_SAID.get_or_init(|| std::env::var("XIAOHU_NATIVE_VERTICES_REST_AFTER").ok().and_then(|v| v.trim().parse().ok()).map_or(AFTER, |n: u64| n.max(60)))
}

/// Whether a buffer is one that may rest, by what its object says.
pub(crate) fn may_be(len: u64, bind: u16, flags: u16) -> bool {
    len >= LEAST && bind == VERTICES && flags == OF_FILES
}

/// Whether anything goes to rest just now. `said`: [`said`]; `short`: the card's memory is; `memory`: what we have of it and what we may have.
pub(crate) fn may_rest(said: u8, short: bool, memory: Option<[u64; 2]>) -> bool {
    match said {
        0 => false,
        1 => short || memory.is_some_and(|[used, room]| room.saturating_sub(used) < FREE),
        _ => true,
    }
}

const fn stamp_of(frame: u64) -> u32 {
    (frame as u32).wrapping_add(1) & STAMP
}

/// Frames since a stamp.
const fn age(now: u32, stamp: u32) -> u32 {
    now.wrapping_sub(stamp) & STAMP
}

struct Table {
    cells: Box<[AtomicU32]>,
    /// How many that rest have bytes in this step.
    resting: AtomicU32,
}

struct Entry {
    len: u64,
    object: usize,
    resting: bool,
    pinned: bool,
}

#[derive(Default)]
struct Books {
    /// Those that may rest, by their first byte. No two have a byte in common.
    all: BTreeMap<u64, Entry>,
    /// Where the next look goes on.
    next: u64,
    /// Views that last of more than [`WIDE`] bytes.
    wide: Vec<(u64, u64)>,
    too_wide: bool,
    /// Bytes that came back to another place of the card's than they had: whoever shows them is told at the frame's end.
    moved: Vec<(u64, u64)>,
}

impl Books {
    /// The first bytes of those that have some of `address..end`, the last first.
    fn over(&self, address: u64, end: u64) -> Vec<u64> {
        // (They lie one behind the other, so the first that ends before these bytes ends the search.)
        self.all.range(..end).rev().take_while(|&(&at, e)| at + e.len > address).map(|(&at, _)| at).collect()
    }
}

#[derive(Default)]
struct Counts {
    rested: AtomicU64,
    rested_bytes: AtomicU64,
    resting_bytes: AtomicU64,
    woken: AtomicU64,
    woken_bytes: AtomicU64,
    wake_us: AtomicU64,
    wake_longest_us: AtomicU64,
    refused: AtomicU64,
    /// Draws that found the mark of a neighbour, and nothing of their own to wake.
    for_nothing: AtomicU64,
    went_back: AtomicU64,
}

/// See the module.
pub(crate) struct Rests {
    watching: AtomicBool,
    /// The frame, as a stamp.
    now: AtomicU32,
    /// One table for each step of the space that something may rest in, made when the first is told of.
    tables: OnceLock<Box<[OnceLock<Box<Table>>]>>,
    books: Mutex<Books>,
    counts: Counts,
}

impl Default for Rests {
    fn default() -> Rests {
        Rests::new()
    }
}

impl Rests {
    pub(crate) fn new() -> Rests {
        Rests { watching: AtomicBool::new(false), now: AtomicU32::new(stamp_of(0)), tables: OnceLock::new(), books: Mutex::default(), counts: Counts::default() }
    }

    /// From now on buffers are told of and draws ask. (For good: what rests has to come back whatever the switch is later.)
    pub(crate) fn watch(&self) {
        self.tables.get_or_init(|| (0..SPAN / STEP).map(|_| OnceLock::new()).collect());
        self.watching.store(true, SeqCst);
    }

    #[inline]
    pub(crate) fn watching(&self) -> bool {
        self.watching.load(Relaxed)
    }

    /// A frame ended.
    pub(crate) fn tick(&self, frame: u64) {
        self.now.store(stamp_of(frame), Relaxed);
    }

    fn books(&self) -> MutexGuard<'_, Books> {
        self.books.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn table(&self, step: u64) -> Option<&Table> {
        self.tables.get()?.get(step as usize)?.get().map(|t| &**t)
    }

    fn table_made(&self, step: u64) -> Option<&Table> {
        let made = || {
            // (Asked for as noughts, so that only the pages something is noted in take memory: 2 MiB of words for a step.)
            let noughts: Box<[u32]> = vec![0u32; CELLS].into_boxed_slice();
            // SAFETY: an `AtomicU32` is laid out as a `u32` is, and nobody else has these words.
            let cells = unsafe { Box::from_raw(Box::into_raw(noughts) as *mut [AtomicU32]) };
            Box::new(Table { cells, resting: AtomicU32::new(0) })
        };
        Some(&**self.tables.get()?.get(step as usize)?.get_or_init(made))
    }

    /// Every word of `address..end`, with its table and the first byte it stands for. `make`: also where there is no table yet.
    fn each(&self, address: u64, end: u64, make: bool, mut f: impl FnMut(&Table, &AtomicU32, u64)) {
        let end = end.min(SPAN);
        let mut at = address - address % CELL;
        while at < end {
            let table = if make { self.table_made(at / STEP) } else { self.table(at / STEP) };
            let Some(table) = table else {
                at = (at / STEP + 1) * STEP;
                continue;
            };
            let until = end.min((at / STEP + 1) * STEP);
            while at < until {
                f(table, &table.cells[(at % STEP / CELL) as usize], at);
                at += CELL;
            }
        }
    }

    /// The steps `address..end` has bytes in.
    fn steps(address: u64, end: u64) -> std::ops::RangeInclusive<u64> {
        address / STEP..=(end.max(address + 1) - 1).min(SPAN - 1) / STEP
    }

    /// Whether a word of `address..end` has one of these bits.
    fn any(&self, address: u64, end: u64, bits: u32) -> bool {
        let mut any = false;
        self.each(address, end, false, |_, cell, _| any |= cell.load(SeqCst) & bits != 0);
        any
    }

    /// Something names these bytes for the card in this frame. `true`: some of them rest, and have to come back first ([`Self::wake`]).
    #[inline]
    pub(crate) fn reached(&self, address: u64, len: u64) -> bool {
        self.watching.load(Relaxed) && self.looked(address, len)
    }

    fn looked(&self, address: u64, len: u64) -> bool {
        if address == 0 || address >= SPAN {
            return false;
        }
        let end = address.saturating_add(len.max(1));
        if let Some(table) = self.table(address / STEP) {
            let (cell, stamp) = (&table.cells[(address % STEP / CELL) as usize], self.now.load(Relaxed));
            let mut word = cell.load(Relaxed);
            loop {
                if word & REST != 0 {
                    return true;
                }
                if word & HERE == 0 || word & STAMP == stamp {
                    break;
                }
                // (Not over a mark that came meanwhile: whoever sets one looks at the stamps after it.)
                match cell.compare_exchange_weak(word, word & !STAMP | stamp, SeqCst, Relaxed) {
                    Ok(_) => break,
                    Err(is) => word = is,
                }
            }
        }
        // The rest of the bytes, where anything rests at all.
        end - address > CELL - address % CELL && Self::steps(address, end).any(|step| self.table(step).is_some_and(|t| t.resting.load(Relaxed) != 0)) && self.any(address, end, REST)
    }

    /// Sets or takes bits in the words of one that may rest. A word it shares with a neighbour that needs the same bit keeps it.
    fn mark(&self, b: &Books, address: u64, len: u64, bits: u32, on: bool) {
        let end = address + len;
        let needs = |at: u64, bit: u32| {
            b.over(at, at + CELL).iter().any(|other| *other != address && b.all.get(other).is_some_and(|e| bit == HERE || e.resting))
        };
        self.each(address, end, on, |_, cell, at| {
            if on {
                cell.fetch_or(bits, SeqCst);
            } else {
                // (Only the first and the last word can be a neighbour's too.)
                let shared = at < address || at + CELL > end;
                let keep = if shared { [REST, HERE].into_iter().filter(|&bit| bits & bit != 0 && needs(at, bit)).fold(0, |all, bit| all | bit) } else { 0 };
                cell.fetch_and(!(bits & !keep), SeqCst);
            }
        });
    }

    fn count(&self, address: u64, len: u64, rests: bool) {
        for step in Self::steps(address, address + len) {
            if let Some(t) = self.table(step) {
                if rests { t.resting.fetch_add(1, SeqCst) } else { t.resting.fetch_sub(1, SeqCst) };
            }
        }
        if rests { self.counts.resting_bytes.fetch_add(len, Relaxed) } else { self.counts.resting_bytes.fetch_sub(len, Relaxed) };
    }

    /// A buffer that may rest ([`may_be`]) has its bytes on the card: from now on it is looked at. (Not one over bytes another one has: that one stays.)
    pub(crate) fn comes(&self, address: u64, len: u64, object: usize) {
        if !self.watching() || len < LEAST || address == 0 || address.saturating_add(len) > SPAN {
            return;
        }
        let mut b = self.books();
        if !b.over(address, address + len).is_empty() {
            return;
        }
        b.all.insert(address, Entry { len, object, resting: false, pinned: false });
        self.mark(&b, address, len, HERE, true);
        // (As if drawn now: it does not rest before it was there for a while.)
        if let Some(table) = self.table(address / STEP) {
            let now = self.now.load(Relaxed);
            let _ = table.cells[(address % STEP / CELL) as usize].fetch_update(SeqCst, SeqCst, |word| Some(word & !STAMP | now));
        }
    }

    /// The buffer is gone, or is written again and stays from now on. `true`: it rested, so its memory was let go already.
    pub(crate) fn goes(&self, address: u64, object: Option<usize>) -> bool {
        if !self.watching() {
            return false;
        }
        let mut b = self.books();
        if !b.all.get(&address).is_some_and(|e| object.is_none_or(|o| o == e.object)) {
            return false;
        }
        let Some(e) = b.all.remove(&address) else { return false };
        self.mark(&b, address, e.len, HERE | REST, false);
        if e.resting {
            self.count(address, e.len, false);
        }
        e.resting
    }

    /// The engine or the card writes some of these bytes anew: what has them never rests again. (One that still rests, because it could not come back,
    /// stays as it is: the next draw asks for it again.)
    pub(crate) fn stays(&self, address: u64, len: u64) {
        if !self.watching() || address == 0 || address >= SPAN {
            return;
        }
        let end = address.saturating_add(len.max(1)).min(SPAN);
        if !self.any(address, end, HERE) {
            return;
        }
        let mut b = self.books();
        for at in b.over(address, end) {
            if !b.all[&at].resting
                && let Some(e) = b.all.remove(&at)
            {
                self.mark(&b, at, e.len, HERE | REST, false);
            }
        }
    }

    /// A view that lasts shows these bytes: what has some of them never rests. `true`: something there rests now, and has to come back ([`Self::wake`]).
    pub(crate) fn viewed(&self, address: u64, len: u64) -> bool {
        if !self.watching() || address == 0 || address >= SPAN {
            return false;
        }
        let end = address.saturating_add(len.max(1)).min(SPAN);
        if end - address <= WIDE {
            // (Without the books where nothing that may rest lies: the engine writes a thousand such records in a frame. Whoever sends one to rest
            // looks at these marks after he has set his own, so either he sees this one or this one sees his.)
            let mut were = 0;
            self.each(address, end, true, |_, cell, _| were |= cell.fetch_or(PIN, SeqCst));
            if were & (HERE | REST) == 0 {
                return false;
            }
        }
        let mut b = self.books();
        if end - address > WIDE && !b.wide.contains(&(address, end)) {
            if b.wide.len() < WIDES {
                b.wide.push((address, end));
            } else {
                b.too_wide = true;
            }
        }
        let over = b.over(address, end);
        over.iter().for_each(|at| b.all.get_mut(at).expect("just found").pinned = true);
        over.iter().any(|at| b.all[at].resting)
    }

    /// Streamed memory went back: no view shows it any more.
    pub(crate) fn unviewed(&self, address: u64, len: u64) {
        if !self.watching() {
            return;
        }
        let end = address.saturating_add(len.max(1)).min(SPAN);
        let mut b = self.books();
        b.wide.retain(|&(at, to)| !(address <= at && to <= end));
        // (Whole words alone: a neighbour's view may be in a shared one.)
        let first = address.next_multiple_of(CELL);
        let last = end - end % CELL;
        if first < last {
            self.each(first, last, false, |_, cell, _| _ = cell.fetch_and(!PIN, SeqCst));
        }
    }

    /// Whether one may rest now, by its words: nothing pinned, and no draw for `after` frames.
    fn old(&self, b: &Books, address: u64, len: u64, now: u32, after: u64) -> Option<bool> {
        let end = address + len;
        let (mut pinned, mut newest) = (false, u32::MAX);
        self.each(address, end, false, |_, cell, _| {
            let word = cell.load(SeqCst);
            pinned |= word & PIN != 0;
            if word & STAMP != 0 {
                newest = newest.min(age(now, word & STAMP));
            }
        });
        // (The wide views last: most were drawn lately, and there may be thousands of such views to look through for each.)
        if pinned {
            None
        } else if u64::from(newest) < after {
            Some(false)
        } else if b.wide.iter().any(|&(at, to)| at < end && address < to) {
            None
        } else {
            Some(true)
        }
    }

    /// Looks at up to `look` of those that are awake, and sends up to `most` to rest that no draw reached for `after` frames: `rest` lets their memory go.
    /// Returns how many went.
    pub(crate) fn pass(&self, after: u64, look: usize, most: usize, mut rest: impl FnMut(u64, u64)) -> usize {
        if !self.watching() {
            return 0;
        }
        let mut b = self.books();
        if b.too_wide {
            return 0;
        }
        let now = self.now.load(Relaxed);
        let from = b.next;
        let some: Vec<(u64, u64)> = b.all.range(from..).filter(|(_, e)| !e.resting && !e.pinned).take(look).map(|(&at, e)| (at, e.len)).collect();
        b.next = if some.len() < look { 0 } else { some.last().map_or(0, |&(at, _)| at + 1) };
        let mut done = 0;
        for (address, len) in some {
            if done == most {
                b.next = address;
                break;
            }
            match self.old(&b, address, len, now, after) {
                None => b.all.get_mut(&address).expect("just found").pinned = true,
                Some(false) => {}
                Some(true) => {
                    // The mark first, then the stamps once more: a draw that came between either saw the mark or left its frame. (And the step's
                    // number before the mark: who looks for marks in many words asks that first.)
                    self.count(address, len, true);
                    self.mark(&b, address, len, REST, true);
                    if self.old(&b, address, len, now, after) != Some(true) {
                        self.mark(&b, address, len, REST, false);
                        self.count(address, len, false);
                        self.counts.went_back.fetch_add(1, Relaxed);
                        continue;
                    }
                    b.all.get_mut(&address).expect("just found").resting = true;
                    rest(address, len);
                    self.counts.rested.fetch_add(1, Relaxed);
                    self.counts.rested_bytes.fetch_add(len, Relaxed);
                    done += 1;
                }
            }
        }
        done
    }

    /// Every one that rests and has some of these bytes is there again: `there` gives it memory and its bytes, and says whether they lie elsewhere on the
    /// card than before. Whoever else reaches them meanwhile waits here until they are there. Returns how many came back.
    pub(crate) fn wake(&self, address: u64, len: u64, mut there: impl FnMut(u64, u64) -> Result<bool, String>) -> Result<usize, String> {
        let began = std::time::Instant::now();
        let mut b = self.books();
        let (mut woken, mut failed) = (0, None);
        for at in b.over(address, address.saturating_add(len.max(1))) {
            let Some(e) = b.all.get(&at).filter(|e| e.resting) else { continue };
            let bytes = e.len;
            match there(at, bytes) {
                Ok(moved) => {
                    b.all.get_mut(&at).expect("just found").resting = false;
                    // (As if drawn now, before the mark goes: nobody sends it back to rest between the two.)
                    if let Some(table) = self.table(at / STEP) {
                        let now = self.now.load(Relaxed);
                        let _ = table.cells[(at % STEP / CELL) as usize].fetch_update(SeqCst, SeqCst, |word| Some(word & !STAMP | now));
                    }
                    self.mark(&b, at, bytes, REST, false);
                    self.count(at, bytes, false);
                    if moved {
                        b.moved.push((at, bytes));
                    }
                    self.counts.woken.fetch_add(1, Relaxed);
                    self.counts.woken_bytes.fetch_add(bytes, Relaxed);
                    woken += 1;
                }
                Err(why) => {
                    self.counts.refused.fetch_add(1, Relaxed);
                    failed = Some(why);
                }
            }
        }
        if woken == 0 && failed.is_none() {
            self.counts.for_nothing.fetch_add(1, Relaxed);
        } else {
            let us = began.elapsed().as_micros() as u64;
            self.counts.wake_us.fetch_add(us, Relaxed);
            self.counts.wake_longest_us.fetch_max(us, Relaxed);
        }
        failed.map_or(Ok(woken), Err)
    }

    /// What came back to another place of the card's since this was asked last.
    pub(crate) fn moved(&self) -> Vec<(u64, u64)> {
        if !self.watching() {
            return Vec::new();
        }
        std::mem::take(&mut self.books().moved)
    }

    pub(crate) fn line(&self) -> String {
        if !self.watching() {
            return String::new();
        }
        let c = &self.counts;
        let n = |v: &AtomicU64| v.load(Relaxed);
        let (all, bytes, pinned, resting, wide, too_wide) = {
            let b = self.books();
            let sum = |f: &dyn Fn(&Entry) -> bool| b.all.values().filter(|e| f(e)).count();
            (b.all.len(), b.all.values().map(|e| e.len).sum::<u64>(), sum(&|e| e.pinned), sum(&|e| e.resting), b.wide.len(), b.too_wide)
        };
        format!(
            "; vertices that rest: {all} may with {} MiB ({pinned} of them shown by a view that lasts, {wide} wide views{}), {resting} rest now with {} MiB; {} went to rest with {} MiB, \
             {} of them not after all; {} came back with {} MiB in {:.1} ms, the longest {:.2} ms, {} could not; {} draws asked for a neighbour's sake",
            bytes >> 20,
            if too_wide { ": too many, nothing rests any more" } else { "" },
            n(&c.resting_bytes) >> 20,
            n(&c.rested),
            n(&c.rested_bytes) >> 20,
            n(&c.went_back),
            n(&c.woken),
            n(&c.woken_bytes) >> 20,
            n(&c.wake_us) as f64 / 1000.0,
            n(&c.wake_longest_us) as f64 / 1000.0,
            n(&c.refused),
            n(&c.for_nothing),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u64 = 0x11_b200_0000;
    const BIG: u64 = 256 << 10;

    fn watched() -> Rests {
        let r = Rests::new();
        r.watch();
        r
    }

    /// All that goes to rest in one look, by address.
    fn pass(r: &Rests) -> Vec<(u64, u64)> {
        let mut gone = Vec::new();
        r.pass(AFTER, 1000, 1000, |at, len| gone.push((at, len)));
        gone
    }

    #[test]
    fn off_nothing_is_kept_and_nothing_asked() {
        let r = Rests::new();
        r.comes(A, BIG, 1);
        assert!(!r.reached(A, 4) && !r.viewed(A, 4) && !r.goes(A, Some(1)));
        assert_eq!((r.pass(0, 10, 10, |_, _| panic!("nothing rests")), r.line()), (0, String::new()));
        assert!(r.tables.get().is_none(), "no table is made");
    }

    #[test]
    fn only_large_vertices_of_files_may_rest() {
        assert!(may_be(LEAST, 9, 0x1601));
        // Small ones, lists, what the card writes, what both processors see, what lies inside another: not.
        assert!(![(LEAST - 16, 9, 0x1601), (BIG, 8, 0x1380), (BIG, 0x88, 0x1601), (BIG, 9, 0x160e), (BIG, 9, 0x3641), (BIG, 1, 0x160f)].iter().any(|&(len, bind, flags)| may_be(len, bind, flags)));
    }

    #[test]
    fn vertices_rest_where_the_card_is_short_or_wherever_asked() {
        let gib = 1 << 30;
        assert!(!may_rest(0, true, Some([8 * gib, 8 * gib])));
        assert!(may_rest(1, true, None) && may_rest(1, false, Some([7 * gib, 8 * gib])));
        assert!(!may_rest(1, false, Some([6 * gib, 8 * gib])) && !may_rest(1, false, None));
        assert!(may_rest(2, false, Some([gib, 12 * gib])));
    }

    #[test]
    fn what_no_draw_reaches_for_long_rests_and_what_one_reaches_stays() {
        let r = watched();
        r.comes(A, BIG, 1);
        r.comes(A + (1 << 20), BIG, 2);
        r.tick(AFTER - 1);
        assert_eq!(pass(&r), [], "not before it was there for so long");
        // A draw reaches the second one by an address inside it.
        assert!(!r.reached(A + (1 << 20) + 100_000, 4));
        r.tick(AFTER + 5);
        assert_eq!(pass(&r), [(A, BIG)]);
        assert_eq!(pass(&r), [], "once");
        r.tick(2 * AFTER + 5);
        assert_eq!(pass(&r), [(A + (1 << 20), BIG)]);
    }

    #[test]
    fn a_draw_that_reaches_one_at_rest_brings_it_back_first() {
        let r = watched();
        r.comes(A, BIG, 1);
        r.tick(AFTER);
        assert_eq!(pass(&r), [(A, BIG)]);
        // By its first byte, by one in the middle, by bytes that begin before it and by a byte just behind it.
        assert!(r.reached(A, 4) && r.reached(A + BIG / 2, 4) && r.reached(A - CELL, 2 * CELL));
        assert!(!r.reached(A + BIG, 4) && !r.reached(A - CELL, 16));
        let mut there = Vec::new();
        assert_eq!(r.wake(A + BIG / 2, 4, |at, len| Ok::<bool, String>({ there.push((at, len)); false })), Ok(1));
        assert_eq!(there, [(A, BIG)], "all of it, once");
        assert!(!r.reached(A, 4) && !r.reached(A + BIG / 2, 4));
        assert_eq!(r.wake(A, 4, |_, _| panic!("it is there")), Ok(0));
        // It counts as drawn in the frame it came back.
        r.tick(2 * AFTER - 1);
        assert_eq!(pass(&r), []);
        r.tick(2 * AFTER);
        assert_eq!(pass(&r), [(A, BIG)]);
    }

    #[test]
    fn one_that_cannot_come_back_is_asked_for_again() {
        let r = watched();
        r.comes(A, BIG, 1);
        r.tick(AFTER);
        assert_eq!(pass(&r).len(), 1);
        assert_eq!(r.wake(A, 4, |_, _| Err("the card has no memory".to_owned())), Err("the card has no memory".to_owned()));
        assert!(r.reached(A, 4), "the next draw asks again");
        assert_eq!(r.wake(A, 4, |_, _| Ok(true)), Ok(1));
        assert_eq!((r.moved(), r.moved()), (vec![(A, BIG)], Vec::new()), "it lies elsewhere now: said once");
    }

    #[test]
    fn what_a_lasting_view_shows_never_rests_whichever_came_first() {
        let r = watched();
        // The view before the buffer is told of, as the engine does it; and after.
        assert!(!r.viewed(A + 64, 256));
        r.comes(A, BIG, 1);
        r.comes(A + (1 << 20), BIG, 2);
        assert!(!r.viewed(A + (1 << 20) + BIG - 8, 64));
        r.comes(A + (2 << 20), BIG, 3);
        r.tick(AFTER);
        assert_eq!(pass(&r), [(A + (2 << 20), BIG)]);
        // A view made of one at rest: it comes back, and stays from then on.
        assert!(r.viewed(A + (2 << 20), 16));
        assert_eq!(r.wake(A + (2 << 20), 16, |_, _| Ok(false)), Ok(1));
        r.tick(3 * AFTER);
        assert_eq!(pass(&r), []);
        // The streamed memory goes and other vertices come there: they may rest.
        assert!(!r.goes(A, Some(1)));
        r.unviewed(A, 1 << 20);
        r.comes(A, BIG, 4);
        r.tick(4 * AFTER);
        assert_eq!(pass(&r), [(A, BIG)]);
    }

    #[test]
    fn a_wide_view_keeps_all_it_shows_awake() {
        let r = watched();
        r.comes(A, BIG, 1);
        r.comes(A + (8 << 20), BIG, 2);
        assert!(!r.viewed(A - (1 << 20), 4 << 20));
        r.tick(AFTER);
        assert_eq!(pass(&r), [(A + (8 << 20), BIG)]);
        // With more wide views than are kept nothing rests any more; what rests comes back as ever.
        (0..=WIDES as u64).for_each(|n| _ = r.viewed(A + (64 << 20) + n * CELL, 2 << 20));
        r.comes(A + (16 << 20), BIG, 3);
        r.tick(3 * AFTER);
        assert_eq!(pass(&r), []);
        assert!(r.reached(A + (8 << 20), 4));
    }

    #[test]
    fn neighbours_in_one_page_keep_their_own_marks() {
        let r = watched();
        // The second begins in the 4 KiB the first ends in.
        let (first, second) = (A + 100, A + 100 + BIG);
        r.comes(first, BIG, 1);
        r.comes(second, BIG, 2);
        r.tick(AFTER);
        assert_eq!(pass(&r), [(first, BIG), (second, BIG)]);
        assert_eq!(r.wake(first, 4, |_, _| Ok(false)), Ok(1));
        assert!(r.reached(second, 4), "the second still rests, and its first byte says so");
        assert!(!r.reached(first, 4));
        // The first one goes: the second one's marks stay; then it goes, at rest.
        assert!(!r.goes(first, Some(1)));
        assert!(r.reached(second, 4));
        assert!(!r.goes(second, Some(7)), "another object's end is not this one's");
        assert!(r.goes(second, Some(2)), "its memory was let go when it went to rest");
        assert!(!r.reached(second, 4) && !r.reached(first + BIG - 4, 8));
        assert!(r.line().contains("0 may with 0 MiB") && r.line().contains("0 rest now with 0 MiB"), "{}", r.line());
    }

    #[test]
    fn what_the_engine_writes_anew_never_rests_again() {
        let r = watched();
        r.comes(A, BIG, 1);
        r.comes(A + (1 << 20), BIG, 2);
        // By a byte inside it, as a lock inside another object's bytes names it.
        r.stays(A + 4096, 1);
        r.stays(A + (4 << 20), 1);
        r.tick(AFTER);
        assert_eq!(pass(&r), [(A + (1 << 20), BIG)]);
        assert!(!r.reached(A, 4) && !r.goes(A, Some(1)), "nothing is kept of it any more");
        // One at rest that is written comes back first (`buffers::wakes`); if it could not, it stays one that rests.
        r.stays(A + (1 << 20), 1);
        assert!(r.reached(A + (1 << 20), 4));
        assert_eq!(r.wake(A + (1 << 20), 1, |_, _| Ok(false)), Ok(1));
        r.stays(A + (1 << 20), 1);
        r.tick(3 * AFTER);
        assert_eq!(pass(&r), []);
    }

    #[test]
    fn what_the_card_copies_over_never_rests_again() {
        let r = watched();
        (0..3u64).for_each(|n| r.comes(A + n * BIG, BIG, n as usize));
        // A copy that begins in the first and ends in the second.
        r.stays(A + BIG - 16, 32);
        r.tick(AFTER);
        assert_eq!(pass(&r), [(A + 2 * BIG, BIG)]);
    }

    #[test]
    fn one_buffer_over_another_ones_bytes_is_not_kept_twice() {
        let r = watched();
        r.comes(A, BIG, 1);
        r.comes(A + 4096, BIG, 2);
        r.comes(A, BIG, 3);
        assert!(r.line().contains("1 may with"), "{}", r.line());
        r.tick(AFTER);
        assert_eq!(pass(&r), [(A, BIG)]);
        // Whatever else lies there is drawn through the same words.
        assert!(r.reached(A + 4096, 4));
    }

    #[test]
    fn a_look_takes_no_more_than_it_may_and_goes_on_where_it_stopped() {
        let r = watched();
        (0..10u64).for_each(|n| r.comes(A + (n << 20), BIG, n as usize));
        r.tick(AFTER);
        let mut gone = Vec::new();
        assert_eq!(r.pass(AFTER, 4, 3, |at, _| gone.push(at)), 3);
        assert_eq!(r.pass(AFTER, 4, 3, |at, _| gone.push(at)), 3);
        assert_eq!(r.pass(AFTER, 100, 100, |at, _| gone.push(at)), 4);
        gone.sort_unstable();
        assert_eq!(gone, (0..10u64).map(|n| A + (n << 20)).collect::<Vec<_>>());
    }
}
