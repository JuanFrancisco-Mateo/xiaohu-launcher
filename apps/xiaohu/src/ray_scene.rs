//! `XIAOHU_RAY_SCENE_REST` (alias `VICTORY_RAY_SCENE_REST`), on by default, title build 1.0.2.1 only: with ray
//! tracing off the title does not prepare its scene for rays.
//!
//! **What the title does.** On the console rays are always there. In every frame one recording thread goes
//! through the scene and brings up to date what the rays would hit (`+0x93CD9C` calls `+0x16EF290`, render phase
//! 78): instances, materials, poses, structures. With ray tracing off here every ray misses before it reads any
//! of it, and the layer builds no structure. The work is done all the same: about 3.9 ms of a recording thread
//! in a frame of the city, measured here with ray tracing on.
//!
//! **What this does.** The same function has a short form, for its menus, which leaves the list of instances
//! empty (its argument is 0, `+0x16EF2FD`). It takes that one in every frame while ray tracing is off. As
//! nothing goes to the queue beside then, the title is told that it is not in use for this either (`+0x325EDD8`).
//!
//! **With rays on** (or `XIAOHU_BVH_MISS=0`, where rays read the title's own structures) nothing is put in place
//! unless the switch is set. Ray tracing cannot come on in a run (the menu's row holds for the next start), and both
//! calls ask again in every frame.
//!
//! `swap` is for measuring: the short form and the title's own by turns of 600 frames, and `play.log` compares
//! what the work and the frames took. `XIAOHU_AT` can change the form too, with the switch on (`ray_scene=0|1`).
//!
//! The finding is in `CREDITS.md`. Read again in the title here; the code is our own.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

use xiaohu_core::few_cores::live;

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const SWITCH: &str = "XIAOHU_RAY_SCENE_REST";
const SWITCH_ALIAS: &str = "VICTORY_RAY_SCENE_REST";

/// `fn(in full)`: brings the scene for the rays up to date.
const PREPARES: usize = 0x16E_F290;
const PREPARES_CALL: usize = 0x93_CD9C;
const PREPARES_CALL_CODE: [u8; 5] = [0xE8, 0xEF, 0x24, 0xDB, 0x00];
/// `fn() -> bool`: whether that goes to a queue of its own. Asked once a frame, before the work.
const OWN_QUEUE: usize = 0x1F9_1A00;
const OWN_QUEUE_CALL: usize = 0x325_EDD8;
const OWN_QUEUE_CALL_CODE: [u8; 5] = [0xE8, 0x23, 0x2C, 0xD3, 0xFE];

#[rustfmt::skip]
const SITES: [(usize, &[u8]); 6] = [
    (0x93_CD9A, &[0x89, 0xD9]), // mov ecx, ebx
    (PREPARES_CALL, &PREPARES_CALL_CODE),
    (0x16E_F2FD, &[0x84, 0xC9, 0x0F, 0x84, 0xCF, 0x28, 0x00, 0x00]), // test cl, cl; je to the short form
    (OWN_QUEUE, &[0xB9, 0x40, 0x00, 0x00, 0x00, 0xE9]), // mov ecx, 40h; jmp to the question
    (OWN_QUEUE_CALL, &OWN_QUEUE_CALL_CODE),
    (0x325_EDE1, &[0x88, 0x05]), // mov [its answer], al
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Off,
    On,
    Swap,
}

fn ask(value: &str) -> Ask {
    let value = xiaohu_core::switch::unquoted(value.trim()).trim();
    match xiaohu_core::switch::on_off(value) {
        _ if value.is_empty() => Ask::On,
        Some(true) => Ask::On,
        None if value.eq_ignore_ascii_case("swap") => Ask::Swap,
        _ => Ask::Off,
    }
}

/// How many frames in a row have the same form with `swap`, and how many at the start of those do not count.
const TURN: u64 = 600;
const SETTLES: u64 = 60;
/// Longer is no frame but a menu or a loading screen.
const NO_FRAME_US: u64 = 250_000;

/// What the work and the frames of one form took.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Tally {
    frames: u64,
    work_us: u64,
    frame_us: u64,
    longest_us: u64,
}

