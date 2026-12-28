//! `XIAOHU_SECOND_QUEUE` (alias `VICTORY_SECOND_QUEUE`): the title's compute on a queue of the card
//! of its own, beside its draws, with what belongs to it. One switch over four ([`PARTS`]).
//!
//! - unset, `auto`: on an NVIDIA card with 10 GB or more, where nothing speaks against it ([`Why`]).
//! - `1`: on any card, for trying. `0`: never.
//!
//! On an RTX 4070 (16 threads, ray tracing, DLSS 2x, turning on the spot, 27 Dec 2026) the queue
//! took 1.24 ms off a frame of 22, letting pooled textures go within a call 0.32 and the builds of
//! the ray tracing structures beside the draws 0.31. AMD's and Intel's cards have not been measured,
//! nor NVIDIA's with less memory, nor anything under Wine.
//!
//! `XIAOHU_RADEON_TRIES=1` (alias `VICTORY_RADEON_TRIES`, off by default) goes with `auto` on a
//! Radeon: nobody has measured one, so it finds out itself ([`Why::Tries`]). `here`: any card.
//!
//! It only fills in switches that are not set, as [`crate::few_cores_set`] does. Where the player
//! has another switch that orders the card's work, or has turned a piece of it off, it sets none:
//! the three others are nothing without the queue.
//!
//! If the card is lost while the second queue is there, that is written down
//! (`xiaohu_gpu::dred_after_hang`), and `auto` leaves it off on this PC for as long as the version
//! is the same.

use xiaohu_core::switch::{on_off, unquoted};

const SWITCH: &str = "XIAOHU_SECOND_QUEUE";
const ALIAS: &str = "VICTORY_SECOND_QUEUE";

/// What it is where nobody has said anything. `Asked::Never` here turns the default back.
const BY_ITSELF: Asked = Asked::Auto;

const PARTS: [(&str, &str); 4] = [
    ("XIAOHU_QUEUE_BESIDE", "1"),
    ("XIAOHU_LET_GO_JOINED", "1"),
    // (Nothing without ray tracing.)
    ("XIAOHU_BUILDS_BESIDE", "1"),
    ("XIAOHU_CLEAR_BARS_ONLY", "1"),
];

/// What is set where the card is to find out itself ([`Why::Tries`]).
const TRIED: [(&str, &str); 2] = [("XIAOHU_QUEUE_BESIDE", "1"), ("XIAOHU_TUNE", "1")];
/// The tuner's name for it (`xiaohu_gpu::tuner`).
const TRIED_AS: &str = "two_queues";

/// Other ways to order the card's work. On, in whatever form, they win.
const RIVALS: [&str; 4] =
    ["XIAOHU_LANES", "XIAOHU_BARRIER_DIRTY_STAGES", "XIAOHU_SCOPED_BARRIERS", "XIAOHU_ONE_QUEUE"];
/// What the second queue is made of. Off by the player's word, there is none.
const NEEDS: [&str; 4] =
    ["XIAOHU_QUEUE_BESIDE", "XIAOHU_NATIVE_COMPUTE_QUEUE", "XIAOHU_TITLE_ASYNC_COMPUTE", "XIAOHU_ASYNC_COMPUTE"];

/// A card of 10 GB says some 10,050 MB, one of 8 GB at most 8,200.
const LEAST_MB: u64 = 9_500;

/// The card the game takes, as far as this goes by it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Card {
    pub nvidia: bool,
    pub radeon: bool,
    /// Of the GeForce GTX kind: no ray tracing, and an older way to share the card out.
    pub gtx: bool,
    pub memory_mb: u64,
}

/// Why it is as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Why {
    Set,
    /// `auto` with `XIAOHU_RADEON_TRIES`: it is there, unused at first, and the tuner turns it on and off by
    /// turns while somebody plays, and leaves it on only where it is faster.
    Tries,
    /// That, and an earlier run has found that it is not, or went down with it.
    Settled,
    /// `auto`, and the card is not one it was measured for.
    Card,
    /// `auto`, under Wine.
    Wine,
    /// `auto`, and with this version the card was lost while the second queue was there.
    Hang,
    /// The player's own switch says otherwise.
    Other(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Never,
    Auto,
    Always,
}

/// `None`: not a value it takes.
fn asked(value: Option<&str>) -> Option<Asked> {
    let Some(value) = value.map(|v| unquoted(v.trim()).trim()).filter(|v| !v.is_empty()) else {
        return Some(BY_ITSELF);
    };
    match on_off(value) {
        Some(true) => Some(Asked::Always),
        Some(false) => Some(Asked::Never),
        None => value.eq_ignore_ascii_case("auto").then_some(Asked::Auto),
    }
}

