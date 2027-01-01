//! The structures of far people and cars are brought up to date in every second or third frame (`XIAOHU_NATIVE_PC_RAY_FAR_BEAT=1`, off by itself;
//! `engine::parts::RAY_FAR_BEAT`).
//!
//! In every frame the engine has the structure of each moving thing that rays may hit brought up to date: its corners are unpacked, the structure is fitted to
//! them, and its triangles are kept for whoever hits them. That grows with the people around: some 10 to 30 structures a frame on an empty street, 200 to 340
//! in a busy one. Where such a thing stands is not in its structure but in the list of instances, which is built in every frame as ever. So what waits here
//! is a limb's or a wheel's place within the thing and nothing else, and it is seen by rays alone (reflections, indirect light, shadows that rays make): what
//! is drawn does not go by it.
//!
//! **Who waits.** From [`FROM`] metres on a thing has every second turn, from twice that every third, and never more than [`LONGEST`] lies between two turns:
//! under 40 frames a second nobody waits. Only one that was asked for in the frame before too: an update the engine itself asks for now and then is never
//! left out. They do not all wait in the same frame ([`lane`]), so the frames stay alike.
//!
//! **What stays behind.** The engine does not say which update is a thing's last. If that one was left out, the structure keeps the shape of a frame or two
//! before (less than a twentieth of a second of its last movement) until the thing moves again.
//!
//! **How far it is.** The lists of instances give places counted from the camera (the engine's walk takes the camera's place off: `place.rs` of
//! `xiaohu-native-ray-gather`). They may lie in the card's memory, which a processor reads slowly, so [`PIECE`] of them are read in a frame, of the longest
//! list, and a whole one in ten to twenty frames. Whether the places are the camera's is not taken on trust: a round counts only if something lies right at
//! the middle and a good part of all near it ([`Tally::is_the_cameras`]). If not, or for a thing that no round has shown lately, every update is done.
//!
//! Nothing is freed or made here. A structure that waits is the one of the frame before, whole, and its kept triangles are those it was fitted to.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

/// From so many metres on a thing waits (`XIAOHU_NATIVE_PC_RAY_FAR_BEAT_FROM`, 5 to 200).
const FROM: f32 = 15.0;
/// The longest between two turns of a thing that moves, in seconds.
const LONGEST: f32 = 0.05;
/// So many instances are read in a frame.
pub(in crate::render) const PIECE: usize = 96;
/// A shorter list says nothing of where the camera is.
const LEAST: u32 = 32;
/// A distance is believed for so many rounds after its own, and the rounds while the last look is no longer ago than so many frames.
const ROUNDS: u32 = 2;
const LATELY: u64 = 60;
/// Who was not asked for in so many frames is forgotten.
const FORGOTTEN: u64 = 600;
/// What lies right at the camera, and what lies near it (metres).
const AT_IT: f32 = 12.0;
const NEAR: f32 = 200.0;

/// What one round through a list has shown.
#[derive(Clone, Copy, Debug)]
struct Tally {
    all: u32,
    near: u32,
    nearest: f32,
}

impl Tally {
    const NONE: Tally = Tally { all: 0, near: 0, nearest: f32::INFINITY };

    fn takes(&mut self, apart: f32) {
        self.all += 1;
        self.near += u32::from(apart <= NEAR);
        self.nearest = self.nearest.min(apart);
    }

    /// Whether the places are counted from the camera. (From the map's middle nearly all would be far, and nothing at nought.)
    fn is_the_cameras(&self) -> bool {
        self.all >= LEAST && self.nearest <= AT_IT && self.near * 4 >= self.all
    }
}

/// A structure that is brought up to date.
#[derive(Clone, Copy, Debug)]
struct Moving {
    /// How near an instance of it was in the last round that showed one, and in the one before; and which round that was.
    apart: [f32; 2],
    round: Option<u32>,
    /// The frame it was asked for last, and how many updates in a row were left out.
    asked: u64,
    rested: u32,
}

impl Moving {
    const NEW: Moving = Moving { apart: [f32::INFINITY; 2], round: None, asked: u64::MAX, rested: 0 };

    fn seen(&mut self, apart: f32, round: u32) {
        if self.round == Some(round) {
            self.apart[0] = self.apart[0].min(apart);
            return;
        }
        let before = if self.round.is_some_and(|r| r.wrapping_add(1) == round) { self.apart[0] } else { f32::INFINITY };
        (self.apart, self.round) = ([apart, before], Some(round));
    }

