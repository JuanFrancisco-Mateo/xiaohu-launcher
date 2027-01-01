//! What the processor writes for the card where it cannot write the card's memory in place (`docs/PC_RENDER.md`, "Without Resizable BAR").
//!
//! Then the memory behind the engine's buffers is the card's alone. The bytes go into ordinary memory the card can read, and from there a queue of
//! our own copies them to where they belong. Whoever submits lists lets their queue wait for what was written until then ([`Carrier::before`]), so a
//! list finds what the engine wrote before it was submitted, as where the processor writes in place.
//!
//! Some 70 writes with 10 MiB make up a frame. They are gathered for a moment and copied by a thread that does nothing else ([`Carrier::work`]), or at
//! the latest when lists are submitted.
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::orderly::Lists;
use super::promise;
use crate::d3d::err;
use crate::system::ram;

/// The bytes wait for their copy in pieces of memory of this size.
const CHUNK: u64 = 8 << 20;
/// Who writes so much sends it himself, without waiting for others.
const FULL: u64 = 32 << 20;
/// The most that is on its way at once: who writes more waits for the card.
const MOST: u64 = 256 << 20;
/// The same on a PC with little memory of its own.
const MOST_CAREFUL: u64 = 128 << 20;
/// So many pieces of memory stay when nothing is in them, and the others so long: making one takes a thread of the game's up to some hundred
/// milliseconds on a PC that is short of memory, and what the world wants comes in bursts.
const KEPT: usize = 8;
const HOLD: Duration = Duration::from_secs(5);
/// So long others may come with the first.
const GATHER: Duration = Duration::from_micros(300);

/// `XIAOHU_NATIVE_RADEON_CARRY_QUEUE` (off): `1` the queue of our own that copies is one that computes, `2` one that draws. Any other word, and none: one
/// that only copies, as ever. It is still a queue of its own, with the same fence and the same waits: only the card's engine for the copies is another.
///
/// For a Radeon whose memory the processor cannot write in place (Windows 10, no Resizable BAR). Here the bytes are wanted at once, by the lists that are
/// submitted next. AMD's guide for Smart Access Memory says of such copies from `UPLOAD` memory: where the driver has put that memory into the card's, a
/// queue that draws or computes is said to copy up to five times as fast as one that only copies; where it has not, the one that only copies is the
/// fastest by a little. Which of the two a player's PC is nobody here can tell, and the other kinds of queue share the card's one engine for drawing
/// with the frame, which a queue that only copies does not. So it is expected to help some and to cost others, and it is off: nobody has measured it
/// on a card, and no log of ours has a Radeon that goes by copies. Any maker's card takes the switch, so that it can be run without a Radeon.
const QUEUE: &str = "XIAOHU_NATIVE_RADEON_CARRY_QUEUE";

/// The kind of the queue that copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    Copies,
    Computes,
    Draws,
}

impl By {
    /// What [`QUEUE`] says.
    fn asked(said: Option<&str>) -> By {
        match said.map(str::trim) {
            Some("1") => By::Computes,
            Some("2") => By::Draws,
            _ => By::Copies,
        }
    }

    fn kind(self) -> D3D12_COMMAND_LIST_TYPE {
        match self {
            By::Copies => D3D12_COMMAND_LIST_TYPE_COPY,
            By::Computes => D3D12_COMMAND_LIST_TYPE_COMPUTE,
            By::Draws => D3D12_COMMAND_LIST_TYPE_DIRECT,
        }
    }

    /// For the log's line: nothing where all is as ever.
    fn word(self) -> &'static str {
        match self {
            By::Copies => "",
            By::Computes => ", on a queue of their own that computes",
            By::Draws => ", on a queue of their own that draws",
        }
    }
}

struct Chunk {
    buffer: ID3D12Resource,
    cpu: usize,
    /// Since when nothing is in it.
    empty: Instant,
}

/// How many of the pieces with nothing in them go: those beyond [`KEPT`], of the ones that have been empty for longest (`since`: each one's time, the
/// longest first), when that is `hold`.
fn too_many(since: impl ExactSizeIterator<Item = Duration>, hold: Duration) -> usize {
    let more = since.len().saturating_sub(KEPT);
    since.take(more).take_while(|empty| *empty >= hold).count()
}

/// One copy: where to, and where its bytes wait.
struct Piece {
    to: ID3D12Resource,
    at: u64,
    chunk: usize,
    from: u64,
    len: u64,
    /// It lies over one before it, which has to be over first.
    behind: bool,
}

