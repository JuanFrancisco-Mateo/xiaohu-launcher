//! Structures from the engine's records to what rays hit in them: built, brought up to date, made smaller, traced, and the corners of what was
//! hit looked up.
use super::super::super::rays::{ALLOW_COMPACTION, ALLOW_UPDATE, Inputs, TOP};
use super::super::super::records;
use super::*;

const TRACES: u64 = 0x7ace;
/// A ray for each of eight places along x, two apart. For each: how far away it hit and what (a hundred numbers of instances, geometries and
/// triangles), and the hit triangle's corners as they are kept in the pool.
///
/// With `NORMALS` in front, in the place of the corners: the triangle's normal as it is kept, and the word in front of the structure's others.
const RAYS: &str = "
    RaytracingAccelerationStructure scene : register(t248, space1);
    RWByteAddressBuffer places : register(u248, space1);
    RWByteAddressBuffer pool : register(u254, space1);
    RWByteAddressBuffer o : register(u4, space1);
    [numthreads(8, 1, 1)] void main(uint n : SV_DispatchThreadID) {
        RayDesc ray;
        ray.Origin = float3(2 * n + 0.25, 0.25, -10);
        ray.Direction = float3(0, 0, 1);
        ray.TMin = 0;
        ray.TMax = 1000;
        RayQuery<RAY_FLAG_FORCE_OPAQUE> q;
        q.TraceRayInline(scene, 0, 0xff, ray);
        q.Proceed();
        uint2 hit = 0;
        float3 corner[3] = { float3(0, 0, 0), float3(0, 0, 0), float3(0, 0, 0) };
        uint all = 0;
        uint2 kept = 0;
        if (q.CommittedStatus() == COMMITTED_TRIANGLE_HIT) {
            uint g = q.CommittedGeometryIndex(), t = q.CommittedPrimitiveIndex();
            hit = uint2(asuint(q.CommittedRayT()), q.CommittedInstanceID() * 10000 + g * 100 + t);
            uint at = places.Load(4 * q.CommittedInstanceIndex());
            if (at == 0xffffffff) all = 0xffffffff;
#ifdef NORMALS
            else {
                uint count = pool.Load(at + 4), first = pool.Load(at + 8 + 4 * g);
                all = pool.Load(at + 8 + 4 * count);
                kept = uint2(pool.Load(at + 4 * (count + 3) + 4 * (first + t)), pool.Load(at));
            }
#else
            else {
                uint count = pool.Load(at), first = pool.Load(at + 4 + 4 * g);
                all = pool.Load(at + 4 + 4 * count);
                for (uint c = 0; c < 3; ++c) corner[c] = asfloat(pool.Load3(at + 4 * (count + 2) + 36 * (first + t) + 12 * c));
            }
#endif
        }
        o.Store2(48 * n, hit);
        o.Store(48 * n + 8, all);
        for (uint c = 0; c < 3; ++c) o.Store3(48 * n + 12 + 12 * c, asuint(corner[c]));
#ifdef NORMALS
        o.Store2(48 * n + 12, kept);
#endif
    }";

#[derive(Debug, PartialEq, Clone, Copy)]
struct Hit {
    far: f32,
    what: u32,
    all: u32,
    corners: [[f32; 3]; 3],
}
const MISS: Hit = Hit { far: 0.0, what: 0, all: 0, corners: [[0.0; 3]; 3] };

/// Where the test has its things, behind [`HIGH`].
const INSTANCES: u64 = HIGH + 0x4000;
const SIZES: u64 = RESULTS + 0x4000;

struct Scene {
    d: Desk,
    program: usize,
}

impl Scene {
    fn new() -> Option<Scene> {
        Scene::of(RAYS)
    }

    fn of(rays: &str) -> Option<Scene> {
        Scene::with_gpu(Gpu::get()?, rays)
    }

    fn with_gpu(gpu: Gpu, rays: &str) -> Option<Scene> {
        let code = compiled("cs_6_6", rays)?;
        let data = Data {
            stage: COMPUTE,
            roots: [vec![], vec![248], vec![ROOT_UAV, 248, 254]],
            raw_srvs: vec![[248, u32::from(TABLE_A), 1, 1]],
            ..Data::default()
        };
        let object = Object { programs: vec![(5, TRACES)], parts: vec![] };
        let mut d = Desk::with_gpu(gpu, "rays", &[(TRACES, 3, 0, data.written(), code)], &[object])?;
        let table = d.layout(2, &[(3, 1)], &[], &[]);
        let program = d.m.take(0x130);
        put(program + 0x108, [0xffu8, 0xff, TABLE_A, 0xff]);
        put(program + 0xe8 + 16, table);
        put(program + 0x10e, [CONSTANTS, 1]);
        put(program + 0x112, [ROOT_UAV, 1]);
        put(program + 0x120, 1usize);
        d.set(at::PROGRAM, program);
        let (_, _, _, unordered) = Pipe::Compute.values();
        d.set(unordered, RESULTS);
        Some(Scene { d, program })
    }

    /// A geometry of triangles in the engine's own words.
    fn geometry(&self, formats: [u32; 2], counts: [u32; 2], transform: u64, numbers_at: u64, corners_at: u64, stride: u64) -> [u64; 7] {
        let both = |a: [u32; 2]| u64::from(a[0]) | u64::from(a[1]) << 32;
        [1 << 32, transform, both(formats), both(counts), numbers_at, corners_at, stride]
    }

    /// The engine's record of a structure, and memory for it as the engine takes it.
    fn record(&mut self, flags: u32, geometries: &[[u64; 7]], size_to: usize) -> (usize, u64) {
        let list = self.d.m.take(56 * geometries.len());
        geometries.iter().enumerate().for_each(|(i, g)| put(list + 56 * i, *g));
        self.record_of(Inputs::new(1, flags, geometries.len() as u32, list as u64), size_to)
    }

    fn record_of(&mut self, of: Inputs, size_to: usize) -> (usize, u64) {
        let record = self.d.m.take(0x40);
        put(record + 0x20, size_to);
        put(record + 0x28, of);
        // SAFETY: what was just written.
        let sizes = unsafe { self.d.r.rays.sizes_of(record + 0x28) };
        put(record, sizes);
        (record, self.d.r.rays.take(sizes[0]).expect("memory for a structure"))
    }

    /// A buffer of the engine's that takes a size.
    fn size_object(&mut self, at: u64) -> usize {
        let object = self.d.m.take(0x40);
        put(object + 0x38, at);
        object
    }

    /// Instances (an identity moved along x, its number, its structure) and a structure of them, bound to the program. Where that is.
    fn top(&mut self, instances: &[(f32, u32, u64)]) -> u64 {
        let (record, to) = self.record_of(Inputs::new(TOP, 8, instances.len() as u32, INSTANCES), 0);
        self.top_at(record, to, instances);
        to
    }

