//! Draws that go without a pipeline that is not made yet (`XIAOHU_NATIVE_PC_RENDER_DEFER=1`, off by itself).
//!
//! Without this a draw stands until its pipeline is there, up to five seconds ([`super::programs`]), and the frame with it: a driver compiles one for 100 to
//! 400 ms, now and then for two seconds. With it a thing that is new is missing for that long, and the frame goes on. The idea, and that what a draw is left out
//! for is made before other things while those give way to late frames, are EngineHook's (NOTICE.md); this is written anew.
//!
//! * **What lies on disk** is there in a few thousandths of a second: a draw waits for it, but all the draws of a frame together no longer than [`BUDGET`].
//! * **Everything else** is asked for and the draw is left out, if it [may be missing](may_be_missing). Where the other form of the pipeline can stand in, that
//!   draws ([`super::relative`], asked before this).
//! * **What may not be missing** stands as ever: see below. So does all while the world loads and just after ([`plays`]), and when so much is missing at once that
//!   it is no longer single things ([`MANY`]).
//! * **Nothing is missing for longer than [`LONGEST_OUT`] at a time**: then the draw stands for the rest.
//!
//! # Which passes
//!
//! The engine numbers the parts of a frame (`RenderPhases` in `xiaohu-native-game`). Those here draw into targets that the same frame clears or works out anew
//! before, so what is missing is missing in that frame alone. That was read out of 22 written-down frames of the game (day, night, street, coast): for each
//! texture a pass draws into, what is the first thing that happens to it in a frame?
//!
//! | phases | what | the first thing that happens to its targets |
//! |---|---|---|
//! | 65 | depth before the G-buffer | the depth is cleared, in 65 itself |
//! | 67 to 71, 73 to 77 | the G-buffer: opaque, far, cut out, decals, fading, trees, grass | cleared, in 65 and 66 |
//! | 23 to 26 | the sun's four maps, all in one texture | cleared, in 23 |
//! | 13, 14 | what is seen through, drawn over the lit picture | the picture is written anew by the lighting's programs; the depth of 14 is cleared there |
//!
//! These look alike and are not among them:
//!
//! * **21, lamps' shadows**: a program first copies a map that is kept from earlier frames into the one that is drawn into. What is missing in the kept one, which
//!   is drawn once when a lamp comes, would be missing for as long as the lamp is there.
//! * **45**: draws into one small target, and what comes of it is most likely read by the processor (EngineHook calls it the "hit picker").
//! * **42** (puddles, 64x64), **18** (the map for reflections), **33, 34, 44, 40, 41** (ground, heights, tracks, rain): kept.
//! * **2, 6, 7, 8, 29 to 31** (radar, films, scripts, the phone, the interface), **15, 59** and all without a number: pictures of the whole screen, icons and what is drawn once.
//! * **1, 17**: full screen passes, water and lamps' light among them. **66, 79 to 82**: a handful of draws, some of the whole screen.
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use super::desc::Pipeline;
use super::plan::Plan;

const SWITCH: &str = "XIAOHU_NATIVE_PC_RENDER_DEFER";

/// So long the draws of one frame wait for what lies on disk, all threads together: the time in which at least one of them waits.
const BUDGET: Duration = Duration::from_millis(4);
/// What was asked for so long ago and is not there takes longer than a draw waits for.
const SHORT: Duration = Duration::from_millis(20);
/// No draw is left out for one pipeline for longer than this without a pause: then it stands as without the switch.
const LONGEST_OUT: Duration = Duration::from_secs(3);
/// So long after the last draw that was left out for a pipeline the next one is another case.
const APART: Duration = Duration::from_secs(1);
/// When so many pipelines that draws were left out for are still to be made, draws with others stand: that is a new place, not a new thing.
pub(super) const MANY: usize = 64;
/// The world has to have been drawn for so long, and in so many frames, without a load or a menu between.
const SETTLED: Duration = Duration::from_secs(3);
const SETTLED_FRAMES: u32 = 90;
/// So long after a late frame nothing is made ahead.
const AFTER_LATE: Duration = Duration::from_secs(1);
/// How often the log has a line.
const SAID: Duration = Duration::from_secs(60);

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on(SWITCH);
        if on {
            tracing::info!("PC renderer: a draw in the world's own passes goes without a pipeline that has to be compiled, until that is there ({SWITCH}=1)");
        }
        on
    })
}

