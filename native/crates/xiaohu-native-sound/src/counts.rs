//! What happened since the last line in the log.
use std::fmt::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// A mixer's step: 256 samples at 48 kHz. A reverb block is asked for one step after it was given.
pub const STEP: Duration = Duration::from_nanos(5_333_333);

/// The engine has four steps of mixed sound in hand at the most, 21 ms, and Windows takes nearly two at a time. When its mixer comes later than this after its
/// last step the output has most likely run out: that is heard as a crack, whatever our threads did.
const RUN_OUT: Duration = Duration::from_millis(20);
/// And after so long it had been told to rest.
const RESTED: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Counts {
    /// Voices begun, and how many there are now.
    pub voices: AtomicU64,
    pub running: AtomicU64,
    pub waves: AtomicU64,
    pub frames: AtomicU64,
    pub frame_time: AtomicU64,
    /// Frames the engine's own thread decoded because none of ours had come by yet.
    pub in_place: AtomicU64,
    /// Updates that left the engine without a sample although its wave was not over.
    pub dry: AtomicU64,
    pub bad_frames: AtomicU64,
    pub packets: AtomicU64,
    pub packet_time: AtomicU64,
    pub bad_packets: AtomicU64,
    pub blocks: AtomicU64,
    pub block_time: AtomicU64,
    /// Blocks that were done later than a step after they were given or not taken at all, and the longest any took from there to its end.
    pub late: AtomicU64,
    pub longest: AtomicU64,
    /// The longest a packet took from when it was given to its end. (It has some tens of milliseconds.)
    pub longest_packet: AtomicU64,
    /// When the engine's mixer last began a step, how often it came too late for the output, and the longest it was away.
    mixed: Mutex<Option<Instant>>,
    pub run_out: AtomicU64,
    pub longest_away: AtomicU64,
}

pub fn add(count: &AtomicU64, more: u64) {
    count.fetch_add(more, Relaxed);
}

/// Counts one more and the time since `begun`.
pub fn time(count: &AtomicU64, time: &AtomicU64, begun: Instant) {
    add(count, 1);
    add(time, begun.elapsed().as_nanos() as u64);
}

impl Counts {
    /// The engine's mixer begins a step.
    pub fn mixes(&self, now: Instant) {
        let last = crate::lock(&self.mixed).replace(now);
        if let Some(away) = last.map(|last| now.saturating_duration_since(last)).filter(|&away| away < RESTED) {
            add(&self.run_out, (away > RUN_OUT) as u64);
            self.longest_away.fetch_max(away.as_nanos() as u64, Relaxed);
        }
    }

    pub fn line(&self) -> String {
        let of = |count: &AtomicU64| count.swap(0, Relaxed);
        let ms = |time: &AtomicU64| of(time) as f64 / 1e6;
        let mut line = String::new();
        let _ = write!(
            line,
            "sound: {} voices begun, {} now; {} waves, {} frames in {:.0} ms, {} of them in the mixer, {} rings dry, {} frames bad; ",
            of(&self.voices),
            self.running.load(Relaxed),
            of(&self.waves),
            of(&self.frames),
            ms(&self.frame_time),
            of(&self.in_place),
            of(&self.dry),
            of(&self.bad_frames),
        );
        let _ = write!(
            line,
            "Opus {} packets in {:.0} ms, {} bad; reverb {} blocks in {:.0} ms, {} late, the longest {:.1} ms; a packet {:.1} ms on its way at the most",
            of(&self.packets),
            ms(&self.packet_time),
            of(&self.bad_packets),
            of(&self.blocks),
            ms(&self.block_time),
            of(&self.late),
            ms(&self.longest),
            ms(&self.longest_packet),
        );
        let _ = write!(
            line,
            "; the engine's mixer {} times over {} ms after its last step, the longest {:.1} ms",
            of(&self.run_out),
            RUN_OUT.as_millis(),
            ms(&self.longest_away),
        );
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_tells_what_happened_since_the_last_one() {
        let counts = Counts::default();
        add(&counts.voices, 3);
        add(&counts.running, 2);
        add(&counts.late, 1);
        let line = counts.line();
        assert!(line.contains("3 voices begun, 2 now") && line.contains("1 late"), "{line}");
        let line = counts.line();
        assert!(line.contains("0 voices begun, 2 now") && line.contains("0 late"), "{line}");
    }

    #[test]
    fn a_mixer_that_comes_too_late_is_counted_and_one_that_rested_is_not() {
        let (counts, begun) = (Counts::default(), Instant::now());
        // (Steps in time, one 25 ms after the last, and one after the sound had been off for a minute.)
        for at in [0, 5, 11, 16, 41, 46, 60_046, 60_051] {
            counts.mixes(begun + Duration::from_millis(at));
        }
        let line = counts.line();
        assert!(line.ends_with("the engine's mixer 1 times over 20 ms after its last step, the longest 25.0 ms"), "{line}");
        assert!(counts.line().ends_with("mixer 0 times over 20 ms after its last step, the longest 0.0 ms"));
    }
}
