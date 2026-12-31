//! What waits for what between two commands (`docs/PC_RENDER.md`, "Barriers").
//!
//! The engine says it as Direct3D's enhanced barriers do, in the same numbers: which stages have to be over and what they did to memory, which go on
//! behind that and what they do. A buffer of the engine's is a piece of one of ours, so its barriers are given to the card as barriers for all memory
//! ([`Wait`]). In the place of each a wait for everything is right too, and that is what happens without `XIAOHU_NATIVE_PC_EXACT_WAITS=1`; but then the
//! card stands still between dispatches that have nothing to do with each other.
//!
//! **What must hold for the exact form to be right** (Direct3D's rules for enhanced barriers):
//! * A barrier orders what is in front of it, in the same `ExecuteCommandLists`, by stage, and makes seen by access. Fewer stages or accesses than
//!   the engine says are therefore never given on: what nobody here knows, what Direct3D does not take together, and more than [`MOST`] at one place
//!   become a wait for everything.
//! * Our own commands are none of the engine's: in front of and behind them it is everything (`Tracker::memory`).
//! * "Nothing before" and "nothing behind" (`SYNC_NONE`) lean on the end of the engine's list, where Direct3D has all over and seen, and one of ours can go
//!   on over that end. The engine also puts all waits for buffers at one place into one (`+0x4e3a610`: stages and accesses or'd), so such a half cannot always
//!   be seen in what it says. So everything is waited for wherever a list of the engine's ends inside ours (`Recorder::goes_on`), and in the place of each
//!   "nothing before"; "nothing behind" waits for nothing, for whoever comes behind it does one of the two or is the end of our list.
//! * Every list of ours ends with a wait for everything, and the layouts of textures ([`super::layouts`]) change with barriers of their own.
//! * Drivers have faults of their own there ([`Waits::write`]). NVIDIA's lets copies and draws with arguments of the card's past a wait that names no access
//!   behind it, and one such wait spoils the others of its call: then it is for everything. Others do not empty the caches of what reads arguments,
//!   indices and the source of a copy for a wait for everything: what the engine says of those goes along with it. Both are our classic engine's findings, the first
//!   shown on a card (`title_barriers_on_card.rs` there).
//! * Where the engine itself forgets one, it is added by name (`recorder.rs`: the exposure's histogram, the windows far away). There may be more that nobody
//!   has seen yet, for with a wait for everything they do not show. That is why the exact form is not the usual one.
use windows::Win32::Graphics::Direct3D12::*;

/// Stages and accesses, before and behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Wait {
    pub(crate) sync: [u32; 2],
    pub(crate) access: [u32; 2],
}

const ALL: u32 = D3D12_BARRIER_SYNC_ALL.0 as u32;
const INDEX_INPUT: u32 = D3D12_BARRIER_SYNC_INDEX_INPUT.0 as u32;
const VERTEX: u32 = D3D12_BARRIER_SYNC_VERTEX_SHADING.0 as u32;
const PIXEL: u32 = D3D12_BARRIER_SYNC_PIXEL_SHADING.0 as u32;
const TESTS: u32 = D3D12_BARRIER_SYNC_DEPTH_STENCIL.0 as u32;
const TARGETS: u32 = D3D12_BARRIER_SYNC_RENDER_TARGET.0 as u32;
const COMPUTE: u32 = D3D12_BARRIER_SYNC_COMPUTE_SHADING.0 as u32;
const COPY: u32 = D3D12_BARRIER_SYNC_COPY.0 as u32;
const RESOLVE: u32 = D3D12_BARRIER_SYNC_RESOLVE.0 as u32;
const INDIRECT: u32 = D3D12_BARRIER_SYNC_EXECUTE_INDIRECT.0 as u32;
const SHADING: u32 = D3D12_BARRIER_SYNC_ALL_SHADING.0 as u32;

