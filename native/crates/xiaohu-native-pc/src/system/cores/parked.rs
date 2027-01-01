//! What Windows does with a processor of several pieces while the game runs, for the log (docs/PC_SYSTEM.md, "Threads").
//!
//! Nobody who works on this has such a processor, so a player's log has to say it. Windows names of each processor whether it rests now ("parked").
//! On a Ryzen 9 with one piece of the large cache, and on those of the 9000 kind, a whole piece is said to rest while Windows takes the window in
//! front for a game it knows (reviews and players' reports of these processors; no page of AMD's says how). Then the game is on one piece already
//! and the row `cores` adds little. Where nothing rests and the row is off, the game's threads go over all pieces.
//!
//! One line when the frames begin and one whenever a piece begins or ends to rest, [`MOST`] in a run. By itself, on such a processor alone: elsewhere
//! this asks Windows nothing.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};

use windows_sys::Win32::System::SystemInformation::GetSystemCpuSetInformation;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use super::{Cache, One, entries, number};

/// No more lines than this in a run: a power plan may rest and wake cores all the time.
const MOST: u32 = 12;

/// A piece as the log names it.
#[derive(Clone, Debug, PartialEq)]
struct Piece {
    /// Windows' name of its first processor.
    id: u32,
    /// Its cache of the third level; nought where it has none.
    mib: u32,
    first: u8,
    last: u8,
    all: u32,
    parked: u32,
}

impl Piece {
    /// Three of four of its processors rest, or more. (Single cores rest and wake with the load on many a PC.)
    fn rests(&self) -> bool {
        self.parked * 4 >= self.all * 3
    }
}

/// The pieces with a last cache each, in the order of their processors, and of each how many processors are among the `parked`.
fn pieces_of(all: &[One], caches: &[Cache], parked: &BTreeSet<u32>) -> Vec<Piece> {
    let mut pieces: BTreeMap<(u16, u8), Vec<&One>> = BTreeMap::new();
    for one in all {
        pieces.entry((one.group, one.cache)).or_default().push(one);
    }
    let under = |one: &One| caches.iter().filter(|c| c.0 == one.group && one.number < 64 && c.1 >> one.number & 1 != 0).map(|c| c.2).max().unwrap_or(0);
    let piece = |of: &Vec<&One>| Piece {
        id: of[0].id,
        mib: of.iter().map(|one| under(one)).max().unwrap_or(0) >> 20,
        first: of.iter().map(|one| one.number).min().unwrap_or(0),
        last: of.iter().map(|one| one.number).max().unwrap_or(0),
        all: of.len() as u32,
        parked: of.iter().filter(|one| parked.contains(&one.id)).count() as u32,
    };
    pieces.values().map(piece).collect()
}

/// Which pieces rest, a bit each.
fn resting(pieces: &[Piece]) -> u64 {
    pieces.iter().take(63).enumerate().filter(|(_, piece)| piece.rests()).fold(0, |bits, (at, _)| bits | 1 << at)
}

/// The line. `games`: the name of the first processor of the piece the game keeps to, if it keeps to one; `choice`: whether there is one it could keep to.
fn said(pieces: &[Piece], games: Option<u32>, choice: bool) -> String {
    let each: Vec<String> =
        pieces.iter().map(|p| format!("{} MiB with processors {} to {} ({} of {} parked)", p.mib, p.first, p.last, p.parked, p.all)).collect();
    let windows = match pieces.iter().filter(|piece| piece.rests()).count() {
        0 => "Windows rests none of them".to_string(),
        many => format!("Windows rests {many} of them now"),
    };
    let game = match games.and_then(|id| pieces.iter().position(|piece| piece.id == id)) {
        Some(at) => format!("the game keeps to piece {}", at + 1),
        None if choice => "the game's threads go wherever Windows puts them (F1's row cores, XIAOHU_NATIVE_CORES=ccd: to one piece)".to_string(),
        None => "none of them is large enough to keep the game to".to_string(),
    };
    format!("threads: the processor has {} pieces with a cache each: {}; {windows}; {game}", pieces.len(), each.join(", "))
}

