//! What becomes of a frozen world: a freeze nobody can end is ended here, and a title that stands
//! still after one is given back what of ours could hold it, and says where it stands.
//!
//! A mod freezes the world by the title's clock ([`super::xiaohu_set_mod_clock`]) and lets it go
//! at a picture it is given. Two things can go wrong with that:
//!
//! - The title goes on tick by tick, but the mod is given no picture any more: then nobody ends
//!   the freeze. After 2 s of such ticks it ends here. A picture that takes long is not that: the
//!   title does not tick meanwhile.
//! - The freeze has ended, and the title stands all the same (seen once: three pictures after a
//!   freeze of 40 s, for 20 s and more). For [`WATCHED_MS`] after the end of every freeze a
//!   thread looks whether ticks or pictures come. If neither does for 2 s, or only the scripts do
//!   not, what is held is given back, once, and the log says it, with the stack of the title's
//!   main thread. A scene is not ended for that: a disk that is slow for some seconds looks the
//!   same, and would cost a film.
//!
//! `XIAOHU_FREEZE_SAFETY_NET=0`: none of it. Nothing here runs before a mod's first freeze.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use xiaohu_core::mod_api::{PICTURE_GIVEN_NS, mod_clock_command, reset_mod_clock, timestamp_ns};

use super::scene;

const STANDS_MS: u64 = 2_000;
const WATCHED_MS: u64 = 10_000;
const LOOK_EVERY_MS: u64 = 250;
/// More than this between two ticks or looks is not counted: the title, or this whole program,
/// stood meanwhile, and nothing was seen.
const COUNTED_MS: u64 = 500;
const FRAMES_OF_STACK: usize = 32;

static ON: LazyLock<bool> =
    LazyLock::new(|| std::env::var("XIAOHU_FREEZE_SAFETY_NET").as_deref().map(str::trim) != Ok("0"));

/// The title's ticks with its clock running, and the thread they come from.
static TICKS: AtomicU64 = AtomicU64::new(0);
static TICKED_BY: AtomicU32 = AtomicU32::new(0);
/// A freeze has begun since the watcher last looked.
static BEGUN: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
static WATCHER: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);
static ALONE: Mutex<Alone> = Mutex::new(Alone { before: 0, ms: 0 });

fn now_ms() -> u64 {
    timestamp_ns() / 1_000_000
}

fn frozen() -> bool {
    mod_clock_command() >> 32 == 1
}

/// Ticks of a frozen world without a picture for the mod.
struct Alone {
    before: u64,
    ms: u64,
}

impl Alone {
    /// At a tick at `now`, with the mod's last picture at `given`, 0 if it takes none: whether it
    /// has been alone for too long.
    fn tick(&mut self, now: u64, given: u64) -> bool {
        let gap = now.saturating_sub(self.before);
        let looked_after = given == 0 || given >= self.before || gap > COUNTED_MS;
        self.ms = if looked_after { 0 } else { self.ms + gap };
        self.before = now;
        let alone = self.ms >= STANDS_MS;
        if alone {
            self.ms = 0;
        }
        alone
    }
}

pub(super) fn on_attach() {
    STOP.store(false, Ordering::Release);
}

/// A mod has stopped the title's clock.
pub(super) fn freeze_begins() {
    if !*ON || STOP.load(Ordering::Acquire) {
        return;
    }
    BEGUN.store(true, Ordering::Release);
    let mut slot = WATCHER.lock().unwrap_or_else(|e| e.into_inner());
    if STOP.load(Ordering::Acquire) {
        return;
    }
    if slot.is_none() {
        match std::thread::Builder::new()
            .name("xiaohu-freeze-net".into())
            .spawn(watch)
        {
            Ok(worker) => *slot = Some(worker),
            Err(err) => {
                tracing::warn!("freeze net: no thread to look after a freeze: {err}");
                return;
            }
        }
    }
    if let Some(worker) = slot.as_ref() {
        worker.thread().unpark();
    }
}

/// Stops and joins the watcher before the mapped title image is torn down.
pub(super) fn on_detach() {
    STOP.store(true, Ordering::Release);
    let worker = WATCHER.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(worker) = worker {
        worker.thread().unpark();
        let _ = worker.join();
    }
}

/// A tick of the title with its clock running.
pub(super) fn tick() {
    TICKS.fetch_add(1, Ordering::Relaxed);
}

