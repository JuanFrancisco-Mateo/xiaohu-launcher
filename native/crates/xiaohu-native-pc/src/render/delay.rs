//! How long it takes from the player's hand to the picture, as far as the program itself can see it (`XIAOHU_NATIVE_PC_DELAY=1`, a tool, off by itself;
//! `docs/PC_RENDER.md`, "Reflex").
//!
//! It begins where the engine's tick begins, which reads the pads first (behind whatever held the tick back), and has two ends: the present of that tick's
//! frame came back, and the card is through with the list that laid the frame on the screen's buffer. What the pad, Windows and the screen itself take is in
//! neither. Each tick is noted with who held it, so that one run whose ticks are held by turns (`XIAOHU_NATIVE_PC_PARTS=own_lead,nothing:300`) has them apart.
//!
//! A frame goes the way its number goes for Reflex ([`super::reflex`]), but here with the mode off too: the heaps turn, the thread that draws begins it, the
//! thread that feeds the card begins it, the present. Generated pictures are left out: their presents are another thread's.
//!
//! The line has the slowest ones by whole milliseconds, so that somebody can add several lines up and still say what the slowest hundredth is.
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError, mpsc};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D12::ID3D12Fence;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};

/// So many frames wait at the most, as in [`super::reflex`].
const POSTED: usize = 4;
/// Longer is a load or a pause.
const PAUSE: Duration = Duration::from_millis(500);

/// Who held a tick back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub(super) enum By {
    Nobody,
    Driver,
    Ours,
}

const NAMES: [&str; 3] = ["nobody", "the driver", "our own rule"];

/// A tick that began then.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tick {
    at: Instant,
    by: By,
}

/// Where the frames are that have begun.
struct Way {
    ticks: Option<Tick>,
    built: Option<Tick>,
    /// (None: a frame that no tick built.)
    posted: VecDeque<Option<Tick>>,
    current: Option<Tick>,
    /// As many as lay there at the most when one was taken: with more than one or two the ends would belong to other ticks.
    behind: usize,
}

impl Way {
    const fn new() -> Way {
        Way { ticks: None, built: None, posted: VecDeque::new(), current: None, behind: 0 }
    }

    /// The heaps turn: at a tick's second turn, and outside of one, nothing.
    fn built(&mut self) {
        if let Some(tick) = self.ticks.take() {
            self.built = Some(tick);
        }
    }

    fn posted(&mut self) {
        let built = self.built.take();
        self.posted.push_back(built);
        while self.posted.len() > POSTED {
            self.posted.pop_front();
        }
    }

    fn submitted(&mut self) {
        self.current = self.posted.pop_front().flatten();
        self.behind = self.behind.max(self.posted.len());
    }
}

/// Of the ticks one of them held, since the last line: how many, microseconds to the one end and to the other, the longest, and how many took so many
/// whole milliseconds.
#[derive(Default)]
struct Sum {
    n: u32,
    given: u64,
    through: u64,
    longest: u64,
    by_ms: BTreeMap<u32, u32>,
}

impl Sum {
    fn add(&mut self, given: Duration, through: Duration) {
        // (The card can be through before the call is back.)
        let through = through.max(given);
        if through > PAUSE {
            return;
        }
        let us = through.as_micros() as u64;
        self.n += 1;
        self.given += given.as_micros() as u64;
        self.through += us;
        self.longest = self.longest.max(us);
        *self.by_ms.entry((us / 1000) as u32).or_default() += 1;
    }

    fn says(&self, who: &str) -> String {
        let each = |us: u64| us as f64 / 1000.0 / f64::from(self.n.max(1));
        let all: Vec<String> = self.by_ms.iter().map(|(ms, n)| format!("{ms}:{n}")).collect();
        format!(
            "{who} held {} ticks: {:.1} ms to the picture given, {:.1} to the card through with it, the longest {:.1} [{}]",
            self.n,
            each(self.given),
            each(self.through),
            self.longest as f64 / 1000.0,
            all.join(", ")
        )
    }
}

static WAY: Mutex<Way> = Mutex::new(Way::new());
static SUMS: Mutex<[Option<Sum>; 3]> = Mutex::new([None, None, None]);

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_PC_DELAY"))
}

fn way() -> Option<MutexGuard<'static, Way>> {
    on().then(|| WAY.lock().unwrap_or_else(PoisonError::into_inner))
}

/// A tick begins now, behind all that held it.
pub(super) fn tick_begins(by: impl FnOnce() -> By) {
    if on() {
        let by = by();
        if let Some(mut w) = way() {
            w.ticks = Some(Tick { at: Instant::now(), by });
        }
    }
}

pub(super) fn tick_ends() {
    if let Some(mut w) = way() {
        w.ticks = None;
    }
}

