//! `XIAOHU_EDITOR_POSE_DUMP=<folder>`: writes down what the title and this host do with the
//! skeleton and the loose clothes of a few people of a scene, first while they are live (an
//! animation of the title moves them), then while a recording moves their doubles. Both are taken
//! at the same poses, so that `tools/pose_dump_compare.py` can lay them side by side.
//!
//! Off (the variable is not set) nothing is read, kept or written; every door asks one flag.
//! All reads go through `ReadProcessMemory`: a wrong pointer gives an empty field, never a fault.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::hash::{Hash as _, Hasher as _};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use xiaohu_core::mod_api::BoneQts;

/// At most so many moments for each person, live and again as a double.
const MOMENTS: usize = 40;
/// People written down at once.
const PEOPLE: usize = 2;
/// The first half of the moments of a live person come fast, the rest slowly.
const LIVE_EVERY: [Duration; 2] = [Duration::from_millis(700), Duration::from_millis(2000)];
/// A double is written down when it stands as a live person stood: middle distance of the joints.
const SAME_POSE_M: f32 = 0.010;
/// Joints compared for that. The first joints of the body are the same at every detail level.
const POSE_JOINTS: usize = 240;
/// Script ticks a moment lasts: the drawing may be one picture behind.
const TICKS: u32 = 3;
const MOST_BYTES: usize = 600 << 20;
/// Doubles that never stand as somebody stood are written down all the same, a few times.
const UNPAIRED: usize = 4;
const UNPAIRED_AFTER: Duration = Duration::from_secs(12);
const UNPAIRED_EVERY: Duration = Duration::from_millis(1500);

static ON: AtomicBool = AtomicBool::new(false);
/// The skeletons of the moment that is open: the body's and the pieces' of each person.
static WATCHED: [AtomicUsize; PEOPLE * 2] = [const { AtomicUsize::new(0) }; PEOPLE * 2];
static IMAGE: AtomicUsize = AtomicUsize::new(0);
static STATE: Mutex<Option<State>> = Mutex::new(None);

#[derive(Clone, Copy, Default)]
struct Open {
    double: bool,
    person: u8,
    moment: u16,
    ticks_left: u32,
    skel: usize,
    pieces: usize,
    /// Where the joints stand in the frame of this person, as the composer was given it.
    places: usize,
}

struct Seen {
    puppet: u64,
    taken: usize,
    last: Option<Instant>,
    since: Instant,
    unpaired: usize,
}

struct LiveMoment {
    person: u8,
    moment: u16,
    /// How many joints the person has, clothes and all: the double has as many.
    joints: usize,
    pose: Vec<[f32; 3]>,
    used: bool,
}

struct State {
    folder: PathBuf,
    out: Vec<u8>,
    written: usize,
    blobs: HashMap<(u64, usize), u32>,
    call: u32,
    tick: u32,
    begin: Instant,
    open: [Option<Open>; PEOPLE],
    live: Vec<Seen>,
    doubles: Vec<Seen>,
    moments: Vec<LiveMoment>,
    failed: bool,
}

/// One person of the scene, as the script thread sees them now.
pub struct Person<'a> {
    pub puppet: u64,
    pub ent: usize,
    pub skel: usize,
    pub pieces: usize,
    pub outfit: u32,
    /// The joints a recording gives this person; empty for a live one.
    pub recorded: &'a [BoneQts],
    pub live: bool,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadProcessMemory(
        process: isize,
        from: *const u8,
        to: *mut u8,
        len: usize,
        read: *mut usize,
    ) -> i32;
}

fn lock() -> MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

#[inline]
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Asks the switch, once, when the hooks go in.
pub fn install(image: usize) -> bool {
    let Some(folder) = std::env::var_os("XIAOHU_EDITOR_POSE_DUMP").filter(|f| !f.is_empty()) else {
        return false;
    };
    start(PathBuf::from(folder), image)
}