    /// The same where there is memory for it already.
    fn top_at(&mut self, record: usize, to: u64, instances: &[(f32, u32, u64)]) {
        for (i, &(x, number, of)) in instances.iter().enumerate() {
            let rows = [1.0, 0.0, 0.0, x, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0].map(f32::to_bits);
            let mut words = rows.to_vec();
            words.extend([number | 0xff << 24, 0, of as u32, (of >> 32) as u32]);
            self.d.write(INSTANCES + 64 * i as u64, &words);
        }
        // SAFETY: records of the test's.
        unsafe { self.d.rec.build(&[record], &[to], &[]) };
        self.show(to);
    }

    /// The view of a structure, bound to the program.
    fn show(&mut self, at: u64) {
        let mut desc = [0u32; 10];
        (desc[1], desc[4], desc[5]) = (11, at as u32, (at >> 32) as u32);
        let words = records::of_object(false, Name::default(), Some(&desc), records::NOWHERE).expect("a view of a structure");
        assert_eq!(records::structure_of(&words), Some(at));
        let record = self.d.m.of(words);
        self.d.bind(0, 3, record);
        self.d.raise(engine::DISPATCH_MASK);
    }

    fn hits(&mut self) -> Vec<Hit> {
        // SAFETY: the context is as the engine leaves it before a dispatch, and this is its thread.
        unsafe { self.d.rec.dispatch([1, 1, 1], None) };
        let float = |w: &u32| f32::from_bits(*w);
        let hit = |w: &[u32]| Hit { far: float(&w[0]), what: w[1], all: w[2], corners: std::array::from_fn(|c| std::array::from_fn(|i| float(&w[3 + 3 * c + i]))) };
        self.d.results(96).chunks(12).map(hit).collect()
    }
}

/// A triangle over the first ray's place, `x` to the right, `z` away, with its corners in this order.
fn corners(x: f32, z: f32) -> [[f32; 3]; 3] {
    [[x, 0.0, z], [x + 1.0, 0.0, z], [x, 1.0, z]]
}
fn hit(what: u32, z: f32, all: u32, x: f32) -> Hit {
    Hit { far: z + 10.0, what, all, corners: corners(x, z) }
}

#[test]
fn rays_hit_what_the_engine_described() {
    rays_hit_what_was_described();
}

/// The same with the care AMD's driver wants, which changes nothing of what is hit.
#[test]
fn rays_hit_what_the_engine_described_on_a_card_of_amds() {
    use super::super::super::card::{Radeon, TEST_RADEON};
    TEST_RADEON.set(Some(Radeon::Rdna2));
    rays_hit_what_was_described();
}

/// The same where no more waits than has to, on each kind of card; and the debug layer has nothing to say of it.
#[test]
fn rays_hit_what_the_engine_described_with_fewer_waits() {
    use super::super::super::card::{Radeon, TEST_RADEON};
    use super::super::super::rays::TEST_WAITS;
    for (radeon, waits) in [(None, "1"), (None, "2"), (Some(Radeon::Rdna2), "1"), (Some(Radeon::Rdna2), "2"), (Some(Radeon::Later), "2")] {
        TEST_RADEON.set(radeon);
        TEST_WAITS.set(Some(waits));
        rays_hit_what_was_described();
    }
    TEST_WAITS.set(None);
    TEST_RADEON.set(None);
}

fn rays_hit_what_was_described() {
    let Some(mut s) = Scene::new() else { return };
    // Nothing is shown, and then something nobody built: rays hit nothing.
    assert_eq!(s.hits(), [MISS; 8]);
    let unbuilt = s.d.r.rays.take(4096).expect("memory for a structure");
    s.show(unbuilt);
    assert_eq!((s.hits(), s.d.r.rays.counts.early.load(Relaxed)), (vec![MISS; 8], 1));
    s.d.quiet();
    let floats = |c: &[[f32; 3]]| c.iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>();

    // Plain: two triangles in one geometry, and one in another, moved by a transform of the record's (3 to the right and 1 away).
    let (plain, numbers) = (HIGH + 0x100, HIGH + 0x400);
    s.d.write(plain, &floats(&[corners(0.0, 5.0), corners(2.0, 6.0)].concat()));
    s.d.write(numbers, &[1 << 16, 2 | 3 << 16, 4 | 5 << 16]);
    let moved = s.d.m.of([1.0f32, 0.0, 0.0, 4.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0]);
    let first = s.geometry([57, 6], [6, 6], 0, numbers, plain, 12);
    let second = s.geometry([0, 6], [0, 3], moved as u64, 0, plain, 12);
    let flags = ALLOW_UPDATE | ALLOW_COMPACTION | 4;
    let size = s.size_object(SIZES);
    s.d.write(SIZES, &[77, 77]);
    let (a, a_at) = s.record(flags, &[first, second], size);
    // The console's: small corners behind their head (z, y, x in steps), triangles packed in two blocks.
    let small = HIGH + 0x800;
    let head = [1.0f32.to_bits(), 0, (-1f32).to_bits(), 0, 0.5f32.to_bits(), 0.25f32.to_bits(), 1f32.to_bits(), 0];
    let one = |[x, y, z]: [f32; 3]| {
        let n = [((z - 1.0) / 0.5) as u32, (y / 0.25) as u32, (x + 1.0) as u32];
        [n[0] << 8 | n[1] & 0xff, n[2] << 16 | n[1] >> 8]
    };
    s.d.write(small, &head);
    let own: Vec<u32> = [corners(0.0, 3.0), corners(1.0, 4.0)].concat().into_iter().flat_map(one).collect();
    s.d.write(small + 32, &own);
    let packed = HIGH + 0xc04;
    // Two blocks: the numbers of the first begin at 1, those of the second at 4. Triangle 0 from the second, 1 from the first.
    let blocks = [2, 2, 9, 0, 1, 0, 0, 0, 4, 0, 0, 1 << 21 | 1 << 7 | 2 << 14, 1 << 7 | 2 << 14];
    s.d.write(packed, &blocks);
    s.d.write(packed + 52, &[7, 1 | 2 << 16, 3 | 4 << 16, 5]);
    let own = s.geometry([53, 16], [6, 6], 0, packed, small + 32, 8);
    let (b, b_at) = s.record(4, &[own], 0);
    // SAFETY: records of the test's.
    unsafe { s.d.rec.build(&[a, b], &[a_at, b_at], &[0, 0]) };
    s.top(&[(0.0, 1, a_at), (8.0, 2, b_at), (12.0, 3, 0)]);
    let want = [
        hit(10000, 5.0, 3, 0.0),
        hit(10001, 6.0, 3, 2.0),
        // (What is kept is where it lies in its structure: moved by the geometry's transform, not by the instance's.)
        hit(10100, 6.0, 3, 4.0),
        MISS,
        Hit { corners: corners(0.0, 3.0), ..hit(20001, 3.0, 2, 0.0) },
        MISS,
        MISS,
        MISS,
    ];
    // Numbers of the packed ones: block 0 from 1 on: 1, 2, 3 (of 0-based corners 1, 2, 3); block 1 from 4 on.
    let got = s.hits();
    assert_eq!(got[..4], want[..4]);
    assert!(got[4].what / 10000 == 2 && got[4].all == 2, "{:?}", got[4]);
    assert_eq!(got[5..], want[5..]);
    // SAFETY: a program of the test's.
    assert_eq!(unsafe { get::<usize>(s.program + 0x120) }, 1);

    // Its smaller size is where the engine reads it, for the one that can be.
    let size = s.d.memory(SIZES, 2);
    // SAFETY: the record of the test's.
    let whole = unsafe { get::<u64>(a) };
    assert!(size[1] == 0 && size[0] > 0x40 && u64::from(size[0]) <= whole, "{size:?} of {whole}");

    // Moved corners: brought up to date.
    s.d.write(plain, &floats(&corners(0.0, 7.5)));
    // SAFETY: as above.
    unsafe { s.d.rec.build(&[a], &[a_at], &[1]) };
    s.top(&[(0.0, 1, a_at)]);
    let got = s.hits();
    assert_eq!((got[0], got[1], got[2]), (hit(10000, 7.5, 3, 0.0), want[1], hit(10100, 8.5, 3, 4.0)));

    // Made smaller; the first one goes. It can still be brought up to date.
    let small = s.d.r.rays.take(size[0].into()).unwrap();
    // SAFETY: as above.
    unsafe { s.d.rec.make_small(&[a_at], &[small]) };
    s.top(&[(0.0, 4, small)]);
    let got = s.hits();
    assert_eq!((got[0], got[1]), (hit(40000, 7.5, 3, 0.0), Hit { what: 40001, ..want[1] }));
    assert!(s.d.r.rays.given_back(a_at, ""));
    (0..8).for_each(|_| s.d.r.frame());
    s.d.write(plain, &floats(&corners(0.0, 2.0)));
    // SAFETY: as above.
    unsafe { s.d.rec.build(&[a], &[small], &[1]) };
    let other = s.top(&[(2.0, 5, small)]);
    let got = s.hits();
    assert_eq!((got[0], got[1]), (MISS, hit(50000, 2.0, 3, 0.0)));
    s.d.rec.tell();
    let line = s.d.r.rays.line();
    assert!(line.contains("2 built (0 of the game's files, 0 in place of an update), 2 brought up to date, 4 of instances (6 instances), 1 made smaller; 2 buffers unpacked"), "{line}");

    // Instances the card's builder must not see (it may never come back from them): of a structure that was given back, of memory nothing was
    // built in, of an address that is not ours or in the middle of ours, one that lies nowhere, and one of a structure of instances (where the
    // structure given back was, there may be one of those by now). The good one behind them is hit.
    let unbuilt = s.d.r.rays.take(0x1000).unwrap();
    s.top(&[(0.0, 1, a_at), (0.0, 2, unbuilt), (0.0, 3, HIGH), (0.0, 4, small + 8), (f32::NAN, 5, small), (0.0, 7, other), (2.0, 6, small)]);
    let got = s.hits();
    assert_eq!((got[0], got[1]), (MISS, hit(60000, 2.0, 3, 0.0)));
    s.d.rec.segment();
    s.d.quiet();
}

