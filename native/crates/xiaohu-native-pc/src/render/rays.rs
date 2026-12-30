//! Structures rays are traced through (`docs/PC_RENDER.md`, "Structures").
//!
//! The engine describes geometry, asks how big a structure of it gets, takes memory for it, and has it built, updated and made smaller by the
//! console's builder. Here the card's own builder does that, and the engine deals in the card's own addresses: the memory it takes for
//! structures is a [`Field`] of ours. So what it writes into its lists of instances, binds, compares and gives back is right as it stands, and
//! nothing is looked up or exchanged on the way.
//!
//! Three things a PC's builder does not know are done for it here and in the recorder's part ([`super::recorder`], `structures.rs`):
//!
//! * Triangles whose corners are packed in blocks and positions in 8 bytes are unpacked just before a build ([`Geometry`]).
//! * A structure that comes finished in one of the game's files is the console's own. The geometry it was made of comes with it, and it is
//!   built from that.
//! * A program that hit something reads the triangle's corners out of the console's structure. They are kept in a pool beside ours, or its
//!   normal alone ([`wants_normals`]).
use std::collections::HashMap;
use std::hash::Hasher;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory4};
use windows::Win32::System::Memory::{MEM_RELEASE, MEM_RESERVE, PAGE_NOACCESS, VirtualAlloc, VirtualFree};
use windows::core::{Interface, w};

use super::card::Radeon;
use super::careful::{self, Part};
use super::fast::Sum;
use super::field::{ALIGN, Field};
use super::mapper::Mapper;
use super::views::Mapped;
use crate::d3d::err;
use crate::title::get;

/// Addresses for structures; and for what is kept beside them, which programs reach by 32 bits.
const SPAN: u64 = 2 << 30;
const POOL: u64 = 4 << 30;
/// "Nowhere", where a program looks for the triangles it hit.
pub(super) const NOWHERE: u32 = u32::MAX;
/// What the list of places says of a structure whose triangles are not kept. (Of memory without one it says [`NOWHERE`].)
const UNKEPT: u32 = NOWHERE - 1;

/// Kinds of structures, as the API numbers them: one of instances, one of geometry.
pub(super) const TOP: u32 = 0;
const BOTTOM: u32 = 1;
pub(super) const ALLOW_UPDATE: u32 = 1;
pub(super) const ALLOW_COMPACTION: u32 = 2;

const SMALL_BENCH: &str = "XIAOHU_NATIVE_RAY_BENCH_SMALL";

/// Whether the buffers builds work in begin small (`XIAOHU_NATIVE_RAY_BENCH_SMALL=0`: as large as they were). Each recorder that has built has one for good, 256 MiB with
/// eight of them.
pub(super) fn small_bench() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::system::ram::on(SMALL_BENCH))
}

/// The list of places where no rays are traced: nobody looks into it then.
const SHORT_LIST: u64 = 64 << 10;
#[cfg(test)]
thread_local! {
    /// [`short_list`] on this thread.
    static TEST_SHORT_LIST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `XIAOHU_NATIVE_RAY_LIST_SHORT=1`: with ray tracing off the list of places is [`SHORT_LIST`] bytes and not 32 MiB, which lie on the card for good.
fn short_list() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    #[cfg(test)]
    if TEST_SHORT_LIST.get() {
        return true;
    }
    *ON.get_or_init(|| super::limit::in_set("XIAOHU_NATIVE_RAY_LIST_SHORT"))
}

/// The bytes of the list of places: a word for every [`ALIGN`] bytes of the structures' memory, if anybody (`on`) looks into it.
fn list_of(on: bool, short: bool) -> u64 {
    if on || !short { SPAN / ALIGN * 4 } else { SHORT_LIST }
}

const NORMALS: &str = "XIAOHU_NATIVE_RAY_NORMALS";
/// The programs that look a hit's triangle up all find a normal there, too ([`the_programs_find_normals`]).
static FOUND: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
thread_local! {
    /// Structures made on this thread are taken to have such programs.
    pub(super) static TEST_NORMALS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `XIAOHU_NATIVE_RAY_NORMALS=1`: beside a structure each triangle's normal is kept, 4 bytes, and not its corners, 36. It is all that the six programs that look
/// there make of them. They have to be newer ones than those of 4.1.1 ([`super::renewed`]); a pack for a Radeon has its own, and corners stay there.
pub(super) fn wants_normals() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::limit::in_set(NORMALS))
}

/// Said before the first [`Rays`] is made: whether each of those programs, as the pack hands it out, finds normals. Else corners are kept as ever.
pub(super) fn the_programs_find_normals(they_do: bool) {
    FOUND.store(they_do, Relaxed);
    if wants_normals() {
        let what = if they_do { "a triangle's normal is kept beside its structure, 4 bytes in place of 36" } else { "corners are kept as before, for a program of this pack finds nothing else" };
        tracing::info!("PC renderer: {NORMALS}=1: {what}");
    }
}

fn normals_are_kept() -> bool {
    #[cfg(test)]
    if TEST_NORMALS.get() {
        return true;
    }
    FOUND.load(Relaxed)
}

/// The bytes beside a structure of so many geometries and triangles, with the words in front of them (`rays.hlsl`).
fn beside_of(normals: bool, geometries: u64, triangles: u64) -> u64 {
    if normals { 4 * (geometries + 3) + 4 * triangles } else { 4 * (geometries + 2) + 36 * triangles }
}

const FAST_TRACE: u32 = 4;
const FAST_BUILD: u32 = 8;
const PERFORM_UPDATE: u32 = 0x20;
/// The flags a PC has. (The engine's others are the console's own.)
const KNOWN: u32 = 0x3f;

/// Formats the console has and a PC does not: numbers of corners packed in blocks (a PC's "16 bits of any kind"), positions in 8 bytes (a
/// PC's two floats).
const PACKED: u32 = 53;
const SMALL: u32 = 16;
const NUMBERS_16: u32 = 57;
const NUMBERS_32: u32 = 42;
const FLOATS_3: u32 = 6;
/// The bytes in front of positions in 8 bytes that say how to read them.
pub(super) const SMALL_HEAD: u64 = 32;
/// Words before a packed buffer's blocks, and the least it has behind them.
pub(super) const PACKED_HEAD: u64 = 12;

/// What a structure is made of: the API's description of it, as the engine has written it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Inputs {
    pub(super) kind: u32,
    pub(super) flags: u32,
    /// Geometries, or instances.
    pub(super) count: u32,
    /// Geometries: one behind the other (0), or an address for each.
    layout: u32,
    /// Where they are.
    pub(super) at: u64,
}

/// How a structure of instances is built that the engine wants fast to build (`XIAOHU_NATIVE_PC_RENDER_TOP_BUILD`, a trial). By Direct3D's rule of thumb
/// one to be traced fast takes two to three times as long as one of which nothing is said, and one to be built fast a half to a third as long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tops {
    /// To be traced fast: what is done where nothing is asked.
    Traced,
    /// `1`: as the engine asks.
    Asked,
    /// `2`: neither.
    Between,
}

impl Tops {
    fn said(value: Option<&str>) -> Tops {
        match value.map(str::trim) {
            Some("1") => Tops::Asked,
            Some("2") => Tops::Between,
            _ => Tops::Traced,
        }
    }

