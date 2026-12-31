//! Sharper textures than the engine would load (F1's "Sharper textures"), where the console left some out for the sake of its disk and memory.
//!
//! Which levels of a texture the engine loads goes by how large the thing is in the picture *as it is drawn*. Under an upscaler that is smaller than
//! the screen, while the samplers read finer levels for it (the bias the upscaler sets, `mip_bias` in [`xiaohu_native_game::mips::Mips`]): those are not
//! there then. The engine has a scale for just that (`exp2(-bias)`, `scales[2]`), but every quality of its texture streaming turns it off, and it
//! takes 1 in its place ([`SCALE`]). That 1 becomes a number of ours: how much larger the screen is than what is drawn, at most one level's worth.
//!
//! And from 28 m/s on (about 100 km/h), in a car or on a motorbike, it holds back every texture that would get finer (+0x4FCAB50). By how much, goes by how
//! important the thing is to it (+0xC8 of the thing, 0 to 8; no size). Only what stands in the middle of the picture has 7 and more, up to a fifth of the
//! camera's angle to each side (+0x4E7D1B0): that gets the second finest level at the most, or the third while the camera looks aside. All else gets none,
//! and one that has some and wants more falls back to what came with it. So what stands beside the road is at its coarsest just when it is near.
//! The comparison for that ([`SPEED`]) reads a number of ours, too: the engine's own, or one nobody reaches.
//! (What else goes by that speed, the order things are loaded in among it, reads the engine's as before.)
//!
//! `XIAOHU_NATIVE_FINER_AT_SPEED=1` (off by itself) lifts only that rule, and only while there is room and reads come in time ([`Lift`]).
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// `vmovss xmm0, [1.0]` in what the engine does once a frame for its scales, the only place that takes this 1 for the textures.
const SCALE: usize = 0xB1_8F8C;
const CODE: [u8; 8] = [0xc5, 0xfa, 0x10, 0x05, 0x44, 0xdf, 0x4a, 0x05];
/// `vucomiss xmm0, [the speed]` in the function that holds back a texture which would get finer.
const SPEED: usize = 0x4FC_AB68;
const SPEED_CODE: [u8; 8] = [0xc5, 0xf8, 0x2e, 0x05, 0xc0, 0xcc, 0x90, 0x04];
/// The engine's own number for it, in metres a second, which it writes at its start.
const ITS_SPEED: usize = 0x98D_7830;
const _: () = assert!(SPEED + 8 + 0x490_ccc0 == ITS_SPEED);
const NOBODY_S: f32 = 1.0e9;
/// How fast the player goes, and whether that is in a car or on a motorbike: what the engine compares there, and writes once a frame.
const GOES: usize = 0x98D_7810;
const ON_THE_ROAD: usize = 0x98D_781D;
/// One level finer has twice the texels in each direction. (More would ask four times and more of the memory of cards that draw little for want of it.)
const MOST: f32 = 2.0;

/// `XIAOHU_NATIVE_FINER_GLIDE=1` (off by default): glide sharper-texture streaming allowance smoothly
/// (`0.25 mip/s`), shed immediately under VRAM pressure with escalating calm backoff (`8s -> 60s -> 300s`),
/// require `>= 1 GiB` free VRAM headroom before ramping back up, and never latch a cap while off.
const GLIDE_SWITCH: &str = "XIAOHU_NATIVE_FINER_GLIDE";
const GLIDE_PACE: f32 = 0.25;
const GLIDE_AWAY: Duration = Duration::from_secs(2);
const CALM_BACKOFF: [Duration; 3] = [Duration::from_secs(8), Duration::from_secs(60), Duration::from_secs(300)];
const RAMP_HEADROOM: u64 = 1 << 30;
const CAP_STEP: f32 = 0.5;
const MIN_BOOST: f32 = 0.25;

