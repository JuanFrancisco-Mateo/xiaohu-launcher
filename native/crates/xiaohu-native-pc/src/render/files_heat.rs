//! How much the card reads of the files' textures for the memory they take, and which heaps of them Windows is to take first when it takes some
//! (`XIAOHU_NATIVE_TEXTURE_HEAT=1`, off until runs have shown it; `docs/PC_RENDER.md`, "A full card").
//!
//! On a full card Windows moves heaps out, and the card reads what lies in them over the bus from then on, in every frame. In our logs of such cards nearly
//! all of that was textures in view, and nothing said which of those matter: a heap where all is in view counted as much as any other such heap, and on a
//! full card that is every one, for nothing is kept there for later. So Windows took any: the ground before the player as readily as a street far away.
//!
//! Nobody tells us what the card reads. What is known costs nothing: how many levels the engine leaves out of a texture, which goes by the distance of what
//! shows it, and how large it is. A picture is read for the pixels it covers, however many it has: of two that are equally near the larger one costs less for
//! each MiB. This does not know what is behind the player or a wall.
//!
//! Nothing is thrown out, moved or made coarser for it. Windows only hears an order ([`super::files_card`], `ranks`), and a texture that needs a place
//! anyway goes to its like, so that heaps become hot or cold as a whole.
use windows::Win32::Graphics::Direct3D12::{D3D12_RESIDENCY_PRIORITY, D3D12_RESIDENCY_PRIORITY_NORMAL};

pub(super) const SWITCH: &str = "XIAOHU_NATIVE_TEXTURE_HEAT";

/// Up to here a texture is hot, and from there on cold ([`cold`]).
const HOT: u32 = 2;
const COLD: u32 = 4;
/// Nobody shows it.
pub(super) const NOBODYS: u32 = 15;
/// The hottest third of the heaps; the coldest has 0.
pub(super) const HOTTEST: i32 = 2;

pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = super::limit::by_mode(SWITCH);
        if on {
            tracing::info!("PC renderer: Windows is told which textures in view the card reads least of, to take those first ({SWITCH}=1)");
        }
        on
    })
}

/// How cold a texture is, 0 for the hottest: two for each of the file's levels that are left out, one for each time its finest one, of so many bytes, is
/// four times as large as 64 KiB.
pub(super) fn cold(left_out: u32, finest: u64) -> u32 {
    2 * left_out.min(3) + ((finest >> 16).max(1).ilog2() / 2).min(4)
}

/// Whether it should not lie beside the card.
pub(super) fn is_hot(cold: u32) -> bool {
    cold <= HOT
}

/// About how much the card reads of so many bytes that are so cold: of a large picture as much as of a small one that is as near.
pub(super) fn reads(cold: u32, bytes: u64) -> u64 {
    (bytes << 8) >> (2 * cold)
}

/// The same for each MiB of the heap it lies in. (Windows takes whole heaps.)
pub(super) fn density(reads: u64, heap: u64) -> u64 {
    reads / (heap >> 20).max(1)
}

/// Where the coldest third of the bytes ends and the hottest begins, of heaps as ([`density`], bytes).
pub(super) fn thirds(mut heaps: Vec<(u64, u64)>) -> [u64; 2] {
    heaps.sort_unstable();
    let all: u64 = heaps.iter().map(|h| h.1).sum();
    [1, 2].map(|part| {
        let mut below = 0;
        let edge = heaps.iter().find(|h| {
            below += h.1;
            3 * below > part * all
        });
        edge.map_or(u64::MAX, |h| h.0)
    })
}

/// Which third a heap of this density belongs to; `was`: where it did. It changes only when it is over the edge by twice as much, so that none goes to and fro.
pub(super) fn step(density: u64, [low, high]: [u64; 2], was: Option<i32>) -> i32 {
    let plain = |d: u64| i32::from(d >= low) + i32::from(d >= high);
    match was {
        Some(was) => was.clamp(plain(density / 2), plain(density.saturating_mul(2))),
        None => plain(density),
    }
}

/// What Windows is told of a heap of this third with something in view. (Never less than what other programs have, as without it.)
pub(super) fn rank(step: i32) -> D3D12_RESIDENCY_PRIORITY {
    D3D12_RESIDENCY_PRIORITY(D3D12_RESIDENCY_PRIORITY_NORMAL.0 + step.clamp(0, HOTTEST))
}