fn start(folder: PathBuf, image: usize) -> bool {
    if let Err(err) = std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(folder.join("pose.bin"), b""))
    {
        tracing::warn!("scene-pose-dump: the folder cannot be written: {err}");
        return false;
    }
    IMAGE.store(image, Ordering::Release);
    *lock() = Some(State {
        folder,
        out: Vec::new(),
        written: 0,
        blobs: HashMap::new(),
        call: 0,
        tick: 0,
        begin: Instant::now(),
        open: [None; PEOPLE],
        live: Vec::new(),
        doubles: Vec::new(),
        moments: Vec::new(),
        failed: false,
    });
    ON.store(true, Ordering::Release);
    tracing::info!("scene-pose-dump: on");
    true
}

fn plausible(p: usize) -> bool {
    (0x0001_0000..0x0000_8000_0000_0000).contains(&p)
}

/// `len` bytes at `at`, or nothing when any of them cannot be read.
fn bytes(at: usize, len: usize) -> Option<Vec<u8>> {
    if !plausible(at) || len == 0 || len > 1 << 20 {
        return None;
    }
    let mut out = vec![0u8; len];
    let mut read = 0usize;
    // SAFETY: writes into `out` only; the system checks the source and says no to a wrong one.
    // `-1` is this process.
    let good = unsafe { ReadProcessMemory(-1, at as *const u8, out.as_mut_ptr(), len, &mut read) };
    (good != 0 && read == len).then_some(out)
}

fn number<const N: usize>(at: usize) -> Option<[u8; N]> {
    if !plausible(at) {
        return None;
    }
    let mut out = [0u8; N];
    let mut read = 0usize;
    // SAFETY: as in `bytes`.
    let good = unsafe { ReadProcessMemory(-1, at as *const u8, out.as_mut_ptr(), N, &mut read) };
    (good != 0 && read == N).then_some(out)
}
fn u32_at(at: usize) -> usize {
    number(at).map_or(0, |b| u32::from_le_bytes(b) as usize)
}
fn u16_at(at: usize) -> usize {
    number(at).map_or(0, |b| usize::from(u16::from_le_bytes(b)))
}
fn u8_at(at: usize) -> usize {
    number::<1>(at).map_or(0, |b| usize::from(b[0]))
}
fn ptr_at(at: usize) -> usize {
    number(at)
        .map(|b| u64::from_le_bytes(b) as usize)
        .filter(|&p| plausible(p))
        .unwrap_or(0)
}

/// `(joints N, joints of the level M, joints of the body, address of the banks)`.
fn counts(skel: usize) -> Option<(usize, usize, usize, usize)> {
    let data = ptr_at(skel);
    let (n, m) = (u32_at(skel + 0x1D4), u32_at(skel + 0x1D8));
    let body = u32_at(skel + 0x1D0);
    (data != 0 && n > 0 && n <= 2048 && m > 0 && m <= n && body <= n).then_some((n, m, body, data))
}

fn joints_of(skel: usize) -> usize {
    counts(skel).map_or(0, |k| k.0)
}

fn name16(name: &str) -> [u8; 16] {
    let mut out = [0u8; 16];
    let len = name.len().min(16);
    out[..len].copy_from_slice(&name.as_bytes()[..len]);
    out
}

/// What is written for one call of a door, for one person.
struct Call<'a> {
    s: &'a mut State,
    o: Open,
    n: u32,
    stage: &'static str,
}