    fn wanted() -> Tops {
        static SAID: std::sync::OnceLock<Tops> = std::sync::OnceLock::new();
        *SAID.get_or_init(|| {
            let tops = Tops::said(std::env::var("XIAOHU_NATIVE_PC_RENDER_TOP_BUILD").ok().as_deref());
            match tops {
                Tops::Traced => {}
                Tops::Asked => tracing::info!("PC renderer: structures of instances are built as the engine asks"),
                Tops::Between => tracing::info!("PC renderer: structures of instances are built neither to be traced fast nor to be built fast"),
            }
            tops
        })
    }

    /// The flags for the card's builder, for the engine's.
    fn flags(self, flags: u32) -> u32 {
        match self {
            _ if flags & FAST_BUILD == 0 => flags,
            Tops::Traced => flags & !FAST_BUILD | FAST_TRACE,
            Tops::Asked => flags,
            Tops::Between => flags & !(FAST_BUILD | FAST_TRACE),
        }
    }
}

/// How far builds, and the programs of ours before them, hold up the rest of the card (`XIAOHU_NATIVE_STRUCTURE_WAITS`, a trial).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Waits {
    /// Between any two parts of it everything waits for everything ([`barrier`]): what is done where nothing is asked.
    All,
    /// `1`: each part waits for those whose work it reads, and no caches but theirs are emptied. In front of the whole and behind it everything waits.
    Own,
    /// `2`: and what the engine draws behind it need not wait for the builds; what computes, copies or builds does. Not on an RX 6000, where nothing is to
    /// run beside builds ([`Rays::at_once`]).
    Beside,
}

impl Waits {
    fn said(value: Option<&str>, radeon: Option<Radeon>) -> Waits {
        match value.map(str::trim) {
            Some("1") => Waits::Own,
            Some("2") if radeon == Some(Radeon::Rdna2) => Waits::Own,
            Some("2") => Waits::Beside,
            _ => Waits::All,
        }
    }
}

#[cfg(test)]
thread_local! {
    /// The switch's value for the [`Rays`] made on this thread.
    pub(super) static TEST_WAITS: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

fn waits(radeon: Option<Radeon>) -> Waits {
    #[cfg(test)]
    if let Some(value) = TEST_WAITS.get() {
        return Waits::said(Some(value), radeon);
    }
    let said = Waits::said(std::env::var("XIAOHU_NATIVE_STRUCTURE_WAITS").ok().as_deref(), radeon);
    match said {
        Waits::All => {}
        Waits::Own => tracing::info!("PC renderer: the parts of a build of structures for rays wait for each other alone (XIAOHU_NATIVE_STRUCTURE_WAITS)"),
        Waits::Beside => tracing::info!("PC renderer: the parts of a build of structures for rays wait for each other alone, and draws do not wait for them (XIAOHU_NATIVE_STRUCTURE_WAITS=2)"),
    }
    said
}

impl Inputs {
    /// A structure rays go through without hitting anything.
    pub(super) fn of_nothing() -> Inputs {
        Inputs { kind: BOTTOM, flags: FAST_TRACE, count: 0, layout: 0, at: 0 }
    }

    #[cfg(test)]
    pub(super) fn new(kind: u32, flags: u32, count: u32, at: u64) -> Inputs {
        Inputs { kind, flags, count, layout: 0, at }
    }

    /// The flags for the card's builder. Rays go through the structures of instances many times a frame, and they are small: they are built to
    /// be traced fast, not to be built fast ([`Tops`]).
    pub(super) fn wanted(&self) -> u32 {
        let flags = self.flags & KNOWN & !PERFORM_UPDATE;
        if self.kind == TOP { Tops::wanted().flags(flags) } else { flags }
    }

    /// The geometries of a structure (none of one of instances).
    ///
    /// # Safety
    /// The engine's own, alive for the call.
    pub(super) unsafe fn geometries(&self) -> Vec<Geometry> {
        if self.kind == TOP || self.at == 0 {
            return Vec::new();
        }
        // SAFETY: the caller's: so many descriptions, or addresses of them, of seven words each.
        (0..self.count as usize)
            .map(|i| unsafe { Geometry(if self.layout == 0 { get(self.at as usize + 56 * i) } else { get(get::<usize>(self.at as usize + 8 * i)) }) })
            .collect()
    }

    /// A number for all that must be the same for a structure to be brought up to date and not built anew.
    pub(super) fn sum(&self, geometries: &[Geometry]) -> u64 {
        let mut sum = Sum::default();
        sum.write_u32(self.kind);
        sum.write_u32(self.wanted());
        // (Instances come and go: a structure of them is always built.)
        sum.write_u32(if self.kind == TOP { 0 } else { self.count });
        for g in geometries {
            let [kind, transform, formats, counts, ..] = g.0;
            [kind, u64::from(transform != 0), formats, counts].iter().for_each(|&w| sum.write_u64(w));
        }
        sum.finish()
    }
}

/// One geometry of a structure: the API's description with the console's formats in it. In words of 8 bytes: what it is and its flags; where
/// it is moved to (an address of 3 rows of 4 floats, or 0); the formats of the corners' numbers and of the corners; how many of each; where the
/// numbers are; where the corners are; from one to the next. Boxes have how many, where, and from one to the next from the second word on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Geometry(pub(super) [u64; 7]);

impl Geometry {
    /// (Everything else the API knows is boxes.)
    pub(super) fn of_triangles(&self) -> bool {
        self.0[0] as u32 == 0
    }
    pub(super) fn transform(&self) -> u64 {
        if self.of_triangles() { self.0[1] } else { 0 }
    }
    /// The formats of the corners' numbers and of the corners.
    fn formats(&self) -> (u32, u32) {
        (self.0[2] as u32, (self.0[2] >> 32) as u32)
    }
    /// How many numbers of corners and how many corners there are.
    pub(super) fn counts(&self) -> (u32, u32) {
        let (numbers, corners) = (self.0[3] as u32, (self.0[3] >> 32) as u32);
        (if self.formats().0 == 0 { 0 } else { numbers }, corners)
    }
    pub(super) fn numbers_at(&self) -> u64 {
        self.0[4]
    }
    /// Where the corners (or the boxes) are.
    pub(super) fn corners_at(&self) -> u64 {
        if self.of_triangles() { self.0[5] } else { self.0[2] }
    }
    /// Bytes from one corner (or box) to the next. (The highest of the 16 bits the console has for it says something else.)
    pub(super) fn stride(&self) -> u64 {
        if self.of_triangles() { self.0[6] & 0x7fff } else { self.0[3] }
    }
    /// A packed triangle's first and last corner change places.
    pub(super) fn turned(&self) -> bool {
        self.of_triangles() && self.0[6] & 0x8000 != 0
    }
    pub(super) fn packed(&self) -> bool {
        self.of_triangles() && self.formats().0 == PACKED
    }
    pub(super) fn small(&self) -> bool {
        self.of_triangles() && self.formats().1 == SMALL
    }

    pub(super) fn triangles(&self) -> u32 {
        if !self.of_triangles() {
            return 0;
        }
        let (numbers, corners) = self.counts();
        (if self.formats().0 == 0 { corners } else { numbers }) / 3
    }

    /// The bytes its corners' numbers take when they are unpacked (two triangles at a time), and its corners.
    pub(super) fn unpacked(&self) -> [u64; 2] {
        let numbers = if self.packed() { 12 * u64::from(self.triangles().div_ceil(2)) } else { 0 };
        let corners = if self.small() { 12 * u64::from(self.counts().1) } else { 0 };
        [numbers, corners].map(|n| n.next_multiple_of(ALIGN))
    }

    /// The bytes of its corners' numbers and of its corners, as the engine has them, at least.
    pub(super) fn bytes(&self) -> [u64; 2] {
        let (numbers, corners) = self.counts();
        let of_numbers = match self.formats().0 {
            0 => 0,
            PACKED => PACKED_HEAD + 4 * u64::from(self.triangles()),
            NUMBERS_32 => 4 * u64::from(numbers),
            _ => 2 * u64::from(numbers),
        };
        let all = if self.of_triangles() { u64::from(corners) } else { self.0[1] };
        [of_numbers, all * self.stride()]
    }

    /// For the card: `places` are where it is moved to, its corners' numbers and its corners (or boxes), the way the card takes them.
    pub(super) fn for_card(&self, places: [u64; 3]) -> D3D12_RAYTRACING_GEOMETRY_DESC {
        let [transform, numbers_at, corners_at] = places;
        let flags = D3D12_RAYTRACING_GEOMETRY_FLAGS((self.0[0] >> 32) as i32 & 3);
        if !self.of_triangles() {
            let boxes = D3D12_RAYTRACING_GEOMETRY_AABBS_DESC {
                AABBCount: self.0[1],
                AABBs: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: corners_at, StrideInBytes: self.stride() },
            };
            return D3D12_RAYTRACING_GEOMETRY_DESC {
                Type: D3D12_RAYTRACING_GEOMETRY_TYPE_PROCEDURAL_PRIMITIVE_AABBS,
                Flags: flags,
                Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 { AABBs: boxes },
            };
        }
        let (numbers, corners) = self.counts();
        let (of_numbers, of_corners) = self.formats();
        let triangles = D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
            Transform3x4: transform,
            IndexFormat: DXGI_FORMAT(if self.packed() { NUMBERS_16 } else { of_numbers } as i32),
            VertexFormat: DXGI_FORMAT(self.corners_format() as i32),
            IndexCount: if self.packed() { 3 * self.triangles() } else { numbers },
            VertexCount: corners,
            IndexBuffer: numbers_at,
            VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: corners_at, StrideInBytes: if of_corners == SMALL { 12 } else { self.stride() } },
        };
        D3D12_RAYTRACING_GEOMETRY_DESC { Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES, Flags: flags, Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 { Triangles: triangles } }
    }

    /// The format of its corners on the card.
    pub(super) fn corners_format(&self) -> u32 {
        if self.small() { FLOATS_3 } else { self.formats().1 }
    }
    /// The bytes of one of its corners' numbers on the card.
    pub(super) fn number_bytes(&self) -> u32 {
        match self.formats().0 {
            0 => 0,
            NUMBERS_32 => 4,
            _ => 2,
        }
    }
}