/// Windows' names of the processors that rest, of what it writes about each (`SYSTEM_CPU_SET_INFORMATION`): the flags stand behind the core's kind, and
/// the first of them says so.
fn parked_of(entries: &[Vec<u8>]) -> BTreeSet<u32> {
    entries.iter().filter(|e| e.len() >= 20 && number(&e[4..8]) == 0 && e[19] & 1 != 0).map(|e| number(&e[8..12]) as u32).collect()
}

fn parked() -> BTreeSet<u32> {
    // SAFETY: Windows writes as much as it is told there is room for.
    let ask = |at: *mut u8, room, bytes: &mut u32| unsafe { GetSystemCpuSetInformation(at.cast(), room, bytes, GetCurrentProcess(), 0) };
    parked_of(&entries(0, ask))
}

/// This PC's processors and caches, where two pieces or more have a cache of the third level; nothing elsewhere, and nothing under Wine.
fn layout() -> Option<&'static (Vec<One>, Vec<Cache>)> {
    static LAYOUT: OnceLock<Option<(Vec<One>, Vec<Cache>)>> = OnceLock::new();
    let look = || {
        if crate::panels::on_wine() {
            return None;
        }
        let (all, caches) = (super::processors(), super::caches());
        let with_a_cache = pieces_of(&all, &caches, &BTreeSet::new()).iter().filter(|piece| piece.mib > 0).count();
        (with_a_cache >= 2).then_some((all, caches))
    };
    LAYOUT.get_or_init(look).as_ref()
}

/// What the log was told last: which pieces rested, and one more, so that nought is "nothing yet".
static TOLD: AtomicU64 = AtomicU64::new(0);
static LINES: AtomicU32 = AtomicU32::new(0);
/// With how many processors the frames began; nought before that, and on a processor of one piece.
pub(super) static BEGAN_WITH: AtomicUsize = AtomicUsize::new(0);

/// For the log, with its other lines of every few seconds: the pieces and which of them rest, when that is new.
pub(crate) fn line() -> Option<String> {
    let (all, caches) = layout()?;
    let _ = BEGAN_WITH.compare_exchange(0, xiaohu_native_core::processors::usable(), Relaxed, Relaxed);
    let pieces = pieces_of(all, caches, &parked());
    let now = resting(&pieces) + 1;
    if TOLD.swap(now, Relaxed) == now || LINES.fetch_add(1, Relaxed) >= MOST {
        return None;
    }
    let games = if super::KEPT.load(Relaxed) { super::pieces().and_then(|pieces| pieces.best.first().copied()) } else { None };
    Some(said(&pieces, games, super::there()))
}