fn glide_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on(GLIDE_SWITCH);
        if on {
            tracing::info!("the engine: sharper-texture allowance glides with VRAM backoff and headroom gating ({GLIDE_SWITCH}=1)");
        }
        on
    })
}

static TIGHT_HELD: AtomicBool = AtomicBool::new(false);
static GLIDE: Mutex<Glide> = Mutex::new(Glide::new());

/// Whether VRAM pressure is currently holding back texture upgrades through the calm backoff window.
#[allow(dead_code)]
pub(super) fn tight_held() -> bool {
    glide_on() && TIGHT_HELD.load(Relaxed)
}

fn thrift(dedicated: u64, short: bool) -> f32 {
    if short || (dedicated != 0 && dedicated < 7 << 30) {
        1.0
    } else if dedicated != 0 && dedicated < 10 << 30 {
        0.5
    } else {
        0.0
    }
}

#[derive(Default)]
struct Glide {
    last: Option<(f32, Instant)>,
    tight: Option<Instant>,
    episodes: u32,
    cap: Option<f32>,
    requested: Option<(f32, f32, Option<u32>)>,
}

impl Glide {
    const fn new() -> Self {
        Self { last: None, tight: None, episodes: 0, cap: None, requested: None }
    }

    fn calm_duration(&self) -> Duration {
        CALM_BACKOFF[(self.episodes.saturating_sub(1) as usize).min(CALM_BACKOFF.len() - 1)]
    }

    fn record_thrift(&mut self, now: Instant, target: f32) {
        if target <= 0.0 {
            return;
        }
        if self.tight.is_none() {
            self.episodes = self.episodes.saturating_add(1);
            let current = self.last.map_or(target, |(was, _)| was);
            let ceiling = self.cap.unwrap_or_else(|| target.clamp(0.0, 2.0));
            let basis = if current > 0.0 { ceiling.min(current) } else { ceiling };
            let next = basis - CAP_STEP;
            self.cap = Some(if next < MIN_BOOST { 0.0 } else { next });
        }
        self.tight = Some(now);
    }

    /// Works in mip levels (`log2(scale)`). Sheds boost immediately on pressure, lowers recovery cap
    /// with escalating calm backoff (`8s -> 60s -> 300s`), and waits for `RAMP_HEADROOM` before ramping back.
    fn step(&mut self, now: Instant, target: f32, saved: f32, headroom: Option<u64>) -> f32 {
        if saved == 1.0 {
            self.record_thrift(now, target);
        }
        let recovering = self.tight.is_some();
        let has_headroom = headroom.map_or(self.episodes == 0, |free| free >= RAMP_HEADROOM);
        let calm = self.calm_duration();
        let level = if self.tight.is_some_and(|at| now.saturating_duration_since(at) < calm || !has_headroom) {
            0.0
        } else {
            self.tight = None;
            let cap = self.cap.unwrap_or(2.0);
            let to = (target * (1.0 - saved)).min(cap);
            match self.last {
                Some((was, at)) if now.saturating_duration_since(at) < GLIDE_AWAY => {
                    let desired = if to > was && !has_headroom { was } else { to };
                    let limit = GLIDE_PACE * now.saturating_duration_since(at).as_secs_f32();
                    (was + (desired - was).clamp(-limit, limit)).min(2.0 * (1.0 - saved)).min(cap)
                }
                _ if recovering || saved > 0.0 || !has_headroom => 0.0,
                _ => to,
            }
        };
        self.last = Some((level, now));
        level
    }

    /// Reports the held saving whenever target, held saving, or cap changed so jitter at the threshold
    /// does not flap logs or allowance.
    fn changed(&mut self, target: f32, saved: f32, cap_bits: Option<u32>) -> Option<f32> {
        let saved = if self.tight.is_some() { 1.0 } else { saved };
        (self.requested.replace((target, saved, cap_bits)) != Some((target, saved, cap_bits))).then_some(saved)
    }
}

