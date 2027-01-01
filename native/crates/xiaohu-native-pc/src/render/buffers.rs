//! The engine's buffers: which bytes of the title's memory have a copy on the card (`docs/PC_RENDER.md`, "Memory").
//!
//! A buffer object of the engine's names bytes of the title's memory. Most are filled by the processor alone: once, when the object is
//! made, or between a lock and its unlock. The card gets a copy then, at the same address of its own space ([`Space`]). Memory in which both
//! are to see each other's writes at any time is shown to the card where it is, and nothing is ever copied. But only what was opened for that when it
//! was new ([`pieces`]). The dents of a car are such buffers in streamed memory: they get a copy when the engine has filled them ([`Buffers::filled`]).
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use windows::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};

use super::changed::{self, Turn};
use super::{files, noted, porter, rings};
use super::slow::{self, On};
use super::space::{GRANULE, Space, Wants};
use super::through::{self, Not, Open, Through, Way};
use super::written;
use crate::system::{memory, pieces};
use crate::title::get;

/// A buffer object of the engine's as it is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    address: u64,
    len: u64,
    bind: u16,
    flags: u16,
}

/// Its bind bit for constants: the object then has a view record of its own.
const CONSTANTS: u16 = 4;
/// Its bind bit for programs of the card's that write it.
const WRITTEN: u16 = 0x80;
/// The memory flags that say it lies inside another object's bytes.
const INSIDE: u16 = 0x2040;

impl Seen {
    /// # Safety
    /// `object` is a buffer or a texture object of the engine's, alive for the call.
    unsafe fn at(object: usize) -> Seen {
        // SAFETY: the caller's.
        unsafe {
            let bind = get::<u16>(object + 0xe);
            let len = u64::from(get::<u32>(object + 8)) * u64::from(get::<u16>(object + 0xc) & 0xfff);
            let memory = get::<u64>(object + 0x18);
            Seen {
                address: if memory == 0 && bind & CONSTANTS == 0 { get::<u64>(object + 0x38) } else { memory },
                // (What programs read as constants, vertices or indices the engine makes a multiple of 16.)
                len: if bind & 7 != 0 { len.next_multiple_of(16) } else { len },
                bind,
                flags: get::<u16>(object + 0x10),
            }
        }
    }

    fn texture(&self) -> bool {
        self.flags & 0x1f80 == 0x980
    }

    /// The processor and the card see each other's writes in this memory.
    fn coherent(&self) -> bool {
        self.flags & 3 >= 2
    }
}

/// Which bytes are held for which object.
#[derive(Default)]
struct Books {
    by_object: HashMap<usize, (u64, u64)>,
    by_address: BTreeMap<(u64, usize), u64>,
    /// Those of more than [`BIG`], once more.
    big: BTreeMap<(u64, usize), u64>,
}

/// So few buffers are larger that they are looked through by themselves.
const BIG: u64 = 256 << 10;

/// How much of these bytes lies from `address` on (nought: it is not among them).
fn rest(start: u64, len: u64, address: u64) -> u64 {
    if start <= address { start.checked_add(len).map_or(0, |end| end.saturating_sub(address)) } else { 0 }
}

impl Books {
    fn insert(&mut self, object: usize, address: u64, len: u64) {
        self.by_object.insert(object, (address, len));
        self.by_address.insert((address, object), len);
        if len > BIG {
            self.big.insert((address, object), len);
        }
    }
    fn remove(&mut self, object: usize) -> Option<(u64, u64)> {
        let (address, len) = self.by_object.remove(&object)?;
        self.by_address.remove(&(address, object));
        if len > BIG {
            self.big.remove(&(address, object));
        }
        Some((address, len))
    }

    /// See [`Buffers::room_at`]: the nearest first, as that is nearly always the one.
    fn room_at(&self, address: u64, enough: u64) -> u64 {
        let mut best = 0;
        let near = self.by_address.range((address.saturating_sub(BIG), 0)..=(address, usize::MAX)).rev();
        for (&(start, _), &len) in near.chain(self.big.range(..=(address, usize::MAX)).rev()) {
            best = best.max(rest(start, len, address));
            if best >= enough {
                break;
            }
        }
        best
    }
}

/// See the module.
pub(crate) struct Buffers {
    space: Arc<Space>,
    books: Mutex<Books>,
    /// Those shown where they lie, by object: address and bytes.
    in_place: Mutex<HashMap<usize, (u64, u64)>>,
    /// Is told of the view record a buffer of constants was made with (the device wrote it, not the function that says so for the others).
    constants: Box<dyn Fn(usize) + Send + Sync>,
    /// Is told of bytes that the card finds somewhere else from now on ([`Space::hold`]): views of them may be there already.
    moved: Box<dyn Fn(u64, u64) + Send + Sync>,
    counts: Counts,
    left: written::Left,
    through: Through,
    whys: Mutex<HashMap<String, u64>>,
}

#[derive(Default)]
struct Counts {
    made: AtomicU64,
    gone: AtomicU64,
    streamed_out: AtomicU64,
    shown: AtomicU64,
    /// Coherent ones that lie beside memory of the card's: they get a copy at each unlock.
    beside: AtomicU64,
    /// Coherent ones in memory that was not opened when it was new. They get copies, too.
    streamed: AtomicU64,
    /// Those in the block of the frames' data, which is the card's memory itself.
    framed: AtomicU64,
    nowhere: AtomicU64,
    /// Those in the pool of the render targets, which only the card writes: it has memory for them, and there are no bytes to copy.
    pooled: AtomicU64,
    unlocks: AtomicU64,
    parts: AtomicU64,
    bytes: AtomicU64,
    filled: AtomicU64,
    microseconds: AtomicU64,
}

/// Whether the processor may read all of the bytes, of which there are some.
///
/// The game's memory comes and goes in whole pages of ours, so a byte of each is enough. (Windows has a function that says it, but it goes over all
/// the memory round the address that is of the same kind, a page at a time: up to a millisecond, and a hundred models can arrive in one frame.)
fn readable(address: u64, len: u64) -> bool {
    let next = (address + 1).next_multiple_of(GRANULE);
    std::iter::once(address).chain((next..address + len).step_by(GRANULE as usize)).all(|at| files::copied(at, &mut [0]))
}

impl Buffers {
    pub(crate) fn new(space: Arc<Space>, constants: Box<dyn Fn(usize) + Send + Sync>, moved: Box<dyn Fn(u64, u64) + Send + Sync>) -> Buffers {
        Buffers { space, books: Mutex::default(), in_place: Mutex::default(), constants, moved, counts: Counts::default(), left: written::Left::default(), through: Through::default(), whys: Mutex::default() }
    }

    fn in_place(&self) -> MutexGuard<'_, HashMap<usize, (u64, u64)>> {
        self.in_place.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn books(&self) -> MutexGuard<'_, Books> {
        self.books.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn why(&self, whole: &str) {
        let why = whole;
        // (Without its numbers, so that it is one reason.)
        let why = why.split(" at 0x").next().unwrap_or(why);
        let mut n = self.whys.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = n.get_mut(why) {
            *c += 1;
        } else if n.len() < 50 {
            tracing::warn!(whole, "PC renderer: a buffer the card does not get (counted from here on)");
            n.insert(why.to_owned(), 1);
        }
    }