impl Call<'_> {
    fn put(&mut self, field: &str, at: usize, meta: u64, data: Option<&[u8]>) {
        let s = &mut *self.s;
        if s.failed || s.written + s.out.len() > MOST_BYTES {
            return;
        }
        let (blob, new, len) = match data {
            None => (u32::MAX, false, 0),
            Some(d) => {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                d.hash(&mut h);
                let next = s.blobs.len() as u32;
                let blob = *s.blobs.entry((h.finish(), d.len())).or_insert(next);
                (blob, blob == next, d.len())
            }
        };
        // SAFETY: no preconditions.
        let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        let ns = s.begin.elapsed().as_nanos() as u64;
        let o = &mut s.out;
        o.extend_from_slice(b"S3R1");
        o.extend_from_slice(&self.n.to_le_bytes());
        o.extend_from_slice(&[u8::from(self.o.double), self.o.person]);
        o.extend_from_slice(&self.o.moment.to_le_bytes());
        o.extend_from_slice(&s.tick.to_le_bytes());
        o.extend_from_slice(&thread.to_le_bytes());
        o.extend_from_slice(&ns.to_le_bytes());
        o.extend_from_slice(&name16(self.stage));
        o.extend_from_slice(&name16(field));
        o.extend_from_slice(&(at as u64).to_le_bytes());
        o.extend_from_slice(&meta.to_le_bytes());
        o.extend_from_slice(&(len as u32).to_le_bytes());
        o.extend_from_slice(&blob.to_le_bytes());
        if new && let Some(d) = data {
            o.extend_from_slice(d);
        }
    }

    fn mem(&mut self, field: &str, at: usize, len: usize, meta: u64) {
        let data = bytes(at, len);
        self.put(field, at, meta, data.as_deref());
    }

    /// The banks, the root, both tables of numbers and the marks of joints not worked out yet.
    fn skeleton(&mut self, skel: usize) {
        let Some((n, m, _, data)) = counts(skel) else {
            return;
        };
        self.mem("skel", skel, 0x200, 0);
        let len = (2 * m + 1) * 48 + n * 4 + n.div_ceil(32) * 4;
        self.mem("banks", data, len, ((m as u64) << 32) | n as u64);
    }

    /// The values of a frame; how many there are is told by the highest of the places.
    fn frame(&mut self, field: &str, values: usize, places: usize, joints: usize) {
        if joints == 0 {
            return self.put(field, values, 0, None);
        }
        let Some(p) = bytes(places, joints * 12) else {
            return self.put(field, values, 1, None);
        };
        let most = p
            .chunks_exact(12)
            .flat_map(|j| [[j[0], j[1]], [j[2], j[3]], [j[4], j[5]]])
            .map(u16::from_le_bytes)
            .filter(|v| v & 0x8000 == 0)
            .max();
        self.put("places", places, joints as u64, Some(&p));
        match most {
            Some(most) => self.mem(field, values, usize::from(most) * 4 + 16, 0),
            None => self.put(field, values, 2, None),
        }
    }

    /// A loose piece and all it points at (`0x42a5940`: `+0x9c`/`+0xa0` moving frames of 0x1d0
    /// bytes, `+0xac`/`+0xb0` of 0xd0, `+0xcc`/`+0xd0` of 0x70).
    fn piece(&mut self, piece: usize) {
        self.mem("piece", piece, 0x220, 0);
        for (field, count_at, list_at, each, most) in [
            ("p.moving", 0x9C, 0xA0, 0x1D0, 256),
            ("p.solid", 0xAC, 0xB0, 0xD0, 128),
            ("p.third", 0xCC, 0xD0, 0x70, 256),
        ] {
            let count = u32_at(piece + count_at);
            let at = ptr_at(piece + list_at);
            if count != 0 && at != 0 {
                self.mem(field, at, count.min(most) * each, count as u64);
            }
        }
        for off in (0usize..0x210).step_by(8) {
            if [0xA0, 0xB0, 0xD0].contains(&off) {
                continue;
            }
            let to = ptr_at(piece + off);
            if to != 0 && to % 8 == 0 {
                self.mem("p.points", to, 0x200, off as u64);
            }
        }
    }

    /// All parts of a person, and the list the hair is drawn with (`0x3b0d13..0x3b0e2b`).
    fn parts(&mut self, parts: usize) {
        self.mem("parts", parts, 0x480, 0);
        for k in 0..u32_at(parts + 0x190).min(0x1E) {
            let part = ptr_at(parts + 0xA0 + k * 8);
            if part != 0 {
                self.mem("part", part, 0x180, k as u64);
            }
        }
        let kind = u8_at(IMAGE.load(Ordering::Acquire) + 0x0AB8_3D80);
        let slot = (0..6)
            .map(|k| u8_at(parts + kind * 6 + 0x18 + k))
            .find(|&s| s < 0x1E);
        if let Some(slot) = slot {
            let hair = ptr_at(parts + 0xA0 + slot * 8);
            let count = u32_at(hair + 0xC4);
            let list = ptr_at(hair + 0xC8);
            if hair != 0 && count != 0 && list != 0 {
                self.mem("hair", list, count.min(1024) * 0x54, count as u64);
            }
        }
    }

    /// What does not change while a person wears the same: descriptions, places at rest, the
    /// matrices from the bind pose, parents. The same bytes are kept only once.
    fn described(&mut self, skel: usize) {
        let Some((n, _, body, _)) = counts(skel) else {
            return;
        };
        for list in 0..u32_at(skel + 0x14).min(55) {
            let desc = ptr_at(skel + 0x18 + list * 8);
            let joints = u16_at(desc + 0x6C).min(2048);
            self.mem("desc", desc, 0x80, list as u64);
            self.mem("joints", ptr_at(desc + 0x28), joints * 0x50, list as u64);
        }
        let first = ptr_at(skel + 0x18);
        self.mem("bind.body", ptr_at(first + 0x30), body * 64, 0);
        self.mem("up.body", ptr_at(first + 0x40), body * 2, 0);
        self.mem("bind.worn", ptr_at(skel + 0x1A0), (n - body) * 64, 0);
        self.mem("up.worn", ptr_at(skel + 0x198), (n - body) * 2, 0);
    }
}