impl Tally {
    fn line(&self) -> String {
        let frames = self.frames.max(1) as f64;
        format!(
            "{} frames of {:.2} ms (longest {:.1}), {:.2} ms of a recording thread in each",
            self.frames,
            self.frame_us as f64 / frames / 1000.0,
            self.longest_us as f64 / 1000.0,
            self.work_us as f64 / frames / 1000.0
        )
    }
}

/// Frames in full only: what the title does in its menus is its own either way.
#[derive(Debug, Default)]
struct Turns {
    seen: u64,
    last_us: u64,
    /// The title's own form, and the short one.
    tallies: [Tally; 2],
}

impl Turns {
    /// Whether the frame to come rests, with `swap`.
    fn rests(&self) -> bool {
        self.seen / TURN % 2 == 1
    }

    /// A frame's work began at `began_us` and took `work_us`, in the short form if `rested`. A line for the
    /// log at the end of each second turn.
    fn add(&mut self, rested: bool, began_us: u64, work_us: u64) -> Option<String> {
        let place = self.seen % TURN;
        self.seen += 1;
        let frame_us = began_us.saturating_sub(std::mem::replace(&mut self.last_us, began_us));
        if place >= SETTLES && frame_us < NO_FRAME_US {
            let tally = &mut self.tallies[usize::from(rested)];
            tally.frames += 1;
            tally.work_us += work_us;
            tally.frame_us += frame_us;
            tally.longest_us = tally.longest_us.max(frame_us);
        }
        (self.seen % (2 * TURN) == 0).then(|| {
            let [own, short] = &self.tallies;
            format!("ray scene: at rest {}; the title's own {}", short.line(), own.line())
        })
    }
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static SWAPS: AtomicBool = AtomicBool::new(false);
/// What was said for the frame under way.
static RESTS: AtomicBool = AtomicBool::new(false);
static TURNS: Mutex<Turns> = Mutex::new(Turns { seen: 0, last_us: 0, tallies: [Tally { frames: 0, work_us: 0, frame_us: 0, longest_us: 0 }; 2] });

/// Whether every ray misses before it reads anything of the scene.
fn no_ray_reads_it() -> bool {
    !xiaohu_shader::emit::hw_rt() && xiaohu_shader::emit::bvh_miss()
}

extern "system" fn own_queue() -> u8 {
    let swaps = SWAPS.load(Ordering::Relaxed);
    let unread = no_ray_reads_it();
    let rests = unread
        && live::RAY_SCENE.works()
        && (!swaps || TURNS.lock().unwrap_or_else(|e| e.into_inner()).rests());
    RESTS.store(rests, Ordering::Release);
    // (Where the form changes in a run, in neither: a frame at the border must not wait for a queue that got nothing.)
    if rests || unread && (swaps || live::RAY_SCENE.turns()) {
        return 0;
    }
    // SAFETY: the function this stands in for; it takes nothing.
    unsafe { std::mem::transmute::<usize, extern "system" fn() -> u8>(BASE.load(Ordering::Acquire) + OWN_QUEUE)() }
}

extern "system" fn prepares(in_full: u8) {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    let rests = RESTS.load(Ordering::Acquire);
    // SAFETY: the function this stands in for, with one of the two arguments the title gives it.
    let title = |in_full: u8| unsafe {
        std::mem::transmute::<usize, extern "system" fn(u8)>(BASE.load(Ordering::Acquire) + PREPARES)(in_full);
    };
    if in_full == 0 || !SWAPS.load(Ordering::Relaxed) {
        title(if rests { 0 } else { in_full });
        return;
    }
    let began = START.elapsed();
    title(u8::from(!rests));
    let work = START.elapsed() - began;
    let line = TURNS.lock().unwrap_or_else(|e| e.into_inner()).add(
        rests,
        began.as_micros() as u64,
        work.as_micros() as u64,
    );
    if let Some(line) = line {
        tracing::info!("{line}");
    }
}

/// Puts it in place when asked for and the image (BLAKE3 `blake3_hex` at `base`) is the retail build.
///
/// # Safety
/// `base` is the mapped title image, never unmapped; no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    let value = std::env::var(SWITCH).or_else(|_| std::env::var(SWITCH_ALIAS)).unwrap_or_default();
    let asked = ask(&value);
    if asked == Ask::Off {
        return;
    }
    if value.trim().is_empty() && !no_ray_reads_it() {
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        tracing::info!("ray scene: not for this build (1.0.2.1 only), nothing changed");
        return;
    }
    let other = SITES.iter().find(|(at, code)| {
        // SAFETY: inside the retail image, by its hash.
        unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) != *code }
    });
    if let Some((at, _)) = other {
        tracing::warn!("ray scene: title+{at:#x} is not the code expected, nothing changed");
        return;
    }
    BASE.store(base, Ordering::Release);
    SWAPS.store(asked == Ask::Swap, Ordering::Relaxed);
    // SAFETY: two direct calls, just compared, of functions with the signatures of ours. The first alone only
    // says what the second goes by; without the second the title's own answer has to come back.
    let placed = unsafe {
        xiaohu_loader::call_site(base + PREPARES_CALL, &PREPARES_CALL_CODE, prepares as *const () as usize).and_then(
            |()| xiaohu_loader::call_site(base + OWN_QUEUE_CALL, &OWN_QUEUE_CALL_CODE, own_queue as *const () as usize),
        )
    };
    match placed {
        // (Without the second call `RESTS` stays false, and the first gives the title's argument on.)
        Err(e) => tracing::warn!("ray scene: left as the title has it: {e}"),
        Ok(()) => {
            live::RAY_SCENE.set_up();
            tracing::info!(
                "ray scene: while ray tracing is off the title does not prepare its scene for rays{}",
                if asked == Ask::Swap { ", by turns of 600 frames" } else { "" }
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_takes_its_words() {
        for (value, want) in [
            ("", Ask::On),
            (" ", Ask::On),
            ("0", Ask::Off),
            ("off", Ask::Off),
            ("what", Ask::Off),
            ("\"1\"", Ask::On),
            (" SWAP ", Ask::Swap),
        ] {
            assert_eq!(ask(value), want, "{value:?}");
        }
    }

    #[test]
    fn the_calls_are_of_the_functions_named() {
        let to = |at: usize, call: [u8; 5]| {
            (at + 5).wrapping_add_signed(i32::from_le_bytes(call[1..].try_into().unwrap()) as isize)
        };
        assert_eq!(to(PREPARES_CALL, PREPARES_CALL_CODE), PREPARES);
        assert_eq!(to(OWN_QUEUE_CALL, OWN_QUEUE_CALL_CODE), OWN_QUEUE);
        assert_eq!(SITES[0].0 + SITES[0].1.len(), PREPARES_CALL);
        assert_eq!(SITES[5].0, OWN_QUEUE_CALL + 9, "behind the call: add rsp, 20h; mov");
    }

    #[test]
    fn both_forms_are_compared_by_turns() {
        let mut turns = Turns::default();
        let mut now = 5_000_000;
        let mut lines = Vec::new();
        for n in 0..4 * TURN {
            let rests = turns.rests();
            assert_eq!(rests, n / TURN % 2 == 1);
            // The frame before the one at `now` was as long as its own form has it, and one was a menu.
            now += if n == 700 { 9_000_000 } else if rests { 16_000 } else { 17_000 };
            lines.extend(turns.add(rests, now, if rests { 100 } else { 4_000 }));
        }
        let [own, short] = turns.tallies;
        assert_eq!((own.frames, short.frames), (2 * (TURN - SETTLES), 2 * (TURN - SETTLES) - 1));
        assert_eq!((own.longest_us, short.longest_us), (17_000, 16_000));
        assert_eq!(lines.len(), 2);
        assert!(lines[1].contains("at rest 1079 frames of 16.00 ms (longest 16.0), 0.10 ms"), "{}", lines[1]);
        assert!(lines[1].contains("the title's own 1080 frames of 17.00 ms (longest 17.0), 4.00 ms"), "{}", lines[1]);
    }

    /// Both calls as the title makes them, without a title: which argument and which answer come through.
    #[test]
    fn the_title_gets_its_own_form_back_with_rays() {
        static GOT: Mutex<Vec<u8>> = Mutex::new(Vec::new());
        extern "system" fn title(in_full: u8) {
            GOT.lock().unwrap().push(in_full);
        }
        BASE.store((title as *const () as usize).wrapping_sub(PREPARES), Ordering::Release);
        for (rests, in_full) in [(false, 1), (false, 0), (true, 1), (true, 0)] {
            RESTS.store(rests, Ordering::Release);
            prepares(in_full);
        }
        assert_eq!(*GOT.lock().unwrap(), [1, 0, 0, 0]);
    }
}
