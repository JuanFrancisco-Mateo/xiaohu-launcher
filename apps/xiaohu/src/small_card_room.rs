//! Room on cards of 6 and 8 GB, all of it behind one switch:
//! `XIAOHU_SMALL_CARD_ROOM=1` (alias `VICTORY_SMALL_CARD_ROOM`), off until its run.
//! One part is on there by itself, as it takes nothing from anybody: no second copy
//! of a depth texture before a shader writes one ([`BY_ITSELF`]). `0` leaves it out too.
//!
//! What it goes by, counted in players' logs of two such cards (an RTX 5060 and an
//! RTX 3070, 3,300 looks of 5 s in the world) and in runs of a larger card told to
//! have 8 GB:
//! - the title's pool of streamed memory, held to 2,500 MB on them, refused loads in
//!   78 to 98 of 100 looks, and textures are thinned by one to two levels for it. With
//!   4,000 MB it refused none, and the frame rate was the same;
//! - with the pool that much larger the card was full: frame generation stood aside
//!   for want of memory in 21 to 41 of 100 looks, and half the frames were shown;
//! - to come under the card's target again, 15,000 to 106,000 textures a minute were
//!   thrown away that the title had let go and often asks for again;
//! - meanwhile some 500 MB of the card held nothing: 330 MB are small copies rounded
//!   up to 64 KiB, 160 MB second copies of depth textures that no shader writes.
//!
//! So this gives back what holds nothing, counts what is to stay free once, and lets
//! the title's pool rise into the room, as long as it is there. The picture loses
//! nothing by any of it. Each is a switch of its own as well, and one the player has
//! set stays as it was set.
//!
//! Larger cards have a switch of their own, `XIAOHU_CARD_ROOM=1` ([`LARGER_SETS`]), off
//! until its run: what of the above holds nothing there either, and memory kept in case.

use std::collections::BTreeMap;

use crate::saved_framegen::{is_on, said};

const SWITCH: &str = "XIAOHU_SMALL_CARD_ROOM";

/// Cards of 6 and 8 GB, by their own memory in MB as Windows gives it (as
/// `CARDS_6_8_GB_MB` in `xiaohu-gpu`'s `cardmem.rs`).
const CARDS_MB: std::ops::Range<u64> = 5_632..8_704;

/// Whose cards a part is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum For {
    All,
    Nvidia,
}

/// What is set to 1.
const SETS: [(&str, For); 8] = [
    // What is to stay free on the card is counted once: 290 to 350 MB more to use.
    ("XIAOHU_CARD_COUNT_ONCE", For::All),
    // No second copy of a depth texture before a shader writes one: 160 MB.
    ("XIAOHU_LAZY_DEPTH_TWINS", For::All),
    // Small copies lie close together: 330 MB. It has run on NVIDIA's cards alone.
    // AMD's under 10 GB put four of them into what their driver gives one
    // (`XIAOHU_PACK_COPIES`), and each still takes 64 KiB: with a driver that has tight
    // alignment there is as much to be had there, once a player has tried it.
    ("XIAOHU_SMALL_COPY_PACK", For::Nvidia),
    // What DLSS takes for itself, 350 MB of every frame, is not the first to be moved
    // out when others want the card: with the small copies packed and without this a
    // full card once lost more by it than the packing gave.
    ("XIAOHU_NGX_PRIORITY", For::Nvidia),
    // After a change of quality the targets of before go: 760 to 940 MB each time.
    ("XIAOHU_POOL_LET_GO", For::All),
    // Frame generation that had to stand aside gives its memory back and returns by
    // itself. In the logs it kept it, and stayed away for up to 14 minutes.
    ("XIAOHU_FG_COME_BACK", For::All),
    // Kept textures go one by one only until the next ones have a place: more of them
    // make no heap smaller.
    ("XIAOHU_KEPT_TRIM_BOUND", For::All),
    // The title's pool rises while the card has the room for it.
    ("XIAOHU_STREAM_ELASTIC", For::All),
];

