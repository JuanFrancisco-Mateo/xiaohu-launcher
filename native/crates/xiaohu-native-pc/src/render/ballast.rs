//! A larger card made a small one for real: for measuring, never for players (`XIAOHU_NATIVE_CARD_BALLAST_MB`; off by itself; `docs/PC_RENDER.md`,
//! "A full card").
//!
//! `XIAOHU_NATIVE_CARD_BUDGET_MB` has the game count less of the card as the whole. Windows knows nothing of that: on a card of 12 GB held to 8,192 MiB it
//! never moved anything out, whatever the game had, and a real card of 8 GB gets far less than that of Windows to begin with (a player's RTX 3060 Ti:
//! 6,942 to 7,256 of its 8,024 MiB, 1 Jan 2027). So no run "held to 8 GB" was ever over its line, and none could show what such a player has: frames that
//! take twice as long because the card reads over the bus what Windows put away.
//!
//! With this the game itself takes memory of the card that nothing ever reads, in heaps that count as much as what it draws into, so that they are the last
//! Windows would move out: so many that Windows' own word leaves the game what the switch says. Everything that asks how much there is ([`super::card::raw`])
//! hears of neither those bytes nor that room. From there on it is a small card in earnest: Windows' word goes up and down as it does, and what is over it is
//! moved out by Windows.
//!
//! `XIAOHU_NATIVE_CARD_BALLAST_MORE_MB=<n>` is another program that comes and goes: so many more from [`MORE_FROM`] seconds of the world on, for
//! [`MORE_FOR`] seconds. (A real one lowers what Windows gives us; here the bytes are ours and are taken off both figures, which comes to the same.)
//!
//! Nothing is ever placed in these heaps and no list names them: they can go the moment they are not wanted.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;

const MIB: u64 = 1 << 20;
const SWITCH: &str = "XIAOHU_NATIVE_CARD_BALLAST_MB";
const MORE: &str = "XIAOHU_NATIVE_CARD_BALLAST_MORE_MB";
/// One heap, and one a frame at the most: making 64 MiB that are nought takes some milliseconds.
const HEAP: u64 = 64 * MIB;
/// The other program comes after so many seconds of the world and stays for so many.
const MORE_FROM: u64 = 45;
const MORE_FOR: u64 = 30;
/// Less than this is no small card but a mistake: the game would not start.
const LEAST: u64 = 2048;
/// So much less than a small card has does Windows give of it (a player's RTX 3060 Ti: 6,942 of 8,024 MiB).
const KEEPS: u64 = 1082;
/// Until there is a world, what is held follows Windows' word where that changed by so much: a window in the background is given less than one in front.
const FOLLOWS: u64 = 2 * HEAP;

/// What the two switches ask for, in MiB: what Windows is to leave the game, and what another program takes for a while.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Asked {
    leave: u64,
    more: u64,
}

fn asked_by(leave: Option<&str>, more: Option<&str>) -> Option<Asked> {
    let number = |text: Option<&str>| text.and_then(|text| text.trim().parse::<u64>().ok());
    let leave = number(leave).filter(|&mib| mib >= LEAST)?;
    Some(Asked { leave, more: number(more).unwrap_or(0) })
}

fn asked() -> Option<Asked> {
    static ASKED: OnceLock<Option<Asked>> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let word = |name: &str| std::env::var(name).ok();
        let asked = asked_by(word(SWITCH).as_deref(), word(MORE).as_deref());
        if let Some(Asked { leave, more }) = asked {
            tracing::info!(
                "PC renderer: ballast: the game takes so much of the card for nothing that Windows leaves it {leave} MiB, and {more} MiB more from second {MORE_FROM} of the world for {MORE_FOR} s ({SWITCH}, {MORE}: for measuring alone)"
            );
        }
        asked
    })
}

/// Whether anybody asked for it.
pub(super) fn on() -> bool {
    asked().is_some()
}

/// What a card of so many bytes counts as, wherever its size is asked for (the engine's budgets for textures, the sets, the menu's advice): with the
/// switch as one that Windows would give so much of. The bytes themselves without it, or where the card is no larger than that.
pub(super) fn counts_as(bytes: u64) -> u64 {
    asked().map_or(bytes, |asked| small(bytes, asked.leave))
}

