//! A ledger for people: what the changes of layout in our lists ask of a card that keeps its targets and its depth packed (`docs/PC_RENDER.md`,
//! "Barriers"). `XIAOHU_NATIVE_PC_LAYOUT_LEDGER=1`; off by itself, and then nothing is counted. It changes no barrier and no picture.
//!
//! A Radeon before the RX 9000 draws colour and depth in a packed form (DCC, HTILE), and a layout says whether that form may stay. AMD's own layer
//! under its drivers (PAL, `gfx9Image.cpp`, `InitLayoutStateMasks`) knows a packed state only for its graphics and compute engines, never for the one that
//! only copies, and unpacks at the barrier that leaves it (`gfx9Barrier.cpp`: `DccDecompress`, `ExpandDepthStencil`): one pass over the whole texture
//! each time, however little was drawn. Our home is `COMMON`, which every kind of queue may use. Microsoft's description of the barriers says of the
//! queue's own `DIRECT_QUEUE_COMMON` that it has "reduced decompress operations", and AMD's guide for its cards says "Avoid GENERAL / COMMON layouts
//! unless required". That the driver for Direct3D does as PAL's open part does is reckoned, not known: we have no such card.
//!
//! So this counts, of every change that takes a texture out of a layout it is drawn into, where it goes: to `COMMON`, to the direct queue's own layout
//! (`XIAOHU_NATIVE_PC_RENDER_NEAR=1`, [`super::layouts::Near`]), or to where shaders write it; how many of them as a list ended; and how many texels
//! each time. The counts are the same on any card, so a run on ours says what a Radeon is asked for, and a Radeon's run with and without
//! `RENDER_NEAR` says what that switch did.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::D3D12_BARRIER_LAYOUT_COMMON;

use super::layouts::{Layout, Near};
use super::textures::{DEPTH, TARGET};

const SWITCH: &str = "XIAOHU_NATIVE_PC_LAYOUT_LEDGER";

/// Whether changes are counted.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on(SWITCH);
        if on {
            tracing::info!("PC renderer: changes of layout are counted by where a target or a depth texture goes when it is no longer drawn into ({SWITCH}=1)");
        }
        on
    })
}

/// What is drawn into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Colour = 0,
    Depth = 1,
}

impl Kind {
    /// Of a texture with these flags; `None`: nothing is drawn into it, so it was never packed by drawing.
    pub(super) fn of(flags: u32) -> Option<Kind> {
        if flags & DEPTH != 0 {
            Some(Kind::Depth)
        } else if flags & TARGET != 0 {
            Some(Kind::Colour)
        } else {
            None
        }
    }
}

/// Where a texture goes from a layout it is drawn into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rest {
    /// The layout of every queue: a card that packs may have to unpack.
    Common = 0,
    /// The direct queue's own.
    Near = 1,
    /// Shaders write it.
    Written = 2,
}

const KINDS: usize = 2;
const RESTS: usize = 3;
/// Of each kind and each rest: times, times as a list ended, texels.
const EACH: usize = 3;
const ALL: usize = KINDS * RESTS * EACH;

static COUNTS: [AtomicU64; ALL] = [const { AtomicU64::new(0) }; ALL];
/// The frame at the line before.
static SINCE: AtomicU64 = AtomicU64::new(0);

fn at(kind: Kind, rest: Rest) -> usize {
    (kind as usize * RESTS + rest as usize) * EACH
}

/// Where a change from `from` to `to` takes a texture of this kind; `None`: it was not in a layout it is drawn into, or it stays in one.
pub(super) fn rest(kind: Kind, from: Layout, to: Layout, near: Near) -> Option<Rest> {
    if !matches!(from, Layout::Target | Layout::Depth | Layout::DepthRead) {
        return None;
    }
    // (Of a depth texture shaders write the twins: the texture itself is at home meanwhile, `layouts.rs`, `Change`.)
    let to = if kind == Kind::Depth && to == Layout::Written { Layout::Home } else { to };
    match to {
        Layout::Target | Layout::Depth | Layout::DepthRead => None,
        Layout::Written => Some(Rest::Written),
        Layout::Home | Layout::Open => Some(if to.api(near) == D3D12_BARRIER_LAYOUT_COMMON { Rest::Common } else { Rest::Near }),
    }
}

