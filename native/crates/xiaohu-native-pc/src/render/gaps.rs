//! Why the card stands between two of our lists on the graphics queue (`XIAOHU_NATIVE_PC_GAPS=1`, a tool, off by itself; `docs/PC_RENDER.md`, "Submission").
//!
//! [`super::work`] knows when the card began and ended each list, in the three seconds behind each of the log's regular lines. What lies between two of them is
//! sorted here by what was known as the later one was handed over:
//!
//! * it was not there yet when the card was through with the one before ([`Why::First`], the first call of a frame, or [`Why::Later`]): the card waited for the
//!   processor, be it for a tick that began late or for a list that was long in the making;
//! * it was there, but its queue was told to wait for a word of another queue ([`Why::Queue`]), or for memory that is being mapped ([`Why::Memory`]);
//! * it was there and nothing was waited for: where a call begins ([`Why::Call`]), and inside one ([`Why::Inside`]).
//!
//! A gap can have two of these: as much of it as the lists were late counts for the processor, and the rest for what they waited for. The picture that is laid
//! on the screen has no clock of its own and lies in front of a frame's first call (some 0.25 ms at 3440x1440): it is work, and is counted as standing here.
//!
//! Nothing is recorded into any list for this, and without the switch nobody asks for a clock.
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed, Ordering::Release};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::ID3D12CommandQueue;
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

/// Lists that can be told apart, by their number (as many as [`super::work`] has).
const LISTS: usize = 2048;
/// So long the two clocks are taken to run alike.
const ALIKE: Duration = Duration::from_secs(1);
/// Calls of a frame that are told apart; what comes later counts for the last.
const CALLS: usize = 12;

const CALL: u8 = 1;
const QUEUE: u8 = 2;
const MEMORY: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum Why {
    First,
    Later,
    Queue,
    Memory,
    Call,
    Inside,
}

const WHYS: usize = 6;

/// How a list was handed over: when, by the card's clock, and what stood in front of it. (`nth`: the call's place in its frame.)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Handed {
    flags: u8,
    nth: u8,
    at: u64,
}

/// The ticks the card stood from `from` to `to`, by what for: as long as the lists were not there, and then the rest.
fn parts(from: u64, to: u64, handed: Handed) -> [(Why, u64); 2] {
    let gap = to.saturating_sub(from);
    if handed.flags & CALL == 0 {
        return [(Why::Inside, gap), (Why::Inside, 0)];
    }
    let late = if handed.at == 0 { 0 } else { handed.at.saturating_sub(from).min(gap) };
    let rest = match handed.flags {
        f if f & QUEUE != 0 => Why::Queue,
        f if f & MEMORY != 0 => Why::Memory,
        _ => Why::Call,
    };
    [(if handed.nth == 0 { Why::First } else { Why::Later }, late), (rest, gap - late)]
}

/// Both clocks at one moment, and how many ticks each has in a second.
#[derive(Clone, Copy, Debug)]
struct Both {
    card: u64,
    own: u64,
    rates: [u64; 2],
}

impl Both {
    /// A moment of the processor's by the card's clock.
    fn on_the_card(&self, own: u64) -> u64 {
        let since = own as i128 - self.own as i128;
        (self.card as i128 + since * i128::from(self.rates[0]) / i128::from(self.rates[1].max(1))).max(0) as u64
    }
}

/// Since the last line: ticks and how often, by [`Why`]; and the ticks that lists were late, by the call's place in its frame.
#[derive(Default)]
struct Sums {
    by: [(u64, u32); WHYS],
    late: [u64; CALLS],
}

impl Sums {
    fn stood(&mut self, from: u64, to: u64, handed: Handed) {
        for (why, ticks) in parts(from, to, handed) {
            if ticks != 0 {
                let of = &mut self.by[why as usize];
                *of = (of.0 + ticks, of.1 + 1);
                if matches!(why, Why::First | Why::Later) {
                    self.late[usize::from(handed.nth).min(CALLS - 1)] += ticks;
                }
            }
        }
    }

    /// In milliseconds of a frame (`rate`: ticks of a millisecond).
    fn says(&self, rate: f64, frames: u32) -> String {
        let of = f64::from(frames.max(1));
        let each = |ticks: u64| ticks as f64 / rate.max(1.0) / of;
        let one = |why: Why| {
            let (ticks, times) = self.by[why as usize];
            format!("{:.2} ms ({:.1} times)", each(ticks), f64::from(times) / of)
        };
        let late: Vec<String> = self.late.iter().enumerate().filter(|(_, ticks)| each(**ticks) >= 0.005).map(|(n, ticks)| format!("{}: {:.2}", n + 1, each(*ticks))).collect();
        format!(
            "gaps: the card stood {:.2} ms a frame between our lists: a frame's first lists were not there yet {}, later ones were not {}, they waited for another queue {}, \
             for memory {}, for nothing we know of at a call's beginning {} and inside one {}; late by the call of a frame, ms: [{}] (our picture on the screen has no clock and counts \
             as standing here; XIAOHU_NATIVE_PC_GAPS)",
            each(self.by.iter().map(|(ticks, _)| ticks).sum()),
            one(Why::First),
            one(Why::Later),
            one(Why::Queue),
            one(Why::Memory),
            one(Why::Call),
            one(Why::Inside),
            late.join(", ")
        )
    }
}

static HANDED: [(AtomicU8, AtomicU8, AtomicU64); LISTS] = [const { (AtomicU8::new(0), AtomicU8::new(0), AtomicU64::new(0)) }; LISTS];
/// What the next call on the graphics queue waits for, and how many calls there were since the last frame was whole.
static WAITS: AtomicU8 = AtomicU8::new(0);
static NTH: AtomicU32 = AtomicU32::new(0);
static CLOCKS: Mutex<Option<(Both, Instant)>> = Mutex::new(None);
static SUMS: Mutex<Option<Sums>> = Mutex::new(None);

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_PC_GAPS"))
}