/// Whether all a phase draws into is made anew in each frame (see above). None: nobody knows which it is.
pub(super) fn is_drawn_anew(phase: Option<u32>) -> bool {
    matches!(phase, Some(13 | 14 | 23..=26 | 65 | 67..=71 | 73..=77))
}

/// What a recorder knows of a draw.
#[derive(Clone, Copy, Debug)]
pub(super) struct Draw {
    /// The part of the frame it is in ([`crate::engine::order::phase`]).
    pub phase: Option<u32>,
    /// It has so few corners that it may be a picture over the whole screen, or only the card knows how many.
    pub may_fill_the_screen: bool,
    /// It has a depth target.
    pub depth: bool,
    /// The engine counts the pixels of what is drawn now.
    pub is_counted: bool,
    /// It has a view for writing among those its programs take by their place in the heap. (The plan does not say which of those are written.)
    pub writes_by_place: bool,
}

/// Whether a pipeline can never be left out by [`may_be_missing`], from its description alone: compute dispatches and graphics pipelines that do not test depth.
pub(super) fn must_stand_pipeline(of: &Pipeline) -> bool {
    of.compute.is_some() || of.graphics.as_ref().is_none_or(|g| !g.depth.DepthEnable.as_bool())
}

/// Whether a pipeline can never be left out by [`may_be_missing`] once its binding plan is known: compute, no depth test, or any UAV write.
pub(super) fn must_stand(of: &Pipeline, plan: &Plan) -> bool {
    must_stand_pipeline(of) || plan.stages.iter().any(|s| !s.uavs.is_empty() || !s.root_uavs.is_empty())
}

/// Whether nothing but this frame's picture suffers if a draw is missing.
///
/// The passes are those above. In them, not what writes anything besides its targets: others go on from that. (One program for decals does, and most of what makes up smoke.)
/// The engine draws nothing under a condition of the card's (predication), and the arguments the card reads for a draw are those of the draw alone, so they change
/// no state either way.
pub(super) fn may_be_missing(draw: Draw, of: &Pipeline, plan: &Plan) -> bool {
    is_drawn_anew(draw.phase) && draw.depth && !draw.may_fill_the_screen && !draw.is_counted && !draw.writes_by_place && !must_stand(of, plan)
}

/// What the frame's draws have waited so far.
#[derive(Default)]
struct Budget {
    frame: u64,
    used: Duration,
    /// How many wait now, and since when at least one does.
    waiting: u32,
    since: Option<Instant>,
}

impl Budget {
    /// Somebody wants to wait in `frame`: for how long at the most, if at all. Then [`Self::ends`] has to come.
    fn begins(&mut self, frame: u64, now: Instant) -> Option<Duration> {
        if self.frame != frame {
            (self.frame, self.used) = (frame, Duration::ZERO);
            // (Whoever still waits does so in this frame's time from now on.)
            self.since = self.since.map(|_| now);
        }
        let used = self.used + self.since.map_or(Duration::ZERO, |since| now.saturating_duration_since(since));
        let left = BUDGET.checked_sub(used).filter(|left| !left.is_zero())?;
        self.waiting += 1;
        self.since.get_or_insert(now);
        Some(left)
    }

    fn ends(&mut self, now: Instant) {
        self.waiting = self.waiting.saturating_sub(1);
        if self.waiting == 0 {
            self.used += self.since.take().map_or(Duration::ZERO, |since| now.saturating_duration_since(since));
        }
    }
}

/// Since when draws are left out for one form of a pipeline, and when the last one was: milliseconds of [`Defer`]'s, 32 bits each. Nought: none was.
#[derive(Default)]
pub(super) struct Out(AtomicU64);

impl Out {
    /// For how long they are, at `now` (none: this would be the first).
    fn since(&self, now: u32) -> Option<Duration> {
        let was = self.0.load(Relaxed);
        let (first, last) = ((was >> 32) as u32, was as u32);
        let goes_on = was != 0 && now.saturating_sub(last) <= APART.as_millis() as u32;
        goes_on.then(|| Duration::from_millis(u64::from(now.saturating_sub(first))))
    }

    fn one_more(&self, now: u32) {
        let first = if self.since(now).is_some() { self.0.load(Relaxed) >> 32 } else { u64::from(now) };
        self.0.store(first << 32 | u64::from(now), Relaxed);
    }
}

/// What a draw does whose pipeline is not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Goes {
    /// It stands as without the switch.
    Stands,
    /// It goes without. `first`: no other did for this pipeline lately, so somebody has to ask for it. `shortly`: it may wait a moment first if that lies on disk.
    Without { first: bool, shortly: bool },
}