/// Any access.
const COMMON: u32 = D3D12_BARRIER_ACCESS_COMMON.0 as u32;
const VERTICES: u32 = D3D12_BARRIER_ACCESS_VERTEX_BUFFER.0 as u32;
const CONSTANTS: u32 = D3D12_BARRIER_ACCESS_CONSTANT_BUFFER.0 as u32;
const INDICES: u32 = D3D12_BARRIER_ACCESS_INDEX_BUFFER.0 as u32;
const TARGET: u32 = D3D12_BARRIER_ACCESS_RENDER_TARGET.0 as u32;
const WRITTEN: u32 = D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0 as u32;
const DEPTH_WRITE: u32 = D3D12_BARRIER_ACCESS_DEPTH_STENCIL_WRITE.0 as u32;
const DEPTH_READ: u32 = D3D12_BARRIER_ACCESS_DEPTH_STENCIL_READ.0 as u32;
const READ: u32 = D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0 as u32;
const NUMBERS: u32 = D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT.0 as u32;
pub(super) const COPY_DEST: u32 = D3D12_BARRIER_ACCESS_COPY_DEST.0 as u32;
const COPY_SOURCE: u32 = D3D12_BARRIER_ACCESS_COPY_SOURCE.0 as u32;
pub(super) const RESOLVE_DEST: u32 = D3D12_BARRIER_ACCESS_RESOLVE_DEST.0 as u32;
const RESOLVE_SOURCE: u32 = D3D12_BARRIER_ACCESS_RESOLVE_SOURCE.0 as u32;
const RATE: u32 = D3D12_BARRIER_ACCESS_SHADING_RATE_SOURCE.0 as u32;
const NO_ACCESS: u32 = D3D12_BARRIER_ACCESS_NO_ACCESS.0 as u32;

// (Of our own commands, which the engine never says.)
const CLEARS: u32 = D3D12_BARRIER_SYNC_CLEAR_UNORDERED_ACCESS_VIEW.0 as u32;
const BUILDS: u32 = D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE.0 as u32 | D3D12_BARRIER_SYNC_COPY_RAYTRACING_ACCELERATION_STRUCTURE.0 as u32;
const BUILT: u32 = D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE.0 as u32;
const TRACED: u32 = D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ.0 as u32;

/// The stages and accesses there is a rule for here. (Rays are traced by shaders of the usual kinds, so the engine has no word for a stage of theirs.)
const STAGES: u32 = ALL | INDEX_INPUT | VERTEX | PIXEL | TESTS | TARGETS | COMPUTE | COPY | RESOLVE | INDIRECT | SHADING;
const ACCESSES: u32 = VERTICES
    | CONSTANTS
    | INDICES
    | TARGET
    | WRITTEN
    | DEPTH_WRITE
    | DEPTH_READ
    | READ
    | NUMBERS
    | COPY_DEST
    | COPY_SOURCE
    | RESOLVE_DEST
    | RESOLVE_SOURCE
    | RATE;

/// A barrier for all memory changes no layout: what it names of accesses that textures have a layout for, before and behind, must go with one layout,
/// or the list does not close. These go with one each.
const TOGETHER: [u32; 5] = [READ | COPY_DEST | COPY_SOURCE | WRITTEN, READ | COPY_SOURCE | DEPTH_READ | RESOLVE_SOURCE | RATE, TARGET, DEPTH_WRITE | DEPTH_READ, RESOLVE_DEST];

/// More different waits than this at one place, and it is waited for everything: each costs, too.
const MOST: usize = 6;

/// What each stage may do.
const MAY: [(u32, u32); 10] = [
    (INDEX_INPUT, INDICES),
    (VERTEX, VERTICES | CONSTANTS | WRITTEN | READ),
    (PIXEL, RATE | CONSTANTS | WRITTEN | READ),
    (COMPUTE, CONSTANTS | WRITTEN | READ),
    (SHADING, VERTICES | RATE | CONSTANTS | WRITTEN | READ),
    (TESTS, DEPTH_WRITE | DEPTH_READ),
    (TARGETS, TARGET),
    (COPY, COPY_DEST | COPY_SOURCE),
    (RESOLVE, RESOLVE_DEST | RESOLVE_SOURCE),
    (INDIRECT, NUMBERS),
];

/// Whether each of these stages does one of these accesses at least: with a stage that does none beside them, the list does not close.
fn each_does_one(sync: u32, access: u32) -> bool {
    sync & ALL != 0 || access == COMMON || MAY.iter().all(|&(stage, may)| sync & stage == 0 || access & may != 0)
}

/// Whether Direct3D knows these accesses of these stages. (A union of stages may have what any of them may have; see [`each_does_one`] too.)
fn valid(sync: u32, access: u32) -> bool {
    if sync == 0 {
        return access == NO_ACCESS;
    }
    if sync & ALL != 0 || access == COMMON || access == NO_ACCESS {
        return true;
    }
    MAY.iter().filter(|(stages, _)| sync & stages != 0).fold(access, |left, (_, may)| left & !may) == 0
}

