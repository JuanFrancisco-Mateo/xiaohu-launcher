//! Times for people: what the kinds of barriers cost on this card (a measurement, not a test of anything).
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::pipelines::tests::compiled;
use super::testgpu::{Gpu, committed};

const EACH: u32 = 400;

pub(super) fn signature(device: &ID3D12Device) -> ID3D12RootSignature {
    let p = |kind, register| D3D12_ROOT_PARAMETER {
        ParameterType: kind,
        Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: register, RegisterSpace: 0 } },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let all = [p(D3D12_ROOT_PARAMETER_TYPE_UAV, 0)];
    let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 1, pParameters: all.as_ptr(), ..Default::default() };
    let mut blob: Option<ID3DBlob> = None;
    // SAFETY: the description lives for the call; the blob is read while it is held.
    unsafe {
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
        let blob = blob.unwrap();
        device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize())).unwrap()
    }
}

fn texture(device: &ID3D12Device, format: DXGI_FORMAT, flags: D3D12_RESOURCE_FLAGS) -> ID3D12Resource {
    let desc = D3D12_RESOURCE_DESC1 {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: 2560,
        Height: 1440,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: flags,
        ..Default::default()
    };
    let mut r: Option<ID3D12Resource> = None;
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let device: ID3D12Device10 = windows::core::Interface::cast(device).unwrap();
    // SAFETY: a plain creation.
    unsafe { device.CreateCommittedResource3(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT_COMMON, None, None, None, &mut r) }.unwrap();
    r.unwrap()
}

type Way = (D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS, D3D12_BARRIER_LAYOUT);

/// Several textures in one call, with a barrier for everything or without.
fn some(list: &ID3D12GraphicsCommandList7, from: Way, to: Way, textures: &[ID3D12Resource], global: bool) {
    let g = D3D12_GLOBAL_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC_ALL,
        SyncAfter: D3D12_BARRIER_SYNC_ALL,
        AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
        AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
    };
    let of = |t: &ID3D12Resource| D3D12_TEXTURE_BARRIER {
        SyncBefore: from.0,
        SyncAfter: to.0,
        AccessBefore: from.1,
        AccessAfter: to.1,
        LayoutBefore: from.2,
        LayoutAfter: to.2,
        // SAFETY: lent for the call.
        pResource: unsafe { std::mem::transmute_copy(t) },
        Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() },
        Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
    };
    let these: Vec<_> = textures.iter().map(of).collect();
    let mut groups = Vec::new();
    if global {
        groups.push(D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &g } });
    }
    let (kind, n) = (D3D12_BARRIER_TYPE_TEXTURE, these.len() as u32);
    groups.push(D3D12_BARRIER_GROUP { Type: kind, NumBarriers: n, Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: these.as_ptr() } });
    // SAFETY: the descriptions live for the call.
    unsafe { list.Barrier(&groups) };
}

fn all(list: &ID3D12GraphicsCommandList7, from: Way, to: Way, texture: Option<&ID3D12Resource>, global: bool) {
    let g = D3D12_GLOBAL_BARRIER { SyncBefore: from.0, SyncAfter: to.0, AccessBefore: from.1, AccessAfter: to.1 };
    let t = texture.map(|t| D3D12_TEXTURE_BARRIER {
        SyncBefore: from.0,
        SyncAfter: to.0,
        AccessBefore: from.1,
        AccessAfter: to.1,
        LayoutBefore: from.2,
        LayoutAfter: to.2,
        // SAFETY: lent for the call.
        pResource: unsafe { std::mem::transmute_copy(t) },
        Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() },
        Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
    });
    let mut groups = Vec::new();
    if global {
        groups.push(D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &g } });
    }
    if let Some(t) = &t {
        groups.push(D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_TEXTURE, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: t } });
    }
    // SAFETY: the descriptions live for the call.
    unsafe { list.Barrier(&groups) };
}