    /// What an object says, with the title's address of its memory (the processor finds the frames' data elsewhere).
    ///
    /// # Safety
    /// As [`Seen::at`].
    unsafe fn seen(&self, object: usize) -> Seen {
        // SAFETY: the caller's.
        let mut s = unsafe { Seen::at(object) };
        s.address = self.space.title_address(s.address);
        s
    }

    /// Copies the processor's bytes at `from` to where the card reads the title's `address`.
    ///
    /// # Safety
    /// `from` is readable for `len` bytes.
    unsafe fn put(&self, address: u64, from: usize, len: u64) {
        // (An older copy of the same bytes does not come behind this one.)
        porter::nothing_in(address, len);
        // SAFETY: the caller's.
        match unsafe { self.space.write(address, from as *const u8, len) } {
            Ok(()) => _ = self.counts.bytes.fetch_add(len, Relaxed),
            Err(why) => self.why(&why),
        }
        // (Behind it: who compares these bytes meanwhile hears of it when he is through.)
        changed::filled(address, len);
    }

    /// The same for all of a buffer that the engine filled anew: of one that is known only what changed is copied ([`changed`]).
    ///
    /// # Safety
    /// As [`Self::put`], and nobody writes the bytes at `from` meanwhile.
    unsafe fn put_anew(&self, s: &Seen, address: u64, from: usize, len: u64) {
        // (No number for the 64 KiB these bytes lie in: some of it is memory both see, or there is none yet.)
        let turn = if !changed::is_for(len) || s.coherent() || self.space.stamp(address, len).is_none() {
            Turn::Whole
        } else if s.bind & WRITTEN != 0 {
            changed::is_the_cards(len);
            Turn::Whole
        } else {
            changed::takes(address, len)
        };
        let (number, mut kept, stretches) = match turn {
            // SAFETY: the caller's.
            Turn::Whole => return unsafe { self.put(address, from, len) },
            Turn::Keep(number) => {
                // SAFETY: the caller's.
                let all = unsafe { std::slice::from_raw_parts(from as *const u8, len as usize) }.to_vec();
                (number, all, std::iter::once(0..len as usize).collect())
            }
            Turn::Compare(number, kept) => {
                // SAFETY: the caller's.
                let now = unsafe { std::slice::from_raw_parts(from as *const u8, len as usize) };
                let stretches = changed::differing(now, &kept);
                (number, kept, stretches)
            }
        };
        // (An older copy of the same bytes does not come behind this one.)
        porter::nothing_in(address, len);
        let mut copied = 0;
        for s in stretches {
            // What goes to the card is what is kept, whatever becomes of the engine's bytes from here on.
            // SAFETY: the caller's: `kept` is as long.
            unsafe { std::ptr::copy_nonoverlapping((from + s.start) as *const u8, kept[s.clone()].as_mut_ptr(), s.len()) };
            // SAFETY: bytes of our own.
            if let Err(why) = unsafe { self.space.write(address + s.start as u64, kept[s.clone()].as_ptr(), s.len() as u64) } {
                changed::forget(address, len);
                return self.why(&why);
            }
            copied += s.len() as u64;
        }
        self.counts.bytes.fetch_add(copied, Relaxed);
        changed::back(address, number, kept, copied);
    }

    /// Whether a buffer both use lies in memory that was opened for the card when it was new. Opened later, by its address, a page of streamed memory
    /// would never go back to Windows, and what others write into it at that moment could be lost.
    fn may_be_shown(&self, s: &Seen) -> bool {
        /// How many are told of.
        const TOLD: u64 = 8;
        let yes = pieces::around(s.address as usize).is_some();
        if !yes && self.counts.streamed.fetch_add(1, Relaxed) < TOLD {
            tracing::info!("PC renderer: a buffer the processor and the card both use lies in streamed memory, and gets copies: {s:x?}");
        }
        yes
    }

    /// Where the bytes of a buffer lie that both use and that has memory of the card's: its processor does not see what the card writes.
    pub(crate) fn on_card(&self, object: usize) -> Option<(u64, u64)> {
        let books = self.books();
        let held = books.by_object.get(&object).copied();
        // SAFETY: an object in the books is alive: the engine says when one goes, and that waits for them.
        held.filter(|_| unsafe { self.seen(object) }.coherent())
    }

    /// How many bytes remain from `address` to the end of the title's buffer containing it, if one is known. `enough`: nobody asks for more than that, so
    /// the first buffer with so much ends the search. (This is asked for each packed geometry of the rays in every frame, among some 84,000 buffers.)
    pub(crate) fn room_at(&self, address: u64, enough: u64) -> Option<u64> {
        let mut best = self.books().room_at(address, enough);
        if best < enough {
            for &(start, len) in self.in_place().values() {
                best = best.max(rest(start, len, address));
            }
        }
        (best != 0).then_some(best)
    }
    fn took(&self, began: Instant) {
        self.counts.microseconds.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        slow::spent(On::Buffers, began.elapsed());
    }

    /// The engine made a buffer, or made it again; its first bytes are in its memory.
    ///
    /// # Safety
    /// `object` is a buffer object of the engine's, alive for the call.
    pub(crate) unsafe fn created(&self, object: usize) {
        let began = Instant::now();
        // SAFETY: the caller's.
        let s = unsafe { self.seen(object) };
        self.let_go(object);
        noted::gone(s.address, s.len);
        self.left.made(s.address);
        self.through.is_no_longer(s.address);
        self.counts.made.fetch_add(1, Relaxed);
        if self.space.in_arena(s.address) {
            self.space.in_place(s.address, s.len);
            self.counts.framed.fetch_add(1, Relaxed);
            return;
        }
        if s.texture() || s.len == 0 || !Space::holds(s.address, s.len) {
            self.counts.nowhere.fetch_add(1, Relaxed);
            if s.address != 0 && s.len != 0 && !s.texture() {
                self.why(&format!("a buffer past the space's end at {:#x}: {s:?}", s.address));
            }
            return;
        }
        // SAFETY: the caller's.
        let alone = unsafe { rings::alone(get(object + 8), get(object + 0xc), s.bind) };
        let shown = if s.coherent() && !alone && self.may_be_shown(&s) {
            match self.space.show(s.address, s.len, Wants::Buffer) {
                Ok(true) => {
                    self.counts.shown.fetch_add(1, Relaxed);
                    self.in_place().insert(object, (s.address, s.len));
                    true
                }
                Ok(false) => {
                    self.counts.beside.fetch_add(1, Relaxed);
                    false
                }
                Err(why) => {
                    self.why(&why);
                    false
                }
            }
        } else {
            false
        };
        if !shown {
            match self.space.hold(s.address, s.len) {
                Ok(moved) => {
                    self.books().insert(object, s.address, s.len);
                    if memory::in_pool(s.address) {
                        self.counts.pooled.fetch_add(1, Relaxed);
                    } else if readable(s.address, s.len) {
                        // SAFETY: just looked.
                        unsafe { self.put(s.address, s.address as usize, s.len) };
                    } else {
                        self.why("memory the processor cannot read");
                    }
                    if moved {
                        (self.moved)(s.address, s.len);
                    }
                }
                Err(why) => self.why(&why),
            }
        }
        if s.bind & CONSTANTS != 0 {
            // SAFETY: the caller's: such an object has its record's address there.
            let record = unsafe { get::<usize>(object + 0x38) };
            if record != 0 {
                (self.constants)(record);
            }
        }
        self.took(began);
    }