/// The texels of `mips` (first, count) in `slices` slices of a texture whose first level is `width` by `height`.
pub(super) fn texels(width: u64, height: u32, mips: [u32; 2], slices: u32) -> u64 {
    let level = |m: u32| (width >> m.min(63)).max(1) * u64::from((height >> m.min(31)).max(1));
    u64::from(slices.max(1)) * (mips[0]..mips[0].saturating_add(mips[1])).map(level).sum::<u64>()
}

/// One change of layout that goes to the card: of a texture with these `flags`, whose first level is `size`, in these levels (first, count) and so many
/// slices. `as_list_ended`: it is one of those that take everything home behind a list's last command.
#[allow(clippy::too_many_arguments)]
pub(super) fn change(flags: u32, size: (u64, u32), mips: [u32; 2], slices: u32, from: Layout, to: Layout, near: Near, as_list_ended: bool) {
    let Some(kind) = Kind::of(flags) else { return };
    let Some(rest) = rest(kind, from, to, near) else { return };
    let at = at(kind, rest);
    COUNTS[at].fetch_add(1, Relaxed);
    COUNTS[at + 1].fetch_add(u64::from(as_list_ended), Relaxed);
    COUNTS[at + 2].fetch_add(texels(size.0, size.1, mips, slices), Relaxed);
}

/// The line for the log, and the counts begin anew. `frame`: how many frames there were so far. `None`: nothing is counted.
pub(super) fn line(frame: u64) -> Option<String> {
    if !on() {
        return None;
    }
    let frames = frame.saturating_sub(SINCE.swap(frame, Relaxed));
    let mut taken = [0u64; ALL];
    for (t, count) in taken.iter_mut().zip(&COUNTS) {
        *t = count.swap(0, Relaxed);
    }
    Some(say(frames, &taken))
}

