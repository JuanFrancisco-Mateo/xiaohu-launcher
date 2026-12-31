//! Maps by numbers of our own or addresses, looked at for every draw: nobody picks such keys to make them collide, so they need no more than
//! a multiplication. (The standard library's way took 3 % of the recording threads.)
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::OnceLock;

/// `XIAOHU_NATIVE_PC_DRAW_FAST=0` turns it off (on by default): enables lock-free state-record lookup,
/// branchless root-table slot lookup, and 4-word folded view-row hashing across recording threads.
pub(crate) fn draw_fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::default_on("XIAOHU_NATIVE_PC_DRAW_FAST");
        if on {
            tracing::info!("PC renderer: draw-prep CPU fast path is ON (XIAOHU_NATIVE_PC_DRAW_FAST=0: not)");
        } else {
            tracing::info!("PC renderer: draw-prep CPU fast path is OFF (XIAOHU_NATIVE_PC_DRAW_FAST=0)");
        }
        on
    })
}

pub(crate) type Map<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<Sum>>;

#[derive(Clone, Copy)]
pub(crate) struct Sum(u64);

impl Default for Sum {
    #[inline]
    fn default() -> Sum {
        Sum(0x243f_6a88_85a3_08d3)
    }
}

impl Sum {
    /// Both halves of the product count: the low one alone leaves the low bits of an address on 256 bytes empty, which the maps take their
    /// places from.
    #[inline]
    fn add(&mut self, word: u64) {
        let product = u128::from(self.0 ^ word) * 0x9e37_79b9_7f4a_7c15;
        self.0 = product as u64 ^ (product >> 64) as u64;
    }
}

