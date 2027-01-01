//! Times for people: what a dispatch whose numbers the card reads costs when there is nothing to do (a measurement, not a test of anything).
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::barriers_cost::signature;
use super::pipelines::tests::compiled;
use super::testgpu::{Gpu, committed};

const EACH: u64 = 2000;

#[test]
#[ignore = "a measurement"]
fn what_calls_with_nothing_to_do_cost() {
    let Some(gpu) = Gpu::get() else { return };
    let d = &gpu.device;
    let code = |n: u32| {
        compiled("cs_6_6", &format!("RWStructuredBuffer<uint> o : register(u0); [numthreads(8, 8, 1)] void main(uint3 i : SV_DispatchThreadID) {{ o[(i.x + i.y * 64) & 4095] = i.x * {n}; }}"))
    };
    // (As many programs as stand in a row where hits of rays are shaded, or nearly.)
    let Some(codes) = (0..64).map(|n| code(2 * n + 3)).collect::<Option<Vec<_>>>() else { return };
    let root = signature(d);
    // SAFETY: plain creations and lists of our own, run to their end; the buffers hold what the calls read.
    unsafe {
        let made = |code: &[u8]| -> ID3D12PipelineState {
            let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            let state = d.CreateComputePipelineState(&desc).unwrap();
            std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
            state
        };
        let states: Vec<_> = codes.iter().map(|code| made(code)).collect();
        let argument = D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH, ..Default::default() };
        let desc = D3D12_COMMAND_SIGNATURE_DESC { ByteStride: 12, NumArgumentDescs: 1, pArgumentDescs: &argument, NodeMask: 0 };
        let mut calls: Option<ID3D12CommandSignature> = None;
        d.CreateCommandSignature(&desc, None, &mut calls).unwrap();
        let calls = calls.unwrap();
        let written = committed(d, D3D12_HEAP_TYPE_DEFAULT, 65536, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let numbers = committed(d, D3D12_HEAP_TYPE_DEFAULT, EACH * 24, D3D12_RESOURCE_FLAG_NONE);
        // The first half says nought, the second one group.
        let words: Vec<u8> = (0..EACH * 6).flat_map(|i| u32::from(i >= EACH * 3).to_le_bytes()).collect();
        gpu.write_buffer(&numbers, 0, &words);
        let mut queries: Option<ID3D12QueryHeap> = None;
        d.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut queries).unwrap();
        let (queries, times) = (queries.unwrap(), committed(d, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE));
        let rate = gpu.queue.GetTimestampFrequency().unwrap() as f64;
        for (name, direct, half, other_state, view, counts, skipped) in [
            ("a plain call of one group", true, 1, false, false, false, false),
            ("read by the card, one group", false, 1, false, false, false, false),
            ("read by the card, nothing", false, 0, false, false, false, false),
            ("  the same, a root view set before each", false, 0, false, true, false, false),
            ("  the same, another state before each", false, 0, true, true, false, false),
            ("    and it counts itself (EMPTY_DISPATCH)", false, 0, true, true, true, false),
            ("    and all of them are left out by a predicate", false, 0, true, true, false, true),
            ("one group, another state before each", false, 1, true, true, false, false),
            ("    and it counts itself (EMPTY_DISPATCH)", false, 1, true, true, true, false),
            ("a plain call of nothing, another state before each", true, 0, true, true, false, false),
        ] {
            let mut least = f64::MAX;
            for _ in 0..5 {
                gpu.run(|l| {
                    l.SetComputeRootSignature(&root);
                    l.SetPipelineState(&states[0]);
                    l.SetComputeRootUnorderedAccessView(0, written.GetGPUVirtualAddress());
                    l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                    if skipped {
                        // (The first 8 bytes are nought.)
                        l.SetPredication(&numbers, 0, D3D12_PREDICATION_OP_EQUAL_ZERO);
                    }
                    for i in 0..EACH {
                        if other_state {
                            l.SetPipelineState(&states[i as usize % states.len()]);
                        }
                        if view {
                            l.SetComputeRootUnorderedAccessView(0, written.GetGPUVirtualAddress() + 256 * (i & 7));
                        }
                        if direct {
                            l.Dispatch(half as u32, 1, 1);
                        } else {
                            let at = half * EACH * 12 + i * 12;
                            l.ExecuteIndirect(&calls, 1, &numbers, at, counts.then_some(&numbers), if counts { at } else { 0 });
                        }
                    }
                    if skipped {
                        l.SetPredication(None, 0, D3D12_PREDICATION_OP_EQUAL_ZERO);
                    }
                    l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                    l.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &times, 0);
                });
                let t: Vec<u64> = gpu.read_buffer(&times, 0, 16).chunks(8).map(|b| u64::from_le_bytes(b.try_into().unwrap())).collect();
                least = least.min((t[1] - t[0]) as f64 / rate * 1e6 / EACH as f64);
            }
            println!("  {least:7.3} us  {name}");
        }
    }
    let said = gpu.complaints();
    println!("{} complaints{}", said.len(), said.first().map_or(String::new(), |s| format!(": {s}")));
}

