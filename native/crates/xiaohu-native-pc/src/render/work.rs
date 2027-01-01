//! How much of a frame the card works on the graphics queue, for whoever shows what limits the frames (F2, F9, the menu).
//!
//! The driver says how busy the card was in the last moments. A pause in those moments (a picture is taken, something is loaded) makes that far too
//! little: 33 % was said between frames of 25 ms with 24 ms of work in each. So while somebody asks, each of our lists takes the card's time where it
//! begins and where it ends, and the work of a frame is held against how long frames usually take ([`super::frames::usual`]): one long pause changes
//! neither. While nobody asks, no list has a clock. ([`super::clock`] tells the kinds of work apart, and is for looking into it.)
//!
//! The log asks too, with each of its regular lines, for the three seconds behind it ([`line`]): with a limit of the frame rate, a card that needs longer
//! and longer for a frame shows in nothing else until it is over the limit. Three seconds are most of the 300 frames to the next line, so in a player's game
//! the lists had their clock nearly always. With [`FEWER_CLOCKS`] the log looks at [`LOOKS`] frames, the same ones every list of which has a clock.
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;

use super::recorder::Open;
use crate::d3d::err;
use crate::engine::parts::FEWER_CLOCKS;

/// Lists that have a clock, by their number.
const LISTS: usize = 2048;
/// Lists whose placed readback buffers share one heap (`D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT` each).
const ROOM: usize = 32;
const EACH: u64 = D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT as u64;
/// So long after the last question there still is one (it comes about twice a second).
const ASKED: Duration = Duration::from_secs(3);
/// So many frames the log looks at for each of its lines, with [`FEWER_CLOCKS`].
const LOOKS: u32 = 60;
/// An answer is about so many frames at least: the lists of the last ones are not through yet when they are counted.
const FRAMES: u32 = 30;

/// Where a list is with its clock.
const NONE: u8 = 0;
const BEGUN: u8 = 1;
const ENDED: u8 = 2;

/// `XIAOHU_NATIVE_WORK_SPLIT_BUFFERS=1`: a buffer for each list's answers, and the clock made as the renderer starts (off by itself until a run has shown it;
/// the tests have it). Without it all lists share one, and the clock is made when somebody asks for the first time.
fn split_buffers() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| cfg!(test) || xiaohu_native_core::switch::on("XIAOHU_NATIVE_WORK_SPLIT_BUFFERS"))
}

/// Dedicated readback buffers for [`ROOM`] lists so concurrent queues never write one D3D12 resource at the same time.
struct Room {
    answers: [(ID3D12Resource, usize); ROOM],
    /// Dropped last, after every placed resource.
    _heap: ID3D12Heap,
}

impl Room {
    fn new(device: &ID3D12Device) -> Result<Room, String> {
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: ROOM as u64 * EACH,
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() },
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
            ..Default::default()
        };
        let mut heap: Option<ID3D12Heap> = None;
        // SAFETY: a plain creation.
        unsafe { device.CreateHeap(&desc, &mut heap) }.map_err(err("room for timestamps"))?;
        let heap = heap.ok_or("no room for timestamps")?;
        let mut all = Vec::with_capacity(ROOM);
        for i in 0..ROOM as u64 {
            let (mut buffer, mut seen): (Option<ID3D12Resource>, _) = (None, std::ptr::null_mut());
            // SAFETY: disjoint placement inside `heap`, which lives as long as `Room`; mapped for its lifetime.
            unsafe {
                device
                    .CreatePlacedResource(&heap, i * EACH, &super::space::buffer_desc(EACH, D3D12_RESOURCE_FLAG_NONE), D3D12_RESOURCE_STATE_COPY_DEST, None, &mut buffer)
                    .map_err(err("room for timestamps"))?;
                let buffer = buffer.ok_or("no room for timestamps")?;
                buffer.Map(0, None, Some(&mut seen)).map_err(err("timestamps for the processor"))?;
                all.push((buffer, seen as usize));
            }
        }
        Ok(Room { answers: all.try_into().map_err(|_| "no room for timestamps")?, _heap: heap })
    }
}

enum Storage {
    Split([OnceLock<Option<Room>>; LISTS / ROOM]),
    Shared(ID3D12Resource, usize),
}

struct Work {
    heap: ID3D12QueryHeap,
    storage: Storage,
    lists: [AtomicU8; LISTS],
    sums: Mutex<Sums>,
}