pub(super) fn frame_built() {
    if let Some(mut w) = way() {
        w.built();
    }
}

/// The thread that draws begins a new frame.
pub(super) fn posted() {
    if let Some(mut w) = way() {
        w.posted();
    }
}

/// The thread that feeds the card begins one.
pub(super) fn submit_begins() {
    if let Some(mut w) = way() {
        w.submitted();
    }
}

/// The present of the frame came back, and the card is through with its picture once `fence` says `n`.
pub(super) fn shown(fence: &ID3D12Fence, n: u64) {
    static TO: OnceLock<Option<mpsc::Sender<(ID3D12Fence, u64, Tick, Instant)>>> = OnceLock::new();
    let now = Instant::now();
    let Some(tick) = way().and_then(|mut w| w.current.take()) else { return };
    let to = TO.get_or_init(|| {
        let (to, from) = mpsc::channel();
        let begun = std::thread::Builder::new().name("pc-delay".into()).spawn(move || watches(&from));
        begun.inspect_err(|e| tracing::warn!("delay: nobody watches for the pictures: {e}")).ok().map(|_| to)
    });
    if let Some(to) = to {
        let _ = to.send((fence.clone(), n, tick, now));
    }
}

/// Waits for the card, one picture after the other.
fn watches(from: &mpsc::Receiver<(ID3D12Fence, u64, Tick, Instant)>) {
    // SAFETY: this thread's own priority: that of the one that tells of the batches.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    while let Ok((fence, n, tick, given)) = from.recv() {
        // SAFETY: a live fence. (Without an event the call itself waits; a card that is gone lets it go.)
        let through = unsafe {
            if fence.GetCompletedValue() < n && fence.SetEventOnCompletion(n, HANDLE::default()).is_err() {
                continue;
            }
            fence.GetCompletedValue()
        };
        let now = Instant::now();
        if through != u64::MAX {
            let mut sums = SUMS.lock().unwrap_or_else(PoisonError::into_inner);
            sums[tick.by as usize].get_or_insert_default().add(given.saturating_duration_since(tick.at), now.saturating_duration_since(tick.at));
        }
    }
}

/// What was counted since the last line.
pub(super) fn line() -> Option<String> {
    let behind = std::mem::take(&mut way()?.behind);
    let sums = std::mem::take(&mut *SUMS.lock().unwrap_or_else(PoisonError::into_inner));
    let mut said: Vec<String> = sums.iter().zip(NAMES).filter_map(|(sum, who)| sum.as_ref().filter(|s| s.n > 0).map(|s| s.says(who))).collect();
    if said.is_empty() {
        return None;
    }
    if let Some((frames, ms)) = super::reflex::drivers_delay() {
        said.push(format!("the driver's own count of {frames} frames: {ms:.1} ms to the card's end"));
    }
    Some(format!("delay: from a tick's beginning, {}; at most {behind} frames lay behind the one that was taken (XIAOHU_NATIVE_PC_DELAY)", said.join("; ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticks_moment_arrives_at_its_own_present() {
        let start = Instant::now();
        let tick = |ms: u64| Tick { at: start + Duration::from_millis(ms), by: By::Ours };
        let mut w = Way::new();
        // The second tick begins and is built before the first one's frame goes to the card.
        for ms in [0, 16] {
            w.ticks = Some(tick(ms));
            w.built();
            // (Its heaps turn once more: that builds nothing.)
            w.built();
            w.posted();
        }
        w.submitted();
        assert_eq!((w.current.take(), w.behind), (Some(tick(0)), 1));
        w.submitted();
        assert_eq!(w.current.take(), Some(tick(16)));
        // A frame that no tick built has no beginning, and takes none from the next.
        w.posted();
        w.ticks = Some(tick(32));
        w.built();
        w.posted();
        w.submitted();
        assert_eq!(w.current, None);
        w.submitted();
        assert_eq!(w.current, Some(tick(32)));
        // None is there: the last one does not count twice.
        w.submitted();
        assert_eq!(w.current, None);
    }

    #[test]
    fn the_line_has_both_ends_and_every_millisecond() {
        let ms = |n: f64| Duration::from_secs_f64(n / 1000.0);
        let mut sum = Sum::default();
        sum.add(ms(20.0), ms(30.5));
        sum.add(ms(22.0), ms(30.7));
        // Through before the call was back; and a pause, which is none of it.
        sum.add(ms(36.0), ms(35.0));
        sum.add(ms(20.0), ms(900.0));
        assert_eq!(sum.says(NAMES[By::Driver as usize]), "the driver held 3 ticks: 26.0 ms to the picture given, 32.4 to the card through with it, the longest 36.0 [30:2, 36:1]");
    }
}
