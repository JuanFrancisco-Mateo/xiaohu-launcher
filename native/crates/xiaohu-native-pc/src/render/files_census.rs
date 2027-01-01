//! Which of the files' textures take the card's memory, and which go to and fro (`XIAOHU_NATIVE_FILES_CENSUS=1`, off by itself; `docs/PC_RENDER.md`,
//! "The files' textures").
//!
//! The line of the files' textures says how many MiB are shown and how many are kept for later, and no more. On a card of 8 GB that is the largest thing
//! anybody can still choose about, and nothing said of what it is made: how large the textures are, how much of it is their first level alone (three
//! quarters of a texture that has all its levels), how many have every level their file has, and what the kept ones are. This counts it, once for each
//! texture, whoever shows it.
//!
//! And it counts what comes back: a picture that is asked for from the very level it had before its last change, within [`SOON`]. That is the to and fro
//! which costs a read, an unpacking and a copy each time unless a kept texture answers it.
//!
//! It changes nothing. On, each report looks at every record with the books held in portions, and each change of a texture's levels looks into a table.
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub(super) const SWITCH: &str = "XIAOHU_NATIVE_FILES_CENSUS";

/// A picture that is asked for again from the level it had before its last change comes back, if that is no longer ago.
pub(super) const SOON: Duration = Duration::from_secs(10);
/// So many pictures' last changes are remembered; past it the table begins anew.
const REMEMBERED: usize = 1 << 17;
/// The classes of size: the longer side of the first level a texture holds, from so many texels on.
const SIDES: [u32; 6] = [4096, 2048, 1024, 512, 256, 0];
/// So many formats are named, the ones with the most bytes.
const FORMATS: usize = 5;

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on(SWITCH);
        if on {
            tracing::info!("PC renderer: the files' textures are counted by size, kind and format, and those that come back soon ({SWITCH}=1)");
        }
        on
    })
}

/// Who has a texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum How {
    /// A handle for a whole set of levels.
    Whole,
    /// A handle whose texture grows and shrinks in its place.
    InPlace,
    /// It came whole with its resource.
    Loaded,
    /// It lies in memory of the title's own.
    Own,
    /// Nobody shows it: it is kept for later.
    Kept,
}

/// A texture on the card.
#[derive(Clone, Copy, Debug)]
pub(super) struct Seen {
    pub(super) how: How,
    /// The longer side of the first level it holds, in texels, and that level's bytes.
    pub(super) side: u32,
    pub(super) first: u64,
    /// All its bytes on the card.
    pub(super) bytes: u64,
    /// Levels of the file it does not hold.
    pub(super) left_out: u32,
    pub(super) format: u32,
}

/// Textures of one class: how many, their bytes, the bytes of their first levels, and those that hold every level of their file, with their bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Class {
    count: u64,
    bytes: u64,
    first: u64,
    whole: u64,
    whole_bytes: u64,
}

impl Class {
    fn add(&mut self, s: &Seen) {
        self.count += 1;
        self.bytes += s.bytes;
        self.first += s.first.min(s.bytes);
        self.whole += u64::from(s.left_out == 0);
        self.whole_bytes += if s.left_out == 0 { s.bytes } else { 0 };
    }
}

fn class_of(side: u32) -> usize {
    SIDES.iter().position(|&from| side >= from).unwrap_or(SIDES.len() - 1)
}

/// What one look counted.
#[derive(Debug, Default)]
pub(super) struct Census {
    /// Shown, by size and by who has them (whole, in place, loaded, the title's own), and kept, by size.
    shown: [[Class; 4]; SIDES.len()],
    kept: [Class; SIDES.len()],
    formats: BTreeMap<u32, (u64, u64)>,
}

impl Census {
    pub(super) fn add(&mut self, s: Seen) {
        let size = class_of(s.side);
        match s.how {
            How::Whole => self.shown[size][0].add(&s),
            How::InPlace => self.shown[size][1].add(&s),
            How::Loaded => self.shown[size][2].add(&s),
            How::Own => self.shown[size][3].add(&s),
            How::Kept => self.kept[size].add(&s),
        }
        let f = self.formats.entry(s.format).or_default();
        *f = (f.0 + 1, f.1 + s.bytes);
    }