    /// The processor is through with writing, by the engine's record of its lock (before the engine's own function ends that). `written`: how many bytes
    /// from the first on it wrote, where that is known without the record ([`written::bytes`]).
    ///
    /// # Safety
    /// `lock` is a lock of the engine's (64 bytes), its object and the memory it hands out alive for the call.
    pub(crate) unsafe fn unlocked(&self, lock: usize, written: Option<u64>) {
        const TO_READ: u8 = 1;
        // SAFETY: the caller's.
        let (from, object, mode) = unsafe { (get::<usize>(lock), get::<usize>(lock + 0x30), get::<u8>(lock + 0x3c)) };
        if from == 0 || object == 0 || mode == TO_READ {
            return;
        }
        let began = Instant::now();
        // SAFETY: the caller's.
        let s = unsafe { self.seen(object) };
        if let Some(open) = through::closes(from) {
            // SAFETY: the caller's: what was filled here since the lock.
            unsafe { self.straight_done(&s, from, open, written) };
            return self.took(began);
        }
        self.through.filled_as_ever(s.address);
        if self.space.in_arena(s.address) {
            self.space.in_place(s.address, s.len);
            return;
        }
        if s.texture() {
            // Rows of texels, which the card copies from where it has memory for them.
            // SAFETY: the caller's: the lock says how many bytes it handed out.
            let len = u64::from(unsafe { get::<u32>(lock + 0x18) });
            if len != 0 && self.space.backed(from as u64, len) {
                // SAFETY: the memory of the lock.
                unsafe { self.put(from as u64, from, len) };
            }
            return;
        }
        if s.len == 0 || !Space::holds(s.address, s.len) {
            return;
        }
        // SAFETY: the caller's: what was written, if the engine says it (from the first byte of the whole).
        let [begin, end] = unsafe { get::<[u64; 2]>(lock + 0x20) };
        let inside = s.flags & INSIDE != 0;
        let part = !inside && begin < end && end <= s.len;
        let (at, len) = if part { (begin, end - begin) } else { (0, s.len) };
        self.counts.unlocks.fetch_add(1, Relaxed);
        self.counts.parts.fetch_add(u64::from(part), Relaxed);
        // (Inside another object's bytes the pointer says where.)
        let address = if inside { from as u64 } else { s.address };
        if s.len == super::noise_cycle::FRAME_CB_BYTES && at == 0 && len == super::noise_cycle::FRAME_CB_BYTES {
            // SAFETY: locked write buffer of length 0x800 (`WORDS_OFFSET + 20 <= 0x800`).
            let words = unsafe { get::<super::noise_cycle::CounterWords>(from + super::noise_cycle::WORDS_OFFSET) };
            if let Some(extended) = super::noise_cycle::rewrite(object, words) {
                // SAFETY: writable lock buffer before copy/porter submission.
                unsafe { ((from + super::noise_cycle::WORDS_OFFSET) as *mut u32).write_unaligned(extended) };
            }
        }
        // (Of the bones and the vehicles the engine fills some entries, and which ones is noted: the card has the rest since this buffer's unlock before.)
        if let Some(which) = noted::of(lock).filter(|_| !inside && !part) {
            let may = from as u64 == address && s.bind & WRITTEN == 0;
            // SAFETY: the memory of the lock, all of which is copied from there as ever.
            if let Some(parts) = unsafe { noted::taken(which, address, from as *const u8, len, may) } {
                // SAFETY: parts of the same.
                parts.into_iter().for_each(|r| unsafe { self.put(address + r.start as u64, from + r.start, r.len() as u64) });
                return self.took(began);
            }
        }
        // (Behind it nothing has changed since the unlock before, or since the buffer was made: the card has that.)
        if let Some(written) = written.filter(|&w| !inside && !part && w < len) {
            // SAFETY: the memory of the lock.
            unsafe { self.left.out(address, from, written, len) };
            if written != 0 {
                // SAFETY: the written prefix of the lock's memory.
                unsafe {
                    if from as u64 == address && porter::takes(&self.space, address + at, written) {
                        changed::forget(address + at, written);
                        self.counts.bytes.fetch_add(written, Relaxed);
                    } else {
                        self.put(address + at, from + at as usize, written);
                    }
                }
            }
            self.took(began);
            return;
        }
        // SAFETY: the memory of the lock, or the part of it that was written. What is left to the porter is the buffer's own memory, where the console's
        // card would read it: the engine leaves it alone until the card has read it, and says here when it goes.
        unsafe {
            if !part && changed::is_for(len) {
                self.put_anew(&s, address, from, len);
            } else if from as u64 == address && porter::takes(&self.space, address + at, len) {
                changed::forget(address + at, len);
                self.counts.bytes.fetch_add(len, Relaxed);
            } else {
                self.put(address + at, from + at as usize, len);
            }
        }
        self.took(began);
    }

    /// Of the buffer whose bytes begin at `address`, if the engine may write `len` of them where the card has them: how many it has.
    fn straight(&self, address: u64, len: u64) -> Option<u64> {
        let known = {
            let books = self.books();
            let mut here = books.by_address.range((address, 0)..=(address, usize::MAX));
            let first = here.next().map(|(&(_, object), &whole)| (object, whole));
            // (Another one over the same bytes would copy them from the title's memory.)
            let alone = |whole: u64| {
                books.by_address.range((address, usize::MAX)..(address + whole, 0)).next().is_none()
                    && books.by_address.range(..(address, 0)).next_back().is_none_or(|(&(at, _), &len)| at + len <= address)
            };
            first.filter(|&(object, whole)| {
                // SAFETY: an object in the books is alive: the engine says when one goes, and that waits for them.
                let s = unsafe { self.seen(object) };
                here.next().is_none() && len <= whole && alone(whole) && s.address == address && s.len == whole && !s.texture() && !s.coherent() && s.flags & INSIDE == 0
            })
        };
        let not = |why| {
            self.through.not(why);
            None
        };
        match known {
            None => not(Not::Known),
            Some((_, whole)) if !self.space.written_in_place(address, whole) => not(Not::InPlace),
            Some((_, whole)) => Some(whole),
        }
    }

    /// The title's memory at `address` is to be as new as the card's again, but for the first `fresh` bytes, which the engine writes now.
    fn as_new(&self, address: u64, fresh: u64) {
        let Some(old) = self.through.is_no_longer(address).filter(|&old| old > fresh) else { return };
        let from = address + fresh;
        if self.space.written_in_place(from, old - fresh) {
            // SAFETY: bytes of a live buffer of the engine's that it has locked: nobody else is there, and the card has them elsewhere.
            unsafe { self.space.read(from, from as *mut u8, old - fresh) };
            self.through.brought_back(old - fresh);
        }
    }

