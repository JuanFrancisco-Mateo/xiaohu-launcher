//! Whether the game keeps its pace at more than 60 frames a second, in numbers: `XIAOHU_NATIVE_RATE_PROBE=1`, for a test. It reads and changes nothing.
//!
//! Some things of the title's go by its frames and not by time (`engine/mends`: `short_steps`, `script_rate`, `real_time` and `timer_carry`), and
//! nobody sees by eye whether a mend of them is right. Once a frame, after the title's script update, this looks which way the player on foot is
//! turned and what the title's timer says. The log then has
//!
//! * a line for each turn of 40 degrees or more: how far, how long, and how fast at its fastest. The same stick at a limit of 30 and of 120 must give
//!   the same;
//! * every five seconds the frames, the game's time against the wall's, the timer's whole milliseconds against its total, and what scripts were told
//!   the rate is against what it was: a wait counted in frames takes that many times as long as it should. In free play no script asks (none did in 60
//!   runs of the bench), so this asks once before each line, by the very command the scripts have.
//!
//! All rates of turning are of steps of 60 ms or a little more, which are whole frames at 30, 60 and 120, so that short frames do not look quicker.
use std::f32::consts::{PI, TAU};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::scripthook::{self, Native};
use crate::title::get;

const SWITCH: &str = "XIAOHU_NATIVE_RATE_PROBE";

const PLAYER_PED_ID: Native = Native { rva: 0x450_4480, hash: 0x6471_f11f_f69d_8a77 };
/// `(entity) -> radians`
const GET_ENTITY_HEADING: Native = Native { rva: 0x3c0_9ed0, hash: 0x91d0_aaf8_3dcf_226a };
const GET_ENTITY_SPEED: Native = Native { rva: 0x3c0_a900, hash: 0x5acc_207e_0494_5aef };
/// `() -> frames a second`: the command whose call `engine/mends/script_rate.rs` changes.
const FRAME_RATE: Native = Native { rva: 0x3e8_7e50, hash: 0x0bb2_0f74_b5a2_5613 };

/// The game's timer: its total in milliseconds, its frames at 4, and its last step in whole milliseconds at 0x10. And whether the game is paused.
const TIMER: usize = 0xABB_EF40;
const PAUSED: usize = 0xABB_E2E0;
/// Two reads of theirs in the title's update, by which the places are known to be right.
const READS: [(usize, &[u8]); 2] = [(0x222_673B, &[0x8B, 0x05, 0xFF, 0x87, 0x99, 0x08]), (0x222_6710, &[0x40, 0x8A, 0x3D, 0xC9, 0x7B, 0x99, 0x08])];

const SAID: Duration = Duration::from_secs(5);
/// A look at the heading, and from how fast and how far on it is a turn (radians).
const LOOK: Duration = Duration::from_millis(60);
const QUICK: f32 = 45.0 / 180.0 * PI;
const FAR: f32 = 40.0 / 180.0 * PI;

/// After [`scripthook::install`].
pub(crate) fn install() {
    if !xiaohu_native_core::switch::on(SWITCH) {
        return;
    }
    let base = scripthook::base();
    // SAFETY: code of the mapped program of this build: there is a base only then.
    let reads = base != 0 && READS.iter().all(|&(at, code)| unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) } == code);
    if !reads || !scripthook::check(&[PLAYER_PED_ID, GET_ENTITY_HEADING, GET_ENTITY_SPEED, FRAME_RATE]) {
        tracing::warn!("rate probe: the title is not as it is known here, so nothing is measured ({SWITCH})");
        return;
    }
    scripthook::each_update(turn);
    tracing::info!("rate probe: turns and the game's time are measured ({SWITCH}=1)");
}

/// How often this asked for the rate itself.
static OURS: AtomicU32 = AtomicU32::new(0);

/// After each script update, of which there are several a frame.
fn turn() {
    static PROBE: Mutex<Option<Probe>> = Mutex::new(None);
    if !crate::render::frames::world_drawn() {
        return;
    }
    let base = scripthook::base();
    // SAFETY: the title's own numbers, whose places were looked at in `install`.
    let (ms, frame, step, paused): (u32, u32, u32, u8) = unsafe { (get(base + TIMER), get(base + TIMER + 4), get(base + TIMER + 0x10), get(base + PAUSED)) };
    let now = Instant::now();
    let mut held = PROBE.lock().unwrap_or_else(PoisonError::into_inner);
    let probe = held.get_or_insert_with(|| Probe::new(now, ms, frame));
    if probe.frame == frame {
        return;
    }
    if let Some((heading, speed)) = player() {
        probe.fastest = probe.fastest.max(speed);
        if let Some(turned) = probe.turning.look(now, heading) {
            probe.turns += 1;
            tracing::info!("rate probe: {turned}");
        }
    }
    if probe.due(now) {
        // (Nothing is counted where scripts have the title's own answer.)
        let before = crate::engine::scripts_asked().0;
        // SAFETY: on the script thread after its update; the function was checked in `install`, and it takes nothing.
        let _ = unsafe { scripthook::call(FRAME_RATE, &[]) };
        OURS.fetch_add(crate::engine::scripts_asked().0.wrapping_sub(before), Relaxed);
    }
    let (asked, told) = crate::engine::scripts_asked();
    if let Some(line) = probe.one(now, ms, frame, step, paused != 0, (asked.wrapping_sub(OURS.load(Relaxed)), told)) {
        tracing::info!("rate probe: {line}");
    }
}