static WANTED: AtomicBool = AtomicBool::new(false);
/// The number in the 1's place, the one in the speed's, and the engine's speed, as addresses (0: the code is another).
static OURS: AtomicUsize = AtomicUsize::new(0);
static FROM: AtomicUsize = AtomicUsize::new(0);
static ITS: AtomicUsize = AtomicUsize::new(0);
/// The rule for speed is lifted just now ("Sharper textures", or [`at_speed`] while there is room).
static LIFTED: AtomicBool = AtomicBool::new(false);

/// For [`super::at_speed`], which stands in the place of the function with that rule.
pub(super) fn lifts() -> bool {
    LIFTED.load(Relaxed)
}

/// From the next frame on.
pub fn want(on: bool) {
    let was = WANTED.swap(on, Relaxed);
    if on && !was {
        let mut glide = GLIDE.lock().unwrap_or_else(PoisonError::into_inner);
        glide.cap = None;
        glide.episodes = 0;
        glide.tight = None;
        TIGHT_HELD.store(false, Relaxed);
    }
}

/// The number for so large a part of the screen's width that is drawn.
fn scale(on: bool, part: f32) -> f32 {
    if on && part > 0.0 { (1.0 / part).clamp(1.0, MOST) } else { 1.0 }
}

/// `XIAOHU_NATIVE_FINER_AT_SPEED=1`.
fn at_speed() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on("XIAOHU_NATIVE_FINER_AT_SPEED");
        if on {
            tracing::info!("the engine: textures are not held back at speed while there is room and reads come in time (XIAOHU_NATIVE_FINER_AT_SPEED=1)");
        }
        on
    })
}

/// Whether textures may get finer at speed as they do below it: while the card, the engine's own budget for them and the threads that read have room for more.
#[derive(Debug, Default)]
pub(crate) struct Lift {
    pub(crate) on: bool,
    /// Not before (in seconds since the first frame).
    again: f64,
}

impl Lift {
    /// Of each: what it takes to begin, and to go on.
    const CARD: [i64; 2] = [768 << 20, 384 << 20];
    const BUDGET: [u64; 2] = [192 << 20, 64 << 20];
    const WAITS: [Duration; 2] = [Duration::from_millis(150), Duration::from_millis(400)];
    /// Seconds without, once there was no room.
    const REST: f64 = 10.0;

    /// `card`, `budget`: bytes left (nothing: nobody knows, or it is a small card); `waits`: how long the read has waited that waits the longest.
    fn step(&mut self, now: f64, card: Option<i64>, budget: Option<u64>, waits: Duration) {
        let n = usize::from(self.on);
        let fits = card.is_some_and(|left| left >= Self::CARD[n]) && budget.is_some_and(|left| left >= Self::BUDGET[n]) && waits <= Self::WAITS[n];
        if self.on && !fits {
            self.again = now + Self::REST;
        }
        self.on = fits && now >= self.again;
    }

    /// Looks at how much room there is now.
    pub(crate) fn look(&mut self, now: f64) {
        // (On a small card the budgets themselves follow the room there is.)
        let card = if crate::system::budgets_follow() { None } else { crate::render::large_card_left() };
        let card = card.filter(|&(_, spare)| spare).map(|(left, _)| left);
        self.step(now, card, crate::system::textures_left(), crate::system::reads_wait());
    }
}

/// How long the player went so fast that the engine's rule held, for the log: a report of late textures does not say how fast that was. (A pause in the menu
/// at that speed counts, too.)
#[derive(Debug, Default, PartialEq)]
struct Drive {
    seconds: f64,
    /// Of these, those in which nobody had lifted the rule.
    held: f64,
    most: f32,
    slower: f64,
}

impl Drive {
    /// So long below that speed, and it is over. The log hears of a long one meanwhile, too.
    const OVER: f64 = 5.0;
    const LONG: f64 = 60.0;

