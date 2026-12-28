//! How long the card takes for our parts of frame generation: the copies of a frame's picture, the pass that makes the pictures between, and each picture's
//! way into the window. They are in lists of ours, which the renderer's own clock ([`super::clock`]) knows nothing of. Only with
//! `XIAOHU_NATIVE_FG_TIMES=1`: the log has a line for each every ten seconds.
use std::collections::VecDeque;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

/// Lists on their way at the most whose times are asked for; more than there ever are.
const PLACES: usize = 32;
const EVERY: Duration = Duration::from_secs(10);

pub(super) fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_FG_TIMES"))
}

/// The clock of one part, for lists of one queue.
pub(super) struct Part {
    what: &'static str,
    heap: ID3D12QueryHeap,
    back: ID3D12Resource,
    at: *const [u64; 2],
    /// Ticks of the card's a millisecond.
    ticks: f64,
    next: usize,
    /// Places on their way, each with the signal behind its list.
    waiting: VecDeque<(usize, u64)>,
    taken: Taken,
    said: Instant,
}

// SAFETY: the memory is the buffer's, mapped for as long as it lives, and only read behind the window's lock.
unsafe impl Send for Part {}

/// Milliseconds.
#[derive(Default, Debug, PartialEq)]
struct Taken {
    lists: u32,
    all: f64,
    longest: f64,
}

impl Taken {
    fn one(&mut self, [from, to]: [u64; 2], ticks: f64) {
        // (A list that was begun and never came to its end has no time.)
        let Some(took) = to.checked_sub(from).filter(|_| from != 0).map(|n| n as f64 / ticks) else { return };
        self.lists += 1;
        self.all += took;
        self.longest = self.longest.max(took);
    }

    fn line(&self, what: &str) -> Option<String> {
        (self.lists > 0).then(|| format!("frame generation: {what}: {:.2} ms of the card's each, the longest {:.2}, {} times", self.all / f64::from(self.lists), self.longest, self.lists))
    }
}

impl Part {
    pub(super) fn new(what: &'static str, device: &ID3D12Device, queue: &ID3D12CommandQueue) -> windows::core::Result<Part> {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: PLACES as u64 * 16,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let (mut heap, mut back, mut at) = (None, None, std::ptr::null_mut());
        // SAFETY: plain creations; the descriptions live for the calls, and a buffer for reading back may stay mapped.
        unsafe {
            device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2 * PLACES as u32, NodeMask: 0 }, &mut heap)?;
            let place = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
            device.CreateCommittedResource(&place, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut back)?;
            let gone = || windows::core::Error::from(windows::Win32::Foundation::E_FAIL);
            let (heap, back): (ID3D12QueryHeap, ID3D12Resource) = (heap.ok_or_else(gone)?, back.ok_or_else(gone)?);
            back.Map(0, None, Some(&mut at))?;
            let ticks = queue.GetTimestampFrequency()? as f64 / 1000.0;
            Ok(Part { what, heap, back, at: at.cast(), ticks, next: 0, waiting: VecDeque::new(), taken: Taken::default(), said: Instant::now() })
        }
    }

    /// The part begins in `list`, which is open. Its place, for [`Self::ends`]; none: too many are on their way.
    pub(super) fn begins(&mut self, list: &ID3D12GraphicsCommandList7) -> Option<usize> {
        if self.waiting.len() >= PLACES {
            return None;
        }
        // SAFETY: an open list; the place is one no list on its way writes, and the heap lives as long as the window, whose end waits for the card.
        unsafe { list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, 2 * self.next as u32) };
        Some(self.next)
    }

    /// It ends in the same list, whose signal will be `until`; `done`: the last one of that queue's the card came to.
    pub(super) fn ends(&mut self, list: &ID3D12GraphicsCommandList7, place: Option<usize>, until: u64, done: u64) {
        while let Some((place, _)) = self.waiting.pop_front_if(|(_, until)| *until <= done) {
            // SAFETY: within the mapped buffer; the list that wrote it has run.
            self.taken.one(unsafe { self.at.add(place).read_volatile() }, self.ticks);
        }
        if self.said.elapsed() >= EVERY {
            self.said = Instant::now();
            if let Some(line) = std::mem::take(&mut self.taken).line(self.what) {
                tracing::info!("{line}");
            }
        }
        let Some(place) = place else { return };
        // SAFETY: as in [`Self::begins`]; the buffer has room for all places.
        unsafe {
            list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, 2 * place as u32 + 1);
            list.ResolveQueryData(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, 2 * place as u32, 2, &self.back, 16 * place as u64);
        }
        self.waiting.push_back((place, until));
        self.next = (place + 1) % PLACES;
    }
}

/// How long the engine's thread takes to hand a frame over, and how much of that it stands at the screen's lock, which the thread that shows the pictures has
/// while it draws and shows one. The card is given nothing meanwhile.
#[derive(Default)]
pub(super) struct Hands {
    since: Option<Instant>,
    frames: u32,
    all: Duration,
    stood: Duration,
    longest: Duration,
}

impl Hands {
    /// One frame more. The line for the log, when it is time for one.
    pub(super) fn one(&mut self, stood: Duration, all: Duration) -> Option<String> {
        self.adds(stood, all);
        if self.since.get_or_insert_with(Instant::now).elapsed() < EVERY {
            return None;
        }
        let line = self.line();
        *self = Hands { since: Some(Instant::now()), ..Hands::default() };
        Some(line)
    }

    fn adds(&mut self, stood: Duration, all: Duration) {
        self.frames += 1;
        self.all += all;
        self.stood += stood;
        self.longest = self.longest.max(stood);
    }

    fn line(&self) -> String {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let each = |d| ms(d) / f64::from(self.frames.max(1));
        format!("frame generation: the engine's thread hands a frame over in {:.2} ms, {:.2} of them at the lock of the thread that shows them, the longest {:.2}, {} times", each(self.all), each(self.stood), ms(self.longest), self.frames)
    }
}

#[cfg(test)]
#[test]
fn what_a_frame_s_way_out_of_the_engine_s_thread_takes_is_said() {
    let mut hands = Hands::default();
    let ms = Duration::from_millis;
    assert_eq!(hands.one(ms(0), ms(1)), None);
    hands.adds(ms(2), ms(4));
    assert_eq!(hands.line(), "frame generation: the engine's thread hands a frame over in 2.50 ms, 1.00 of them at the lock of the thread that shows them, the longest 2.00, 2 times");
}

#[cfg(test)]
#[test]
fn a_part_s_times_are_summed_and_what_never_ended_is_left_out() {
    let mut taken = Taken::default();
    assert_eq!(taken.line("x"), None);
    [[1_000, 3_000], [5_000, 6_000], [9_000, 8_000], [0, 7_000]].into_iter().for_each(|t| taken.one(t, 1_000.0));
    assert_eq!(taken, Taken { lists: 2, all: 3.0, longest: 2.0 });
    assert_eq!(taken.line("the copies").as_deref(), Some("frame generation: the copies: 1.50 ms of the card's each, the longest 2.00, 2 times"));
}
