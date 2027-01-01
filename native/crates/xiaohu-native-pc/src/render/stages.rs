//! Which stage of a frame was longer than usual, for frames that stick out (`docs/PC_RENDER.md`, "Long frames"): only with
//! `XIAOHU_NATIVE_PC_LONG_FRAME_STAGES=1`.
//!
//! [`super::slow`] adds up what of ours may hold a frame up. Most frames that take 5 to 13 ms more than those around them have next to nothing there. So here a
//! frame is cut in three, one behind the other: from the last picture until the first recording job is queued (the engine's own work and waits), until the
//! last job is done, and until the picture is handed over. Together that is the frame, whatever held it up. Of the job that ended last it says how long it
//! usually takes and how much of the time its thread ran: a thread that stood was waiting, or somebody else had its processor.
//!
//! And the times between two pictures are those of the calls. The card may have had enough to do meanwhile, and its pictures came evenly. So the line comes
//! some frames later, when the card is through with the frame, and says what lay between its end and the end of the one before.
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// So many lines a run may have.
const MOST: u64 = 3000;
/// The line comes so many frames later; where the card is not through with it then, after so many at the most.
const LATER: usize = 3;
const LATEST: usize = 8;
/// What is usual follows by this part of the difference, and as if that were no more than so many milliseconds: a long frame is no measure.
const FOLLOWS: f64 = 1.0 / 32.0;
const FARTHEST: f64 = 4.0;
/// Batches on their way are fewer than so many.
const ROOM: usize = 1024;

const STAGES: [&str; 3] = ["before the first job", "recording", "behind the last job"];

/// `XIAOHU_NATIVE_PC_LONG_FRAME_STAGES=1` (off by default).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on("XIAOHU_NATIVE_PC_LONG_FRAME_STAGES");
        if on {
            super::slow::time_calls();
            tracing::info!("PC renderer: each frame that sticks out has a line with its stages, {MOST} at the most (XIAOHU_NATIVE_PC_LONG_FRAME_STAGES=1)");
        }
        on
    })
}

/// How the recording of a frame went (`engine/order.rs`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Recorded {
    /// When its first job was queued, and how long after that the last one was done.
    pub(crate) began: Instant,
    pub(crate) done: Duration,
    /// The kind of the job that was done last, and in microseconds: what it took, what of that its thread ran, and what one usually takes.
    pub(crate) last: usize,
    pub(crate) took: u32,
    pub(crate) ran: u32,
    pub(crate) usual: u32,
}

/// Nobody looked how much of the job its thread ran.
pub(crate) const UNTOLD: u32 = u32::MAX;

impl Recorded {
    /// The job that was done last, in words.
    pub(super) fn last_job(&self) -> String {
        let of = |us: u32| f64::from(us) / 1000.0;
        let ran = if self.ran == UNTOLD { String::new() } else { format!("{:.1} ran, ", of(self.ran)) };
        format!("last job: {} {:.1} ms ({ran}usual {:.1})", crate::engine::order::phase_name(self.last as u32), of(self.took), of(self.usual))
    }

