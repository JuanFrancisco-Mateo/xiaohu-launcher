//! The lamps' shadow masks start no more groups than reach the last square with work (`XIAOHU_NATIVE_PC_LAMP_SQUARES=1`, `lamp_squares` among the parts that
//! take turns; off until it is measured).
//!
//! Two of the title's programs make those masks: one for the squares of 8 by 8 points with hair in them, one for the others. Each is started for every square
//! of the picture. A group looks up what kind of square it is and whether a lamp is listed for it, and ends if it has no work, before it has written anything
//! (read in the translations of both, `0a5ecfee6b79e13b` and `5cf00dc39042edaf`). But what the whole program could need is laid aside for it first: 128
//! registers a thread, so that 12 or 13 threads of 48 find room (a trace of 1 Jan 2027: 0.25 ms of a frame by day for the two; 0.18 at full speed).
//!
//! Here a small program of ours asks the same two pictures first, a thread a square (`shaders/lamp_squares.hlsl`), and the title's own program is started for
//! the rectangle from the corner of the picture to the last square with work across and down, or not at all. It is the title's program, its groups have the
//! numbers they had, and those left out would have written nothing: the same picture. (A dispatch always begins at nought, so squares without work in front of
//! the last one with work still run.)
//!
//! Whatever is not as it is known here (where the two pictures are bound, a dispatch by the card's own numbers) leaves the title's dispatch as it was.
use std::sync::OnceLock;
use std::sync::atomic::AtomicU32;

use super::estimate::compute_pso;
use super::*;
use crate::engine::parts::LAMP_SQUARES;
use crate::render::rays::own_buffer;

/// Which squares a program is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Which {
    /// CS_GenerateShadowMasks_HairOnly.
    Hair,
    /// CS_GenerateShadowMasks_Checkerboard_NoHair.
    Others,
}

const HAIR: u64 = 0x0a5e_cfee_6b79_e13b;
const OTHERS: u64 = 0x5cf0_0dc3_9042_edaf;

/// Where both have the picture of the squares' kinds and that of their lists of lamps: the root's parameter, the entry of its table, and the kind of view
/// (`TableView` in `plan.rs`: whole numbers, of two and of three dimensions).
const KINDS: (u8, u32, u8) = (1, 5, 130);
const LAMPS: (u8, u32, u8) = (1, 6, 132);

const CODE: &[u8] = include_bytes!("../../shaders/lamp_squares.dxil");

/// So many runs have numbers of their own, 16 bytes each; there are two in a frame. Each run puts noughts where the one half a round later will write.
const RUNS: u32 = 64;
const EACH: u32 = 16;

/// Dispatches that went by the squares with work since the last line, and those left as they were though the part is on.
static ASKED: AtomicU64 = AtomicU64::new(0);
static WHOLE: AtomicU64 = AtomicU64::new(0);

fn known(hash: u64) -> Option<Which> {
    match hash {
        HAIR => Some(Which::Hair),
        OTHERS => Some(Which::Others),
        _ => None,
    }
}

/// Which of the two a program is, if somebody wants this.
#[inline]
pub(super) fn of(hash: u64) -> Option<Which> {
    known(hash).filter(|_| LAMP_SQUARES.on())
}

/// For the log: since the last time.
pub(in crate::render) fn line() -> Option<String> {
    said(ASKED.swap(0, Relaxed), WHOLE.swap(0, Relaxed))
}

fn said(asked: u64, whole: u64) -> Option<String> {
    (asked + whole > 0).then(|| {
        format!(
            "the lamps' shadow masks: {asked} passes only as far as squares with work reach, {whole} over the whole picture though it was asked for \
             (XIAOHU_NATIVE_PC_LAMP_SQUARES=0: always over all of it)"
        )
    })
}

/// Whether the title's program has the two pictures where ours looks for them.
fn binds(plan: &Plan) -> bool {
    let [stage] = &plan.stages[..] else { return false };
    let has = |(slot, entry, shape): (u8, u32, u8)| stage.srvs.iter().flat_map(|run| &run.views).any(|(_, v)| (v.slot, v.entry, v.shape) == (slot, entry, shape));
    has(KINDS) && has(LAMPS)
}

struct Ours {
    signature: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    numbers: ID3D12Resource,
    next: AtomicU32,
}

// SAFETY: D3D12's objects are free-threaded.
unsafe impl Send for Ours {}
// SAFETY: as above.
unsafe impl Sync for Ours {}

impl Ours {
    fn new(device: &ID3D12Device) -> Result<Ours, String> {
        // SAFETY: plain creation; a program of ours, whose root signature stands in it.
        let signature: ID3D12RootSignature = unsafe { device.CreateRootSignature(0, CODE) }.map_err(err("the lamps' squares' root signature"))?;
        let pipeline = compute_pso(device, &signature, CODE)?;
        // (New memory of the card's is nought.)
        Ok(Ours { signature, pipeline, numbers: own_buffer(device, u64::from(RUNS * EACH))?, next: AtomicU32::new(0) })
    }