/// With normals beside them structures are built, brought up to date and made smaller as with corners, and each hit finds its own triangle's.
#[test]
fn a_hit_finds_the_normal_of_its_triangle() {
    use super::super::super::rays::TEST_NORMALS;
    let was = TEST_NORMALS.replace(true);
    let scene = Scene::of(&format!("#define NORMALS\n{RAYS}"));
    TEST_NORMALS.set(was);
    let Some(mut s) = scene else { return };
    let floats = |c: &[[f32; 3]]| c.iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>();
    // Two that look one way and the other in the first geometry. In the second the first of them once more, 4 to the right and 1 away.
    let plain = HIGH + 0x100;
    let mut round = corners(2.0, 6.0);
    round.swap(1, 2);
    s.d.write(plain, &floats(&[corners(0.0, 5.0), round].concat()));
    let moved = s.d.m.of([1.0f32, 0.0, 0.0, 4.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0]);
    let first = s.geometry([0, 6], [0, 6], 0, 0, plain, 12);
    let second = s.geometry([0, 6], [0, 3], moved as u64, 0, plain, 12);
    let size = s.size_object(SIZES);
    let (a, a_at) = s.record(ALLOW_UPDATE | ALLOW_COMPACTION | 4, &[first, second], size);
    // SAFETY: records of the test's.
    unsafe { s.d.rec.build(&[a], &[a_at], &[0]) };
    s.top(&[(0.0, 1, a_at)]);
    // (The word of the normal and the nought in front, by their bits.)
    let seen = |s: &mut Scene| -> Vec<(f32, u32, u32, u32, u32)> {
        s.hits()[..3].iter().map(|h| (h.far, h.what, h.all, h.corners[0][0].to_bits(), h.corners[0][1].to_bits())).collect()
    };
    assert_eq!(seen(&mut s), [(15.0, 10000, 3, 0, 0), (16.0, 10001, 3, 0x7fff_7fff, 0), (16.0, 10100, 3, 0, 0)]);

    // The first one's corners move: it leans now, halfway between -x and z.
    s.d.write(plain, &floats(&[[0.0, 0.0, 5.0], [1.0, 0.0, 6.0], [0.0, 1.0, 5.0]]));
    // SAFETY: as above.
    unsafe { s.d.rec.build(&[a], &[a_at], &[1]) };
    s.top(&[(0.0, 1, a_at)]);
    let leans = |word: u32| ((word as i16) + 16384).abs() <= 1 && (word >> 16) as i16 == 0;
    let got = seen(&mut s);
    assert!(got[0].2 == 3 && leans(got[0].3) && leans(got[2].3) && got[1].3 == 0x7fff_7fff, "{got:x?}");

    // Made smaller, it keeps them.
    let size = s.d.memory(SIZES, 2);
    let small = s.d.r.rays.take(size[0].into()).unwrap();
    // SAFETY: as above.
    unsafe { s.d.rec.make_small(&[a_at], &[small]) };
    s.top(&[(0.0, 4, small)]);
    let got = seen(&mut s);
    assert!(got[0].1 == 40000 && leans(got[0].3) && got[1].3 == 0x7fff_7fff, "{got:x?}");
    let line = s.d.r.rays.line();
    assert!(line.ends_with("; beside them are normals alone"), "{line}");
    s.d.rec.segment();
    s.d.quiet();
}

