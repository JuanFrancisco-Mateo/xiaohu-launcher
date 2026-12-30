//! What an RX 9000 has otherwise while ray tracing is on, and no other card ever (`docs/RADEON.md`, "An RX 9000 with rays").
//!
//! Three of three such cards were lost with rays (29 Dec 2026), none without. Twice the card could not read an address where a heap still was. Why is not
//! known. So what our classic engine has otherwise there, and what needs no other program, is a part of its own here with a switch of its own
//! (`XIAOHU_NATIVE_RX9000_...`, `0`: off, `1`: on). By themselves only [`Part::Pieces`] and [`Part::Record`] are on: with 4.1.2's others an RX 9070 XT hung as the
//! world appeared, and with these two alone it went on (30 Dec 2026, one run of each: which of the others it was, or whether it was one, is not known).
//! What a lost card leaves behind says more there, too ([`super::crash`]): what of ours lies at the address, and before and behind it.
//!
//! Whoever does something otherwise asks [`on`]. That says no until [`begins`] has seen the card, and on any other card for good.
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock, PoisonError};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{IUnknown, Interface};

use super::record::{self, said};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// The game's own memory stays in reach of the card from when it is new ([`crate::system::pieces`]). Who reads there without being shown it reads what
    /// lies there, and the card goes on: it hides such a read and does not mend it.
    Pieces,
    /// What stands for bytes nobody bound has 4 GiB of addresses and no memory: noughts wherever a program looks. (It had 1 MiB, and the converter sends an
    /// offset that is out of all bounds to 64 bytes less than 2 GiB behind the beginning: to somebody else's memory, or to none.)
    Nothing,
    /// The card itself notes a structure in the list of places, in the list of commands that builds it: one that runs before that does not find it yet
    /// ([`super::rays::Rays::noted`]).
    Places,
    /// What a structure is built of counts as missing where it goes over the end of the piece of the game's memory that the card is shown.
    Inputs,
    /// A lost card says what lies around the address it could not read, and names all it had begun.
    Record,
    /// Before a first build only the pass that may not come back from an empty structure is left out, as in our classic engine. Radeons were
    /// reported to stop in the others too, and no loss of an RX 9000 on record came while a world was loading.
    Unbuilt,
    /// What shades the hits of rays waits for what was before it, sixteen at a time, and what is computed behind waits for it.
    Hits,
}

const ALL: [Part; 7] = [Part::Pieces, Part::Nothing, Part::Places, Part::Inputs, Part::Record, Part::Unbuilt, Part::Hits];

impl Part {
    fn switch(self) -> &'static str {
        match self {
            Part::Pieces => "XIAOHU_NATIVE_RX9000_PIECES",
            Part::Nothing => "XIAOHU_NATIVE_RX9000_NOTHING",
            Part::Places => "XIAOHU_NATIVE_RX9000_PLACES",
            Part::Inputs => "XIAOHU_NATIVE_RX9000_INPUTS",
            Part::Record => "XIAOHU_NATIVE_RX9000_RECORD",
            Part::Unbuilt => "XIAOHU_NATIVE_RX9000_UNBUILT",
            Part::Hits => "XIAOHU_NATIVE_RX9000_HITS",
        }
    }

    /// Whether it is on where nobody says anything of it.
    fn by_itself(self) -> bool {
        matches!(self, Part::Pieces | Part::Record)
    }

    /// Whether the player's PC has it, once it is known that the card is such a one.
    fn wanted(self) -> bool {
        if self.by_itself() { crate::system::ram::on(self.switch()) } else { xiaohu_native_core::switch::on(self.switch()) }
    }

    fn what(self) -> &'static str {
        match self {
            Part::Pieces => "the game's own memory stays in reach of the card (a read that strays there is hidden, not mended)",
            Part::Nothing => "what nobody bound has no end and no memory",
            Part::Places => "a structure counts as built from where the card builds it on",
            Part::Inputs => "a structure is not built of what goes over the end of its memory",
            Part::Record => "a lost card says what lies around the address",
            Part::Unbuilt => "before a first build only the endless pass is left out",
            Part::Hits => "what shades hits waits, sixteen at a time",
        }
    }
}

