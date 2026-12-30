//! The two programs that give each point the light of the probes round it (`CS_FinalGather_0_1_1_0`, `CS_FinalGather_1_1_1_0`), for every
//! other point alone where the host's word ([`USER_HALVES`]) is not 0.
//!
//! The title has that way itself: with a word of its constants set, four groups light the points of a tile of 16 x 16 whose x and y make an
//! even sum, in place of eight that light all. But then it asks for half as many groups too and mixes with another program, and where the game
//! switches the three is not known. So its own way is taken here with the groups of the usual one: the first four of a tile's eight are the
//! title's four, and the others get a corner outside the picture, at which the program leaves before it reads or writes a picture. The points
//! left out get their light in our `34fb51b8a0312e82` (`shaders/replace/light_nearby.hlsli`), which has a word of the same kind.
//!
//! With the word 0, or where the title goes that way itself, every value is the title's. Only in what is made for NVIDIA's cards
//! ([`crate::emit::lean`]): on the others the title's own program stands behind these two, and it fills nothing.
use super::raw_light::With;
use super::*;
use crate::emit::shader::USER_HALVES;

/// Where such a program has what is changed, by the offset of the instruction in the title's code.
#[derive(Clone, Copy)]
struct Place {
    hash: u64,
    /// The load of the title's word (0: all points), and the register it comes in.
    word: (usize, u8),
    /// What works the tile's number out of the group's, and the register it reads the group's in.
    group: (usize, u8),
    /// What makes the tile's corner (y << 16 | x) one number for the wave, and the register it writes.
    corner: (usize, u8),
}

const PLACES: [Place; 2] = [
    Place { hash: 0x2dc3_64df_5d32_78b8, word: (0x30, 79), group: (0x50, 6), corner: (0x80, 72) },
    Place { hash: 0x940c_2635_dc13_12f4, word: (0x48, 95), group: (0x70, 6), corner: (0xb8, 97) },
];

/// A corner no picture reaches.
const OUTSIDE: u32 = u32::MAX;

#[derive(Default)]
pub(super) struct Halves {
    place: Option<Place>,
    /// Whether the group has nothing to do, once that is known.
    idle: Option<V>,
    done: bool,
}

impl Halves {
    pub(super) fn of_now() -> Self {
        let hash = crate::emit::by_hash::current_hash();
        let place = PLACES.into_iter().find(|p| p.hash == hash).filter(|_| crate::emit::lean());
        Self { place, ..Self::default() }
    }

    /// An error where one of the places was not met.
    pub(super) fn whole(&self) -> Result<(), Stop> {
        if self.place.is_none() || self.done { Ok(()) } else { Err(unsupported(0, "a place of every other point's light that is not there")) }
    }
}

/// Of a group of the usual way, eight to a tile: the group of the title's other way it stands for, four to a tile, and not 0 if that one is
/// done by another group already.
fn halved<W: Copy>(group: W, mut op: impl FnMut(Bin, W, With<W>) -> W) -> (W, W) {
    use With::{Number, Word};
    let tile = op(Bin::LShr, group, Number(3));
    let first = op(Bin::Shl, tile, Number(2));
    let which = op(Bin::And, group, Number(3));
    (op(Bin::Or, first, Word(which)), op(Bin::And, group, Number(4)))
}