/// An updatable bottom-level structure with packed triangles reuses its unpacked index buffer and
/// cached update scratch across `PERFORM_UPDATE` refits (including after compaction), while a full
/// rebuild or unsubmitted list re-unpacks cleanly (`XIAOHU_NATIVE_BLAS_REFIT_CACHE=1`).
#[test]
fn dynamic_packed_blas_reuses_unpacked_indices_and_update_scratch() {
    use super::super::super::rays::TEST_REFIT_CACHE;
    let was = TEST_REFIT_CACHE.replace(true);
    let scene = Scene::new();
    TEST_REFIT_CACHE.set(was);
    let Some(mut s) = scene else { return };
    let floats = |c: &[[f32; 3]]| c.iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>();
    let verts = HIGH + 0x100;
    s.d.write(verts, &floats(&[corners(0.0, 5.0), corners(2.0, 6.0)].concat()));
    let packed = HIGH + 0x504;
    let blocks = [2, 2, 0, 0, 0, 0, 0, 0, 3, 0, 0, 1 << 7 | 2 << 14, 1 << 21 | 1 << 7 | 2 << 14];
    s.d.write(packed, &blocks);
    s.d.write(packed + 52, &[1 << 16, 2 | 3 << 16, 4 | 5 << 16]);
    let geom = s.geometry([53, 6], [6, 6], 0, packed, verts, 12);
    let size = s.size_object(SIZES);
    s.d.write(SIZES, &[0, 0]);
    let (rec, at) = s.record(ALLOW_UPDATE | ALLOW_COMPACTION | 4, &[geom], size);

    // SAFETY: record of the test's.
    unsafe { s.d.rec.build(&[rec], &[at], &[0]) };
    let unpacked_after_build = s.d.r.rays.counts.unpacked.load(Relaxed);
    let asked_after_build = s.d.r.rays.counts.asked.load(Relaxed);
    assert_eq!(unpacked_after_build, 1);

    s.top(&[(0.0, 1, at)]);
    let got = s.hits();
    assert_eq!((got[0], got[1]), (hit(10000, 5.0, 2, 0.0), hit(10001, 6.0, 2, 2.0)));

    s.d.write(verts, &floats(&[corners(0.0, 7.5), corners(2.0, 8.5)].concat()));
    let asked_before_refit = s.d.r.rays.counts.asked.load(Relaxed);
    // SAFETY: record of the test's.
    unsafe { s.d.rec.build(&[rec], &[at], &[1]) };
    assert_eq!(s.d.r.rays.counts.unpacked.load(Relaxed), unpacked_after_build);
    assert_eq!(s.d.r.rays.counts.asked.load(Relaxed), asked_before_refit);

    s.top(&[(0.0, 2, at)]);
    let got = s.hits();
    assert_eq!((got[0], got[1]), (hit(20000, 7.5, 2, 0.0), hit(20001, 8.5, 2, 2.0)));

    let unpacked_before_rebuild = s.d.r.rays.counts.unpacked.load(Relaxed);
    let asked_before_rebuild = s.d.r.rays.counts.asked.load(Relaxed);
    // SAFETY: record of the test's.
    unsafe { s.d.rec.build(&[rec], &[at], &[0]) };
    let unpacked_after_rebuild = s.d.r.rays.counts.unpacked.load(Relaxed);
    assert_eq!(unpacked_after_rebuild, unpacked_before_rebuild + 1);
    assert_eq!(s.d.r.rays.counts.asked.load(Relaxed), asked_before_rebuild + 1);
    s.d.rec.segment();

    let compact_size = s.d.memory(SIZES, 2)[0];
    assert!(compact_size > 0x40);
    let small = s.d.r.rays.take(compact_size.into()).unwrap();
    // SAFETY: addresses of the test's.
    unsafe { s.d.rec.make_small(&[at], &[small]) };
    assert!(s.d.r.rays.given_back(at, ""));
    (0..8).for_each(|_| s.d.r.frame());

    s.d.write(verts, &floats(&[corners(0.0, 3.0), corners(2.0, 4.0)].concat()));
    let asked_before_compact_refit = s.d.r.rays.counts.asked.load(Relaxed);
    // SAFETY: record of the test's.
    unsafe { s.d.rec.build(&[rec], &[small], &[1]) };
    assert_eq!(s.d.r.rays.counts.unpacked.load(Relaxed), unpacked_after_rebuild);
    assert_eq!(s.d.r.rays.counts.asked.load(Relaxed), asked_before_compact_refit);

    s.top(&[(0.0, 3, small)]);
    let got = s.hits();
    assert_eq!((got[0], got[1]), (hit(30000, 3.0, 2, 0.0), hit(30001, 4.0, 2, 2.0)));
    assert!(s.d.r.rays.counts.asked.load(Relaxed) > asked_after_build);

    // Wasted (unsubmitted) rebuild list must not poison a subsequent refit.
    let (rec2, at2) = s.record(ALLOW_UPDATE | 4, &[geom], 0);
    // SAFETY: record of the test's.
    unsafe { s.d.rec.build(&[rec2], &[at2], &[0]) };
    s.d.rec.segment();
    let unpacked_before_wasted = s.d.r.rays.counts.unpacked.load(Relaxed);
    // SAFETY: record of the test's.
    unsafe { s.d.rec.build(&[rec2], &[at2], &[0]) };
    assert_eq!(s.d.r.rays.counts.unpacked.load(Relaxed), unpacked_before_wasted + 1);
    if let Some(open) = s.d.rec.open.take() {
        // SAFETY: test-owned list closed before wasting.
        let _ = unsafe { open.list.Close() };
        s.d.r.lists.waste(open);
    }
    s.d.rec.worked = false;
    s.d.write(verts, &floats(&[corners(0.0, 9.0), corners(2.0, 10.0)].concat()));
    // SAFETY: record of the test's.
    unsafe { s.d.rec.build(&[rec2], &[at2], &[1]) };
    assert_eq!(s.d.r.rays.counts.unpacked.load(Relaxed), unpacked_before_wasted + 2);
    s.top(&[(0.0, 4, at2)]);
    let got = s.hits();
    assert_eq!((got[0], got[1]), (hit(40000, 9.0, 2, 0.0), hit(40001, 10.0, 2, 2.0)));

    s.d.rec.segment();
    s.d.quiet();
}

/// With `XIAOHU_NATIVE_RT_SMALL_FILES` unset (default OFF), structures of files lie where their address says, at their full size.
#[test]
fn structures_of_files_stay_as_they_are_built_by_default() {
    let Some(mut s) = Scene::new() else { return };
    let plain = HIGH + 0x1000;
    let many: Vec<u32> = (0..64).flat_map(|i| corners(0.0, 5.0 + i as f32)).flatten().map(f32::to_bits).collect();
    s.d.write(plain, &many);
    let own = s.geometry([0, 6], [0, 192], 0, 0, plain, 12);
    let (record, unused) = s.record(4, &[own], 0);
    s.d.r.rays.given_back(unused, "");
    // SAFETY: a record of the test's.
    let at = unsafe { s.d.r.rays.take_of_file(record + 0x28) }.expect("memory for a structure");
    // SAFETY: as above.
    unsafe { s.d.rec.unpack(&[at], &[record]) };
    let before = s.d.r.rays.lies(at).expect("a structure");
    for n in 0..24 {
        let top = s.top(&[(0.0, 1, at)]);
        assert_eq!(s.hits()[0], hit(10000, 5.0, 64, 0.0), "frame {n}");
        assert!(s.d.r.rays.given_back(top, ""));
        s.d.r.frame();
    }
    assert_eq!((before.0, s.d.r.rays.lies(at).unwrap()), (at, before));
    assert!(s.d.r.rays.at(at).unwrap().1.unwrap().flags & ALLOW_COMPACTION == 0);
    s.d.rec.segment();
    assert!(s.d.r.rays.given_back(at, ""));
    s.d.quiet();
}

// ---- Structures of files that go small (`XIAOHU_NATIVE_RT_SMALL_FILES=1`) -------------------------------------------------------------------
// (They need a card: on the software device of Windows nothing gets smaller. Whose they are: CREDITS.md.)