// SAFETY: D3D12 objects are free-threaded; a list's places are its own.
unsafe impl Send for Work {}
// SAFETY: as above.
unsafe impl Sync for Work {}

/// Of the frames since the last answer.
#[derive(Default)]
struct Sums {
    /// Ticks of a millisecond.
    rate: f64,
    frames: u32,
    busy: u64,
    /// Until when the card is known to have worked (nought: no list was through yet).
    last: u64,
    answer: Option<f32>,
    /// For the log: frames, and the ticks of work in them, since its last line.
    told: (u32, u64),
    /// For a round of "Tune my PC" (`scene/bench/tune/knows.rs`): the same two since the round began.
    round: (u32, u64),
}

impl Sums {
    /// The card worked from one tick to the other. (Lists of a queue follow each other, and may overlap.)
    fn worked(&mut self, from: u64, to: u64) {
        let more = to.saturating_sub(from.max(self.last));
        self.busy += more;
        self.told.1 += more;
        self.round.1 += more;
        self.last = self.last.max(to);
    }

    /// A frame is over.
    fn frame(&mut self) {
        self.frames += u32::from(self.last > 0);
        self.told.0 += u32::from(self.last > 0);
        self.round.0 += u32::from(self.last > 0);
    }

    /// The same where a look of the log's has so many frames and no more: the first ones count too, whose lists the card is not through with yet. Their work comes
    /// in behind the last one, and is all there by the next line.
    fn frame_of_a_look(&mut self) {
        self.told.0 += u32::from(self.last == 0);
        self.frame();
    }

    /// The milliseconds the card worked for a frame since the last time this was asked, and of how many frames that is.
    fn told(&mut self) -> Option<(f64, u32)> {
        let (frames, busy) = std::mem::take(&mut self.told);
        (frames >= FRAMES && self.rate > 0.0).then(|| (busy as f64 / self.rate / f64::from(frames), frames))
    }

    /// The same for a round that is over: what the card worked for each of its frames, and how many those were. Nobody else's question takes it away
    /// (F9 and the log have their own sums).
    fn round(&mut self) -> Option<(f64, u32)> {
        let (frames, busy) = std::mem::take(&mut self.round);
        (frames >= FRAMES && self.rate > 0.0).then(|| (busy as f64 / self.rate / f64::from(frames), frames))
    }

    /// How much of a frame the card works, in percent, if one usually takes `usual`.
    fn share(&mut self, usual: Duration) -> Option<f32> {
        if self.frames >= FRAMES && self.rate > 0.0 && !usual.is_zero() {
            let each = self.busy as f64 / self.rate / f64::from(self.frames);
            self.answer = Some((each / (usual.as_secs_f64() * 1000.0) * 100.0).min(100.0) as f32);
            (self.frames, self.busy) = (0, 0);
        }
        self.answer
    }

    fn forget(&mut self) {
        *self = Sums { rate: self.rate, told: self.told, round: self.round, ..Sums::default() };
    }
}

