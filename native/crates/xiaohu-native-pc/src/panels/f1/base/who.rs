//! Who says what a row or a switch is at a start: the one place that has the order. Whoever decides such a thing asks [`first`], and says nothing of an order
//! of its own: "60 fps" ([`super::sixty_own`]), "Extra fps" ([`super::extra_fps`]).
//!
//! | | who | what it is about |
//! | --- | --- | --- |
//! | 1 | a variable from outside | everything: the command line, a starter file, the launcher's own switches |
//! | 2 | the player's hand on the row while "60 fps" is on | the six rows "60 fps" can say, but for ray tracing on a Radeon |
//! | 3 | "60 fps" | those six rows, FSR's version on a Radeon, and without ray tracing what belongs to such a picture |
//! | 4 | the player's files | every row with a line of its own, in F1's file, in the settings or carried over from Classic |
//! | 5 | "Extra fps" | its own switches alone, and none where the row beside it is the player's |
//! | 6 | what a row or a part is by itself | the sets for full cards ([`super::card_sets`]), our own lean defaults ([`super::own_defaults`]) and the rows that are on by themselves among them |
//!
//! "60 fps" goes before the files, for it is one click that stands for six rows the player once set, and writes none of them. "Extra fps" goes behind them,
//! for it never says one of those rows: it adds parts nobody has a line for, and where the player has chosen the thing itself (the samples on slanted
//! surfaces, the model, the far things) his choice is the finer word. The sets for full cards are no row: nothing of what the first five say is in them.
//!
//! One thing goes by no order: where "60 fps" and "Extra fps" are both on and ask for the same thing (a lighter model, simpler far things), the one that gives
//! more frames counts, and never the two added up ([`super::extra_fps::beside_sixty`]). Whoever has both on wants frames.
//!
//! (`give` in [`super::begin`] holds the first line of the table for all of them: what somebody said outside is never written over.)

/// See the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Voice {
    Outside,
    Hand,
    Sixty,
    Files,
    Extra,
    Itself,
}

const ORDER: [Voice; 6] = [Voice::Outside, Voice::Hand, Voice::Sixty, Voice::Files, Voice::Extra, Voice::Itself];

/// The first in the order that says something of a thing; `speaks`: whether that one does. Nobody: it is what it is by itself.
pub(super) fn first(speaks: impl Fn(Voice) -> bool) -> Voice {
    ORDER.into_iter().find(|&voice| speaks(voice)).unwrap_or(Voice::Itself)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_stands_first_is_heard() {
        assert_eq!(first(|_| true), Voice::Outside);
        assert_eq!(first(|_| false), Voice::Itself);
        // Each of them before all behind it.
        for (at, &voice) in ORDER.iter().enumerate() {
            assert_eq!(first(|other| ORDER[at..].contains(&other)), voice);
        }
        assert_eq!(first(|voice| matches!(voice, Voice::Files | Voice::Sixty)), Voice::Sixty, "one click for six rows goes before what they were");
        assert_eq!(first(|voice| matches!(voice, Voice::Files | Voice::Extra)), Voice::Files, "what the player chose himself is the finer word");
    }
}