/// Direct3D promises 65535 groups in x; the title asks for up to 259200 at once (its gather of light at 3840x2160). What the card makes of that.
#[test]
#[ignore = "a measurement"]
fn how_many_groups_of_a_large_call_run() {
    let Some(gpu) = Gpu::get() else { return };
    let d = &gpu.device;
    let Some(code) = compiled(
        "cs_6_6",
        "RWStructuredBuffer<uint> o : register(u0); [numthreads(1, 1, 1)] void main(uint3 g : SV_GroupID) { uint was; InterlockedAdd(o[0], 1, was); InterlockedMax(o[1], g.x, was); \
         InterlockedAdd(o[2 + (g.x >> 16)], 1, was); }",
    ) else {
        return;
    };
    let root = signature(d);
    // SAFETY: plain creations and lists of our own, run to their end.
    unsafe {
        let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
            ..Default::default()
        };
        let state: ID3D12PipelineState = d.CreateComputePipelineState(&desc).unwrap();
        std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
        let argument = D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH, ..Default::default() };
        let desc = D3D12_COMMAND_SIGNATURE_DESC { ByteStride: 12, NumArgumentDescs: 1, pArgumentDescs: &argument, NodeMask: 0 };
        let mut calls: Option<ID3D12CommandSignature> = None;
        d.CreateCommandSignature(&desc, None, &mut calls).unwrap();
        let calls = calls.unwrap();
        for n in [65_535u32, 65_536, 65_537, 115_200, 131_072, 259_200] {
            let written = committed(d, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
            let numbers = committed(d, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
            gpu.write_buffer(&written, 0, &[0; 256]);
            gpu.write_buffer(&numbers, 0, &[n, 1, 1].iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>());
            gpu.run(|l| {
                l.SetComputeRootSignature(&root);
                l.SetPipelineState(&state);
                l.SetComputeRootUnorderedAccessView(0, written.GetGPUVirtualAddress());
                l.ExecuteIndirect(&calls, 1, &numbers, 0, None, 0);
            });
            let got: Vec<u32> = gpu.read_buffer(&written, 0, 32).chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
            println!("  asked for {n}: {} ran, the last {}, by 65536: {:?}", got[0], got[1], &got[2..6]);
        }
    }
    println!("{:?}", gpu.complaints());
}