/// A tick of the title with its clock stopped, before it is passed over.
pub(super) fn frozen_tick() {
    if !*ON {
        return;
    }
    // SAFETY: asks for a number.
    TICKED_BY.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
    let given = PICTURE_GIVEN_NS.load(Ordering::Acquire) / 1_000_000;
    if ALONE.lock().unwrap_or_else(|e| e.into_inner()).tick(now_ms(), given) {
        reset_mod_clock();
        tracing::warn!(
            last_picture_ago_ms = now_ms().saturating_sub(given),
            "freeze net: the world was frozen and the mod was given no picture for 2 s of the title's ticks, so \
             nobody could end it; the title's clock runs again (XIAOHU_FREEZE_SAFETY_NET=0: never)"
        );
    }
}

/// What is looked at after a freeze.
#[derive(Clone, Copy)]
struct Seen {
    ticks: u64,
    pictures: u64,
    /// Ticks of the scene's script, where there is one and it may be expected.
    scripts: Option<u64>,
}

fn seen() -> Seen {
    Seen {
        ticks: TICKS.load(Ordering::Relaxed),
        pictures: xiaohu_gpu::editor_view_frame(),
        scripts: scene::script_ticks(),
    }
}

#[derive(Debug, PartialEq)]
enum Verdict {
    Nothing,
    /// Neither a tick nor a picture.
    Stands,
    /// Ticks come, the scripts do not.
    NoScripts,
    /// Something came again, after so many ms.
    GoesOn(u64),
    Over,
}

struct Watch {
    seen: Seen,
    watched: u64,
    still: u64,
    without_scripts: u64,
    said: bool,
}

impl Watch {
    fn new(seen: Seen) -> Self {
        Self { seen, watched: 0, still: 0, without_scripts: 0, said: false }
    }

    /// `gap` ms after the last look. Says at most once that something stands, and is over with
    /// the word that it goes on.
    fn look(&mut self, gap: u64, now: Seen) -> Verdict {
        let gap = gap.min(COUNTED_MS);
        let before = std::mem::replace(&mut self.seen, now);
        let ticks = now.ticks != before.ticks;
        self.watched += gap;
        // In the title's menu its clock stands and pictures come.
        if ticks || now.pictures != before.pictures {
            if self.said {
                return Verdict::GoesOn(self.still);
            }
            self.still = 0;
        } else {
            self.still += gap;
        }
        if now.scripts.is_none() || now.scripts != before.scripts {
            self.without_scripts = 0;
        } else if ticks {
            self.without_scripts += gap;
        }
        if self.said {
            return Verdict::Nothing;
        }
        if self.still >= STANDS_MS {
            self.said = true;
            return Verdict::Stands;
        }
        if self.without_scripts >= STANDS_MS {
            return Verdict::NoScripts;
        }
        if self.watched >= WATCHED_MS { Verdict::Over } else { Verdict::Nothing }
    }
}

fn watch() {
    let mut froze = false;
    let mut watch: Option<Watch> = None;
    let mut last = now_ms();
    loop {
        if STOP.load(Ordering::Acquire) {
            return;
        }
        froze |= BEGUN.swap(false, Ordering::AcqRel);
        if watch.is_none() && !froze {
            // A freeze that begins right here leaves its mark: the call returns at once.
            std::thread::park();
            continue;
        }
        std::thread::park_timeout(Duration::from_millis(LOOK_EVERY_MS));
        if STOP.load(Ordering::Acquire) {
            return;
        }
        let now = now_ms();
        let gap = now.saturating_sub(std::mem::replace(&mut last, now));
        if frozen() {
            froze = true;
            watch = None;
            continue;
        }
        if std::mem::take(&mut froze) {
            watch = Some(Watch::new(seen()));
            continue;
        }
        let Some(after) = watch.as_mut() else { continue };
        match after.look(gap, seen()) {
            Verdict::Nothing => continue,
            Verdict::Stands => {
                give_back(after, "neither a tick nor a picture of the title");
                continue;
            }
            Verdict::NoScripts => give_back(after, "the title ticks, its scripts do not"),
            Verdict::GoesOn(ms) => {
                tracing::warn!(stood_at_least_ms = ms, "freeze net: the title goes on");
            }
            Verdict::Over => {}
        }
        watch = None;
    }
}