#[test]
#[ignore = "a measurement"]
fn what_barriers_cost() {
    let Some(gpu) = Gpu::get() else { return };
    let d = &gpu.device;
    let Some(code) = compiled(
        "cs_6_6",
        "RWStructuredBuffer<uint> o : register(u0); [numthreads(8, 8, 1)] void main(uint3 i : SV_DispatchThreadID) { uint v = i.x * 3 + i.y; [loop] for (uint n = 0; n < 24; n++) v = v * 1664525 + 1013904223; o[(i.x + i.y * 64) & 4095] = v; }",
    ) else {
        return;
    };
    let root = signature(d);
    // SAFETY: plain creations and lists of our own, run to their end; every barrier says what the texture is.
    unsafe {
        let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
            ..Default::default()
        };
        let pso: ID3D12PipelineState = d.CreateComputePipelineState(&desc).unwrap();
        std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
        let buffer = committed(d, D3D12_HEAP_TYPE_DEFAULT, 65536, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let written = texture(d, DXGI_FORMAT_R16G16B16A16_FLOAT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let target = texture(d, DXGI_FORMAT_R16G16B16A16_FLOAT, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET);
        let depth = texture(d, DXGI_FORMAT_D32_FLOAT, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL);
        let heap = |kind| -> ID3D12DescriptorHeap { d.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: 1, ..Default::default() }).unwrap() };
        let (rtv, dsv) = (heap(D3D12_DESCRIPTOR_HEAP_TYPE_RTV), heap(D3D12_DESCRIPTOR_HEAP_TYPE_DSV));
        let (rtv_at, dsv_at) = (rtv.GetCPUDescriptorHandleForHeapStart(), dsv.GetCPUDescriptorHandleForHeapStart());
        d.CreateRenderTargetView(&target, None, rtv_at);
        d.CreateDepthStencilView(&depth, None, dsv_at);
        let mut queries: Option<ID3D12QueryHeap> = None;
        d.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut queries).unwrap();
        let queries = queries.unwrap();
        let times = committed(d, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE);
        let rate = gpu.queue.GetTimestampFrequency().unwrap() as f64;

        use D3D12_BARRIER_ACCESS_COMMON as ANY;
        use D3D12_BARRIER_LAYOUT_COMMON as HOME;
        use D3D12_BARRIER_SYNC_ALL as ALL;
        const CS: D3D12_BARRIER_SYNC = D3D12_BARRIER_SYNC_COMPUTE_SHADING;
        const UAV: D3D12_BARRIER_ACCESS = D3D12_BARRIER_ACCESS_UNORDERED_ACCESS;
        const SRV: D3D12_BARRIER_ACCESS = D3D12_BARRIER_ACCESS_SHADER_RESOURCE;
        let both = D3D12_BARRIER_ACCESS(UAV.0 | SRV.0);
        let most = D3D12_BARRIER_ACCESS(UAV.0 | SRV.0 | D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT.0 | D3D12_BARRIER_ACCESS_CONSTANT_BUFFER.0);
        let shading = D3D12_BARRIER_SYNC(D3D12_BARRIER_SYNC_ALL_SHADING.0 | D3D12_BARRIER_SYNC_EXECUTE_INDIRECT.0);
        const WRITTEN: D3D12_BARRIER_LAYOUT = D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS;
        const READ: D3D12_BARRIER_LAYOUT = D3D12_BARRIER_LAYOUT_SHADER_RESOURCE;
        let nothing = |_: &ID3D12GraphicsCommandList7| {};
        let six: Vec<ID3D12Resource> = (0..6).map(|_| texture(d, DXGI_FORMAT_R8G8B8A8_UNORM, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET)).collect();
        let clears = D3D12_BARRIER_SYNC(D3D12_BARRIER_SYNC_ALL_SHADING.0 | D3D12_BARRIER_SYNC_CLEAR_UNORDERED_ACCESS_VIEW.0);
        const ANYONE: Way = (D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_ACCESS_COMMON, D3D12_BARRIER_LAYOUT_COMMON);
        const RT: Way = (D3D12_BARRIER_SYNC_RENDER_TARGET, D3D12_BARRIER_ACCESS_RENDER_TARGET, D3D12_BARRIER_LAYOUT_RENDER_TARGET);
        let z = D3D12_BARRIER_ACCESS_DEPTH_STENCIL_WRITE;
        let zs: Way = (D3D12_BARRIER_SYNC_DEPTH_STENCIL, z, D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_WRITE);
        let readers: Way = (
            D3D12_BARRIER_SYNC(D3D12_BARRIER_SYNC_ALL_SHADING.0 | D3D12_BARRIER_SYNC_COPY.0),
            D3D12_BARRIER_ACCESS(SRV.0 | D3D12_BARRIER_ACCESS_COPY_SOURCE.0 | D3D12_BARRIER_ACCESS_COPY_DEST.0),
            HOME,
        );
        let ways: Vec<(&str, Box<dyn Fn(&ID3D12GraphicsCommandList7)>)> = vec![
            ("nothing between", Box::new(nothing)),
            ("everything for everything (ours today)", Box::new(|l| all(l, (ALL, ANY, HOME), (ALL, ANY, HOME), None, true))),
            ("compute writes for compute", Box::new(move |l| all(l, (CS, UAV, HOME), (CS, both, HOME), None, true))),
            ("compute writes for compute, all it reads", Box::new(move |l| all(l, (CS, UAV, HOME), (CS, most, HOME), None, true))),
            ("compute writes for all shading and indirect", Box::new(move |l| all(l, (CS, UAV, HOME), (shading, most, HOME), None, true))),
            ("all shading's writes for all shading and indirect", Box::new(move |l| all(l, (D3D12_BARRIER_SYNC_ALL_SHADING, UAV, HOME), (shading, most, HOME), None, true))),
            ("all shading's writes for everything", Box::new(move |l| all(l, (D3D12_BARRIER_SYNC_ALL_SHADING, UAV, HOME), (ALL, ANY, HOME), None, true))),
            ("a legacy barrier for writes", Box::new(|l| {
                let b = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
                l.ResourceBarrier(&[b]);
            })),
            ("a texture written and home again (ours today, two)", Box::new({
                let w = written.clone();
                move |l| {
                    all(l, (ALL, ANY, HOME), (ALL, ANY, WRITTEN), Some(&w), true);
                    all(l, (ALL, ANY, WRITTEN), (ALL, ANY, HOME), Some(&w), true);
                }
            })),
            ("a texture written and read, exactly (two)", Box::new({
                let w = written.clone();
                move |l| {
                    all(l, (CS, SRV, READ), (CS, UAV, WRITTEN), Some(&w), false);
                    all(l, (CS, UAV, WRITTEN), (CS, SRV, READ), Some(&w), false);
                }
            })),
            ("  the same, home for read", Box::new({
                let w = written.clone();
                move |l| {
                    all(l, (CS, SRV, HOME), (CS, UAV, WRITTEN), Some(&w), false);
                    all(l, (CS, UAV, WRITTEN), (CS, SRV, HOME), Some(&w), false);
                }
            })),
            ("  the same, home for read, any access", Box::new({
                let w = written.clone();
                move |l| {
                    all(l, (CS, ANY, HOME), (CS, UAV, WRITTEN), Some(&w), false);
                    all(l, (CS, UAV, WRITTEN), (CS, ANY, HOME), Some(&w), false);
                }
            })),
            ("  the same, exact layouts, waits for everything", Box::new({
                let w = written.clone();
                move |l| {
                    all(l, (ALL, SRV, READ), (ALL, UAV, WRITTEN), Some(&w), false);
                    all(l, (ALL, UAV, WRITTEN), (ALL, SRV, READ), Some(&w), false);
                }
            })),
            ("  the same, exact layouts, any access, everything", Box::new({
                let w = written.clone();
                move |l| {
                    all(l, (ALL, ANY, READ), (ALL, ANY, WRITTEN), Some(&w), false);
                    all(l, (ALL, ANY, WRITTEN), (ALL, ANY, READ), Some(&w), false);
                }
            })),
            ("  the same, direct queue's layouts, all shading", Box::new({
                let w = written.clone();
                let s = D3D12_BARRIER_SYNC_ALL_SHADING;
                let (r, u) = (D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_SHADER_RESOURCE, D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_UNORDERED_ACCESS);
                move |l| {
                    all(l, (s, SRV, r), (s, UAV, u), Some(&w), false);
                    all(l, (s, UAV, u), (s, SRV, r), Some(&w), false);
                }
            })),
            ("  the same, general read, all shading and copies", Box::new({
                let w = written.clone();
                let s = D3D12_BARRIER_SYNC(D3D12_BARRIER_SYNC_ALL_SHADING.0 | D3D12_BARRIER_SYNC_COPY.0);
                let a = D3D12_BARRIER_ACCESS(SRV.0 | D3D12_BARRIER_ACCESS_COPY_SOURCE.0);
                let r = D3D12_BARRIER_LAYOUT_GENERIC_READ;
                move |l| {
                    all(l, (s, a, r), (CS, UAV, WRITTEN), Some(&w), false);
                    all(l, (CS, UAV, WRITTEN), (s, a, r), Some(&w), false);
                }
            })),
            ("a target and home again (ours today, two)", Box::new({
                let t = target.clone();
                move |l| {
                    all(l, (ALL, ANY, HOME), (ALL, ANY, D3D12_BARRIER_LAYOUT_RENDER_TARGET), Some(&t), true);
                    all(l, (ALL, ANY, D3D12_BARRIER_LAYOUT_RENDER_TARGET), (ALL, ANY, HOME), Some(&t), true);
                }
            })),
            ("a target and read, exactly (two)", Box::new({
                let t = target.clone();
                let ps = D3D12_BARRIER_SYNC_PIXEL_SHADING;
                move |l| {
                    all(l, (ps, SRV, READ), (D3D12_BARRIER_SYNC_RENDER_TARGET, D3D12_BARRIER_ACCESS_RENDER_TARGET, D3D12_BARRIER_LAYOUT_RENDER_TARGET), Some(&t), false);
                    all(l, (D3D12_BARRIER_SYNC_RENDER_TARGET, D3D12_BARRIER_ACCESS_RENDER_TARGET, D3D12_BARRIER_LAYOUT_RENDER_TARGET), (ps, SRV, READ), Some(&t), false);
                }
            })),
            ("  the same, home for read", Box::new({
                let t = target.clone();
                let ps = D3D12_BARRIER_SYNC_PIXEL_SHADING;
                const RT: Way = (D3D12_BARRIER_SYNC_RENDER_TARGET, D3D12_BARRIER_ACCESS_RENDER_TARGET, D3D12_BARRIER_LAYOUT_RENDER_TARGET);
                move |l| {
                    all(l, (ps, SRV, HOME), RT, Some(&t), false);
                    all(l, RT, (ps, SRV, HOME), Some(&t), false);
                }
            })),
            ("  the same, home, any access, everything", Box::new({
                let t = target.clone();
                const RT: Way = (D3D12_BARRIER_SYNC_RENDER_TARGET, D3D12_BARRIER_ACCESS_RENDER_TARGET, D3D12_BARRIER_LAYOUT_RENDER_TARGET);
                move |l| {
                    all(l, (ALL, ANY, HOME), RT, Some(&t), false);
                    all(l, RT, (ALL, ANY, HOME), Some(&t), false);
                }
            })),
            ("NEW written: exact there, anyone at home, with the one for everything (two)", Box::new({
                let w = [written.clone()];
                move |l| {
                    some(l, ANYONE, (clears, UAV, WRITTEN), &w, true);
                    some(l, (clears, UAV, WRITTEN), ANYONE, &w, true);
                }
            })),
            ("NEW written: the same without the one for everything", Box::new({
                let w = [written.clone()];
                move |l| {
                    some(l, ANYONE, (clears, UAV, WRITTEN), &w, false);
                    some(l, (clears, UAV, WRITTEN), ANYONE, &w, false);
                }
            })),
            ("NEW written: readers and copies at home, without", Box::new({
                let w = [written.clone()];
                move |l| {
                    some(l, readers, (clears, UAV, WRITTEN), &w, false);
                    some(l, (clears, UAV, WRITTEN), readers, &w, false);
                }
            })),
            ("six targets, ours today (two)", Box::new({
                let t = six.clone();
                move |l| {
                    some(l, ANYONE, (ALL, ANY, D3D12_BARRIER_LAYOUT_RENDER_TARGET), &t, true);
                    some(l, (ALL, ANY, D3D12_BARRIER_LAYOUT_RENDER_TARGET), ANYONE, &t, true);
                }
            })),
            ("NEW six targets, with the one for everything", Box::new({
                let t = six.clone();
                move |l| {
                    some(l, ANYONE, RT, &t, true);
                    some(l, RT, ANYONE, &t, true);
                }
            })),
            ("NEW six targets, without", Box::new({
                let t = six.clone();
                move |l| {
                    some(l, ANYONE, RT, &t, false);
                    some(l, RT, ANYONE, &t, false);
                }
            })),
            ("NEW depth, with the one for everything (two)", Box::new({
                let t = [depth.clone()];
                move |l| {
                    some(l, ANYONE, zs, &t, true);
                    some(l, zs, ANYONE, &t, true);
                }
            })),
            ("NEW depth, without", Box::new({
                let t = [depth.clone()];
                move |l| {
                    some(l, ANYONE, zs, &t, false);
                    some(l, zs, ANYONE, &t, false);
                }
            })),
            ("depth and home again (ours today, two)", Box::new({
                let t = depth.clone();
                move |l| {
                    all(l, (ALL, ANY, HOME), (ALL, ANY, D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_WRITE), Some(&t), true);
                    all(l, (ALL, ANY, D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_WRITE), (ALL, ANY, HOME), Some(&t), true);
                }
            })),
        ];
        // The exact ways begin and end in another layout than home.
        let around = |l: &ID3D12GraphicsCommandList7, name: &str, there: bool| {
            let (t, other) = if name.starts_with("a texture written and read") || name.contains("exact layouts") {
                (&written, READ)
            } else if name.contains("direct queue") {
                (&written, D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_SHADER_RESOURCE)
            } else if name.contains("general read") {
                (&written, D3D12_BARRIER_LAYOUT_GENERIC_READ)
            } else if name.starts_with("a target and read") {
                (&target, READ)
            } else {
                return;
            };
            let (from, to) = if there { (HOME, other) } else { (other, HOME) };
            all(l, (ALL, ANY, from), (ALL, ANY, to), Some(t), false);
        };
        for (what, groups) in [("one small group each", [1u32, 1]), ("64x64 groups each", [64, 64])] {
            println!("{EACH} dispatches of {what}:");
            let mut bare = 0.0;
            for (name, way) in &ways {
                let mut least = f64::MAX;
                for _ in 0..5 {
                    gpu.run(|l| {
                        around(l, name, true);
                        l.SetComputeRootSignature(&root);
                        l.SetPipelineState(&pso);
                        l.SetComputeRootUnorderedAccessView(0, buffer.GetGPUVirtualAddress());
                        all(l, (ALL, ANY, HOME), (ALL, ANY, HOME), None, true);
                        l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                        for _ in 0..EACH {
                            way(l);
                            l.Dispatch(groups[0], groups[1], 1);
                        }
                        l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                        around(l, name, false);
                        l.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &times, 0);
                    });
                    let t: Vec<u64> = gpu.read_buffer(&times, 0, 16).chunks(8).map(|b| u64::from_le_bytes(b.try_into().unwrap())).collect();
                    least = least.min((t[1] - t[0]) as f64 / rate * 1e6 / f64::from(EACH));
                }
                if bare == 0.0 {
                    bare = least;
                }
                println!("  {least:7.2} us ({:+6.2})  {name}", least - bare);
            }
        }
    }
    let said = gpu.complaints();
    println!("{} complaints{}", said.len(), said.first().map_or(String::new(), |s| format!(": {s}")));
}

