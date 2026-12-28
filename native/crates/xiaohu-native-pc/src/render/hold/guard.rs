//! When a tick is the title's own and is not to be held: a cutscene, a menu, the map, Photo Mode, a load, a fade, a panel of ours, and shortly behind one.
//! From Classic's `guard.rs`, `moment_feed.rs` and `vehicle.rs` (GPL-3.0-or-later).
//!
//! It is looked at right before a tick, on the title's own thread. The pauses, the cameras, the scenes and the fade lie in the program's own data, at
//! places of this one build; the contexts of its input are read by [`xiaohu_native_input::in_the_way`]. Nothing is changed. What cannot be read counts as
//! the title's own.
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

const FRONT_END: usize = 0x0984_8c01;
const PLAYERS_PAUSE: usize = 0x0abb_e2e0;
const MENUS_PAUSE: usize = 0x0abb_e2e1;
const SYSTEMS_PAUSE: usize = 0x0744_6278;
const PLAYER: usize = 0x0ab5_6e38;
/// The director of the camera of play, the one that counts most now, and all that draw: how many, and 16 bytes for each, which begin with who it is.
const PLAYS_CAMERA: usize = 0x099f_ece8;
const FIRST_CAMERA: usize = 0x098c_14e8;
const CAMERAS: usize = 0x098c_14f4;
const CAMERA: usize = 0x098c_14f8;
const MOST_CAMERAS: u32 = 8;
/// The flags of the camera's frame: with one of these it has cut.
const CAMERAS_FLAGS: usize = 0x0a02_cfe4;
const CUT: u8 = 0xc;
/// How much of the picture a fade covers, as it runs and as it is drawn.
const FADE: [usize; 2] = [0x098c_143c, 0x098c_144c];
/// The title's scenes with cameras of their own: the bit is set while one plays.
const SCENES: usize = 0x0ab4_4324;
const PLAYS: u32 = 1 << 1;

/// The reach of all of them, for the test on the program's file.
#[cfg(test)]
const ALL: [usize; 14] = [
    FRONT_END, PLAYERS_PAUSE, MENUS_PAUSE, SYSTEMS_PAUSE, PLAYER, PLAYS_CAMERA, FIRST_CAMERA, CAMERAS, CAMERA, CAMERAS_FLAGS, FADE[0], FADE[1], SCENES,
    CAMERA + MOST_CAMERAS as usize * 16,
];

/// What a look finds: why the tick is the title's own, if it is; `long`: behind it nothing old is worth anything for a while.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Seen {
    pub(super) own: Option<Own>,
    long: bool,
}

macro_rules! owns {
    ($($name:ident $said:literal $long:literal,)*) => {
        /// Why a tick is the title's own.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u8)]
        pub(super) enum Own { $($name,)* }

        impl Own {
            const ALL: &[Own] = &[$(Own::$name,)*];

            fn said(self) -> &'static str {
                match self { $(Own::$name => $said,)* }
            }

            fn long(self) -> bool {
                match self { $(Own::$name => $long,)* }
            }
        }
    };
}

owns! {
    Unknown "the game cannot be read" false,
    Load "a load" true,
    Panel "a panel of ours" false,
    FrontEnd "the front end" false,
    Paused "a pause" false,
    NoPlayer "no player" true,
    Camera "another camera" true,
    Scene "a scene" true,
    Fade "a fade" true,
    Cutscene "a cutscene" true,
    Screen "a screen of the game's, a camera or a script" true,
}

/// What lies in the program's own data.
///
/// # Safety
/// `base` is where the program of this build is mapped.
unsafe fn look_at(base: usize) -> Seen {
    // SAFETY: globals of that program; the title writes them meanwhile.
    unsafe {
        let byte = |at: usize| ((base + at) as *const u8).read_volatile();
        let word = |at: usize| ((base + at) as *const u32).read_volatile();
        let pointer = |at: usize| ((base + at) as *const u64).read_volatile();
        let plays = pointer(PLAYS_CAMERA);
        let count = word(CAMERAS);
        let other = plays < 0x10000 || pointer(FIRST_CAMERA) != plays || !(1..=MOST_CAMERAS).contains(&count) || (0..count as usize).any(|i| pointer(CAMERA + i * 16) != plays);
        // (No number is no "nothing covered" either. A fade that runs and covers nothing may stay behind for ever, and counts for nothing.)
        let covers = FADE.iter().any(|&at| {
            let part = ((base + at) as *const f32).read_volatile();
            part.is_nan() || part > 0.0
        });
        let own = [
            (byte(FRONT_END) != 0, Own::FrontEnd),
            ([PLAYERS_PAUSE, MENUS_PAUSE, SYSTEMS_PAUSE].iter().any(|&at| byte(at) != 0), Own::Paused),
            (pointer(PLAYER) == 0, Own::NoPlayer),
            (word(SCENES) & PLAYS != 0, Own::Scene),
            (other, Own::Camera),
            (covers, Own::Fade),
        ];
        let own = own.into_iter().find(|(is, _)| *is).map(|(_, own)| own);
        Seen { own, long: own.is_some_and(Own::long) || byte(CAMERAS_FLAGS) & CUT != 0 }
    }
}

fn of(own: Own) -> Seen {
    Seen { own: Some(own), long: own.long() }
}

/// The whole look, once before a tick.
pub(super) fn look() -> Seen {
    if crate::panels::open() {
        return of(Own::Panel);
    }
    if !crate::render::frames::world_drawn() {
        return of(Own::Load);
    }
    let base = crate::scripthook::base();
    if base == 0 {
        return of(Own::Unknown);
    }
    // SAFETY: the base of the program this library was begun in, which is of the one build it takes.
    let seen = unsafe { look_at(base) };
    if seen.own.is_some() {
        return seen;
    }
    if crate::script_watch::cutscene_plays() {
        return of(Own::Cutscene);
    }
    if xiaohu_native_input::in_the_way().is_some() { of(Own::Screen) } else { seen }
}

