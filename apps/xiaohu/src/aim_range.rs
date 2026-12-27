//! `XIAOHU_AIM_RANGE` (alias `VICTORY_AIM_RANGE`), off by default, title build 1.0.2.1 only: a weapon aimed
//! over the shoulder does not make the title load and draw a wider world at once.
//!
//! **What the title does.** What it loads and draws is chosen by distances. Each frame it multiplies them
//! by a factor for the camera's zoom (`+0x3E57405` calls `+0x3298360`: 1 at the ordinary view, more for a
//! narrower one), and while the first ten frames of aiming pass it adds a margin of 80 m to what it
//! streams (`+0x3E57433`). So each pull of the trigger asks for much at once, and letting go does it again
//! while the view goes back: long frames where the player looks closest.
//!
//! **What this does.** While a weapon is aimed and the view is not narrower than 35 degrees, and until the
//! zoom is back (0.4 s at most), the factor is 1 and there is no margin. A scope has the title's own. What it
//! costs: people and things far away keep the simpler model they had before the trigger was pulled.
//!
//! `swap` is for measuring: every second pull has the title's own, and `play.log` compares both.
//!
//! The finding is in `CREDITS.md`. Read again in the title here; the code is our own.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const SWITCH: &str = "XIAOHU_AIM_RANGE";
const SWITCH_ALIAS: &str = "VICTORY_AIM_RANGE";

/// `fn(degrees) -> f32`, the factor for a zoom, and the one place that asks for it.
const FACTOR: usize = 0x329_8360;
const ASKS: usize = 0x3E5_7405;
const ASKS_CODE: [u8; 5] = [0xE8, 0x56, 0x0F, 0x44, 0xFF];
/// 1 while a weapon is aimed; the title compares it behind that call.
const AIMS: usize = 0x98D_7819;
/// The frames aimed so far. The margin is for as long as it is under [`MARGIN_FRAMES`].
const AIMED_FRAMES: usize = 0x98D_7840;
const MARGIN_FRAMES: u32 = 10;
/// From the call to the store of the margin: both places above are named in it.
const READS: usize = 0x3E5_740A;
#[rustfmt::skip]
const READS_CODE: [u8; 49] = [
    0x80, 0x3D, 0x08, 0x04, 0xA8, 0x05, 0x01, 0xC5, 0xF8, 0x28, 0xF0, 0x75, 0x26, // cmp [AIMS], 1; vmovaps; jne
    0x8B, 0x05, 0x23, 0x04, 0xA8, 0x05, 0x8D, 0x48, 0x01, // mov eax, [AIMED_FRAMES]; lea ecx, [rax + 1]
    0x89, 0x0D, 0x1A, 0x04, 0xA8, 0x05, 0x83, 0xF8, 0x09, 0x7F, 0x1C, // mov [AIMED_FRAMES], ecx; cmp eax, 9; jg
    0xC5, 0xFA, 0x10, 0x05, 0x11, 0x04, 0xA8, 0x05, 0xC5, 0xFA, 0x11, 0x05, 0xCD, 0x23, 0xE1, 0x02, // the margin
];

/// Narrower is a scope.
const SCOPE_DEGREES: f32 = 35.0;
/// The view is back after about 0.38 s; a camera that never comes back does not hold the range for good.
const BACK_US: u64 = 400_000;
/// How long behind a pull or a release a long frame counts as its own, and what is no frame but a pause.
const WATCHED_US: u64 = 1_000_000;
const PAUSE_US: u64 = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Off,
    On,
    Swap,
}

fn ask(value: &str) -> Ask {
    let value = xiaohu_core::switch::unquoted(value.trim()).trim();
    match xiaohu_core::switch::on_off(value) {
        Some(true) => Ask::On,
        None if value.eq_ignore_ascii_case("swap") => Ask::Swap,
        _ => Ask::Off,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    Aiming,
    /// The view goes back, until this moment at the latest.
    Back(u64),
}

/// The longest frame behind each pull and release, of one kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Tally {
    times: u64,
    sum_us: u64,
    worst_us: u64,
}

impl Tally {
    fn add(&mut self, longest_us: u64) {
        self.times += 1;
        self.sum_us += longest_us;
        self.worst_us = self.worst_us.max(longest_us);
    }

    fn mean_ms(&self) -> f64 {
        self.sum_us as f64 / self.times.max(1) as f64 / 1000.0
    }
}