/// What the clock of our lists costs the card (`work.rs`): each list takes the time where it begins and behind its last wait, and has both copied for the
/// processor. Here pieces of work stand for the lists, with a wait for everything between them as at a list's end. In the log of a player some 87 lists a frame.
#[test]
#[ignore = "a measurement"]
fn what_our_clock_costs() {
    let Some(gpu) = Gpu::get() else { return };
    let d = &gpu.device;
    let Some(code) = compiled("cs_6_0", "RWStructuredBuffer<uint> o : register(u0); [numthreads(8, 8, 1)] void main(uint3 i : SV_DispatchThreadID) { o[i.x & 1023] = i.y; }") else {
        return;
    };
    let root = signature(d);
    // SAFETY: plain creations and lists of our own, run to their end; the query places and the answers have room for each piece.
    unsafe {
        let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
            ..Default::default()
        };
        let pso: ID3D12PipelineState = d.CreateComputePipelineState(&desc).unwrap();
        std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
        let buffer = committed(d, D3D12_HEAP_TYPE_DEFAULT, 65536, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let heap = |count| {
            let mut queries: Option<ID3D12QueryHeap> = None;
            d.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: count, NodeMask: 0 }, &mut queries).unwrap();
            queries.unwrap()
        };
        let (around, each) = (heap(2), heap(2 * EACH));
        let times = committed(d, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE);
        let answers = committed(d, D3D12_HEAP_TYPE_READBACK, 16 * u64::from(EACH), D3D12_RESOURCE_FLAG_NONE);
        let rate = gpu.queue.GetTimestampFrequency().unwrap() as f64;
        let wait = D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC_ALL,
            SyncAfter: D3D12_BARRIER_SYNC_ALL,
            AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
            AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
        };
        let waits = [D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &wait } }];
        // Whether the times are taken, copied for each, or copied for all at the end.
        let ways = [("no clock", [false; 3]), ("two times each", [true, false, false]), ("two times each, copied for each (ours)", [true, true, false]), ("two times each, copied for all behind the last", [true, false, true])];
        for groups in [1u32, 64, 256] {
            println!("{EACH} pieces of {groups}x{groups} groups, with a wait behind each:");
            let mut least = [f64::MAX; 4];
            // (By turns, so that the card's clock is the same for all.)
            for _ in 0..20 {
                for ((_, [clock, copies, last]), least) in ways.iter().zip(&mut least) {
                    gpu.run(|l| {
                        l.SetComputeRootSignature(&root);
                        l.SetPipelineState(&pso);
                        l.SetComputeRootUnorderedAccessView(0, buffer.GetGPUVirtualAddress());
                        l.Barrier(&waits);
                        l.EndQuery(&around, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                        for i in 0..EACH {
                            if *clock {
                                l.EndQuery(&each, D3D12_QUERY_TYPE_TIMESTAMP, 2 * i);
                            }
                            l.Dispatch(groups, groups, 1);
                            l.Barrier(&waits);
                            if *clock {
                                l.EndQuery(&each, D3D12_QUERY_TYPE_TIMESTAMP, 2 * i + 1);
                            }
                            if *copies {
                                l.ResolveQueryData(&each, D3D12_QUERY_TYPE_TIMESTAMP, 2 * i, 2, &answers, 16 * u64::from(i));
                            }
                        }
                        if *last {
                            l.ResolveQueryData(&each, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2 * EACH, &answers, 0);
                        }
                        l.EndQuery(&around, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                        l.ResolveQueryData(&around, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &times, 0);
                    });
                    let t: Vec<u64> = gpu.read_buffer(&times, 0, 16).chunks(8).map(|b| u64::from_le_bytes(b.try_into().unwrap())).collect();
                    *least = least.min((t[1] - t[0]) as f64 / rate * 1e6 / f64::from(EACH));
                }
            }
            for ((name, _), us) in ways.iter().zip(least) {
                println!("  {us:7.3} us ({:+6.3}; for 87 lists {:+6.3} ms)  {name}", us - least[0], (us - least[0]) * 0.087);
            }
        }
    }
    let said = gpu.complaints();
    println!("{} complaints{}", said.len(), said.first().map_or(String::new(), |s| format!(": {s}")));
}