impl Work {
    fn new(device: &ID3D12Device) -> Result<Work, String> {
        let count = (2 * LISTS) as u32;
        let of = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: count, NodeMask: 0 };
        // SAFETY: plain creations; the descriptions live for the calls. The buffer stays mapped as long as it lives.
        unsafe {
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).map_err(err("a queue to ask"))?;
            let rate = queue.GetTimestampFrequency().map_err(err("the card's clock"))? as f64 / 1000.0;
            let mut heap: Option<ID3D12QueryHeap> = None;
            device.CreateQueryHeap(&of, &mut heap).map_err(err("timestamps"))?;
            let heap = heap.ok_or("no timestamps")?;
            let storage = if split_buffers() {
                let rooms = [const { OnceLock::new() }; LISTS / ROOM];
                // Populate the first room at startup so early lists and tests can resolve immediately without recording-thread allocation.
                _ = rooms[0].set(Some(Room::new(device)?));
                Storage::Split(rooms)
            } else {
                let there = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
                let desc = super::space::buffer_desc(u64::from(count) * 8, D3D12_RESOURCE_FLAG_NONE);
                let mut answers: Option<ID3D12Resource> = None;
                device
                    .CreateCommittedResource(&there, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut answers)
                    .map_err(err("room for timestamps"))?;
                let answers = answers.ok_or("no room for timestamps")?;
                let mut seen = std::ptr::null_mut();
                answers.Map(0, None, Some(&mut seen)).map_err(err("timestamps for the processor"))?;
                Storage::Shared(answers, seen as usize)
            };
            Ok(Work { heap, storage, lists: [const { AtomicU8::new(NONE) }; LISTS], sums: Mutex::new(Sums { rate, ..Sums::default() }) })
        }
    }

    /// Ensures readback buffers exist for lists `0..lists` (called on the asking thread, never while recording).
    fn makes_room(&self, device: &ID3D12Device, lists: usize) {
        let Storage::Split(rooms) = &self.storage else { return };
        let need = lists.min(LISTS).div_ceil(ROOM);
        let mut added = false;
        for room in &rooms[..need] {
            let _ = room.get_or_init(|| {
                added = true;
                Room::new(device).inspect_err(|why| tracing::warn!("PC renderer: room for timestamps: {why}")).ok()
            });
        }
        if added {
            // (The frames counted so far lack the lists that had no room: they would say that the card works less than it does.)
            self.sums().forget();
        }
    }

    fn answers(&self, number: usize) -> Option<(&ID3D12Resource, u64, usize)> {
        match &self.storage {
            Storage::Split(rooms) => rooms.get(number / ROOM)?.get()?.as_ref().map(|r| (&r.answers[number % ROOM].0, 0, r.answers[number % ROOM].1)),
            Storage::Shared(answers, seen) => (number < LISTS).then_some((answers, u64::from(2 * number as u32) * 8, seen + 16 * number)),
        }
    }

    fn sums(&self) -> MutexGuard<'_, Sums> {
        self.sums.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begins(&self, open: &Open, asked: bool) {
        let Some(list) = self.lists.get(open.number) else { return };
        let asked = asked && self.answers(open.number).is_some();
        list.store(if asked { BEGUN } else { NONE }, Relaxed);
        if asked {
            // SAFETY: a list that is open; a place of its own in the heap.
            unsafe { open.list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, 2 * open.number as u32) };
        }
    }

    fn ends(&self, open: &Open) {
        let Some(list) = self.lists.get(open.number).filter(|list| list.load(Relaxed) == BEGUN) else { return };
        let Some((answers, offset, _)) = self.answers(open.number) else { return };
        let first = 2 * open.number as u32;
        // SAFETY: as above; the answers have a place for each.
        unsafe {
            open.list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, first + 1);
            open.list.ResolveQueryData(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, first, 2, answers, offset);
        }
        list.store(ENDED, Release);
    }

    fn landed(&self, number: usize) {
        if self.lists.get(number).is_some_and(|list| list.swap(NONE, AcqRel) == ENDED) {
            let Some((_, _, seen)) = self.answers(number) else { return };
            // SAFETY: the answers of this list, which the card has written: the list is through, and is not used again before this call is.
            let [from, to] = unsafe { (seen as *const [u64; 2]).read_volatile() };
            let before = {
                let mut sums = self.sums();
                let before = sums.last;
                sums.worked(from, to);
                before
            };
            super::gaps::landed(number, before, from);
        }
    }
}

static WORK: OnceLock<Option<Work>> = OnceLock::new();
/// Milliseconds of [`time`] until which there is a question, and until which there is one of the log's alone.
static UNTIL: AtomicU64 = AtomicU64::new(0);
static UNTIL_LOG: AtomicU64 = AtomicU64::new(0);
/// The frames the log still looks at, with [`FEWER_CLOCKS`].
static LEFT: AtomicU32 = AtomicU32::new(0);
/// Highest list number seen + 1, so [`ask`] knows how many rooms to prepare.
static MADE: AtomicUsize = AtomicUsize::new(ROOM);

fn time() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Whether the log looks at few frames now. (What a tool of its own says of the same lists wants all of them: [`super::gaps`].)
fn looks_at_few() -> bool {
    FEWER_CLOCKS.on() && !super::gaps::on()
}

fn asked() -> bool {
    let now = time();
    wants([UNTIL.load(Relaxed), UNTIL_LOG.load(Relaxed)], now, LEFT.load(Relaxed), looks_at_few())
}

/// Whether a list that begins `now` has a clock: `until` which moments somebody shows the card's load, and the log asks; the frames `left` of a look; whether the
/// log goes by those (`few`).
fn wants([shown, log]: [u64; 2], now: u64, left: u32, few: bool) -> bool {
    now < shown || if few { left > 0 } else { now < log }
}