    /// The engine is about to copy `len` bytes from `from` to a buffer that it has locked, whose lock said `to`. Whether that is done: they are on the card then,
    /// and nowhere else.
    ///
    /// # Safety
    /// `from` is readable for `len` bytes; the engine writes nothing else to the buffer before its unlock, which comes next for it on this thread.
    pub(crate) unsafe fn fills(&self, to: usize, from: usize, len: u64) -> bool {
        let (way, address) = (through::now(), to as u64);
        if way != Way::AsEver
            && let Some(whole) = self.straight(address, len)
        {
            let began = Instant::now();
            // (An older copy of the same bytes does not come behind this one.)
            porter::nothing_in(address, whole);
            // (None is one of them too: then the card keeps what it has.)
            // SAFETY: the caller's.
            let done = if len == 0 { Ok(()) } else { unsafe { self.space.write(address, from as *const u8, len) } };
            changed::forget(address, whole);
            self.took(began);
            match done {
                Ok(()) => {
                    self.through.copied(len, began.elapsed());
                    if way == Way::Straight {
                        // (Before the unlock: from here on the title's memory is old.)
                        self.through.is_behind(address, len);
                        through::opens(to, Open::Copied(len));
                        return true;
                    }
                    through::opens(to, Open::Both(len));
                }
                Err(why) => self.why(&why),
            }
        }
        self.as_new(address, len);
        false
    }

    /// The engine has locked a buffer and is about to write entries into it, one behind the other from the first on, and to read none: if the card's memory
    /// lies in one piece the lock says that.
    ///
    /// # Safety
    /// `lock` is a lock of the engine's (64 bytes), just made on this thread, for such a writer.
    pub(crate) unsafe fn hands_out(&self, lock: usize) {
        // SAFETY: the caller's.
        let from = unsafe { get::<usize>(lock) };
        let (way, address) = (through::now(), from as u64);
        if from == 0 {
            return;
        }
        if way != Way::AsEver
            && let Some(whole) = self.straight(address, 1)
        {
            if way == Way::Checked {
                through::opens(from, Open::ToCompare);
            } else if let Some(card) = self.space.one_piece(address, whole) {
                // (An older copy of the same bytes does not come behind what is written now.)
                porter::nothing_in(address, whole);
                changed::forget(address, whole);
                through::opens(card, Open::HandedOut(address));
                // SAFETY: the lock's pointer, the caller's.
                unsafe { (lock as *mut usize).write_unaligned(card) };
                return;
            } else {
                self.through.not(Not::OnePiece);
            }
        }
        self.as_new(address, 0);
    }

    /// The unlock of a buffer that was filled straight on the card. `from`: what its lock said; `written`: as for [`Self::unlocked`].
    ///
    /// # Safety
    /// As [`Self::unlocked`], with `s` its object.
    unsafe fn straight_done(&self, s: &Seen, from: usize, open: Open, written: Option<u64>) {
        let all = written.unwrap_or(s.len).min(s.len);
        let (n, compare) = match open {
            Open::Copied(n) => (n, false),
            Open::HandedOut(address) => {
                self.space.was_written(address, all);
                self.through.is_behind(address, all);
                (all, false)
            }
            Open::Both(n) => (n, true),
            Open::ToCompare => {
                // SAFETY: the memory of the lock.
                unsafe { self.put(s.address, from, all) };
                (all, true)
            }
        };
        // (What an unlock as ever copies.)
        let spared = if written::is_on() { all } else { s.len };
        self.counts.unlocks.fetch_add(1, Relaxed);
        self.left.made(s.address);
        let turn = self.through.unlocked(n, spared, self.space.frames());
        if !compare {
            return;
        }
        let len = if s.bind & WRITTEN != 0 { n } else { s.len };
        let differs = through::looked_at(n, len, turn).into_iter().find_map(|r| {
            let mut card = vec![0; (r.end - r.start) as usize];
            // SAFETY: room of our own; the memory of the lock.
            let own = unsafe {
                self.space.read(s.address + r.start, card.as_mut_ptr(), card.len() as u64);
                std::slice::from_raw_parts((from as u64 + r.start) as *const u8, card.len())
            };
            card.iter().zip(own).position(|(a, b)| a != b).map(|at| r.start + at as u64)
        });
        self.through.compared(s.address, differs);
        if differs.is_some() {
            // SAFETY: the memory of the lock.
            unsafe { self.put(s.address, from, s.len) };
        }
    }

    /// The processor wrote a buffer's bytes without a lock (the engine's copies of vertices for its editor).
    ///
    /// # Safety
    /// As [`Self::created`].
    pub(crate) unsafe fn filled(&self, object: usize) {
        let held = self.books().by_object.get(&object).copied();
        if let Some((address, len)) = held {
            self.counts.filled.fetch_add(1, Relaxed);
            // SAFETY: the memory of a live buffer of the engine's.
            unsafe { self.put(address, address as usize, len) };
        }
    }

    /// The engine gives a buffer's memory up.
    pub(crate) fn released(&self, object: usize) {
        if self.let_go(object) {
            self.counts.gone.fetch_add(1, Relaxed);
        }
    }

    fn let_go(&self, object: usize) -> bool {
        let both = self.in_place().remove(&object);
        if let Some((address, len)) = both {
            porter::nothing_in(address, len);
            self.space.no_longer(address, len);
        }
        let held = self.books().remove(object);
        // (Behind that: whoever has a copy recorded looks into the books once more, `hooks::ring_written`.)
        rings::gone(object);
        if let Some((address, len)) = held {
            porter::nothing_in(address, len);
            changed::gone(address, len);
            noted::gone(address, len);
            self.through.is_no_longer(address);
            self.space.let_go(address, len);
        }
        held.is_some()
    }

    /// Streamed memory goes back: the buffers that lie in it are gone, whatever becomes of their objects.
    pub(crate) fn streamed_out(&self, address: u64, len: u64) {
        porter::nothing_in(address, len.max(1));
        changed::gone(address, len.max(1));
        noted::gone(address, len);
        let (objects, gone) = {
            let mut b = self.books();
            let objects: Vec<usize> = b.by_address.range((address, 0)..(address + len.max(1), 0)).map(|((_, object), _)| *object).collect();
            let gone: Vec<(u64, u64)> = objects.iter().filter_map(|&o| b.remove(o)).collect();
            (objects, gone)
        };
        objects.into_iter().for_each(rings::gone);
        let both: Vec<_> = self.in_place().extract_if(|_, (a, _)| a.wrapping_sub(address) < len.max(1)).map(|(_, bytes)| bytes).collect();
        both.into_iter().for_each(|(address, len)| self.space.no_longer(address, len));
        self.counts.streamed_out.fetch_add(gone.len() as u64, Relaxed);
        for (address, len) in gone {
            self.through.is_no_longer(address);
            self.space.let_go(address, len);
        }
    }