fn say(frames: u64, all: &[u64; ALL]) -> String {
    let each = frames.max(1) as f64;
    let of = |kind: Kind, rest: Rest| {
        let at = at(kind, rest);
        format!("{:.1} times ({:.1} as a list ended), {:.2} Mpx", all[at] as f64 / each, all[at + 1] as f64 / each, all[at + 2] as f64 / each / 1e6)
    };
    format!(
        "layouts ({SWITCH}=1): in {frames} frames, a frame: colour targets left for COMMON {}; for the direct queue's own layout {}; for what shaders write {}. Depth left for COMMON {}; for the direct queue's own layout {}",
        of(Kind::Colour, Rest::Common),
        of(Kind::Colour, Rest::Near),
        of(Kind::Colour, Rest::Written),
        of(Kind::Depth, Rest::Common),
        of(Kind::Depth, Rest::Near),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::textures::UNORDERED;

    #[test]
    fn only_what_is_drawn_into_has_a_kind() {
        assert_eq!([TARGET, TARGET | UNORDERED, DEPTH, DEPTH | UNORDERED, UNORDERED, 0].map(Kind::of), [Some(Kind::Colour), Some(Kind::Colour), Some(Kind::Depth), Some(Kind::Depth), None, None]);
    }

    #[test]
    fn a_change_counts_by_where_it_takes_what_was_drawn_into() {
        // Home is COMMON without the queue's own layouts, and the queue's own with them; what is opened for a library is COMMON with either.
        for (near, home) in [(Near::No, Rest::Common), (Near::Home, Rest::Near), (Near::Written, Rest::Near)] {
            assert_eq!(rest(Kind::Colour, Layout::Target, Layout::Home, near), Some(home));
            assert_eq!(rest(Kind::Depth, Layout::Depth, Layout::Home, near), Some(home));
            assert_eq!(rest(Kind::Depth, Layout::DepthRead, Layout::Home, near), Some(home), "depth that was only tested is packed still");
            assert_eq!(rest(Kind::Colour, Layout::Target, Layout::Open, near), Some(Rest::Common));
            assert_eq!(rest(Kind::Colour, Layout::Target, Layout::Written, near), Some(Rest::Written));
            // Shaders write a depth texture's twins: it goes home itself.
            assert_eq!(rest(Kind::Depth, Layout::Depth, Layout::Written, near), Some(home));
            // What stays something that is drawn into, and what was not, count nowhere.
            assert_eq!(rest(Kind::Depth, Layout::Depth, Layout::DepthRead, near), None);
            assert_eq!(rest(Kind::Depth, Layout::DepthRead, Layout::Depth, near), None);
            for from in [Layout::Home, Layout::Open, Layout::Written] {
                for to in [Layout::Home, Layout::Open, Layout::Written, Layout::Target, Layout::Depth, Layout::DepthRead] {
                    assert_eq!(rest(Kind::Colour, from, to, near), None, "{from:?} to {to:?}");
                }
            }
        }
    }

    #[test]
    fn texels_are_those_of_the_levels_and_slices_named() {
        assert_eq!(texels(2560, 1440, [0, 1], 1), 2560 * 1440);
        assert_eq!(texels(256, 128, [0, 3], 2), 2 * (256 * 128 + 128 * 64 + 64 * 32));
        assert_eq!(texels(256, 128, [7, 2], 1), 2 + 1, "no level is smaller than one texel either way");
        assert_eq!(texels(64, 64, [0, 0], 6), 0);
        assert_eq!(texels(64, 64, [2, 1], 0), 16 * 16, "one slice at the least");
    }

    #[test]
    fn the_line_says_what_a_frame_had() {
        let mut all = [0u64; ALL];
        let common = at(Kind::Colour, Rest::Common);
        (all[common], all[common + 1], all[common + 2]) = (2000, 430, 10 * 2_000_000);
        let near = at(Kind::Depth, Rest::Near);
        (all[near], all[near + 1], all[near + 2]) = (5, 0, 1_000_000);
        let said = say(10, &all);
        assert!(said.contains("in 10 frames") && said.contains("colour targets left for COMMON 200.0 times (43.0 as a list ended), 2.00 Mpx"), "{said}");
        assert!(said.ends_with("Depth left for COMMON 0.0 times (0.0 as a list ended), 0.00 Mpx; for the direct queue's own layout 0.5 times (0.0 as a list ended), 0.10 Mpx"), "{said}");
        // (No frame yet: what there is stands as it is.)
        assert!(say(0, &all).contains("COMMON 2000.0 times"));
    }

    #[test]
    fn what_is_not_drawn_into_and_what_stays_is_not_counted() {
        // (The counts are the process's: only this test adds to them, and only to one place.)
        let here = at(Kind::Colour, Rest::Written);
        let before = [0, 1, 2].map(|n| COUNTS[here + n].load(Relaxed));
        change(UNORDERED, (64, 64), [0, 1], 1, Layout::Target, Layout::Written, Near::No, false);
        change(TARGET | UNORDERED, (64, 64), [0, 1], 1, Layout::Home, Layout::Written, Near::No, false);
        assert_eq!([0, 1, 2].map(|n| COUNTS[here + n].load(Relaxed)), before);
        change(TARGET | UNORDERED, (64, 32), [0, 2], 3, Layout::Target, Layout::Written, Near::No, true);
        assert_eq!([0, 1, 2].map(|n| COUNTS[here + n].load(Relaxed) - before[n]), [1, 1, 3 * (64 * 32 + 32 * 16)]);
    }
}