/// Runs `what` when `skel` belongs to a person whose moment is open.
fn write(skel: usize, stage: &'static str, what: impl FnOnce(&mut Call<'_>)) {
    if skel == 0 || !WATCHED.iter().any(|w| w.load(Ordering::Relaxed) == skel) {
        return;
    }
    let mut guard = lock();
    let Some(s) = guard.as_mut() else { return };
    let mine = |o: &&Open| o.skel == skel || o.pieces == skel;
    let Some(o) = s.open.iter().flatten().find(mine).copied() else {
        return;
    };
    s.call += 1;
    let n = s.call;
    what(&mut Call { s, o, n, stage });
}

/// Before and after whatever writes a skeleton itself.
#[inline]
pub fn skeleton(skel: usize, stage: &'static str) {
    if on() {
        write(skel, stage, |c| c.skeleton(skel));
    }
}

/// `0x48ab040`, `0x48ab3f0`: the frame and the skeleton made from it.
pub fn composer(job: usize, stage: &'static str) {
    if !on() {
        return;
    }
    let skel = ptr_at(job + 0x30);
    write(skel, stage, |c| {
        let (values, places) = (ptr_at(job + 0x28), ptr_at(job + 0x38));
        for o in c.s.open.iter_mut().flatten().filter(|o| o.skel == skel || o.pieces == skel) {
            o.places = places;
        }
        c.mem("job", job, 0x60, 0);
        c.frame("values", values, places, joints_of(skel));
        c.skeleton(skel);
    });
}

/// `0x4da5740(skeleton, values, places)`.
pub fn from_frame(skel: usize, values: usize, places: usize, stage: &'static str) {
    if on() {
        write(skel, stage, |c| {
            c.frame("values", values, places, joints_of(skel));
            c.skeleton(skel);
        });
    }
}