/// What a structure was built as.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Built {
    pub(super) flags: u32,
    /// See [`Inputs::sum`].
    pub(super) sum: u64,
    /// Made smaller since.
    pub(super) small: bool,
}

/// Memory of one structure.
#[derive(Clone, Copy, Debug, Default)]
struct Taken {
    len: u64,
    /// It lies in the stretch the engine deals out by itself.
    dealt: bool,
    built: Option<Built>,
    /// What was built is one of instances.
    top: bool,
    /// What is kept beside it, in the pool: where, and how much.
    beside: Option<(u64, u64)>,
}

/// Programs of ours that run for builds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Program {
    Triangles,
    Corners,
    Positions,
    Instances,
    /// In place of [`Program::Positions`] ([`wants_normals`]).
    Normals,
}

const CODE: [&[u8]; 5] = [
    include_bytes!("../../shaders/rays_triangles.dxil"),
    include_bytes!("../../shaders/rays_corners.dxil"),
    include_bytes!("../../shaders/rays_positions.dxil"),
    include_bytes!("../../shaders/rays_instances.dxil"),
    include_bytes!("../../shaders/rays_normals.dxil"),
];
/// In place of the fourth for a Radeon: an instance left out has no mask either, and none lies flat in the world (`rays.hlsl`).
const INSTANCES_OF_RADEON: &[u8] = include_bytes!("../../shaders/rays_instances_radeon.dxil");

/// In place of the second for a Radeon: corners that are no numbers lie at one point (`rays.hlsl`).
const CORNERS_OF_RADEON: &[u8] = include_bytes!("../../shaders/rays_corners_radeon.dxil");

/// `XIAOHU_NATIVE_RADEON_BROKEN_POINTS=0`: a Radeon gets [`CODE`]'s, too.
fn broken_points() -> bool {
    crate::system::ram::on("XIAOHU_NATIVE_RADEON_BROKEN_POINTS")
}

/// `XIAOHU_NATIVE_RADEON_UNBUILT=0`: on a Radeon, too, a pass over a structure nobody built yet runs, over the one with nothing in it. (AMD's own driver, under
/// Windows.)
fn unbuilt_is_left_out() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !crate::panels::on_wine() && crate::system::ram::on("XIAOHU_NATIVE_RADEON_UNBUILT"))
}

/// Since the start.
#[derive(Default)]
pub(crate) struct Counts {
    pub(super) built: AtomicU64,
    pub(super) updated: AtomicU64,
    /// Those the engine wanted brought up to date, but there was nothing the same to start from.
    pub(super) anew: AtomicU64,
    pub(super) of_files: AtomicU64,
    pub(super) of_instances: AtomicU64,
    pub(super) instances: AtomicU64,
    pub(super) made_small: AtomicU64,
    pub(super) unpacked: AtomicU64,
    pub(super) triangles: AtomicU64,
    /// The buffers builds work in, one of each recorder that has built, and their bytes. They stay.
    pub(super) benches: AtomicU64,
    pub(super) bench_bytes: AtomicU64,
    /// Where they begin small: the most one build needed, how often others waited for want of room there, and how often one got a larger buffer.
    pub(super) bench_most: AtomicU64,
    pub(super) bench_full: AtomicU64,
    pub(super) bench_grew: AtomicU64,
    /// Sizes the engine asked for; memory it took and gave back; what there was none for.
    asked: AtomicU64,
    taken: AtomicU64,
    given_back: AtomicU64,
    refused: AtomicU64,
    /// The most materials of what rays may hit in a frame, the most new structures of files, and frames with as many of those as may be.
    materials: AtomicU64,
    files_new: AtomicU64,
    files_full: AtomicU64,
    /// The most bytes the engine counted in a frame for its own structures, and how many it allows.
    counted: AtomicU64,
    allowed: AtomicU64,
    /// Programs that were given one that has memory, but was never built: they get the one with nothing in it.
    pub(super) early: AtomicU64,
}