/// What a target or a depth texture loses where it rests between being drawn into and being read. A card keeps such textures packed, and a layout that
/// everybody may use on every queue (`COMMON`, our home) can mean that it unpacks them first and reads them whole: on some of AMD's cards perhaps, and
/// nobody has measured it. Here each is cleared, drawn into in many places, taken to where it rests, read from end to end, and taken back, all with the
/// same waits. What differs between the lines is the layout alone.
#[test]
#[ignore = "a measurement"]
fn what_home_costs() {
    const TIMES: u32 = 40;
    let Some(gpu) = Gpu::get() else { return };
    let d = &gpu.device;
    let Some(code) = compiled(
        "cs_6_6",
        "RWStructuredBuffer<uint> o : register(u0); [numthreads(8, 8, 1)] void main(uint3 i : SV_DispatchThreadID) { Texture2D<float4> t = ResourceDescriptorHeap[0]; if (t.Load(int3(i.xy, 0)).x > 7.0) o[0] = i.x; }",
    ) else {
        return;
    };
    let p = [D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
        Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 } },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    }];
    let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 1, pParameters: p.as_ptr(), Flags: D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED, ..Default::default() };
    // SAFETY: plain creations and lists of our own, run to their end; every barrier says what the texture is.
    unsafe {
        let mut blob: Option<ID3DBlob> = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
        let blob = blob.unwrap();
        let root: ID3D12RootSignature = d.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize())).unwrap();
        let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
            ..Default::default()
        };
        let pso: ID3D12PipelineState = d.CreateComputePipelineState(&desc).unwrap();
        std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
        let heap = |kind, flags| -> ID3D12DescriptorHeap { d.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: 1, Flags: flags, NodeMask: 0 }).unwrap() };
        let buffer = committed(d, D3D12_HEAP_TYPE_DEFAULT, 65536, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let mut queries: Option<ID3D12QueryHeap> = None;
        d.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut queries).unwrap();
        let queries = queries.unwrap();
        let times = committed(d, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE);
        let rate = gpu.queue.GetTimestampFrequency().unwrap() as f64;
        // Pieces of other colours all over: neither one colour nor noise.
        let pieces: Vec<RECT> = (0..256).map(|i| (i * 367 % 2480, i * 211 % 1400)).map(|(x, y)| RECT { left: x, top: y, right: x + 70, bottom: y + 37 }).collect();
        let rests = [
            ("COMMON (our home)", D3D12_BARRIER_LAYOUT_COMMON),
            ("SHADER_RESOURCE", D3D12_BARRIER_LAYOUT_SHADER_RESOURCE),
            ("GENERIC_READ", D3D12_BARRIER_LAYOUT_GENERIC_READ),
            ("DIRECT_QUEUE_COMMON", D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COMMON),
            ("DIRECT_QUEUE_SHADER_RESOURCE", D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_SHADER_RESOURCE),
            ("DIRECT_QUEUE_GENERIC_READ", D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_GENERIC_READ),
        ];
        let kinds = [
            ("a target of 8 bits", DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, false),
            ("a target of 11 and 10 bits", DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R11G11B10_FLOAT, false),
            ("a target of 16 bits", DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, false),
            ("depth", DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_R32_FLOAT, true),
        ];
        for (kind, format, seen, deep) in kinds {
            let t = texture(d, format, if deep { D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL } else { D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET });
            let views = heap(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE);
            let own = heap(if deep { D3D12_DESCRIPTOR_HEAP_TYPE_DSV } else { D3D12_DESCRIPTOR_HEAP_TYPE_RTV }, D3D12_DESCRIPTOR_HEAP_FLAG_NONE);
            let at = own.GetCPUDescriptorHandleForHeapStart();
            let read = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: seen,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
            };
            d.CreateShaderResourceView(&t, Some(&read), views.GetCPUDescriptorHandleForHeapStart());
            if deep {
                let view = D3D12_DEPTH_STENCIL_VIEW_DESC { Format: DXGI_FORMAT_D32_FLOAT, ViewDimension: D3D12_DSV_DIMENSION_TEXTURE2D, ..Default::default() };
                d.CreateDepthStencilView(&t, Some(&view), at);
            } else {
                d.CreateRenderTargetView(&t, None, at);
            }
            let drawn: Way = if deep {
                (D3D12_BARRIER_SYNC_DEPTH_STENCIL, D3D12_BARRIER_ACCESS_DEPTH_STENCIL_WRITE, D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_WRITE)
            } else {
                (D3D12_BARRIER_SYNC_RENDER_TARGET, D3D12_BARRIER_ACCESS_RENDER_TARGET, D3D12_BARRIER_LAYOUT_RENDER_TARGET)
            };
            let anyone: Way = (D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_ACCESS_COMMON, D3D12_BARRIER_LAYOUT_COMMON);
            println!("{kind}, 2560x1440: drawn into, at rest, read, and back:");
            let mut home = 0.0;
            for (name, rest) in rests {
                let resting: Way = (D3D12_BARRIER_SYNC_COMPUTE_SHADING, D3D12_BARRIER_ACCESS_SHADER_RESOURCE, rest);
                let mut least = f64::MAX;
                for _ in 0..5 {
                    gpu.run(|l| {
                        all(l, anyone, drawn, Some(&t), false);
                        l.SetDescriptorHeaps(&[Some(views.clone())]);
                        l.SetComputeRootSignature(&root);
                        l.SetPipelineState(&pso);
                        l.SetComputeRootUnorderedAccessView(0, buffer.GetGPUVirtualAddress());
                        l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                        for n in 0..TIMES {
                            let shade = |i: usize| ((i as u32 * 29 + n * 13) % 251) as f32 / 251.0;
                            for (i, piece) in std::iter::once(None).chain(pieces.iter().map(Some)).enumerate() {
                                let where_to = piece.map(std::slice::from_ref);
                                if deep {
                                    l.ClearDepthStencilView(at, D3D12_CLEAR_FLAG_DEPTH, shade(i), 0, where_to);
                                } else {
                                    l.ClearRenderTargetView(at, &[shade(i), shade(i + 1), shade(i + 2), 1.0], where_to);
                                }
                            }
                            all(l, drawn, resting, Some(&t), false);
                            l.Dispatch(2560 / 8, 1440 / 8, 1);
                            all(l, resting, drawn, Some(&t), false);
                        }
                        l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                        all(l, drawn, anyone, Some(&t), false);
                        l.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &times, 0);
                    });
                    let ticks: Vec<u64> = gpu.read_buffer(&times, 0, 16).chunks(8).map(|b| u64::from_le_bytes(b.try_into().unwrap())).collect();
                    least = least.min((ticks[1] - ticks[0]) as f64 / rate * 1e6 / f64::from(TIMES));
                }
                if home == 0.0 {
                    home = least;
                }
                println!("  {least:8.1} us ({:+7.1})  {name}", least - home);
            }
        }
    }
    let said = gpu.complaints();
    println!("{} complaints{}", said.len(), said.first().map_or(String::new(), |s| format!(": {s}")));
}

