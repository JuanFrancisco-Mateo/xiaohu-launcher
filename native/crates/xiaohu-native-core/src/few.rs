//! What a PC with few cores does otherwise.
//!
//! How many threads fight for a processor goes by its cores, not by how many processors Windows counts: two threads on one core share what works in it.
//! Whoever has something to do otherwise there asks [`on`] with the name of its switch. On a PC with more than twelve fast processors it is never on, whatever a
//! switch says: nothing here changes anything for eight cores with two threads each.
//!
//! `XIAOHU_NATIVE_FEW_CORES=1`: all of it on such a PC; `0`: none. A part's own switch goes before that.
use std::sync::OnceLock;

use super::processors;

const ALL: &str = "XIAOHU_NATIVE_FEW_CORES";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Four fast cores or fewer.
    Four,
    /// More, but no more than twelve fast processors: six cores with two threads each, eight with one.
    Six,
    Many,
}

/// This PC's, or that of what the process was held to when somebody first asked.
pub fn class() -> Class {
    static CLASS: OnceLock<Class> = OnceLock::new();
    *CLASS.get_or_init(|| {
        let (usable, fast, cores) = (processors::usable(), processors::fast(), processors::fast_cores());
        let class = of(fast, cores);
        let is = match class {
            Class::Four => "four cores or fewer",
            Class::Six => "six",
            Class::Many => "many",
        };
        tracing::info!("processors: {usable} for this process, {fast} of the fast kind on {cores} cores: a PC with {is} ({ALL})");
        class
    })
}

fn of(fast: usize, cores: usize) -> Class {
    match (fast, cores) {
        (13.., _) => Class::Many,
        (_, ..=4) => Class::Four,
        _ => Class::Six,
    }
}

/// Whether so many processors are so few that the engine's own threads leave none for the rest: four, whatever cores they are on. ([`Class::Four`] is
/// another thing: four cores with two threads each are in it, and one with slow cores beside four fast ones.)
pub const fn is_four_threads(usable: usize) -> bool {
    usable <= 4
}

/// The same of what this process may use.
pub fn four_threads() -> bool {
    is_four_threads(processors::usable())
}

/// Whether the part with this switch is on. `by_itself`: also without a word of the player's. (Not before runs with six and with four cores have shown it.)
pub fn on(switch: &str, by_itself: bool) -> bool {
    let said = |name: &str| std::env::var_os(name).is_some().then(|| super::switch::on(name));
    decided(class(), said(switch), said(ALL), by_itself)
}

fn decided(class: Class, own: Option<bool>, all: Option<bool>, by_itself: bool) -> bool {
    class != Class::Many && own.or(all).unwrap_or(by_itself)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_by_cores_where_the_processors_are_few() {
        // A 9800X3D; held to FFF, FF, 555, 5555 and 3F of it; twelve cores with one thread each; sixteen fast processors on fewer cores.
        let pcs = [(16, 8), (12, 6), (8, 4), (6, 6), (8, 8), (6, 3), (12, 12), (16, 7)];
        use Class::*;
        assert_eq!(pcs.map(|(fast, cores)| of(fast, cores)), [Many, Six, Four, Six, Six, Four, Six, Many]);
    }

    #[test]
    fn four_threads_are_no_more_than_four() {
        assert_eq!([1, 2, 3, 4].map(is_four_threads), [true; 4]);
        assert_eq!([5, 6, 8, 12, 16, 24, 32].map(is_four_threads), [false; 7]);
    }

    #[test]
    fn a_pc_with_many_cores_never_changes() {
        for own in [None, Some(true), Some(false)] {
            for all in [None, Some(true), Some(false)] {
                assert!(!decided(Class::Many, own, all, true));
            }
        }
        for class in [Class::Four, Class::Six] {
            assert_eq!([true, false].map(|by_itself| decided(class, None, None, by_itself)), [true, false]);
            assert!(decided(class, None, Some(true), false) && decided(class, Some(true), Some(false), false));
            assert!(!decided(class, Some(false), Some(true), true) && !decided(class, None, Some(false), true));
        }
    }
}
