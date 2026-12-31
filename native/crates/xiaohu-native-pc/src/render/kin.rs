//! Sibling pipelines a drive is likely to want next, loaded from disk before a draw waits for them.
//!
//! The engine creates its pipelines in an order: pass by pass, and in each pass materials of a kind side by side. The lists of created pipelines
//! ([`super::created`]) therefore capture creation-order families: pipelines with the same fixed-function state form a *group*, and when play draws
//! with a pipeline nobody ever drew with before, its immediate neighbours in that group and the same shader programs in other already-drawn states
//! are likely to be needed soon. They are preloaded from disk cache only (never compiled speculatively) while the PC has free RAM headroom.
//!
//! Controlled by `XIAOHU_NATIVE_SHADER_KIN` (`SHADER_KIN` in `engine/parts.rs`, off by default until measured).
use std::collections::HashMap;
use std::fs::File;
use std::os::windows::fs::FileExt as _;
use std::path::Path;

use super::ahead::{Wanted, name_of};
use super::compiled::Name;
use super::created;
use super::desc::Pipeline;
use crate::system::ram::Ram;

/// Neighbours on each side of a newly met pipeline in its creation-order group.
const BESIDE: usize = 2;
/// Maximum speculative preloads in one run.
pub(super) const MOST: u64 = 1024;
/// Minimum free physical RAM and commit headroom (2 GiB) required before preloading a guessed pipeline.
const MIN_HEADROOM: u64 = 2 << 30;

struct One<T> {
    group: u32,
    place: u32,
    programs: u64,
    drawn: bool,
    is: T,
}

#[derive(Default)]
struct Group {
    of: Vec<u32>,
    drawn: bool,
}

/// Pipelines indexed in creation order, grouped by fixed-function state.
pub(super) struct Kin<T> {
    all: Vec<One<T>>,
    groups: Vec<Group>,
    states: HashMap<u64, u32>,
    programs: HashMap<u64, Vec<u32>>,
    names: HashMap<Name, u32>,
}

impl<T> Kin<T> {
    pub(super) fn new() -> Self {
        Self { all: Vec::new(), groups: Vec::new(), states: HashMap::new(), programs: HashMap::new(), names: HashMap::new() }
    }

    /// Registers a created pipeline if `name` has not been seen yet.
    pub(super) fn add(&mut self, name: Name, state: u64, programs: u64, is: T) {
        let n = self.all.len() as u32;
        if *self.names.entry(name).or_insert(n) != n {
            return;
        }
        let groups = &mut self.groups;
        let group = *self.states.entry(state).or_insert_with(|| {
            groups.push(Group::default());
            groups.len() as u32 - 1
        });
        let members = &mut groups[group as usize].of;
        self.all.push(One { group, place: members.len() as u32, programs, drawn: false, is });
        members.push(n);
        self.programs.entry(programs).or_default().push(n);
    }

    /// Marks `name` as drawn; returns `true` when it was not previously marked.
    pub(super) fn draws(&mut self, name: Name) -> bool {
        let Some(&n) = self.names.get(&name) else { return false };
        let one = &mut self.all[n as usize];
        self.groups[one.group as usize].drawn = true;
        !std::mem::replace(&mut one.drawn, true)
    }

    /// Sibling pipelines likely to be drawn soon after `name`, nearest first.
    pub(super) fn beside(&self, name: Name) -> Vec<&T> {
        self.within(name, BESIDE)
    }

    fn within(&self, name: Name, reach: usize) -> Vec<&T> {
        let Some(&n) = self.names.get(&name) else { return Vec::new() };
        let one = &self.all[n as usize];
        let (group, place) = (&self.groups[one.group as usize].of, one.place as usize);
        let from = place.saturating_sub(reach);
        let mut near: Vec<(usize, u32)> =
            group[from..(place + reach + 1).min(group.len())].iter().enumerate().map(|(i, &n)| ((from + i).abs_diff(place), n)).collect();
        let same = self.programs.get(&one.programs).into_iter().flatten();
        near.extend(same.filter(|&&n| self.groups[self.all[n as usize].group as usize].drawn).map(|&n| (0, n)));
        near.sort_unstable();
        near.dedup_by_key(|(_, n)| *n);
        near.into_iter().map(|(_, n)| &self.all[n as usize]).filter(|one| !one.drawn).map(|one| &one.is).collect()
    }
}

/// File index, byte offset, and byte length of one description in a created-pipelines list.
type Place = (u8, u32, u32);

/// Created-pipeline lists kept by byte offset so all 84,000 descriptions are not held in RAM.
pub(super) struct Listed {
    lists: Vec<File>,
    kin: Kin<Place>,
}

/// Fixed-function state hash (with shader hashes zeroed) and shader-program hash tuple.
fn family(p: &Pipeline) -> (u64, u64) {
    use std::hash::{Hash as _, Hasher as _};
    let nameless = |hash: Option<u64>| hash.map(|_| 0);
    let state = Pipeline { compute: nameless(p.compute), mesh: nameless(p.mesh), vertex: nameless(p.vertex), pixel: nameless(p.pixel), ..p.clone() };
    let (mut group, mut programs) = (std::hash::DefaultHasher::new(), std::hash::DefaultHasher::new());
    name_of(&state, false).hash(&mut group);
    [p.compute, p.mesh, p.vertex, p.pixel].hash(&mut programs);
    (group.finish(), programs.finish())
}