/// See the module.
pub(crate) struct Rays {
    device: ID3D12Device5,
    structures: Field,
    /// See [`apart`].
    _numbers: Option<Numbers>,
    /// Where the triangles of a structure's geometry are kept, and for one of instances where each instance's are.
    pool: Field,
    /// For every [`ALIGN`] bytes of the structures' memory: where in the pool the triangles of the one that begins there are.
    places: Mapped,
    /// By their places. Each belongs to whoever took it, until it is given back.
    taken: Mutex<HashMap<u64, Taken>>,
    /// Given back, but still a structure for the card: since which frame, where, and its bytes. (Locked after `taken`, never before it.)
    fading: Mutex<Vec<(u64, u64, u64)>>,
    /// The stretch the engine deals out by itself.
    dealt: Mutex<Vec<(u64, u64)>>,
    pub(super) signature: ID3D12RootSignature,
    programs: [ID3D12PipelineState; 5],
    /// Normals are kept beside structures and not corners ([`wants_normals`]).
    normals: bool,
    /// A structure with no instances, for programs whose own is not there.
    pub(super) nothing: u64,
    /// The bytes a structure without geometry takes.
    pub(super) least: u64,
    /// The card can build structures at all.
    builds: bool,
    /// Structures are built (else rays hit nothing: [`super::light::rays`]).
    on: bool,
    /// Flags a structure is not brought up to date with, though it was built with them.
    not_again: u32,
    /// One of AMD's cards: see [`Self::may_be_updated`] and [`Self::at_once`].
    radeon: Option<Radeon>,
    pub(super) waits: Waits,
    /// The card writes the list of places itself where a structure is built ([`Self::noted`], [`Part::Places`]).
    by_card: bool,
    frame: AtomicU64,
    old: Mutex<Vec<(u64, ID3D12Resource)>>,
    /// What became of each structure, if somebody looks at them ([`super::listing::follows_rays`]): when, what, its address, and a number.
    past: Mutex<Vec<(u64, &'static str, u64, u64)>>,
    pub(super) counts: Counts,
}

// SAFETY: D3D12 objects are free-threaded; the rest is atomics and mutexes.
unsafe impl Send for Rays {}
// SAFETY: as above.
unsafe impl Sync for Rays {}

/// Where in a build something waits, with [`Waits::Own`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// Behind our own programs, whose triangles and instances the builds read, and others of our programs.
    Unpacked,
    /// Between builds that have nothing of each other's, for cards that are to have few at once.
    Row,
    /// Behind builds and smaller copies: for who traces them, builds on them or copies them, reads what was kept beside them or their sizes, or writes over
    /// what they were built from.
    Done,
}

impl Place {
    /// The stages and accesses that are waited for, and those that wait. Each stage does one of the accesses at least, and each access is one of a stage's,
    /// or Direct3D does not take it (DirectX-Specs, D3D12EnhancedBarriers.md, "Access Bits Barrier Sync Compatibility"). A build reads triangles and
    /// instances as a shader's resource; its notes are writes of its own.
    fn between(self) -> [(D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS); 2] {
        const COMPUTE: D3D12_BARRIER_SYNC = D3D12_BARRIER_SYNC_COMPUTE_SHADING;
        const BUILD: D3D12_BARRIER_SYNC = D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE;
        const SMALLER: D3D12_BARRIER_SYNC = D3D12_BARRIER_SYNC_COPY_RAYTRACING_ACCELERATION_STRUCTURE;
        const SIZES: D3D12_BARRIER_SYNC = D3D12_BARRIER_SYNC_EMIT_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO;
        const WRITTEN: D3D12_BARRIER_ACCESS = D3D12_BARRIER_ACCESS_UNORDERED_ACCESS;
        const READ: D3D12_BARRIER_ACCESS = D3D12_BARRIER_ACCESS_SHADER_RESOURCE;
        let structures = D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE | D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ;
        match self {
            Place::Unpacked => [(COMPUTE, WRITTEN), (COMPUTE | BUILD, WRITTEN | READ | structures)],
            Place::Row => [(BUILD, structures); 2],
            Place::Done => [
                (COMPUTE | BUILD | SMALLER | SIZES, WRITTEN | structures),
                (
                    COMPUTE | BUILD | SMALLER | SIZES | D3D12_BARRIER_SYNC_COPY,
                    WRITTEN | READ | structures | D3D12_BARRIER_ACCESS_COPY_SOURCE | D3D12_BARRIER_ACCESS_COPY_DEST,
                ),
            ],
        }
    }
}

/// [`barrier`], or no more than `place` needs.
pub(super) fn wait(list: &ID3D12GraphicsCommandList7, waits: Waits, place: Place) {
    if waits == Waits::All {
        return barrier(list);
    }
    let [before, after] = place.between();
    let one = [D3D12_GLOBAL_BARRIER { SyncBefore: before.0, SyncAfter: after.0, AccessBefore: before.1, AccessAfter: after.1 }];
    let group = D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: one.as_ptr() } };
    // SAFETY: a list of the caller's; the barrier lives for the call.
    unsafe { list.Barrier(&[group]) };
}

/// What reads and writes structures, and what builds them, waits for what did before.
pub(super) fn barrier(list: &ID3D12GraphicsCommandList7) {
    let structures = D3D12_GLOBAL_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE | D3D12_BARRIER_SYNC_COPY_RAYTRACING_ACCELERATION_STRUCTURE,
        SyncAfter: D3D12_BARRIER_SYNC_ALL,
        AccessBefore: D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE | D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ,
        AccessAfter: D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE | D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ,
    };
    let memory = D3D12_GLOBAL_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC_ALL,
        SyncAfter: D3D12_BARRIER_SYNC_ALL,
        AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
        AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
    };
    let all = [memory, structures];
    let group = D3D12_BARRIER_GROUP {
        Type: D3D12_BARRIER_TYPE_GLOBAL,
        NumBarriers: all.len() as u32,
        Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: all.as_ptr() },
    };
    // SAFETY: a list of the caller's; the barriers live for the call.
    unsafe { list.Barrier(&[group]) };
}

/// Has the card write these words where they belong ([`Rays::noted`]), and what follows find them.
pub(super) fn note(list: &ID3D12GraphicsCommandList7, words: &[(u64, u32)]) {
    if words.is_empty() {
        return;
    }
    let all: Vec<_> = words.iter().map(|&(at, word)| D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: at, Value: word }).collect();
    // SAFETY: a list of the caller's; an array of so many, read during the call; places in a buffer of ours that lives as long as the renderer.
    unsafe { list.WriteBufferImmediate(all.len() as u32, all.as_ptr(), None) };
    barrier(list);
}

/// The API's description of a build's inputs. (`descriptions` has to live as long as it is used.)
pub(super) fn inputs(kind: u32, flags: u32, count: u32, instances: u64, descriptions: &[D3D12_RAYTRACING_GEOMETRY_DESC]) -> D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE(kind as i32),
        Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS(flags as i32),
        NumDescs: count,
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        Anonymous: if kind == TOP {
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: instances }
        } else {
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: descriptions.as_ptr() }
        },
    }
}

/// How much a structure takes, a build's own notes, and an update's.
fn ask(device: &ID3D12Device5, inputs: &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS) -> [u64; 3] {
    let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
    // SAFETY: a description that lives for the call, and our own answer.
    unsafe { device.GetRaytracingAccelerationStructurePrebuildInfo(inputs, &mut info) };
    [info.ResultDataMaxSizeInBytes, info.ScratchDataSizeInBytes, info.UpdateScratchDataSizeInBytes].map(|n| n.max(1).next_multiple_of(ALIGN))
}