/// What goes with the next list.
#[derive(Default)]
struct Batch {
    chunks: Vec<Chunk>,
    /// Of the last one.
    used: u64,
    pieces: Vec<Piece>,
    /// Where the pieces go since the last one that lay over another, by title address. None of them lies over another.
    places: BTreeMap<u64, u64>,
    bytes: u64,
    /// Who still puts his bytes into a chunk.
    writers: Arc<AtomicU32>,
}

impl Batch {
    /// Notes where a piece goes, and says whether it lies over one that was noted.
    fn lies_over(&mut self, address: u64, len: u64) -> bool {
        // (The last that begins before our end: as none lies over another, none ends later.)
        let over = self.places.range(..address + len).next_back().is_some_and(|(&at, &n)| at + n > address);
        if over {
            self.places.clear();
        }
        self.places.insert(address, len);
        over
    }
}

#[derive(Default)]
struct Books {
    batch: Batch,
    /// (The one that has been empty for longest in front.)
    free: Vec<Chunk>,
    /// One for when Windows has no memory left: bytes that do not get to the card can take it down.
    last: Option<Chunk>,
    /// The thread that sends sleeps until somebody wakes it.
    asleep: bool,
}

struct Sent {
    value: u64,
    bytes: u64,
    chunks: Vec<Chunk>,
    lists: Lists,
}

/// What the queue was given.
#[derive(Default)]
struct Under {
    sent: VecDeque<Sent>,
    bytes: u64,
    lists: Vec<Lists>,
    /// The last value the fence was asked for.
    value: u64,
}

/// See the module.
pub(super) struct Carrier {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    /// Its kind, and that of the lists for it.
    by: By,
    fence: ID3D12Fence,
    books: Mutex<Books>,
    some: Condvar,
    /// (One batch after the other, and the fence's values go up. Taken before the books.)
    under: Mutex<Under>,
    /// As [`Under::value`], for who has no lock.
    told: AtomicU64,
    pieces: AtomicU64,
    bytes: AtomicU64,
    over: AtomicU64,
    waits: AtomicU64,
    held_up: AtomicU64,
}

impl Carrier {
    pub(super) fn new(device: &ID3D12Device) -> Result<Carrier, String> {
        let by = By::asked(std::env::var(QUEUE).ok().as_deref());
        if by != By::Copies {
            tracing::info!("PC renderer: what the processor writes goes to the card by copies{}, not on one that only copies ({QUEUE})", by.word());
        }
        Self::made(device, by)
    }