    /// Every buffer there is, by address: its bytes, bind and memory flags, whether the card reads the title's own memory there, and for those
    /// that are meant to be read there what the system says of that memory.
    ///
    /// # Safety
    /// The engine makes and releases no buffer meanwhile (else a line is wrong).
    pub(crate) unsafe fn all(&self) -> String {
        let meant = self.in_place().clone();
        let mut all: Vec<(u64, u64, usize, bool)> = self.books().by_object.iter().map(|(&o, &(a, len))| (a, len, o, false)).collect();
        all.extend(meant.into_iter().map(|(o, (a, len))| (a, len, o, true)));
        all.sort_unstable();
        let mut text = String::new();
        for (address, len, object, meant) in all {
            // SAFETY: the caller's: an object that is alive.
            let s = unsafe { Seen::at(object) };
            let there = self.space.pointer(address) == Some(address as *mut u8);
            text += &format!("{address:#x} +{len:#x} object {object:#x} bind {:#x} flags {:#x} {}", s.bind, s.flags, if there { "title" } else { "card" });
            if meant {
                let mut m = MEMORY_BASIC_INFORMATION::default();
                // SAFETY: a plain query into our own structure.
                unsafe { VirtualQuery(Some(address as *const _), &mut m, size_of_val(&m)) };
                text += &format!(
                    " MEANT allocation {:#x} region {:#x} +{:#x} protect {:#x} type {:#x}",
                    m.AllocationBase as usize, m.BaseAddress as usize, m.RegionSize, m.Protect.0, m.Type.0
                );
            }
            text.push('\n');
        }
        text
    }