#[derive(Debug)]
struct Aim {
    swap: bool,
    state: State,
    pulls: u64,
    /// This pull keeps the range.
    keeps: bool,
    last_us: u64,
    /// The pull or release being watched: until when, and its longest frame so far.
    watched: Option<(u64, u64)>,
    /// The title's own, and with the range kept.
    tallies: [Tally; 2],
}

impl Aim {
    const fn new(swap: bool) -> Aim {
        Aim {
            swap,
            state: State::Idle,
            pulls: 0,
            keeps: true,
            last_us: 0,
            watched: None,
            tallies: [Tally { times: 0, sum_us: 0, worst_us: 0 }; 2],
        }
    }

    /// A frame at `now_us` with the title's `factor` for a view of `degrees`: whether the range is kept.
    fn frame(&mut self, aims: u8, degrees: f32, factor: f32, now_us: u64) -> bool {
        self.measure(now_us);
        // (False for a view that is not a number.)
        let shoulder = degrees >= SCOPE_DEGREES;
        let back = aims == 0 && shoulder && factor > 1.0;
        let next = match self.state {
            _ if aims == 1 && shoulder => State::Aiming,
            State::Aiming if back => State::Back(now_us + BACK_US),
            State::Back(until) if back && now_us < until => State::Back(until),
            _ => State::Idle,
        };
        let aimed = self.state == State::Aiming;
        if (next == State::Aiming) != aimed {
            self.close();
            if !aimed {
                self.pulls += 1;
                self.keeps = !self.swap || self.pulls % 2 == 1;
            }
            self.watched = Some((now_us + WATCHED_US, 0));
        }
        self.state = next;
        self.keeps && next != State::Idle
    }

    fn measure(&mut self, now_us: u64) {
        let step = now_us.saturating_sub(std::mem::replace(&mut self.last_us, now_us));
        if let Some((until, longest)) = &mut self.watched {
            if step < PAUSE_US {
                *longest = step.max(*longest);
            }
            if now_us >= *until {
                self.close();
            }
        }
    }

    fn close(&mut self) {
        if let Some((_, longest)) = self.watched.take() {
            self.tallies[usize::from(self.keeps)].add(longest);
        }
    }

    /// A line for the log after each tenth pull.
    fn line(&self) -> String {
        let [title, kept] = &self.tallies;
        let one =
            |t: &Tally| format!("{:.1} ms, worst {:.1} ms, {} times", t.mean_ms(), t.worst_us as f64 / 1000.0, t.times);
        format!(
            "aim range: {} pulls; the longest frame within a second of a pull or release: range kept {}; the title's \
             own {}",
            self.pulls,
            one(kept),
            one(title)
        )
    }
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static AIM: Mutex<Aim> = Mutex::new(Aim::new(false));

extern "system" fn factor(degrees: f32) -> f32 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: put in place for the image mapped there: its own function, and a byte and a counter of its data
    // that only the caller, further down in this frame, reads and writes.
    let (own, aims, aimed_frames) = unsafe {
        let own: extern "system" fn(f32) -> f32 = std::mem::transmute(base + FACTOR);
        (own(degrees), ((base + AIMS) as *const u8).read_volatile(), &*((base + AIMED_FRAMES) as *const AtomicU32))
    };
    let mut aim = AIM.lock().unwrap_or_else(|e| e.into_inner());
    let before = aim.pulls;
    let kept = aim.frame(aims, degrees, own, START.elapsed().as_micros() as u64);
    // (At the pull behind each ten, up to 400.)
    let line = (aim.pulls != before && before != 0 && before % 10 == 0 && before <= 400).then(|| aim.line());
    drop(aim);
    if let Some(line) = line {
        tracing::info!("{line}");
    }
    if !kept {
        return own;
    }
    aimed_frames.store(MARGIN_FRAMES, Ordering::Relaxed);
    own.min(1.0)
}