impl Wait {
    /// Everything before, for everything behind.
    pub(crate) const FULL: Wait = Wait { sync: [ALL; 2], access: [COMMON; 2] };

    /// Everything but the stages that draw into targets and test depth: whatever is written there is seen by nobody before a barrier of the texture's own has
    /// changed its layout, and that one waits for them. What programs, copies, clears and builds wrote is seen by all that can read it, and those who only
    /// read wait too, for whoever writes next. `rays`: the card builds structures.
    /// (In the place of a wait for everything with `XIAOHU_NATIVE_PC_WAITS_BUT_TARGETS=1`, [`super::layouts`].)
    pub(super) const fn but_targets(rays: bool) -> Wait {
        let (builds, built, traced) = if rays { (BUILDS, BUILT, TRACED) } else { (0, 0, 0) };
        let stages = SHADING | COPY | CLEARS | INDEX_INPUT | INDIRECT | builds;
        Wait {
            sync: [stages; 2],
            access: [
                WRITTEN | COPY_DEST | INDICES | NUMBERS | built,
                WRITTEN | READ | COPY_DEST | COPY_SOURCE | CONSTANTS | VERTICES | INDICES | NUMBERS | built | traced,
            ],
        }
    }

    /// Behind a copy, for whatever comes. (The copy read and wrote; what comes may do either.)
    pub(crate) const COPIED: Wait = Wait { sync: [COPY, ALL], access: [COPY_DEST | COPY_SOURCE, COMMON] };

    /// Behind a dispatch, for whatever comes.
    pub(crate) const WRITTEN_BY_ONE: Wait = Wait { sync: [COMPUTE, ALL], access: [WRITTEN, COMMON] };

    /// NVIDIA's driver may let a copy or the card's own arguments past it.
    fn is_weak(&self) -> bool {
        self.access == [COMMON; 2] && self.sync != [ALL; 2] || self.access[1] == COMMON && self.sync[1] & (ALL | COPY) == COPY
    }

    /// For what reads beside the shaders' caches: arguments, indices, the source of a copy.
    fn is_for_readers(&self) -> bool {
        const THEIRS: u32 = NUMBERS | INDICES | COPY_SOURCE;
        self.access[1] != COMMON && self.access[1] & THEIRS != 0
    }

    /// Whether this wait begins or ends at compute shaders.
    pub(super) fn is_compute(&self) -> bool {
        (self.sync[0] | self.sync[1]) & COMPUTE != 0
    }

    /// What a barrier of the engine's has the card wait for when compute-scoped waits are active (`COMPUTE_WAITS`):
    /// compute split-barrier starts wait for nothing, compute-touching waits keep their exact stages and accesses,
    /// and all other barriers fall back to [`Wait::FULL`] so graphics and copy ordering stays unchanged.
    pub(crate) fn said_for_compute(sync: [u32; 2], access: [u32; 2]) -> Option<Wait> {
        match Wait::said(sync, access) {
            None if sync[0] & COMPUTE != 0 => None,
            None => Some(Wait::FULL),
            Some(w) if w.is_compute() => Some(w),
            Some(_) => Some(Wait::FULL),
        }
    }

    /// What a barrier of the engine's has the card wait for. `None`: for nothing.
    pub(crate) fn said(sync: [u32; 2], access: [u32; 2]) -> Option<Wait> {
        // (Several put into one: "no access" beside others adds nothing to them.)
        let [before, behind] = access.map(|a| if a & !NO_ACCESS != 0 { a & !NO_ACCESS } else { a });
        match sync {
            // (A pair Direct3D does not take is nothing to conclude from.)
            [first, 0] if valid(first, before) && valid(0, behind) => None,
            [0, _] | [_, 0] => Some(Wait::FULL),
            // One of several may be the second half of a wait: its "no access" is all that is left of it, for the stages it says none of are lost beside
            // the others'. What it waits for nobody says.
            _ if access[0] & NO_ACCESS != 0 => Some(Wait::FULL),
            _ => Some(Wait::of(sync, [before, behind])),
        }
    }