fn small(bytes: u64, leave: u64) -> u64 {
    bytes.min((leave + KEEPS) * MIB)
}

/// What is to be held for good, where that was `was` and Windows now gives `room`: settled once there is a world, so that from then on Windows' word goes up
/// and down as it does on a small card.
fn base_of(was: Option<u64>, room: u64, leave: u64, world: bool) -> u64 {
    let fits = held_for(room, leave);
    match was {
        Some(was) if world || was.abs_diff(fits) < FOLLOWS => was,
        _ => fits,
    }
}

/// The bytes to hold so that a card of which Windows gives `room` leaves `leave` MiB: whole heaps, and none where it gives no more than that already.
fn held_for(room: u64, leave: u64) -> u64 {
    room.saturating_sub(leave * MIB) / HEAP * HEAP
}

/// The bytes the other program has after `world` seconds of the world.
fn more_at(world: Option<u64>, more: u64) -> u64 {
    match world {
        Some(s) if (MORE_FROM..MORE_FROM + MORE_FOR).contains(&s) => (more * MIB).next_multiple_of(HEAP),
        _ => 0,
    }
}

/// What a frame's end does with `has` bytes held where `wants` are wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Nothing,
    /// One heap more.
    Make,
    /// So many heaps go, at once.
    Drop(usize),
}

fn step(has: u64, wants: u64) -> Step {
    match has.cmp(&wants) {
        std::cmp::Ordering::Less => Step::Make,
        std::cmp::Ordering::Greater => Step::Drop(((has - wants) / HEAP) as usize),
        std::cmp::Ordering::Equal => Step::Nothing,
    }
}

#[derive(Default)]
struct Held {
    heaps: Vec<ID3D12Heap>,
    /// What is held for good ([`base_of`]).
    base: Option<u64>,
    /// When the world was first shown.
    world: Option<Instant>,
    /// Windows or the driver refused a heap: no more are asked for.
    refused: bool,
    said: u64,
}

// SAFETY: heaps are free-threaded objects of D3D12, and these are touched under the lock alone.
unsafe impl Send for Held {}

static STATE: Mutex<Option<Held>> = Mutex::new(None);
/// The bytes held now.
static BYTES: AtomicU64 = AtomicU64::new(0);

/// What Windows says of the card's own memory, without what is held here: `[used, room]`. (One load where nobody asked for any of this.)
pub(super) fn without([used, room]: [u64; 2]) -> [u64; 2] {
    match BYTES.load(Relaxed) {
        0 => [used, room],
        held => [used.saturating_sub(held), room.saturating_sub(held)],
    }
}

