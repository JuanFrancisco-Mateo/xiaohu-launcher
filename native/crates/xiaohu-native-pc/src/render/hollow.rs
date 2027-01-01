//! Memory of the card's that only hits of rays need, in a run without rays (`XIAOHU_NATIVE_RAYLESS_SMALL=1`; `docs/PC_RENDER.md`, "Light without rays").
//!
//! The engine makes some buffers at its start and keeps them for good: what its light caches' rays hit, which program shades which hit, and the lists of
//! hits sorted by that. They are as large as if every ray hit something else: 128 MiB at every size of the picture. Without rays nothing is ever hit. In five
//! recorded frames without rays (1 Jan 2027: a street by day, at night, in rain, a tunnel, under a house) the only programs that read one of them are
//! `CS_RaytracingResolve` and `CS_DummyResolve`, which run over nothing then, and those that sort for the two. Some others write there still: what has no
//! memory behind it takes that and keeps nothing, and reads as noughts (Microsoft's page for `D3D12_TILED_RESOURCES_TIER`, tier 2, which the renderer asks
//! for anyway).
//!
//! Nothing in a buffer says what it is for, and a size alone is no name. But the engine has the objects of all its light's buffers in one block, [`EACH`]
//! bytes apart, so those of ours stand at fixed distances from each other ([`GROUP`], the same in the recordings of four runs), three beside a twin of the same
//! size that is needed. Only where all of them are there with their own lengths does the memory go ([`Space::hollow`](super::space::Space::hollow)); in another
//! build of the game none does.
use std::sync::OnceLock;

use crate::engine::parts::HITS_REST;

pub(super) const SWITCH: &str = "XIAOHU_NATIVE_RAYLESS_SMALL";
/// The bytes of a buffer object of the engine's in that block.
const EACH: usize = 0x60;

/// One sorted list has room for so many hits of each program, and a word more; two bytes each.
const A_LIST: u64 = 0x4001 * 2;
/// The list for the light caches, and the one for the rays of the picture, which has places for misses and for what the screen shows as well.
const SORTED: u64 = 361 * A_LIST;
const OF_THE_PICTURE: u64 = 363 * (A_LIST + 2);

/// Which object it is, counted from the first; how long its buffer is; whether only hits need it. (The others are there to be recognised.)
const GROUP: [(usize, u64, bool); 15] = [
    // What the rays of the probes on the screen's surfaces hit, which program shades it, and the sorted list of those.
    (0, 12 << 20, true),
    (1, 4 << 20, true),
    (2, 4 << 20, true),
    // The same for the second cache: two, then below the list.
    (3, 24 << 20, true),
    (4, 8 << 20, true),
    (8, SORTED, true),
    (17, SORTED, true),
    (18, 8 << 20, true),
    (22, SORTED, true),
    // Reflections on solid things, on what one sees through, and on water: the list the misses are in, and the other one.
    (72, OF_THE_PICTURE, false),
    (73, OF_THE_PICTURE, true),
    (77, OF_THE_PICTURE, false),
    (78, OF_THE_PICTURE, true),
    (82, OF_THE_PICTURE, false),
    (83, OF_THE_PICTURE, true),
];

/// Whether the switch is on and there are no rays in this run.
pub(super) fn small() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on(SWITCH) && !super::light::rays())
}

/// Whether what would read them rests for all of the run: then it is known that nobody does.
pub(super) fn wanted() -> bool {
    small() && HITS_REST.wanted() && !HITS_REST.turns()
}

/// The buffers only hits need, if the one of `object`, `len` bytes long, is the last of the group to come. `is`: the address and the length of the buffer an
/// object has now.
pub(super) fn group(object: usize, len: u64, is: impl Fn(usize) -> Option<(u64, u64)>) -> Option<Vec<(u64, u64)>> {
    // (Nearly every buffer ends here.)
    if !GROUP.iter().any(|&(_, of, _)| of == len) {
        return None;
    }
    GROUP.iter().filter(|&&(_, of, _)| of == len).find_map(|&(n, ..)| {
        let first = object.checked_sub(n * EACH)?;
        let all: Option<Vec<_>> = GROUP.iter().map(|&(n, of, hits)| is(first + n * EACH).filter(|there| there.1 == of).map(|there| (there, hits))).collect();
        Some(all?.into_iter().filter(|one| one.1).map(|one| one.0).collect())
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn the_lengths_are_those_of_the_recordings() {
        assert_eq!((SORTED, OF_THE_PICTURE), (0xb4_82d2, 0xb5_85ac));
        let all: u64 = GROUP.iter().filter(|one| one.2).map(|one| one.1).sum();
        assert_eq!(all >> 20, 127);
    }

    #[test]
    fn memory_goes_only_where_the_whole_group_is_there() {
        let first = 0x1_1904_94e0;
        let all: HashMap<usize, (u64, u64)> = GROUP.iter().map(|&(n, len, _)| (first + n * EACH, ((n as u64 + 1) << 32, len))).collect();
        let of = |there: &HashMap<usize, (u64, u64)>, n: usize| {
            let (_, len, _) = *GROUP.iter().find(|one| one.0 == n).unwrap();
            group(first + n * EACH, len, |object| there.get(&object).copied())
        };
        // Whichever of them comes last.
        for (n, ..) in GROUP {
            let those = of(&all, n).expect("all are there");
            assert_eq!(those.len(), 12);
            assert!(!those.iter().any(|one| [73, 78, 83].contains(&(one.0 >> 32))), "the twins the misses are in keep theirs");
        }
        // One is missing, or is another buffer.
        for (gone, ..) in GROUP {
            let mut some = all.clone();
            some.remove(&(first + gone * EACH));
            assert!(GROUP.iter().filter(|one| one.0 != gone).all(|one| of(&some, one.0).is_none()), "{gone}");
            some.insert(first + gone * EACH, (1 << 32, 64));
            assert!(of(&some, if gone == 0 { 1 } else { 0 }).is_none(), "{gone}");
        }
        assert!(group(first, 4096, |_| unreachable!("a length of none of them")).is_none());
    }
}