/// A buffer of the card's own memory that builds work in: programs of ours and the builder read some of it and write some at the same time.
/// (It is made without a state for the whole of it, which would be one or the other.)
pub(super) fn own_buffer(device: &ID3D12Device, bytes: u64) -> Result<ID3D12Resource, String> {
    let desc = D3D12_RESOURCE_DESC1 {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let properties = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let device: ID3D12Device10 = device.cast().map_err(err("the device is no ID3D12Device10"))?;
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a plain creation.
    unsafe { device.CreateCommittedResource3(&properties, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT_UNDEFINED, None, None, None, &mut made) }
        .map_err(err("a buffer for builds"))?;
    let made = made.ok_or("no buffer for builds")?;
    // SAFETY: a name for whoever looks at a capture.
    let _ = unsafe { made.SetName(w!("the builds' bench")) };
    // (Every build writes and reads here. Without a word of ours it would leave a full card before what is drawn into.)
    super::stale::count(&[&made], false);
    Ok(made)
}

impl Rays {
    /// `mapper`: who puts memory behind the structures' addresses.
    pub(crate) fn new(device: &ID3D12Device, mapper: &Arc<Mapper>) -> Result<Rays, String> {
        Rays::on_a_card(device, mapper, super::card::rays_of(device), super::card::radeon())
    }

    /// `tier`: how much of ray tracing the card has. Below 1.1 rays hit nothing, below 1.0 nothing is ever built.
    fn on_a_card(device: &ID3D12Device, mapper: &Arc<Mapper>, tier: i32, radeon: Option<Radeon>) -> Result<Rays, String> {
        let builds = tier >= D3D12_RAYTRACING_TIER_1_0.0;
        let own: ID3D12Device5 = device.cast().map_err(err("the device's ray tracing"))?;
        // SAFETY: plain creations; programs of ours, whose root signature stands in each of them.
        let (queue, signature, programs) = unsafe {
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .map_err(err("the structures' queue"))?;
            let signature: ID3D12RootSignature = device.CreateRootSignature(0, CODE[0]).map_err(err("the builds' root signature"))?;
            let make = |code: &[u8]| {
                let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::ManuallyDrop::new(Some(signature.clone())),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                };
                let made = device.CreateComputePipelineState::<ID3D12PipelineState>(&desc);
                std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
                made.map_err(err("a program for builds"))
            };
            (queue, signature.clone(), [make(CODE[0])?, make(if radeon.is_some() && broken_points() { CORNERS_OF_RADEON } else { CODE[1] })?, make(CODE[2])?, make(if radeon.is_some() { INSTANCES_OF_RADEON } else { CODE[3] })?, make(CODE[4])?])
        };
        let (structures, numbers) = apart(|| Field::new(device, mapper, SPAN, builds))?;
        let pool = Field::new(device, mapper, POOL, false)?;
        let on = tier >= D3D12_RAYTRACING_TIER_1_1.0 && super::light::rays();
        let places = Mapped::new(device, list_of(on, short_list()))?;
        if places.bytes == SHORT_LIST {
            tracing::info!("PC renderer: no rays, and the list of their structures takes {} KiB in place of {} MiB", places.bytes >> 10, list_of(true, true) >> 20);
        }
        // SAFETY: the whole mapping, which is ours.
        unsafe { std::ptr::write_bytes(places.cpu as *mut u8, 0xff, places.bytes as usize) };
        let least = if builds { ask(&own, &inputs(BOTTOM, FAST_TRACE, 0, 0, &[]))[0] } else { NOBODY };
        // (Without builds an address with memory behind it, which no program looks at.)
        let nothing = if builds { empty(device, &own, &queue, &structures, mapper)? } else { structures.va + structures.take(NOBODY)? };
        // (The first of the pool is nobody's and stays noughts: where a program is led there, no triangle is found.)
        pool.take(ALIGN)?;
        for (va, bytes, what) in [(structures.va, SPAN, careful::STRUCTURES), (pool.va, POOL, careful::BESIDE), (places.va, places.bytes, careful::PLACES)] {
            careful::lies(va, bytes, what, 0);
        }
        Ok(Rays {
            device: own,
            nothing,
            least,
            on,
            builds,
            not_again: if of_nvidia(device) { ALLOW_COMPACTION } else { 0 },
            radeon,
            waits: waits(radeon),
            by_card: careful::on(Part::Places),
            structures,
            _numbers: numbers,
            pool,
            places,
            taken: Mutex::default(),
            fading: Mutex::default(),
            dealt: Mutex::default(),
            signature,
            programs,
            normals: normals_are_kept(),
            frame: AtomicU64::new(0),
            old: Mutex::default(),
            past: Mutex::default(),
            counts: Counts::default(),
        })
    }

    /// Structures are built.
    pub(super) fn on(&self) -> bool {
        self.on
    }

    /// Whether a structure built with the flags `was` may be brought up to date with `now`, by its card. On AMD's a structure of instances is built
    /// anew instead (the update can stop the card for good), and any other whose smaller copy is wanted now and was not then, or the other way
    /// round. (From NOTICE#04, GPL-3.0-or-later: VGLALALA and iceboerg00.)
    pub(super) fn may_be_updated(&self, top: bool, was: u32, now: u32) -> bool {
        self.radeon.is_none() || !top && (was ^ now) & ALLOW_COMPACTION == 0
    }

    /// So many builds run beside each other at the most, if there is a limit. RX 6000 cards are lost in long rows of them; there nothing of ours runs
    /// beside them either. (NOTICE#04's, too.)
    pub(super) fn at_once(&self) -> Option<usize> {
        (self.radeon == Some(Radeon::Rdna2)).then_some(4)
    }

    /// The flags a structure built with `flags` is brought up to date with.
    pub(super) fn again(&self, flags: u32) -> u32 {
        flags & !self.not_again | PERFORM_UPDATE
    }

    /// What fills the room beside a structure of so many geometries and triangles, and how large that is.
    pub(super) fn keeps(&self, geometries: u64, triangles: u64) -> (Program, u64) {
        (if self.normals { Program::Normals } else { Program::Positions }, beside_of(self.normals, geometries, triangles))
    }

    pub(super) fn program(&self, which: Program) -> &ID3D12PipelineState {
        &self.programs[which as usize]
    }

    fn taken(&self) -> MutexGuard<'_, HashMap<u64, Taken>> {
        self.taken.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn fading(&self) -> MutexGuard<'_, Vec<(u64, u64, u64)>> {
        self.fading.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The card's address of the pool, and what programs that look instances up in it want to know of the structures' memory.
    pub(super) fn pool(&self) -> u64 {
        self.pool.va
    }
    pub(super) fn places(&self) -> (u64, [u32; 3]) {
        (self.places.va, [self.structures.va as u32, (self.structures.va >> 32) as u32, (self.places.bytes / 4) as u32])
    }

    /// Writes down what an instance finds of the structure that begins at `at`. (A short list has room for the first ones alone, and no reader.)
    fn place_is(&self, at: u64, word: u32) {
        let entry = at / ALIGN;
        if entry < self.places.bytes / 4 {
            self.places.put(entry as u32, word);
        }
    }

    /// An address lies in the structures' memory.
    pub(crate) fn holds(&self, at: u64) -> bool {
        at.wrapping_sub(self.structures.va) < SPAN
    }

    // -----------------------------------------------------------------------
    // What the engine asks.
    // -----------------------------------------------------------------------

    /// How big a structure gets.
    pub(super) fn sizes(&self, of: &Inputs, geometries: &[Geometry]) -> [u64; 3] {
        self.counts.asked.fetch_add(1, Relaxed);
        if !self.builds {
            return [NOBODY; 3];
        }
        // (The builder looks whether an address is there, not where it is.)
        let there = |address: u64| if address != 0 { ALIGN } else { 0 };
        let all: Vec<_> = geometries.iter().map(|g| g.for_card([there(g.transform()), if g.counts().0 != 0 { ALIGN } else { 0 }, ALIGN])).collect();
        ask(&self.device, &inputs(of.kind, of.wanted(), if of.kind == TOP { of.count } else { all.len() as u32 }, ALIGN, &all))
    }

    /// The same for a description of the engine's. Where none are built those of geometry take nothing: that is the engine's own word for none, and it
    /// takes no memory and builds nothing then.
    ///
    /// # Safety
    /// It and its geometries are alive for the call.
    pub(crate) unsafe fn sizes_of(&self, description: usize) -> [u64; 3] {
        // SAFETY: the caller's.
        unsafe {
            let of = get::<Inputs>(description);
            if !self.on && of.kind != TOP {
                return [0; 3];
            }
            self.sizes(&of, &of.geometries())
        }
    }

    /// Memory for a structure: its address.
    pub(crate) fn take(&self, bytes: u64) -> Option<u64> {
        match self.structures.take(bytes) {
            Ok(at) => {
                self.counts.taken.fetch_add(1, Relaxed);
                self.notes("taken", at, bytes);
                self.taken().insert(at, Taken { len: bytes, ..Default::default() });
                Some(self.structures.va + at)
            }
            Err(_) => {
                self.counts.refused.fetch_add(1, Relaxed);
                None
            }
        }
    }

    /// A stretch the engine deals out by itself: memory comes behind the pieces.
    pub(crate) fn take_stretch(&self, bytes: u64) -> Option<u64> {
        let at = self.structures.take_bare(bytes)?;
        self.dealt.lock().unwrap_or_else(|e| e.into_inner()).push((at, bytes));
        Some(self.structures.va + at)
    }

    /// The engine dealt out a piece of its stretch. `false`: there is no memory for it.
    pub(crate) fn piece(&self, address: u64, bytes: u64) -> bool {
        if !self.holds(address) || bytes == 0 {
            return false;
        }
        let at = address - self.structures.va;
        if self.structures.back(at, bytes).is_err() {
            self.counts.refused.fetch_add(1, Relaxed);
            return false;
        }
        self.counts.taken.fetch_add(1, Relaxed);
        self.notes("dealt out", at, bytes);
        // (What lay there and began elsewhere is overwritten soon. One that begins at the same place gets a new entry when it is built.)
        self.fading().retain(|&(_, from, len)| {
            let over = from != at && from < at + bytes && at < from + len;
            if over {
                self.place_is(from, NOWHERE);
            }
            !over
        });
        let before = self.taken().insert(at, Taken { len: bytes, dealt: true, ..Default::default() });
        // (One that began there and that nobody told us the end of.)
        if let Some(t) = before {
            self.leaves(at, &t, self.frame.load(Relaxed));
        }
        true
    }

    /// The engine gives an address back (`why`: for whoever looks at it later). `true`: it was ours to deal out, and nobody else has to hear
    /// of it.
    pub(crate) fn given_back(&self, address: u64, why: &'static str) -> bool {
        if !self.holds(address) {
            return false;
        }
        let at = address - self.structures.va;
        self.notes(why, at, 0);
        let now = self.frame.load(Relaxed);
        // (The first piece of a stretch begins where the stretch does. The engine gives the stretch back when nothing of it is used.)
        let gone = self.taken().remove(&at);
        if let Some(t) = gone {
            self.leaves(at, &t, now);
            return !t.dealt;
        }
        let mut stretches = self.dealt.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = stretches.iter().position(|s| s.0 == at) {
            let (at, bytes) = stretches.swap_remove(i);
            let left: Vec<_> = self.taken().extract_if(|a, _| (at..at + bytes).contains(a)).collect();
            left.iter().for_each(|(at, t)| self.leaves(*at, t, now));
            self.structures.leave_bare(at, bytes, now);
            return true;
        }
        // (A piece nobody told us of is the engine's own to give back.)
        !stretches.iter().any(|&(from, bytes)| (from..from + bytes).contains(&at))
    }

    fn notes(&self, what: &'static str, at: u64, number: u64) {
        if super::listing::follows_rays() {
            self.past.lock().unwrap_or_else(|e| e.into_inner()).push((self.frame.load(Relaxed), what, at, number));
        }
    }

    /// What became of each structure, a line each: the frame, what, its address, and a number (bytes, an entry, flags, or another address).
    pub(super) fn past(&self) -> String {
        let all = self.past.lock().unwrap_or_else(|e| e.into_inner());
        let mut text = format!("now {}\n", self.frame.load(Relaxed));
        all.iter().for_each(|(frame, what, at, number)| text.push_str(&format!("{frame} {what} {:#x} {number:#x}\n", self.structures.va + at)));
        text
    }

    fn leaves(&self, at: u64, t: &Taken, now: u64) {
        self.counts.given_back.fetch_add(1, Relaxed);
        // The list of places keeps it until its memory goes ([`Rays::frame`]): the card reads that list when it builds, and may be two frames behind.
        // The engine gives a structure back a frame or two after its last use. (Until 12-24 it was struck out at once, and what it belonged to was
        // missing from reflections for a frame.)
        let mut fading = self.fading();
        fading.retain(|f| f.1 != at);
        fading.push((now, at, t.len));
        drop(fading);
        if let Some((place, bytes)) = t.beside {
            self.pool.leave(place, bytes, now);
        }
        if t.dealt {
            self.structures.leave_memory(at, t.len, now);
        } else {
            self.structures.leave(at, t.len, now);
        }
    }

    // -----------------------------------------------------------------------
    // What the recorder does.
    // -----------------------------------------------------------------------

    /// How much memory a structure's address has, and what was built there.
    pub(super) fn at(&self, address: u64) -> Option<(u64, Option<Built>)> {
        if !self.holds(address) {
            return None;
        }
        self.taken().get(&(address - self.structures.va)).map(|t| (t.len, t.built))
    }

    /// Whether a structure of instances was built at an address and is there still: one a ray may begin in.
    pub(super) fn stands(&self, address: u64) -> bool {
        self.holds(address) && self.taken().get(&(address - self.structures.va)).is_some_and(|t| t.top && t.built.is_some())
    }

    /// For people: what lies at an address where no structure's memory begins, and since when.
    pub(super) fn whereabouts(&self, address: u64) -> String {
        if !self.holds(address) {
            return format!("{address:#x}, not among the structures");
        }
        let at = address - self.structures.va;
        if let Some((from, len)) = self.taken().iter().map(|(from, t)| (*from, t.len)).find(|&(from, len)| (from..from + len).contains(&at)) {
            return format!("{address:#x}, {} bytes into one of {len}", at - from);
        }
        let now = self.frame.load(Relaxed);
        if let Some(&(since, from, _)) = self.fading().iter().find(|&&(_, from, len)| (from..from + len).contains(&at)) {
            return format!("{address:#x}, given back {} frames ago{}", now.saturating_sub(since), if from == at { "" } else { ", inside another" });
        }
        let dealt = self.dealt.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|&(from, len)| (from..from + len).contains(&at));
        format!("{address:#x}, {}", if dealt { "in a stretch of the engine's, dealt out to nobody" } else { "given back long ago or never dealt out" })
    }

    /// A structure is built at an address from here on. `beside`: the bytes that are kept beside it, `top`: it is one of instances, and next time it may be
    /// some more. Where they go (the same place as before if it serves), or [`NOWHERE`].
    ///
    /// The list of places does not name one of instances. It is what instances are looked up in, and one that still names a structure long given back
    /// may find that of instances at the same address, which no instance can be of: what the builder makes of it nobody knows.
    pub(super) fn built(&self, address: u64, built: Built, beside: u64, top: bool) -> u32 {
        let at = address.wrapping_sub(self.structures.va);
        let now = self.frame.load(Relaxed);
        self.notes("built", at, built.flags.into());
        let mut taken = self.taken();
        let Some(t) = taken.get_mut(&at) else { return NOWHERE };
        let serves = |have: u64| have >= beside && have <= 2 * beside.next_multiple_of(4096);
        if let Some((place, bytes)) = t.beside.filter(|&(_, bytes)| beside == 0 || !serves(bytes)) {
            self.pool.leave(place, bytes, now);
            t.beside = None;
        }
        if t.beside.is_none() && beside != 0 {
            let bytes = if top { beside + beside / 4 } else { beside };
            t.beside = self.pool.take(bytes).ok().map(|place| (place, bytes));
        }
        t.built = Some(built);
        t.top = top;
        let place = t.beside.map(|(place, _)| place as u32);
        if !self.by_card {
            self.place_is(at, if top { NOWHERE } else { place.unwrap_or(UNKEPT) });
        }
        place.unwrap_or(NOWHERE)
    }

    /// A structure was made smaller: what is kept beside it goes along. (The first one's lists still find it where it was.)
    pub(super) fn made_small(&self, from: u64, to: u64) {
        let [from, to] = [from, to].map(|a| a.wrapping_sub(self.structures.va));
        self.notes("made smaller at", from, self.structures.va + to);
        let mut taken = self.taken();
        let Some(&source) = taken.get(&from) else { return };
        if !taken.contains_key(&to) {
            return;
        }
        if let Some(t) = taken.get_mut(&from) {
            t.beside = None;
        }
        if let Some(t) = taken.get_mut(&to) {
            if let Some((place, bytes)) = t.beside.take() {
                self.pool.leave(place, bytes, self.frame.load(Relaxed));
            }
            (t.built, t.beside) = (source.built.map(|b| Built { small: true, ..b }), source.beside);
            t.top = source.top;
        }
        if !self.by_card {
            self.place_is(to, source.beside.map_or(UNKEPT, |(place, _)| place as u32));
        }
    }

    /// With [`Part::Places`]: what the list of places has to say of the structure at `address`, which the list being recorded has just built (`top`: one of
    /// instances) or made smaller, and where the card writes that ([`note`]). `None`: the processor has written it.
    ///
    /// The processor writes there as soon as something is recorded, and lists from before may still be on their way: they then take a structure for built
    /// that is not yet, and the builder and the rays go through whatever lies there. Our classic engine gives each list a table of its own. Here there is
    /// one table for all, and with this each list finds in it what those before it have built, and no more.
    pub(super) fn noted(&self, address: u64, top: bool) -> Option<(u64, u32)> {
        let entry = address.wrapping_sub(self.structures.va) / ALIGN;
        if !self.by_card || entry >= self.places.bytes / 4 {
            return None;
        }
        let taken = self.taken();
        let t = taken.get(&(entry * ALIGN)).filter(|t| t.built.is_some())?;
        let word = if top { NOWHERE } else { t.beside.map_or(UNKEPT, |(place, _)| place as u32) };
        Some((self.places.va + 4 * entry, word))
    }

    /// What a program gets that asks for a structure in a table nobody set. (On a Radeon it can stop the card for good to begin a ray in what lies at
    /// address nought. Others take that for a structure with nothing in it, and get it as before.)
    pub(super) fn of_no_table(&self) -> u64 {
        if self.radeon.is_some() { self.nothing } else { 0 }
    }

    /// Whether a pass that names a structure with memory of its own waits for the first build of that, which is to say that it is left out until then. While a world
    /// loads the engine has rays begin in some it has not had built yet. Radeons are reported to stop for good there, in the structure with nothing in it that stands
    /// for them. It is a matter of a few passes: 3 in each of four runs of up to 20 minutes on another card. (Not where nothing is ever built: with the
    /// rays off all of them would be missing for good.)
    pub(super) fn waits_for_the_first_build(&self) -> bool {
        self.on && self.radeon.is_some() && unbuilt_is_left_out()
    }

    /// For the report of a lost card: which heap of ours Windows means by `object`.
    pub(super) fn heap_there(&self, object: usize) -> Option<String> {
        let all = [(&self.structures, careful::STRUCTURES), (&self.pool, careful::BESIDE)];
        all.into_iter().find_map(|(field, what)| Some(format!("a heap for {what}, tile {}", field.heap_there(object)?)))
    }

    /// For a structure of instances: where in the pool it is said where each one's triangles are.
    pub(super) fn beside(&self, address: u64) -> Option<u64> {
        self.taken().get(&address.wrapping_sub(self.structures.va))?.beside.map(|(place, _)| place)
    }

    /// A buffer the lists recorded so far still use.
    pub(super) fn no_longer(&self, buffer: ID3D12Resource) {
        self.old.lock().unwrap_or_else(|e| e.into_inner()).push((self.frame.load(Relaxed), buffer));
    }

    /// How full the engine's own lists for rays were in a frame ([`Counts`]).
    pub(super) fn full(&self, materials: u64, files: [u64; 2], bytes: [u64; 2]) {
        let c = &self.counts;
        c.materials.fetch_max(materials, Relaxed);
        c.files_new.fetch_max(files[0], Relaxed);
        c.files_full.fetch_add(u64::from(files[0] != 0 && files[0] >= files[1]), Relaxed);
        c.counted.fetch_max(bytes[0], Relaxed);
        c.allowed.store(bytes[1], Relaxed);
    }

    pub(super) fn frame(&self) {
        let now = self.frame.fetch_add(1, Relaxed) + 1;
        // (Before the memory is anybody's again. Where something was built since, the entry is that one's.)
        {
            let taken = self.taken();
            self.fading().retain(|&(since, at, _)| {
                let stays = since + super::field::FRAMES > now;
                if !stays && taken.get(&at).is_none_or(|t| t.built.is_none()) {
                    self.place_is(at, NOWHERE);
                }
                stays
            });
        }
        self.structures.frame(now);
        self.pool.frame(now);
        self.old.lock().unwrap_or_else(|e| e.into_inner()).retain(|(since, _)| since + super::field::FRAMES > now);
    }

    /// The buffers programs look a hit's triangle up in, for files: what their names end in, and the bytes that are used.
    pub(super) fn all(&self) -> [(&'static str, &ID3D12Resource, u64); 2] {
        [("-corners.bin", self.pool.resource(), self.pool.end()), ("-places.bin", &self.places.resource, self.places.bytes)]
    }

    /// Every structure in a line: its address, how much memory it has, what it was built as, and what is kept beside it.
    pub(super) fn text(&self) -> String {
        let mut lines: Vec<(u64, Taken)> = self.taken().iter().map(|(&at, &t)| (at, t)).collect();
        lines.sort_unstable_by_key(|(at, _)| *at);
        let mut text = format!("from {:#x}\n", self.structures.va);
        for (at, t) in lines {
            let built = t.built.map_or("not built".into(), |b| format!("flags {:#x}{}", b.flags, if b.small { " made smaller" } else { "" }));
            let beside = t.beside.map_or("nothing beside".into(), |(place, bytes)| format!("beside {place:#x}+{bytes:#x}"));
            text.push_str(&format!("{:#x} {:#x} {built} {beside}\n", self.structures.va + at, t.len));
        }
        text
    }

    /// The counters in one line.
    pub(crate) fn line(&self) -> String {
        let c = &self.counts;
        let n = |v: &AtomicU64| v.load(Relaxed);
        let (mut alive, mut pieces, mut built) = (0u64, 0u64, 0u64);
        for t in self.taken().values() {
            alive += 1;
            pieces += if t.dealt { t.len } else { 0 };
            built += u64::from(t.built.is_some());
        }
        let small = if small_bench() {
            format!(" (one build needed {} KiB at the most; {} times the others had to wait for room, {} grew)", n(&c.bench_most) >> 10, n(&c.bench_full), n(&c.bench_grew))
        } else {
            String::new()
        };
        let stretch: u64 = self.dealt.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|s| s.1).sum();
        let ((taken, memory), (kept, pool)) = (self.structures.bytes(), self.pool.bytes());
        format!(
            "structures: {} built ({} of the game's files, {} in place of an update), {} brought up to date, {} of instances ({} instances), {} made smaller; {} buffers unpacked, \
             {} triangles kept; {alive} there ({built} built), {} MiB in pieces of the engine's {} MiB, {} MiB in all with {} MiB of memory, triangles beside them {} of {} MiB; \
             {} sizes asked, {} taken, {} given back, {} without memory; {} times one was named before it was built; at most in a frame since the last line: \
             {} materials (16384 fit), {} new of files; {} frames with as many new ones as may be; {} of the engine's {} MiB counted; \
             the builds work in {} buffers of {} MiB{small}{}",
            n(&c.built),
            n(&c.of_files),
            n(&c.anew),
            n(&c.updated),
            n(&c.of_instances),
            n(&c.instances),
            n(&c.made_small),
            n(&c.unpacked),
            n(&c.triangles),
            pieces >> 20,
            stretch >> 20,
            taken >> 20,
            memory >> 20,
            kept >> 20,
            pool >> 20,
            n(&c.asked),
            n(&c.taken),
            n(&c.given_back),
            n(&c.refused),
            n(&c.early),
            c.materials.swap(0, Relaxed),
            c.files_new.swap(0, Relaxed),
            n(&c.files_full),
            c.counted.swap(0, Relaxed) >> 20,
            n(&c.allowed) >> 20,
            n(&c.benches),
            n(&c.bench_bytes) >> 20,
            if self.normals { "; beside them are normals alone" } else { "" }
        )
    }
}