    /// How far it is, if a round has shown it lately. (Of two instances the nearer one counts, also while a round has shown only the other so far.)
    fn distance(&self, round: u32) -> Option<f32> {
        self.round.filter(|&r| round.wrapping_sub(r) <= ROUNDS).map(|_| self.apart[0].min(self.apart[1]))
    }

    /// Whether the update asked for in frame `now` is left out, with a turn in `every` frames.
    fn rests(&mut self, lane: u64, now: u64, every: u32) -> bool {
        let on_the_way = self.asked.checked_add(1) == Some(now);
        self.asked = now;
        let rests = on_the_way && self.rested + 1 < every && (lane + now) % u64::from(every) != 0;
        self.rested = if rests { self.rested + 1 } else { 0 };
        rests
    }
}

/// In how many frames a thing so far away has one turn, where a frame takes `mean` seconds (nought: nobody knows).
fn every(apart: f32, from: f32, mean: f32) -> u32 {
    let wanted = match apart {
        a if a >= 2.0 * from => 3,
        a if a >= from => 2,
        _ => 1,
    };
    // (A hundredth more: 60 frames a second are 59.9 as well.)
    let most = if mean > 0.0 { (LONGEST * 1.01 / mean) as u32 } else { 1 };
    wanted.min(most.max(1))
}

/// Which of the frames is a structure's own.
fn lane(at: u64) -> u64 {
    (at >> 8).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40
}

/// The metres a word gives, if they are some.
fn from_of(said: Option<&str>) -> f32 {
    said.and_then(|v| v.trim().parse().ok()).filter(|m: &f32| (5.0..=200.0).contains(m)).unwrap_or(FROM)
}

struct State {
    of: HashMap<u64, Moving>,
    round: u32,
    /// Where in the list the next piece begins.
    next: u32,
    tally: Tally,
    /// Whether the last whole round was the camera's, and what it showed.
    sure: bool,
    last: Tally,
    /// The frame of the last look, and the longest list of this frame and of the one before.
    looked: Option<u64>,
    longest: [u32; 2],
    /// When the last frame ended.
    ended: Option<Instant>,
}

impl State {
    fn round_is_over(&mut self) {
        (self.sure, self.last) = (self.tally.is_the_cameras(), self.tally);
        self.tally = Tally::NONE;
        self.round = self.round.wrapping_add(1);
        self.next = 0;
    }
}

/// See the module.
pub(super) struct Beat {
    from: f32,
    state: Mutex<State>,
    /// A frame's mean length in seconds (f32 bits).
    mean: AtomicU32,
    asked: AtomicU64,
    rested: AtomicU64,
}

impl Beat {
    pub(super) fn new() -> Beat {
        Beat::beginning_at(from_of(std::env::var("XIAOHU_NATIVE_PC_RAY_FAR_BEAT_FROM").ok().as_deref()))
    }