/// The phases that are told apart in the log.
const PHASES: usize = 96;

/// Since the last line.
struct Counts {
    left_out: [AtomicU32; PHASES],
    frames: AtomicU32,
    /// The number of the last frame of those.
    frame: AtomicU64,
    pipelines: AtomicU32,
    /// Milliseconds.
    longest_out: AtomicU32,
    /// Short waits, and those of what stood as ever: how many, all together and the longest (microseconds).
    short: [AtomicU64; 3],
    stood: [AtomicU64; 3],
}

impl Counts {
    const NONE: Counts = Counts {
        left_out: [const { AtomicU32::new(0) }; PHASES],
        frames: AtomicU32::new(0),
        frame: AtomicU64::new(u64::MAX),
        pipelines: AtomicU32::new(0),
        longest_out: AtomicU32::new(0),
        short: [const { AtomicU64::new(0) }; 3],
        stood: [const { AtomicU64::new(0) }; 3],
    };
}

fn waited(of: &[AtomicU64; 3], took: Duration) {
    let took = took.as_micros() as u64;
    of[0].fetch_add(1, Relaxed);
    of[1].fetch_add(took, Relaxed);
    of[2].fetch_max(took, Relaxed);
}

/// What [`super::programs::Programs`] has with the switch.
pub(super) struct Defer {
    began: Instant,
    /// Whether the world is drawn and nothing loads; and the number of the frame.
    plays: fn() -> bool,
    frame: fn() -> u64,
    budget: Mutex<Budget>,
    counts: Counts,
    said: Mutex<Instant>,
}

impl Defer {
    pub(super) fn new() -> Defer {
        Defer::with(plays, super::frames::now)
    }

    pub(super) fn with(plays: fn() -> bool, frame: fn() -> u64) -> Defer {
        let now = Instant::now();
        Defer { began: now, plays, frame, budget: Mutex::default(), counts: Counts::NONE, said: Mutex::new(now) }
    }

    /// (Never nought.)
    fn clock(&self, now: Instant) -> u32 {
        now.saturating_duration_since(self.began).as_millis() as u32 + 1
    }

    /// What a draw does that may be missing. `to_come`: so many pipelines that draws were left out for are not made yet.
    pub(super) fn goes(&self, out: &Out, to_come: usize, now: Instant) -> Goes {
        if !(self.plays)() {
            return Goes::Stands;
        }
        match out.since(self.clock(now)) {
            None if to_come >= MANY => Goes::Stands,
            None => Goes::Without { first: true, shortly: true },
            // (It does not write down that it was missing now. So if it stands in vain it is a new case, and not every frame stands.)
            Some(since) if since >= LONGEST_OUT => Goes::Stands,
            Some(since) => Goes::Without { first: false, shortly: since < SHORT },
        }
    }

    /// Runs `wait` with the time that is left for this frame's draws, and writes down how long it took. Whether it says that what it waited for came: not, if there is
    /// none left.
    pub(super) fn shortly(&self, wait: impl FnOnce(Duration) -> bool) -> bool {
        let budget = || self.budget.lock().unwrap_or_else(PoisonError::into_inner);
        let began = Instant::now();
        let Some(left) = budget().begins((self.frame)(), began) else { return false };
        let there = wait(left);
        budget().ends(Instant::now());
        waited(&self.counts.short, began.elapsed());
        super::slow::spent(super::slow::On::Programs, began.elapsed());
        there
    }

    /// A draw or dispatch stood as without the switch.
    pub(super) fn stood(&self, took: Duration) {
        waited(&self.counts.stood, took);
    }

    /// A draw of `phase` was left out.
    pub(super) fn left_out(&self, out: &Out, phase: Option<u32>, now: Instant) {
        let (c, now, frame) = (&self.counts, self.clock(now), (self.frame)());
        match out.since(now) {
            None => _ = c.pipelines.fetch_add(1, Relaxed),
            Some(since) => _ = c.longest_out.fetch_max(since.as_millis() as u32, Relaxed),
        }
        out.one_more(now);
        c.left_out[(phase.unwrap_or(0) as usize).min(PHASES - 1)].fetch_add(1, Relaxed);
        if c.frame.swap(frame, Relaxed) != frame {
            c.frames.fetch_add(1, Relaxed);
        }
    }