    /// The line's part, after `fro` ([`Fro::line`]).
    pub(super) fn line(&self, fro: &str) -> String {
        let mib = |bytes: u64| (bytes + (1 << 19)) >> 20;
        let name = |n: usize| if SIDES[n] == 0 { format!("below {}", SIDES[n - 1]) } else { format!("{}", SIDES[n]) };
        let shown: Vec<&Class> = self.shown.iter().flatten().collect();
        let all = |of: fn(&Class) -> u64| -> u64 { shown.iter().map(|c| of(c)).sum() };
        let sizes: Vec<String> = (0..SIDES.len())
            .filter_map(|n| {
                let [w, g, l, o] = self.shown[n];
                let count = w.count + g.count + l.count + o.count;
                (count > 0).then(|| {
                    format!(
                        "{} {count} with {} MiB ({} whole sets, {} in place, {} loaded, {} the title's own; first levels {}, with every level {})",
                        name(n),
                        mib(w.bytes + g.bytes + l.bytes + o.bytes),
                        mib(w.bytes),
                        mib(g.bytes),
                        mib(l.bytes),
                        mib(o.bytes),
                        mib(w.first + g.first + l.first + o.first),
                        mib(w.whole_bytes + g.whole_bytes + l.whole_bytes + o.whole_bytes),
                    )
                })
            })
            .collect();
        let kept: Vec<String> =
            (0..SIDES.len()).filter(|&n| self.kept[n].count > 0).map(|n| format!("{} {} with {} MiB", name(n), self.kept[n].count, mib(self.kept[n].bytes))).collect();
        let mut formats: Vec<(u64, u64, u32)> = self.formats.iter().map(|(&format, &(count, bytes))| (bytes, count, format)).collect();
        formats.sort_unstable_by(|a, b| b.cmp(a));
        let formats: Vec<String> = formats.iter().take(FORMATS).map(|&(bytes, count, format)| format!("{format}: {count} with {} MiB", mib(bytes))).collect();
        format!(
            "; census ({SWITCH}=1): shown {} with {} MiB, of that {} MiB first levels and {} MiB in {} that have every level of their file; by the longer \
             side of the first level: {}; kept for later {} with {} MiB: {}; formats by bytes: {}{fro}",
            all(|c| c.count),
            mib(all(|c| c.bytes)),
            mib(all(|c| c.first)),
            mib(all(|c| c.whole_bytes)),
            all(|c| c.whole),
            if sizes.is_empty() { "none".to_owned() } else { sizes.join(", ") },
            self.kept.iter().map(|c| c.count).sum::<u64>(),
            mib(self.kept.iter().map(|c| c.bytes).sum()),
            if kept.is_empty() { "none".to_owned() } else { kept.join(", ") },
            if formats.is_empty() { "none".to_owned() } else { formats.join(", ") },
        )
    }
}

/// Pictures that come back: for each, the first level it was last asked for from, the one before that, and when that changed.
#[derive(Debug, Default)]
pub(super) struct Fro {
    last: HashMap<(u32, u32), (u32, Option<u32>, Instant)>,
    /// Changes looked at, and of these, those that came back: all, the ones that made it finer, the bytes of their sets, and those nothing on the card
    /// answered, which were read, with their bytes.
    changes: u64,
    back: u64,
    finer: u64,
    bytes: u64,
    read: u64,
    read_bytes: u64,
}

impl Fro {
    /// The picture `(path, index)` is asked for from level `first` on at `now`, a set of so many bytes in the file; `answered`: the card has it, and nothing
    /// is read. Whether it came back. (Another handle that asks for the level the picture has changes nothing.)
    pub(super) fn asked(&mut self, picture: (u32, u32), first: u32, bytes: u64, answered: bool, now: Instant) -> bool {
        if self.last.len() >= REMEMBERED && !self.last.contains_key(&picture) {
            self.last.clear();
        }
        let Some(&(had, before, when)) = self.last.get(&picture) else {
            self.last.insert(picture, (first, None, now));
            return false;
        };
        if had == first {
            return false;
        }
        self.changes += 1;
        let back = before == Some(first) && now.saturating_duration_since(when) <= SOON;
        if back {
            self.back += 1;
            self.finer += u64::from(first < had);
            self.bytes += bytes;
            self.read += u64::from(!answered);
            self.read_bytes += if answered { 0 } else { bytes };
        }
        self.last.insert(picture, (first, Some(had), now));
        back
    }