impl Hasher for Sum {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        words.iter().for_each(|w| self.add(u64::from_le_bytes(*w)));
        let n = rest.len();
        if n != 0 {
            let word = if n >= 4 {
                let lo = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
                let hi = u32::from_le_bytes([rest[n - 4], rest[n - 3], rest[n - 2], rest[n - 1]]);
                u64::from(lo) | (u64::from(hi) << ((n - 4) * 8))
            } else {
                u64::from(rest[0])
                    | (u64::from(rest[n >> 1]) << ((n >> 1) * 8))
                    | (u64::from(rest[n - 1]) << ((n - 1) * 8))
            };
            self.add(word);
        }
    }
    #[inline]
    fn write_u8(&mut self, n: u8) {
        self.add(n.into());
    }
    #[inline]
    fn write_u16(&mut self, n: u16) {
        self.add(n.into());
    }
    #[inline]
    fn write_u32(&mut self, n: u32) {
        self.add(n.into());
    }
    #[inline]
    fn write_u64(&mut self, n: u64) {
        self.add(n);
    }
    #[inline]
    fn write_u128(&mut self, n: u128) {
        self.add(n as u64);
        self.add((n >> 64) as u64);
    }
    #[inline]
    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }
    #[inline]
    fn write_i8(&mut self, n: i8) {
        self.add((n as u8).into());
    }
    #[inline]
    fn write_i16(&mut self, n: i16) {
        self.add((n as u16).into());
    }
    #[inline]
    fn write_i32(&mut self, n: i32) {
        self.add((n as u32).into());
    }
    #[inline]
    fn write_i64(&mut self, n: i64) {
        self.add(n as u64);
    }
    #[inline]
    fn write_i128(&mut self, n: i128) {
        self.write_u128(n as u128);
    }
    #[inline]
    fn write_isize(&mut self, n: isize) {
        self.add(n as usize as u64);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

/// Rows of numbers and one number for each: a map by such rows that takes no memory of the heap's for a row, as they come and go every frame.
#[derive(Default)]
pub(crate) struct Rows {
    /// Where each row begins in `all`, how long it is, and its number, by its sum.
    places: Map<u64, (u32, u32, u32)>,
    all: Vec<u32>,
}

impl Rows {
    pub(crate) fn clear(&mut self) {
        self.places.clear();
        self.all.clear();
    }

    pub(crate) fn get(&self, row: &[u32]) -> Option<u32> {
        let &(from, long, number) = self.places.get(&Self::sum(row))?;
        // (Two rows of one sum: the later one is known.)
        (self.all[from as usize..][..long as usize] == *row).then_some(number)
    }

    pub(crate) fn insert(&mut self, row: &[u32], number: u32) {
        self.places.insert(Self::sum(row), (self.all.len() as u32, row.len() as u32, number));
        self.all.extend_from_slice(row);
    }

    #[inline]
    fn sum(row: &[u32]) -> u64 {
        if draw_fast() {
            return Self::folded_sum(row);
        }
        let mut sum = Sum::default();
        sum.add(row.len() as u64);
        let (pairs, last) = row.as_chunks::<2>();
        pairs.iter().for_each(|&[a, b]| sum.add(u64::from(a) | u64::from(b) << 32));
        last.iter().for_each(|&a| sum.add(a.into()));
        sum.finish()
    }

    /// Four numbers with one 128-bit multiplication: a row of 15 views is looked up for every other draw.
    #[inline]
    fn folded_sum(row: &[u32]) -> u64 {
        const OTHER: u64 = 0x1319_8a2e_0370_7345;
        let two = |a: u32, b: u32| u64::from(a) | u64::from(b) << 32;
        let folded = |a: u64, b: u64| {
            let product = u128::from(a) * u128::from(b);
            product as u64 ^ (product >> 64) as u64
        };
        let mut sum = Sum::default().0 ^ row.len() as u64;
        let (fours, rest) = row.as_chunks::<4>();
        for &[a, b, c, d] in fours {
            sum = folded(sum ^ two(a, b), OTHER ^ two(c, d));
        }
        let mut last = [0; 4];
        last[..rest.len()].copy_from_slice(rest);
        // (Once more, for the places are taken from its low bits.)
        folded(folded(sum ^ two(last[0], last[1]), OTHER ^ two(last[2], last[3])), 0x9e37_79b9_7f4a_7c15)
    }
}

#[cfg(test)]
mod draw_fast_tests {
    use super::*;
    use std::ffi::OsStr;
    use xiaohu_native_core::switch::default_on_in;

    #[test]
    fn draw_fast_is_on_by_default_and_folded_sum_distinguishes_rows() {
        if std::env::var_os("XIAOHU_NATIVE_PC_DRAW_FAST").is_none() {
            assert!(draw_fast());
        }
        assert!(default_on_in("XIAOHU_NATIVE_PC_DRAW_FAST", None));
        assert!(default_on_in("XIAOHU_NATIVE_PC_DRAW_FAST", Some(OsStr::new("1"))));
        assert!(!default_on_in("XIAOHU_NATIVE_PC_DRAW_FAST", Some(OsStr::new("0"))));
        assert!(!default_on_in("XIAOHU_NATIVE_PC_DRAW_FAST", Some(OsStr::new("off"))));
        let a = Rows::folded_sum(&[1, 2, 3, 4, 5]);
        let b = Rows::folded_sum(&[1, 2, 3, 4, 6]);
        let c = Rows::folded_sum(&[1, 2, 3, 4]);
        let d = Rows::folded_sum(&[]);
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_ne!(c, d);
        assert_eq!(a, Rows::folded_sum(&[1, 2, 3, 4, 5]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_has_the_number_it_was_given_last() {
        let mut rows = Rows::default();
        let row = |i: u32| (0..i % 9).map(|k| i * 7 + k).chain([i]).collect::<Vec<_>>();
        (0..5000).for_each(|i| rows.insert(&row(i), i));
        assert!((0..5000).all(|i| rows.get(&row(i)) == Some(i)));
        assert_eq!([rows.get(&[]), rows.get(&[5000]), rows.get(&[1, 0])], [None; 3]);
        rows.insert(&row(17), 3);
        assert_eq!(rows.get(&row(17)), Some(3));
        // (A row of the same sum that is another one is not taken for it.)
        let place = rows.places[&Rows::sum(&row(18))];
        rows.places.insert(Rows::sum(&[1, 2, 3]), place);
        assert_eq!(rows.get(&[1, 2, 3]), None);
        rows.clear();
        assert_eq!(rows.get(&row(17)), None);
    }
    use std::hash::{BuildHasher, Hash};

    fn sum(key: impl Hash) -> u64 {
        BuildHasherDefault::<Sum>::default().hash_one(key)
    }

    /// How many of 4,096 places 4,096 keys come to, by the low bits: about 63 % of them where the places are as good as thrown.
    fn spread(key: impl Fn(u64) -> u64) -> usize {
        (0..4096).map(|i| key(i) & 4095).collect::<std::collections::HashSet<_>>().len()
    }

    #[test]
    fn keys_a_step_apart_come_to_different_places() {
        for step in [1, 16, 32, 256, 0x1_0000, 0x20_0000] {
            let n = spread(|i| sum(0x1_6800_0000 + i * step));
            assert!(n > 2300, "{n} places for addresses {step} apart");
            let n = spread(|i| sum((0x1_6800_0000 + i * step, 256u32)));
            assert!(n > 2300, "{n} places for pairs {step} apart");
        }
        let mut map = Map::default();
        for i in 0..1000u64 {
            map.insert(Box::<[u32]>::from([i as u32, 7, 9]), i);
        }
        assert!((0..1000u64).all(|i| map.get(&[i as u32, 7, 9][..]) == Some(&i)));
        assert_ne!(sum(&[1u8, 2, 3][..]), sum(&[1u8, 2, 3, 0][..]));
    }

    #[test]
    fn tail_write_matches_padded_little_endian_word_and_integer_writers_work() {
        for len in 0..=24 {
            let bytes: Vec<u8> = (0..len).map(|i| (i as u8).wrapping_mul(37).wrapping_add(11)).collect();
            let mut fast = Sum::default();
            fast.write(&bytes);
            let mut ref_sum = Sum::default();
            let (words, rest) = bytes.as_chunks::<8>();
            words.iter().for_each(|w| ref_sum.add(u64::from_le_bytes(*w)));
            if !rest.is_empty() {
                let mut last = [0u8; 8];
                last[..rest.len()].copy_from_slice(rest);
                ref_sum.add(u64::from_le_bytes(last));
            }
            assert_eq!(fast.finish(), ref_sum.finish(), "len={len}");
        }
        assert_ne!(sum(1i8), sum(-1i8));
        assert_ne!(sum(1u16), sum(2u16));
        assert_ne!(sum(1i16), sum(-1i16));
        assert_ne!(sum(1i32), sum(-1i32));
        assert_ne!(sum(1i64), sum(-1i64));
        assert_ne!(sum(1isize), sum(-1isize));
        assert_ne!(sum(1u128), sum(1u128 << 64));
        assert_ne!(sum(1i128), sum(-1i128));
    }
}
