//! What gives memory of a Radeon's back (`XIAOHU_NATIVE_RADEON_SAVINGS`, off by itself; `docs/RADEON.md`, "Card memory").
//!
//! The sets that give memory of a full card back are for NVIDIA's cards alone (`begin.rs`, `crate::render`'s `limit.rs`): no Radeon has run one. We have
//! no such card, so which of their parts a Radeon may have is reckoned here from the code and from players' records, and a tester takes them in steps:
//!
//! * `1`: what is chosen once at the start and takes nothing away while the game runs ([`FIRST`]).
//! * `watch`: the same, and the log says which old targets the second step would let go and whether anybody reads one later. None goes ([`WATCH`]).
//! * `2`: the first step, and what gives memory back in play the way every card has it at its last gigabyte, only sooner ([`KEPT`]), and on a card sold
//!   with 12 GB or less old targets nobody can read any more, while the card is short ([`DEAD`]).
//!
//! What of NVIDIA's sets is in no step, and why:
//!
//! * `RAY_NORMALS` does nothing with a Radeon's pack: its six programs are the pack's own, which take a care with their rays that ours do not, and
//!   corners stay (`rays.rs`, `wants_normals`; `renewed.rs`, `finds_normals`).
//! * `FIXED_ROOM_SMALL`: how small the rooms may be was read from logs of an RTX 4070. Its part for heaps is left out on a Radeon by the code itself
//!   (`space.rs`, `heaps_go_but`: `RADEON_KEEPS_HEAPS` goes first), and the rest makes the room for copies of constants 8 MiB where an RX 6700 XT had
//!   14,978 of 15,360 second addresses taken after ten minutes (29 Dec 2026, 4.0.1): that room is what is used once they are all taken.
//! * `SPACE_TIGHT_HEAPS`: what it lets go sooner stays on a Radeon all the same (`RADEON_KEEPS_HEAPS`); what is left of it makes 16 MiB of heaps ahead
//!   and not 32, so more of them are made while a frame is drawn.
//! * `FREE_DEAD_PROACTIVE`, `LAZY_UAV_BIRTH`: they give targets back on a card with room, every 150 frames. The second step lets the same targets go
//!   only when the card is short: that is tried first.
//! * `FG_SPARE_BACK`: it frees what frame generation set aside, in play; no Radeon has generated pictures with this renderer on record.
//! * `CARD_LINE`, `VRAM_PRESSURE`: they can be seen.
use std::path::Path;

pub(super) const SWITCH: &str = "XIAOHU_NATIVE_RADEON_SAVINGS";
/// What [`super::begin`] says beside each variable it gives.
pub(super) const WHY: &str = "what gives memory of a Radeon's back";

/// Chosen at the start, on a card of any size: the buffer for copies of constants is made when the first copy is (32 MiB; at once where it is needed,
/// by the same call as at the start), with rays off the list of their structures is 64 KiB and not 32 MiB (with rays on it is whole, and so is the one
/// the card writes itself, `RADEON_PLACES`), and Windows is asked to take from other programs first (DXGI's reservation, which is no maker's own; it asks
/// nothing on a card of more than 12 GB).
const FIRST: [(&str, &str); 3] = [("XIAOHU_NATIVE_LAZY_COPIES", "1"), ("XIAOHU_NATIVE_RAY_LIST_SHORT", "1"), ("XIAOHU_NATIVE_VRAM_RESERVE", "1")];
/// Lets nothing go: the log says `of N old targets with M MiB no page is left in the engine's pool`, and warns `a dead target is read by` if the rule
/// is wrong about one.
const WATCH: [(&str, &str); 1] = [("XIAOHU_NATIVE_DEAD_BY_PAGES", "watch")];
/// Fewer textures nobody shows are kept, and more of the card stays free. They leave the card as they always do, with their copy in the PC's memory.
const KEPT: [(&str, &str); 2] = [("XIAOHU_NATIVE_KEPT_BY_ROOM", "1"), ("XIAOHU_NATIVE_VRAM_HEADROOM", "1")];
/// Old targets the engine wrote over, or none of whose pages is left, give their memory back while the card is short. Every slot that showed one shows
/// nothing first, as for a texture that was never made, and the memory goes when the card is through with the lists begun before that.
const DEAD: [(&str, &str); 2] = [("XIAOHU_NATIVE_FREE_DEAD_TARGETS", "1"), ("XIAOHU_NATIVE_DEAD_BY_PAGES", "1")];
/// Cards sold with 12 GB show less than this (`limit.rs`, `ALL_BELOW`): [`DEAD`] is for those and smaller ones, as on NVIDIA's.
const DEAD_BELOW: u64 = 25 << 29;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    First,
    Watch,
    Second,
}

