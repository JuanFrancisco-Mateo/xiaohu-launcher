//! The log's lines about frames in the form Classic has them, so that the bench's scripts read both engines (`docs/BENCH.md`): every five seconds how
//! long each frame took (`title present intervals: frame_us=[...]`) and the rate, and a line for a frame of a tenth of a second and more.
//!
//! Counted as there (`xiaohu-gpu` `host.rs`, `Meter`): from one return of the present to the next; the rate and the draws are of the last second
//! before the line, the frames one by one of all five. On with a test scene or `XIAOHU_NATIVE_LOG_FRAME_TIMES=1`. This engine's own lines stay.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

const SECOND: Duration = Duration::from_secs(1);
const LINE: Duration = Duration::from_secs(5);
/// A frame this long has a line of its own; after one there is none for so long, and so many in a run at the most.
const HITCH: Duration = Duration::from_millis(100);
const REST: Duration = Duration::from_secs(5);
const MOST: u32 = 200;

static ON: AtomicBool = AtomicBool::new(false);
static METER: Mutex<Option<Meter>> = Mutex::new(None);

pub(super) fn begins() {
    let set = |name: &str| std::env::var(name).is_ok_and(|v| !v.trim().is_empty());
    ON.store(set(super::SCENE) || xiaohu_native_core::switch::on("XIAOHU_NATIVE_LOG_FRAME_TIMES"), Relaxed);
}

/// The window has shown a frame; `drawn`: all draws since the start.
pub(crate) fn shown(now: Instant, drawn: u64) {
    if !ON.load(Relaxed) {
        return;
    }
    let mut meter = METER.lock().unwrap_or_else(PoisonError::into_inner);
    let meter = meter.get_or_insert_with(|| Meter::from(now, drawn));
    let world = crate::render::frames::world_drawn();
    meter.frame(now, drawn, world, crate::render::pipelines_waiting, &mut |line| tracing::info!(target: "xiaohu_native::host", "{line}"));
}

struct Meter {
    /// The second under way: when it began, its frames, and the draws there had been.
    since: Instant,
    frames: u32,
    drawn: u64,
    logged: Instant,
    presented: Option<Instant>,
    intervals: Vec<u32>,
    /// All frames, and the last one with a line of its own.
    all: u64,
    hitch: Option<Instant>,
    hitches: u32,
}

impl Meter {
    fn from(now: Instant, drawn: u64) -> Meter {
        Meter { since: now, frames: 0, drawn, logged: now, presented: None, intervals: Vec::with_capacity(1024), all: 0, hitch: None, hitches: 0 }
    }

    fn frame(&mut self, now: Instant, drawn: u64, world: bool, waiting: impl Fn() -> u64, say: &mut dyn FnMut(String)) {
        self.all += 1;
        if let Some(before) = self.presented.replace(now) {
            let took = now - before;
            self.intervals.push(took.as_micros().min(u128::from(u32::MAX)) as u32);
            if world && took >= HITCH && self.hitches < MOST && self.hitch.is_none_or(|last| now - last >= REST) {
                self.hitches += 1;
                self.hitch = Some(now);
                say(format!("hitch: frame {} took {:.1} ms ({}/{MOST})", self.all, took.as_secs_f64() * 1000.0, self.hitches));
            }
        }
        self.frames += 1;
        let gone = now.saturating_duration_since(self.since);
        if gone < SECOND {
            return;
        }
        let frames = f64::from(self.frames);
        let (fps, ms) = (frames / gone.as_secs_f64(), gone.as_secs_f64() * 1000.0 / frames);
        let draws = drawn.saturating_sub(self.drawn) as f64 / frames;
        (self.since, self.frames, self.drawn) = (now, 0, drawn);
        if now.saturating_duration_since(self.logged) < LINE {
            return;
        }
        self.logged = now;
        // (The times come before the rate they belong to: the readers go by that.)
        if !self.intervals.is_empty() {
            say(format!("title present intervals: frame_us={:?}", self.intervals));
            self.intervals.clear();
        }
        say(format!("{fps:.1} fps, {ms:.1} ms/frame (the native engine), {draws:.0} draws/frame; pipelines asked for and not there yet ({} being made)", waiting()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs frames of `ms` each, with 4,000 draws, through a meter; the lines and how many frames there were.
    fn run(ms: &[u64]) -> Vec<String> {
        let start = Instant::now();
        let mut meter = Meter::from(start, 0);
        let (mut said, mut at, mut drawn) = (Vec::new(), start, 0);
        for &took in std::iter::once(&0).chain(ms) {
            at += Duration::from_millis(took);
            drawn += 4_000;
            meter.frame(at, drawn, true, || 3, &mut |line| said.push(line));
        }
        said
    }

    #[test]
    fn every_five_seconds_the_frames_and_then_the_rate_of_the_last_second() {
        // Four seconds of 20 ms, then frames of 25.
        let said = run(&[vec![20; 200], vec![25; 41]].concat());
        assert_eq!(said.len(), 2, "{said:?}");
        let frames = said[0].strip_prefix("title present intervals: frame_us=[").and_then(|s| s.strip_suffix(']')).unwrap();
        let frames: Vec<u32> = frames.split(", ").map(|n| n.parse().unwrap()).collect();
        assert_eq!((frames[0], frames.last()), (20_000, Some(&25_000)));
        assert!((4_900_000..5_200_000).contains(&frames.iter().sum::<u32>()));
        assert!(said[1].starts_with("40.0 fps, 25.0 ms/frame (the native engine), 4000 draws/frame; "), "{}", said[1]);
        assert!(said[1].ends_with("(3 being made)"));
    }

    #[test]
    fn a_long_frame_has_a_line_and_the_next_only_after_a_while() {
        let said = run(&[20, 150, 20, 300, 20]);
        assert_eq!(said, ["hitch: frame 3 took 150.0 ms (1/200)"]);
        let said = run(&[vec![150], vec![20; 260], vec![101]].concat());
        assert_eq!(said.iter().filter(|l| l.starts_with("hitch: ")).count(), 2, "{said:?}");
    }
}