/// The same question for what shaders write: a program writes a texture from end to end, it goes to where it rests, another program reads it, and it goes
/// back. The first line is what we have, the second with `XIAOHU_NATIVE_PC_RENDER_NEAR=1` (for a texture that is a target, too), the third with
/// `XIAOHU_NATIVE_PC_RENDER_NEAR_WRITTEN=1`. The same waits in all three.
#[test]
#[ignore = "a measurement"]
fn what_writing_costs() {
    const TIMES: u32 = 40;
    let Some(gpu) = Gpu::get() else { return };
    let d = &gpu.device;
    // (Pieces of one colour of 16x8 texels: neither one colour all over nor noise.)
    let writes = "cbuffer C : register(b0) { uint n; }; [numthreads(8, 8, 1)] void main(uint3 i : SV_DispatchThreadID) { RWTexture2D<float4> t = ResourceDescriptorHeap[1]; uint v = (i.x / 16) * 367 + (i.y / 8) * 211 + n * 13; t[i.xy] = float4(v % 251, v % 241, v % 239, 251) / 251.0; }";
    let reads = "RWStructuredBuffer<uint> o : register(u0); [numthreads(8, 8, 1)] void main(uint3 i : SV_DispatchThreadID) { Texture2D<float4> t = ResourceDescriptorHeap[0]; if (t.Load(int3(i.xy, 0)).x > 7.0) o[0] = i.x; }";
    let (Some(writes), Some(reads)) = (compiled("cs_6_6", writes), compiled("cs_6_6", reads)) else { return };
    let p = [
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
            Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 } },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 1 } },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
    ];
    let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 2, pParameters: p.as_ptr(), Flags: D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED, ..Default::default() };
    // SAFETY: plain creations and lists of our own, run to their end; every barrier says what the texture is.
    unsafe {
        let mut blob: Option<ID3DBlob> = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
        let blob = blob.unwrap();
        let root: ID3D12RootSignature = d.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize())).unwrap();
        let [writes, reads] = [&writes, &reads].map(|code| {
            let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            let pso: ID3D12PipelineState = d.CreateComputePipelineState(&desc).unwrap();
            std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
            pso
        });
        let buffer = committed(d, D3D12_HEAP_TYPE_DEFAULT, 65536, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let mut queries: Option<ID3D12QueryHeap> = None;
        d.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut queries).unwrap();
        let queries = queries.unwrap();
        let times = committed(d, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE);
        let rate = gpu.queue.GetTimestampFrequency().unwrap() as f64;
        let ways = [
            ("COMMON, UNORDERED_ACCESS (ours)", D3D12_BARRIER_LAYOUT_COMMON, D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS),
            ("DIRECT_QUEUE_COMMON, UNORDERED_ACCESS", D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COMMON, D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS),
            ("DIRECT_QUEUE_COMMON, DIRECT_QUEUE_UNORDERED_ACCESS", D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COMMON, D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_UNORDERED_ACCESS),
        ];
        let anyone: Way = (D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_ACCESS_COMMON, D3D12_BARRIER_LAYOUT_COMMON);
        for (name, format) in [("8 bits", DXGI_FORMAT_R8G8B8A8_UNORM), ("11 and 10 bits", DXGI_FORMAT_R11G11B10_FLOAT), ("16 bits", DXGI_FORMAT_R16G16B16A16_FLOAT)] {
            for target in [false, true] {
                let also = if target { D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET } else { D3D12_RESOURCE_FLAG_NONE };
                let t = texture(d, format, D3D12_RESOURCE_FLAGS(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0 | also.0));
                let views: ID3D12DescriptorHeap = d
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                        NumDescriptors: 2,
                        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                        NodeMask: 0,
                    })
                    .unwrap();
                let first = views.GetCPUDescriptorHandleForHeapStart();
                let step = d.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
                d.CreateShaderResourceView(&t, None, first);
                d.CreateUnorderedAccessView(&t, None, None, D3D12_CPU_DESCRIPTOR_HANDLE { ptr: first.ptr + step });
                println!("{name}, 2560x1440, {}: written, at rest, read, and back:", if target { "a target too" } else { "for shaders alone" });
                let mut ours = 0.0;
                for (way, rest, written) in ways {
                    let writing: Way = (D3D12_BARRIER_SYNC_COMPUTE_SHADING, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS, written);
                    let resting: Way = (D3D12_BARRIER_SYNC_COMPUTE_SHADING, D3D12_BARRIER_ACCESS_SHADER_RESOURCE, rest);
                    let mut least = f64::MAX;
                    for _ in 0..5 {
                        gpu.run(|l| {
                            all(l, anyone, writing, Some(&t), false);
                            l.SetDescriptorHeaps(&[Some(views.clone())]);
                            l.SetComputeRootSignature(&root);
                            l.SetComputeRootUnorderedAccessView(0, buffer.GetGPUVirtualAddress());
                            l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                            for n in 0..TIMES {
                                l.SetComputeRoot32BitConstant(1, n, 0);
                                l.SetPipelineState(&writes);
                                l.Dispatch(2560 / 8, 1440 / 8, 1);
                                all(l, writing, resting, Some(&t), false);
                                l.SetPipelineState(&reads);
                                l.Dispatch(2560 / 8, 1440 / 8, 1);
                                all(l, resting, writing, Some(&t), false);
                            }
                            l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                            all(l, writing, anyone, Some(&t), false);
                            l.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &times, 0);
                        });
                        let ticks: Vec<u64> = gpu.read_buffer(&times, 0, 16).chunks(8).map(|b| u64::from_le_bytes(b.try_into().unwrap())).collect();
                        least = least.min((ticks[1] - ticks[0]) as f64 / rate * 1e6 / f64::from(TIMES));
                    }
                    if ours == 0.0 {
                        ours = least;
                    }
                    println!("  {least:8.1} us ({:+7.1})  {way}", least - ours);
                }
            }
        }
    }
    let said = gpu.complaints();
    println!("{} complaints{}", said.len(), said.first().map_or(String::new(), |s| format!(": {s}")));
}