/// The same with groups of the sizes the title's programs have: whether the card counts groups or threads, and what it does past the most.
#[test]
#[ignore = "a measurement"]
fn how_many_threads_of_a_large_call_run() {
    let Some(gpu) = Gpu::get() else { return };
    let d = &gpu.device;
    let root = signature(d);
    for (size, threads) in [("8, 4, 1", 32u32), ("8, 8, 1", 64), ("64, 1, 1", 64)] {
        let Some(code) = compiled(
            "cs_6_6",
            &format!(
                "RWStructuredBuffer<uint> o : register(u0); [WaveSize(32)] [numthreads({size})] void main(uint3 g : SV_GroupID, uint i : SV_GroupIndex) {{ uint was; \
                 if (i == 0) {{ InterlockedAdd(o[0], 1, was); InterlockedMax(o[1], g.x, was); }} InterlockedAdd(o[2], 1, was); }}"
            ),
        ) else {
            return;
        };
        // SAFETY: plain creations and lists of our own, run to their end.
        unsafe {
            let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            let state: ID3D12PipelineState = d.CreateComputePipelineState(&desc).unwrap();
            std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
            let argument = D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH, ..Default::default() };
            let desc = D3D12_COMMAND_SIGNATURE_DESC { ByteStride: 12, NumArgumentDescs: 1, pArgumentDescs: &argument, NodeMask: 0 };
            let mut calls: Option<ID3D12CommandSignature> = None;
            d.CreateCommandSignature(&desc, None, &mut calls).unwrap();
            let calls = calls.unwrap();
            for n in [65_535u32, 65_536, 65_537, 115_200, 131_072, 131_073, 153_920, 259_200] {
                let written = committed(d, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
                let numbers = committed(d, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
                gpu.write_buffer(&written, 0, &[0; 256]);
                gpu.write_buffer(&numbers, 0, &[n, 1, 1].iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>());
                gpu.run(|l| {
                    l.SetComputeRootSignature(&root);
                    l.SetPipelineState(&state);
                    l.SetComputeRootUnorderedAccessView(0, written.GetGPUVirtualAddress());
                    l.ExecuteIndirect(&calls, 1, &numbers, 0, None, 0);
                });
                let got: Vec<u32> = gpu.read_buffer(&written, 0, 12).chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
                println!("  [{size}] asked for {n}: {} groups ran, the last {}, {} threads of {}", got[0], got[1], got[2], n * threads);
            }
        }
    }
    println!("{:?}", gpu.complaints());
}

/// What [`super::recorder`] leans on with `XIAOHU_NATIVE_PC_EMPTY_MESH=1`: the number of groups a program writes is also the count of the call behind it, and
/// is read behind the wait between them, however often the same place is written anew in one list. With the wait for everything, and with the one the engine says.
#[test]
fn a_mesh_draw_counts_itself_by_what_was_written_last_in_the_same_list() {
    const DRAWS: u32 = 600;
    let Some(gpu) = Gpu::get() else { return };
    let d = &gpu.device;
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS7::default();
    // SAFETY: an answer of that size.
    let asked = unsafe { d.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS7, (&raw mut options).cast(), size_of_val(&options) as u32) };
    if asked.is_err() || options.MeshShaderTier == D3D12_MESH_SHADER_TIER_NOT_SUPPORTED {
        return;
    }
    // (0, 1, 0, 0, 0, 2 and again; the fourth word counts.)
    let writes = "RWStructuredBuffer<uint> o : register(u0); [numthreads(1, 1, 1)] void main() { uint n = o[3]; o[3] = n + 1; o[0] = (n % 3) * (n % 2); o[1] = 1; o[2] = 1; }";
    let draws = "RWStructuredBuffer<uint> o : register(u0); struct V { float4 p : SV_Position; }; [numthreads(1, 1, 1)] [outputtopology(\"triangle\")] \
                 void main(out vertices V v[3], out indices uint3 t[1]) { SetMeshOutputCounts(3, 1); v[0].p = v[1].p = v[2].p = float4(2, 2, 0, 1); t[0] = uint3(0, 1, 2); uint was; InterlockedAdd(o[0], 1, was); }";
    let (Some(writes), Some(draws)) = (compiled("cs_6_5", writes), compiled("ms_6_5", draws)) else { return };
    let root = signature(d);
    /// A pipeline as a stream of its parts, each at a pointer's alignment.
    #[repr(C, align(8))]
    struct Part<T>(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE, T);
    #[repr(C)]
    struct Stream(Part<*mut std::ffi::c_void>, Part<D3D12_SHADER_BYTECODE>);
    let code = |code: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() };
    // SAFETY: plain creations and lists of our own, run to their end.
    unsafe {
        let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC { pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())), CS: code(&writes), ..Default::default() };
        let writes: ID3D12PipelineState = d.CreateComputePipelineState(&desc).unwrap();
        std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
        let mut stream = Stream(Part(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE, root.as_raw()), Part(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS, code(&draws)));
        let desc = D3D12_PIPELINE_STATE_STREAM_DESC { SizeInBytes: size_of::<Stream>(), pPipelineStateSubobjectStream: (&raw mut stream).cast() };
        let draws: ID3D12PipelineState = d.cast::<ID3D12Device2>().unwrap().CreatePipelineState(&desc).unwrap();
        let argument = D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH_MESH, ..Default::default() };
        let desc = D3D12_COMMAND_SIGNATURE_DESC { ByteStride: 12, NumArgumentDescs: 1, pArgumentDescs: &argument, NodeMask: 0 };
        let mut calls: Option<ID3D12CommandSignature> = None;
        d.CreateCommandSignature(&desc, None, &mut calls).unwrap();
        let calls = calls.unwrap();
        let wait = |l: &ID3D12GraphicsCommandList7, sync: [D3D12_BARRIER_SYNC; 2], access: [D3D12_BARRIER_ACCESS; 2]| {
            let all = D3D12_GLOBAL_BARRIER { SyncBefore: sync[0], SyncAfter: sync[1], AccessBefore: access[0], AccessAfter: access[1] };
            l.Barrier(&[D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &all } }]);
        };
        let full = ([D3D12_BARRIER_SYNC_ALL; 2], [D3D12_BARRIER_ACCESS_COMMON; 2]);
        let said = (
            [D3D12_BARRIER_SYNC_COMPUTE_SHADING, D3D12_BARRIER_SYNC(D3D12_BARRIER_SYNC_EXECUTE_INDIRECT.0 | D3D12_BARRIER_SYNC_COMPUTE_SHADING.0)],
            [D3D12_BARRIER_ACCESS_UNORDERED_ACCESS, D3D12_BARRIER_ACCESS(D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT.0 | D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0)],
        );
        for (name, (sync, access)) in [("everything", full), ("what the engine says", said)] {
            let numbers = committed(d, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
            let drawn = committed(d, D3D12_HEAP_TYPE_DEFAULT, u64::from(DRAWS) * 4, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
            gpu.write_buffer(&numbers, 0, &[0; 256]);
            gpu.write_buffer(&drawn, 0, &vec![0; DRAWS as usize * 4]);
            gpu.run(|l| {
                l.SetComputeRootSignature(&root);
                l.SetGraphicsRootSignature(&root);
                for i in 0..u64::from(DRAWS) {
                    l.SetPipelineState(&writes);
                    l.SetComputeRootUnorderedAccessView(0, numbers.GetGPUVirtualAddress());
                    l.Dispatch(1, 1, 1);
                    wait(l, sync, access);
                    l.SetPipelineState(&draws);
                    l.SetGraphicsRootUnorderedAccessView(0, drawn.GetGPUVirtualAddress() + 4 * i);
                    l.ExecuteIndirect(&calls, 1, &numbers, 0, &numbers, 0);
                    // (Before the numbers are written anew.)
                    wait(l, full.0, full.1);
                }
            });
            let got: Vec<u32> = gpu.read_buffer(&drawn, 0, u64::from(DRAWS) * 4).chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
            let wrong: Vec<_> = got.iter().enumerate().filter(|&(i, &n)| n != (i as u32 % 3) * (i as u32 % 2)).take(8).collect();
            assert!(wrong.is_empty(), "behind a wait for {name}: draw and groups {wrong:?}");
        }
    }
}