    fn made(device: &ID3D12Device, by: By) -> Result<Carrier, String> {
        // SAFETY: plain creations.
        let (queue, fence) = unsafe {
            let desc = D3D12_COMMAND_QUEUE_DESC { Type: by.kind(), Priority: D3D12_COMMAND_QUEUE_PRIORITY_HIGH.0, ..Default::default() };
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&desc).map_err(err("the queue for what the processor writes"))?;
            (queue, device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(err("its fence"))?)
        };
        super::cadence::made(&queue, super::cadence::Of::Copies);
        let carrier = Carrier {
            device: device.clone(),
            queue,
            by,
            fence,
            books: Mutex::default(),
            some: Condvar::new(),
            under: Mutex::default(),
            told: AtomicU64::new(0),
            pieces: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            over: AtomicU64::new(0),
            waits: AtomicU64::new(0),
            held_up: AtomicU64::new(0),
        };
        carrier.books().last = carrier.chunk().ok();
        Ok(carrier)
    }

    fn books(&self) -> MutexGuard<'_, Books> {
        self.books.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn under(&self) -> MutexGuard<'_, Under> {
        self.under.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The bytes at `from` are to be at byte `at` of `to`, which is title address `address`, for lists that are submitted from now on. They may change
    /// as soon as this returns. `Ok(true)`: so much waits that somebody should send it.
    ///
    /// # Safety
    /// `from` is readable for `len` bytes, and `to` has as many from `at` on.
    pub(super) unsafe fn put(&self, to: &ID3D12Resource, at: u64, address: u64, from: *const u8, len: u64) -> Result<bool, String> {
        let (mut done, mut full) = (0, false);
        while done < len {
            let (cpu, n, writers, wake) = {
                let mut b = self.with_room()?;
                let b = &mut *b;
                let batch = &mut b.batch;
                let (chunk, from) = (batch.chunks.len() - 1, batch.used);
                let n = (CHUNK - from).min(len - done);
                let behind = batch.lies_over(address + done, n);
                self.over.fetch_add(behind.into(), Relaxed);
                batch.pieces.push(Piece { to: to.clone(), at: at + done, chunk, from, len: n, behind });
                batch.used = (from + n).next_multiple_of(16);
                batch.bytes += n;
                full |= batch.bytes >= FULL;
                // (Under the lock: who takes the batch waits until these bytes are there.)
                batch.writers.fetch_add(1, Relaxed);
                (batch.chunks[chunk].cpu + from as usize, n, batch.writers.clone(), std::mem::take(&mut b.asleep))
            };
            if wake {
                self.some.notify_one();
            }
            // SAFETY: the caller's; `n` bytes of the chunk that are nobody else's. (Such memory is written past the caches: the fence has all of it
            // there before anybody hears of it.)
            unsafe {
                std::ptr::copy_nonoverlapping(from.add(done as usize), cpu as *mut u8, n as usize);
                std::arch::x86_64::_mm_sfence();
            }
            writers.fetch_sub(1, Release);
            done += n;
            self.pieces.fetch_add(1, Relaxed);
        }
        self.bytes.fetch_add(len, Relaxed);
        Ok(full)
    }

    /// The books, with room in the batch's last piece.
    fn with_room(&self) -> Result<MutexGuard<'_, Books>, String> {
        let mut got: Option<Chunk> = None;
        loop {
            let mut b = self.books();
            if b.batch.chunks.is_empty() || b.batch.used >= CHUNK {
                let free = b.free.pop().or_else(|| got.take());
                let Some(chunk) = free.or_else(|| self.chunk().ok()).or_else(|| {
                    // (Those who keep something hear of it at once, though this one gets on.)
                    promise::refused();
                    b.last.take()
                }) else {
                    // Nobody has the books meanwhile: what the card is through with comes back into them.
                    drop(b);
                    got = Some(self.chunk_after_all()?);
                    continue;
                };
                b.batch.chunks.push(chunk);
                b.batch.used = 0;
            }
            // (Another one was faster.)
            b.free.extend(got);
            return Ok(b);
        }
    }

    /// One where there was no memory for it and the last is in use too: one that came back, or a new one after all.
    #[cold]
    fn chunk_after_all(&self) -> Result<Chunk, String> {
        promise::again_in_words(
            || self.books().free.pop().map_or_else(|| self.chunk(), Ok),
            // (Who sends the next ones does this too; there may be none.)
            || {
                if let Ok(mut under) = self.under.try_lock() {
                    self.land(&mut under);
                }
            },
        )
    }

    fn chunk(&self) -> Result<Chunk, String> {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: CHUNK,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() };
        let mut buffer: Option<ID3D12Resource> = None;
        let mut cpu = std::ptr::null_mut();
        // SAFETY: a plain creation, mapped for as long as it lives.
        let buffer = unsafe {
            self.device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_GENERIC_READ, None, &mut buffer)
                .map_err(err("memory for what the processor writes"))?;
            let buffer = buffer.ok_or("no memory for what the processor writes")?;
            buffer.Map(0, None, Some(&mut cpu)).map_err(err("its mapping"))?;
            buffer
        };
        Ok(Chunk { buffer, cpu: cpu as usize, empty: Instant::now() })
    }

    fn done(&self) -> u64 {
        // SAFETY: a plain query. (A card that is gone says it is through with everything.)
        unsafe { self.fence.GetCompletedValue() }
    }

    /// What the card is through with is there for the next ones.
    fn land(&self, u: &mut Under) {
        let done = self.done();
        while u.sent.front().is_some_and(|s| s.value <= done)
            && let Some(s) = u.sent.pop_front()
        {
            u.bytes -= s.bytes;
            u.lists.push(s.lists);
            let mut b = self.books();
            let now = Instant::now();
            b.free.extend(s.chunks.into_iter().map(|c| Chunk { empty: now, ..c }));
            if b.last.is_none() {
                b.last = b.free.pop();
            }
            // (What is left over goes here, and not under the lock.)
            let hold = if promise::is_in_doubt() { Duration::ZERO } else { HOLD };
            let more = too_many(b.free.iter().map(|c| now.saturating_duration_since(c.empty)), hold);
            let gone: Vec<Chunk> = b.free.drain(..more).collect();
            drop(b);
            drop(gone);
        }
    }

    /// Gives the queue what was written so far. `mapped` lets it wait for the memory behind the card's addresses.
    pub(super) fn send(&self, mapped: impl FnOnce(&ID3D12CommandQueue) -> Result<(), String>) -> Result<(), String> {
        let mut u = self.under();
        let batch = {
            let mut b = self.books();
            if b.batch.pieces.is_empty() {
                return Ok(());
            }
            std::mem::take(&mut b.batch)
        };
        while batch.writers.load(Acquire) != 0 {
            std::thread::yield_now();
        }
        // (Behind taking the batch: whoever wrote asked for that memory before.)
        mapped(&self.queue)?;
        self.land(&mut u);
        let most = if ram::is_careful() { MOST_CAREFUL } else { MOST };
        while u.bytes + batch.bytes > most
            && let Some(first) = u.sent.front().map(|s| s.value)
        {
            self.held_up.fetch_add(1, Relaxed);
            // SAFETY: our fence; without an event the call returns when it has come so far.
            unsafe { self.fence.SetEventOnCompletion(first, Default::default()) }.map_err(err("a wait for copies"))?;
            self.land(&mut u);
        }
        let mut lists = u.lists.pop().map_or_else(|| Lists::of(&self.device, self.by.kind()), Ok)?;
        lists.begin()?;
        for p in &batch.pieces {
            if p.behind && !lists.order(false) {
                break;
            }
            // SAFETY: places inside the callers' buffers and our own, all of which live until the card is through.
            unsafe { lists.list().CopyBufferRegion(&p.to, p.at, &batch.chunks[p.chunk].buffer, p.from, p.len) };
        }
        lists.end()?;
        // SAFETY: as above; `sent` keeps the lists.
        unsafe { lists.send(&self.queue) }?;
        self.signal(&mut u)?;
        u.bytes += batch.bytes;
        let value = u.value;
        u.sent.push_back(Sent { value, bytes: batch.bytes, chunks: batch.chunks, lists });
        Ok(())
    }

    fn signal(&self, u: &mut Under) -> Result<(), String> {
        u.value += 1;
        // SAFETY: our queue and fence.
        unsafe { self.queue.Signal(&self.fence, u.value) }.map_err(err("the copies' signal"))?;
        self.told.store(u.value, Release);
        Ok(())
    }

    /// Lists sent to `queue` from now on find all that was written before.
    pub(super) fn before(&self, queue: &ID3D12CommandQueue, mapped: impl FnOnce(&ID3D12CommandQueue) -> Result<(), String>) -> Result<(), String> {
        self.send(mapped)?;
        let n = self.told.load(Acquire);
        if self.done() >= n {
            return Ok(());
        }
        self.waits.fetch_add(1, Relaxed);
        // SAFETY: a queue of the same device; the signal for the value is on ours already.
        unsafe { queue.Wait(&self.fence, n) }.map_err(err("a wait for copies"))
    }

    /// The engine's processor says a word that a queue may wait for: `word` gets `value` when all that was written before is there. `Ok(false)`: it is
    /// there, and the caller can say it himself.
    pub(super) fn say(&self, word: &ID3D12Fence, value: u64, mapped: impl FnOnce(&ID3D12CommandQueue) -> Result<(), String>) -> Result<bool, String> {
        self.send(mapped)?;
        let mut u = self.under();
        if self.done() >= u.value {
            return Ok(false);
        }
        // SAFETY: our queue, and a fence of the same device that lives as long as the engine's words.
        unsafe { self.queue.Signal(word, value) }.map_err(err("a word behind copies"))?;
        // (Our own signal behind it: else the next word could be said by the processor, and be overtaken by this one.)
        self.signal(&mut u)?;
        Ok(true)
    }

    /// Sends what was written, a moment after the first of it, until the process ends.
    pub(super) fn work(&self, mapped: impl Fn(&ID3D12CommandQueue) -> Result<(), String>) {
        loop {
            let mut b = self.books();
            while b.batch.pieces.is_empty() {
                b.asleep = true;
                b = self.some.wait(b).unwrap_or_else(|e| e.into_inner());
            }
            b.asleep = false;
            drop(b);
            std::thread::sleep(GATHER);
            if let Err(why) = self.send(&mapped) {
                // (The device is gone. Whoever submits lists says so.)
                tracing::warn!(why, "PC renderer: what the processor writes does not get to the card");
                std::thread::sleep(Duration::from_secs(5));
            }
        }
    }

    pub(super) fn line(&self) -> String {
        let n = |v: &AtomicU64| v.load(Relaxed);
        format!(
            "copies in place of Resizable BAR: {} with {} MiB in {} lists, {} over another; a queue waited for them {} times, a writer for the card {} times{}",
            n(&self.pieces),
            n(&self.bytes) >> 20,
            n(&self.told),
            n(&self.over),
            n(&self.waits),
            n(&self.held_up),
            self.by.word()
        )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn pieces_of_a_burst_stay_for_the_next() {
        let seconds = |all: &[u64]| all.iter().map(|&s| super::Duration::from_secs(s)).collect::<Vec<_>>();
        let go = |all: &[u64], hold| super::too_many(seconds(all).into_iter(), hold);
        assert_eq!(go(&[9; 8], super::HOLD), 0, "so many always stay");
        assert_eq!(go(&[9, 9, 6, 4, 3, 1, 1, 0, 0, 0, 0, 0], super::HOLD), 3);
        assert_eq!(go(&[4, 4, 3, 1, 1, 0, 0, 0, 0, 0], super::HOLD), 0);
        assert_eq!(go(&[4, 4, 3, 1, 1, 0, 0, 0, 0, 0], super::Duration::ZERO), 2, "Windows has nothing left");
    }

    use super::*;

    #[test]
    fn what_lies_over_another_is_seen() {
        let mut b = Batch::default();
        // Beside each other, in any order: none waits for another.
        assert_eq!([(100, 50), (150, 10), (0, 100), (400, 8), (160, 240)].map(|(at, n)| b.lies_over(at, n)), [false; 5]);
        // The same place, the end of one, the beginning of one, all of several, and inside a long one.
        for (at, n) in [(100, 50), (149, 1), (90, 11), (0, 1000), (300, 4)] {
            let mut b = Batch::default();
            for (at, n) in [(100, 50), (200, 300)] {
                b.lies_over(at, n);
            }
            assert!(b.lies_over(at, n), "{at} {n}");
            // From then on it alone counts: those before it are over when it begins.
            assert_eq!(b.places.len(), 1);
            assert!(b.lies_over(at, 1) && !b.lies_over(5000, 1));
        }
    }

    /// Without the word `1` or `2` the queue is one that only copies, and says nothing more in the log.
    #[test]
    fn another_kind_of_queue_copies_only_when_asked() {
        for said in [None, Some(""), Some("0"), Some("off"), Some("3"), Some("on"), Some("compute"), Some("12")] {
            assert_eq!(By::asked(said), By::Copies, "{said:?}");
        }
        assert_eq!([Some("1"), Some(" 1 "), Some("2"), Some("2\r\n")].map(By::asked), [By::Computes, By::Computes, By::Draws, By::Draws]);
        let kinds = [By::Copies, By::Computes, By::Draws].map(|by| (by.kind(), by.word().is_empty()));
        assert_eq!(kinds, [(D3D12_COMMAND_LIST_TYPE_COPY, true), (D3D12_COMMAND_LIST_TYPE_COMPUTE, false), (D3D12_COMMAND_LIST_TYPE_DIRECT, false)]);
    }

    /// On each kind of queue: what was written is there for a list that is submitted behind it, the later bytes where two went to one place, and bytes
    /// that take more than one piece of memory whole.
    #[test]
    fn bytes_arrive_on_each_kind_of_queue() {
        use super::super::testgpu::{Gpu, committed};
        let Some(gpu) = Gpu::get() else { return };
        const BYTES: u64 = CHUNK + (1 << 20);
        for by in [By::Copies, By::Computes, By::Draws] {
            let carrier = Carrier::made(&gpu.device, by).unwrap();
            let to = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, BYTES, D3D12_RESOURCE_FLAG_NONE);
            let back = committed(&gpu.device, D3D12_HEAP_TYPE_READBACK, BYTES, D3D12_RESOURCE_FLAG_NONE);
            let (old, new): (Vec<u8>, Vec<u8>) = (vec![0xee; 4096], (0..BYTES).map(|i| (i % 251) as u8 ^ by as u8).collect());
            // SAFETY: bytes of our own for the calls, and buffers that live until the card is through.
            unsafe {
                carrier.put(&to, 0, 0x10_0000, old.as_ptr(), old.len() as u64).unwrap();
                carrier.put(&to, 0, 0x10_0000, new.as_ptr(), BYTES).unwrap();
                carrier.before(&gpu.queue, |_| Ok(())).unwrap();
                gpu.run(|l| l.CopyBufferRegion(&back, 0, &to, 0, BYTES));
                let mut there = std::ptr::null_mut();
                back.Map(0, None, Some(&mut there)).unwrap();
                let wrong = std::slice::from_raw_parts(there.cast::<u8>(), BYTES as usize).iter().zip(&new).position(|(a, b)| a != b);
                back.Unmap(0, None);
                assert_eq!(wrong, None, "{by:?}");
            }
            assert!(carrier.line().ends_with(by.word()) && carrier.over.load(Relaxed) == 1, "{by:?}: {}", carrier.line());
            // (With the debug layer: it has nothing to say of it.)
            assert_eq!(gpu.complaints(), Vec::<String>::new(), "{by:?}");
        }
    }
}
