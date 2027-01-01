//! What a pipeline of ours wants set before a draw or dispatch.
//!
//! The finished programs name their inputs by registers; the root signature gives each a root parameter; the plan says for every
//! root parameter where its value comes from in the engine's terms: a **slot** is a root parameter of the title's root signature (a table,
//! the root constants or a root view), an **entry** the number of a 32-byte record in that table.
use super::desc::Stage;

/// The registers t252 to t255 in space 1, in one descriptor table of four that every stage shares: the tables of view numbers, the byte
/// shifts of raw views, one unused and the strides. The four descriptors are written once, so the parameter is set once per root signature.
pub const SYSTEM_VIEWS: u32 = 4;

/// Where one word of a program's `b0, space0` comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// Word `dword` of the title's root constants (root parameter `slot`).
    Constant { slot: u8, dword: u32 },
    /// The word that names the table at the title's root parameter `slot`: its place in t252 in bytes, times eight. `packed`: the program
    /// takes a raw view's byte shift from bits 28 and 29 of the table's word (its binding data's flag bit 0) and not from t253; a program
    /// without the flag needs the word without them, so the two read copies of the table of their own when a view has a shift.
    Table { slot: u8, packed: bool },
    /// Whether the probes' light is worked out for every other point alone (`half_gather.rs`).
    Halves,
    Zero,
    /// The quad mask of the draw as the program wants it.
    QuadMask,
    /// Two bits for each promoted raw view: its byte shift behind a multiple of 16, divided by four.
    RawShifts,
    /// The first group in x of the dispatch.
    FirstGroupX,
    Frames,
    /// Which of the programs that choose mesh groups ask once more whether one is hidden ([`super::nvidia::closer`]).
    Closer,
    /// How far the ground's plants are drawn, and nought in the upper half ([`super::nvidia::plants_near`]).
    PlantsNear,
    /// Whether the groups of a mesh program vote if they can come into the picture ([`super::nvidia::votes`]).
    Vote,
    /// How wide strands of hair are to be ([`super::hair::strands`]).
    Strands,
    /// Half of the address of the structure for rays at entry `entry` of the table at the title's root parameter `slot`, bits 32 and up
    /// where `high`. The programs tell by it which structure a hit is in; they read nothing there.
    Address { slot: u8, entry: u32, high: bool },
    /// A word none of the finished programs asked for when this was written (its number, for the log).
    Other(u32),
}

/// Where a stage's words are set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordsAt {
    /// Root constants of parameter `param`.
    Constants { param: u32 },
    /// A root constant view of parameter `param` (the pipelines whose constants do not fit the 64 words of a root signature): the
    /// recorder puts the words into upload memory.
    View { param: u32 },
}

/// `count` words of `b0, space0`; `from[i]` makes word `from[i].0` (words nobody makes are zero).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words {
    pub at: WordsAt,
    pub count: u32,
    pub from: Vec<(u32, Source)>,
}

/// A root view of the title's own (root parameter `slot`), as a root descriptor of ours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootView {
    pub slot: u8,
    pub param: u32,
}

/// The constant view at an entry of a table, as a root constant view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableCbv {
    pub slot: u8,
    pub entry: u32,
    pub param: u32,
}

/// The raw buffer at an entry of a table, as a root shader view: the address on 16 bytes, the rest as two bits of the word
/// [`Source::RawShifts`] at `2 * shift_index`. A view of more than `max_bytes` (0: any) must not be read past them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableRawSrv {
    pub shift_index: u8,
    pub slot: u8,
    pub entry: u32,
    pub max_bytes: u32,
    pub param: u32,
}

/// The structure for rays at an entry of a table, as a root shader view; and, for a program that looks up the triangles it hits, where in the
/// pool each instance's are, as a root unordered view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableStructure {
    pub slot: u8,
    pub entry: u32,
    pub param: u32,
    pub places: Option<u32>,
}

/// The view at an entry of a table, as a descriptor of a root descriptor table. `shape` as the binding data has it (low six bits: 10 a
/// typed buffer, 11 a raw one, else a texture: 1 of one dimension, 2 of two, 4 of three, 5 a cube, 7 an array of two; the finished
/// programs have no structured views); for a raw one `shift_index` as in [`TableRawSrv`], else 0xff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableView {
    pub shift_index: u8,
    pub slot: u8,
    pub entry: u32,
    pub shape: u8,
}

/// `count` descriptors in one run of the view heap from parameter `param`; `views` are the ones a program reads, by their place in the run
/// (a place nobody names wants a null view). `is_half[i]` is whether `views[i]` is in the stage's [`StagePlan::halves`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub param: u32,
    pub count: u32,
    pub views: Vec<(u32, TableView)>,
    pub is_half: Vec<bool>,
}