static ON: OnceLock<[bool; ALL.len()]> = OnceLock::new();

/// Whether any of this counts at all. `compiles`: this process only compiles pipelines.
fn applies(rx_9000: bool, rays: bool, wine: bool, compiles: bool) -> bool {
    rx_9000 && rays && !wine && !compiles
}

fn parts(applies: bool, wanted: impl Fn(Part) -> bool) -> [bool; ALL.len()] {
    if applies { ALL.map(wanted) } else { [false; ALL.len()] }
}

/// The renderer has its card: before any of the game's memory is made. `rays`: the player wants them, and the card has them.
pub(super) fn begins(rx_9000: bool, rays: bool) {
    let applies = applies(rx_9000, rays, crate::panels::on_wine(), super::prepare::only_compiles().is_some());
    let on = *ON.get_or_init(|| parts(applies, Part::wanted));
    if !applies {
        return;
    }
    for (part, on) in ALL.into_iter().zip(on) {
        let state = if on { "on" } else { "off" };
        tracing::info!("PC renderer: an RX 9000 with rays: {}: {state} ({}={})", part.what(), part.switch(), if on { "0: not" } else { "1: on" });
        record::line("rx9000", said!("{}: {}", part.what(), state));
    }
}

/// Whether this part is wanted here.
#[inline]
pub(crate) fn on(part: Part) -> bool {
    ON.get().is_some_and(|on| on[part as usize])
}

// ---- What lies where ---------------------------------------------------------------------------------------------------------------------

/// Something of ours at an address of the card's.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lies {
    bytes: u64,
    /// (Of words a record may have: `record/words.rs`.)
    what: &'static str,
    /// The game's address of it (0: it has none).
    own: u64,
}

pub(crate) const PUT_AWAY: &str = "the game's own memory, not shown";
pub(crate) const SHOWN: &str = "the game's own memory, shown";
pub(crate) const WINDOW: &str = "a window of the title's data";
pub(crate) const DATA: &str = "a heap for the title's data";
pub(crate) const STRUCTURES: &str = "the structures for rays";
pub(crate) const BESIDE: &str = "things beside the structures";
pub(crate) const PLACES: &str = "the list of structures";
pub(crate) const BENCH: &str = "what structures work in";
pub(crate) const NOTHING: &str = "a window with nothing in it";

static LIES: Mutex<BTreeMap<u64, Lies>> = Mutex::new(BTreeMap::new());

/// So many bytes at `va` are this from now on, for [`around`]. (Nothing without [`Part::Record`].)
pub(crate) fn lies(va: u64, bytes: u64, what: &'static str, own: u64) {
    if on(Part::Record) && va != 0 && bytes != 0 {
        put(&mut LIES.lock().unwrap_or_else(PoisonError::into_inner), va, Lies { bytes, what, own });
    }
}

/// What began at `va` is not there any more, or soon.
pub(super) fn gone(va: u64) {
    if on(Part::Record) {
        LIES.lock().unwrap_or_else(PoisonError::into_inner).remove(&va);
    }
}

/// (Whatever was there before is gone: no two of them share a byte.)
fn put(all: &mut BTreeMap<u64, Lies>, va: u64, new: Lies) {
    let over: Vec<u64> = all.range(..va + new.bytes).rev().take_while(|(from, l)| **from + l.bytes > va).map(|(from, _)| *from).collect();
    for from in over {
        all.remove(&from);
    }
    all.insert(va, new);
}