impl Listed {
    /// Indexes all graphics pipelines from `lists` and marks `before` as already drawn.
    pub(super) fn of<'a>(lists: impl IntoIterator<Item = &'a Path>, before: &[Wanted]) -> Listed {
        let mut all = Listed { lists: Vec::new(), kin: Kin::new() };
        for path in lists {
            let (Ok(file), Ok(data)) = (File::open(path), std::fs::read(path)) else { continue };
            let list = all.lists.len() as u8;
            all.lists.push(file);
            for (at, words) in created::records(&data) {
                if let Ok(p) = created::pipeline(words)
                    && p.compute.is_none()
                {
                    let (group, programs) = family(&p);
                    all.kin.add(name_of(&p, false), group, programs, (list, at as u32, words.len() as u32));
                }
            }
        }
        before.iter().for_each(|(of, _)| _ = all.kin.draws(name_of(of, false)));
        all
    }

    /// Play drew with `of` for the first time: returns creation-order siblings to preload from disk.
    pub(super) fn met(&mut self, of: &Pipeline) -> Vec<Pipeline> {
        let name = name_of(of, false);
        if !self.kin.draws(name) {
            return Vec::new();
        }
        self.kin.beside(name).into_iter().filter_map(|&place| self.read(place)).collect()
    }

    fn read(&self, (list, at, len): Place) -> Option<Pipeline> {
        let mut words = vec![0; len as usize];
        let mut done = 0;
        while done < words.len() {
            match self.lists[usize::from(list)].seek_read(&mut words[done..], u64::from(at) + done as u64) {
                Ok(more) if more > 0 => done += more,
                _ => return None,
            }
        }
        created::pipeline(&words).ok()
    }
}

/// Whether the PC currently has enough free physical RAM and commit headroom for speculative preloading.
pub(super) fn has_headroom(ram: Option<Ram>) -> bool {
    ram.is_some_and(|r| r.free >= MIN_HEADROOM && r.promise >= MIN_HEADROOM)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::compiled::tests::folder;

    /// A vertex+pixel pipeline targeting one format, and a compute pipeline.
    fn pair(vertex: u64, pixel: u64, format: u32) -> Vec<u8> {
        let targets: Vec<u8> = [15, 36, format, 0, 0, 0, 0, 0, 0, 0, 1].iter().flat_map(|w: &u32| w.to_le_bytes()).collect();
        [&[2, 0][..], &vertex.to_le_bytes(), &[1], &pixel.to_le_bytes(), &[1], &targets].concat()
    }
    fn compute(hash: u64) -> Vec<u8> {
        [&[1, 5][..], &hash.to_le_bytes(), &[0]].concat()
    }
    fn of(words: &[u8]) -> Pipeline {
        created::pipeline(words).expect("a description")
    }
    fn vertices(all: &[Pipeline]) -> Vec<u64> {
        all.iter().map(|p| p.vertex.unwrap()).collect()
    }

    #[test]
    fn those_created_beside_it_come_soon() {
        let mut all: Vec<_> = (100..200).map(|n| pair(n, n, 28)).collect();
        all.push(compute(7));
        all.extend((300..400).map(|n| pair(n, n, 10)));
        all.extend((100..110).map(|n| pair(n, n, 24)));
        let mut list = created::TAG.to_vec();
        all.iter().for_each(|words| list.extend([&(words.len() as u32).to_le_bytes()[..], words].concat()));
        // Truncated trailing record must be ignored cleanly.
        list.extend([200, 0, 0, 0, 1, 2]);
        let at = folder("kin");
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("list"), list).unwrap();
        let mut kin = Listed::of([at.join("none").as_path(), at.join("list").as_path()], &[(of(&pair(149, 149, 28)), false)]);
        assert_eq!(kin.kin.all.len(), 210, "compute pipelines are excluded");
        let met = kin.met(&of(&pair(150, 150, 28)));
        assert!(!met.is_empty() && !vertices(&met).contains(&149), "previously drawn sibling is skipped");
        let near: Vec<u64> = (1..=BESIDE as u64).flat_map(|far| [150 - far, 150 + far]).filter(|n| *n != 149).collect();
        assert_eq!(vertices(&met), near);
        assert_eq!(name_of(&met[0], false), name_of(&of(&pair(near[0], near[0], 28)), false));
        assert!(kin.met(&of(&pair(150, 150, 28))).is_empty() && kin.met(&of(&pair(149, 149, 28))).is_empty());
        assert!(kin.met(&of(&pair(1, 1, 28))).is_empty());
        // Same shader programs in another already-drawn fixed-function state come first.
        kin.met(&of(&pair(109, 109, 24)));
        assert_eq!(kin.met(&of(&pair(104, 104, 28)))[0].graphics.as_ref().unwrap().targets.RTFormats[0].0, 24);
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn headroom_gate_requires_free_ram_and_commit() {
        assert!(!has_headroom(None));
        assert!(!has_headroom(Some(Ram { all: 16 << 30, free: 1 << 30, promise: 4 << 30, promises: 16 << 30 })));
        assert!(!has_headroom(Some(Ram { all: 16 << 30, free: 4 << 30, promise: 1 << 30, promises: 16 << 30 })));
        assert!(has_headroom(Some(Ram { all: 16 << 30, free: MIN_HEADROOM, promise: MIN_HEADROOM, promises: 16 << 30 })));
    }
}