/// `0x48b0590`: one loose piece on its springs. Its skeleton hangs at `[[job+0x38]+0x98]`.
pub fn loose(job: usize, stage: &'static str) {
    if !on() {
        return;
    }
    let tree = ptr_at(job + 0x38);
    let creature = ptr_at(tree + 0x98);
    let skel = ptr_at(ptr_at(creature + 0x80) + 0x40);
    write(skel, stage, |c| {
        c.mem("job", job, 0x60, 0);
        c.mem("tree", tree, 0x180, 0);
        // `0x5089470`: the tree keeps the places of its frame at `+0x88`; they are not there
        // before the first who asks. The composer's are of the same frame.
        let kept = ptr_at(tree + 0x88);
        let places = if kept != 0 { kept + 0x20 } else { c.o.places };
        c.mem("layout", kept, 0x20, u64::from(kept != 0));
        c.frame("values", ptr_at(job + 0x28), places, joints_of(skel));
        c.mem("frame.is", ptr_at(job + 0x30), 0x40, 0);
        c.mem("job.50", ptr_at(job + 0x50), 0x100, 0);
        c.mem("job.58", ptr_at(job + 0x58), 0x40, 0);
        c.piece(ptr_at(job + 0x40));
        c.skeleton(skel);
    });
}

/// `0x48b1350`: the person's own small programs, what follows the body.
pub fn swing(job: usize, stage: &'static str) {
    if !on() {
        return;
    }
    let skel = ptr_at(ptr_at(job + 0x38) + 0x40);
    write(skel, stage, |c| {
        c.mem("job", job, 0x80, 0);
        let places = ptr_at(ptr_at(job + 0x40)) + 0x20;
        c.frame("values", ptr_at(job + 0x28), places, joints_of(skel));
        c.skeleton(skel);
    });
}

/// `0x6e9390(solver, frame_data, values, ctx, ..)`.
pub fn swing_solver(solver: usize, values: usize, ctx: usize, stage: &'static str) {
    if !on() {
        return;
    }
    let skel = ptr_at(ctx + 8);
    write(skel, stage, |c| {
        c.mem("solver", solver, 0x100, 0);
        c.mem("ctx", ctx, 0x60, 0);
        c.frame("values", values, ptr_at(ctx) + 0x20, joints_of(skel));
        c.skeleton(skel);
    });
}

/// `0x4eecdc0(parts, seconds, ..)`; `skel` is the skeleton of the pieces.
pub fn cloth(parts: usize, skel: usize, seconds: f32, stage: &'static str) {
    if on() {
        write(skel, stage, |c| {
            c.put("seconds", 0, 0, Some(&seconds.to_le_bytes()));
            c.parts(parts);
            c.skeleton(skel);
        });
    }
}

/// `0x534dba0`: the matrices of the pieces, three rows of four numbers for each of `joints`.
pub fn matrices(skel: usize, out: usize, count: usize, joints: usize, stage: &'static str) {
    if on() {
        write(skel, stage, |c| {
            let count = count.min(4096);
            c.mem("numbers", joints, count * 2, count as u64);
            c.mem("matrices", out, count * 48, count as u64);
            c.skeleton(skel);
        });
    }
}

/// `(skel, desc*, u32 mode, u16 joints*, u16 count, bool against_parent, bool one_more)`: makes a
/// second set of such matrices (`0x3b1e99` -> `0x4e33280` -> here); `desc`: pointer, count.
/// Nothing of ours hooks it otherwise; it is watched only while the dump is on.
const SECOND_RVA: usize = 0x04E3_32B0;
const SECOND_PROLOGUE: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x58,
];
static SECOND_ORIG: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn second_detour(
    skel: usize,
    desc: usize,
    mode: u32,
    joints: usize,
    count: u32,
    against_parent: u32,
    one_more: u32,
) {
    let orig: unsafe extern "system" fn(usize, usize, u32, usize, u32, u32, u32) =
        unsafe { std::mem::transmute(SECOND_ORIG.load(Ordering::Acquire)) };
    unsafe { orig(skel, desc, mode, joints, count, against_parent, one_more) };
    if on() {
        write(skel, "second", |c| {
            let made = u32_at(desc + 8).min(4096);
            let given = usize::from(count as u16);
            let meta = u64::from(mode)
                | (u64::from(count as u16) << 32)
                | (u64::from(against_parent as u8) << 48)
                | (u64::from(one_more as u8) << 56);
            c.mem("numbers", joints, given * 2, meta);
            c.mem("matrices", ptr_at(desc), made * 48, made as u64);
            c.skeleton(skel);
        });
    }
}