/// The engine's memory never begins at or above this (`system/memory.rs`).
const ENGINES: u64 = 1 << 40;

/// A range of the processor's addresses with nothing behind it, which Windows gives to nobody else.
struct Numbers(usize);

impl Numbers {
    fn keep(at: u64, bytes: u64) -> Option<Numbers> {
        // SAFETY: a reservation at a place of our choice. It fails where anything lies already.
        let got = unsafe { VirtualAlloc(Some(at as *const _), bytes as usize, MEM_RESERVE, PAGE_NOACCESS) } as usize;
        (got != 0).then_some(Numbers(got))
    }
}

impl Drop for Numbers {
    fn drop(&mut self) {
        // SAFETY: our own reservation, with nothing committed in it.
        let _ = unsafe { VirtualFree(self.0 as *mut _, 0, MEM_RELEASE) };
    }
}

/// The structures' memory, at numbers the engine's own memory does not have.
///
/// The engine keeps both kinds of address in the same places: a structure of one of the game's files is named by where the file lies until there
/// is one of ours ([`Rays::holds`] tells them apart). The card counts its addresses by itself, from low numbers on like Windows does, so without
/// this a file can lie at the number of a structure. It then passes for one that is ours, gets no memory, and is never built.
fn apart(mut make: impl FnMut() -> Result<Field, String>) -> Result<(Field, Option<Numbers>), String> {
    // (Those that did not serve stay until there is one that does: the next would be made at the same place.)
    let mut others = Vec::new();
    loop {
        let field = make()?;
        let numbers = if field.va < ENGINES { Numbers::keep(field.va, SPAN) } else { None };
        let (alone, tries) = (numbers.is_some() || field.va >= ENGINES, others.len());
        if alone || tries == 7 {
            tracing::info!("PC renderer: structures for rays lie at {:#x}, {tries} places were taken{}", field.va, if alone { "" } else { ", and so is this one" });
            return Ok((field, numbers));
        }
        others.push(field);
    }
}

