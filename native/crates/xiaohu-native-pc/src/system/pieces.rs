//! Memory of the game's that the card can be shown where it lies ("Memory" in docs/PC_SYSTEM.md).
//!
//! The console's processors see the same memory. Here the card sees of the game's what the renderer opens for it (`render::space`), and
//! Windows opens memory in two ways, each with a catch. By its address: then it reads the first byte of every page and writes it back, and
//! what another thread wrote there in between is lost. (The engine's heap for small blocks keeps its books in just those places. It lost a
//! step of them now and then, and two threads had the same block.) By the handle of a section: then nobody's bytes are touched, but Windows
//! keeps the section for good, whatever is closed and even when the process is gone: each start of the game cost the PC 2 GB until its next.
//!
//! So a piece is opened by its address when it is new. Before anybody has it, there is nothing in it to lose.
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{OnceLock, PoisonError, RwLock};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::{ID3D12Device, ID3D12Device13, ID3D12Heap, ID3D12Pageable};
use windows::core::Interface;

use super::memory::{PAGE, commit, range};
use crate::d3d::err;
use crate::render::careful::{self, Part};
use crate::render::slow::{self, On};

/// Whole pages of 64 KiB, and the heap they are for the card (none: there was no card when they were new). They stay as long as the process does.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) heap: Option<ID3D12Heap>,
}

/// By where they begin.
static PIECES: RwLock<BTreeMap<usize, Piece>> = RwLock::new(BTreeMap::new());
/// Who opens them.
static CARD: OnceLock<ID3D12Device13> = OnceLock::new();

/// What is new from here on is opened with this device.
pub(crate) fn open_with(device: &ID3D12Device) -> Result<(), String> {
    let device = device.cast().map_err(err("a device that opens memory in place"))?;
    CARD.get_or_init(|| device);
    Ok(())
}

/// The piece an address lies in. (None: nothing is there, or it came from somewhere else.)
pub(crate) fn around(address: usize) -> Option<Piece> {
    let pieces = PIECES.read().unwrap_or_else(PoisonError::into_inner);
    pieces.range(..=address).next_back().map(|(_, piece)| piece).filter(|piece| address < piece.to).cloned()
}

/// New memory in one piece, whole pages of 64 KiB. Its addresses begin on `align` (0: on such a page).
pub(crate) fn new(bytes: usize, align: usize) -> Option<usize> {
    let bytes = bytes.next_multiple_of(PAGE);
    range(bytes, align, false).filter(|&at| fill(at, bytes))
}

/// Memory in one piece behind whole pages of a range that have none.
pub(super) fn fill(at: usize, bytes: usize) -> bool {
    if !commit(at, bytes) {
        return false;
    }
    let began = Instant::now();
    let heap = CARD.get().and_then(|card| match opened(card, at, bytes) {
        Ok(heap) => Some(heap),
        Err(e) => {
            tracing::error!("memory: the card cannot be shown {bytes:#x} bytes at {at:#x}: {e}");
            None
        }
    });
    slow::spent(On::Memory, began.elapsed());
    PIECES.write().unwrap_or_else(PoisonError::into_inner).insert(at, Piece { from: at, to: at + bytes, heap });
    true
}

/// How many bytes of pieces stay in reach of an AMD card from when they are new: `XIAOHU_NATIVE_PC_PIECES_STAY`, MiB, `1` for all; unset or `0` none, and
/// none on any other card. An RX 6700 XT was lost reading a piece that was put away and never shown; what stays reads as what is there. It is held in the
/// PC's memory for good, some 1.8 GB of it if all stay. (From NOTICE#03, a request by LFreitag to its fork for AMD's cards; by way of NOTICE#28.)
fn stay_for(radeon: bool, asked: Option<&str>) -> u64 {
    match asked.and_then(|a| a.trim().parse::<u64>().ok()).filter(|_| radeon) {
        Some(1) => u64::MAX,
        Some(mib) => mib.saturating_mul(1 << 20),
        None => 0,
    }
}

/// From so much memory of the PC's on all pieces stay by themselves on an RX 9000 with rays ([`Part::Pieces`]).
const PLENTY: u64 = 23 << 30;
/// Cap in bytes when `XIAOHU_NATIVE_RADEON_PIECES_ALL=1` keeps pieces resident across all Radeon families.
const RADEON_ALL_CAP: u64 = 3072 << 20;