/// A frame ended. `said`: what Windows itself says of the card's own memory, `[used, room]`, with nothing taken off.
pub(super) fn look(device: &ID3D12Device, said: Option<[u64; 2]>, world: bool) {
    let Some(asked) = asked() else { return };
    let Some([used, room]) = said.filter(|&[_, room]| room != 0) else { return };
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let held = state.get_or_insert_with(Held::default);
    let base = base_of(held.base, room, asked.leave, held.world.is_some());
    if held.base != Some(base) {
        held.base = Some(base);
        tracing::info!(
            "PC renderer: ballast: Windows gives {} MiB of the card and {} are in use: {} MiB are to be held, which leaves {}",
            room >> 20,
            used >> 20,
            base >> 20,
            room.saturating_sub(base) >> 20
        );
    }
    if world && held.world.is_none() {
        held.world = Some(Instant::now());
    }
    let wants = base + more_at(held.world.map(|since| since.elapsed().as_secs()), asked.more);
    let has = held.heaps.len() as u64 * HEAP;
    match step(has, wants) {
        Step::Nothing => {}
        Step::Make if held.refused => {}
        Step::Make => {
            let desc = D3D12_HEAP_DESC {
                SizeInBytes: HEAP,
                Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                // (Nought all through, as Windows makes it by itself: so that there is memory behind every page of it.)
                Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
                ..Default::default()
            };
            let mut heap: Option<ID3D12Heap> = None;
            // SAFETY: a plain creation.
            match unsafe { device.CreateHeap(&desc, &mut heap) }.map(|()| heap) {
                Ok(Some(heap)) => {
                    super::card::stays(device, &heap, true);
                    held.heaps.push(heap);
                }
                Ok(None) => held.refused = true,
                Err(why) => {
                    held.refused = true;
                    tracing::warn!("PC renderer: ballast: no more than {} of {} MiB can be held: {why}", has >> 20, wants >> 20);
                }
            }
        }
        // (Nothing was ever placed there, and no list names a heap: they go at once.)
        Step::Drop(many) => {
            let stay = held.heaps.len().saturating_sub(many);
            held.heaps.truncate(stay);
        }
    }
    let has = held.heaps.len() as u64 * HEAP;
    BYTES.store(has, Relaxed);
    if has == wants && held.said != has {
        held.said = has;
        tracing::info!(
            "PC renderer: ballast: {} MiB are held in {} heaps ({} of them as another program's); Windows counts {} of {} MiB as ours, the game goes by {} of {}",
            has >> 20,
            held.heaps.len(),
            has.saturating_sub(base) >> 20,
            used >> 20,
            room >> 20,
            used.saturating_sub(has) >> 20,
            room.saturating_sub(has) >> 20
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_of_twelve_is_left_what_one_of_eight_gets() {
        if [SWITCH, MORE].iter().all(|name| std::env::var_os(name).is_none()) {
            assert_eq!(asked(), None, "off by itself");
            assert_eq!(without([7_374 * MIB, 6_942 * MIB]), [7_374 * MIB, 6_942 * MIB], "and nothing is taken off then");
        }
        // Nobody asked, a word that is no number, and a card nobody could start on: nothing. The other program alone is nothing either.
        assert_eq!([asked_by(None, None), asked_by(Some("on"), None), asked_by(Some("512"), None), asked_by(None, Some("600"))], [None; 4]);
        assert_eq!(asked_by(Some(" 6942 "), None), Some(Asked { leave: 6_942, more: 0 }));
        assert_eq!(asked_by(Some("6942"), Some("600")), Some(Asked { leave: 6_942, more: 600 }));
        // An RTX 4070, of which Windows gives 11,400 MiB, is to have the 6,942 of a player's RTX 3060 Ti: 69 heaps, and 42 MiB more room than that card had.
        let base = held_for(11_400 * MIB, 6_942);
        assert_eq!((base / HEAP, (11_400 * MIB - base) >> 20), (69, 6_984));
        // A card that has no more than that already holds nothing.
        assert_eq!([held_for(6_900 * MIB, 6_942), held_for(6_942 * MIB, 6_942), held_for(0, 6_942)], [0; 3]);
        // Another program's 600 MiB are ten heaps, from the 45th second of the world to the 75th, and not before there is a world.
        assert_eq!([None, Some(0), Some(44), Some(45), Some(74), Some(75), Some(600)].map(|s| more_at(s, 600) >> 20), [0, 0, 0, 640, 640, 0, 0]);
        assert_eq!(more_at(Some(50), 0), 0);
        // Until there is a world what is held follows Windows' word, but not its small waves; then it stays, whatever Windows says.
        assert_eq!(base_of(None, 11_400 * MIB, 6_942, true), base);
        assert_eq!(base_of(Some(base), 11_470 * MIB, 6_942, false), base);
        assert_eq!(base_of(Some(0), 11_400 * MIB, 6_942, false), base);
        assert_eq!(base_of(Some(base), 9_000 * MIB, 6_942, true), base);
        // The card counts as the small one it is made: 8,024 MiB, as that player's shows; a smaller one as itself.
        assert_eq!([small(12_010 * MIB, 6_942), small(6_144 * MIB, 6_942)], [8_024 * MIB, 6_144 * MIB]);
        // They come one heap a frame and go all at once.
        assert_eq!([step(0, base), step(base - HEAP, base), step(base, base)], [Step::Make, Step::Make, Step::Nothing]);
        assert_eq!(step(base + 640 * MIB, base), Step::Drop(10));
    }
}