    /// The minute's line, if one is over; then the next begins. `to_come` as in [`Self::goes`].
    pub(super) fn minute(&self, to_come: usize, now: Instant) -> Option<String> {
        {
            let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
            if now.saturating_duration_since(*said) < SAID {
                return None;
            }
            *said = now;
        }
        let c = &self.counts;
        let mut by_phase: Vec<(u32, u32)> = c.left_out.iter().zip(0..).map(|(n, phase)| (n.swap(0, Relaxed), phase)).filter(|(n, _)| *n > 0).collect();
        by_phase.sort_unstable_by_key(|&(n, phase)| (std::cmp::Reverse(n), phase));
        let draws: u32 = by_phase.iter().map(|(n, _)| n).sum();
        let of: Vec<String> = by_phase.iter().take(4).map(|&(n, phase)| format!("{n} in {}", crate::engine::order::phase_name(phase))).collect();
        let [frames, pipelines, longest] = [&c.frames, &c.pipelines, &c.longest_out].map(|n| n.swap(0, Relaxed));
        let [short, stood] = [&c.short, &c.stood].map(|of| of.each_ref().map(|n| n.swap(0, Relaxed)));
        let ms = |us: u64| us as f64 / 1000.0;
        Some(format!(
            "pipelines that were not there, in the last minute: {draws} draws left out in {frames} frames for {pipelines} pipelines{}, the longest for {longest} ms; {} \
             short waits for what is on disk, {:.1} ms together, the longest {:.1}; {} waits as ever, {:.1} ms together, the longest {:.1}; {to_come} still to be made; \
             what is made ahead rested {} times",
            if of.is_empty() { String::new() } else { format!(" ({})", of.join(", ")) },
            short[0],
            ms(short[1]),
            ms(short[2]),
            stood[0],
            ms(stood[1]),
            ms(stood[2]),
            RESTED.swap(0, Relaxed),
        ))
    }
}

// ---- What the frames say ------------------------------------------------------------------------------------------------------------------

/// Milliseconds of [`clock`]'s: since when frames are the world's without another between (nought: the last was none), and when the last late one was shown.
static SINCE: AtomicU64 = AtomicU64::new(0);
static LATE: AtomicU64 = AtomicU64::new(0);
/// How many frames of the world there were since then.
static FRAMES: AtomicU32 = AtomicU32::new(0);
/// How often what is made ahead began to rest, since the last line.
static RESTED: AtomicU32 = AtomicU32::new(0);