    pub(crate) fn line(&self) -> String {
        let c = &self.counts;
        let n = |v: &AtomicU64| v.load(Relaxed);
        let held = self.books().by_object.len();
        format!(
            "buffers: {} made ({} shown in place, {} beside memory of the card's, {} in the frames' data, {} the card's alone, {} without memory), {} gone, {} streamed out, {held} held; {} unlocks ({} of a part), \
             {} filled; {} MiB copied, {:.1} ms; {:?}",
            n(&c.made),
            n(&c.shown),
            n(&c.beside),
            n(&c.framed),
            n(&c.pooled),
            n(&c.nowhere),
            n(&c.gone),
            n(&c.streamed_out),
            n(&c.unlocks),
            n(&c.parts),
            n(&c.filled),
            n(&c.bytes) >> 20,
            n(&c.microseconds) as f64 / 1000.0,
            self.whys.lock().unwrap_or_else(|e| e.into_inner()),
        ) + &changed::line()
            + &noted::line()
            + &rings::line()
            + &self.left.line()
            + &self.through.line()
            + &if memory::pool_is_told() {
                let all: Vec<(u64, u64, u64)> = self.books().by_object.values().map(|&(at, len)| (at, len, len)).collect();
                memory::pool_pages("buffers", all.into_iter())
            } else {
                String::new()
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The quick search says what looking at every buffer says, up to what is enough.
    #[test]
    fn room_is_found_as_by_looking_at_all() {
        let (mut books, mut seed) = (Books::default(), 7u64);
        let mut next = |most: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % most
        };
        for object in 0..3000usize {
            let len = if object % 50 == 0 { BIG + 1 + next(16 << 20) } else { 1 + next(if object % 7 == 0 { BIG } else { 6000 }) };
            books.insert(object, next(64 << 20), len);
        }
        (0..3000usize).filter(|object| object % 3 == 0).for_each(|object| assert!(books.remove(object).is_some()));
        for _ in 0..4000 {
            let address = next(70 << 20);
            let all = books.by_object.values().map(|&(start, len)| rest(start, len, address)).max().unwrap();
            for enough in [1, 348, 70_000, BIG + 5, u64::MAX] {
                assert_eq!(books.room_at(address, enough).min(enough), all.min(enough), "{address:#x} {enough}");
            }
        }
        assert_eq!((rest(u64::MAX - 3, 9, u64::MAX), rest(5, 3, 4), rest(5, 3, 7), rest(5, 3, 8)), (0, 0, 1, 0));
    }
    use crate::render::testgpu::Gpu;
    use windows::Win32::System::Memory::{MEM_COMMIT, MEM_DECOMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};

    /// Memory at an address of the title's, for good.
    fn memory(at: usize, bytes: usize) -> usize {
        // SAFETY: a plain reservation of our own.
        let p = unsafe { VirtualAlloc(Some(at as *const _), bytes, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_eq!(p, at, "the place is free");
        p
    }

    fn put<T>(at: usize, value: T) {
        // SAFETY: memory of the test's.
        unsafe { (at as *mut T).write_unaligned(value) }
    }

    /// An engine's buffer: its bytes' address, count, stride, bind and memory flags.
    fn object(address: usize, count: u32, stride: u16, bind: u16, flags: u16) -> Box<[u64; 9]> {
        let o = Box::new([0u64; 9]);
        let at = o.as_ptr() as usize;
        put(at + 8, count);
        put(at + 0xc, stride);
        put(at + 0xe, bind);
        put(at + 0x10, flags);
        put(at + 0x18, address);
        o
    }

    fn lock(pointer: usize, object: usize, part: [u64; 2], mode: u8) -> Box<[u64; 8]> {
        let l = Box::new([0u64; 8]);
        let at = l.as_ptr() as usize;
        put(at, pointer);
        put(at + 0x20, part);
        put(at + 0x30, object);
        put(at + 0x3c, mode);
        l
    }

    #[test]
    fn bytes_with_a_page_missing_are_not_read() {
        const AT: usize = 0x9_4e00_0000;
        const BYTES: usize = 4 * GRANULE as usize;
        // Memory behind the first, the second and the fourth page.
        // SAFETY: plain reservations of our own.
        unsafe {
            assert_eq!(VirtualAlloc(Some(AT as *const _), BYTES, MEM_RESERVE, PAGE_READWRITE) as usize, AT, "the place is free");
            for page in [0, 1, 3] {
                assert!(!VirtualAlloc(Some((AT + page * GRANULE as usize) as *const _), GRANULE as usize, MEM_COMMIT, PAGE_READWRITE).is_null());
            }
        }
        let (at, page) = (AT as u64, GRANULE);
        for (from, len, there) in [
            (0, 1, true),
            (0, 2 * page, true),
            (page - 1, 2, true),
            (8, 2 * page - 8, true),
            (8, 2 * page - 7, false),
            (2 * page - 1, 1, true),
            (2 * page - 1, 2, false),
            (2 * page, 16, false),
            (page, 3 * page, false),
            (3 * page, page, true),
            (3 * page + 5, page, false),
        ] {
            assert_eq!(readable(at + from, len), there, "{from:#x} +{len:#x}");
        }
        assert!(!readable(0x10, 16));
    }

    #[test]
    fn the_card_has_what_the_processor_wrote_as_long_as_the_buffer_lives() {
        let Some(gpu) = Gpu::get() else { return };
        const AT: usize = 0x9_4000_0000;
        let m = memory(AT, 1 << 20);
        let space = Arc::new(Space::new(&gpu.device).expect("the space"));
        let (told, went) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
        let buffers = Buffers::new(space.clone(), {
            let told = told.clone();
            Box::new(move |record| told.lock().unwrap().push(record))
        }, {
            let went = went.clone();
            Box::new(move |address, len| went.lock().unwrap().push((address, len)))
        });
        let on_card = |at: usize| gpu.word_at(&space, at as u64);
        let at = |o: &Box<[u64; 9]>| o.as_ptr() as usize;

        // Made with bytes in it, 20 of them rounded up to 32 (vertices).
        put(m + 0x100, [1u32, 2, 3, 4, 5]);
        let a = object(m + 0x100, 5, 4, 1, 0);
        // SAFETY: objects and locks of the test's, here and below.
        unsafe { buffers.created(at(&a)) };
        assert_eq!([0, 4, 16].map(|i| on_card(m + 0x100 + i)), [1, 2, 5]);
        assert_eq!(buffers.books().by_object[&at(&a)], ((m + 0x100) as u64, 32));
        // Written again, but the lock says only which part; then all of it; a lock to read changes nothing.
        put(m + 0x100, [10u32, 20, 30, 40, 50]);
        unsafe { buffers.unlocked(lock(m + 0x100, at(&a), [4, 12], 2).as_ptr() as usize, None) };
        assert_eq!([0, 4, 8, 12].map(|i| on_card(m + 0x100 + i)), [1, 20, 30, 4]);
        put(m + 0x100, [11u32, 21]);
        unsafe { buffers.unlocked(lock(m + 0x100, at(&a), [0, 0], 1).as_ptr() as usize, None) };
        assert_eq!(on_card(m + 0x100), 1);
        unsafe { buffers.unlocked(lock(m + 0x100, at(&a), [0, 0], 2).as_ptr() as usize, None) };
        assert_eq!([0, 4, 8].map(|i| on_card(m + 0x100 + i)), [11, 21, 30]);
        // How far it wrote is known without the lock: that much is copied, and never more than there is.
        put(m + 0x100, [13u32, 23, 33]);
        unsafe { buffers.unlocked(lock(m + 0x100, at(&a), [0, 0], 2).as_ptr() as usize, Some(8)) };
        assert_eq!([0, 4, 8].map(|i| on_card(m + 0x100 + i)), [13, 23, 30]);
        unsafe { buffers.unlocked(lock(m + 0x100, at(&a), [0, 0], 2).as_ptr() as usize, Some(0)) };
        assert_eq!(on_card(m + 0x108), 30);
        unsafe { buffers.unlocked(lock(m + 0x100, at(&a), [8, 12], 2).as_ptr() as usize, Some(4)) };
        assert_eq!(on_card(m + 0x108), 33);
        put(m + 0x108, 34u32);
        unsafe { buffers.unlocked(lock(m + 0x100, at(&a), [0, 0], 2).as_ptr() as usize, Some(1 << 40)) };
        assert_eq!(on_card(m + 0x108), 34);
        put(m + 0x100, [11u32, 21, 30]);
        unsafe { buffers.unlocked(lock(m + 0x100, at(&a), [0, 0], 2).as_ptr() as usize, None) };
        // Without a lock.
        put(m + 0x100, 12u32);
        unsafe { buffers.filled(at(&a)) };
        assert_eq!(on_card(m + 0x100), 12);

        // Memory both write is shown in place, if it was opened when it was new: nothing is copied, nothing is held.
        pieces::open_with(&gpu.device).expect("a device that opens memory");
        let new = pieces::new(1 << 20, 0).expect("a piece") + 0x2_0000;
        let b = object(new, 64, 4, 0, 2);
        unsafe { buffers.created(at(&b)) };
        put(new, 77u32);
        assert_eq!((on_card(new), space.pointer(new as u64).is_none_or(|p| p as usize == new)), (77, true));
        // Streamed memory was not: a copy when it is made and whenever the engine has filled it, and Windows gets the page back.
        let dents = object(m + 0x8_0000, 16, 4, 1, 2);
        put(m + 0x8_0000, 70u32);
        unsafe { buffers.created(at(&dents)) };
        put(m + 0x8_0000, 71u32);
        assert_eq!((space.is_shown((m + 0x8_0000) as u64), on_card(m + 0x8_0000)), (false, 70));
        unsafe { buffers.filled(at(&dents)) };
        assert_eq!((on_card(m + 0x8_0000), space.opened_by_address()), (71, 0));
        buffers.released(at(&dents));
        // SAFETY: memory of the test's that nobody has any more.
        unsafe { VirtualFree((m + 0x8_0000) as *mut _, 0x1_0000, MEM_DECOMMIT) }.expect("the page goes back");
        // Shown because a view of it came first: the buffer has the card's memory all the same, and who has views of it is told.
        let early = (m + 0x5_0000) as u64;
        assert_eq!(space.show(early, 64, Wants::Perhaps), Ok(true));
        let f = object(m + 0x5_0000, 16, 4, 0, 0);
        put(m + 0x5_0000, 8u32);
        unsafe { buffers.created(at(&f)) };
        assert_eq!((space.is_shown(early), on_card(m + 0x5_0000), std::mem::take(&mut *went.lock().unwrap())), (false, 8, vec![(early, 64)]));
        put(m + 0x5_0000, 9u32);
        assert_eq!(on_card(m + 0x5_0000), 8);
        buffers.released(at(&f));
        // The one both use goes, and nobody needs the title's memory there any more; made again it does.
        assert!(!space.may_go(new as u64));
        buffers.released(at(&b));
        assert!(space.may_go(new as u64));
        unsafe { buffers.created(at(&b)) };
        unsafe { buffers.created(at(&b)) };
        buffers.released(at(&b));
        assert!(space.may_go(new as u64) && went.lock().unwrap().is_empty());
        // Beside memory of the card's it gets a copy like the others.
        put(m + 0x200, 5u32);
        let c = object(m + 0x200, 4, 4, 0, 3);
        unsafe { buffers.created(at(&c)) };
        put(m + 0x200, 6u32);
        assert_eq!(on_card(m + 0x200), 5);
        unsafe { buffers.unlocked(lock(m + 0x200, at(&c), [0, 0], 2).as_ptr() as usize, None) };
        assert_eq!(on_card(m + 0x200), 6);

        // Constants: the record is passed on.
        let d = object(m + 0x3000, 4, 16, CONSTANTS, 0);
        put(at(&d) + 0x38, 0x1234usize);
        unsafe { buffers.created(at(&d)) };
        assert_eq!(*told.lock().unwrap(), [0x1234]);

        // Gone: by the engine's word, by streaming, and because the object was made again.
        let far = memory(AT + (32 << 20), 1 << 20);
        buffers.released(at(&a));
        buffers.released(at(&a));
        put(at(&d) + 0x18, far);
        unsafe { buffers.created(at(&d)) };
        assert_eq!(buffers.books().by_address.keys().copied().collect::<Vec<_>>(), [((m + 0x200) as u64, at(&c)), (far as u64, at(&d))]);
        assert!(space.backed(far as u64, 64));
        buffers.streamed_out(far as u64, 0x1000);
        assert_eq!(buffers.books().by_object.len(), 1);
        buffers.released(at(&d));
        // (The memory goes some frames later, and only what nobody holds.)
        (0..10).for_each(|_| space.frame());
        assert!(space.backed((m + 0x200) as u64, 16) && !space.backed(far as u64, 16));
        // An object whose memory cannot be read has some on the card all the same.
        let e = object(AT + (64 << 20), 4, 4, 0, 0);
        unsafe { buffers.created(at(&e)) };
        assert_eq!(buffers.whys.lock().unwrap().keys().cloned().collect::<Vec<_>>(), ["memory the processor cannot read"]);
        // One in the pool of the render targets has too, and there it is as it should be.
        let pool = memory::pool_range(1 << 20);
        let f = object(pool + 0x100, 4, 4, 0, 1);
        // SAFETY: an object of the test's.
        unsafe { buffers.created(at(&f)) };
        assert!(space.backed(pool as u64 + 0x100, 16) && memory::in_pool(pool as u64) && !memory::in_pool(pool as u64 + (1 << 20)));
        assert_eq!((buffers.whys.lock().unwrap().values().sum::<u64>(), buffers.counts.pooled.load(Relaxed)), (1, 1));
        assert!(gpu.complaints().is_empty());
    }

    /// What the engine fills straight on the card is there, its own memory is left alone, and when a buffer is filled as ever again the card still has all that was
    /// written last. Compared, both ways come to the same.
    #[test]
    fn what_goes_straight_to_the_card_is_all_there_whichever_way_comes_next() {
        let Some(gpu) = Gpu::get() else { return };
        const AT: usize = 0x9_7000_0000;
        const BYTES: usize = 3 << 20;
        let m = memory(AT, 8 << 20);
        let space = Arc::new(Space::new(&gpu.device).expect("the space"));
        let buffers = Buffers::new(space.clone(), Box::new(|_| ()), Box::new(|_, _| ()));
        let at = |o: &Box<[u64; 9]>| o.as_ptr() as usize;
        let on_card = |place: usize| gpu.word_at(&space, (m + place) as u64);
        // SAFETY: inside the test's memory.
        let own = |place: usize| unsafe { get::<u32>(m + place) };
        // It begins and ends within 64 KiB, and the card's memory for it is in more than one piece.
        let from = 0x100;
        let a = object(m + from, BYTES as u32 / 4, 4, 8, 0);
        // SAFETY: objects, locks and bytes of the test's, here and below.
        unsafe { buffers.created(at(&a)) };
        if !space.written_in_place((m + from) as u64, BYTES as u64) {
            return;
        }
        // The engine's call, and whether the title's memory has the bytes then; its unlock, and how many bytes that copied.
        let fills = |value: u32, len: usize| {
            let bytes = vec![value; len / 4];
            let done = unsafe { buffers.fills(m + from, bytes.as_ptr() as usize, len as u64) };
            if !done {
                unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr().cast::<u8>(), (m + from) as *mut u8, len) };
            }
            let before = buffers.counts.bytes.load(Relaxed);
            unsafe { buffers.unlocked(lock(m + from, at(&a), [0, 0], 2).as_ptr() as usize, None) };
            (done, buffers.counts.bytes.load(Relaxed) - before)
        };
        let (first, middle, last) = (from, from + BYTES / 2, from + BYTES - 4);
        through::TEST.set(Some(Way::Straight));
        assert_eq!(fills(1, BYTES), (true, 0));
        assert_eq!([first, middle, last].map(on_card), [1; 3]);
        assert_eq!([first, middle, last].map(own), [0; 3], "the title's memory is left alone");
        // Less of it, and nothing: the rest stays.
        assert_eq!((fills(2, 4096), fills(9, 0)), ((true, 0), (true, 0)));
        assert_eq!([first, middle, last].map(on_card), [2, 1, 1]);
        // As ever again, with less still: all of the title's memory goes to the card, and what is behind the new bytes is what the card had.
        through::TEST.set(Some(Way::AsEver));
        assert_eq!(fills(3, 64), (false, BYTES as u64));
        assert_eq!([first, first + 60, first + 64, middle, last].map(on_card), [3, 3, 2, 1, 1]);
        assert_eq!([first + 64, middle, last].map(own), [2, 1, 1]);
        // Both ways at once: the same.
        through::TEST.set(Some(Way::Checked));
        assert_eq!(fills(4, BYTES / 2), (false, 0));
        assert_eq!([first, middle - 4, middle, last].map(on_card), [4, 4, 1, 1]);
        let line = buffers.through.says();
        assert!(line.ends_with("; 1 compared, 0 differed"), "{line}");
        // The two differ: that is seen, and the card gets what the engine has.
        // (In the piece that is this look's.)
        let changed = first + 4 * (32 << 10) + 8;
        put(m + changed, 77u32);
        let bytes = [5u32; 2];
        assert!(!unsafe { buffers.fills(m + from, bytes.as_ptr() as usize, 8) });
        unsafe { buffers.unlocked(lock(m + from, at(&a), [0, 0], 2).as_ptr() as usize, None) };
        assert!(buffers.through.says().ends_with("; 2 compared, 1 differed"));
        assert_eq!([changed, middle].map(on_card), [77, 1]);
        // Somebody else fills one that is old in the title's memory: that is said.
        through::TEST.set(Some(Way::Straight));
        assert!(fills(6, 64).0 && buffers.through.says().contains(" 0 by strangers"));
        unsafe { buffers.unlocked(lock(m + from, at(&a), [0, 0], 2).as_ptr() as usize, None) };
        assert!(buffers.through.says().contains(" 1 by strangers"));
        // Of those that are not for this nothing is taken: one nobody knows, more than there is, one that both see, one over another.
        let word = [8u32; 4];
        let b = object(m + (4 << 20), 64, 4, 0, 2);
        let c = object(m + (5 << 20), 64, 4, 0, 0);
        let d = object(m + (5 << 20) + 128, 4, 4, 0, 0);
        [&b, &c, &d].into_iter().for_each(|o| unsafe { buffers.created(at(o)) });
        for (place, len) in [(6 << 20, 16), (from, BYTES as u64 + 4), (4 << 20, 16), (5 << 20, 16), ((5 << 20) + 128, 16)] {
            assert!(!unsafe { buffers.fills(m + place, word.as_ptr() as usize, len) }, "{place:#x}");
        }
        // Gone, nothing is remembered of it.
        assert!(fills(6, 64).0);
        buffers.released(at(&a));
        assert_eq!(buffers.through.is_no_longer((m + from) as u64), None);
        through::TEST.set(None);
        assert!(gpu.complaints().is_empty());
    }

    /// A lock says where the card has the buffer, if that is one piece, and what is written there is not copied.
    #[test]
    fn a_lock_hands_out_the_cards_memory_where_it_is_one_piece() {
        let Some(gpu) = Gpu::get() else { return };
        const AT: usize = 0x9_7800_0000;
        let m = memory(AT, 8 << 20);
        let space = Arc::new(Space::new(&gpu.device).expect("the space"));
        let buffers = Buffers::new(space.clone(), Box::new(|_| ()), Box::new(|_, _| ()));
        let at = |o: &Box<[u64; 9]>| o.as_ptr() as usize;
        let on_card = |place: usize| gpu.word_at(&space, (m + place) as u64);
        // One within 64 KiB, and a large one in whose middle something else lay before: the memory there is out of the row.
        let small = object(m + 0x100, 128, 64, 0x88, 0);
        let before = object(m + (3 << 20), 16, 4, 8, 0);
        let large = object(m + (1 << 20), (5 << 20) / 64, 64, 8, 0);
        // SAFETY: objects and locks of the test's, here and below.
        [&small, &before, &large].into_iter().for_each(|o| unsafe { buffers.created(at(o)) });
        buffers.released(at(&before));
        if !space.written_in_place((m + 0x100) as u64, 128 * 64) {
            return;
        }
        through::TEST.set(Some(Way::Straight));
        let locked = |o: &Box<[u64; 9]>, place: usize| {
            let l = lock(m + place, at(o), [0, 0], 2);
            unsafe { buffers.hands_out(l.as_ptr() as usize) };
            l
        };
        let l = locked(&small, 0x100);
        let card = l[0] as usize;
        assert_ne!(card, m + 0x100);
        let stamp = space.stamp((m + 0x100) as u64, 64);
        (0..3).for_each(|n| put(card + 64 * n, [n as u32 + 1; 16]));
        assert!(through::asks_how_many(card));
        unsafe { buffers.unlocked(l.as_ptr() as usize, Some(3 * 64)) };
        assert_eq!([0, 64, 128, 192].map(|i| on_card(0x100 + i)), [1, 2, 3, 0]);
        assert_ne!(space.stamp((m + 0x100) as u64, 64), stamp, "whoever has a copy hears of it");
        // SAFETY: the test's memory.
        assert_eq!(unsafe { get::<u32>(m + 0x100) }, 0);
        // In pieces: as ever.
        let l = locked(&large, 1 << 20);
        assert_eq!(l[0] as usize, m + (1 << 20));
        put(m + (1 << 20), 9u32);
        unsafe { buffers.unlocked(l.as_ptr() as usize, None) };
        assert_eq!(on_card(1 << 20), 9);
        assert!(buffers.through.says().contains(" 1 in pieces"));
        // Held off: the engine finds in its memory what it wrote last, and all of it goes to the card again.
        through::TEST.set(Some(Way::AsEver));
        let l = locked(&small, 0x100);
        assert_eq!(l[0] as usize, m + 0x100);
        put(m + 0x100, [7u32; 16]);
        unsafe { buffers.unlocked(l.as_ptr() as usize, None) };
        assert_eq!([0, 64, 128, 192].map(|i| on_card(0x100 + i)), [7, 2, 3, 0]);
        // Compared.
        through::TEST.set(Some(Way::Checked));
        let l = locked(&small, 0x100);
        put(m + 0x100, [8u32; 16]);
        unsafe { buffers.unlocked(l.as_ptr() as usize, Some(64)) };
        assert_eq!([0, 64].map(|i| on_card(0x100 + i)), [8, 2]);
        assert!(buffers.through.says().ends_with("; 1 compared, 0 differed"));
        through::TEST.set(None);
        assert!(gpu.complaints().is_empty());
    }

    /// Where the processor does not see the card's memory all is as ever.
    #[test]
    fn nothing_goes_straight_to_a_card_without_resizable_bar() {
        let Some(gpu) = Gpu::get() else { return };
        const AT: usize = 0x9_7a00_0000;
        let m = memory(AT, 1 << 20);
        let space = Arc::new(Space::by_copies(&gpu.device).expect("the space"));
        let buffers = Buffers::new(space.clone(), Box::new(|_| ()), Box::new(|_, _| ()));
        let a = object(m, 64, 4, 8, 0);
        let o = a.as_ptr() as usize;
        through::TEST.set(Some(Way::Straight));
        // SAFETY: an object, a lock and bytes of the test's.
        unsafe {
            buffers.created(o);
            assert!(!space.written_in_place(m as u64, 256) && !buffers.fills(m, [1u32; 4].as_ptr() as usize, 16));
            let l = lock(m, o, [0, 0], 2);
            buffers.hands_out(l.as_ptr() as usize);
            assert_eq!(l[0] as usize, m);
        }
        assert!(buffers.through.says().contains(" 2 without memory for it"));
        through::TEST.set(None);
    }

    /// Of a buffer that is filled again and again only what changed goes to the card, and what lies there is what the engine wrote last, whoever wrote there
    /// in between.
    #[test]
    fn what_changed_goes_to_the_card_and_nothing_else() {
        let Some(gpu) = Gpu::get() else { return };
        const AT: usize = 0x9_6800_0000;
        const BYTES: usize = 256 << 10;
        changed::TEST.set(true);
        let m = memory(AT, 1 << 20);
        let space = Arc::new(Space::new(&gpu.device).expect("the space"));
        let buffers = Buffers::new(space.clone(), Box::new(|_| ()), Box::new(|_, _| ()));
        let at = |o: &Box<[u64; 9]>| o.as_ptr() as usize;
        let on_card = |place: usize| gpu.word_at(&space, (m + place) as u64);
        // How many bytes an unlock of all of a buffer sends.
        let sends = |o: &Box<[u64; 9]>, from: usize| {
            let before = buffers.counts.bytes.load(Relaxed);
            // SAFETY: objects and locks of the test's, here and below.
            unsafe { buffers.unlocked(lock(from, at(o), [0, 0], 2).as_ptr() as usize, None) };
            buffers.counts.bytes.load(Relaxed) - before
        };
        let a = object(m, BYTES as u32 / 4, 4, 1, 0);
        unsafe { buffers.created(at(&a)) };
        put(m + 8, 1u32);
        assert_eq!([sends(&a, m), sends(&a, m), sends(&a, m)], [BYTES as u64, BYTES as u64, 0]);
        put(m + 8, 2u32);
        put(m + BYTES - 4, 3u32);
        assert_eq!((sends(&a, m), on_card(8), on_card(BYTES - 4)), (2 * 4096, 2, 3));
        // Another buffer over some of the same bytes: all of the first goes there again.
        let b = object(m + 0x1_0000, 16, 4, 1, 0);
        put(m + 0x1_0000, 4u32);
        unsafe { buffers.created(at(&b)) };
        put(m + 0x1_0000, 0u32);
        assert_eq!((on_card(0x1_0000), sends(&a, m), on_card(0x1_0000)), (4, BYTES as u64, 0));
        // So it does when a part was said, and when it was filled without a lock.
        assert_eq!([sends(&a, m), sends(&a, m)], [BYTES as u64, 0]);
        put(m + 4096, 5u32);
        unsafe { buffers.unlocked(lock(m, at(&a), [4096, 8192], 2).as_ptr() as usize, None) };
        assert_eq!((on_card(4096), sends(&a, m)), (5, BYTES as u64));
        // What the card writes itself is copied whole for good.
        changed::by_card((m + 0x2_0000) as u64, 8);
        assert!((0..4).all(|_| sends(&a, m) == BYTES as u64));
        // And so is one that its programs may write.
        let c = object(m + 0x8_0000, BYTES as u32 / 4, 4, 0x88, 0);
        unsafe { buffers.created(at(&c)) };
        assert!((0..4).all(|_| sends(&c, m + 0x8_0000) == BYTES as u64));
        // Made again at the same place it is another one.
        buffers.released(at(&a));
        unsafe { buffers.created(at(&a)) };
        assert_eq!([sends(&a, m), sends(&a, m), sends(&a, m)], [BYTES as u64, BYTES as u64, 0]);
        [&a, &b, &c].into_iter().for_each(|o| buffers.released(at(o)));
        changed::TEST.set(false);
        assert!(gpu.complaints().is_empty());
    }
}