/// Puts it in place when asked for and the image (BLAKE3 `blake3_hex` at `base`) is the retail build.
///
/// # Safety
/// `base` is the mapped title image, never unmapped; no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    let Ok(value) = std::env::var(SWITCH).or_else(|_| std::env::var(SWITCH_ALIAS)) else { return };
    let asked = ask(&value);
    if asked == Ask::Off {
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        tracing::info!("aim range: not for this build (1.0.2.1 only), nothing changed");
        return;
    }
    // SAFETY: the retail image, by its hash.
    let reads = unsafe { std::slice::from_raw_parts((base + READS) as *const u8, READS_CODE.len()) };
    if reads != READS_CODE {
        tracing::warn!("aim range: title+{READS:#x} is not the code expected, nothing changed");
        return;
    }
    *AIM.lock().unwrap_or_else(|e| e.into_inner()) = Aim::new(asked == Ask::Swap);
    BASE.store(base, Ordering::Release);
    // SAFETY: a direct call whose bytes are compared; `factor` has the signature of what it stands in for.
    match unsafe { xiaohu_loader::call_site(base + ASKS, &ASKS_CODE, factor as *const () as usize) } {
        Ok(()) => tracing::info!(
            "aim range: a weapon aimed over the shoulder keeps the world's range{}",
            if asked == Ask::Swap { ", every second pull has the title's own" } else { "" }
        ),
        Err(e) => tracing::warn!("aim range: left as the title has it: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_takes_its_words() {
        for (value, want) in
            [("", Ask::Off), ("0", Ask::Off), ("what", Ask::Off), (" 1 ", Ask::On), ("Swap", Ask::Swap)]
        {
            assert_eq!(ask(value), want, "{value:?}");
        }
    }

    #[test]
    fn the_code_compared_names_the_places() {
        let named = |at: usize, end: usize| {
            let i = at - READS;
            end + i32::from_le_bytes(READS_CODE[i..i + 4].try_into().unwrap()) as usize
        };
        assert_eq!(ASKS + 5, READS);
        assert_eq!(READS.wrapping_add_signed(i32::from_le_bytes(ASKS_CODE[1..].try_into().unwrap()) as isize), FACTOR);
        assert_eq!(named(READS + 2, READS + 7), AIMS);
        assert_eq!(named(READS + 15, READS + 19), AIMED_FRAMES);
        assert_eq!(named(READS + 24, READS + 28), AIMED_FRAMES);
        assert_eq!(u32::from(READS_CODE[30]) + 1, MARGIN_FRAMES);
    }

    #[test]
    fn the_range_is_kept_from_the_pull_until_the_view_is_back() {
        let mut aim = Aim::new(false);
        assert!(!aim.frame(0, 46.0, 1.0, 0));
        assert!(aim.frame(1, 45.0, 1.02, 10_000));
        assert!(aim.frame(1, 35.05, 1.31, 200_000));
        assert!(aim.frame(0, 35.05, 1.31, 210_000));
        assert!(aim.frame(0, 40.1, 1.13, 400_000));
        assert!(!aim.frame(0, 46.0, 1.0, 590_000), "the view is back");
        assert!(!aim.frame(0, 35.05, 1.31, 600_000), "another camera's zoom");
        assert!(aim.frame(1, 35.05, 1.31, 700_000));
        assert!(aim.frame(0, 35.05, 1.31, 710_000));
        assert!(!aim.frame(0, 35.05, 1.31, 710_000 + BACK_US), "not for good");
        assert!(!aim.frame(0, 35.05, 1.31, 720_000 + BACK_US));
        assert_eq!(aim.pulls, 2);
    }

    #[test]
    fn a_scope_and_other_values_have_the_titles_own() {
        for (aims, degrees) in [(1, 34.9), (1, 12.0), (1, f32::NAN), (2, 40.0), (0, 40.0)] {
            assert!(!Aim::new(false).frame(aims, degrees, 1.3, 1), "{aims} {degrees}");
        }
        // Into the scope and out again.
        let mut aim = Aim::new(false);
        assert!(aim.frame(1, 40.0, 1.2, 1));
        assert!(!aim.frame(1, 20.0, 2.4, 2));
        assert!(!aim.frame(0, 20.0, 2.4, 3));
    }

    #[test]
    fn swap_leaves_every_second_pull_alone_and_compares() {
        let mut aim = Aim::new(true);
        let (mut now, mut kept) = (0, Vec::new());
        for pull in 0..4u64 {
            // A long frame behind each pull: 30 ms with the range kept, 50 ms without.
            let frames = [
                (0, 1.0, 10_000),
                (1, 1.1, 10_000),
                (1, 1.3, 30_000 + 20_000 * (pull % 2)),
                (0, 1.0, 10_000),
                (0, 1.0, 2_000_000),
            ];
            for (aims, factor, step) in frames {
                now += step;
                let keeps = aim.frame(aims, 40.0, factor, now);
                if aims == 1 {
                    kept.push(keeps);
                }
            }
        }
        assert_eq!(kept, [true, true, false, false, true, true, false, false]);
        let [title, range_kept] = aim.tallies;
        assert_eq!((title.times, title.worst_us), (4, 50_000));
        assert_eq!((range_kept.times, range_kept.worst_us), (4, 30_000));
        assert!(aim.line().contains("4 pulls"));
    }
}