/// When `XIAOHU_NATIVE_RADEON_PIECES_ALL=1` (off by default), keep up to 3 GiB (or a quarter of system RAM below 16 GiB)
/// of game memory pieces resident on any Radeon under Windows, including RX 6000/7000 and runs with ray tracing off.
fn stay_on_all_radeons(wanted: bool, radeon: bool, wine: bool, ram: impl FnOnce() -> u64) -> u64 {
    if !wanted || !radeon || wine {
        return 0;
    }
    match ram() {
        0 => RADEON_ALL_CAP,
        ram if ram >= 16 << 30 => RADEON_ALL_CAP,
        ram => (ram / 4).min(RADEON_ALL_CAP),
    }
}

/// The same where nobody asked, on such a card: all of them, some 1.8 GB, or a quarter of the PC's memory where that is less than [`PLENTY`] (with 16 GB
/// 4 GB, so all as well; an eighth was so near to what there is that the last pieces could have been put away). It is memory the game has anyway, which
/// Windows then cannot put on the disk. `ram`: 0 where nobody knows.
fn stay_by_themselves(careful: bool, ram: impl FnOnce() -> u64) -> u64 {
    if !careful {
        return 0;
    }
    match ram() {
        0 => 4 << 30,
        ram if ram >= PLENTY => u64::MAX,
        ram => ram / 4,
    }
}

/// What [`stay_for`] said.
static MOST: AtomicU64 = AtomicU64::new(0);

/// `XIAOHU_NATIVE_PC_PIECES_AFTER_LOSS=1` (off by default): once a Radeon of any kind was lost while pieces were put away, they stay in its reach with
/// this version, as they do on an RX 9000 with rays. An RX 6700 XT was lost at just that, an RX 9070 XT stopped in five runs of five without them and in none
/// with them (29 Dec 2026). Read once: whether a lost card is written down hangs on it, too.
fn stay_after_loss() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_PC_PIECES_AFTER_LOSS"))
}

/// Whether the loss of this card says something of its pieces: a Radeon under Windows, and not all of them stayed.
fn says_something(wanted: bool, amds: bool, wine: bool, most: u64) -> bool {
    wanted && amds && !wine && most != u64::MAX
}

/// The card's device is gone: whether the next start is to have the pieces in its reach.
pub(crate) fn may_be_why(amds: bool) -> bool {
    says_something(stay_after_loss(), amds, crate::panels::on_wine(), MOST.load(Relaxed))
}

/// For the pieces from here on: whether the card is one of AMD's.
pub(crate) fn may_stay(radeon: bool) {
    let asked = std::env::var("XIAOHU_NATIVE_PC_PIECES_STAY").ok();
    let lost = || radeon && stay_after_loss() && crate::settings::was_lost_with_pieces_away();
    let by_themselves = || {
        let ram = || super::ram::now().map_or(0, |ram| ram.all);
        let careful_bytes = stay_by_themselves(careful::on(Part::Pieces) || lost(), ram);
        let all_bytes = stay_on_all_radeons(xiaohu_native_core::switch::on("XIAOHU_NATIVE_RADEON_PIECES_ALL"), radeon, crate::panels::on_wine(), ram);
        careful_bytes.max(all_bytes)
    };
    let most = if asked.is_some() { stay_for(radeon, asked.as_deref()) } else { by_themselves() };
    if most != 0 {
        tracing::info!("memory: {} of the game's stay in reach of the card from when they are new (XIAOHU_NATIVE_PC_PIECES_STAY)", if most == u64::MAX { "all pieces".to_owned() } else { format!("up to {} MiB", most >> 20) });
    }
    MOST.store(most, Relaxed);
}

/// Whether a new piece stays; it is counted then.
fn stays(kept: &AtomicU64, most: u64, bytes: usize) -> bool {
    most != 0 && kept.fetch_update(Relaxed, Relaxed, |kept| kept.checked_add(bytes as u64).filter(|&all| all <= most)).is_ok()
}

