//! How much of the card's memory the game may take, and what goes beside it when that is not enough (`docs/PC_RENDER.md`, "A limit for the card's
//! memory").
//!
//! Windows says what it gives us of the card. The player may want the game to stay under less ([`set_most`]). And with [`set_beside`] the textures of the
//! files go into ordinary memory where the card would come nearer than a tenth to that: the card reads them there over the bus, which is slow, but
//! what it draws into and its structures for rays keep their places. (Without it Windows chooses what goes, and brings it back late.)
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{D3D12_CPU_PAGE_PROPERTY_NOT_AVAILABLE, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_CUSTOM, D3D12_MEMORY_POOL_L0};

/// Bytes the player lets the game have (0: what Windows gives).
static MOST: AtomicU64 = AtomicU64::new(0);
static BESIDE: AtomicBool = AtomicBool::new(false);
/// So much stays free under the limit at the least.
const FREE: u64 = 512 << 20;
/// So much of the PC's memory, and of what Windows can promise of it, is left to others.
const OTHERS: u64 = 2 << 30;

/// The game is to stay under so many MiB of the card's memory; none: under what Windows gives it. Counts at once.
pub(crate) fn set_most(mib: Option<u64>) {
    let bytes = mib.unwrap_or(0) << 20;
    if MOST.swap(bytes, Relaxed) != bytes {
        tracing::info!("PC renderer: the card's memory: {}", mib.map_or("as much as Windows gives".into(), |mib| format!("{mib} MiB at the most")));
    }
}

/// Textures of the files go into ordinary memory when the card's comes near its limit. Counts at once.
pub(crate) fn set_beside(on: bool) {
    if BESIDE.swap(on, Relaxed) != on {
        tracing::info!("PC renderer: textures go beside the card when its memory comes near the limit: {}", if on { "yes" } else { "no" });
    }
}

pub(crate) fn beside() -> bool {
    BESIDE.load(Relaxed)
}

/// Whether the player set an explicit video memory limit (`card_budget` / `XIAOHU_NATIVE_CARD_BUDGET_MB`).
pub(crate) fn limited() -> bool {
    MOST.load(Relaxed) != 0
}

/// Of so many bytes that there are, those the game may have.
pub(crate) fn of(bytes: u64) -> u64 {
    match MOST.load(Relaxed) {
        0 => bytes,
        most => bytes.min(most),
    }
}

const SET: &str = "XIAOHU_NATIVE_CARD8_SET";
/// The set is for a card, or a limit of the player's, with less than this.
const SET_BELOW: u64 = 9 << 30;

/// Whether the part with this switch is on: as its own switch says; without a word of its own, where the set for small cards is on.
pub(super) fn in_set(switch: &str) -> bool {
    decided(std::env::var_os(switch).is_some().then(|| xiaohu_native_core::switch::on(switch)), set)
}

fn decided(own: Option<bool>, set: impl FnOnce() -> bool) -> bool {
    own.unwrap_or_else(set)
}

/// `XIAOHU_NATIVE_CARD8_SET=1` (off until runs have shown it): what gives memory of a card of 8 GB back and is meant to take nothing from the picture, all
/// together. Old targets go ([`super::textures`]), the rooms set aside for good are small ([`super::space`]), and rays keep normals in place of corners and,
/// where they are off, no long list ([`super::rays`]).
fn set() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if !xiaohu_native_core::switch::on(SET) {
            return false;
        }
        // (The first parts are asked for before the renderer has its card.)
        let bytes = of(match super::card_memory() {
            0 => super::card_memory_to_be(),
            bytes => bytes,
        });
        let on = is_for(bytes);
        let why = if on { "" } else { ": it is for less than 9 GiB" };
        tracing::info!("PC renderer: the set for small cards is {} ({SET}, {} MiB){why}", if on { "on" } else { "off" }, bytes >> 20);
        on
    })
}

fn is_for(bytes: u64) -> bool {
    bytes != 0 && bytes < SET_BELOW
}

/// What is left until textures go beside the card (below nought: what is over), with `used` bytes of a limit of `room`.
pub(super) fn left([used, room]: [u64; 2]) -> i64 {
    let line = room.saturating_sub((room / 10).max(FREE));
    line as i64 - used as i64
}

/// Memory of the PC's own that only the card uses.
pub(super) fn ordinary() -> D3D12_HEAP_PROPERTIES {
    D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_CUSTOM,
        CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_NOT_AVAILABLE,
        MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
        ..Default::default()
    }
}

/// Whether the PC has so many bytes of its memory for the card, with enough left for everybody else.
pub(super) fn ordinary_has(bytes: u64) -> bool {
    crate::system::ram::now().is_some_and(|ram| ram.free.min(ram.promise) >= bytes + OTHERS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tenth_stays_free_and_half_a_gigabyte_at_the_least() {
        const GIB: u64 = 1 << 30;
        assert_eq!(left([4 * GIB, 10 * GIB]), 5 * GIB as i64);
        assert_eq!(left([4 * GIB, 4 * GIB]), -(FREE as i64));
        assert_eq!(left([GIB, 0]), -(GIB as i64));
    }

    #[test]
    fn the_set_is_for_small_cards_and_a_parts_own_switch_goes_before_it() {
        // An RTX 5060 Ti of 8 GB, the limit of 8 GB on a larger card, a card of 6; one of 10, one of 12, and nobody knows.
        assert_eq!([7_891, 8_192, 6_141, 10_053, 11_995, 0].map(|mib: u64| is_for(mib << 20)), [true, true, true, false, false, false]);
        assert!(!decided(Some(false), || true) && decided(Some(true), || false) && decided(None, || true) && !decided(None, || false));
        if std::env::var_os(SET).is_none() {
            assert!(!set() && !in_set("XIAOHU_NATIVE_TEST_NOBODY_SETS_THIS"), "nobody asked for it");
        }
    }
}