    /// For stages and accesses that all have a rule here, and where neither side is "nothing".
    fn of(sync: [u32; 2], access: [u32; 2]) -> Wait {
        let known = sync.iter().all(|s| s & !STAGES == 0) && access.iter().all(|&a| a == NO_ACCESS || a & !ACCESSES == 0);
        if !known || !valid(sync[0], access[0]) || !valid(sync[1], access[1]) {
            return Wait::FULL;
        }
        // (`ALL` stands alone.)
        let mut w = Wait { sync: sync.map(|s| if s & ALL != 0 { ALL } else { s }), access };
        // Our programs read vertices and indices themselves in places, where the engine means the card's own way of getting them; and a program of
        // ours may read numbers of groups. What waits for one has to wait for the other, and who writes next has to wait for both.
        for (s, a) in w.sync.iter_mut().zip(&mut w.access) {
            if *s & INDEX_INPUT != 0 {
                *s |= VERTEX;
            }
            if *s & INDIRECT != 0 {
                *s |= COMPUTE;
            }
            if *a != NO_ACCESS && *a & (VERTICES | INDICES | NUMBERS) != 0 {
                *a |= READ;
            }
        }
        if !w.goes_together() {
            w.access = [COMMON; 2];
        }
        w
    }

    /// Whether Direct3D takes its accesses in a barrier for all memory.
    fn goes_together(&self) -> bool {
        let [before, behind] = self.access;
        if before == NO_ACCESS || behind == NO_ACCESS || !(0..2).all(|i| each_does_one(self.sync[i], self.access[i])) {
            return false;
        }
        // (Written depth stays depth without a change of layout: with anything else behind it, any access too, the list does not close.)
        if before & DEPTH_WRITE != 0 && (behind == COMMON || behind & !(DEPTH_WRITE | DEPTH_READ) != 0) {
            return false;
        }
        if before == COMMON || behind == COMMON {
            // (Any access before has any behind it. The other way round is refused.)
            return behind == COMMON;
        }
        let of_textures = (before | behind) & TOGETHER.iter().fold(0, |all, l| all | l);
        TOGETHER.iter().any(|l| of_textures & !l == 0)
    }

    /// Whether this one waits for all that `o` does.
    fn covers(&self, o: &Wait) -> bool {
        let stages = |s: u32| if s & SHADING != 0 { s | VERTEX | PIXEL | COMPUTE } else { s };
        (0..2).all(|i| {
            (self.sync[i] == ALL || stages(o.sync[i]) & !stages(self.sync[i]) == 0)
                && (self.access[i] == COMMON || o.access[i] != COMMON && o.access[i] & !self.access[i] == 0)
        })
    }

    /// The two in one, where that asks for no pair of stages that neither does.
    fn with(&self, o: &Wait) -> Option<Wait> {
        if self.sync != o.sync {
            return None;
        }
        let either = |i: usize| if self.access[i] == COMMON || o.access[i] == COMMON { COMMON } else { self.access[i] | o.access[i] };
        let w = Wait { sync: self.sync, access: [either(0), either(1)] };
        w.goes_together().then_some(w)
    }

    fn api(&self) -> D3D12_GLOBAL_BARRIER {
        D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC(self.sync[0] as i32),
            SyncAfter: D3D12_BARRIER_SYNC(self.sync[1] as i32),
            AccessBefore: D3D12_BARRIER_ACCESS(self.access[0] as i32),
            AccessAfter: D3D12_BARRIER_ACCESS(self.access[1] as i32),
        }
    }
}

/// Whose driver it is, as far as that makes a difference to waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Maker {
    Nvidia,
    Other,
}

/// The waits in front of the next command. Each covers what no other does. And those said in the meantime for readers beside the shaders' caches, which may
/// have to go along with one that covers them.
#[derive(Default)]
pub(crate) struct Waits(Vec<Wait>, Vec<Wait>);

impl Waits {
    pub(crate) fn add(&mut self, w: Wait) {
        if w.is_for_readers() && !self.1.contains(&w) {
            self.1.push(w);
        }
        if self.0.iter().any(|o| o.covers(&w)) {
            return;
        }
        self.0.retain(|o| !w.covers(o));
        if let Some((o, both)) = self.0.iter_mut().find_map(|o| o.with(&w).map(|both| (o, both))) {
            *o = both;
        } else if self.0.len() == MOST {
            self.all();
        } else {
            self.0.push(w);
        }
    }