    fn beginning_at(from: f32) -> Beat {
        let state = State {
            of: HashMap::new(),
            round: 0,
            next: 0,
            tally: Tally::NONE,
            sure: false,
            last: Tally::NONE,
            looked: None,
            longest: [0; 2],
            ended: None,
        };
        Beat { from, state: Mutex::new(state), mean: AtomicU32::new(0), asked: AtomicU64::new(0), rested: AtomicU64::new(0) }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A list of `count` instances is built in frame `now`: from which on, and how many of them [`Self::sees`] wants to have. One list a frame.
    pub(super) fn window(&self, now: u64, count: u32) -> Option<(u32, usize)> {
        let s = &mut *self.state();
        s.longest[0] = s.longest[0].max(count);
        // (The engine builds several lists, most of them short. The longest is a little shorter or longer from frame to frame.)
        if count < LEAST || count < s.longest[1] - s.longest[1] / 4 || s.looked == Some(now) {
            return None;
        }
        s.looked = Some(now);
        if s.next >= count {
            s.round_is_over();
        }
        Some((s.next, PIECE.min((count - s.next) as usize)))
    }

    /// What a [`Self::window`] of a list of `count` has: descriptions of instances, as Direct3D has them.
    pub(super) fn sees(&self, count: u32, instances: &[[u32; 16]]) {
        let s = &mut *self.state();
        for d in instances {
            let at = u64::from(d[14]) | u64::from(d[15]) << 32;
            let apart = [d[3], d[7], d[11]].into_iter().map(|v| f32::from_bits(v).powi(2)).sum::<f32>().sqrt();
            if at == 0 || !apart.is_finite() {
                continue;
            }
            s.tally.takes(apart);
            let round = s.round;
            if let Some(m) = s.of.get_mut(&at) {
                m.seen(apart, round);
            }
        }
        s.next += instances.len() as u32;
        if s.next >= count {
            s.round_is_over();
        }
    }

    /// Whether the update of the structure at `at`, asked for in frame `now`, is left out.
    pub(super) fn rests(&self, at: u64, now: u64) -> bool {
        let s = &mut *self.state();
        let known = s.sure && s.looked.is_some_and(|l| now.saturating_sub(l) <= LATELY);
        let round = s.round;
        let m = s.of.entry(at).or_insert(Moving::NEW);
        let every = match m.distance(round) {
            Some(apart) if known => every(apart, self.from, f32::from_bits(self.mean.load(Relaxed))),
            _ => 1,
        };
        let rests = m.rests(lane(at), now, every);
        self.asked.fetch_add(1, Relaxed);
        self.rested.fetch_add(u64::from(rests), Relaxed);
        rests
    }

    /// Something is built anew at `at`: it may be of another thing than what was there.
    pub(super) fn anew(&self, at: u64) {
        self.state().of.remove(&at);
    }

    /// A frame is over, and `now` is the next one's number.
    pub(super) fn frame(&self, now: u64) {
        self.frame_at(now, Instant::now());
    }

    fn frame_at(&self, now: u64, at: Instant) {
        let s = &mut *self.state();
        s.longest = [0, s.longest[0]];
        if let Some(before) = s.ended.replace(at) {
            let (took, mean) = (at.saturating_duration_since(before).as_secs_f32().min(0.1), f32::from_bits(self.mean.load(Relaxed)));
            let mean = if mean > 0.0 { mean + (took - mean) * 0.1 } else { took };
            self.mean.store(mean.to_bits(), Relaxed);
        }
        if now % 512 == 0 {
            s.of.retain(|_, m| m.asked.saturating_add(FORGOTTEN) > now);
        }
    }

    /// For the log's line on structures; nothing while nobody was asked.
    pub(super) fn line(&self) -> String {
        let asked = self.asked.load(Relaxed);
        if asked == 0 {
            return String::new();
        }
        let s = self.state();
        format!(
            " (beside {} left out of {asked} asked for, of things {} m away or more; {} move; the last round saw {} instances, {} within {NEAR} m, the nearest at {:.1} m{})",
            self.rested.load(Relaxed),
            self.from,
            s.of.len(),
            s.last.all,
            s.last.near,
            s.last.nearest,
            if s.sure { "" } else { ": not counted from the camera, so nobody waits" }
        )
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const A60TH: f32 = 1.0 / 60.0;

    fn instance(at: u64, x: f32) -> [u32; 16] {
        let mut d = [0; 16];
        (d[3], d[14], d[15]) = (x.to_bits(), at as u32, (at >> 32) as u32);
        d
    }

    /// Has a list of `all` seen whole, from frame `now` on; the first frame behind it.
    fn whole(b: &Beat, all: &[[u32; 16]], mut now: u64) -> u64 {
        let round = b.state().round;
        while b.state().round == round {
            let (first, many) = b.window(now, all.len() as u32).expect("a look");
            assert_eq!(b.window(now, all.len() as u32), None, "one a frame");
            b.sees(all.len() as u32, &all[first as usize..first as usize + many]);
            now += 1;
        }
        now
    }

    /// Frames of a 60th of a second; then the structures `of` are asked for once, so that they are known.
    fn ready(of: &[u64]) -> Beat {
        let (b, t) = (Beat::beginning_at(FROM), Instant::now());
        (0..3u8).for_each(|i| b.frame_at(1 + u64::from(i), t + Duration::from_secs_f32(A60TH * f32::from(i))));
        of.iter().for_each(|&at| assert!(!b.rests(at, 0)));
        b
    }

    #[test]
    fn the_turns_go_by_the_distance_and_by_the_frames_length() {
        assert_eq!([0.0, 14.9, 15.0, 29.9, 30.0, 500.0].map(|a| every(a, 15.0, A60TH)), [1, 1, 2, 2, 3, 3]);
        // At 47 frames a second no third frame, under 40 none at all; and none while nobody knows how long a frame takes.
        assert_eq!([1.0 / 47.0, 1.0 / 40.0, 1.0 / 30.0, 0.0].map(|mean| every(99.0, 15.0, mean)), [2, 2, 1, 1]);
        assert_eq!(every(f32::NAN, 15.0, A60TH), 1);
    }

    #[test]
    fn who_moves_in_every_frame_never_waits_longer_than_its_turn() {
        for every in 1..=3u32 {
            for lane in 0..6 {
                let mut m = Moving::NEW;
                let done: Vec<u64> = (0..60).filter(|&now| !m.rests(lane, now, every)).collect();
                assert!(done.windows(2).all(|w| w[1] - w[0] <= u64::from(every)), "{every} {lane}: {done:?}");
                assert!((60 / every as usize..=60 / every as usize + 2).contains(&done.len()), "{every} {lane}: {done:?}");
            }
        }
    }

    #[test]
    fn who_is_not_asked_for_in_each_frame_is_never_left_out() {
        let mut m = Moving::NEW;
        assert!((0..100).step_by(5).all(|now| !m.rests(1, now, 3)));
        // Nor the second time in one frame.
        assert!(m.rests(1, 96, 3) && !m.rests(1, 96, 3));
    }

    #[test]
    fn near_ones_and_unknown_ones_are_done_in_every_frame() {
        let (near, far, unknown) = (0x1000, 0x2000, 0x3000);
        let b = ready(&[near, far, unknown]);
        let mut all: Vec<_> = (0..250u16).map(|i| instance(0x10_0000 + u64::from(i) * 256, f32::from(i))).collect();
        all[200] = instance(near, 6.0);
        all[201] = instance(far, 40.0);
        let from = whole(&b, &all, 1);
        assert_eq!(from, 4, "250 in three frames");
        let left_out = |at| (from..from + 30).filter(|&now| b.rests(at, now)).count();
        assert_eq!([left_out(near), left_out(unknown)], [0, 0]);
        assert!((19..=20).contains(&left_out(far)));
        // It is another thing's now.
        b.anew(far);
        assert_eq!((from + 30..from + 60).filter(|&now| b.rests(far, now)).count(), 0);
    }

    #[test]
    fn places_that_are_not_the_cameras_keep_nobody_waiting() {
        let far = 0x2000;
        // Nothing at the middle; and something there, but nearly all of it far away.
        for (first, rest) in [(300.0, 100.0), (1.0, 3000.0)] {
            let b = ready(&[far]);
            let mut all = vec![instance(0x10_0000, rest); 200];
            (all[0], all[1]) = (instance(0x20_0000, first), instance(far, 50.0));
            let from = whole(&b, &all, 1);
            assert!((from..from + 30).all(|now| !b.rests(far, now)));
            assert!(b.line().contains("nobody waits"));
        }
    }

    #[test]
    fn of_two_instances_the_nearer_counts_and_an_old_look_does_not() {
        let mut m = Moving::NEW;
        assert_eq!(m.distance(0), None);
        m.seen(5.0, 4);
        m.seen(50.0, 4);
        assert_eq!(m.distance(4), Some(5.0));
        // The next round has shown only the far one so far; the one behind it no other.
        m.seen(50.0, 5);
        assert_eq!(m.distance(5), Some(5.0));
        m.seen(50.0, 6);
        assert_eq!([6, 8, 9].map(|round| m.distance(round)), [Some(50.0), Some(50.0), None]);
    }

    #[test]
    fn the_longest_list_is_looked_at() {
        let b = Beat::beginning_at(FROM);
        assert_eq!(b.window(1, LEAST - 1), None);
        assert!(b.window(1, 40).is_some(), "nobody knows a longer one yet");
        assert_eq!(b.window(1, 1000), None, "one a frame");
        b.frame_at(2, Instant::now());
        assert_eq!(b.window(2, 40), None);
        assert!(b.window(2, 900).is_some());
    }

    #[test]
    fn the_metres_are_a_players_within_reason() {
        assert_eq!([None, Some("25"), Some(" 7.5 "), Some("1"), Some("x"), Some("nan")].map(from_of), [FROM, 25.0, 7.5, FROM, FROM, FROM]);
    }
}