/// A heap over new memory of the game's: where the card has it. (A buffer over it says so, and goes again. One the card is never shown has no other.)
pub(crate) fn piece(device: &ID3D12Device, heap: &ID3D12Heap, at: usize, bytes: usize) {
    if !on(Part::Record) {
        return;
    }
    let desc = super::space::buffer_desc(bytes as u64, D3D12_RESOURCE_FLAG_ALLOW_CROSS_ADAPTER);
    let mut whole: Option<ID3D12Resource> = None;
    // SAFETY: a plain buffer over all of the caller's heap, and a query of it.
    let va = unsafe {
        let made = device.CreatePlacedResource(heap, 0, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut whole);
        whole.filter(|_| made.is_ok()).map_or(0, |whole| whole.GetGPUVirtualAddress())
    };
    lies(va, bytes as u64, PUT_AWAY, at as u64);
}

/// What of ours is at an address of the card's, before it and behind it; and whether there is something at it.
pub(super) fn around(va: u64) -> (bool, String) {
    // (Nobody waits for a lock when everything has stopped.)
    LIES.try_lock().map_or_else(|_| (false, String::new()), |all| around_in(&all, va))
}

fn around_in(all: &BTreeMap<u64, Lies>, va: u64) -> (bool, String) {
    let says = |l: &Lies| if l.own == 0 { format!("{} of {} bytes", l.what, l.bytes) } else { format!("{} at {:#x} of {} bytes", l.what, l.own, l.bytes) };
    let there = all.range(..=va).next_back().filter(|(from, l)| va - **from < l.bytes);
    let mut text = match there {
        Some((from, l)) => format!("; there is {}, it begins {} bytes before", says(l), va - from),
        None => "; nothing on our own list is there".to_owned(),
    };
    if let Some((from, l)) = all.range(..there.map_or(va, |(from, _)| *from)).next_back() {
        text += &format!("; before: {}, its end {} bytes before", says(l), va - (from + l.bytes));
    }
    if let Some((from, l)) = all.range(va + 1..).next() {
        text += &format!("; behind: {}, begins {} bytes behind", says(l), from - va);
    }
    (there.is_some(), text)
}

/// What of ours has `from` in it and ends before `va`, which somebody read counting from there.
pub(super) fn ends_before(from: u64, va: u64) -> Option<String> {
    LIES.try_lock().ok().and_then(|all| ends_before_in(&all, from, va))
}

fn ends_before_in(all: &BTreeMap<u64, Lies>, from: u64, va: u64) -> Option<String> {
    let (at, l) = all.range(..=from).next_back().filter(|(at, l)| from - **at < l.bytes && **at + l.bytes <= va)?;
    Some(if l.own == 0 { format!("{} of {} bytes, {} bytes in it", l.what, l.bytes, from - at) } else { format!("{} at {:#x} of {} bytes, {} bytes in it", l.what, l.own, l.bytes, from - at) })
}