    /// For everything.
    pub(crate) fn all(&mut self) {
        self.0.clear();
        self.0.push(Wait::FULL);
    }

    pub(crate) fn none(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
        self.1.clear();
    }

    /// Of waits as [`Self::write`] gives them, those for everything leave the targets out ([`Wait::but_targets`]).
    pub(super) fn leave_targets_out(all: &mut [D3D12_GLOBAL_BARRIER], rays: bool) {
        let full = Wait::FULL.api();
        for one in all.iter_mut().filter(|b| b.SyncBefore == full.SyncBefore && b.SyncAfter == full.SyncAfter && b.AccessBefore == full.AccessBefore && b.AccessAfter == full.AccessAfter) {
            *one = Wait::but_targets(rays).api();
        }
    }

    /// For [`super::layouts`]: writes into caller-provided stack storage when all waits fit.
    pub(super) fn write_into(&self, to: &mut [D3D12_GLOBAL_BARRIER]) -> Option<usize> {
        let mut n = 0;
        for w in self.for_card(if super::card::is_nvidias() { Maker::Nvidia } else { Maker::Other }) {
            *to.get_mut(n)? = w.api();
            n += 1;
        }
        Some(n)
    }

    /// For [`super::layouts`]: as Direct3D takes them, and as this card's driver heeds them.
    pub(super) fn write(&self, to: &mut Vec<D3D12_GLOBAL_BARRIER>) {
        to.clear();
        to.extend(self.for_card(if super::card::is_nvidias() { Maker::Nvidia } else { Maker::Other }).map(|w| w.api()));
    }

    fn for_card(&self, maker: Maker) -> impl Iterator<Item = Wait> + '_ {
        // (What waits for a draw's or a copy's own reading, or for anything.)
        const LATE: u32 = ALL | COPY | INDIRECT;
        let whole = maker == Maker::Nvidia && self.0.iter().any(Wait::is_weak) && self.0.iter().any(|w| w.sync[1] & LATE != 0);
        let theirs = self.1.iter().filter(move |&w| maker == Maker::Other && !self.0.iter().any(|o| o.is_for_readers() && o.covers(w)));
        let own = if whole { std::slice::from_ref(&Wait::FULL) } else { &self.0[..] };
        own.iter().chain(theirs).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAWING: u32 = D3D12_BARRIER_SYNC_DRAW.0 as u32;
    const RAYTRACING: u32 = D3D12_BARRIER_SYNC_RAYTRACING.0 as u32;

    fn said(s0: u32, s1: u32, a0: u32, a1: u32) -> Option<Wait> {
        Wait::said([s0, s1], [a0, a1])
    }

    #[test]
    fn the_engines_waits_are_given_on_as_they_are_said() {
        // Shaders wrote, shaders read.
        assert_eq!(said(COMPUTE, PIXEL, WRITTEN, READ), Some(Wait { sync: [COMPUTE, PIXEL], access: [WRITTEN, READ] }));
        // Nothing waits: whoever comes behind says so, or is the end of a list.
        assert_eq!([said(COMPUTE, 0, WRITTEN, NO_ACCESS), said(0, 0, NO_ACCESS, NO_ACCESS)], [None, None]);
        // Nothing before, it says: that may lean on such a half, or on an end of its list that is none of ours.
        assert_eq!(said(0, COMPUTE, NO_ACCESS, READ), Some(Wait::FULL));
        // Several of its waits in one: "no access" behind them is lost beside others.
        assert_eq!(said(COMPUTE | COPY, PIXEL, WRITTEN | COPY_DEST, READ | NO_ACCESS), Some(Wait { sync: [COMPUTE | COPY, PIXEL], access: [WRITTEN | COPY_DEST, READ] }));
        // In front of them it can be such a half's, beside a whole wait or beside one without accesses: what it waits for is not among the stages.
        assert_eq!([said(COPY, PIXEL | COMPUTE, COPY_DEST | NO_ACCESS, READ), said(COPY, PIXEL | COMPUTE, NO_ACCESS, READ)], [Some(Wait::FULL); 2]);
        // Words nobody knows: everything.
        for (s, a) in [(0x4_0000, WRITTEN), (0x8000_0000, WRITTEN), (RAYTRACING, READ), (DRAWING, READ), (COMPUTE, 0x4000), (COMPUTE, 0x100)] {
            assert_eq!([said(s, PIXEL, a, READ), said(COMPUTE, s, WRITTEN, a)], [Some(Wait::FULL); 2], "{s:#x} {a:#x}");
        }
        // A target that shaders read is another layout: the stages stay, the accesses are any.
        assert_eq!(said(TARGETS, PIXEL, TARGET, READ), Some(Wait { sync: [TARGETS, PIXEL], access: [COMMON; 2] }));
        assert_eq!(said(TARGETS, TARGETS, TARGET, TARGET), Some(Wait { sync: [TARGETS; 2], access: [TARGET; 2] }));
        assert_eq!(said(COMPUTE, PIXEL, COMMON, READ).unwrap().access, [COMMON; 2]);
        // An order without anything to see can hide one as well.
        assert_eq!(said(COMPUTE, PIXEL, NO_ACCESS, NO_ACCESS), Some(Wait::FULL));
        assert_eq!(said(ALL | COMPUTE, PIXEL, WRITTEN, READ).unwrap().sync, [ALL, PIXEL]);
    }