/// What such a card gets where nobody has said a word about the switch.
const BY_ITSELF: [&str; 1] = ["XIAOHU_LAZY_DEPTH_TWINS"];

/// The same for cards above [`CARDS_MB`].
const LARGER_SWITCH: &str = "XIAOHU_CARD_ROOM";

/// What it sets, and to what. A player's RTX 4070 of 12 GB (Classic 4.1.0, as a Series X at
/// 1440p, 29 Dec 2026) had 7.0 to 7.6 GB in use, and the figures here are from its log where
/// no other source is named. The 12 GB profile does the third and the fourth already, but as
/// a Series X alone; as a Series S a card of 12 GB had none of it.
const LARGER_SETS: [(&str, &str, For); 7] = [
    // 189 of 196 MB of these second copies were never written.
    ("XIAOHU_LAZY_DEPTH_TWINS", "1", For::All),
    // Streamed geometry's memory in smaller parts: 1,212 MB were mapped for 759 MB of it.
    ("XIAOHU_PIECES_CHUNK_KB", "1024", For::All),
    // Textures the title let go of: up to 256 MB of them, not 1 GB (2 GB with much RAM).
    ("XIAOHU_KEPT_CAP_MB", "256", For::All),
    // The card's buffers in heaps of 32 MB: one of 128 stays for a single buffer in it.
    ("XIAOHU_CARD_HEAP_MB", "32", For::All),
    // Geometry's buffers take the card's memory where they are used, on cards of 14 GB and
    // more too: a Radeon of 16 GB had five of them whole, 1,280 MB, and was over its budget.
    ("XIAOHU_GEOMETRY_WHOLE", "0", For::All),
    // As in [`SETS`], and the second not without the first for the reason given there.
    ("XIAOHU_SMALL_COPY_PACK", "1", For::Nvidia),
    ("XIAOHU_NGX_PRIORITY", "1", For::Nvidia),
];

/// `name` without its `XIAOHU_`, as [`said`] takes it.
fn short(name: &str) -> &str {
    name.trim_start_matches("XIAOHU_")
}

/// What this start sets, as (name, value): [`BY_ITSELF`] without the switch, nothing on another
/// card (`own_mb` of its own memory, 0 where that is not to count) or on graphics
/// `built_in` to the processor. `set`: what the start has set itself so far.
fn sets_for(
    env: &BTreeMap<String, String>,
    set: &[(String, String)],
    own_mb: u64,
    built_in: bool,
    nvidia: bool,
) -> Vec<(String, String)> {
    let asked = said(env, short(SWITCH)).map(is_on);
    if asked == Some(false) || !CARDS_MB.contains(&own_mb) || built_in {
        return Vec::new();
    }
    SETS.iter()
        .filter(|(name, _)| asked == Some(true) || BY_ITSELF.contains(name))
        .filter(|(_, cards)| *cards == For::All || nvidia)
        .filter(|(name, _)| said(env, short(name)).is_none() && !set.iter().any(|(s, _)| s == name))
        .map(|(name, _)| ((*name).to_owned(), "1".to_owned()))
        .collect()
}

