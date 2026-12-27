//! `XIAOHU_BUILDS_BESIDE=1` (with `XIAOHU_QUEUE_BESIDE=1`): the title's compute
//! list that builds the ray-tracing structures runs on the compute queue.
//!
//! With the title's async compute it is a submission of its own to the title's
//! compute queue, one a frame. The host list for a recording of that queue is
//! chosen of the compute type where the whole recording, read ahead of time,
//! holds nothing else (`crate::list::thin`, `classify_blocks`). This one is never
//! read whole: a build is recorded by the layer at the title's call, into a list
//! that has to be there by then. So it went to a list of the direct type, and to
//! the graphics queue: about 0.38 ms a frame there (0.25 of them the builds,
//! which keep few of the card's cores at work), and the compute queue stood
//! behind everything the graphics queue had before it.
//!
//! With the switch the calls so far are read at the first build, and where a list
//! of the compute type takes them all, the recording begins in one. What comes
//! behind the build is looked at call by call ([`crate::list::thin`],
//! `compute_takes`); at the first that needs the graphics queue the recording goes
//! on in a list of the direct type, and the two run in order as any submission of
//! both kinds does.
//!
//! What cannot be seen ahead of a call is a texture of the layer's that a program
//! needs in a state of the graphics stages. Ahead of the first build that is no
//! matter: those calls are recorded again, as for every other list. Behind it the
//! first [`TRIED`] recordings stay where they were and are watched for it, and one
//! such use, then or later, ends the matter for the run.
//!
//! Who reads the structures waits as before: the order between the queues goes by
//! the title's queue of a submission, not by the queue it ran on.
//!
//! Licensed under GPL-3.0-or-later.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

/// So many recordings are watched on the graphics queue first.
const TRIED: u32 = 8;

/// Where a recording with builds goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Way {
    /// To a list of the direct type, as without the switch.
    Stay,
    /// The same, and what follows the build is watched.
    Watch,
    /// To a list of the compute type.
    Take,
}

struct Judge {
    /// Recordings a list of the compute type would have taken, up to [`TRIED`].
    fine: AtomicU32,
    given_up: AtomicBool,
}

impl Judge {
    const fn new() -> Judge {
        Judge { fine: AtomicU32::new(0), given_up: AtomicBool::new(false) }
    }

    /// `takes`: a list of the compute type takes every call so far. `on`: the word.
    fn way(&self, takes: bool, on: bool) -> Way {
        if !takes || self.given_up.load(Relaxed) {
            return Way::Stay;
        }
        let tried = self.fine.load(Relaxed);
        if tried < TRIED {
            self.fine.store(tried + 1, Relaxed);
            return Way::Watch;
        }
        if on { Way::Take } else { Way::Watch }
    }

    /// Whether this is the first time.
    fn give_up(&self) -> bool {
        !self.given_up.swap(true, Relaxed)
    }
}

static JUDGE: Judge = Judge::new();
/// `builds_beside=` of `XIAOHU_AT`.
static WORD: AtomicBool = AtomicBool::new(true);

/// Recordings with builds since the last line: begun on a list of the compute
/// type; stayed; recorded again for a texture ahead of the build; went on in a
/// list of the direct type.
static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// The call that kept the last one, or made it go on: its number in
/// `crate::list::thin`, plus one.
static CALL: AtomicU32 = AtomicU32::new(0);

/// Decided once: the switch, and the second queue it is about.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = xiaohu_core::switch::on_either("XIAOHU_BUILDS_BESIDE", "VICTORY_BUILDS_BESIDE");
        let on = asked && crate::queue_beside::on();
        if asked {
            tracing::info!(
                on,
                "host queues: the list that builds the ray-tracing structures on the compute queue (XIAOHU_BUILDS_BESIDE){}",
                if on { "" } else { ": not taken, it needs XIAOHU_QUEUE_BESIDE=1" }
            );
        }
        on
    })
}

/// `builds_beside=1|0` of `XIAOHU_AT`: for recordings from now on.
pub(crate) fn ask(value: &str) -> bool {
    let Some(word) = word(value).filter(|_| on()) else { return false };
    WORD.store(word, Relaxed);
    true
}

fn word(value: &str) -> Option<bool> {
    match value {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

/// A recording comes to its first build; `refused`: the first call so far that a
/// list of the compute type does not take.
pub(crate) fn judge(refused: Option<u16>) -> Way {
    if let Some(call) = refused {
        CALL.store(u32::from(call) + 1, Relaxed);
    }
    let way = JUDGE.way(refused.is_none(), WORD.load(Relaxed));
    COUNTS[usize::from(way != Way::Take)].fetch_add(1, Relaxed);
    way
}

/// A recording begun on a list of the compute type was recorded again for a
/// texture of the layer's.
pub(crate) fn recorded_again() {
    COUNTS[2].fetch_add(1, Relaxed);
    own_texture();
}

/// It goes on in a list of the direct type ahead of `call`.
pub(crate) fn went_on(call: u16) {
    CALL.store(u32::from(call) + 1, Relaxed);
    COUNTS[3].fetch_add(1, Relaxed);
}

/// A program needs a texture of the layer's in a state of the graphics stages.
pub(crate) fn own_texture() {
    if JUDGE.give_up() {
        tracing::warn!(
            "host queues: a list that builds ray-tracing structures needs a texture of the layer's in a state of the \
             graphics stages: such lists stay on the graphics queue for this run (XIAOHU_BUILDS_BESIDE; said once)"
        );
    }
}

/// What came of it since the last line, over `frames`.
pub(crate) fn line(frames: usize) -> Option<String> {
    if frames == 0 || !on() {
        return None;
    }
    let [taken, stayed, again, went_on] = COUNTS.each_ref().map(|n| n.swap(0, Relaxed) as f64 / frames as f64);
    let call = match CALL.swap(0, Relaxed) {
        0 => "none".to_owned(),
        n => (n - 1).to_string(),
    };
    Some(format!(
        "host queues: lists that build ray-tracing structures, per frame over {frames} frames (XIAOHU_BUILDS_BESIDE {}): on \
         the compute queue {taken:.2}, on the graphics queue {stayed:.2}; recorded again there {again:.2}, went on there \
         {went_on:.2}; the last call that asked for it: {call}",
        if JUDGE.given_up.load(Relaxed) { "given up" } else if WORD.load(Relaxed) { "1" } else { "0" },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_recordings_are_watched_where_they_were() {
        let judge = Judge::new();
        for _ in 0..TRIED {
            assert_eq!(judge.way(false, true), Way::Stay, "one that does not fit says nothing");
            assert_eq!(judge.way(true, true), Way::Watch);
        }
        assert_eq!(judge.way(true, true), Way::Take);
        assert_eq!(judge.way(true, false), Way::Watch, "the word is off: watched on");
        assert_eq!(judge.way(false, true), Way::Stay);
        assert_eq!(judge.way(true, true), Way::Take);
    }

    #[test]
    fn one_texture_ends_it() {
        let judge = Judge::new();
        assert_eq!(judge.way(true, true), Way::Watch);
        assert!(judge.give_up());
        assert!(!judge.give_up(), "said once");
        for _ in 0..2 * TRIED {
            assert_eq!(judge.way(true, true), Way::Stay);
        }
    }

    #[test]
    fn the_word_is_one_or_nought() {
        assert_eq!(["1", "0", "on", "2", ""].map(word), [Some(true), Some(false), None, None, None]);
    }
}