/// (Never nought.)
fn clock() -> u64 {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    BEGAN.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// The engine is done with a frame. `world`: it was one of the world's, not a load, a menu or a film.
pub(super) fn frame(world: bool) {
    if !world {
        SINCE.store(0, Relaxed);
        FRAMES.store(0, Relaxed);
    } else if FRAMES.fetch_add(1, Relaxed) == 0 {
        SINCE.store(clock(), Relaxed);
    }
}

/// The window shows a frame that took much longer than usual.
pub(super) fn is_late() {
    LATE.store(clock(), Relaxed);
}

/// Whether the player is in the world, and has been for a moment. The first frames behind a load are drawn behind a black picture, and there things are drawn once and
/// kept; nobody sees them stand.
fn plays() -> bool {
    has_settled(SINCE.load(Relaxed), FRAMES.load(Relaxed), clock())
}

/// (In frames too: the first ones may take seconds each.)
fn has_settled(since: u64, frames: u32, now: u64) -> bool {
    since != 0 && frames >= SETTLED_FRAMES && now.saturating_sub(since) >= SETTLED.as_millis() as u64
}

/// Whether what is only made ahead is to wait: a frame was late a moment ago.
pub(super) fn others_rest() -> bool {
    plays() && was_late(LATE.load(Relaxed), clock())
}

fn was_late(late: u64, now: u64) -> bool {
    late != 0 && now.saturating_sub(late) < AFTER_LATE.as_millis() as u64
}

/// It begins to.
pub(super) fn rests() {
    RESTED.fetch_add(1, Relaxed);
}

#[cfg(test)]
mod tests {
    use windows::Win32::Graphics::Direct3D12::D3D12_DEPTH_STENCIL_DESC1;

    use super::super::created::plain;
    use super::super::desc::{Graphics, Stage};
    use super::super::plan::{RootView, StagePlan};
    use super::*;

    const DRAW: Draw = Draw { phase: Some(67), may_fill_the_screen: false, depth: true, is_counted: false, writes_by_place: false };

    fn pipeline(tests_depth: bool) -> Pipeline {
        let depth = D3D12_DEPTH_STENCIL_DESC1 { DepthEnable: tests_depth.into(), ..plain().depth };
        Pipeline { compute: None, mesh: Some(1), vertex: None, pixel: Some(2), graphics: Some(Graphics { depth, ..plain() }) }
    }

    fn plan(writes: bool) -> Plan {
        let root_uavs = if writes { vec![RootView { slot: 0, param: 0 }] } else { Vec::new() };
        let stage = StagePlan {
            stage: Stage::Pixel,
            words: None,
            root_srvs: Vec::new(),
            root_uavs,
            root_cbvs: Vec::new(),
            cbvs: Vec::new(),
            raw_srvs: Vec::new(),
            structures: Vec::new(),
            pool: None,
            srvs: Vec::new(),
            uavs: Vec::new(),
            samplers: Vec::new(),
            halves: Vec::new(),
            half_ranges: Vec::new(),
            halves_index: Default::default(),
        };
        Plan { slot_entries: Vec::new(), slot_ranges: Vec::new(), slot_index: Default::default(), system: None, heap_views: None, stages: vec![stage], dwords: 0 }
    }

    #[test]
    fn only_passes_that_are_drawn_anew_may_miss_a_draw() {
        let may = |phase| may_be_missing(Draw { phase, ..DRAW }, &pipeline(true), &plan(false));
        let all: Vec<u32> = (0..256).filter(|&n| may(Some(n))).collect();
        assert_eq!(all, [13, 14, 23, 24, 25, 26, 65, 67, 68, 69, 70, 71, 73, 74, 75, 76, 77]);
        // Lamps' shadows (kept), what the processor reads, and what nobody has a number for.
        assert!(![Some(21), Some(45), None].into_iter().any(may));
    }

    #[test]
    fn what_changes_more_than_the_picture_is_not_left_out() {
        let may = |draw, of: &Pipeline, plan: &Plan| may_be_missing(draw, of, plan);
        let (of, none) = (pipeline(true), plan(false));
        assert!(may(DRAW, &of, &none));
        assert!(!may(Draw { may_fill_the_screen: true, ..DRAW }, &of, &none), "a picture over the whole screen");
        assert!(!may(Draw { depth: false, ..DRAW }, &of, &none), "without depth");
        assert!(!may(Draw { is_counted: true, ..DRAW }, &of, &none), "its pixels are counted");
        assert!(!may(DRAW, &pipeline(false), &none), "it does not look at the depth");
        assert!(!may(DRAW, &of, &plan(true)), "it writes something else");
        assert!(!may(Draw { writes_by_place: true, ..DRAW }, &of, &none), "the same by its place in the heap");
        assert!(!may(DRAW, &Pipeline { compute: Some(3), mesh: None, vertex: None, pixel: None, graphics: None }, &none), "a dispatch");
    }

    #[test]
    fn pipelines_that_must_stand_are_identified_for_preloading_and_eviction() {
        let depth_on = pipeline(true);
        let depth_off = pipeline(false);
        let compute = Pipeline { compute: Some(3), mesh: None, vertex: None, pixel: None, graphics: None };
        let (no_uav, has_uav) = (plan(false), plan(true));
        assert!(!must_stand_pipeline(&depth_on) && !must_stand(&depth_on, &no_uav));
        assert!(must_stand(&depth_on, &has_uav), "a graphics draw writing a UAV cannot be left out");
        assert!(must_stand_pipeline(&depth_off) && must_stand(&depth_off, &no_uav), "no depth test cannot be left out");
        assert!(must_stand_pipeline(&compute) && must_stand(&compute, &no_uav), "compute dispatches cannot be left out");
        // Every pipeline marked must_stand is rejected by may_be_missing even in an eligible world draw.
        for (of, pl) in [(&depth_on, &has_uav), (&depth_off, &no_uav), (&compute, &no_uav)] {
            assert!(must_stand(of, pl) && !may_be_missing(DRAW, of, pl));
        }
    }

    #[test]
    fn a_frames_draws_wait_no_longer_than_one_budget_together() {
        let t = Instant::now();
        let ms = |n: u64| Duration::from_millis(n);
        let mut b = Budget::default();
        // Two at the same time cost the frame that time once.
        assert_eq!(b.begins(1, t), Some(BUDGET));
        assert_eq!(b.begins(1, t + ms(1)), Some(BUDGET - ms(1)));
        b.ends(t + ms(2));
        b.ends(t + ms(3));
        // What nobody waited in between costs nothing.
        assert_eq!(b.begins(1, t + ms(50)), Some(BUDGET - ms(3)));
        b.ends(t + ms(51));
        assert_eq!(b.begins(1, t + ms(60)), None, "it is used up");
        // The next frame has its own, also while somebody still waits from the one before.
        assert_eq!(b.begins(2, t + ms(70)), Some(BUDGET));
        assert_eq!(b.begins(3, t + ms(80)), Some(BUDGET));
        b.ends(t + ms(81));
        b.ends(t + ms(82));
        assert_eq!(b.begins(3, t + ms(90)), Some(BUDGET - ms(2)));
    }

    #[test]
    fn nothing_is_missing_for_too_long_nor_too_much_at_once() {
        let defer = Defer::with(|| true, || 1);
        let (out, t) = (Out::default(), defer.began);
        let ms = |n: u64| t + Duration::from_millis(n);
        assert_eq!(defer.goes(&out, MANY, t), Goes::Stands, "a new place");
        assert_eq!(defer.goes(&out, MANY - 1, t), Goes::Without { first: true, shortly: true });
        defer.left_out(&out, Some(67), t);
        assert_eq!(defer.goes(&out, MANY, ms(16)), Goes::Without { first: false, shortly: true }, "what is asked for already is not many more");
        assert_eq!(defer.goes(&out, 1, ms(33)), Goes::Without { first: false, shortly: false });
        let mut at = 0;
        while defer.goes(&out, 1, ms(at)) != Goes::Stands {
            defer.left_out(&out, Some(67), ms(at));
            at += 100;
            assert!(at < 10_000, "it is missing for ever");
        }
        assert_eq!(Duration::from_millis(at), LONGEST_OUT);
        // It stood in vain: another case, and not every frame stands.
        assert_eq!(defer.goes(&out, 1, ms(at + 5_000)), Goes::Without { first: true, shortly: true });
    }

    #[test]
    fn nothing_is_missing_while_the_world_loads() {
        let defer = Defer::with(|| false, || 1);
        assert_eq!(defer.goes(&Out::default(), 0, defer.began), Goes::Stands);
        let long = SETTLED.as_millis() as u64;
        assert!(has_settled(1, SETTLED_FRAMES, 1 + long));
        assert!(!has_settled(0, SETTLED_FRAMES, 1 + long), "the last frame was no picture of the world");
        assert!(!has_settled(1, SETTLED_FRAMES - 1, 1 + 10 * long), "a few frames that took seconds each");
        assert!(!has_settled(1, SETTLED_FRAMES, long), "it has only begun");
    }

    #[test]
    fn what_is_made_ahead_rests_for_a_moment_after_a_late_frame() {
        assert!(!was_late(0, 5), "none was late");
        assert!(was_late(5_000, 5_000) && was_late(5_000, 5_999));
        assert!(!was_late(5_000, 6_000));
    }

    #[test]
    fn the_minutes_line_counts_what_was_missing_and_begins_anew() {
        static FRAME: AtomicU64 = AtomicU64::new(7);
        let defer = Defer::with(|| true, || FRAME.load(Relaxed));
        let (one, other, t) = (Out::default(), Out::default(), defer.began);
        let ms = |n: u64| t + Duration::from_millis(n);
        defer.left_out(&one, Some(67), t);
        defer.left_out(&other, Some(25), t);
        FRAME.store(8, Relaxed);
        defer.left_out(&one, Some(67), ms(40));
        assert!(defer.shortly(|left| left <= BUDGET && !left.is_zero()));
        assert!(!defer.shortly(|_| {
            std::thread::sleep(BUDGET);
            false
        }));
        assert!(!defer.shortly(|_| unreachable!("this frame's time is used up")));
        defer.stood(Duration::from_millis(30));
        defer.stood(Duration::from_millis(12));
        assert_eq!(defer.minute(2, ms(59_000)), None);
        let line = defer.minute(2, ms(60_000)).expect("a minute is over");
        for part in [
            "3 draws left out in 2 frames for 2 pipelines (2 in phase 67, 1 in phase 25), the longest for 40 ms",
            "2 short waits for what is on disk",
            "2 waits as ever, 42.0 ms together, the longest 30.0",
            "2 still to be made",
        ] {
            assert!(line.contains(part), "{part}: {line}");
        }
        let next = defer.minute(0, ms(120_000)).expect("the next is over");
        assert!(next.contains("0 draws left out in 0 frames for 0 pipelines, the longest for 0 ms") && next.contains("0 waits as ever"), "{next}");
    }
}