/// What the switch says. None: off, or a word it does not know.
fn step_of(said: &str) -> Option<Step> {
    match said.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "yes" | "true" => Some(Step::First),
        "watch" => Some(Step::Watch),
        "2" => Some(Step::Second),
        _ => None,
    }
}

fn is_off(said: &str) -> bool {
    ["", "0", "off", "no", "false"].contains(&said.trim().to_ascii_lowercase().as_str())
}

/// What a start knows of the card that will draw.
#[derive(Clone, Copy, Debug)]
struct Card<'a> {
    name: Option<&'a str>,
    /// Its bytes, or those of the player's limit (0: nobody knows).
    bytes: u64,
    /// Ray tracing is asked for at this start.
    rays: bool,
    wine: bool,
}

/// The first digit of the model of an RX card ("AMD Radeon RX 7600 XT": 7). None: another maker's, or one inside a processor.
fn rx_of(name: &str) -> Option<u8> {
    let letters = super::rig::letters_and_digits(name);
    if !letters.split_whitespace().any(|word| word == "RADEON") {
        return None;
    }
    let model = letters.split_whitespace().skip_while(|word| *word != "RX").nth(1)?.trim_end_matches(['M', 'S']);
    (model.len() == 4 && model.bytes().all(|b| b.is_ascii_digit())).then(|| model.as_bytes()[0] - b'0')
}

fn is_a_radeon(name: &str) -> bool {
    super::rig::letters_and_digits(name).split_whitespace().any(|word| word == "RADEON")
}

/// The variables a start gets, and why some of what was asked for is held back, if it is.
fn chosen(step: Step, card: Card) -> (Vec<(&'static str, &'static str)>, Option<&'static str>) {
    let Some(name) = card.name.filter(|name| is_a_radeon(name)) else { return (Vec::new(), Some("it is for a Radeon")) };
    if card.wine {
        // (`RADEON_KEEPS_HEAPS` and what Windows says of the card's memory are for Windows alone, and nobody has looked at the rest there.)
        return (Vec::new(), Some("not under Wine: nobody has looked there"));
    }
    let mut parts = FIRST.to_vec();
    let held = match step {
        Step::First => None,
        Step::Watch => {
            parts.extend(WATCH);
            None
        }
        Step::Second => match rx_of(name) {
            None => Some("the second step is for a Radeon RX: one inside a processor shares the PC's memory"),
            // (Three of three such cards were lost with rays and none without, and why is not known: nothing that moves memory in play is added there.)
            Some(9) if card.rays => Some("the second step is not for an RX 9000 with ray tracing on: what stops such a card there is not known"),
            Some(_) => {
                parts.extend(KEPT);
                if card.bytes != 0 && card.bytes < DEAD_BELOW {
                    parts.extend(DEAD);
                    None
                } else {
                    Some("old targets stay on a card of more than 12 GB, as on NVIDIA's")
                }
            }
        },
    };
    (parts, held)
}

/// The card's bytes under the limit a variable says.
fn limited(memory: u64, budget_mb: Option<&str>) -> u64 {
    match budget_mb.and_then(|said| said.trim().parse::<u64>().ok()).filter(|&mib| mib > 0) {
        Some(mib) if memory > 0 => memory.min(mib << 20),
        Some(mib) => mib << 20,
        None => memory,
    }
}