    #[test]
    fn compute_waits_narrow_compute_and_keep_other_stages_whole() {
        let of = |s0, s1, a0, a1| Wait::said_for_compute([s0, s1], [a0, a1]);
        // Compute-to-compute, compute-to-pixel, pixel-to-compute, and compute-to-indirect stay narrow.
        assert_eq!(of(COMPUTE, COMPUTE, WRITTEN, READ), Some(Wait { sync: [COMPUTE; 2], access: [WRITTEN, READ] }));
        assert_eq!(of(COMPUTE, PIXEL, WRITTEN, READ), Some(Wait { sync: [COMPUTE, PIXEL], access: [WRITTEN, READ] }));
        assert_eq!(of(TARGETS, COMPUTE, TARGET, READ), Some(Wait { sync: [TARGETS, COMPUTE], access: [COMMON; 2] }));
        assert_eq!(
            of(COMPUTE, INDIRECT, WRITTEN, NUMBERS),
            Some(Wait { sync: [COMPUTE, INDIRECT | COMPUTE], access: [WRITTEN, NUMBERS | READ] })
        );
        // Compute split-barrier starts drop; non-compute split starts and graphics/copy barriers stay full.
        assert_eq!(of(COMPUTE, 0, WRITTEN, NO_ACCESS), None);
        assert_eq!(of(PIXEL, 0, WRITTEN, NO_ACCESS), Some(Wait::FULL));
        assert_eq!(of(0, COMPUTE, NO_ACCESS, READ), Some(Wait::FULL));
        assert_eq!(of(TARGETS, PIXEL, TARGET, READ), Some(Wait::FULL));
        assert_eq!(of(COPY, PIXEL, COPY_DEST, READ), Some(Wait::FULL));
        assert_eq!(of(ALL, PIXEL, WRITTEN, READ), Some(Wait::FULL));
    }

    #[test]
    fn a_wait_without_the_targets_names_all_else() {
        for rays in [false, true] {
            let w = Wait::but_targets(rays);
            assert_eq!((w.sync[0] & (TARGETS | TESTS | ALL), (w.access[0] | w.access[1]) & (TARGET | DEPTH_WRITE | DEPTH_READ)), (0, 0));
            // Every stage does something of it on each side, and every access is one of a stage's.
            for i in 0..2 {
                assert!(each_does_one(w.sync[i], w.access[i]) && w.access[i] & (WRITTEN | COPY_DEST) == WRITTEN | COPY_DEST);
                assert!(valid(w.sync[i] & STAGES, w.access[i] & ACCESSES));
                assert_eq!((w.sync[i] & BUILDS != 0, w.access[i] & BUILT != 0), (rays, rays));
            }
        }
        // Only those for everything change.
        let one = Wait { sync: [COMPUTE, PIXEL], access: [WRITTEN, READ] };
        let mut all = [Wait::FULL.api(), one.api()];
        Waits::leave_targets_out(&mut all, true);
        assert_eq!(all.map(|b| b.SyncBefore.0 as u32), [Wait::but_targets(true).sync[0], COMPUTE]);
    }