impl Scene {
    /// (All that is done with it is watched.)
    fn of_small_files() -> Option<Scene> {
        use super::super::super::rays::TEST_WATCH;
        let was = TEST_WATCH.replace(true);
        let s = Scene::new();
        TEST_WATCH.set(was);
        let s = s?;
        s.d.r.rays.files_small.store(true, Relaxed);
        Some(s)
    }

    /// Nothing the watch has to say of the memory of structures.
    fn is_well(&self) {
        assert_eq!(self.d.r.rays.watch.as_ref().map(|watch| watch.found()), Some(0), "{}", self.d.r.rays.line());
    }

    /// A structure of one of the game's files with 64 triangles, one behind the other from `z` on: its address, and the record it is unpacked from.
    fn of_file(&mut self, z: f32) -> (u64, usize) {
        let plain = HIGH + 0x1000;
        let many: Vec<u32> = (0..64).flat_map(|i| corners(0.0, z + i as f32)).flatten().map(f32::to_bits).collect();
        self.d.write(plain, &many);
        let own = self.geometry([0, 6], [0, 192], 0, 0, plain, 12);
        let (record, unused) = self.record(4, &[own], 0);
        self.d.r.rays.given_back(unused, "");
        // SAFETY: a record of the test's.
        let at = unsafe { self.d.r.rays.take_of_file(record + 0x28) }.expect("memory for a structure");
        self.unpack(at, record);
        (at, record)
    }

    /// The same, built by a list that ran. (It reads the corners when its list runs.)
    fn file(&mut self, z: f32) -> u64 {
        let (at, _) = self.of_file(z);
        self.d.rec.end();
        at
    }

    fn unpack(&mut self, at: u64, record: usize) {
        // SAFETY: a record of the test's.
        unsafe { self.d.rec.unpack(&[at], &[record]) };
    }

    /// What was recorded since the last list went is never run: the engine's list began anew.
    fn waste(&mut self) {
        let open = self.d.rec.open.take().expect("a list");
        // SAFETY: a list of the test's.
        unsafe { open.list.Close() }.unwrap();
        self.d.r.lists.waste(open);
        self.d.rec.tracker.forget();
        self.d.rec.worked = false;
    }

    /// Where a structure lies, and its bytes there.
    fn lies(&self, at: u64) -> (u64, u64) {
        self.d.r.rays.lies(at).expect("a structure")
    }

    /// Nothing of all that is left behind.
    fn all_back(&mut self, all: &[u64], quiet: (u64, u64, usize)) {
        self.d.rec.segment();
        all.iter().for_each(|&at| assert!(self.d.r.rays.given_back(at, "")));
        (0..24).for_each(|_| self.d.r.frame());
        assert_eq!(self.d.r.rays.used(), quiet);
        self.is_well();
        self.d.quiet();
    }

    /// A structure of instances of two files, which have moved since, and what rays hit in it. (The engine has it built once.)
    fn top_from_before(&mut self) -> (Vec<u64>, u64, [Hit; 2]) {
        let mut all = vec![self.file(5.0), self.file(5.0)];
        let before = self.lies(all[0]);
        let top = self.top(&[(0.0, 1, all[0]), (2.0, 2, all[1])]);
        let want = [hit(10000, 5.0, 64, 0.0), hit(20000, 5.0, 64, 0.0)];
        for n in 0..40 {
            assert_eq!(self.hits()[..2], want, "frame {n}");
            all.push(self.file(30.0));
            self.d.r.frame();
        }
        assert_ne!(self.lies(all[0]), before, "it moved long ago");
        (all, top, want)
    }
}

/// Built at their full size, and copied from there to where they stay. The engine has one address for each all the time, and rays hit them at any moment of it.
#[test]
fn structures_of_files_end_up_as_small_as_they_get() {
    files_end_up_small();
}

/// (For who asks for it there.)
#[test]
fn structures_of_files_end_up_as_small_as_they_get_on_a_card_of_amds() {
    use super::super::super::card::{Radeon, TEST_RADEON};
    let was = TEST_RADEON.replace(Some(Radeon::Rdna2));
    files_end_up_small();
    TEST_RADEON.set(was);
}

fn files_end_up_small() {
    let Some(mut s) = Scene::of_small_files() else { return };
    let plain = HIGH + 0x1000;
    let many: Vec<u32> = (0..64).flat_map(|i| corners(0.0, 5.0 + i as f32)).flatten().map(f32::to_bits).collect();
    s.d.write(plain, &many);
    let own = s.geometry([0, 6], [0, 192], 0, 0, plain, 12);
    let file = |s: &mut Scene, flags: u32| {
        let (record, unused) = s.record(flags, &[own], 0);
        s.d.r.rays.given_back(unused, "");
        // SAFETY: a record of the test's.
        let at = unsafe { s.d.r.rays.take_of_file(record + 0x28) }.expect("memory for a structure");
        s.unpack(at, record);
        at
    };
    // What rays hit in a structure of these instances, which goes at once.
    let shot = |s: &mut Scene, instances: &[(f32, u32, u64)]| {
        let top = s.top(instances);
        let hits = s.hits();
        assert!(s.d.r.rays.given_back(top, ""));
        hits
    };
    let quiet = s.d.r.rays.used();
    let all: Vec<u64> = (0..6).map(|_| file(&mut s, 4)).collect();
    let moving = file(&mut s, 4 | ALLOW_UPDATE);
    let shown: Vec<_> = all.iter().chain([&moving]).enumerate().map(|(i, &at)| (2.0 * i as f32, i as u32 + 1, at)).collect();
    let want: Vec<_> = (1..=7).map(|n| hit(10000 * n, 5.0, 64, 0.0)).collect();
    let (whole, before) = (s.lies(moving).1, s.lies(all[0]));
    // From frame to frame: they are where they were, on the way, and where they stay.
    let mut stages = Vec::new();
    for _ in 0..24 {
        assert_eq!(shot(&mut s, &shown)[..7], want);
        stages.push(s.lies(all[0]));
        s.d.r.frame();
    }
    stages.dedup();
    let after = stages[stages.len() - 1];
    assert!(stages.len() == 2 && stages[0] == before && after.0 != before.0 && after.1 > 256 && after.1 < before.1, "{stages:x?}");
    // One behind the other, and what they took first is free.
    let mut places: Vec<_> = all.iter().map(|&at| s.lies(at)).collect();
    places.sort_unstable();
    assert!(places.windows(2).all(|w| w[0].0 + w[0].1.next_multiple_of(256) == w[1].0), "{places:x?}");
    assert_eq!(s.lies(moving), (moving, whole), "one that is brought up to date stays as it is");
    assert!(all.iter().all(|&at| s.d.r.rays.at(at).unwrap().1.unwrap().small));
    // Given back at every moment of that: nothing is left behind, and another under the same address is itself.
    for wait in 0..24 {
        let at = file(&mut s, 4);
        for _ in 0..wait {
            assert_eq!(shot(&mut s, &[(0.0, 9, at)])[0], hit(90000, 5.0, 64, 0.0), "{wait}");
            s.d.r.frame();
        }
        assert!(s.d.r.rays.given_back(at, "") && s.d.r.rays.lies(at).is_none());
    }
    assert_eq!(shot(&mut s, &shown)[..7], want);
    let all: Vec<u64> = all.into_iter().chain([moving]).collect();
    s.all_back(&all, quiet);
}