/// What a switch holds, under either prefix; the alias counts where the other is blank.
fn either(name: &str, value: impl Fn(&str) -> Option<String>) -> Option<String> {
    value(name).or_else(|| value(&name.replacen("XIAOHU_", "VICTORY_", 1)))
}

fn is_off(value: &str) -> bool {
    on_off(unquoted(value.trim())) == Some(false)
}

/// Whether it is there. `value`: what a switch holds, blank counting as nothing.
fn decide(always: bool, card: Card, wine: bool, hung: bool, value: impl Fn(&str) -> Option<String>) -> Why {
    if let Some(name) = RIVALS.into_iter().find(|name| either(name, &value).is_some_and(|v| !is_off(&v))) {
        return Why::Other(name);
    }
    if let Some(name) = NEEDS.into_iter().find(|name| either(name, &value).is_some_and(|v| is_off(&v))) {
        return Why::Other(name);
    }
    if always {
        Why::Set
    } else if !card.nvidia || card.gtx || card.memory_mb < LEAST_MB {
        Why::Card
    } else if wine {
        Why::Wine
    } else if hung {
        Why::Hang
    } else {
        Why::Set
    }
}

/// `why`, where the card may find out itself (`may`).
fn tried(why: Why, may: bool, hung: bool, settled: bool, tuner_off: bool) -> Why {
    match why {
        Why::Card | Why::Set if !may => why,
        Why::Card | Why::Set if hung => Why::Hang,
        Why::Card | Why::Set if settled => Why::Settled,
        Why::Card | Why::Set if tuner_off => Why::Other("XIAOHU_TUNE"),
        Why::Card | Why::Set => Why::Tries,
        // (Wine, a lost card, another switch.)
        _ => why,
    }
}

/// What [`apply`] did, for [`Applied::report`] once logging runs.
pub(crate) struct Applied {
    asked: Option<Asked>,
    why: Why,
    card: Card,
    set: Vec<(&'static str, &'static str)>,
    kept: Vec<&'static str>,
}

/// Sets the parts where they belong. `None`: turned off.
///
/// # Safety
/// Must be called on the main thread before any other thread exists and before
/// anything reads the switches.
pub(crate) unsafe fn apply(card: Card) -> Option<Applied> {
    use crate::few_cores_set::value;
    use xiaohu_core::queue_beside::{Tries, tries};
    let said = value(SWITCH).or_else(|| value(ALIAS));
    let asked = asked(said.as_deref());
    if asked == Some(Asked::Never) {
        return None;
    }
    let folder = xiaohu_core::config::Config::load().ok().map(|config| config.data_dir);
    let hung = folder.as_deref().is_some_and(xiaohu_gpu::dred_after_hang::second_queue_hung);
    let mut why = decide(asked == Some(Asked::Always), card, xiaohu_gpu::on_wine(), hung, value);
    if asked != Some(Asked::Always) {
        let may = match tries() {
            Tries::No => false,
            Tries::Radeon => card.radeon,
            Tries::Here => true,
        };
        let settled = folder.as_deref().is_some_and(|folder| xiaohu_gpu::tuner::settled_against(folder, TRIED_AS));
        let tuner_off = either("XIAOHU_TUNE", value).is_some_and(|v| is_off(&v));
        why = tried(why, may, hung, settled, tuner_off);
    }
    let parts: &[_] = match why {
        Why::Set => &PARTS,
        Why::Tries => &TRIED,
        _ => &[],
    };
    let (set, kept) = crate::few_cores_set::not_set(parts, |name| value(name).is_some());
    // SAFETY: the caller guarantees a single-threaded start.
    unsafe { crate::few_cores_set::fill(&set) };
    Some(Applied { asked, why, card, set, kept })
}