    /// Records one run over `groups` squares, with what the two pictures are seen through, and says where its numbers will be for an indirect dispatch.
    ///
    /// # Safety
    /// An open list with the heap of the two views set; programs may read both pictures now. The list's state for dispatches is ours then.
    unsafe fn records(&self, list: &ID3D12GraphicsCommandList7, [kinds, lamps]: [D3D12_GPU_DESCRIPTOR_HANDLE; 2], which: Which, groups: [u32; 2]) -> u64 {
        let run = self.next.fetch_add(1, Relaxed) % RUNS;
        let at = run * EACH;
        let words = [groups[0], groups[1], u32::from(which == Which::Hair), at, (run + RUNS / 2) % RUNS * EACH];
        let after = D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
            SyncAfter: D3D12_BARRIER_SYNC(D3D12_BARRIER_SYNC_EXECUTE_INDIRECT.0 | D3D12_BARRIER_SYNC_COMPUTE_SHADING.0),
            AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
            AccessAfter: D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT | D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
        };
        let group = D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &after } };
        // SAFETY: the caller's list; what is named lives as long as the process.
        unsafe {
            list.SetComputeRootSignature(&self.signature);
            list.SetPipelineState(&self.pipeline);
            list.SetComputeRoot32BitConstants(0, words.len() as u32, words.as_ptr().cast(), 0);
            list.SetComputeRootDescriptorTable(1, kinds);
            list.SetComputeRootDescriptorTable(2, lamps);
            list.SetComputeRootUnorderedAccessView(3, self.numbers.GetGPUVirtualAddress());
            list.Dispatch(groups[0].div_ceil(8), groups[1].div_ceil(8), 1);
            list.Barrier(&[group]);
        }
        u64::from(at)
    }
}

static OURS: OnceLock<Option<Ours>> = OnceLock::new();