/// The engine leaves off building one, but its programs go on reading it for a thousand frames: a game in play did so.
#[test]
fn a_structure_of_instances_that_is_read_keeps_the_places_it_names() {
    let Some(mut s) = Scene::of_small_files() else { return };
    let quiet = s.d.r.rays.used();
    let (mut all, top, want) = s.top_from_before();
    for n in 0..1000 {
        if n % 10 == 0 {
            assert_eq!(s.hits()[..2], want, "frame {n}");
        }
        if n % 100 == 0 {
            all.push(s.file(30.0));
        }
        s.d.r.frame();
    }
    all.push(top);
    s.all_back(&all, quiet);
}

/// The watch sees what it is for: a place that goes to others while a structure of instances still names it.
#[test]
fn a_place_that_goes_too_early_is_seen_by_the_watch() {
    let Some(mut s) = Scene::of_small_files() else { return };
    let (_, _, want) = s.top_from_before();
    s.is_well();
    // (As if the first place of each had gone to others. It is there in truth, so the rays may go there.)
    let old = s.d.r.rays.old_places();
    assert!(!old.is_empty());
    let watch = s.d.r.rays.watch.as_ref().unwrap();
    old.into_iter().for_each(|at| watch.leaves(at));
    s.d.rec.end();
    assert_eq!(s.hits()[..2], want);
    assert_eq!(s.d.r.rays.watch.as_ref().unwrap().found(), 1, "{}", s.d.r.rays.line());
    s.d.quiet();
}

/// The player stops at the map: nothing is built, nothing moves, and nobody reads it for longer than one is said to be in use.
#[test]
fn a_structure_of_instances_is_there_at_once_after_a_long_pause() {
    let Some(mut s) = Scene::of_small_files() else { return };
    let (_, _, want) = s.top_from_before();
    (0..2000).for_each(|_| s.d.r.frame());
    for n in 0..200 {
        assert_eq!(s.hits()[..2], want, "frame {n} after it");
        s.file(30.0);
        s.d.r.frame();
    }
    s.d.quiet();
}

/// A town goes by while the engine's programs read one it no longer builds.
#[test]
fn a_structure_of_instances_that_is_read_for_long_is_built_again_by_us() {
    let Some(mut s) = Scene::of_small_files() else { return };
    let quiet = s.d.r.rays.used();
    let (mut all, top, want) = s.top_from_before();
    for n in 0..1000 {
        if n % 4 == 0 {
            all.push(s.file(30.0));
        }
        assert_eq!(s.hits()[..2], want, "frame {n}");
        s.d.r.frame();
    }
    s.d.quiet();
    // The engine has it built again, at any moment of ours: its own is shown at once.
    for n in 0..90 {
        all.push(s.file(30.0));
        if n >= 60 && n % 3 == 0 {
            let x = [0.0, 2.0][n % 2];
            let (record, unused) = s.record_of(Inputs::new(TOP, 8, 1, INSTANCES), 0);
            s.d.r.rays.given_back(unused, "");
            s.top_at(record, top, &[(x, 7, all[0])]);
        }
        if n >= 60 {
            let hits = s.hits();
            assert_eq!(hits[..2], [[hit(70000, 5.0, 64, 0.0), MISS], [MISS, hit(70000, 5.0, 64, 0.0)]][(n - n % 3) % 2], "frame {n}");
        } else {
            assert_eq!(s.hits()[..2], want, "frame {n}");
        }
        s.d.r.frame();
    }
    // It goes while ours may be on its way, and nothing of it stays behind.
    all.push(top);
    s.all_back(&all, quiet);
}

/// One of more instances than we build again, which nobody builds or reads for long, names places that are somebody else's by then: it is shown empty until the
/// engine has it built anew.
#[test]
fn a_large_structure_of_instances_from_long_ago_is_empty_until_it_is_built_anew() {
    let Some(mut s) = Scene::of_small_files() else { return };
    let quiet = s.d.r.rays.used();
    let file = s.file(5.0);
    let before = s.lies(file);
    let mut many = vec![(100.0, 9, file); 65];
    many[0] = (0.0, 1, file);
    let (record, top) = s.record_of(Inputs::new(TOP, 8, 65, INSTANCES), 0);
    s.top_at(record, top, &many);
    let want = hit(10000, 5.0, 64, 0.0);
    assert_eq!(s.hits()[0], want);
    // (Something has to be built for it to move along.)
    let others: Vec<u64> = (0..24)
        .map(|_| {
            s.d.r.frame();
            s.file(30.0)
        })
        .collect();
    assert_ne!(s.lies(file), before, "it has moved");
    assert_eq!(s.hits()[0], want, "and the old place is there");
    (0..700).for_each(|_| s.d.r.frame());
    assert_eq!(s.hits()[0], MISS);
    assert_eq!(std::mem::take(&mut *s.d.r.whys.lock().unwrap()).into_keys().collect::<Vec<_>>(), ["a structure of instances from long ago"]);
    s.top_at(record, top, &many);
    assert_eq!(s.hits()[0], want);
    let all: Vec<u64> = others.into_iter().chain([file, top]).collect();
    s.all_back(&all, quiet);
}

/// No more than so many bytes lie on the card twice: what would be over it waits at its full size, and rays hit it there.
#[test]
fn copies_wait_while_too_much_lies_on_the_card_twice() {
    let Some(mut s) = Scene::of_small_files() else { return };
    let quiet = s.d.r.rays.used();
    s.d.r.rays.twice_at_most(1);
    let all = [s.file(5.0), s.file(5.0)];
    let both = [(0.0, 1, all[0]), (2.0, 2, all[1])];
    let whole = s.lies(all[1]).1;
    let (record, top) = s.record_of(Inputs::new(TOP, 8, 2, INSTANCES), 0);
    let mut alone = 0;
    for n in 0..60 {
        s.top_at(record, top, &both);
        assert_eq!(s.hits()[..2], [hit(10000, 5.0, 64, 0.0), hit(20000, 5.0, 64, 0.0)], "frame {n}");
        alone += u64::from(s.lies(all[0]).1 < whole && s.lies(all[1]).1 == whole);
        s.d.r.frame();
    }
    assert!(alone > 6 && all.iter().all(|&at| s.lies(at).1 < whole), "{alone} frames");
    assert!(s.d.r.rays.old_most() <= whole.next_multiple_of(256), "one old place at a time");
    s.all_back(&[all[0], all[1], top], quiet);
}

