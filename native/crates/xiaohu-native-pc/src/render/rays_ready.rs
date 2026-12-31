//! The driver's own programs for building structures, made while the game starts and not in its first frames (`XIAOHU_NATIVE_RAYS_READY=1`, off by itself).
//!
//! Direct3D has no call for them. A driver may compile what a build needs only when a list first records one like it, on the thread that records: on a Radeon
//! somebody saw 2.9 seconds of that, most of it in the wait behind the builds. It can be asked for in the one way there is: a list with a build of each kind the
//! game has, which is closed and thrown away. **It is never handed over**: the card does nothing, no structure of anybody's is touched, and the addresses in it
//! are those of buffers of our own that live as long as the list.
//!
//! Nothing waits for it. A build that is recorded sooner has the driver compile what it lacks, as without it.
use std::time::Instant;

use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R16_UINT, DXGI_FORMAT_R32G32B32_FLOAT};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};

use super::*;

const SWITCH: &str = "XIAOHU_NATIVE_RAYS_READY";
const MINIMIZE_MEMORY: u32 = 0x10;

/// The kinds of structures of geometry there are, by their flags: a file's as the game asks for it (its program writes 0x14 for each), the same to be copied to
/// a smaller place, the game's own still ones, and those that are brought up to date.
const KINDS: [u32; 9] = [
    FAST_TRACE | MINIMIZE_MEMORY,
    FAST_TRACE | MINIMIZE_MEMORY | ALLOW_COMPACTION,
    FAST_TRACE | ALLOW_COMPACTION,
    FAST_TRACE,
    FAST_TRACE | ALLOW_UPDATE,
    FAST_BUILD | ALLOW_UPDATE,
    ALLOW_UPDATE,
    FAST_TRACE | ALLOW_UPDATE | ALLOW_COMPACTION,
    FAST_BUILD | ALLOW_UPDATE | ALLOW_COMPACTION,
];

/// A mesh about as large as the game's are. (Nobody ever reads it.)
const TRIANGLES: u32 = 4096;
const CORNERS: u32 = 4096;
const NUMBERS_AT: u64 = 12 * CORNERS as u64;
/// Its bytes, and one instance behind them.
const INSTANCE_AT: u64 = NUMBERS_AT + 6 * TRIANGLES as u64;
const SOURCE: u64 = INSTANCE_AT + 64;
const _: () = assert!(INSTANCE_AT & 15 == 0);

fn mesh(at: u64) -> [D3D12_RAYTRACING_GEOMETRY_DESC; 1] {
    [D3D12_RAYTRACING_GEOMETRY_DESC {
        Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
        Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
        Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
            Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                Transform3x4: 0,
                IndexFormat: DXGI_FORMAT_R16_UINT,
                VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                IndexCount: 3 * TRIANGLES,
                VertexCount: CORNERS,
                IndexBuffer: at + NUMBERS_AT,
                VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: at, StrideInBytes: 12 },
            },
        },
    }]
}

/// Memory structures may lie in.
fn room(device: &ID3D12Device, bytes: u64) -> Result<ID3D12Resource, String> {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let desc = buffer_desc(bytes, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a plain creation.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE, None, &mut made) }
        .map_err(err("room for structures nobody traces"))?;
    made.ok_or_else(|| "no room for structures nobody traces".into())
}

/// Has the driver record one build of each kind, on a list that is closed and dropped. How many there were.
fn record(device: &ID3D12Device) -> Result<usize, String> {
    let own: ID3D12Device5 = device.cast().map_err(err("the device's ray tracing"))?;
    let not_again = if of_nvidia(device) { ALLOW_COMPACTION } else { 0 };
    let top = Inputs { kind: TOP, flags: FAST_BUILD, count: 1, layout: 0, at: 0 }.wanted();
    // (The builder looks whether an address is there, not where it is.)
    let shape = mesh(ALIGN);
    let kinds = KINDS.iter().map(|&flags| ask(&own, &inputs(BOTTOM, flags, 1, 0, &shape)));
    let [bytes, notes, again] = kinds.chain([ask(&own, &inputs(TOP, top, 1, ALIGN, &[]))]).fold([ALIGN; 3], |most, one| std::array::from_fn(|i| most[i].max(one[i])));
    let source = own_buffer(device, SOURCE)?;
    let bench = own_buffer(device, notes.max(again))?;
    let there = room(device, 2 * bytes)?;
    // SAFETY: plain queries; a list of our own, which names buffers that live until it is gone, and which no queue ever gets.
    unsafe {
        let [source_at, bench_at, first] = [&source, &bench, &there].map(|b| b.GetGPUVirtualAddress());
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(err("an allocator"))?;
        let list: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).map_err(err("a list"))?;
        let triangles = mesh(source_at);
        let build = |of: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS, from: u64| {
            let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                DestAccelerationStructureData: first,
                Inputs: of,
                SourceAccelerationStructureData: from,
                ScratchAccelerationStructureData: bench_at,
            };
            list.BuildRaytracingAccelerationStructure(&desc, None);
            // (Here the driver turns the builds before it into work of its own.)
            barrier(&list);
        };
        for flags in KINDS {
            build(inputs(BOTTOM, flags, 1, 0, &triangles), 0);
            if flags & ALLOW_UPDATE != 0 {
                build(inputs(BOTTOM, flags & !not_again | PERFORM_UPDATE, 1, 0, &triangles), first);
            }
        }
        list.CopyRaytracingAccelerationStructure(first + bytes, first, D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT);
        barrier(&list);
        build(inputs(TOP, top, 1, source_at + INSTANCE_AT, &[]), 0);
        list.Close().map_err(err("the list of all kinds"))?;
    }
    Ok(KINDS.len() + 1)
}

/// Begins it on a thread of its own, if it is wanted.
pub(super) fn start(device: &ID3D12Device) {
    if !xiaohu_native_core::switch::on(SWITCH) {
        return;
    }
    let device = device.clone();
    let begins = move || {
        // SAFETY: this thread's own rank.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
        let began = Instant::now();
        match record(&device) {
            Ok(kinds) => tracing::info!("PC renderer: the driver has what it builds ray structures with after {} ms, for {kinds} kinds ({SWITCH}=1)", began.elapsed().as_millis()),
            Err(why) => tracing::warn!("PC renderer: what the driver builds ray structures with comes with the first of them: {why}"),
        }
    };
    if let Err(why) = std::thread::Builder::new().name("rays ready".into()).spawn(begins) {
        tracing::warn!("PC renderer: no thread for the driver's programs for ray structures: {why}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_is_there_once_and_none_wants_both() {
        for (n, flags) in KINDS.iter().enumerate() {
            assert!(!KINDS[..n].contains(flags) && flags & !KNOWN == 0 && flags & PERFORM_UPDATE == 0, "{flags:#x}");
            assert!(flags & FAST_TRACE == 0 || flags & FAST_BUILD == 0, "{flags:#x}");
        }
    }

    #[test]
    fn a_list_of_all_kinds_is_recorded_and_thrown_away() {
        let Some(gpu) = crate::render::testgpu::Gpu::get() else { return };
        if super::super::super::card::rays_of(&gpu.device) < D3D12_RAYTRACING_TIER_1_0.0 {
            return;
        }
        for _ in 0..2 {
            assert_eq!(record(&gpu.device), Ok(KINDS.len() + 1));
        }
        // SAFETY: a plain query.
        assert!(unsafe { gpu.device.GetDeviceRemovedReason() }.is_ok());
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }
}