/// Whether the card is one of NVIDIA's. (Its driver may stop for good where a structure that can be made smaller is brought up to date as one.)
fn of_nvidia(device: &ID3D12Device) -> bool {
    // SAFETY: plain queries.
    unsafe {
        let of = |f: IDXGIFactory4| f.EnumAdapterByLuid::<IDXGIAdapter1>(device.GetAdapterLuid())?.GetDesc1();
        CreateDXGIFactory1().and_then(of).is_ok_and(|d| d.VendorId == 0x10DE)
    }
}

/// What a structure takes on a card that builds none: the engine keeps memory for it, and nobody ever fills or reads it.
const NOBODY: u64 = 1024;

/// Builds a structure without instances, and waits for it: its address.
fn empty(device: &ID3D12Device, own: &ID3D12Device5, queue: &ID3D12CommandQueue, structures: &Field, mapper: &Mapper) -> Result<u64, String> {
    let of = inputs(TOP, FAST_TRACE, 0, 0, &[]);
    let [bytes, notes, _] = ask(own, &of);
    let at = structures.va + structures.take(bytes)?;
    let scratch = own_buffer(device, notes)?;
    // SAFETY: a list of our own with one build into memory of ours, run to its end before anything of it goes.
    unsafe {
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(err("an allocator"))?;
        let list: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).map_err(err("a list"))?;
        let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: at,
            Inputs: of,
            SourceAccelerationStructureData: 0,
            ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
        };
        list.BuildRaytracingAccelerationStructure(&desc, None);
        list.Close().map_err(err("the empty structure's list"))?;
        mapper.before(queue)?;
        queue.ExecuteCommandLists(&[Some(list.cast().map_err(err("a list"))?)]);
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(err("a fence"))?;
        queue.Signal(&fence, 1).map_err(err("a signal"))?;
        fence.SetEventOnCompletion(1, Default::default()).map_err(err("a wait"))?;
        device.GetDeviceRemovedReason().map_err(err("the card, after an empty structure"))?;
    }
    Ok(at)
}

#[cfg(test)]
#[path = "rays_tests.rs"]
mod tests;