/// A list that never runs builds nothing, and tells nobody how small it would be: the engine has the structure built again, and that one counts.
#[test]
fn a_file_unpacked_in_a_list_that_never_ran_is_unpacked_again() {
    let Some(mut s) = Scene::of_small_files() else { return };
    let quiet = s.d.r.rays.used();
    let (at, record) = s.of_file(5.0);
    let before = s.lies(at);
    s.waste();
    s.unpack(at, record);
    s.d.quiet();
    s.d.rec.end();
    let (tops, top) = s.record_of(Inputs::new(TOP, 8, 1, INSTANCES), 0);
    for n in 0..24 {
        s.top_at(tops, top, &[(0.0, 1, at)]);
        assert_eq!(s.hits()[0], hit(10000, 5.0, 64, 0.0), "frame {n}");
        s.d.r.frame();
    }
    assert!(s.lies(at).1 < before.1);
    s.all_back(&[at, top], quiet);
}

/// A copy in a list that never runs is none: the structure stays where it is, and is copied again.
#[test]
fn a_file_moves_only_with_a_list_that_ran() {
    let Some(mut s) = Scene::of_small_files() else { return };
    let quiet = s.d.r.rays.used();
    let at = s.file(5.0);
    let before = s.lies(at);
    let (tops, top) = s.record_of(Inputs::new(TOP, 8, 1, INSTANCES), 0);
    for n in 0..30 {
        s.top_at(tops, top, &[(0.0, 1, at)]);
        s.waste();
        // (Looked at before any ray goes there: in memory nobody wrote the card could be lost.)
        assert_eq!(s.lies(at), before, "frame {n}");
        s.d.r.frame();
    }
    for n in 0..24 {
        s.top_at(tops, top, &[(0.0, 1, at)]);
        assert_eq!(s.hits()[0], hit(10000, 5.0, 64, 0.0), "frame {n}");
        s.d.r.frame();
    }
    assert!(s.lies(at).1 < before.1);
    s.all_back(&[at, top], quiet);
}

/// A structure of instances is as old as the last list that ran and built it: what that one names stays.
#[test]
fn an_old_place_stays_when_the_list_that_would_forget_it_never_ran() {
    let Some(mut s) = Scene::of_small_files() else { return };
    let quiet = s.d.r.rays.used();
    let (at, _) = s.of_file(5.0);
    let before = s.lies(at);
    let one = [(0.0, 1, at)];
    let (old, old_at) = s.record_of(Inputs::new(TOP, 8, 1, INSTANCES), 0);
    s.top_at(old, old_at, &one);
    assert_eq!(s.hits()[0], hit(10000, 5.0, 64, 0.0));
    let (other, other_at) = s.record_of(Inputs::new(TOP, 8, 1, INSTANCES), 0);
    let frames = |s: &mut Scene| {
        for _ in 0..24 {
            s.top_at(other, other_at, &one);
            s.d.rec.end();
            s.d.r.frame();
        }
    };
    frames(&mut s);
    assert!(s.lies(at).1 < before.1, "it has moved");
    let both = s.d.r.rays.used().0;
    s.top_at(old, old_at, &one);
    s.waste();
    frames(&mut s);
    assert_eq!(s.d.r.rays.used().0, both, "the first place is still named");
    s.show(old_at);
    assert_eq!(s.hits()[0], hit(10000, 5.0, 64, 0.0));
    s.top_at(old, old_at, &one);
    assert_eq!(s.hits()[0], hit(10000, 5.0, 64, 0.0));
    frames(&mut s);
    assert_eq!(s.d.r.rays.used().0, both - before.1.next_multiple_of(256));
    s.all_back(&[at, old_at, other_at], quiet);
}

/// Where there is no room for the copy the structure stays as it is and rays hit it there; it moves when there is some.
#[test]
fn a_file_waits_for_room_to_move() {
    let Some(mut s) = Scene::of_small_files() else { return };
    let quiet = s.d.r.rays.used();
    let (at, _) = s.of_file(5.0);
    let before = s.lies(at);
    let (tops, top) = s.record_of(Inputs::new(TOP, 8, 1, INSTANCES), 0);
    let frames = |s: &mut Scene, count: usize| {
        for n in 0..count {
            s.top_at(tops, top, &[(0.0, 1, at)]);
            assert_eq!(s.hits()[0], hit(10000, 5.0, 64, 0.0), "frame {n}");
            s.d.r.frame();
        }
    };
    // (What was given back above is free again, before the file's size is known.)
    s.d.rec.end();
    (0..24).for_each(|_| s.d.r.frame());
    let rest = s.d.r.rays.take_the_rest();
    frames(&mut s, 40);
    assert_eq!(s.lies(at), before);
    s.d.r.rays.leave_the_rest(rest);
    frames(&mut s, 100);
    assert!(s.lies(at).1 < before.1);
    s.all_back(&[at, top], quiet);
}

/// What a file's structure is built for stays what its memory was taken for, however full the card is by the time it is built.
#[test]
fn a_file_is_built_for_what_its_memory_was_taken_for() {
    use super::super::super::rays::TEST_ROOM;
    let Some(mut s) = Scene::of_small_files() else { return };
    let quiet = s.d.r.rays.used();
    let plain = HIGH + 0x1000;
    let many: Vec<u32> = (0..64).flat_map(|i| corners(0.0, 5.0 + i as f32)).flatten().map(f32::to_bits).collect();
    s.d.write(plain, &many);
    let own = s.geometry([0, 6], [0, 192], 0, 0, plain, 12);
    let mut all = Vec::new();
    // (The room as its memory is taken, the room as it is built, and what it is built with.)
    for (n, (taken, built, flags)) in [(u64::MAX, 0, 6), (0, u64::MAX, 0x16), (u64::MAX, u64::MAX, 6)].into_iter().enumerate() {
        let (record, unused) = s.record(0x14, &[own], 0);
        s.d.r.rays.given_back(unused, "");
        TEST_ROOM.set(Some(taken));
        // SAFETY: a record of the test's.
        let at = unsafe { s.d.r.rays.take_of_file(record + 0x28) }.expect("memory for a structure");
        TEST_ROOM.set(Some(built));
        s.unpack(at, record);
        TEST_ROOM.set(None);
        assert_eq!(s.d.r.rays.at(at).unwrap().1.unwrap().flags, flags, "{n}");
        all.push((2.0 * n as f32, n as u32 + 1, at));
    }
    let want: Vec<_> = (1..=3).map(|n| hit(10000 * n, 5.0, 64, 0.0)).collect();
    let (record, top) = s.record_of(Inputs::new(TOP, 8, 3, INSTANCES), 0);
    let before = s.lies(all[0].2);
    for n in 0..24 {
        s.top_at(record, top, &all);
        assert_eq!(s.hits()[..3], want, "frame {n}");
        s.d.r.frame();
    }
    assert!(s.lies(all[0].2).1 < before.1, "and it goes small like any other");
    let all: Vec<u64> = all.into_iter().map(|a| a.2).chain([top]).collect();
    s.all_back(&all, quiet);
}