    /// A frame of `secs`, `fast` enough for the rule or not. What is over with it, if that was a second or more.
    fn frame(&mut self, secs: f64, goes: f32, fast: bool, held: bool) -> Option<Drive> {
        if fast {
            self.seconds += secs;
            self.held += if held { secs } else { 0.0 };
            self.most = self.most.max(goes);
            self.slower = 0.0;
        } else {
            self.slower += secs;
        }
        let over = self.slower >= Self::OVER || self.seconds >= Self::LONG;
        if over { Some(std::mem::take(self)).filter(|drive| drive.seconds >= 1.0) } else { None }
    }
}

/// What is kept from frame to frame.
struct Road {
    began: Instant,
    last: f64,
    looked: f64,
    lift: Lift,
    drive: Drive,
}

static ROAD: Mutex<Option<Road>> = Mutex::new(None);

/// A frame: whether textures may get finer at speed. `on`: "Sharper textures" has lifted the rule already.
fn road(on: bool, goes: f32, on_the_road: bool, limit: f32) -> bool {
    /// Seconds between two looks at how much room there is, and the longest a frame counts for (the game may have been put aside).
    const LOOK: f64 = 0.25;
    const FRAME: f64 = 0.5;
    let mut road = ROAD.lock().unwrap_or_else(PoisonError::into_inner);
    let road = road.get_or_insert_with(|| Road { began: Instant::now(), last: 0.0, looked: 0.0, lift: Lift::default(), drive: Drive::default() });
    let now = road.began.elapsed().as_secs_f64();
    let secs = (now - road.last).min(FRAME);
    road.last = now;
    if at_speed() && now - road.looked >= LOOK {
        road.looked = now;
        road.lift.look(now);
    }
    let lifted = on || road.lift.on;
    if let Some(drive) = road.drive.frame(secs, goes, on_the_road && goes >= limit, !lifted) {
        tracing::info!(
            "the engine: {:.0} s in a car or on a motorbike at {limit:.0} m/s and more, {:.0} at the most; for {:.0} s of them it held textures back",
            drive.seconds,
            drive.most,
            drive.held
        );
    }
    lifted
}

/// Once a frame, on the thread that looks after the engine's settings.
pub(crate) fn frame() {
    let on = WANTED.load(Relaxed);
    let [ours, from, its] = [&OURS, &FROM, &ITS].map(|a| a.load(Acquire));
    if ours == 0 || from == 0 || its == 0 {
        return;
    }
    // SAFETY: two more of the engine's numbers, before that one: four bytes at a multiple of four, and one byte. They are there as long as the program is.
    let (goes, on_the_road) = unsafe { (&*((its - (ITS_SPEED - GOES)) as *const AtomicU32), &*((its - (ITS_SPEED - ON_THE_ROAD)) as *const AtomicU8)) };
    let (goes, on_the_road) = (f32::from_bits(goes.load(Relaxed)), on_the_road.load(Relaxed) == 1);
    // SAFETY: two numbers of ours and one of the engine's, four bytes at an address of four's multiple each, there as long as the program is.
    let [ours, from, its] = [ours, from, its].map(|at| unsafe { &*(at as *const AtomicU32) });
    let base_scale = scale(on, crate::render::upscaler::drawn_part());
    let new = if glide_on() {
        let target = base_scale.log2();
        let saved = thrift(crate::render::card_memory(), crate::render::card_memory_short());
        let headroom = crate::render::card_memory_headroom();
        let mut glide = GLIDE.lock().unwrap_or_else(PoisonError::into_inner);
        let level = glide.step(Instant::now(), target, saved, headroom);
        TIGHT_HELD.store(glide.tight.is_some(), Relaxed);
        let cap_bits = glide.cap.map(f32::to_bits);
        if let Some(held) = glide.changed(target, saved, cap_bits) {
            let allowed = (target * (1.0 - held)).min(glide.cap.unwrap_or(2.0));
            drop(glide);
            tracing::info!(
                "the engine: sharper textures glide target {:.2}x, allowance {:.2}x, now {:.2}x",
                target.exp2(),
                allowed.exp2(),
                level.exp2()
            );
        }
        level.exp2()
    } else {
        base_scale
    };
    let was = f32::from_bits(ours.swap(new.to_bits(), Relaxed));
    let limit = its.load(Relaxed);
    let lifted = road(on, goes, on_the_road, f32::from_bits(limit));
    from.store(if lifted { NOBODY_S.to_bits() } else { limit }, Relaxed);
    LIFTED.store(lifted, Relaxed);
    static WAS: AtomicBool = AtomicBool::new(false);
    if WAS.swap(on, Relaxed) != on || was != new {
        tracing::info!(
            "the engine: textures are loaded for a picture {new:.2} times as wide as the one it draws, and {} at speed",
            if on { "not held back" } else { "held back" }
        );
    }
}