fn opened(card: &ID3D12Device13, at: usize, bytes: usize) -> windows::core::Result<ID3D12Heap> {
    // SAFETY: memory of ours that nobody else knows of yet.
    unsafe {
        let heap: ID3D12Heap = card.OpenExistingHeapFromAddress1(at as *const c_void, bytes)?;
        careful::piece(card, &heap, at, bytes);
        // (Much of it the card is never shown: until it is, Windows may do with the pages as with any other. See `render::space`.)
        static KEPT: AtomicU64 = AtomicU64::new(0);
        if !stays(&KEPT, MOST.load(Relaxed), bytes) {
            card.Evict(&[Some(heap.cast::<ID3D12Pageable>()?)])?;
        }
        Ok(heap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_stay_on_a_radeon_that_is_asked_to_keep_them() {
        assert_eq!([None, Some("0"), Some("x"), Some("3072"), Some(" 1 ")].map(|asked| stay_for(true, asked)), [0, 0, 0, 3 << 30, u64::MAX]);
        assert_eq!([None, Some("3072"), Some("1")].map(|asked| stay_for(false, asked)), [0; 3]);
        // As many as there is room for, and a smaller one still after one that was too large.
        let kept = AtomicU64::new(0);
        assert_eq!([60, 50, 40, 1].map(|bytes| stays(&kept, 100, bytes)), [true, false, true, false]);
        assert!(!stays(&AtomicU64::new(0), 0, 0) && stays(&kept, u64::MAX, 1 << 40));
    }

    #[test]
    fn all_radeons_keep_pieces_only_with_the_switch_and_within_ram() {
        assert_eq!(stay_on_all_radeons(false, true, false, || unreachable!("off by default")), 0);
        assert_eq!(stay_on_all_radeons(true, false, false, || unreachable!("non-radeon")), 0);
        assert_eq!(stay_on_all_radeons(true, true, true, || unreachable!("wine")), 0);
        assert_eq!([8u64, 12, 16, 32].map(|gib| stay_on_all_radeons(true, true, false, || gib << 30)), [2 << 30, 3 << 30, 3 << 30, 3 << 30]);
        assert_eq!(stay_on_all_radeons(true, true, false, || 0), 3 << 30);
    }

    #[test]
    fn pieces_stay_by_themselves_on_an_rx_9000_with_rays_alone() {
        assert_eq!(stay_by_themselves(false, || unreachable!("nobody asks how much the PC has")), 0);
        assert_eq!([8u64, 16, 32].map(|gib| stay_by_themselves(true, || gib << 30)), [2 << 30, 4 << 30, u64::MAX]);
        assert_eq!(stay_by_themselves(true, || 0), 4 << 30);
    }

    #[test]
    fn only_a_radeon_lost_with_pieces_away_has_them_in_reach_the_next_time() {
        assert!(says_something(true, true, false, 0) && says_something(true, true, false, 4 << 30));
        // Not without the switch, on no other card, not under Wine, and not where all of them were in reach.
        assert!(![(false, true, false, 0), (true, false, false, 0), (true, true, true, 0), (true, true, false, u64::MAX)]
            .into_iter()
            .any(|(wanted, amds, wine, most)| says_something(wanted, amds, wine, most)));
    }

    #[test]
    fn an_address_leads_to_its_piece() {
        let at = new(3 * PAGE + 1, 2 << 20).unwrap();
        assert!(at.is_multiple_of(2 << 20) && at >= 1 << 32 && at + 4 * PAGE < 1 << 40);
        let piece = around(at + 4 * PAGE - 1).unwrap();
        assert_eq!((piece.from, piece.to), (at, at + 4 * PAGE));
        assert!(around(at - 1).is_none_or(|p| p.from != at) && around(at + 4 * PAGE).is_none_or(|p| p.from != at));
        // SAFETY: memory of this test's: it is there to its last byte, and empty.
        unsafe {
            let last = (at + 4 * PAGE - 1) as *mut u8;
            assert_eq!(last.read(), 0);
            last.write(5);
        }
    }

    #[test]
    fn pieces_fill_a_range_in_any_order() {
        let at = range(16 * PAGE, 0, false).unwrap();
        // From the middle, up to its neighbours, at both ends, and one that is all there is between two others.
        for (first, pages) in [(6, 2), (8, 1), (0, 1), (15, 1), (3, 3), (1, 2)] {
            assert!(around(at + first * PAGE).is_none() && fill(at + first * PAGE, pages * PAGE), "pages {first} to {}", first + pages);
            let piece = around(at + (first + pages) * PAGE - 1).unwrap();
            assert_eq!((piece.from, piece.to), (at + first * PAGE, at + (first + pages) * PAGE));
            // SAFETY: memory of this test's.
            unsafe { ((at + first * PAGE) as *mut usize).write(first) };
        }
        assert!(around(at + 9 * PAGE).is_none() && around(at + 14 * PAGE).is_none());
        // SAFETY: as above.
        assert!([0, 1, 3, 6, 8, 15].iter().all(|&first| unsafe { ((at + first * PAGE) as *const usize).read() } == first));
    }
}