/// What is on by itself with twelve processors or fewer is chosen once, when the engine is put in place. A game that began with `began` processors
/// and has `now`, by the row `cores` changed in play, says so where the two fall on different sides of that: its workers still look on and stand as
/// high as with the number it began with.
pub(super) fn rules(began: usize, now: usize) -> Option<String> {
    let few = |processors: usize| processors <= xiaohu_native_core::few::TWELVE;
    (began != 0 && few(began) != few(now)).then(|| {
        format!(
            "threads: the game began with {began} processors and has {now} now: what is on by itself with twelve or fewer (the log's lines \
             \"processors:\") was chosen for {began} and stays so until the next start"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pieces of `cores` cores with two threads each, their caches in MiB; these processors rest.
    fn pc(cores: usize, sizes: &[u32], parked: std::ops::Range<u32>) -> Vec<Piece> {
        let each = cores * 2;
        let one = |n: usize| One { id: 256 + n as u32, group: 0, number: n as u8, core: (n & !1) as u8, cache: (n / each * each) as u8 };
        let all: Vec<One> = (0..each * sizes.len()).map(one).collect();
        let caches: Vec<Cache> = sizes.iter().enumerate().map(|(at, mib)| (0, ((1u64 << each) - 1) << (at * each), mib << 20)).collect();
        pieces_of(&all, &caches, &parked.map(|n| 256 + n).collect())
    }

    #[test]
    fn a_piece_rests_when_most_of_its_processors_do() {
        // Eight cores with the large cache and eight without: the second piece whole, two of its processors, twelve of them.
        assert_eq!([16..32, 30..32, 20..32, 0..0].map(|parked| resting(&pc(8, &[96, 32], parked))), [0b10, 0, 0b10, 0]);
        // The first of two that are alike; and both.
        assert_eq!([resting(&pc(6, &[32, 32], 0..12)), resting(&pc(6, &[32, 32], 0..24))], [0b01, 0b11]);
        let pieces = pc(8, &[96, 32], 28..32);
        assert_eq!(pieces[1], Piece { id: 272, mib: 32, first: 16, last: 31, all: 16, parked: 4 });
        assert!(pieces_of(&[], &[], &BTreeSet::new()).is_empty());
    }

    #[test]
    fn the_line_names_each_piece_and_where_the_game_is() {
        assert_eq!(
            said(&pc(8, &[96, 32], 16..32), None, true),
            "threads: the processor has 2 pieces with a cache each: 96 MiB with processors 0 to 15 (0 of 16 parked), 32 MiB with processors 16 to 31 \
             (16 of 16 parked); Windows rests 1 of them now; the game's threads go wherever Windows puts them (F1's row cores, XIAOHU_NATIVE_CORES=ccd: \
             to one piece)"
        );
        // Kept to the second; and to one this processor does not have, which says nothing of where it is.
        assert!(said(&pc(6, &[32, 32], 0..0), Some(268), true).ends_with("(0 of 12 parked); Windows rests none of them; the game keeps to piece 2"));
        assert!(said(&pc(6, &[32, 32], 0..0), Some(7), true).contains("wherever Windows puts them"));
        // Two pieces of three cores: nothing the game could be kept to.
        assert!(said(&pc(3, &[16, 16], 0..0), None, false).ends_with("; none of them is large enough to keep the game to"));
    }

    #[test]
    fn a_processor_rests_where_its_first_flag_says_so() {
        let one = |id: u32, kind: u32, flags: u8| {
            let mut e = vec![0u8; 32];
            e[..4].copy_from_slice(&32u32.to_le_bytes());
            e[4..8].copy_from_slice(&kind.to_le_bytes());
            e[8..12].copy_from_slice(&id.to_le_bytes());
            e[19] = flags;
            e
        };
        // Parked; given to this process and not parked; both; another kind of entry; one cut short before its flags.
        let all = [one(256, 0, 1), one(257, 0, 4), one(258, 0, 5), one(259, 1, 1), one(260, 0, 1)[..19].to_vec()];
        assert_eq!(parked_of(&all), [256, 258].into());
    }

    #[test]
    fn the_rules_for_few_are_named_when_the_number_crosses_twelve() {
        // Two pieces of six cores, kept to one in play and let go again; two of eight, where nothing changes sides; at the start, when nothing is chosen yet.
        assert!(rules(24, 12).is_some_and(|said| said.contains("began with 24 processors and has 12 now")));
        assert!(rules(12, 24).is_some());
        assert!(rules(32, 16).is_none() && rules(16, 32).is_none() && rules(24, 24).is_none() && rules(0, 12).is_none());
    }

    #[test]
    fn windows_says_which_processors_rest() {
        if crate::panels::on_wine() {
            assert!(line().is_none());
            return;
        }
        let ids: BTreeSet<u32> = super::super::processors().iter().map(|one| one.id).collect();
        assert!(parked().is_subset(&ids));
        // On a processor of one piece there is never a line; on another the first call has one and the next, with nothing new, has none.
        match layout() {
            None => assert!(line().is_none()),
            Some(_) => assert!(line().is_none_or(|said| said.starts_with("threads: the processor has "))),
        }
    }
}