/// Whether Windows means this one of ours by `object`. (Of what it names only the number is looked at: it may be gone.)
pub(super) fn is_same(ours: &ID3D12Heap, object: usize) -> bool {
    ours.as_raw() as usize == object || ours.cast::<IUnknown>().is_ok_and(|one| one.as_raw() as usize == object)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No other card, and no RX 9000 without rays: all numbers a card of these makers can have.
    #[test]
    fn nothing_is_otherwise_but_on_an_rx_9000_with_rays() {
        for maker in [0x1002, 0x10de, 0x8086, 0x1414] {
            for number in 0..=0xffff {
                let is_one = maker == 0x1002 && (0x7500..=0x75ff).contains(&number);
                let rx_9000 = super::super::card::is_rx_9000(maker, number);
                assert_eq!(applies(rx_9000, true, false, false), is_one, "{maker:#x}:{number:#x}");
                assert!(!applies(rx_9000, false, false, false), "{maker:#x}:{number:#x} without rays");
                assert!(!applies(rx_9000, true, true, false) && !applies(rx_9000, true, false, true), "{maker:#x}:{number:#x} under Wine, or only compiling");
            }
        }
        assert_eq!(parts(false, |_| unreachable!("nobody asks for a switch then")), [false; ALL.len()]);
        // (Nobody has seen a card in a test: so it is with every other test here, and each goes as it went.)
        assert!(!ALL.into_iter().any(on));
        lies(1 << 30, 1 << 20, PLACES, 0);
        assert!(LIES.lock().unwrap().is_empty(), "nothing is written down either");
    }

    #[test]
    fn each_part_has_a_switch_of_its_own() {
        assert_eq!(parts(true, |_| true), [true; ALL.len()]);
        for (n, part) in ALL.into_iter().enumerate() {
            assert_eq!(part as usize, n);
            let but_one = parts(true, |other| other.switch() != part.switch());
            assert_eq!(but_one.iter().filter(|on| !**on).count(), 1);
            assert!(!but_one[n], "{part:?}");
        }
    }

    /// What an RX 9070 XT played on with. The others are there for who sets them to 1.
    #[test]
    fn only_the_pieces_and_the_record_are_on_by_themselves() {
        assert_eq!(ALL.into_iter().filter(|part| part.by_itself()).collect::<Vec<_>>(), [Part::Pieces, Part::Record]);
    }

    #[test]
    fn what_lies_around_an_address_is_told_in_words_a_record_has() {
        let mut all = BTreeMap::new();
        put(&mut all, 0x1_0000, Lies { bytes: 0x1_0000, what: PUT_AWAY, own: 0x7000_0000 });
        put(&mut all, 0x3_0000, Lies { bytes: 0x1_0000, what: STRUCTURES, own: 0 });
        put(&mut all, 0x5_0000, Lies { bytes: 0x1_0000, what: BESIDE, own: 0 });
        let (is_there, text) = around_in(&all, 0x3_f000);
        assert!(is_there);
        assert_eq!(
            text,
            "; there is the structures for rays of 65536 bytes, it begins 61440 bytes before; before: the game's own memory, not shown at 0x70000000 of 65536 bytes, its \
             end 126976 bytes before; behind: things beside the structures of 65536 bytes, begins 69632 bytes behind"
        );
        let (is_there, nowhere) = around_in(&all, 0x2_f000);
        assert!(!is_there && nowhere.starts_with("; nothing on our own list is there; before: the game's own memory"), "{nowhere}");
        let all_of_them = [PUT_AWAY, SHOWN, WINDOW, DATA, STRUCTURES, BESIDE, PLACES, BENCH, NOTHING].map(|what| format!("; there is {what} of 1 bytes"));
        // (And what `crash.rs`, `files_card.rs` and `rays.rs` put behind it.)
        let others = [
            "; or it was read as of 0x716c40000, behind the end of the game's own memory, shown at 0x70000000 of 65536 bytes, 16 bytes in it",
            "; it is a heap for pictures, 33554432 bytes, 65536 held, 1 pieces in it, beside the card; by its size at 4096; there or before: 65536 bytes at 0, 64 x 64 x 1 of kind \
             98; before that: 1 bytes at 0; behind: 1 bytes at 2",
            "; it is a heap for the structures for rays, tile 32; a heap there is not on our own list",
        ]
        .map(str::to_owned);
        for text in all_of_them.iter().chain(&others).chain([&text, &nowhere]) {
            // (A record puts one space between its words, whatever was there.)
            assert_eq!(record::listed(text).to_string(), *text);
        }
        assert_eq!(around_in(&BTreeMap::new(), 5), (false, "; nothing on our own list is there".to_owned()));
        // What a read past all bounds began in, if that is not so long that the address is in it.
        assert_eq!(ends_before_in(&all, 0x1_0010, 0x7fff_0000).unwrap(), "the game's own memory, not shown at 0x70000000 of 65536 bytes, 16 bytes in it");
        assert_eq!([(0x1_0010, 0x1_f000), (0x2_0010, 0x7fff_0000)].map(|(from, va)| ends_before_in(&all, from, va)), [None, None]);
        // What comes later has the place of those before.
        put(&mut all, 0x3_8000, Lies { bytes: 0x2_0000, what: PLACES, own: 0 });
        assert_eq!(all.keys().copied().collect::<Vec<_>>(), [0x1_0000, 0x3_8000]);
    }
}