/// Which way the player is turned (radians) and how fast they go (metres a second).
fn player() -> Option<(f32, f32)> {
    // SAFETY: only from `turn`, on the script thread after its update; the functions were checked in `install`, and a handle is two words.
    unsafe {
        let [a, b, ..] = scripthook::call(PLAYER_PED_ID, &[]);
        if (a, b) == (0, 0) {
            return None;
        }
        let [heading, speed] = [GET_ENTITY_HEADING, GET_ENTITY_SPEED].map(|native| f32::from_bits(scripthook::call(native, &[a, b])[0] as u32));
        Some((heading, speed))
    }
}

/// A turn that is over (radians, seconds).
#[derive(Debug, PartialEq)]
struct Turned {
    angle: f32,
    took: f32,
    fastest: f32,
}

impl std::fmt::Display for Turned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [angle, mean, fastest] = [self.angle, self.angle / self.took, self.fastest].map(f32::to_degrees);
        write!(f, "a turn of {angle:.0} degrees in {:.2} s: {mean:.0} a second, {fastest:.0} at the fastest", self.took)
    }
}

/// How far a turn has gone, with its sign, how long, and its fastest look.
#[derive(Clone, Copy, Default)]
struct Going {
    angle: f32,
    took: f32,
    fastest: f32,
}

#[derive(Default)]
struct Turning {
    last: Option<(Instant, f32)>,
    going: Option<Going>,
}

impl Turning {
    /// The player is turned to `heading`: the turn that ended with this look, if one did.
    fn look(&mut self, now: Instant, heading: f32) -> Option<Turned> {
        let (at, before) = *self.last.get_or_insert((now, heading));
        let gone = now.saturating_duration_since(at);
        if gone < LOOK {
            return None;
        }
        self.last = Some((now, heading));
        let (by, gone) = ((heading - before + PI).rem_euclid(TAU) - PI, gone.as_secs_f32());
        let rate = by.abs() / gone;
        // (After a pause or a load nobody knows how it went.)
        let quick = gone < 0.25 && rate >= QUICK;
        let same_way = self.going.is_none_or(|going| going.angle * by > 0.0);
        if quick && same_way {
            let Going { angle, took, fastest } = self.going.unwrap_or_default();
            self.going = Some(Going { angle: angle + by, took: took + gone, fastest: fastest.max(rate) });
            return None;
        }
        // (The other way at once: that is the next one.)
        let next = quick.then_some(Going { angle: by, took: gone, fastest: rate });
        let over = std::mem::replace(&mut self.going, next)?;
        (over.angle.abs() >= FAR).then(|| Turned { angle: over.angle.abs(), took: over.took, fastest: over.fastest })
    }
}

/// The seconds since the last line.
struct Probe {
    since: Instant,
    /// The timer's last total and frame.
    ms: u32,
    frame: u32,
    /// How often scripts had asked for the rate when it began.
    asked: u32,
    frames: u32,
    game: u32,
    /// Of frames that followed one another: the total's milliseconds, and the steps'.
    total: u32,
    steps: u32,
    paused: bool,
    turning: Turning,
    turns: u32,
    fastest: f32,
}

impl Probe {
    fn new(now: Instant, ms: u32, frame: u32) -> Probe {
        Probe { since: now, ms, frame, asked: 0, frames: 0, game: 0, total: 0, steps: 0, paused: false, turning: Turning::default(), turns: 0, fastest: 0.0 }
    }