/// # Safety
/// As `pose::install`; only when `install` said yes.
pub unsafe fn install_hooks(base: usize, size: usize) {
    let got = size > SECOND_RVA + SECOND_PROLOGUE.len()
        && match unsafe {
            xiaohu_loader::detour(
                base + SECOND_RVA,
                &SECOND_PROLOGUE,
                &[],
                second_detour as *const () as usize,
                &SECOND_ORIG,
            )
        } {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!("scene-pose-dump: 0x4e332b0 is not watched: {err}");
                false
            }
        };
    tracing::info!(second_ok = got, "scene-pose-dump: doors");
}

/// Middle distance of two poses, joint by joint.
fn apart(a: &[[f32; 3]], b: &[[f32; 3]]) -> f32 {
    let n = a.len().min(b.len());
    if n < 32 {
        return f32::MAX;
    }
    let sum: f32 = a
        .iter()
        .zip(b)
        .map(|(a, b)| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt())
        .sum();
    sum / n as f32
}

/// Where the first joints of a skeleton stand in the body now.
fn standing(skel: usize) -> Vec<[f32; 3]> {
    let Some((_, m, _, data)) = counts(skel) else {
        return Vec::new();
    };
    let raw = bytes(data + (m + 1) * 48, m.min(POSE_JOINTS) * 48).unwrap_or_default();
    let float = |j: &[u8], at: usize| f32::from_le_bytes([j[at], j[at + 1], j[at + 2], j[at + 3]]);
    raw.chunks_exact(48)
        .map(|j| std::array::from_fn(|k| float(j, 16 + k * 4)))
        .collect()
}