/// `count` samplers from entry `first` of a table, in one run of the sampler heap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Samplers {
    pub slot: u8,
    pub first: u32,
    pub count: u32,
    pub param: u32,
}

/// Compact O(1) lookup index over a slice of `(slot, entry)` pairs sorted by `slot`.
///
/// Most root signatures only use slot numbers below 63, so a `u64` bitmask + `count_ones()`
/// indexes directly into `spans` with zero allocations for empty slices. Any slot >= 63 sets
/// bit 63 and falls back to `partition_point`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlotIndex {
    mask: u64,
    spans: Box<[(u32, u32)]>,
}

impl SlotIndex {
    pub fn new(entries: &[(u8, u32)]) -> Self {
        if entries.is_empty() {
            return Self::default();
        }
        debug_assert!(entries.windows(2).all(|w| w[0].0 <= w[1].0), "entries must be sorted by slot");
        let mut mask = 0u64;
        let mut spans = Vec::new();
        let mut i = 0usize;
        while i < entries.len() {
            let slot = entries[i].0;
            let start = i;
            i += 1;
            while i < entries.len() && entries[i].0 == slot {
                i += 1;
            }
            if slot < 63 {
                mask |= 1u64 << slot;
                spans.push((start as u32, i as u32));
            } else {
                mask |= 1u64 << 63;
            }
        }
        Self { mask, spans: spans.into_boxed_slice() }
    }

    #[inline]
    pub fn range<'a>(&self, entries: &'a [(u8, u32)], slot: u8) -> &'a [(u8, u32)] {
        if slot < 63 {
            let bit = 1u64 << slot;
            if self.mask & bit == 0 {
                return &[];
            }
            let idx = (self.mask & (bit - 1)).count_ones() as usize;
            let (from, to) = self.spans[idx];
            &entries[from as usize..to as usize]
        } else if self.mask & (1u64 << 63) == 0 {
            &[]
        } else {
            let from = entries.partition_point(|&(s, _)| s < slot);
            let len = entries[from..].partition_point(|&(s, _)| s == slot);
            &entries[from..from + len]
        }
    }
}

/// One program's part of the plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StagePlan {
    pub stage: Stage,
    pub words: Option<Words>,
    pub root_srvs: Vec<RootView>,
    pub root_uavs: Vec<RootView>,
    pub root_cbvs: Vec<RootView>,
    pub cbvs: Vec<TableCbv>,
    pub raw_srvs: Vec<TableRawSrv>,
    pub structures: Vec<TableStructure>,
    /// The pool of the structures' triangles, when one of them wants places in it.
    pub pool: Option<u32>,
    /// Single views (a run of one) and the bundle.
    pub srvs: Vec<Run>,
    pub uavs: Vec<Run>,
    pub samplers: Vec<Samplers>,
    /// Entries (slot, entry) whose 16-bit float or signed buffer views are shown as the unsigned format of the same layout.
    pub halves: Vec<(u8, u32)>,
    /// For each slot in `halves`, its range `(slot, first, end)` there.
    pub half_ranges: Vec<(u8, u32, u32)>,
    /// Direct O(1) index over `halves` ([`crate::engine::parts::SLOT_INDEX`]).
    pub halves_index: SlotIndex,
}

impl StagePlan {
    /// The entries of `halves` for the table at the title's `slot`.
    #[inline]
    pub fn halves_of(&self, slot: u8) -> &[(u8, u32)] {
        if crate::engine::parts::SLOT_INDEX.on() {
            return self.halves_index.range(&self.halves, slot);
        }
        let (from, to) = range(&self.half_ranges, slot);
        &self.halves[from..to]
    }
}

/// The plan of a pipeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Entries (slot, entry) of tables whose word some stage takes as a place in the view heap and nothing else (`slot_views` of the
    /// binding data, all stages together, sorted, each once): the recorder gives these a descriptor and never the short form that names
    /// bytes of the constants' ring.
    pub slot_entries: Vec<(u8, u32)>,
    /// For each slot in `slot_entries`, its range `(slot, first, end)` there.
    pub slot_ranges: Vec<(u8, u32, u32)>,
    /// Direct O(1) index over `slot_entries` ([`crate::engine::parts::SLOT_INDEX`]).
    pub slot_index: SlotIndex,
    /// The parameter of the table of [`SYSTEM_VIEWS`], when a program reads one of them.
    pub system: Option<u32>,
    /// The parameter of the table over the whole view heap, from its first place on, when a program takes views out of that.
    pub heap_views: Option<u32>,
    pub stages: Vec<StagePlan>,
    /// The words of the root signature all this takes (at most 64).
    pub dwords: u32,
}

