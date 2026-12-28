//! The parts for few cores that can be held off, and let go on again, while
//! the game runs: one run then compares both (`XIAOHU_AT`, the words of
//! `xiaohu-gpu`'s `frameplan`), where a run for each would differ by more than
//! any of them is worth.
//!
//! A part is set up at the start by its own switch. Without that its word is
//! not known, and nothing here is asked on the way: a reader looks at its
//! switch first. Each reader takes one answer for one call, one submission or
//! one chunk and is right in either form there, so nothing has to stand still
//! for a change.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// One such part.
pub struct Part {
    word: &'static str,
    there: AtomicBool,
    held: AtomicBool,
    asked: AtomicBool,
}

impl Part {
    const fn new(word: &'static str) -> Part {
        Part {
            word,
            there: AtomicBool::new(false),
            held: AtomicBool::new(false),
            asked: AtomicBool::new(false),
        }
    }

    /// Its switch is on: from now on the word is known.
    pub fn set_up(&self) {
        self.there.store(true, Relaxed);
    }

    /// Whether it works at the moment: for a reader whose switch is on.
    #[inline]
    pub fn works(&self) -> bool {
        !self.held.load(Relaxed)
    }

    /// Whether its word was ever said in this run: it may change again then.
    #[inline]
    pub fn turns(&self) -> bool {
        self.asked.load(Relaxed)
    }

    fn ask(&self, on: bool) -> bool {
        if !self.there.load(Relaxed) {
            return false;
        }
        self.asked.store(true, Relaxed);
        self.held.store(!on, Relaxed);
        true
    }
}

/// `XIAOHU_RECORDER_FAST` and `XIAOHU_DEDUP_READABLE`.
pub static REC_FAST: Part = Part::new("rec_fast");
/// `XIAOHU_FEED_LANE_NEAR`.
pub static LANE_NEAR: Part = Part::new("lane_near");
/// `XIAOHU_FEED_RECORD_AHEAD`.
pub static RECORD_AHEAD: Part = Part::new("record_ahead");
/// `XIAOHU_SKIP_TITLE_CLWB`.
pub static TITLE_CLWB: Part = Part::new("title_clwb");
/// `XIAOHU_RAY_SCENE_REST`.
pub static RAY_SCENE: Part = Part::new("ray_scene");
/// `XIAOHU_QUEUE_TURN`.
pub static QUEUE_TURN: Part = Part::new("queue_turn");
/// `XIAOHU_WORLD_ON_TIME`.
pub static WORLD_ON_TIME: Part = Part::new("world_on_time");
/// `XIAOHU_FEW_CORES_BURSTS`.
pub static BURSTS: Part = Part::new("bursts");
/// `XIAOHU_FEW_CORES_FIRST`.
pub static LIGHT_FIRST: Part = Part::new("light_first");

/// `XIAOHU_MIPS_FRAME_US`.
pub static MIP_SHARE: Part = Part::new("mip_share");

static PARTS: [&Part; 10] = [
    &REC_FAST,
    &LANE_NEAR,
    &RECORD_AHEAD,
    &TITLE_CLWB,
    &RAY_SCENE,
    &QUEUE_TURN,
    &WORLD_ON_TIME,
    &BURSTS,
    &LIGHT_FIRST,
    &MIP_SHARE,
];

/// Whether `word` is one of them, set up or not.
pub fn is_word(word: &str) -> bool {
    PARTS.iter().any(|part| part.word == word)
}

/// Holds the part `word` off, or lets it go on. False: no such word, or its
/// switch is not on in this run.
pub fn ask(word: &str, on: bool) -> bool {
    PARTS.iter().find(|part| part.word == word).is_some_and(|part| part.ask(on))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_held_off_only_where_its_switch_set_it_up() {
        let part = Part::new("test");
        assert!(part.works() && !part.turns());
        assert!(!part.ask(false), "nobody set it up");
        assert!(part.works() && !part.turns());
        part.set_up();
        assert!(part.works() && !part.turns(), "set up it works, and nobody said a word");
        assert!(part.ask(false));
        assert!(!part.works() && part.turns());
        assert!(part.ask(true));
        assert!(part.works() && part.turns(), "it may change again");
    }

    #[test]
    fn each_word_stands_for_one_part() {
        for (n, part) in PARTS.iter().enumerate() {
            assert!(is_word(part.word));
            assert!(PARTS[..n].iter().all(|other| other.word != part.word), "{}", part.word);
            // No test of this crate sets one up.
            assert!(!ask(part.word, false), "{}", part.word);
        }
        assert!(!is_word("nothing") && !ask("nothing", true));
    }
}
