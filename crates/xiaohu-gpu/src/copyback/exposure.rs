//! A line for a player's log about a world that stays white (or black): the title's exposure
//! has stood at one end of what the title allows.
//!
//! The title's processor reads the exposure of the frame before ([`super::mapped`]), so the four
//! numbers are in memory already: the factor, its logarithm (EV), and the EV the exposure is on
//! its way to, which the title holds between two limits of its own. In a scene that lives the
//! last changes with every frame; to the bit the same for seconds means it lies on a limit: right
//! in the dark and in menus, wrong by day. Nothing is changed here, and nothing is asked of the
//! card.

use std::sync::Mutex;

/// The goal has to be the same for this long, over this many readings at least.
const STANDS_US: u64 = 10_000_000;
const STANDS_READS: u32 = 120;
/// Lines of a run, at most (each stand is two: that it stands, and for how long it did).
const MOST: u32 = 16;

#[derive(Debug, Default)]
struct Watch {
    /// The goal of the reading before, as bits, since when, and in how many readings.
    goal: Option<(u32, u64, u32)>,
    /// Whether this stand was said.
    said: bool,
    /// The last goal ahead of this one.
    before: Option<f32>,
    /// Numbers that are none were said.
    broken: bool,
    lines: u32,
}

/// The adapted EV and its goal, of an exposure target's texel. `None`: some other small target, or
/// a frame in which the title set the exposure anew and named no goal.
fn exposure_of(texel: [f32; 4]) -> Option<(f32, f32)> {
    let [factor, ev, goal, _] = texel;
    let same = factor > 0.0 && ev.abs() < 64.0 && (ev.exp2() / factor - 1.0).abs() < 1e-3;
    (same && goal != 0.0 && goal.abs() < 64.0).then_some((ev, goal))
}

impl Watch {
    /// The text of a line that is due.
    fn read(&mut self, texel: [f32; 4], now_us: u64) -> Option<String> {
        if self.lines >= MOST {
            return None;
        }
        if texel[..3].iter().any(|v| !v.is_finite()) {
            if self.broken {
                return None;
            }
            self.broken = true;
            self.lines += 1;
            return Some(format!("holds {:?}: no exposure (said once)", &texel[..3]));
        }
        let (ev, goal) = exposure_of(texel)?;
        if let Some((bits, since, reads)) = &mut self.goal
            && *bits == goal.to_bits()
        {
            *reads = reads.saturating_add(1);
            if self.said || *reads < STANDS_READS || now_us.saturating_sub(*since) < STANDS_US {
                return None;
            }
            self.said = true;
            self.lines += 1;
            let before = self.before.map_or("not known".to_owned(), |b| format!("{b:.2}"));
            return Some(format!(
                "has aimed at exactly {goal:.2} EV for {} s, so at a limit (now {ev:.2} EV; the goal before: {before}). \
                 Usual in the dark and in menus; with a white world by day it is the fault",
                STANDS_US / 1_000_000
            ));
        }
        let (bits, since, _) = self.goal.replace((goal.to_bits(), now_us, 1))?;
        self.before = Some(f32::from_bits(bits));
        if !std::mem::take(&mut self.said) {
            return None;
        }
        self.lines += 1;
        Some(format!(
            "moves again, to {goal:.2} EV, after {:.0} s at {:.2}",
            now_us.saturating_sub(since) as f64 / 1e6,
            f32::from_bits(bits)
        ))
    }
}

static WATCH: Mutex<Watch> =
    Mutex::new(Watch { goal: None, said: false, before: None, broken: false, lines: 0 });

/// The title maps the texture `resource`, answered with its readback buffer.
pub(super) fn mapped(resource: usize) {
    let Some(at) = super::buffers::one_float4(resource) else { return };
    // SAFETY: the buffer is mapped for the texture's life, the title is about to read it itself,
    // and its one row holds these 16 bytes. A copy of the card's may land meanwhile: numbers of
    // two frames then, each whole.
    let texel = unsafe { (at as *const [f32; 4]).read_volatile() };
    let line = {
        let Ok(mut watch) = WATCH.try_lock() else { return };
        watch.read(texel, crate::host::now_us())
    };
    if let Some(line) = line {
        tracing::info!(frame = crate::frame::current(), "the title's exposure {line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texel(ev: f32, goal: f32) -> [f32; 4] {
        [ev.exp2(), ev, goal, 0.0]
    }

    /// The numbers of a day in the city, as measured, and of targets that are no exposure.
    #[test]
    fn only_an_exposure_is_taken_for_one() {
        assert_eq!(exposure_of([6.9267e-4, -10.49554, -10.5, 0.0]), Some((-10.49554, -10.5)));
        assert_eq!(exposure_of([6.9267e-4, -10.49554, 0.0, 0.0]), None, "set anew: no goal");
        assert_eq!(exposure_of([193.697, 364.602, 517.649, 0.0]), None, "the meter's numbers");
        assert_eq!(exposure_of([0.0; 4]), None, "no copy has landed yet");
    }

    #[test]
    fn a_goal_that_stands_is_said_once_and_its_end_too() {
        let mut watch = Watch::default();
        let frame = 20_000u64;
        // A living scene says nothing.
        for n in 0..2_000u64 {
            let goal = -10.5 + (n % 7) as f32 * 0.01;
            assert_eq!(watch.read(texel(-10.5, goal), n * frame), None);
        }
        let from = 2_000 * frame;
        let mut said = Vec::new();
        for n in 0..3_000u64 {
            said.extend(watch.read(texel(-6.0, -5.5), from + n * frame));
        }
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("exactly -5.50 EV for 10 s"), "{said:?}");
        assert!(said[0].contains("now -6.00 EV"), "{said:?}");
        let end = watch.read(texel(-6.0, -10.0), from + 3_000 * frame).expect("its end");
        assert!(end.contains("to -10.00 EV, after 60 s at -5.50"), "{end}");
        // A stand too short, or of too few readings, is none.
        let from = from + 3_001 * frame;
        for n in 0..100u64 {
            assert_eq!(watch.read(texel(-6.0, -5.5), from + n * frame), None);
        }
        assert_eq!(watch.read(texel(-6.0, -5.4), from + 200 * frame), None);
        assert_eq!(watch.read(texel(-6.0, -5.4), from + STANDS_US * 5), None, "two readings");
    }

    #[test]
    fn numbers_that_are_none_are_said_once_and_the_lines_have_an_end() {
        let mut watch = Watch::default();
        assert!(watch.read([f32::NAN, -10.0, -10.0, 0.0], 1).is_some());
        assert!(watch.read([1.0, f32::INFINITY, -10.0, 0.0], 2).is_none());
        let mut now = 0;
        let mut lines = 0;
        for stand in 0..200u64 {
            for _ in 0..STANDS_READS + 1 {
                now += STANDS_US / 100;
                lines += u32::from(watch.read(texel(-6.0, -5.0 - (stand % 2) as f32), now).is_some());
            }
        }
        assert_eq!(lines, MOST - 1);
    }
}