/// The third a new heap begins in, by the first texture in it.
pub(super) fn first_step(cold: u32) -> i32 {
    if cold >= COLD { 0 } else { HOTTEST }
}

/// Whether a texture is among its like in a heap of this third (`None`: not looked at yet).
pub(super) fn suits(cold: u32, step: Option<i32>) -> bool {
    match step {
        Some(step) if is_hot(cold) => step > 0,
        Some(step) if cold >= COLD => step < HOTTEST,
        _ => true,
    }
}

/// Which heap goes first, the least of it, where textures go beside the card: the one that is read least; and of those beside it the one that is read most.
/// Else the one with the least in it, as before.
pub(super) fn turn(by_heat: bool, beside: bool, used: u64, reads: u64) -> u64 {
    match (by_heat, beside) {
        (false, _) => used,
        (true, false) => reads,
        (true, true) => u64::MAX - reads,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KIB: u64 = 1 << 10;
    const MIB: u64 = 1 << 20;

    #[test]
    fn what_is_near_and_small_is_hottest() {
        if std::env::var_os(SWITCH).is_none() {
            assert!(!on(), "nobody asked for it");
        }
        assert_eq!([16 * KIB, 64 * KIB, 256 * KIB, MIB, 4 * MIB, 16 * MIB, 1 << 30].map(|b| cold(0, b)), [0, 0, 1, 2, 3, 4, 4]);
        // The same file farther away: smaller, and colder all the same.
        assert_eq!([(0, 4 * MIB), (1, MIB), (2, 256 * KIB), (3, 64 * KIB), (9, 16 * KIB)].map(|(out, b)| cold(out, b)), [3, 4, 5, 6, 6]);
        // As much is read of a large one as of a small one that is as near, and hardly anything of one nobody shows.
        let near = |b: u64| reads(cold(0, b), b);
        assert_eq!(near(64 * KIB), near(4 * MIB));
        assert!(reads(cold(1, MIB), MIB) < near(MIB) && reads(NOBODYS, 4 * MIB) <= 1);
    }

    #[test]
    fn heaps_fall_into_thirds_and_stay_there() {
        let heaps: Vec<(u64, u64)> = (1..=9).map(|n| (n * 100, 32 * MIB)).collect();
        let edges = thirds(heaps);
        assert_eq!(edges, [400, 700]);
        assert_eq!([100, 399, 400, 699, 700, 900].map(|d| step(d, edges, None)), [0, 0, 1, 1, 2, 2]);
        // All alike: all count as much, and nothing in it: nothing to do.
        assert_eq!(step(5, thirds(vec![(5, MIB); 4]), None), HOTTEST);
        assert_eq!(thirds(Vec::new()), [u64::MAX; 2]);
        // A little over an edge changes nothing; far over it does.
        assert_eq!([350, 450, 790].map(|d| step(d, edges, Some(0))), [0, 0, 0]);
        assert_eq!([800, 1400].map(|d| step(d, edges, Some(0))), [1, 2]);
        assert_eq!([400, 350, 349, 100].map(|d| step(d, edges, Some(2))), [2, 2, 1, 0]);
        // Whatever it is, one that has changed does not go back for the same.
        for d in (0..2_000).step_by(7) {
            for was in 0..=HOTTEST {
                let now = step(d, edges, Some(was));
                assert_eq!(step(d, edges, Some(now)), now, "{d} from {was}");
            }
        }
    }

    #[test]
    fn like_goes_to_like_and_nothing_counts_less_than_other_programs() {
        assert_eq!([0, 1, 2].map(|s| suits(0, Some(s))), [false, true, true]);
        assert_eq!([0, 1, 2].map(|s| suits(6, Some(s))), [true, true, false]);
        assert!((0..=HOTTEST).all(|s| suits(3, Some(s))) && suits(0, None) && suits(6, None));
        assert_eq!([first_step(0), first_step(6)], [HOTTEST, 0]);
        assert_eq!([-5, 0, 1, 2, 9].map(|s| rank(s).0 - D3D12_RESIDENCY_PRIORITY_NORMAL.0), [0, 0, 1, 2, 2]);
        // Who leaves the card first, and who comes back first.
        let first = |by_heat: bool, beside: bool| [(10, 900), (20, 3)].into_iter().min_by_key(|&(used, reads)| turn(by_heat, beside, used, reads)).map(|h| h.0);
        assert_eq!([first(false, false), first(true, false), first(true, true)], [Some(10), Some(20), Some(10)]);
    }
}