impl Plan {
    /// The entries of `slot_entries` for the table at the title's `slot`.
    #[inline]
    pub fn entries_of(&self, slot: u8) -> &[(u8, u32)] {
        if crate::engine::parts::SLOT_INDEX.on() {
            return self.slot_index.range(&self.slot_entries, slot);
        }
        let (from, to) = range(&self.slot_ranges, slot);
        &self.slot_entries[from..to]
    }

    /// Whether a pipeline with this plan can write no texture: it has no view in a table that shaders write through (a root's own view is a buffer's), and
    /// takes no place in the view heap by a word, of which only the program knows what it does there.
    pub fn writes_no_texture(&self) -> bool {
        self.slot_entries.is_empty() && self.stages.iter().all(|s| s.uavs.is_empty())
    }
}

/// For each slot of sorted `entries`, its range `(slot, first, end)`.
pub fn ranges(entries: &[(u8, u32)]) -> Vec<(u8, u32, u32)> {
    let mut out = Vec::new();
    let mut from = 0;
    while from < entries.len() {
        let slot = entries[from].0;
        let mut to = from + 1;
        while to < entries.len() && entries[to].0 == slot {
            to += 1;
        }
        out.push((slot, from as u32, to as u32));
        from = to;
    }
    out
}

/// The range of `slot` in sorted `ranges`, empty where it has none.
#[inline]
fn range(ranges: &[(u8, u32, u32)], slot: u8) -> (usize, usize) {
    match ranges.binary_search_by_key(&slot, |&(s, _, _)| s) {
        Ok(i) => {
            let (_, from, to) = ranges[i];
            (from as usize, to as usize)
        }
        Err(_) => (0, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_says_whether_it_can_write_a_texture() {
        let stage = |uavs: Vec<Run>, root_uavs: Vec<RootView>| StagePlan {
            stage: Stage::Pixel,
            words: None,
            root_srvs: Vec::new(),
            root_uavs,
            root_cbvs: Vec::new(),
            cbvs: Vec::new(),
            raw_srvs: Vec::new(),
            structures: Vec::new(),
            pool: None,
            srvs: vec![Run { param: 0, count: 1, views: Vec::new(), is_half: Vec::new() }],
            uavs,
            samplers: Vec::new(),
            halves: Vec::new(),
            half_ranges: Vec::new(),
            halves_index: Default::default(),
        };
        let plan = |stages: Vec<StagePlan>, entries: &[(u8, u32)]| Plan {
            slot_entries: entries.to_vec(),
            slot_ranges: ranges(entries),
            slot_index: SlotIndex::new(entries),
            system: None,
            heap_views: None,
            stages,
            dwords: 0,
        };
        let run = || Run { param: 1, count: 1, views: Vec::new(), is_half: Vec::new() };
        // What only reads, and what writes a buffer through a view of the root's own, writes no texture.
        assert!(plan(Vec::new(), &[]).writes_no_texture());
        assert!(plan(vec![stage(Vec::new(), Vec::new())], &[]).writes_no_texture());
        assert!(plan(vec![stage(Vec::new(), vec![RootView { slot: 0, param: 0 }])], &[]).writes_no_texture());
        // A table of views that shaders write through may show one, in any stage; and so may a place in the view heap.
        assert!(!plan(vec![stage(vec![run()], Vec::new())], &[]).writes_no_texture());
        assert!(!plan(vec![stage(Vec::new(), Vec::new()), stage(vec![run()], Vec::new())], &[]).writes_no_texture());
        assert!(!plan(vec![stage(Vec::new(), Vec::new())], &[(2, 1)]).writes_no_texture());
    }

    #[test]
    fn a_slots_entries_are_found_by_its_range() {
        let entries = [(1, 9), (2, 1), (2, 4)];
        let plan = Plan {
            slot_entries: entries.to_vec(),
            slot_ranges: ranges(&entries),
            slot_index: SlotIndex::new(&entries),
            system: None,
            heap_views: None,
            stages: Vec::new(),
            dwords: 0,
        };
        assert!(plan.entries_of(0).is_empty());
        assert_eq!(plan.entries_of(1), &[(1, 9)][..]);
        assert_eq!(plan.entries_of(2), &[(2, 1), (2, 4)][..]);
        assert!(plan.entries_of(3).is_empty());
    }

    #[test]
    fn slot_index_matches_binary_search_across_all_slots() {
        let empty = SlotIndex::new(&[]);
        assert!(empty.spans.is_empty());
        for s in 0..=255u8 {
            assert!(empty.range(&[], s).is_empty());
        }
        let entries = [(0, 1), (1, 9), (2, 1), (2, 4), (62, 7), (63, 10), (63, 11), (128, 3), (255, 8)];
        let index = SlotIndex::new(&entries);
        let rs = ranges(&entries);
        for s in 0..=255u8 {
            let (from, to) = range(&rs, s);
            assert_eq!(index.range(&entries, s), &entries[from..to], "slot {s}");
        }
    }
}