fn there() -> Option<&'static Work> {
    WORK.get()?.as_ref()
}

/// Creates the card's clock at renderer startup so F9/F10 and log threads do not lazily create queues/heaps mid-play.
pub(super) fn start(device: &ID3D12Device) {
    if !split_buffers() {
        return;
    }
    let _ = WORK.get_or_init(|| Work::new(device).inspect_err(|why| tracing::warn!("PC renderer: the card's work is not timed: {why}")).ok());
}

/// A list was opened.
#[inline]
pub(super) fn begins(open: &Open) {
    MADE.fetch_max(open.number.saturating_add(1).min(LISTS), Relaxed);
    if let Some(work) = there() {
        work.begins(open, asked());
    }
}

/// It is closed next.
#[inline]
pub(super) fn ends(open: &Open) {
    if let Some(work) = there() {
        work.ends(open);
    }
}

/// The card is through with list `number` of the graphics queue (0) or another.
#[inline]
pub(super) fn landed(queue: usize, number: usize) {
    if let Some(work) = there().filter(|_| queue == 0) {
        work.landed(number);
    }
}

pub(super) fn frame() {
    if let Some(work) = there() {
        let mut sums = work.sums();
        match (asked(), looks_at_few()) {
            (false, _) => sums.forget(),
            (true, false) => sums.frame(),
            (true, true) => sums.frame_of_a_look(),
        }
    }
    let _ = LEFT.fetch_update(Relaxed, Relaxed, |n| n.checked_sub(1));
}

fn ask() -> Option<&'static Work> {
    // (The later of the two: a round that asked for all of its seconds is not cut short by a question for three.)
    UNTIL.fetch_max(time() + ASKED.as_millis() as u64, Relaxed);
    clock()
}

/// The clock, made if it is not there.
fn clock() -> Option<&'static Work> {
    let device = &super::card::get()?.device;
    let work = WORK.get_or_init(|| Work::new(device).inspect_err(|why| tracing::warn!("PC renderer: the card's work is not timed: {why}")).ok()).as_ref()?;
    work.makes_room(device, MADE.load(Relaxed));
    Some(work)
}

/// How much of a frame the card works, in percent. Nothing in the first second somebody asks.
pub(super) fn share() -> Option<f32> {
    ask()?.sums().share(super::frames::usual())
}

/// A round of "Tune my PC" begins that lasts so long: the lists have their clock until it is over, and what was counted before is not the round's.
pub(super) fn round_begins(lasts: Duration) {
    let Some(work) = ask() else { return };
    UNTIL.fetch_max(time() + (lasts + ASKED).as_millis() as u64, Relaxed);
    work.sums().round = (0, 0);
}

/// The round is over: the milliseconds the card worked for a frame of it on the graphics queue. Nothing where fewer than [`FRAMES`] frames had a clock.
pub(super) fn round() -> Option<f32> {
    there()?.sums().round().map(|(each, _)| each as f32)
}

/// For the log's regular lines.
pub(super) fn line() -> Option<String> {
    let ((each, frames), rate) = {
        // (In this order: the look begins with the next frame, and whatever form is on then finds its question.)
        UNTIL_LOG.store(time() + ASKED.as_millis() as u64, Relaxed);
        LEFT.store(LOOKS, Relaxed);
        let mut sums = clock()?.sums();
        (sums.told()?, sums.rate)
    };
    let gaps = super::gaps::line(rate, frames).map_or(String::new(), |line| format!("; {line}"));
    Some(format!("the card worked {each:.1} ms for a frame on the graphics queue ({frames} frames looked at){gaps}"))
}

/// How busy the card is, by the driver's word and by our own: a pause makes the driver's too little, and what is not in our lists (generated pictures,
/// other programs) ours.
pub(super) fn busier(driver: Option<f32>, own: Option<f32>) -> Option<f32> {
    driver.into_iter().chain(own).reduce(f32::max)
}

#[cfg(test)]
mod tests {
    use super::super::testgpu::{Gpu, committed};
    use super::*;
    use windows::core::Interface;