    #[test]
    fn what_no_stage_does_is_everything() {
        for (s0, s1, a0, a1) in [(COPY, PIXEL, WRITTEN, READ), (COMPUTE, PIXEL, WRITTEN, NUMBERS), (COMPUTE, 0, WRITTEN, READ), (0, COMPUTE, WRITTEN, READ)] {
            assert_eq!(said(s0, s1, a0, a1), Some(Wait::FULL));
        }
    }

    /// Direct3D refuses these (tried one by one on 28 Dec 2026): the stages stay, the accesses are any.
    #[test]
    fn what_closes_no_list_is_any_access() {
        for (s0, s1, a0, a1) in [
            // A stage that does none of it.
            (COMPUTE | INDIRECT, PIXEL, WRITTEN, READ),
            (COMPUTE, COMPUTE | INDIRECT, WRITTEN, READ),
            (VERTEX | PIXEL, PIXEL, RATE, READ),
            // Written depth, and something else behind it.
            (TESTS, TESTS | PIXEL, DEPTH_WRITE, COMMON),
            (TESTS, PIXEL, DEPTH_WRITE | DEPTH_READ, CONSTANTS),
        ] {
            assert_eq!(said(s0, s1, a0, a1), Some(Wait { sync: [s0, s1], access: [COMMON; 2] }));
        }
        assert_eq!(said(TESTS, TESTS, DEPTH_WRITE, DEPTH_READ).unwrap().access, [DEPTH_WRITE, DEPTH_READ]);
        assert_eq!(said(COMPUTE, COMPUTE | INDIRECT, WRITTEN, READ | NUMBERS).unwrap().access, [WRITTEN, READ | NUMBERS]);
        // Nor do two become such a one.
        let depth = Wait::of([ALL, ALL], [DEPTH_WRITE, DEPTH_READ]);
        assert_eq!(depth.with(&Wait::of([ALL, ALL], [CONSTANTS, CONSTANTS])), None);
    }

    #[test]
    fn numbers_and_indices_are_read_by_programs_too_on_both_sides() {
        for (stage, access, shader) in [(INDEX_INPUT, INDICES, VERTEX), (VERTEX, VERTICES, VERTEX), (INDIRECT, NUMBERS, COMPUTE)] {
            let before = said(stage, COMPUTE, access, WRITTEN).unwrap();
            assert_eq!((before.sync[0], before.access[0]), (stage | shader, access | READ));
            let behind = said(COMPUTE, stage, WRITTEN, access).unwrap();
            assert_eq!((behind.sync[1], behind.access[1]), (stage | shader, access | READ));
        }
    }

    #[test]
    fn nvidias_driver_gets_one_for_everything_where_it_would_let_a_copy_past() {
        let of = |all: &[Wait], maker| {
            let mut waits = Waits::default();
            all.iter().for_each(|w| waits.add(*w));
            waits.for_card(maker).collect::<Vec<_>>()
        };
        let to_a_copy = Wait { sync: [COMPUTE, COPY], access: [WRITTEN, COMMON] };
        let (right, nameless) = (Wait { sync: [COMPUTE, COPY], access: [WRITTEN, COPY_SOURCE] }, Wait { sync: [TARGETS, PIXEL], access: [COMMON; 2] });
        let arguments = Wait { sync: [COMPUTE, INDIRECT | COMPUTE], access: [WRITTEN, NUMBERS | READ] };
        // One that names nothing behind it, and one that spoils the others of its call.
        for all in [&[to_a_copy][..], &[right, nameless], &[arguments, nameless]] {
            assert_eq!(of(all, Maker::Nvidia), [Wait::FULL], "{all:?}");
            assert_eq!(of(all, Maker::Other), all, "{all:?}");
        }
        // Shaders wait behind each of them, and what is named is heeded.
        for all in [&[nameless][..], &[right], &[arguments, right], &[Wait::FULL], &[]] {
            assert_eq!(of(all, Maker::Nvidia), all, "{all:?}");
        }
    }

    #[test]
    fn who_reads_beside_the_caches_is_told_so_beside_a_wait_for_everything() {
        let arguments = Wait { sync: [COMPUTE, INDIRECT | COMPUTE], access: [WRITTEN, NUMBERS | READ] };
        let mut waits = Waits::default();
        waits.add(arguments);
        assert_eq!(waits.for_card(Maker::Other).collect::<Vec<_>>(), [arguments], "once");
        waits.all();
        waits.add(arguments);
        assert_eq!(waits.for_card(Maker::Other).collect::<Vec<_>>(), [Wait::FULL, arguments]);
        assert_eq!(waits.for_card(Maker::Nvidia).collect::<Vec<_>>(), [Wait::FULL]);
        waits.clear();
        waits.all();
        assert_eq!(waits.for_card(Maker::Other).collect::<Vec<_>>(), [Wait::FULL], "that was another place");
    }