impl Lower<'_> {
    pub(super) fn halves_after(&mut self, b: usize, i: usize) -> Result<(), Stop> {
        let Some(place) = self.half_points.place else { return Ok(()) };
        let at = self.x.p.blocks[b].insts[i].machine.offset;
        if at == place.word.0 {
            self.close_span();
            self.halves_begin(b, i, place).map_err(|why| unsupported(at, why))?;
        } else if at == place.corner.0 {
            self.close_span();
            self.halves_leave(b, i, place).map_err(|why| unsupported(at, why))?;
        }
        Ok(())
    }

    fn halves_begin(&mut self, b: usize, i: usize, place: Place) -> Result<(), Why> {
        let word = self.x.p.blocks[b].insts[i].write(Reg::S(place.word.1)).ok_or("the title's word for every other point")?;
        let group = self.raw_value(place.group.0, Reg::S(place.group.1))?;
        let (own_word, own_group) = (self.i32_of(word)?, self.i32_of(group)?);
        let asked = self.host_word(RootType::Other(USER_HALVES), 0, 0);
        let (new_group, rest) = halved(own_group, |op, a, with| self.light_op(op, a, with));
        let c = self.cur;
        let m = &mut self.s.m;
        let (none, one) = (m.i32(0), m.i32(1));
        // (Where the title goes that way itself, it asks for four groups a tile.)
        let all = m.cmp(c, pred::EQ, own_word, none);
        let asked = m.cmp(c, pred::NE, asked, none);
        let on = m.bin(c, Bin::And, all, asked);
        let rest = m.cmp(c, pred::NE, rest, none);
        let rest = m.bin(c, Bin::And, on, rest);
        let new_group = m.select(c, on, new_group, own_group);
        let new_word = m.select(c, on, one, own_word);
        self.light_put(word, new_word);
        self.light_put(group, new_group);
        self.half_points.idle = Some(rest);
        Ok(())
    }

    fn halves_leave(&mut self, b: usize, i: usize, place: Place) -> Result<(), Why> {
        let idle = self.half_points.idle.ok_or("the title's word for every other point, before the tile")?;
        let corner = self.x.p.blocks[b].insts[i].write(Reg::S(place.corner.1)).ok_or("a tile's corner")?;
        let own = self.i32_of(corner)?;
        let c = self.cur;
        let outside = self.s.m.i32(OUTSIDE);
        let new = self.s.m.select(c, idle, outside, own);
        self.light_put(corner, new);
        self.half_points.done = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(op: Bin, a: u32, b: With<u32>) -> u32 {
        let (With::Word(b) | With::Number(b)) = b;
        match op {
            Bin::And => a & b,
            Bin::Or => a | b,
            Bin::Shl => a << b,
            Bin::LShr => a >> b,
            _ => unreachable!(),
        }
    }

    /// The point a thread works on, as the title's code has it.
    fn point(tiles: &[[u32; 2]], group: u32, thread: [u32; 2], other: bool, idle: bool) -> [u32; 2] {
        let (shift, mask) = if other { (2, 2) } else { (3, 6) };
        let corner = if idle { [OUTSIDE & 0xffff, OUTSIDE >> 16] } else { tiles[(group >> shift) as usize] };
        let x = ((group << 3) & 8) + thread[0];
        let y = ((group & mask) << 1) + thread[1];
        [corner[0] + x, corner[1] + if other { ((corner[0] + x) & 1) + (y << 1) } else { y }]
    }

    #[test]
    fn a_tiles_eight_groups_light_every_other_point_once_and_nothing_else() {
        let tiles = [[0, 0], [160, 16], [2544, 1424]];
        let mut lit = std::collections::BTreeMap::new();
        let mut outside = 0;
        for group in 0..8 * tiles.len() as u32 {
            let (new, rest) = halved(group, number);
            assert_eq!(new >> 2, group >> 3, "the same tile");
            for thread in (0..32).map(|t| [t % 8, t / 8]) {
                let [x, y] = point(&tiles, new, thread, true, rest != 0);
                if x >= 16384 && y >= 16384 {
                    outside += 1;
                } else {
                    *lit.entry([x, y]).or_insert(0) += 1;
                }
            }
        }
        assert_eq!(outside, 128 * tiles.len());
        let wanted: Vec<[u32; 2]> = tiles.iter().flat_map(|t| (0..256).map(move |n| [t[0] + n % 16, t[1] + n / 16])).filter(|p| (p[0] + p[1]) % 2 == 0).collect();
        assert_eq!(lit.len(), wanted.len());
        assert!(wanted.iter().all(|p| lit.get(p) == Some(&1)));
        // (The picture of half the size takes its points from those with even numbers both ways.)
        assert_eq!(lit.keys().filter(|p| p[0] % 2 == 0 && p[1] % 2 == 0).count(), 64 * tiles.len());
    }

    #[test]
    fn the_usual_way_lights_all_as_it_was_read() {
        let lit: std::collections::BTreeSet<_> = (0..8).flat_map(|g| (0..32).map(move |t| point(&[[32, 48]], g, [t % 8, t / 8], false, false))).collect();
        assert_eq!(lit.len(), 256);
    }
}