fn own_now() -> u64 {
    let mut now = 0;
    // SAFETY: a plain question.
    unsafe { QueryPerformanceCounter(&mut now) };
    now as u64
}

fn clocks(queue: &ID3D12CommandQueue) -> Option<Both> {
    let mut known = CLOCKS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((both, at)) = *known
        && at.elapsed() < ALIKE
    {
        return Some(both);
    }
    let (mut card, mut own, mut rate) = (0, 0, 0);
    // SAFETY: plain questions to a live queue.
    let both = unsafe {
        queue.GetClockCalibration(&mut card, &mut own).ok()?;
        QueryPerformanceFrequency(&mut rate);
        Both { card, own, rates: [queue.GetTimestampFrequency().ok()?, rate as u64] }
    };
    *known = Some((both, Instant::now()));
    Some(both)
}

/// The graphics queue is told to wait for a word of another queue.
pub(super) fn waits_for_a_queue() {
    if on() {
        WAITS.fetch_or(QUEUE, Relaxed);
    }
}

/// It is told to wait for memory.
pub(super) fn waits_for_memory() {
    if on() {
        WAITS.fetch_or(MEMORY, Relaxed);
    }
}

/// A call gives the graphics queue lists, the first of them with this number. (Right in front of it.)
pub(super) fn called(queue: &ID3D12CommandQueue, first: usize) {
    if !on() {
        return;
    }
    let flags = WAITS.swap(0, Relaxed) | CALL;
    let nth = NTH.fetch_add(1, Relaxed).min(u32::from(u8::MAX)) as u8;
    let at = clocks(queue).map_or(0, |both| both.on_the_card(own_now()));
    if let Some((f, n, t)) = HANDED.get(first) {
        t.store(at, Relaxed);
        n.store(nth, Relaxed);
        f.store(flags, Release);
    }
}

/// The frame was given to the card whole.
pub(super) fn whole() {
    if on() {
        NTH.store(0, Relaxed);
    }
}

/// The card is through with list `number`, which it began at `from`; `before`: when it was through with all others (nought: nobody knows).
pub(super) fn landed(number: usize, before: u64, from: u64) {
    if !on() {
        return;
    }
    let Some((f, n, t)) = HANDED.get(number) else { return };
    let handed = Handed { flags: f.swap(0, std::sync::atomic::Ordering::AcqRel), nth: n.load(Relaxed), at: t.load(Relaxed) };
    if before != 0 && from > before {
        SUMS.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default().stood(before, from, handed);
    }
}

/// For the log, behind what the card worked in the same frames.
pub(super) fn line(rate: f64, frames: u32) -> Option<String> {
    let sums = SUMS.lock().unwrap_or_else(PoisonError::into_inner).take()?;
    Some(sums.says(rate, frames))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_card_stood_for_is_told_apart() {
        let handed = |flags, nth, at| Handed { flags, nth, at };
        // Inside a call nothing was late, whatever an older call left there.
        assert_eq!(parts(100, 130, handed(0, 3, 999)), [(Why::Inside, 30), (Why::Inside, 0)]);
        // There before the card was through: none of it is the processor's.
        assert_eq!(parts(100, 130, handed(CALL, 0, 90)), [(Why::First, 0), (Why::Call, 30)]);
        assert_eq!(parts(100, 130, handed(CALL | QUEUE, 2, 90)), [(Why::Later, 0), (Why::Queue, 30)]);
        assert_eq!(parts(100, 130, handed(CALL | MEMORY, 2, 90)), [(Why::Later, 0), (Why::Memory, 30)]);
        // Late by 20 of 30, and then it still waited for the other queue (which goes before memory).
        assert_eq!(parts(100, 130, handed(CALL | QUEUE | MEMORY, 0, 120)), [(Why::First, 20), (Why::Queue, 10)]);
        // By two clocks it can look later than it began: no more than the gap counts. And without a clock nobody knows.
        assert_eq!(parts(100, 130, handed(CALL, 1, 500)), [(Why::Later, 30), (Why::Call, 0)]);
        assert_eq!(parts(100, 130, handed(CALL, 1, 0)), [(Why::Later, 0), (Why::Call, 30)]);
    }

    #[test]
    fn a_moment_has_its_place_on_the_cards_clock() {
        let both = Both { card: 1_000_000, own: 50_000, rates: [1_000_000_000, 10_000_000] };
        assert_eq!((both.on_the_card(50_000), both.on_the_card(50_010), both.on_the_card(49_990)), (1_000_000, 1_001_000, 999_000));
        assert_eq!(both.on_the_card(0), 0, "no moment before the card's first");
    }

    #[test]
    fn the_line_adds_up_to_what_the_card_stood() {
        let mut sums = Sums::default();
        sums.stood(0, 2_000, Handed { flags: CALL, nth: 0, at: 1_500 });
        sums.stood(5_000, 6_000, Handed { flags: CALL | QUEUE, nth: 2, at: 5_250 });
        sums.stood(7_000, 7_100, Handed::default());
        // (Ticks of a microsecond, two frames.)
        let said = sums.says(1000.0, 2);
        assert!(said.contains("stood 1.55 ms a frame"), "{said}");
        assert!(said.contains("not there yet 0.75 ms (0.5 times), later ones were not 0.12 ms (0.5 times), they waited for another queue 0.38 ms"), "{said}");
        assert!(said.contains("[1: 0.75, 3: 0.12]"), "{said}");
    }
}