/// The world is to go on and does not: nothing of ours is held any longer, and the log says what
/// was, and where the title's main thread stands.
fn give_back(watch: &Watch, what: &str) {
    let scripts_held = scene::theatre::let_scripts_run();
    // SAFETY: only read where the thread is one of this process; a number of none gives nothing.
    let stack = {
        let mut at = [0u64; FRAMES_OF_STACK];
        let deep = xiaohu_loader::stack_of(TICKED_BY.load(Ordering::Relaxed), &mut at);
        let names: Vec<String> = at[..deep].iter().map(|&pc| xiaohu_loader::name_at(pc as usize)).collect();
        names.join(" < ")
    };
    let given = PICTURE_GIVEN_NS.load(Ordering::Acquire) / 1_000_000;
    tracing::warn!(
        what,
        after_the_freeze_ms = watch.watched,
        picture = watch.seen.pictures,
        mods_last_picture_ago_ms = now_ms().saturating_sub(given),
        scripts_held,
        editor_camera = xiaohu_gpu::editor_camera_active(),
        script_camera = scene::script_camera::is_on(),
        saves_closed = scene::save_gate::is_closed(),
        "freeze net: a freeze has ended and the title stands for 2 s; the clock runs and its scripts are let go \
         (XIAOHU_FREEZE_SAFETY_NET=0: not looked at)"
    );
    tracing::warn!("freeze net: the title's main thread: {stack}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_freeze_without_pictures_is_ended() {
        let mut alone = Alone { before: 0, ms: 0 };
        // A picture for every tick or two.
        for n in 1..1000u64 {
            assert!(!alone.tick(n * 20, ((n - n % 2) * 20).saturating_sub(5)));
        }
        // One that takes 5 s: the title does not tick meanwhile.
        assert!(!alone.tick(25_000, 19_990));
        assert!(!alone.tick(25_020, 25_010));
        // Ticks alone.
        let ended = (1..200u64).find(|n| alone.tick(25_020 + n * 20, 25_010)).unwrap();
        assert_eq!(ended * 20, STANDS_MS);
        // A mod that takes no pictures ends its freeze some other way.
        let mut alone = Alone { before: 0, ms: 0 };
        assert!((1..1000u64).all(|n| !alone.tick(n * 20, 0)));
    }

    fn at(ticks: u64, pictures: u64, scripts: u64) -> Seen {
        Seen { ticks, pictures, scripts: Some(scripts) }
    }

    #[test]
    fn a_title_that_stops_some_pictures_after_a_freeze_is_seen_once() {
        let mut w = Watch::new(at(0, 0, 0));
        assert_eq!(w.look(250, at(6, 6, 6)), Verdict::Nothing);
        for _ in 0..7 {
            assert_eq!(w.look(250, at(6, 6, 6)), Verdict::Nothing);
        }
        assert_eq!(w.look(250, at(6, 6, 6)), Verdict::Stands);
        for _ in 0..100 {
            assert_eq!(w.look(250, at(6, 6, 6)), Verdict::Nothing);
        }
        assert!(matches!(w.look(250, at(7, 6, 6)), Verdict::GoesOn(ms) if ms >= 27_000));
    }

    #[test]
    fn a_title_that_goes_on_is_left_alone() {
        let mut w = Watch::new(at(0, 0, 0));
        for n in 1..40 {
            assert_eq!(w.look(250, at(n * 9, n * 9, n * 9)), Verdict::Nothing);
        }
        assert_eq!(w.look(250, at(999, 999, 999)), Verdict::Over);
        // Its menu: pictures alone.
        let mut w = Watch::new(at(5, 0, 5));
        for n in 1..40 {
            assert_eq!(w.look(250, at(5, n, 5)), Verdict::Nothing);
        }
        // This program itself stood: one long gap is no 2 s.
        let mut w = Watch::new(at(5, 5, 5));
        assert_eq!(w.look(60_000, at(5, 5, 5)), Verdict::Nothing);
    }

    #[test]
    fn scripts_that_do_not_come_back_are_seen() {
        let mut w = Watch::new(at(0, 0, 0));
        let said = (1..40).find(|&n| w.look(250, at(n * 9, n * 9, 0)) == Verdict::NoScripts);
        assert_eq!(said, Some(8));
        // No scene here, or the title loads.
        let mut w = Watch::new(Seen { ticks: 0, pictures: 0, scripts: None });
        for n in 1..40 {
            assert_eq!(w.look(250, Seen { ticks: n, pictures: n, scripts: None }), Verdict::Nothing);
        }
    }

    #[test]
    fn on_detach_stops_and_joins_watcher_and_blocks_restart_until_attach() {
        on_attach();
        freeze_begins();
        if *ON {
            assert!(WATCHER.lock().unwrap().is_some());
        }
        on_detach();
        assert!(STOP.load(Ordering::Acquire));
        assert!(WATCHER.lock().unwrap().is_none());
        freeze_begins();
        assert!(WATCHER.lock().unwrap().is_none());
        on_attach();
        assert!(!STOP.load(Ordering::Acquire));
    }
}