/// What this start gets: nothing without the switch, and nothing is read for it then. ([`super::begin`] gives each where nobody has said a word of it
/// outside, so a part's own switch goes first.)
pub(super) fn at_the_start(settings: &Path) -> Vec<(&'static str, &'static str)> {
    let Some(said) = std::env::var(SWITCH).ok().filter(|said| !said.trim().is_empty()) else { return Vec::new() };
    let Some(step) = step_of(&said) else {
        if !is_off(&said) {
            tracing::warn!("menu: {SWITCH} is `1`, `watch` or `2`: nothing is on");
        }
        return Vec::new();
    };
    let there = crate::settings::before_load(settings, |_| false);
    let bytes = limited(there.memory, std::env::var("XIAOHU_NATIVE_CARD_BUDGET_MB").ok().as_deref());
    let (parts, held) = chosen(step, Card { name: there.card.as_deref(), bytes, rays: there.rays, wine: crate::panels::on_wine() });
    let names: Vec<String> = parts.iter().map(|(name, value)| format!("{}={value}", name.trim_start_matches("XIAOHU_NATIVE_"))).collect();
    tracing::info!(
        "menu: {SWITCH}={} on {} ({} MiB, ray tracing asked for: {}): {}{} (a part's own switch goes first; each says in the log what it did)",
        said.trim(),
        there.card.as_deref().unwrap_or("a card nobody knows"),
        bytes >> 20,
        there.rays,
        if names.is_empty() { "nothing".to_owned() } else { names.join(", ") },
        held.map_or(String::new(), |why| format!("; {why}")),
    );
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;

    fn card(name: &str, mib: u64, rays: bool) -> Card<'_> {
        Card { name: Some(name), bytes: mib * MIB, rays, wine: false }
    }

    fn names(step: Step, card: Card) -> Vec<&'static str> {
        chosen(step, card).0.into_iter().map(|(name, _)| name.trim_start_matches("XIAOHU_NATIVE_")).collect()
    }

    #[test]
    fn it_is_off_by_itself_and_knows_three_words() {
        if std::env::var_os(SWITCH).is_none() {
            assert!(at_the_start(Path::new("nowhere")).is_empty());
        }
        assert_eq!(["1", " on ", "watch", "WATCH", "2"].map(step_of), [Some(Step::First), Some(Step::First), Some(Step::Watch), Some(Step::Watch), Some(Step::Second)]);
        assert_eq!(["0", "off", "", "3", "all"].map(step_of), [None; 5]);
        assert!(is_off("0") && is_off(" Off ") && !is_off("3"));
    }

    #[test]
    fn the_first_step_takes_nothing_away_in_play_and_is_for_every_radeon() {
        let first = ["LAZY_COPIES", "RAY_LIST_SHORT", "VRAM_RESERVE"];
        for (name, mib) in [("AMD Radeon RX 7600", 8_176), ("AMD Radeon RX 6700 XT", 12_272), ("AMD Radeon RX 9070 XT", 16_304), ("AMD Radeon(TM) 780M Graphics", 8_192)] {
            for rays in [false, true] {
                assert_eq!(names(Step::First, card(name, mib, rays)), first, "{name}");
                assert_eq!(chosen(Step::First, card(name, mib, rays)).1, None);
            }
        }
        // Watching lets nothing go either: it only says what would.
        assert_eq!(chosen(Step::Watch, card("AMD Radeon RX 7600", 8_176, false)).0[3], ("XIAOHU_NATIVE_DEAD_BY_PAGES", "watch"));
        assert_eq!(names(Step::Watch, card("AMD Radeon RX 7600", 8_176, false)).len(), 4);
    }

    #[test]
    fn the_second_step_goes_by_the_size_of_the_card() {
        let kept = ["KEPT_BY_ROOM", "VRAM_HEADROOM"];
        let dead = ["FREE_DEAD_TARGETS", "DEAD_BY_PAGES"];
        for (name, mib, old_go) in [("AMD Radeon RX 7600", 8_176, true), ("AMD Radeon RX 6700 XT", 12_272, true), ("AMD Radeon RX 6950 XT", 16_337, false), ("AMD Radeon RX 9070 XT", 16_304, false)] {
            let got = names(Step::Second, card(name, mib, false));
            assert!(kept.iter().all(|part| got.contains(part)), "{name}");
            assert_eq!(dead.iter().all(|part| got.contains(part)), old_go, "{name}");
            assert_eq!(dead.iter().any(|part| got.contains(part)), old_go, "{name}");
        }
        // Held to 8 GB, a card of 16 has what one of 8 has; and where nobody knows the size, old targets stay.
        assert_eq!(limited(16_337 * MIB, Some("8192")), 8_192 * MIB);
        assert_eq!(limited(16_337 * MIB, Some("")), 16_337 * MIB);
        assert!(!names(Step::Second, card("AMD Radeon RX 7600", 0, false)).contains(&"FREE_DEAD_TARGETS"));
        // They go in the form that waits for a short card, and not in the one that says only what would.
        assert!(chosen(Step::Second, card("AMD Radeon RX 7600", 8_176, false)).0.contains(&("XIAOHU_NATIVE_DEAD_BY_PAGES", "1")));
    }

    #[test]
    fn what_could_stop_a_card_is_held_back() {
        // An RX 9000 with rays has the first step alone, whatever is asked for; without rays, and an RX 6000 or 7000 with them, the second too.
        for name in ["AMD Radeon RX 9070 XT", "AMD Radeon RX 9060 XT", "AMD Radeon RX 9070"] {
            let (parts, held) = chosen(Step::Second, card(name, 16_304, true));
            assert_eq!((parts.len(), held.is_some()), (FIRST.len(), true), "{name}");
            assert!(names(Step::Second, card(name, 16_304, false)).contains(&"KEPT_BY_ROOM"), "{name}");
        }
        assert!(names(Step::Second, card("AMD Radeon RX 6950 XT", 16_337, true)).contains(&"KEPT_BY_ROOM"));
        assert!(names(Step::Second, card("AMD Radeon RX 7800 XT", 16_300, true)).contains(&"VRAM_HEADROOM"));
        // One inside a processor: the first step alone.
        for name in ["AMD Radeon(TM) Graphics", "AMD Radeon(TM) 780M Graphics"] {
            assert_eq!(names(Step::Second, card(name, 8_192, false)).len(), FIRST.len(), "{name}");
        }
        // Another maker's card, one nobody knows, and Wine: nothing at all.
        for step in [Step::First, Step::Watch, Step::Second] {
            assert!(names(step, card("NVIDIA GeForce RTX 4060", 8_188, false)).is_empty());
            assert!(names(step, card("Intel(R) Arc(TM) B580 Graphics", 12_216, false)).is_empty());
            assert!(chosen(step, Card { name: None, bytes: 8_176 * MIB, rays: false, wine: false }).0.is_empty());
            assert!(chosen(step, Card { wine: true, ..card("AMD Radeon RX 7600", 8_176, false) }).0.is_empty());
        }
        // In no step: what does nothing on a Radeon, what was sized on another maker's card, what gives back on a card with room, and what is seen.
        let all = names(Step::Second, card("AMD Radeon RX 7600", 8_176, false));
        for other in ["RAY_NORMALS", "FIXED_ROOM_SMALL", "SPACE_TIGHT_HEAPS", "FREE_DEAD_PROACTIVE", "LAZY_UAV_BIRTH", "FG_SPARE_BACK", "CARD_LINE", "VRAM_PRESSURE", "CARD_SET", "TARGET_ALIASING"] {
            assert!(!all.contains(&other), "{other}");
        }
    }

    #[test]
    fn an_rx_is_known_by_its_name() {
        assert_eq!(["AMD Radeon RX 6700 XT", "AMD Radeon RX 7900 XTX", "AMD Radeon RX 9060 XT", "AMD Radeon RX 7600M XT", "Radeon RX 5700 XT"].map(rx_of), [Some(6), Some(7), Some(9), Some(7), Some(5)]);
        assert_eq!(["AMD Radeon(TM) Graphics", "NVIDIA GeForce RTX 4070", "AMD Radeon RX Vega 64", ""].map(rx_of), [None; 4]);
        assert!(is_a_radeon("AMD Radeon(TM) Graphics") && !is_a_radeon("NVIDIA GeForce RTX 4070"));
    }
}