/// Packed triangle data whose blocks, triangle words, and 16-bit corner numbers cross a 64 KiB tile border,
/// built and traced on Windows' software renderer (WARP) with the D3D12 debug layer and GPU-based validation.
/// Before computing true packed lengths and bounding `end` to what was shown, only tile 0 was copied/shown
/// (`12 + 4 * 4 = 28` bytes fit inside tile 0) and tile 1 stayed unmapped, so the unpacker read zeroes from
/// an unmapped tile and all rays missed.
#[test]
fn packed_triangles_crossing_a_tile_border_are_shown_whole() {
    use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
    let Some(mut s) = Scene::new() else { return };
    let floats = |c: &[[f32; 3]]| c.iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>();

    // Four triangles along x = 0, 2, 4, 6 at z = 5, 6, 7, 8 (12 vertices).
    let verts = HIGH + 0x100;
    let tris = [corners(0.0, 5.0), corners(2.0, 6.0), corners(4.0, 7.0), corners(6.0, 8.0)].concat();
    s.d.write(verts, &floats(&tris));

    // Two 64 KiB tiles of committed CPU memory (streamed memory, not pre-backed in Space).
    let tile = super::super::super::space::GRANULE as usize;
    // SAFETY: plain 2-tile allocation freed before returning.
    let base = unsafe { VirtualAlloc(None, 2 * tile, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as *mut u8;
    assert!(!base.is_null());

    // Place the packed buffer 32 bytes before the tile border:
    // header (12 bytes) + 4 blocks (64 bytes) + 4 triangle words (16 bytes) + 12 u16 indices (24 bytes) = 116 bytes.
    // The naive minimum `12 + 4 * 4 = 28` fits wholly inside tile 0, while blocks 1..3, all triangle words,
    // and all 16-bit vertex numbers lie across the border in tile 1.
    let packed_offset = tile - 32;
    let packed_addr = base as u64 + packed_offset as u64;
    let mut words = Vec::<u32>::new();
    // Header: 4 blocks, 4 described triangles, unused word.
    words.extend([4u32, 4, 0]);
    // 4 block descriptors (16 bytes each): block b starts at vertex list index 3 * b.
    for b in 0..4u32 {
        words.extend([0u32, 3 * b, 0, 0]);
    }
    // 4 triangle words: triangle b uses block b and local indices (0, 1, 2).
    for b in 0..4u32 {
        words.push((b << 21) | (1 << 7) | (2 << 14));
    }
    // 12 u16 vertex numbers (0..12) packed into 6 u32 words.
    for pair in 0..6u32 {
        words.push((2 * pair) | ((2 * pair + 1) << 16));
    }
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    assert_eq!(bytes.len(), 12 + 64 + 16 + 24);
    // SAFETY: `packed_offset + bytes.len() <= 2 * tile`.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), base.add(packed_offset), bytes.len()) };

    // Build BLAS and TLAS, then trace rays.
    let geom = s.geometry([53, 6], [12, 12], 0, packed_addr, verts, 12);
    let (rec, at) = s.record(4, &[geom], 0);
    // SAFETY: test record.
    unsafe { s.d.rec.build(&[rec], &[at], &[0]) };
    s.top(&[(0.0, 1, at)]);
    let got = s.hits();
    let want = [
        hit(10000, 5.0, 4, 0.0),
        hit(10001, 6.0, 4, 2.0),
        hit(10002, 7.0, 4, 4.0),
        hit(10003, 8.0, 4, 6.0),
    ];
    let complaints = s.d.gpu.complaints();
    // SAFETY: release our allocation after GPU work has finished.
    unsafe { let _ = VirtualFree(base.cast(), 0, MEM_RELEASE); };
    assert!(complaints.is_empty(), "D3D12 debug/GBV complaints: {}", complaints.join(" | "));
    assert_eq!(&got[..4], &want, "packed triangles crossing tile border must unpack intact");
    assert_eq!(&got[4..], &[MISS; 4]);
    s.d.rec.segment();
    s.d.quiet();
}

/// Cause 2 end-to-end: with `TEST_HOLD_FREED` and `Watch` enabled, a freed BLAS stays intact and traceable
/// through a living TLAS past `FRAMES`, then releases cleanly with 0 watch findings once the TLAS rebuilds to empty.
#[test]
fn freed_blas_stays_traceable_until_scene_rebuilds_to_empty() {
    use super::super::super::field::FRAMES;
    use super::super::super::rays::{TEST_HOLD_FREED, TEST_WATCH};
    let was_watch = TEST_WATCH.replace(true);
    let was_hold = TEST_HOLD_FREED.replace(Some(true));
    let s = Scene::new();
    TEST_HOLD_FREED.set(was_hold);
    TEST_WATCH.set(was_watch);
    let Some(mut s) = s else { return };
    let quiet = s.d.r.rays.used();

    let plain = HIGH + 0x1000;
    let many: Vec<u32> = (0..8).flat_map(|i| corners(0.0, 5.0 + i as f32)).flatten().map(f32::to_bits).collect();
    s.d.write(plain, &many);
    let own = s.geometry([0, 6], [0, 24], 0, 0, plain, 12);
    let (rec, blas) = s.record(4, &[own], 0);
    // SAFETY: test record.
    unsafe { s.d.rec.build(&[rec], &[blas], &[0]) };
    s.d.rec.end();

    let (top_rec, top) = s.record_of(Inputs::new(TOP, 8, 1, INSTANCES), 0);
    s.top_at(top_rec, top, &[(0.0, 1, blas)]);
    let want = hit(10000, 5.0, 8, 0.0);
    assert_eq!(s.hits()[0], want);

    // Free the BLAS while the TLAS is still alive and never rebuilt.
    assert!(s.d.r.rays.given_back(blas, ""));
    for _ in 0..(2 * FRAMES + 2) {
        s.d.r.frame();
    }
    // Rays traced through the living TLAS still hit the held BLAS with zero watch findings!
    assert_eq!(s.hits()[0], want);
    s.is_well();

    // Rebuild the TLAS to empty (0 instances): rays now miss and the held BLAS is released cleanly.
    let (empty_rec, unused) = s.record_of(Inputs::new(TOP, 8, 0, 0), 0);
    s.d.r.rays.given_back(unused, "");
    // SAFETY: test record.
    unsafe { s.d.rec.build(&[empty_rec], &[top], &[0]) };
    s.d.rec.end();
    assert_eq!(s.hits()[0], MISS);

    s.all_back(&[top], quiet);
}

/// With ray tracing off, `build` and `unpack` must return before dereferencing title record pointers.
#[test]
fn build_and_unpack_ignore_records_when_rays_are_off() {
    if std::env::var_os("XIAOHU_NATIVE_PC_RENDER_RAYS").is_some_and(|v| v == "0") {
        let Some(mut d) = Desk::new("rays-off-build", &[], &[]) else { return };
        assert!(!d.r.rays.on());
        // SAFETY: intentionally invalid record pointer; must never be dereferenced when rays are off.
        unsafe {
            d.rec.build(&[0x1000], &[0], &[0]);
            d.rec.unpack(&[0x1000], &[0x1000]);
        }
        d.quiet();
        return;
    }
    let test = concat!(module_path!(), "::build_and_unpack_ignore_records_when_rays_are_off");
    let test = test.split_once("::").unwrap().1;
    let ran = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env("XIAOHU_NATIVE_PC_RENDER_RAYS", "0")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&ran.stderr));
}
