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
//! `XIAOHU_SECOND_QUEUE_SMALL` (alias `VICTORY_SECOND_QUEUE_SMALL`, off by default) lets `auto` take
//! NVIDIA's cards of 8 GB too, all of it (`1`) or only what needs no queue (`pool`, [`Small`]).
//! They share the pool of render targets, as the 12 GB card did in the runs above.
//!
//! It only fills in switches that are not set, as [`crate::few_cores_set`] does. Where the player
//! has another switch that orders the card's work, or has turned a piece of it off, it sets none:
//! the three others are nothing without the queue.
//!
//! It costs the processor: with it 14 of the 20 submissions of a frame are the title's compute, at 0.13 to
//! 0.35 ms each (a player's Ryzen 7 5700X with an RTX 4070, 29 Dec 2026, with a third to a half of the card's
//! time idle). `XIAOHU_SECOND_QUEUE_BY_PROCESSOR=1` (alias `VICTORY_SECOND_QUEUE_BY_PROCESSOR`, off until a run
//! has shown it) leaves it out under `auto` where the processor is what is short ([`Why::Processor`]). An
//! NVIDIA card keeps the fewer calls of [`POOLED`] then: they need no queue, and each is work for the processor.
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
/// What is set where only the calls that let pooled textures go are to be fewer ([`Why::Pool`]).
const POOLED: [(&str, &str); 1] = [("XIAOHU_LET_GO_JOINED", "1")];
/// Whether `auto` goes by the processor too: by [`WEAK`], the launcher's preset for a processor that held the
/// last session back. Not by the number of cores: six of them beside a slow card wait for the card.
const BY_PROCESSOR: &str = "XIAOHU_SECOND_QUEUE_BY_PROCESSOR";
const WEAK: &str = "XIAOHU_WEAK_CPU";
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
/// With [`Small`]: the cards of 8 GB (they say some 8,000 MB), none of 6.
const LEAST_SMALL_MB: u64 = 7_500;

const SMALL_SWITCH: &str = "XIAOHU_SECOND_QUEUE_SMALL";

/// What `auto` does on an NVIDIA card under [`LEAST_MB`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Small {
    /// Nothing, as ever.
    No,
    /// [`POOLED`] alone, without a second queue.
    Pool,
    /// [`PARTS`], as on the larger ones.
    Queue,
}

/// Whatever it does not know is no.
fn small(value: Option<&str>) -> Small {
    let value = value.map_or("", |v| unquoted(v.trim()).trim());
    match on_off(value) {
        Some(true) => Small::Queue,
        None if value.eq_ignore_ascii_case("pool") => Small::Pool,
        _ => Small::No,
    }
}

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
    /// `auto` on a card of 8 GB with `XIAOHU_SECOND_QUEUE_SMALL=pool`: [`POOLED`] and no queue.
    Pool,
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
    /// `auto` with `XIAOHU_SECOND_QUEUE_BY_PROCESSOR`: the processor is what the frame waits for, not the card.
    /// No queue, and [`POOLED`] as [`PARTS`] had it (not on a Radeon: [`TRIED`] has it not).
    Processor,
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

fn is_on(value: &str) -> bool {
    on_off(unquoted(value.trim())) == Some(true)
}

/// `why`, where it is also asked whether the processor is short.
/// Leaves [`Why::Pool`] alone: joining let-go barriers uses no second queue.
fn spared(why: Why, value: impl Fn(&str) -> Option<String>) -> Why {
    let on = |name| either(name, &value).is_some_and(|v| is_on(&v));
    if matches!(why, Why::Set | Why::Tries) && on(BY_PROCESSOR) && on(WEAK) { Why::Processor } else { why }
}

/// Whether it is there. `value`: what a switch holds, blank counting as nothing.
fn decide(always: bool, card: Card, wine: bool, hung: bool, value: impl Fn(&str) -> Option<String>) -> Why {
    let small = small(either(SMALL_SWITCH, &value).as_deref());
    let least = if small == Small::No { LEAST_MB } else { LEAST_SMALL_MB };
    if let Some(name) = RIVALS.into_iter().find(|name| either(name, &value).is_some_and(|v| !is_off(&v))) {
        return Why::Other(name);
    }
    if let Some(name) = NEEDS.into_iter().find(|name| either(name, &value).is_some_and(|v| is_off(&v))) {
        return Why::Other(name);
    }
    if always {
        Why::Set
    } else if !card.nvidia || card.gtx || card.memory_mb < least {
        Why::Card
    } else if wine {
        Why::Wine
    } else if hung {
        Why::Hang
    } else if small == Small::Pool && card.memory_mb < LEAST_MB {
        Why::Pool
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
        // (Wine, a lost card, another switch, the pool alone.)
        _ => why,
    }
}