    /// Where a long frame's time went, one behind the other, for its line (none: nothing was recorded for it).
    pub(super) fn in_words(&self, shown_before: Instant, now: Instant) -> Option<String> {
        let ended = self.began + self.done;
        (ended > shown_before && ended <= now).then(|| {
            format!(
                "{:.1} ms until its first recording job, {:.1} recording ({}), {:.1} until it was shown",
                between(shown_before, self.began),
                ms(self.done),
                self.last_job(),
                between(ended, now)
            )
        })
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Milliseconds from `a` to `b`; below nought if `b` was first.
fn between(a: Instant, b: Instant) -> f64 {
    ms(b.saturating_duration_since(a)) - ms(a.saturating_duration_since(b))
}

/// To a tenth, with its sign. (Nought has a plus.)
fn signed(ms: f64) -> String {
    format!("{:+.1}", (ms * 10.0).round() / 10.0 + 0.0)
}

/// What is usual, so far (milliseconds).
#[derive(Clone, Copy, Default)]
struct Usual(Option<f64>);

impl Usual {
    fn one(&mut self, now: f64) {
        self.0 = Some(self.0.map_or(now, |before| before + (now - before).clamp(-FARTHEST, FARTHEST) * FOLLOWS));
    }

    fn over(&self, now: f64) -> f64 {
        now - self.0.unwrap_or(now)
    }
}

/// What the card did between the end of a frame and that of the one before (milliseconds).
#[derive(Clone, Copy, Debug, Default)]
struct Card {
    worked: f64,
    stood: f64,
}

struct Frame {
    number: u64,
    /// The last batch of lists that was given to the card before its picture was handed over.
    ends: u64,
    card: Option<Card>,
    /// Only of one that sticks out.
    told: Option<Told>,
}

struct Told {
    took: f64,
    usual: f64,
    stages: [f64; 3],
    /// How much more than usual each was.
    over: [f64; 3],
    recorded: Recorded,
    /// Those behind it: how many, and how much longer than usual they were together.
    behind: usize,
    after: f64,
}

/// Who made a frame late.
#[derive(Clone, Copy)]
enum Who {
    /// Only the call: the card's frames ended about as far apart as ever.
    Call,
    /// The card stood and had nothing to do. (The stage that was longest over its usual time.)
    Stood(usize),
    /// The card worked longer.
    Card,
    /// The card was not through with it for long, or nobody knows yet what is usual.
    Unknown,
}

fn who(late: f64, over: &[f64; 3], card: Option<Card>, worked: Usual, stood: Usual) -> Who {
    let (Some(card), Some(_)) = (card, worked.0) else { return Who::Unknown };
    let (more, idle) = (worked.over(card.worked), stood.over(card.stood));
    if more + idle < late / 3.0 {
        Who::Call
    } else if idle >= more {
        Who::Stood((0..3).max_by(|&a, &b| over[a].total_cmp(&over[b])).unwrap_or(0))
    } else {
        Who::Card
    }
}

#[derive(Default)]
struct Stages {
    /// Batches of lists the card is not through with: their numbers, and when each was given to it.
    batches: VecDeque<(u64, Instant)>,
    /// The number of the last one given; the last one the card was through with, and when.
    given: u64,
    through: Option<(u64, Instant)>,
    /// What the card did since the end of the last frame it was through with.
    card: Card,
    frames: VecDeque<Frame>,
    /// When the last frame's recording began.
    began: Option<Instant>,
    stages: [Usual; 3],
    worked: Usual,
    stood: Usual,
    lines: u64,
    /// Since the last sum: only the call was late, the card stood (for each of the stages), the card took longer, not known.
    counts: [u32; 6],
}

impl Stages {
    fn sent(&mut self, n: u64, now: Instant) {
        // (What a batch waits for in the middle does not make it two.)
        if n > self.given && self.batches.len() < ROOM {
            self.batches.push_back((n, now));
            self.given = n;
        }
    }

    fn done(&mut self, n: u64, now: Instant) {
        while let Some((batch, sent)) = self.batches.pop_front_if(|b| b.0 <= n) {
            let before = self.through.map_or(sent, |(_, at)| at);
            self.card.stood += ms(sent.saturating_duration_since(before));
            self.card.worked += ms(now.saturating_duration_since(before.max(sent)));
            self.through = Some((batch, now));
            self.ended(batch);
        }
    }

    /// The card is through with this batch: that may be the last of a frame.
    fn ended(&mut self, batch: u64) {
        for f in self.frames.iter_mut().filter(|f| f.card.is_none() && f.ends <= batch) {
            f.card = Some(std::mem::take(&mut self.card));
        }
    }

    /// The window shows frame `number`, which took `took` until `now`. The lines that are due.
    fn shown(&mut self, number: u64, now: Instant, [took, usual]: [Duration; 2], sticks_out: bool, recorded: Option<Recorded>) -> Vec<String> {
        // (A film, or a menu: nothing was recorded since the last one.)
        let recorded = recorded.filter(|r| self.began.replace(r.began) != Some(r.began));
        let late = ms(took) - ms(usual);
        for told in self.frames.iter_mut().filter_map(|f| f.told.as_mut()).filter(|t| t.behind < LATER) {
            told.behind += 1;
            told.after += late;
        }
        let mut told = None;
        if let Some(recorded) = recorded.filter(|_| !usual.is_zero()) {
            let stages = [ms(took) - between(recorded.began, now), ms(recorded.done), between(recorded.began + recorded.done, now)];
            let over: [f64; 3] = std::array::from_fn(|i| self.stages[i].over(stages[i]));
            for (usual, stage) in self.stages.iter_mut().zip(stages) {
                usual.one(stage);
            }
            if sticks_out {
                told = Some(Told { took: ms(took), usual: ms(usual), stages, over, recorded, behind: 0, after: 0.0 });
            }
        }
        self.frames.push_back(Frame { number, ends: self.given, card: None, told });
        // (The card can be through with all of a frame before it is handed over.)
        if let Some((batch, _)) = self.through {
            self.ended(batch);
        }
        let mut lines = Vec::new();
        while self.frames.len() > LATER && (self.frames[0].card.is_some() || self.frames.len() > LATEST) {
            let Some(f) = self.frames.pop_front() else { break };
            if let Some(told) = &f.told {
                lines.extend(self.told(f.number, told, f.card));
            }
            if let Some(card) = f.card {
                self.worked.one(card.worked);
                self.stood.one(card.stood);
            }
        }
        lines
    }

    fn told(&mut self, number: u64, told: &Told, card: Option<Card>) -> Option<String> {
        let who = who(told.took - told.usual, &told.over, card, self.worked, self.stood);
        self.counts[match who {
            Who::Call => 0,
            Who::Stood(stage) => 1 + stage,
            Who::Card => 4,
            Who::Unknown => 5,
        }] += 1;
        if self.lines >= MOST {
            return None;
        }
        self.lines += 1;
        let [before, recording, behind]: [String; 3] = std::array::from_fn(|i| format!("{} {:.1} ms ({})", STAGES[i], told.stages[i], signed(told.over[i])));
        let r = &told.recorded;
        let of = |us: u32| f64::from(us) / 1000.0;
        let card = match card {
            None => "the card was not through with it for long".to_owned(),
            Some(c) => {
                let (more, idle) = (signed(self.worked.over(c.worked)), signed(self.stood.over(c.stood)));
                format!("the card worked {:.1} ms ({more}) and stood {:.1} ({idle})", c.worked, c.stood)
            }
        };
        let why = match who {
            Who::Call => "only the call was late".to_owned(),
            Who::Stood(stage) => format!("the card stood: {}", STAGES[stage]),
            Who::Card => "the card took longer".to_owned(),
            Who::Unknown => "not known".to_owned(),
        };
        Some(format!(
            "stages of frame {number}: {:.1} ms, usual {:.1}; {before}, {recording}, {behind}; done last: {}, {:.1} ms where {:.1} are usual, {:.1} of them at \
             work; {card}; the next {} frames {} ms; {why}",
            told.took,
            told.usual,
            crate::engine::order::phase_name(r.last as u32),
            of(r.took),
            of(r.usual),
            of(r.ran),
            told.behind,
            signed(told.after),
        ))
    }

    /// How many there were of each since the last time.
    fn sum(&mut self) -> Option<String> {
        let [call, first, second, third, card, unknown] = std::mem::take(&mut self.counts);
        let stood = first + second + third;
        (call + stood + card + unknown > 0).then(|| {
            let [a, b, c] = STAGES;
            format!(
                "frames that stuck out: only the call was late {call}; the card stood {stood} ({a} {first}, {b} {second}, {c} {third}); the card took longer {card}; not \
                 known {unknown}"
            )
        })
    }
}

static ALL: Mutex<Option<Stages>> = Mutex::new(None);

fn all() -> MutexGuard<'static, Option<Stages>> {
    ALL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lists go to the graphics queue whose end will be its signal `n`.
pub(super) fn sent(n: u64) {
    if on() {
        all().get_or_insert_default().sent(n, Instant::now());
    }
}

/// The card is through with signal `n` of the graphics queue.
pub(super) fn done(n: u64) {
    if on() {
        all().get_or_insert_default().done(n, Instant::now());
    }
}

/// The window shows a frame of the world: the lines of those before it that are due.
pub(super) fn shown(number: u64, now: Instant, took: Duration, usual: Duration) -> Vec<String> {
    if !on() {
        return Vec::new();
    }
    let recorded = crate::engine::order::recorded();
    all().get_or_insert_default().shown(number, now, [took, usual], super::slow::sticks_out(took, usual), recorded)
}

/// How many stuck out since the last time, and why (none: there were none).
pub(super) fn sum() -> Option<String> {
    if !on() {
        return None;
    }
    all().as_mut().and_then(Stages::sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames of 20 ms: 6 until the first job, 12 of recording, 2 behind it; the card works 20 ms on each and never stands. Frame 60 has `more` in its stages,
    /// and the card `stood` before it and worked so much more on it.
    fn goes(more: [f64; 3], stood: f64, worked: f64) -> (String, Option<String>) {
        let start = Instant::now();
        let long = |t: f64| Duration::from_secs_f64(t / 1000.0);
        let mut s = Stages::default();
        let (mut shown, mut free) = (0.0, 20.0);
        let mut lines = Vec::new();
        for n in 1..=70u64 {
            let ([a, b, c], idle, work) = if n == 60 { (more, stood, 20.0 + worked) } else { ([0.0; 3], 0.0, 20.0) };
            let (began, done) = (shown + 6.0 + a, 12.0 + b);
            let now = began + done + 2.0 + c;
            let recorded = Recorded { began: start + long(began), done: long(done), last: 7, took: 9_000, ran: 4_000, usual: 5_000 };
            s.sent(n, start + long(free + idle));
            lines.extend(s.shown(n, start + long(now), [long(now - shown), long(20.0)], n == 60, Some(recorded)));
            free += idle + work;
            s.done(n, start + long(free));
            shown = now;
        }
        assert_eq!(lines.len(), 1, "{lines:?}");
        (lines.remove(0), s.sum())
    }

    #[test]
    fn the_stage_that_was_longer_is_named_and_whether_the_card_waited_for_it() {
        let (line, sum) = goes([0.0, 8.0, 0.0], 8.0, 0.0);
        let stages = "stages of frame 60: 28.0 ms, usual 20.0; before the first job 6.0 ms (+0.0), recording 20.0 ms (+8.0), behind the last job 2.0 ms (+0.0);";
        assert!(line.starts_with(stages), "{line}");
        assert!(line.contains("9.0 ms where 5.0 are usual, 4.0 of them at work; the card worked 20.0 ms (+0.0) and stood 8.0 (+8.0);"), "{line}");
        assert!(line.contains("; the next 3 frames +0.0 ms;"), "{line}");
        assert!(line.ends_with("the card stood: recording"), "{line}");
        let sum = sum.expect("one stuck out");
        assert!(sum.contains("the card stood 1 (before the first job 0, recording 1, behind the last job 0)"), "{sum}");
        assert!(goes([8.0, 0.0, 0.0], 8.0, 0.0).0.ends_with("the card stood: before the first job"));
        // The card had enough to do meanwhile.
        assert!(goes([0.0, 8.0, 0.0], 0.0, 0.0).0.ends_with("only the call was late"));
        // It was slower, and the picture was handed over later for it.
        assert!(goes([0.0, 0.0, 8.0], 0.0, 8.0).0.ends_with("the card took longer"));
    }

    #[test]
    fn a_frame_the_card_never_ends_has_its_line_all_the_same() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let mut s = Stages::default();
        let mut lines = Vec::new();
        for n in 1..=20u64 {
            let began = start + ms(20 * n);
            let recorded = Recorded { began, done: ms(10), last: 7, took: 0, ran: 0, usual: 0 };
            s.sent(n, began);
            lines.extend(s.shown(n, began + ms(12), [ms(20), ms(12)], n == 2, Some(recorded)));
        }
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("the card was not through with it for long") && lines[0].ends_with("not known"), "{}", lines[0]);
        assert!(s.frames.len() <= LATEST);
    }

    #[test]
    fn a_long_frame_says_in_its_line_where_it_was_long() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let recorded = Recorded { began: start + ms(16), done: ms(31), last: 7, took: 24_000, ran: UNTOLD, usual: 2_100 };
        let line = recorded.in_words(start, start + ms(53)).unwrap();
        assert_eq!(line, "16.0 ms until its first recording job, 31.0 recording (last job: phase 7 24.0 ms (usual 2.1)), 6.0 until it was shown");
        let line = Recorded { ran: 1_900, ..recorded }.in_words(start, start + ms(53)).unwrap();
        assert!(line.contains("24.0 ms (1.9 ran, usual 2.1)"), "{line}");
        assert_eq!(recorded.in_words(start + ms(50), start + ms(99)), None, "that was the frame before");
        assert_eq!(recorded.in_words(start, start + ms(40)), None, "not done yet");
    }

    #[test]
    fn a_picture_with_nothing_recorded_since_the_last_has_no_stages() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let recorded = Recorded { began: start, done: ms(10), last: 7, took: 0, ran: 0, usual: 0 };
        let mut s = Stages::default();
        for n in 1..=20u64 {
            assert!(s.shown(n, start + ms(20 * n), [ms(90), ms(20)], n > 1, Some(recorded)).is_empty());
        }
        assert!(s.sum().is_none());
    }

    #[test]
    fn nothing_is_counted_unless_somebody_asks() {
        if std::env::var_os("XIAOHU_NATIVE_PC_LONG_FRAME_STAGES").is_none() {
            sent(1);
            done(1);
            assert!(!on() && shown(1, Instant::now(), Duration::from_millis(90), Duration::from_millis(20)).is_empty() && sum().is_none());
            assert!(all().is_none());
        }
    }
}