/// What can begin while a tick waits, without the costlier looks.
pub(super) fn began() -> bool {
    let base = crate::scripthook::base();
    // SAFETY: as above.
    crate::panels::open() || base == 0 || unsafe { look_at(base) }.own.is_some()
}

/// So many ticks are the title's own from the last one that shows why, and so long behind one that cuts what was before from what comes.
const TICKS: u32 = 3;
const LONG_US: u64 = 500_000;

/// What is remembered from tick to tick.
#[derive(Debug, Default)]
pub(super) struct Guard {
    own: bool,
    ticks: u32,
    until: u64,
}

impl Guard {
    /// A tick at `now`: whether it is the title's own.
    pub(super) fn step(&mut self, seen: Seen, now: u64) -> bool {
        if seen.own.is_some() {
            self.ticks = TICKS;
        }
        if seen.long {
            self.until = now + LONG_US;
        }
        let near = self.ticks > 0 || now < self.until;
        self.ticks = self.ticks.saturating_sub(1);
        // (A cut in the middle of play is no reason: only behind one does it make the rest longer.)
        self.own = seen.own.is_some() || self.own && near;
        self.own
    }
}

/// The last reason, for the log; 0: none since the last line.
static LAST: AtomicU8 = AtomicU8::new(0);

pub(super) fn note(own: Option<Own>) {
    if let Some(own) = own {
        LAST.store(own as u8 + 1, Relaxed);
    }
}

/// The last reason since this was asked.
pub(super) fn why() -> Option<&'static str> {
    let last = LAST.swap(0, Relaxed);
    Own::ALL.get(usize::from(last).checked_sub(1)?).map(|own| own.said())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up program's data in play: one camera, a player, nothing else.
    fn play() -> (Vec<u64>, impl Fn(&mut [u64], usize, &[u8])) {
        let mut memory = vec![0u64; ALL.iter().max().unwrap() / 8 + 8];
        let put = |memory: &mut [u64], at: usize, bytes: &[u8]| {
            // SAFETY: inside the memory, which is longer than the last place.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), memory.as_mut_ptr().cast::<u8>().add(at), bytes.len()) };
        };
        let camera = 0x2_0000u64.to_le_bytes();
        for at in [PLAYS_CAMERA, FIRST_CAMERA, CAMERA, PLAYER] {
            put(&mut memory, at, &camera);
        }
        put(&mut memory, CAMERAS, &1u32.to_le_bytes());
        (memory, put)
    }

    #[test]
    fn each_thing_that_is_the_titles_own_is_seen_in_its_data() {
        let seen = |at: usize, bytes: &[u8]| {
            let (mut memory, put) = play();
            put(&mut memory, at, bytes);
            // SAFETY: a made-up program as large as the places reach.
            unsafe { look_at(memory.as_ptr() as usize) }
        };
        let nought = 0u64.to_le_bytes();
        assert_eq!(seen(SCENES, &4u32.to_le_bytes()), Seen::default(), "play");
        for (at, bytes, own) in [
            (FRONT_END, &[1u8][..], Own::FrontEnd),
            (MENUS_PAUSE, &[1], Own::Paused),
            (SYSTEMS_PAUSE, &[1], Own::Paused),
            (PLAYER, &nought, Own::NoPlayer),
            (SCENES, &2u32.to_le_bytes(), Own::Scene),
            (FIRST_CAMERA, &0x3_0000u64.to_le_bytes(), Own::Camera),
            (CAMERA, &0x3_0000u64.to_le_bytes(), Own::Camera),
            (CAMERAS, &0u32.to_le_bytes(), Own::Camera),
            (CAMERAS, &9u32.to_le_bytes(), Own::Camera),
            (FADE[1], &0.25f32.to_le_bytes(), Own::Fade),
            (FADE[0], &f32::NAN.to_le_bytes(), Own::Fade),
        ] {
            assert_eq!(seen(at, bytes), of(own), "{at:#x}");
        }
        // A cut alone is part of play.
        assert_eq!(seen(CAMERAS_FLAGS, &[4]), Seen { own: None, long: true });
    }

    #[test]
    fn the_title_has_its_way_from_the_first_tick_and_for_a_while_behind() {
        let (none, menu, scene) = (Seen::default(), of(Own::Paused), of(Own::Scene));
        let mut guard = Guard::default();
        let mut at = 1_000_000;
        let mut step = |guard: &mut Guard, seen| {
            at += 20_000;
            guard.step(seen, at)
        };
        assert!(!step(&mut guard, none));
        // A cut in play holds nothing up.
        assert!(!step(&mut guard, Seen { own: None, long: true }) && !step(&mut guard, none));
        let mut guard = Guard::default();
        assert!(step(&mut guard, menu));
        assert_eq!([none; 4].map(|seen| step(&mut guard, seen)), [true, true, false, false]);
        assert!(step(&mut guard, scene));
        let behind = (0..40).take_while(|_| step(&mut guard, none)).count();
        assert_eq!(behind, 24, "half a second");
    }

    #[test]
    fn the_last_reason_is_said_once() {
        why();
        note(Some(Own::Fade));
        note(None);
        assert_eq!((why(), why()), (Some("a fade"), None));
        note(Some(*Own::ALL.last().unwrap()));
        assert!(why().is_some());
    }

    /// Without the program nothing is known, and so nothing is held.
    #[test]
    fn what_cannot_be_read_is_the_titles_own() {
        if crate::scripthook::base() == 0 {
            assert!(look().own.is_some() && began());
        }
    }
}