/// Once each script tick, after the poses were given out. `taking`: a recording may be made.
pub fn tick(people: &[Person<'_>], taking: bool) {
    if !on() {
        return;
    }
    let mut guard = lock();
    let Some(s) = guard.as_mut() else { return };
    s.tick += 1;
    for slot in &mut s.open {
        let Some(o) = slot else { continue };
        // Whoever is gone is not looked at any longer.
        let there = people.iter().any(|p| p.skel == o.skel && p.live != o.double);
        o.ticks_left = o.ticks_left.saturating_sub(1);
        if o.ticks_left == 0 || !there {
            *slot = None;
        }
    }
    let now = Instant::now();
    for p in people {
        if p.skel == 0 || s.open.iter().flatten().any(|o| o.skel == p.skel) {
            continue;
        }
        let Some(free) = s.open.iter().position(Option::is_none) else {
            break;
        };
        if (p.live && !taking) || (!p.live && p.recorded.is_empty()) {
            continue;
        }
        let list = if p.live { &mut s.live } else { &mut s.doubles };
        let most = if p.live { PEOPLE } else { 64 };
        let who = match list.iter().position(|k| k.puppet == p.puppet) {
            Some(at) => at,
            None if list.len() < most => {
                list.push(Seen {
                    puppet: p.puppet,
                    taken: 0,
                    last: None,
                    since: now,
                    unpaired: 0,
                });
                list.len() - 1
            }
            None => continue,
        };
        let seen = &mut list[who];
        let waited = |least: Duration| seen.last.is_none_or(|t| now - t >= least);
        if seen.taken >= MOMENTS || (p.live && !waited(LIVE_EVERY[usize::from(seen.taken >= MOMENTS / 2)])) {
            continue;
        }
        let mut twin: Option<(usize, f32)> = None;
        if p.live {
            let pose = standing(p.skel);
            if pose.len() < 32 {
                continue;
            }
            s.moments.push(LiveMoment {
                person: who as u8,
                moment: seen.taken as u16,
                joints: joints_of(p.skel),
                pose,
                used: false,
            });
        } else {
            let pose: Vec<_> = p.recorded.iter().take(POSE_JOINTS).map(|b| b.trans).collect();
            let joints = joints_of(p.skel);
            twin = s
                .moments
                .iter()
                .enumerate()
                .filter(|(_, m)| !m.used && m.joints == joints)
                .map(|(k, m)| (k, apart(&m.pose, &pose)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .filter(|t| t.1 <= SAME_POSE_M);
            if let Some((k, _)) = twin {
                s.moments[k].used = true;
            } else if who < PEOPLE
                && seen.taken == seen.unpaired
                && seen.unpaired < UNPAIRED
                && now - seen.since >= UNPAIRED_AFTER
                && waited(UNPAIRED_EVERY)
            {
                // Only of the first few, and only when nobody can be paired.
                seen.unpaired += 1;
            } else {
                continue;
            }
        }
        let moment = seen.taken as u16;
        seen.taken += 1;
        seen.last = Some(now);
        let o = Open {
            double: !p.live,
            person: who as u8,
            moment,
            ticks_left: TICKS,
            skel: p.skel,
            pieces: p.pieces,
            places: 0,
        };
        s.open[free] = Some(o);
        let mut info = String::new();
        let (tp, tm, mm) = twin.map_or((-1, -1, -1.0), |(k, d)| {
            let m = &s.moments[k];
            (i64::from(m.person), i64::from(m.moment), d * 1000.0)
        });
        let _ = write!(
            info,
            "{{\"puppet\":{},\"ent\":{},\"skel\":{},\"pieces\":{},\"outfit\":{},\"recorded\":{},\
             \"twin_person\":{tp},\"twin_moment\":{tm},\"apart_mm\":{mm:.3}}}",
            p.puppet,
            p.ent,
            p.skel,
            p.pieces,
            p.outfit,
            p.recorded.len(),
        );
        s.call += 1;
        let n = s.call;
        let mut c = Call { s: &mut *s, o, n, stage: "moment" };
        c.put("info", 0, 0, Some(info.as_bytes()));
        c.mem("entity", p.ent, 0x400, 0);
        if !p.recorded.is_empty() {
            // SAFETY: plain numbers, 48 bytes each.
            let raw = unsafe {
                std::slice::from_raw_parts(p.recorded.as_ptr().cast::<u8>(), size_of_val(p.recorded))
            };
            c.put("recorded", 0, p.recorded.len() as u64, Some(raw));
        }
        c.described(p.skel);
        c.skeleton(p.skel);
        if p.pieces != 0 && p.pieces != p.skel {
            c.stage = "moment.pieces";
            c.described(p.pieces);
            c.skeleton(p.pieces);
        }
        tracing::info!(double = !p.live, person = who, moment, info = %info, "scene-pose-dump: a moment");
    }
    for (k, o) in s.open.iter().enumerate() {
        let (skel, pieces) = o.map_or((0, 0), |o| (o.skel, o.pieces));
        WATCHED[k * 2].store(skel, Ordering::Release);
        WATCHED[k * 2 + 1].store(pieces, Ordering::Release);
    }
    save(s);
}

fn save(s: &mut State) {
    if s.out.is_empty() || s.failed {
        s.out.clear();
        return;
    }
    let done = std::fs::OpenOptions::new()
        .append(true)
        .open(s.folder.join("pose.bin"))
        .and_then(|mut f| f.write_all(&s.out));
    if let Err(err) = done {
        s.failed = true;
        tracing::warn!("scene-pose-dump: writing stopped: {err}");
    }
    s.written += s.out.len();
    s.out.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: usize = 60;

    fn q(x: f32, z: f32) -> BoneQts {
        BoneQts {
            quat: [0.0, 0.0, 0.0, 1.0],
            trans: [x, 0.0, z],
            pad0: 0.0,
            scale: [1.0; 3],
            pad1: 0.0,
        }
    }

    /// Writes a made-up person live and as a double (`S3_TEST_OUT` keeps the file for the
    /// comparing program).
    #[test]
    fn a_moment_is_written_and_a_wrong_pointer_harms_nobody() {
        assert_eq!(bytes(0x10_0000_0000, 64), None);
        assert_eq!(bytes(0, 8), None);
        let folder = std::env::var_os("S3_TEST_OUT")
            .map_or_else(|| std::env::temp_dir().join("pose-dump-test"), PathBuf::from);
        assert!(start(folder.clone(), 0x10_0000_0000));
        // Banks, tables, marks; joint 0 has no parent, all others hang on it.
        let mut data = vec![0u64; ((2 * N + 1) * 48 + N * 4 + 8) / 8 + 1];
        let base = data.as_mut_ptr().cast::<u8>();
        let local = |j: usize| if j == 0 { q(0.0, 1.0) } else { q(j as f32 * 0.01, 0.0) };
        let seen = |j: usize| q(j as f32 * 0.01, 1.0);
        // SAFETY: inside `data`.
        unsafe {
            for j in 0..N {
                base.add(j * 48).cast::<BoneQts>().write_unaligned(local(j));
                base.add((N + 1 + j) * 48).cast::<BoneQts>().write_unaligned(seen(j));
                let tables = base.add((2 * N + 1) * 48).cast::<i16>();
                tables.add(j).write_unaligned(j as i16);
                tables.add(N + j).write_unaligned(if j == 0 { -1 } else { 0 });
            }
            base.add(N * 48).cast::<BoneQts>().write_unaligned(q(0.0, 0.0));
        }
        let mut skel = vec![0u64; 0x40];
        skel[0] = base as u64;
        skel[0x1D0 / 8] = (N as u64) | ((N as u64) << 32);
        skel[0x1D8 / 8] = N as u64;
        let at = skel.as_ptr() as usize;
        let recorded: Vec<BoneQts> = (0..N).map(seen).collect();
        let person = |live: bool| Person {
            puppet: 7,
            ent: 0x7000_0000_0000,
            skel: at,
            pieces: at,
            outfit: 2,
            recorded: if live { &[] } else { &recorded },
            live,
        };
        tick(&[person(true)], false);
        tick(&[person(true)], true);
        // One loose piece with a frame that says the same as the skeleton does.
        let mut values = vec![0f32; N * 12 + 4];
        let shift = values.as_ptr().align_offset(16);
        let mut places = vec![0u16; 0x10 + N * 6];
        for j in 0..N {
            let l = local(j);
            values[shift + j * 12..][..3].copy_from_slice(&l.trans);
            values[shift + j * 12 + 4..][..4].copy_from_slice(&l.quat);
            values[shift + j * 12 + 8..][..3].copy_from_slice(&l.scale);
            for k in 0..3 {
                places[0x10 + j * 6 + k] = (j * 12 + k * 4) as u16;
            }
        }
        let piece = vec![0u64; 0x44];
        let mut holder = vec![0u64; 9];
        holder[8] = at as u64;
        let mut creature = vec![0u64; 0x20];
        creature[0x80 / 8] = holder.as_ptr() as u64;
        let mut tree = vec![0u64; 0x30];
        tree[0x98 / 8] = creature.as_ptr() as u64;
        tree[0x88 / 8] = places.as_ptr() as u64;
        let mut job = vec![0u64; 0x10];
        job[0x28 / 8] = values[shift..].as_ptr() as u64;
        job[0x38 / 8] = tree.as_ptr() as u64;
        job[0x40 / 8] = piece.as_ptr() as u64;
        let job = job.as_ptr() as usize;
        loose(job, "loose.in");
        loose(job, "loose.out");
        skeleton(at + 8, "stranger");
        for _ in 0..4 {
            tick(&[], true);
        }
        tick(&[person(false)], false);
        // The frame's idea of where the first joint is goes wrong: this must be found.
        values[shift] = 0.25;
        std::hint::black_box(&mut values);
        loose(job, "loose.in");
        loose(job, "loose.out");
        tick(&[], false);
        ON.store(false, Ordering::Release);
        let file = std::fs::read(folder.join("pose.bin")).unwrap();
        assert_eq!(&file[..4], b"S3R1");
        let has = |t: &[u8]| file.windows(t.len()).any(|w| w == t);
        assert!(has(b"loose.out") && has(b"\"twin_moment\":0") && !has(b"stranger"));
    }
}