/// What is set for `why`.
fn parts_of(why: &Why, nvidia: bool) -> &'static [(&'static str, &'static str)] {
    match why {
        Why::Set => &PARTS,
        Why::Pool => &POOLED,
        Why::Processor if nvidia => &POOLED,
        Why::Tries => &TRIED,
        _ => &[],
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
        why = spared(why, value);
    }
    let parts = parts_of(&why, card.nvidia);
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
            Why::Pool => {
                let set = self.set.iter().map(|(name, v)| format!("{name}={v}")).collect::<Vec<_>>().join(" ");
                tracing::info!(memory_mb, set = %set, kept = ?self.kept, "second queue ({SWITCH}): off, only fewer calls for the shared pool ({SMALL_SWITCH}=pool)");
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
            Why::Processor => {
                let set = self.set.iter().map(|(name, v)| format!("{name}={v}")).collect::<Vec<_>>().join(" ");
                tracing::info!(set = %set, kept = ?self.kept, "second queue ({SWITCH}): off, the processor is short and not the card ({BY_PROCESSOR})");
            }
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
    fn a_card_of_8_gb_is_taken_only_where_that_is_asked_for() {
        let of = |memory_mb| Card { memory_mb, ..GOOD };
        for off in ["0", "off", " ", "queue"] {
            assert_eq!(with(&[(SMALL_SWITCH, off)], false, of(8_188)), Why::Card, "{off:?}");
        }
        for (v, want) in [("1", Why::Set), (" \"On\" ", Why::Set), ("Pool", Why::Pool)] {
            let on = |always, card| with(&[(SMALL_SWITCH, v)], always, card);
            assert_eq!([on(false, of(7_982)), on(false, of(8_188))], [want.clone(), want], "{v:?}");
            assert_eq!(on(false, of(6_144)), Why::Card, "6 GB: {v:?}");
            assert_eq!(on(false, GOOD), Why::Set, "the larger cards stay as they are: {v:?}");
            assert_eq!(on(true, of(8_188)), Why::Set, "XIAOHU_SECOND_QUEUE=1: {v:?}");
            assert_eq!(on(false, Card { nvidia: false, radeon: true, ..of(8_188) }), Why::Card);
            assert_eq!(on(false, Card { gtx: true, ..of(8_188) }), Why::Card);
            let hung = decide(false, of(8_188), false, true, |name| (name == SMALL_SWITCH).then(|| v.to_owned()));
            assert_eq!(hung, Why::Hang, "{v:?}");
        }
        assert_eq!(with(&[("VICTORY_SECOND_QUEUE_SMALL", "pool")], false, of(8_188)), Why::Pool);
        let one = [(SMALL_SWITCH, "1"), ("XIAOHU_ONE_QUEUE", "1")];
        assert_eq!(with(&one, false, of(8_188)), Why::Other("XIAOHU_ONE_QUEUE"));
        assert!(POOLED.iter().all(|part| PARTS.contains(part)));
    }

    #[test]
    fn a_short_processor_does_without_it_only_when_asked_to() {
        let at = |why, set: &[(&str, &str)]| {
            spared(why, |name| set.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned()))
        };
        let (asked, weak) = (("XIAOHU_SECOND_QUEUE_BY_PROCESSOR", "1"), ("XIAOHU_WEAK_CPU", "1"));
        assert_eq!(at(Why::Set, &[]), Why::Set, "nobody asked");
        assert_eq!(at(Why::Set, &[weak]), Why::Set, "the preset alone changes nothing");
        assert_eq!(at(Why::Set, &[asked]), Why::Set, "the processor is not short");
        assert_eq!(at(Why::Set, &[(BY_PROCESSOR, "0"), weak]), Why::Set);
        assert_eq!(at(Why::Set, &[asked, (WEAK, "off")]), Why::Set);
        assert_eq!(at(Why::Set, &[asked, weak]), Why::Processor);
        assert_eq!(at(Why::Tries, &[asked, weak]), Why::Processor, "Radeon tuner skipped when processor is short");
        assert_eq!(at(Why::Pool, &[asked, weak]), Why::Pool, "pool-only mode uses no second queue");
        let older = [("VICTORY_SECOND_QUEUE_BY_PROCESSOR", " on "), ("VICTORY_WEAK_CPU", "\"1\"")];
        assert_eq!(at(Why::Set, &older), Why::Processor, "under the older names");
        // 8 GB card with SMALL=1 still yields to a short processor; SMALL=pool stays Why::Pool.
        let small8 = Card { memory_mb: 8_188, ..GOOD };
        let both_q = [(SMALL_SWITCH, "1"), asked, weak];
        assert_eq!(at(with(&both_q, false, small8), &both_q), Why::Processor);
        let both_p = [(SMALL_SWITCH, "pool"), asked, weak];
        assert_eq!(at(with(&both_p, false, small8), &both_p), Why::Pool);
        for why in [Why::Card, Why::Wine, Why::Hang, Why::Settled, Why::Other("XIAOHU_LANES")] {
            assert_eq!(at(why.clone(), &[asked, weak]), why);
        }
        assert_eq!(tried(Why::Processor, true, false, false, false), Why::Processor);
        // Without the queue the calls stay as few as they were with it; a Radeon had none of that.
        assert_eq!(parts_of(&Why::Processor, true), &POOLED);
        assert!(parts_of(&Why::Processor, false).is_empty());
        assert_eq!((parts_of(&Why::Set, true), parts_of(&Why::Pool, true)), (&PARTS[..], &POOLED[..]));
        assert_eq!(parts_of(&Why::Tries, false), &TRIED);
        assert!(parts_of(&Why::Card, true).is_empty());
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