    /// Frames of 25 ms with 24 ms of work in each, and a pause of 700 ms: the driver's count said 33 % there.
    #[test]
    fn a_pause_does_not_make_the_card_idle() {
        let mut sums = Sums { rate: 1000.0, ..Sums::default() };
        let usual = Duration::from_micros(25_200);
        let mut now = 1_000_000;
        for frame in 0..FRAMES {
            assert_eq!(sums.share(usual), None);
            // (Two lists, the second begun before the first is over.)
            sums.worked(now, now + 14_000);
            sums.worked(now + 12_000, now + 24_000);
            sums.frame();
            now += if frame == 12 { 700_000 } else { 25_200 };
        }
        let own = sums.share(usual);
        assert!(own.is_some_and(|own| (95.0..96.0).contains(&own)), "{own:?}");
        assert_eq!(busier(Some(33.0), own), own);
        // Until there are enough frames again it stays; a card with little to do says so.
        assert_eq!(sums.share(usual), own);
        for _ in 0..FRAMES {
            sums.worked(now, now + 6_300);
            sums.frame();
            now += 25_200;
        }
        assert_eq!(sums.share(usual).map(f32::round), Some(25.0));
        assert_eq!((busier(Some(98.0), Some(25.0)), busier(None, Some(25.0)), busier(Some(40.0), None), busier(None, None)), (Some(98.0), Some(25.0), Some(40.0), None));
        sums.forget();
        assert_eq!((sums.share(usual), sums.rate), (None, 1000.0));
        // The log has its own sums, which stay when nobody else asks any more.
        let told = sums.told().unwrap();
        assert_eq!((told.0.round(), told.1), (15.0, 2 * FRAMES));
        assert_eq!(sums.told(), None);
        // A round of the tuning has sums of its own too: neither F9's question, nor the log's, nor a forgetting took them.
        let round = sums.round().unwrap();
        assert_eq!((round.0.round(), round.1), (15.0, 2 * FRAMES));
        assert_eq!(sums.round(), None);
        // Frames of 16.4 ms with 16.3 ms of work in each: what the bench's card does at 2560x1440 with rays.
        for _ in 0..FRAMES {
            sums.worked(now, now + 16_300);
            sums.frame();
            now += 16_400;
        }
        assert!(sums.round().is_some_and(|(each, frames)| (each - 16.3).abs() < 0.01 && frames == FRAMES));
    }

    /// A look of the log's is so many frames, each with all of its work, though the card is two frames behind; who shows the load has every frame.
    #[test]
    fn the_log_looks_at_few_frames_and_says_the_same() {
        let mut sums = Sums { rate: 1000.0, ..Sums::default() };
        let (mut left, mut landed, mut now) = (LOOKS, Vec::new(), 1_000_000);
        for _ in 0..300 {
            let clock = wants([0, 0], 1, left, true);
            if clock {
                landed.push((now, now + 12_000));
            }
            now += 16_000;
            if landed.len() > 2 || !clock && !landed.is_empty() {
                let (from, to) = landed.remove(0);
                sums.worked(from, to);
            }
            if clock { sums.frame_of_a_look() } else { sums.forget() }
            left = left.saturating_sub(1);
        }
        assert_eq!(sums.told(), Some((12.0, LOOKS)));
        const { assert!(LOOKS >= FRAMES) };
        // By time as ever; who shows the load has a clock in either form, and the log's own question goes by the form.
        assert!(wants([0, 3000], 2999, 0, false) && !wants([0, 3000], 3000, 60, false) && !wants([0, 3000], 1, 0, true));
        assert!(wants([3000, 0], 1, 0, true) && wants([3000, 0], 1, 0, false) && !wants([0, 0], 1, 0, false));
    }

    #[test]
    fn a_list_is_timed_from_its_beginning_to_its_end() {
        let Some(gpu) = Gpu::get() else { return };
        let work = Work::new(&gpu.device).expect("timestamps");
        let bytes = 32 << 20;
        let [from, to] = [(); 2].map(|()| committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_NONE));
        let run = |number, asked| {
            gpu.run(|list| {
                let open = Open { list: list.cast().unwrap(), number, name: 0, marks: Vec::new(), calls: Vec::new(), crumbs: Vec::new() };
                work.begins(&open, asked);
                // SAFETY: buffers of this size; nobody else uses them.
                unsafe { open.list.CopyBufferRegion(&to, 0, &from, 0, bytes) };
                work.ends(&open);
            });
            work.landed(number);
            work.sums().busy
        };
        assert_eq!((run(5, false), run(LISTS, true)), (0, 0));
        let one = run(5, true);
        assert!(one > 0 && run(9, true) > one);
        // (It lands once.)
        let before = work.sums().busy;
        work.landed(9);
        assert_eq!(work.sums().busy, before);
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }
}