/// The same for a dispatch, which `XIAOHU_NATIVE_PC_EMPTY_DISPATCH=1` leans on: as many groups run as without the count.
#[test]
fn a_dispatch_counts_itself_by_what_was_written_last_in_the_same_list() {
    const CALLS: u32 = 600;
    let Some(gpu) = Gpu::get() else { return };
    let d = &gpu.device;
    // (Groups in x: 0, 1, 0, 3, 0, 5 and again; two in y. The fourth word counts.)
    let writes = "RWStructuredBuffer<uint> o : register(u0); [numthreads(1, 1, 1)] void main() { uint n = o[3]; o[3] = n + 1; o[0] = (n % 6) * (n % 2); o[1] = 2; o[2] = 1; }";
    let works = "RWStructuredBuffer<uint> o : register(u0); [numthreads(1, 1, 1)] void main() { uint was; InterlockedAdd(o[0], 1, was); }";
    let (Some(writes), Some(works)) = (compiled("cs_6_5", writes), compiled("cs_6_5", works)) else { return };
    let root = signature(d);
    // SAFETY: plain creations and lists of our own, run to their end.
    unsafe {
        let made = |code: &[u8]| -> ID3D12PipelineState {
            let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            let state = d.CreateComputePipelineState(&desc).unwrap();
            std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
            state
        };
        let (writes, works) = (made(&writes), made(&works));
        let argument = D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH, ..Default::default() };
        let desc = D3D12_COMMAND_SIGNATURE_DESC { ByteStride: 12, NumArgumentDescs: 1, pArgumentDescs: &argument, NodeMask: 0 };
        let mut calls: Option<ID3D12CommandSignature> = None;
        d.CreateCommandSignature(&desc, None, &mut calls).unwrap();
        let calls = calls.unwrap();
        let numbers = committed(d, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let ran = committed(d, D3D12_HEAP_TYPE_DEFAULT, u64::from(CALLS) * 4, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        gpu.write_buffer(&numbers, 0, &[0; 256]);
        gpu.write_buffer(&ran, 0, &vec![0; CALLS as usize * 4]);
        gpu.run(|l| {
            let wait = || {
                let all = D3D12_GLOBAL_BARRIER {
                    SyncBefore: D3D12_BARRIER_SYNC_ALL,
                    SyncAfter: D3D12_BARRIER_SYNC_ALL,
                    AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
                    AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
                };
                l.Barrier(&[D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &all } }]);
            };
            l.SetComputeRootSignature(&root);
            for i in 0..u64::from(CALLS) {
                l.SetPipelineState(&writes);
                l.SetComputeRootUnorderedAccessView(0, numbers.GetGPUVirtualAddress());
                l.Dispatch(1, 1, 1);
                wait();
                l.SetPipelineState(&works);
                l.SetComputeRootUnorderedAccessView(0, ran.GetGPUVirtualAddress() + 4 * i);
                l.ExecuteIndirect(&calls, 1, &numbers, 0, &numbers, 0);
                wait();
            }
        });
        let got: Vec<u32> = gpu.read_buffer(&ran, 0, u64::from(CALLS) * 4).chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        let wrong: Vec<_> = got.iter().enumerate().filter(|&(i, &n)| n != 2 * (i as u32 % 6) * (i as u32 % 2)).take(8).collect();
        assert!(wrong.is_empty(), "call and groups {wrong:?}");
    }
}