/// What [`LARGER_SWITCH`] sets, by the same rules: only where it is asked for.
fn larger_sets_for(
    env: &BTreeMap<String, String>,
    set: &[(String, String)],
    own_mb: u64,
    built_in: bool,
    nvidia: bool,
) -> Vec<(String, String)> {
    if !said(env, short(LARGER_SWITCH)).is_some_and(is_on) || own_mb < CARDS_MB.end || built_in {
        return Vec::new();
    }
    LARGER_SETS
        .iter()
        .filter(|(_, _, cards)| *cards == For::All || nvidia)
        .filter(|(name, ..)| said(env, short(name)).is_none() && !set.iter().any(|(s, _)| s == name))
        .map(|(name, value, _)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

/// [`sets_for`] and [`larger_sets_for`] the card named `card`: one of them at most sets anything.
pub fn sets_here(
    env: &BTreeMap<String, String>,
    set: &[(String, String)],
    own_mb: u64,
    card: Option<&str>,
) -> Vec<(String, String)> {
    let nvidia = card.is_some_and(|name| {
        let upper = name.to_ascii_uppercase();
        ["NVIDIA", "GEFORCE", "QUADRO"].iter().any(|word| upper.contains(word))
    });
    let built_in = card.is_some_and(xiaohu_gpu::dxgi::is_integrated_gpu);
    let mut sets = sets_for(env, set, own_mb, built_in, nvidia);
    sets.extend(larger_sets_for(env, set, own_mb, built_in, nvidia));
    sets
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(lines: &[(&str, &str)]) -> BTreeMap<String, String> {
        lines.iter().map(|&(k, v)| (k.to_owned(), v.to_owned())).collect()
    }

    fn names(lines: &[(&str, &str)], own_mb: u64, built_in: bool, nvidia: bool) -> String {
        let sets = sets_for(&env(lines), &[], own_mb, built_in, nvidia);
        assert!(sets.iter().all(|(k, v)| k.starts_with("XIAOHU_") && v == "1"), "{sets:?}");
        sets.iter().map(|(k, _)| short(k)).collect::<Vec<_>>().join(" ")
    }

    const ALL: &str =
        "CARD_COUNT_ONCE LAZY_DEPTH_TWINS SMALL_COPY_PACK NGX_PRIORITY POOL_LET_GO FG_COME_BACK KEPT_TRIM_BOUND STREAM_ELASTIC";
    const OTHERS: &str =
        "CARD_COUNT_ONCE LAZY_DEPTH_TWINS POOL_LET_GO FG_COME_BACK KEPT_TRIM_BOUND STREAM_ELASTIC";

    #[test]
    fn room_is_made_on_6_and_8_gb_cards_alone_and_only_when_asked() {
        let on = [("XIAOHU_SMALL_CARD_ROOM", "1")];
        // An RTX 5060 of 8 GB and an RTX 3050 of 6, an RX 7600 and an Arc A750.
        assert_eq!(names(&on, 7_895, false, true), ALL);
        assert_eq!(names(&on, 5_920, false, true), ALL);
        assert_eq!(names(&on, 8_176, false, false), OTHERS);
        assert_eq!(names(&[("VICTORY_SMALL_CARD_ROOM", " on ")], 7_895, false, true), ALL);
        // 4, 10, 12 and 16 GB, a card nobody could read or is not to count (--no-card-8gb),
        // and graphics in the processor with 6 GB set aside for them.
        for mb in [4_096, 10_053, 12_010, 16_128, 0] {
            assert_eq!(names(&on, mb, false, true), "", "{mb}");
        }
        assert_eq!(names(&on, 6_144, true, false), "");
        assert_eq!(names(&[("XIAOHU_SMALL_CARD_ROOM", "0")], 7_895, false, true), "");
        // The name asked for first counts.
        let both = [("XIAOHU_SMALL_CARD_ROOM", "off"), ("VICTORY_SMALL_CARD_ROOM", "1")];
        assert_eq!(names(&both, 7_895, false, true), "");
    }

    #[test]
    fn a_small_card_gets_one_part_by_itself() {
        for unsaid in [vec![], vec![("XIAOHU_SMALL_CARD_ROOM", "")]] {
            assert_eq!(names(&unsaid, 7_895, false, true), "LAZY_DEPTH_TWINS");
            assert_eq!(names(&unsaid, 8_176, false, false), "LAZY_DEPTH_TWINS");
            for mb in [4_096, 10_053, 12_010, 0] {
                assert_eq!(names(&unsaid, mb, false, true), "", "{mb}");
            }
            assert_eq!(names(&unsaid, 6_144, true, false), "", "in the processor");
        }
        assert_eq!(names(&[("XIAOHU_LAZY_DEPTH_TWINS", "0")], 7_895, false, true), "");
        assert!(BY_ITSELF.iter().all(|name| SETS.iter().any(|(set, _)| set == name)));
    }

    #[test]
    fn what_the_player_or_another_profile_set_stays() {
        let mine = [("XIAOHU_SMALL_CARD_ROOM", "1"), ("XIAOHU_STREAM_ELASTIC", "0"), ("VICTORY_LAZY_DEPTH_TWINS", "0")];
        assert_eq!(
            names(&mine, 7_895, false, true),
            "CARD_COUNT_ONCE SMALL_COPY_PACK NGX_PRIORITY POOL_LET_GO FG_COME_BACK KEPT_TRIM_BOUND"
        );
        // The 6 GB profile has set one of them already.
        let set = [("XIAOHU_LAZY_DEPTH_TWINS".to_owned(), "1".to_owned())];
        let sets = sets_for(&env(&mine[..1]), &set, 5_920, false, true);
        assert!(!sets.iter().any(|(k, _)| k == "XIAOHU_LAZY_DEPTH_TWINS"), "{sets:?}");
        assert_eq!(sets.len(), SETS.len() - 1);
    }

    #[test]
    fn larger_cards_have_a_switch_of_their_own_and_nothing_without_it() {
        let of = |lines: &[(&str, &str)], own_mb: u64, card: &str| {
            let sets = sets_here(&env(lines), &[], own_mb, Some(card));
            sets.iter().map(|(k, v)| format!("{}={v}", short(k))).collect::<Vec<_>>().join(" ")
        };
        const EVERY: &str =
            "LAZY_DEPTH_TWINS=1 PIECES_CHUNK_KB=1024 KEPT_CAP_MB=256 CARD_HEAP_MB=32 GEOMETRY_WHOLE=0";
        let (nvidia, amd) = ("NVIDIA GeForce RTX 4070", "AMD Radeon RX 9060 XT");
        let on = [("XIAOHU_CARD_ROOM", "1")];
        for mb in [8_704, 10_053, 12_010, 16_128] {
            assert_eq!(of(&on, mb, nvidia), format!("{EVERY} SMALL_COPY_PACK=1 NGX_PRIORITY=1"), "{mb}");
            assert_eq!(of(&on, mb, amd), EVERY, "{mb}");
            // Not by itself, not by the small cards' switch, not when switched off.
            for lines in [vec![], vec![("XIAOHU_SMALL_CARD_ROOM", "1")], vec![("XIAOHU_CARD_ROOM", "0")]] {
                assert_eq!(of(&lines, mb, nvidia), "", "{mb} {lines:?}");
            }
        }
        assert_eq!(of(&[("VICTORY_CARD_ROOM", " on ")], 12_010, amd), EVERY);
        // A small card has what it had, a card nobody could read and one in the processor nothing.
        assert_eq!(of(&on, 7_895, nvidia), "LAZY_DEPTH_TWINS=1");
        assert_eq!(of(&on, 0, nvidia), "");
        assert_eq!(of(&on, 16_384, "AMD Radeon(TM) 780M Graphics"), "");
        // What the player has set stays, by its older name too.
        let mine = [("XIAOHU_CARD_ROOM", "1"), ("VICTORY_KEPT_CAP_MB", "2048"), ("XIAOHU_GEOMETRY_WHOLE", "1")];
        assert_eq!(of(&mine, 16_128, amd), "LAZY_DEPTH_TWINS=1 PIECES_CHUNK_KB=1024 CARD_HEAP_MB=32");
    }

    #[test]
    fn the_makers_go_by_the_cards_name() {
        let on = env(&[("XIAOHU_SMALL_CARD_ROOM", "1")]);
        let packs = |card| {
            sets_here(&on, &[], 7_895, card).iter().any(|(k, _)| k == "XIAOHU_SMALL_COPY_PACK")
        };
        assert!(packs(Some("NVIDIA GeForce RTX 5060")) && packs(Some("NVIDIA GeForce GTX 1660 Ti")));
        assert!(!packs(Some("AMD Radeon RX 7600")) && !packs(Some("Intel(R) Arc(TM) A750 Graphics")));
        assert!(!packs(None), "nobody could name it");
        assert!(sets_here(&on, &[], 6_144, Some("AMD Radeon(TM) 780M Graphics")).is_empty());
        assert!(!sets_here(&on, &[], 7_895, None).is_empty());
    }
}