    #[test]
    fn our_own_waits_are_such_as_direct3d_takes() {
        for w in [Wait::WRITTEN_BY_ONE, Wait::COPIED, Wait::FULL] {
            assert!(w.goes_together() && (0..2).all(|i| valid(w.sync[i], w.access[i])), "{w:?}");
        }
    }

    #[test]
    fn waits_of_one_place_become_few_and_none_is_lost() {
        let of = |s0, s1, a0, a1| Wait::of([s0, s1], [a0, a1]);
        let mut all = Waits::default();
        let one = of(COMPUTE, COMPUTE, WRITTEN, READ);
        all.add(one);
        all.add(one);
        assert_eq!(all.0, [one]);
        all.add(of(COMPUTE, COMPUTE, WRITTEN, WRITTEN));
        assert_eq!(all.0, [Wait { sync: [COMPUTE; 2], access: [WRITTEN, READ | WRITTEN] }]);
        // Other stages: beside it.
        all.add(of(COMPUTE, PIXEL, WRITTEN, READ));
        assert_eq!(all.0.len(), 2);
        // All shaders' covers both.
        all.add(of(SHADING, SHADING, WRITTEN, READ | WRITTEN));
        assert_eq!(all.0.len(), 1);
        all.add(Wait::FULL);
        all.add(one);
        assert_eq!(all.0, [Wait::FULL]);
        all.clear();
        assert!(all.none());
        for stage in [INDEX_INPUT, VERTEX, PIXEL, TESTS, TARGETS, COMPUTE, COPY] {
            assert_ne!(all.0, [Wait::FULL]);
            all.add(Wait { sync: [stage, RESOLVE], access: [COMMON; 2] });
        }
        assert_eq!(all.0, [Wait::FULL]);
    }

    /// Whatever the engine may say, in any order, somebody waits for it: each pair of one stage and one access before and behind that is asked for is in
    /// one of the waits that are left.
    #[test]
    fn of_many_said_in_any_order_each_is_waited_for() {
        let stages = [INDEX_INPUT, VERTEX, PIXEL, TESTS, TARGETS, COMPUTE, COPY, RESOLVE, INDIRECT, SHADING, ALL];
        let accesses = [VERTICES, CONSTANTS, INDICES, TARGET, WRITTEN, DEPTH_WRITE, DEPTH_READ, READ, NUMBERS, COPY_DEST, COPY_SOURCE, COMMON, NO_ACCESS];
        let mut n = 0x2545_f491_4f6c_dd1d_u64;
        let mut any = |of: &[u32]| {
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            of[(n >> 33) as usize % of.len()]
        };
        for _ in 0..20_000 {
            let mut all = Waits::default();
            let mut asked = Vec::new();
            for _ in 0..1 + any(&[0, 1, 2, 3, 8]) {
                let (sync, access) = ([any(&stages) | any(&stages), any(&stages)], [any(&accesses), any(&accesses)]);
                let w = Wait::of(sync, access);
                assert!(w == Wait::FULL || w.goes_together() && valid(w.sync[0], w.access[0]) && valid(w.sync[1], w.access[1]), "{sync:x?} {access:x?}: {w:x?}");
                // (What is given on waits for at least what was said.)
                let said = Wait { sync, access: access.map(|a| if a == NO_ACCESS { 0x10 } else { a }) };
                let least = Wait { access: std::array::from_fn(|i| if access[i] == NO_ACCESS { w.access[i] } else { said.access[i] }), ..said };
                assert!(w.covers(&least), "{sync:x?} {access:x?}: {w:x?}");
                all.add(w);
                asked.push(w);
            }
            assert!(all.0.len() <= MOST);
            assert!(all.0.iter().all(|w| w.goes_together()), "{:x?}", all.0);
            assert!(asked.iter().all(|w| all.0.iter().any(|o| o.covers(w))), "{asked:x?} in {:x?}", all.0);
        }
    }
}