#[cfg(test)]
pub(crate) fn is_in(image: &[u8]) -> bool {
    image[SCALE..].starts_with(&CODE) && image[SPEED..].starts_with(&SPEED_CODE)
}

/// Has the instruction at `at`, eight bytes whose last four say where its number is, read one of ours instead, `first` until it is changed. Where
/// that is.
///
/// # Safety
/// `at` is in the program's code, and nothing of it runs yet.
unsafe fn read_ours(at: usize, code: &[u8; 8], first: f32) -> Result<usize, xiaohu_native_loader::DetourError> {
    let number = xiaohu_native_loader::near_data(at, 4)?;
    // SAFETY: four bytes of ours, which nobody else has yet.
    unsafe { (number as *mut f32).write(first) };
    let mut new = *code;
    new[4..].copy_from_slice(&(number.wrapping_sub(at + code.len()) as i32).to_le_bytes());
    // SAFETY: by contract; the bytes are compared, and the instruction reads four bytes as before, near enough for it.
    unsafe { xiaohu_native_loader::patch(at, code, &new) }?;
    Ok(number)
}

/// Puts numbers of ours in the places of the 1 and of the speed.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    // SAFETY: by contract. (The speed is the engine's from the first frame on; until then no texture is held back, and nobody drives.)
    let done = unsafe { read_ours(base + SCALE, &CODE, 1.0).and_then(|one| Ok((one, read_ours(base + SPEED, &SPEED_CODE, NOBODY_S)?))) };
    match done {
        Ok((ours, from)) => {
            ITS.store(base + ITS_SPEED, Release);
            FROM.store(from, Release);
            OURS.store(ours, Release);
        }
        Err(e) => tracing::warn!("the engine: textures are loaded as it does it, \"Sharper textures\" does nothing: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_much_finer_as_the_screen_is_larger_and_never_more_than_a_level() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-4, "{a} {b}");
        near(scale(true, 2.0 / 3.0), 1.5);
        near(scale(true, 0.5), 2.0);
        near(scale(true, 1.0 / 3.0), MOST);
        for part in [1.0, 1.5, 0.0, f32::NAN] {
            assert_eq!(scale(true, part), 1.0, "{part}");
        }
        assert_eq!(scale(false, 0.5), 1.0);
    }

    #[test]
    fn at_speed_they_come_while_there_is_room_and_reads_are_in_time() {
        const MIB: u64 = 1 << 20;
        let ms = Duration::from_millis;
        let (card, budget, soon) = (Some(900 * MIB as i64), Some(300 * MIB), ms(20));
        let after = |lift: &mut Lift, now: f64, card: Option<i64>, budget: Option<u64>, waits: Duration| {
            lift.step(now, card, budget, waits);
            lift.on
        };
        let mut lift = Lift::default();
        // Nobody knows, or not enough to begin with.
        assert!(!after(&mut lift, 0.0, None, budget, soon) && !after(&mut lift, 0.0, card, None, soon));
        assert!(!after(&mut lift, 0.0, Some(700 * MIB as i64), budget, soon) && !after(&mut lift, 0.0, card, Some(100 * MIB), soon));
        assert!(!after(&mut lift, 0.0, card, budget, ms(200)));
        assert!(after(&mut lift, 0.0, card, budget, soon));
        // Once it is so, less will do.
        assert!(after(&mut lift, 1.0, Some(400 * MIB as i64), Some(100 * MIB), ms(300)));
        // Reads that come late end it, for a while.
        assert!(!after(&mut lift, 2.0, card, budget, ms(500)) && !after(&mut lift, 7.0, card, budget, soon) && after(&mut lift, 12.0, card, budget, soon));
        assert!(!after(&mut lift, 13.0, Some(-1), budget, soon) && !after(&mut lift, 14.0, card, budget, soon));
    }

    #[test]
    fn the_log_hears_how_long_the_player_went_fast() {
        let mut drive = Drive::default();
        let mut go = |secs: usize, goes: f32, held: bool| (0..secs).fold(None, |said, _| drive.frame(1.0, goes, goes >= 28.0, held).or(said));
        assert_eq!(go(20, 12.0, true), None, "never fast");
        assert_eq!(go(3, 41.0, true), None);
        // (A bend is no end.)
        assert_eq!(go(4, 20.0, true), None);
        assert_eq!(go(2, 30.0, false), None);
        assert_eq!(go(5, 20.0, true), Some(Drive { seconds: 5.0, held: 3.0, most: 41.0, slower: 5.0 }));
        assert_eq!(go(5, 20.0, true), None, "said once");
        assert_eq!(go(60, 35.0, false), Some(Drive { seconds: 60.0, held: 0.0, most: 35.0, slower: 0.0 }));
    }

    /// The two instructions as they are in the program, somewhere of our own.
    #[test]
    fn an_instruction_reads_our_number() {
        for code in [CODE, SPEED_CODE] {
            let place = Box::leak(Box::new([0u64; 1]));
            place[0] = u64::from_le_bytes(code);
            let at = place.as_ptr() as usize;
            // SAFETY: eight bytes nobody runs.
            let number = unsafe { read_ours(at, &code, 28.0) }.unwrap();
            // SAFETY: the same, and the number that was made for them.
            let (now, value) = unsafe { ((at as *const [u8; 8]).read_volatile(), (number as *const f32).read_volatile()) };
            assert_eq!(now[..4], code[..4], "the same instruction");
            let away = i32::from_le_bytes(now[4..].try_into().unwrap());
            assert_eq!((at + 8).wrapping_add_signed(away as isize), number);
            assert_eq!((value, number % 4), (28.0, 0));
            // SAFETY: the same.
            assert!(unsafe { read_ours(at, &code, 1.0) }.is_err(), "it is another instruction now");
        }
    }

    #[test]
    fn glide_escalates_backoff_requires_headroom_and_never_latches_while_off() {
        if std::env::var_os(GLIDE_SWITCH).is_none() {
            assert!(!glide_on());
        }
        let start = Instant::now();
        let plenty = Some(4 << 30);
        let mut glide = Glide::default();

        // Pressure while target == 0.0 (off) must not record an episode or lower cap.
        assert_eq!(glide.step(start, 0.0, 1.0, Some(0)), 0.0);
        assert_eq!((glide.cap, glide.episodes, glide.tight), (None, 0, None));

        // Starts cleanly at target once enabled with plenty of room.
        assert_eq!(glide.step(start + Duration::from_secs(3), 1.0, 0.0, plenty), 1.0);

        // Episode 1: immediate shed to 0.0, cap drops by 0.5 to 0.5, calm = 8s.
        assert_eq!(glide.step(start + Duration::from_secs(4), 1.0, 1.0, Some(0)), 0.0);
        assert_eq!(glide.calm_duration(), Duration::from_secs(8));
        assert_eq!(glide.step(start + Duration::from_secs(11), 1.0, 0.0, plenty), 0.0);
        // Low headroom (< 1 GiB) still blocks ramp-up after 8s.
        assert_eq!(glide.step(start + Duration::from_secs(13), 1.0, 0.0, Some(512 << 20)), 0.0);
        // With headroom, glides smoothly at 0.25 mip/s up to reduced cap (0.5).
        assert_eq!(glide.step(start + Duration::from_secs(14), 1.0, 0.0, plenty), 0.25);
        assert_eq!(glide.step(start + Duration::from_secs(15), 1.0, 0.0, plenty), 0.5);
        assert_eq!(glide.step(start + Duration::from_secs(16), 1.0, 0.0, plenty), 0.5);

        // Episode 2: backoff escalates to 60s and cap drops to 0.0.
        assert_eq!(glide.step(start + Duration::from_secs(17), 1.0, 1.0, Some(0)), 0.0);
        assert_eq!(glide.calm_duration(), Duration::from_secs(60));
        assert_eq!(glide.cap, Some(0.0));

        // Episode 3 (from higher target): backoff reaches 300s.
        let mut g2 = Glide::default();
        assert_eq!(g2.step(start, 2.0, 0.0, plenty), 2.0);
        assert_eq!(g2.step(start + Duration::from_secs(1), 2.0, 1.0, Some(0)), 0.0);
        // After a long gap (>= GLIDE_AWAY) while recovering, starts cleanly at 0.0 then glides up.
        assert_eq!(g2.step(start + Duration::from_secs(10), 2.0, 0.0, plenty), 0.0);
        assert_eq!(g2.step(start + Duration::from_secs(11), 2.0, 0.0, plenty), 0.25);
        assert_eq!(g2.step(start + Duration::from_secs(12), 2.0, 1.0, Some(0)), 0.0);
        assert_eq!(g2.calm_duration(), Duration::from_secs(60));
        assert_eq!(g2.step(start + Duration::from_secs(73), 2.0, 0.0, plenty), 0.0);
        let mut g3 = Glide::default();
        g3.episodes = 2;
        g3.record_thrift(start, 2.0);
        assert_eq!(g3.calm_duration(), Duration::from_secs(300));
    }

    #[test]
    fn glide_jitter_at_threshold_holds_allowance_steady_and_toggle_resets() {
        let start = Instant::now();
        let plenty = Some(4 << 30);
        let mut glide = Glide::default();
        assert_eq!(glide.step(start, 1.5, 0.0, plenty), 1.5);
        assert_eq!(glide.changed(1.5, 0.0, glide.cap.map(f32::to_bits)), Some(0.0));
        assert_eq!(glide.step(start + Duration::from_millis(40), 1.5, 1.0, plenty), 0.0);
        assert_eq!(glide.changed(1.5, 1.0, glide.cap.map(f32::to_bits)), Some(1.0));
        for i in 2..=100 {
            let saved = if i % 2 == 1 { 1.0 } else { 0.0 };
            assert_eq!(glide.step(start + Duration::from_millis(i * 40), 1.5, saved, plenty), 0.0);
            assert_eq!(glide.changed(1.5, saved, glide.cap.map(f32::to_bits)), None);
        }

        // Toggle OFF -> ON resets live GLIDE state.
        let was = WANTED.load(Relaxed);
        {
            let mut live = GLIDE.lock().unwrap_or_else(PoisonError::into_inner);
            live.cap = Some(0.0);
            live.episodes = 3;
            live.tight = Some(start);
        }
        want(false);
        want(true);
        {
            let live = GLIDE.lock().unwrap_or_else(PoisonError::into_inner);
            assert_eq!((live.cap, live.episodes, live.tight), (None, 0, None));
        }
        want(was);
    }
}