    pub(super) fn line(&self) -> String {
        format!(
            "; to and fro: of {} changes of a picture's first level {} went back to the one before within {} s ({} of them finer), sets of {} MiB; {} with {} \
             MiB had to be read again",
            self.changes,
            self.back,
            SOON.as_secs(),
            self.finer,
            self.bytes >> 20,
            self.read,
            self.read_bytes >> 20,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(how: How, side: u32, bytes: u64, left_out: u32) -> Seen {
        Seen { how, side, first: bytes * 3 / 4, bytes, left_out, format: 98 }
    }

    /// Each texture is counted in its class of size and under who has it; the kept ones apart.
    #[test]
    fn textures_are_counted_by_size_and_by_who_has_them() {
        assert_eq!([8192, 4096, 4095, 2048, 1024, 600, 256, 255, 1].map(class_of), [0, 0, 1, 1, 2, 3, 4, 5, 5]);
        let mut c = Census::default();
        c.add(seen(How::Whole, 2048, 4 << 20, 0));
        c.add(seen(How::Whole, 2048, 4 << 20, 1));
        c.add(seen(How::InPlace, 4096, 16 << 20, 0));
        c.add(seen(How::Loaded, 128, 1 << 20, 0));
        c.add(Seen { format: 71, ..seen(How::Kept, 1024, 2 << 20, 2) });
        assert_eq!(c.shown[1][0], Class { count: 2, bytes: 8 << 20, first: 6 << 20, whole: 1, whole_bytes: 4 << 20 });
        assert_eq!((c.shown[0][1].count, c.shown[5][2].count, c.kept[2].count, c.kept[2].whole), (1, 1, 1, 0));
        assert_eq!(c.formats[&98], (4, 25 << 20));
        let line = c.line("; more");
        assert!(line.starts_with("; census (XIAOHU_NATIVE_FILES_CENSUS=1): shown 4 with 25 MiB, of that 19 MiB first levels and 21 MiB in 3 that have every level of their file; "), "{line}");
        assert!(line.contains("4096 1 with 16 MiB (0 whole sets, 16 in place, 0 loaded, 0 the title's own; first levels 12, with every level 16), 2048 2 with 8 MiB"), "{line}");
        assert!(line.contains("below 256 1 with 1 MiB") && line.contains("kept for later 1 with 2 MiB: 1024 1 with 2 MiB; formats by bytes: 98: 4 with 25 MiB, 71: 1 with 2 MiB; more"), "{line}");
        assert!(Census::default().line("").contains("shown 0 with 0 MiB") && Census::default().line("").ends_with("formats by bytes: none"));
    }

    /// A picture comes back when it is asked for from the level it had before its last change, soon enough; what no texture on the card answers was read.
    #[test]
    fn a_picture_that_goes_back_to_the_level_before_is_counted() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let mut f = Fro::default();
        let p = (7, 1);
        assert!(!f.asked(p, 2, 100, false, at(0)), "the first time");
        assert!(!f.asked(p, 2, 100, true, at(1)), "another handle with the same level");
        assert!(!f.asked(p, 1, 400, false, at(2)), "finer, for the first time");
        assert!(f.asked(p, 2, 100, true, at(3)), "coarser again, answered");
        assert!(f.asked(p, 1, 400, false, at(4)), "finer again, read");
        assert!(!f.asked(p, 0, 1600, false, at(5)), "a level it never had");
        assert!(!f.asked(p, 1, 400, false, at(5 + SOON.as_secs() + 1)), "back, but not soon");
        assert!(!f.asked((7, 2), 1, 400, false, at(6)), "another picture");
        assert_eq!((f.changes, f.back, f.finer, f.bytes, f.read, f.read_bytes), (5, 2, 1, 500, 1, 400));
        assert!(f.line().starts_with("; to and fro: of 5 changes of a picture's first level 2 went back to the one before within 10 s (1 of them finer)"), "{}", f.line());
    }
}