/// Numbers of the card's for a dispatch: the buffer, and where in it.
pub(super) type Reach = (&'static ID3D12Resource, u64);

impl Recorder {
    /// In front of one of the two dispatches: how far its squares with work reach. What was put together for the title's program has to be again then
    /// ([`Recorder::arguments`]). Nothing (and nothing was touched) where that cannot be told.
    ///
    /// # Safety
    /// As [`Recorder::dispatch`], behind [`Recorder::arguments`] for it and behind its barriers.
    pub(super) unsafe fn reach_of_squares(&mut self, list: &ID3D12GraphicsCommandList7, pipe: Pipe, plan: &Plan, which: Which, groups: [u32; 3]) -> Option<Reach> {
        // SAFETY: the caller's.
        let reach = unsafe { self.squares_reach(list, pipe, plan, which, groups) };
        let of = if reach.is_some() { &ASKED } else { &WHOLE };
        of.fetch_add(1, Relaxed);
        reach
    }

    /// # Safety
    /// As [`Self::reach_of_squares`].
    unsafe fn squares_reach(&mut self, list: &ID3D12GraphicsCommandList7, pipe: Pipe, plan: &Plan, which: Which, [x, y, z]: [u32; 3]) -> Option<Reach> {
        if pipe == Pipe::Graphics || z != 1 || x == 0 || y == 0 || !binds(plan) {
            return None;
        }
        let device = self.shared().device.clone();
        let ours = OURS.get_or_init(|| Ours::new(&device).inspect_err(|e| tracing::warn!("the lamps' squares: without our program: {e}")).ok()).as_ref()?;
        // SAFETY: the caller's: the records are bound now.
        let slots = unsafe {
            let roots = pipe.roots(self.ctx)?;
            let (kinds, lamps) = (roots.table_at(KINDS.0)?, roots.table_at(LAMPS.0)?);
            [self.slot_of(1, kinds, KINDS.1), self.slot_of(1, lamps, LAMPS.1)]
        };
        if !self.had_room() || slots.contains(&NULL) {
            return None;
        }
        // (The high bits keep it apart from the engine's objects, the low ones from other passes of ours.)
        self.timed(1 << 61 | 0x1a50, || "our own: lamps' squares".to_owned());
        let views = self.r.views.clone();
        // SAFETY: a list with the views' heap; the title's program is about to read the same two pictures, so they are in the layouts for it.
        let at = unsafe { ours.records(list, slots.map(|slot| views.card(slot)), which, [x, y]) };
        self.forget_state(1);
        Some((&ours.numbers, at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::{Gpu, committed};

    #[test]
    fn only_the_two_programs_are_meant() {
        assert_eq!([HAIR, OTHERS].map(known), [Some(Which::Hair), Some(Which::Others)]);
        // The lamps' rays, the rays' filter, nothing.
        for other in [0x07c9_3bfb_77fe_cebb, 0x0e90_505e_ff27_4aa4, 0] {
            assert_eq!(known(other), None, "{other:016x}");
        }
        assert_eq!(of(HAIR), None, "nobody asked");
    }

    #[test]
    fn our_program_is_one_and_the_line_comes_only_if_there_is_something_to_say() {
        assert!(CODE.starts_with(b"DXBC") && u32::from_le_bytes(CODE[24..28].try_into().unwrap()) as usize == CODE.len());
        assert_eq!(said(0, 0), None);
        let line = said(600, 2).unwrap();
        assert!(line.contains("600 passes only as far") && line.contains("2 over the whole"), "{line}");
    }

    /// A picture of whole numbers with one layer.
    fn picture(gpu: &Gpu, [width, height]: [u32; 2], volume: bool, texels: &[u32]) -> ID3D12Resource {
        let desc = D3D12_RESOURCE_DESC1 {
            Dimension: if volume { D3D12_RESOURCE_DIMENSION_TEXTURE3D } else { D3D12_RESOURCE_DIMENSION_TEXTURE2D },
            Width: width.into(),
            Height: height,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R32_UINT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        let properties = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let pitch = (width * 4).next_multiple_of(256);
        let rows = committed(&gpu.device, D3D12_HEAP_TYPE_UPLOAD, u64::from(pitch * height), D3D12_RESOURCE_FLAG_NONE);
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: a plain creation; the rows lie inside the buffer.
        unsafe {
            let device: ID3D12Device10 = gpu.device.cast().unwrap();
            device.CreateCommittedResource3(&properties, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT_COMMON, None, None, None, &mut made).unwrap();
            let mut p = std::ptr::null_mut();
            rows.Map(0, None, Some(&mut p)).unwrap();
            for (y, row) in texels.chunks(width as usize).enumerate() {
                std::ptr::copy_nonoverlapping(row.as_ptr().cast::<u8>(), p.cast::<u8>().add(y * pitch as usize), row.len() * 4);
            }
        }
        let made = made.unwrap();
        gpu.copy_rows(&made, &rows, DXGI_FORMAT_R32_UINT, [width, height], pitch, true);
        made
    }

    /// What the first two questions of the title's programs say of each square, asked here one by one, is what the card's numbers reach to: with no lamp, one,
    /// a few, one everywhere, with and without hair, and over and over, so that every place for numbers was used before.
    #[test]
    fn the_numbers_reach_to_the_last_square_with_work_and_no_farther() {
        let Some(gpu) = Gpu::get() else { return };
        let ours = Ours::new(&gpu.device).expect("our program");
        let [x, y] = [213u32, 120u32];
        let (wide, squares) = (x.div_ceil(2), (x * y) as usize);
        let mut seed = 0x2545_f491u32;
        let mut random = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 2, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, NodeMask: 0 };
        // SAFETY: plain creations and questions.
        let (heap, step) = unsafe {
            let heap: ID3D12DescriptorHeap = gpu.device.CreateDescriptorHeap(&desc).unwrap();
            (heap, gpu.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV))
        };
        // SAFETY: as above.
        let (first, seen) = unsafe { (heap.GetCPUDescriptorHandleForHeapStart(), heap.GetGPUDescriptorHandleForHeapStart()) };
        for round in 0..3 * RUNS as usize {
            // (Other bits beside the one that is asked for, as the title has them.)
            let mut kinds: Vec<u32> = (0..wide * y.div_ceil(2)).map(|_| random() & 0x3f).collect();
            for _ in 0..[0, 3, 400][round / 4 % 3] {
                let n = random() as usize % kinds.len();
                kinds[n] |= 64;
            }
            let some = [0, 1, 7, squares][round % 4];
            let mut lamps = vec![u32::MAX; squares];
            for n in 0..some {
                let square = if some == squares { n } else { random() as usize % squares };
                lamps[square] = random() & 0xffff;
            }
            let (flat, volume) = (picture(&gpu, [wide, y.div_ceil(2)], false, &kinds), picture(&gpu, [x, y], true, &lamps));
            // SAFETY: two places of the heap, which no list on its way reads.
            unsafe {
                gpu.device.CreateShaderResourceView(&flat, None, first);
                gpu.device.CreateShaderResourceView(&volume, None, D3D12_CPU_DESCRIPTOR_HANDLE { ptr: first.ptr + step as usize });
            }
            for which in [Which::Hair, Which::Others] {
                let mut wanted = [0u32, 0, 1];
                for n in (0..squares as u32).filter(|&n| lamps[n as usize] != u32::MAX) {
                    let (across, down) = (n % x, n / x);
                    let hair = kinds[(down / 2 * wide + across / 2) as usize] & 64 != 0;
                    if hair == (which == Which::Hair) {
                        wanted = [wanted[0].max(across + 1), wanted[1].max(down + 1), 1];
                    }
                }
                let mut at = 0;
                // SAFETY: a list of our own with the heap of the two views.
                gpu.run(|list| unsafe {
                    list.SetDescriptorHeaps(&[Some(heap.clone())]);
                    at = ours.records(list, [seen, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: seen.ptr + u64::from(step) }], which, [x, y]);
                });
                let numbers: Vec<u32> = gpu.read_buffer(&ours.numbers, at, 12).chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
                assert_eq!(numbers, wanted, "round {round}, {which:?}, {some} lists of lamps");
            }
        }
    }
}