    /// Whether the next [`Probe::one`] is to say something.
    fn due(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) >= SAID
    }

    /// Another frame; what the last seconds were like, if it is time to say so. `scripts`: how often they asked for the rate, and what they heard last.
    fn one(&mut self, now: Instant, ms: u32, frame: u32, step: u32, paused: bool, scripts: (u32, i32)) -> Option<String> {
        let (went, many) = (ms.wrapping_sub(self.ms), frame.wrapping_sub(self.frame));
        (self.ms, self.frame) = (ms, frame);
        self.paused |= paused;
        self.frames = self.frames.wrapping_add(many);
        self.game = self.game.wrapping_add(went);
        if many == 1 {
            self.total = self.total.wrapping_add(went);
            self.steps = self.steps.wrapping_add(step);
        }
        if !self.due(now) {
            return None;
        }
        let gone = now.saturating_duration_since(self.since).as_secs_f32();
        let fps = self.frames as f32 / gone;
        let line = (!self.paused).then(|| {
            let (asked, told) = (scripts.0.wrapping_sub(self.asked), scripts.1);
            let waits = if told > 0 { format!("the last told {told}, a wait takes {:.2} of its time", told as f32 / fps) } else { "none told".to_owned() };
            format!(
                "{fps:.1} fps; game time {:.3} of the wall's; whole ms {:.3} of the timer's; scripts asked {asked} times, {waits}; {} turns; at most {:.1} m/s",
                self.game as f32 / (gone * 1000.0),
                self.steps as f32 / self.total.max(1) as f32,
                self.turns,
                self.fastest,
            )
        });
        let turning = std::mem::take(&mut self.turning);
        *self = Probe { asked: scripts.0, turning, ..Probe::new(now, ms, frame) };
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is seen of a turn by `degrees` at `speed` degrees a second in frames of `fps`, from a stand to a stand.
    fn seen(fps: f64, degrees: f64, speed: f64) -> Vec<Turned> {
        let (start, mut turning) = (Instant::now(), Turning::default());
        (0..(fps * 4.0) as u32)
            .filter_map(|n| {
                let at = f64::from(n) / fps;
                let heading = 170.0 + ((at - 1.0).max(0.0) * speed).min(degrees.abs()) * degrees.signum();
                // (Across the seam at half a turn, as the title has it.)
                turning.look(start + Duration::from_secs_f64(at), (heading.to_radians() as f32 + PI).rem_euclid(TAU) - PI)
            })
            .collect()
    }

    #[test]
    fn the_same_turn_is_the_same_at_every_rate() {
        for fps in [30.0, 60.0, 90.0, 120.0, 144.0] {
            for degrees in [90.0, -90.0] {
                let all = seen(fps, degrees, 300.0);
                assert_eq!(all.len(), 1, "{fps}: {all:?}");
                // (What is slower than a turn at its two ends is not counted.)
                assert!((all[0].angle.to_degrees() - 90.0).abs() < 7.0, "{fps}: {all:?}");
                assert!((all[0].fastest.to_degrees() - 300.0).abs() < 3.0, "{fps}: {all:?}");
            }
        }
        // Twice as fast is seen as that; a glance, or a slow walk round, is no turn.
        assert!((seen(120.0, 90.0, 600.0)[0].fastest.to_degrees() - 600.0).abs() < 6.0);
        assert!(seen(120.0, 30.0, 300.0).is_empty() && seen(120.0, 60.0, 30.0).is_empty());
    }

    #[test]
    fn a_line_has_the_games_time_and_what_a_wait_takes() {
        let start = Instant::now();
        let at = |seconds: f64| start + Duration::from_secs_f64(seconds + 1e-6);
        let mut probe = Probe::new(start, 1000, 7);
        // 60 frames a second of 16.67 ms, each step cut to 16 and the total not; scripts believe in 120.
        let lines: Vec<String> = (1..=300u32)
            .filter_map(|n| {
                let seconds = f64::from(n) / 60.0;
                assert_eq!(probe.due(at(seconds)), n == 300);
                probe.one(at(seconds), 1000 + (seconds * 1000.0) as u32, 7 + n, 16, false, (n, 120))
            })
            .collect();
        assert_eq!(lines.len(), 1, "{lines:?}");
        for part in ["60.0 fps; game time 1.000 of the wall's; whole ms 0.960 of the timer's; scripts asked 300 times, the last told 120, ", "a wait takes 2.00 of its time; 0 turns"] {
            assert!(lines[0].contains(part), "{lines:?}");
        }
        // Nothing is said of seconds with a pause in them.
        for n in 1..=300u32 {
            assert_eq!(probe.one(at(5.0 + f64::from(n) / 50.0), 6000, 307 + n, 0, n == 9, (300, 120)), None);
        }
    }

    #[test]
    fn the_reads_are_of_the_timer_and_the_pause() {
        for ((at, code), place) in READS.into_iter().zip([TIMER, PAUSED]) {
            let away = i32::from_le_bytes(code[code.len() - 4..].try_into().unwrap());
            assert_eq!((at + code.len()).wrapping_add_signed(away as isize), place);
        }
    }
}