impl Applied {
    /// One line, so that a log says what a run was with.
    pub(crate) fn report(&self) {
        if self.asked.is_none() {
            tracing::warn!("{SWITCH}: not a value it takes (0, 1 or auto); as with auto");
        }
        let Card { nvidia, gtx, memory_mb, .. } = self.card;
        match &self.why {
            Why::Set => {
                let set = self.set.iter().map(|(name, v)| format!("{name}={v}")).collect::<Vec<_>>().join(" ");
                tracing::info!(set = %set, kept = ?self.kept, "second queue ({SWITCH}): on");
            }
            Why::Tries => {
                tracing::info!(kept = ?self.kept, "second queue ({SWITCH}): tried by turns while you play, and kept where it is faster (XIAOHU_RADEON_TRIES)");
            }
            Why::Settled => tracing::info!(
                "second queue ({SWITCH}): off, this PC has found it no faster, or went down with it (tuned-for-this-pc.txt in the data folder)"
            ),
            Why::Card => tracing::info!(nvidia, gtx, memory_mb, "second queue ({SWITCH}): off, not measured on such a card"),
            Why::Wine => tracing::info!("second queue ({SWITCH}): off, not measured under Wine"),
            Why::Hang => tracing::warn!(
                "second queue ({SWITCH}): off, because the card was lost while it was on, with this version; {SWITCH}=1 turns it on all the same"
            ),
            Why::Other(name) => tracing::info!(name, "second queue ({SWITCH}): off, another switch says so"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: Card = Card { nvidia: true, radeon: false, gtx: false, memory_mb: 11_994 };

    #[test]
    fn a_radeon_tries_it_only_where_nothing_was_found_against_it() {
        let on = |why| tried(why, true, false, false, false);
        assert_eq!((on(Why::Card), on(Why::Set)), (Why::Tries, Why::Tries));
        assert_eq!((on(Why::Wine), on(Why::Other("XIAOHU_LANES"))), (Why::Wine, Why::Other("XIAOHU_LANES")));
        assert_eq!(tried(Why::Card, false, false, false, false), Why::Card, "not asked for");
        assert_eq!(tried(Why::Card, true, true, false, false), Why::Hang);
        assert_eq!(tried(Why::Card, true, false, true, false), Why::Settled);
        assert_eq!(tried(Why::Card, true, false, false, true), Why::Other("XIAOHU_TUNE"));
    }

    fn with(set: &[(&str, &str)], always: bool, card: Card) -> Why {
        decide(always, card, false, false, |name| {
            set.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned())
        })
    }

    #[test]
    fn unset_is_the_default_and_the_words_are_taken() {
        for (text, want) in [
            (None, Some(BY_ITSELF)),
            (Some(" "), Some(BY_ITSELF)),
            (Some("\"Auto\""), Some(Asked::Auto)),
            (Some("0"), Some(Asked::Never)),
            (Some("off"), Some(Asked::Never)),
            (Some(" On "), Some(Asked::Always)),
            (Some("beside"), None),
        ] {
            assert_eq!(asked(text), want, "{text:?}");
        }
    }

    #[test]
    fn by_itself_only_on_the_cards_it_was_measured_for() {
        assert_eq!(with(&[], false, GOOD), Why::Set);
        assert_eq!(with(&[], false, Card { memory_mb: 10_053, ..GOOD }), Why::Set, "10 GB");
        for card in [
            Card { memory_mb: 8_188, ..GOOD },
            Card { nvidia: false, memory_mb: 16_384, ..GOOD },
            Card { gtx: true, ..GOOD },
            Card::default(),
        ] {
            assert_eq!(with(&[], false, card), Why::Card, "{card:?}");
            assert_eq!(with(&[], true, card), Why::Set, "asked for: {card:?}");
        }
        assert_eq!(decide(false, GOOD, true, false, |_| None), Why::Wine);
        assert_eq!(decide(false, GOOD, false, true, |_| None), Why::Hang);
        assert_eq!(decide(true, GOOD, true, true, |_| None), Why::Set, "asked for");
    }

    #[test]
    fn another_word_on_the_order_of_the_cards_work_wins() {
        for always in [false, true] {
            for (name, v) in [
                ("XIAOHU_LANES", "normal"),
                ("VICTORY_SCOPED_BARRIERS", "1"),
                ("XIAOHU_BARRIER_DIRTY_STAGES", "on"),
                ("XIAOHU_ONE_QUEUE", "1"),
                ("XIAOHU_QUEUE_BESIDE", "0"),
                ("VICTORY_QUEUE_BESIDE", "off"),
                ("XIAOHU_NATIVE_COMPUTE_QUEUE", "0"),
                ("XIAOHU_TITLE_ASYNC_COMPUTE", "0"),
                ("XIAOHU_ASYNC_COMPUTE", "0"),
            ] {
                assert!(matches!(with(&[(name, v)], always, GOOD), Why::Other(_)), "{name}={v}");
            }
            for (name, v) in [("XIAOHU_LANES", "0"), ("XIAOHU_ONE_QUEUE", "off"), ("XIAOHU_QUEUE_BESIDE", "normal"), ("XIAOHU_NATIVE_COMPUTE_QUEUE", "1")] {
                assert_eq!(with(&[(name, v)], always, GOOD), Why::Set, "{name}={v}");
            }
        }
    }

    #[test]
    fn a_part_the_player_set_stays() {
        let (set, kept) = crate::few_cores_set::not_set(&PARTS, |name| name == "VICTORY_LET_GO_JOINED");
        assert_eq!(kept, ["XIAOHU_LET_GO_JOINED"]);
        assert_eq!(set.len(), PARTS.len() - 1);
        assert_eq!(set[0], ("XIAOHU_QUEUE_BESIDE", "1"));
        assert!(PARTS.iter().all(|(name, _)| *name != SWITCH));
    }
}
