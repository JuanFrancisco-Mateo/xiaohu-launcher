//! The stand-in against a list that writes down what it is told.
use super::super::testgpu::Gpu;
use super::*;

/// In the place of the driver's list.
#[repr(C)]
pub(in crate::render) struct Witness {
    table: &'static Table,
    said: Mutex<Vec<String>>,
}

unsafe extern "system" fn unexpected() {
    panic!("a function nobody called");
}

fn says(list: This, what: String) {
    // SAFETY: the test's own object.
    unsafe { &*list.cast::<Witness>() }.said.lock().unwrap().push(what);
}

/// A function that says its name and its arguments.
macro_rules! said {
    ($name:ident($($arg:ident: $t:ty),*)) => {{
        unsafe extern "system" fn it(list: This, $($arg: $t),*) {
            says(list, format!(concat!(stringify!($name) $(, " {", stringify!($arg), ":?}")*), $($arg = $arg),*));
        }
        it
    }};
}

/// A function that does something else with them.
macro_rules! does {
    (|$list:ident $(, $arg:ident: $t:ty)*| $what:expr) => {{
        unsafe extern "system" fn it($list: This $(, $arg: $t)*) {
            // SAFETY (all of it): what the caller gives: arrays that are as long as it says, there for the call.
            unsafe { $what }
        }
        it
    }};
}

unsafe extern "system" fn closes(list: This) -> windows::core::HRESULT {
    says(list, "close".into());
    windows::core::HRESULT(1)
}

impl Witness {
    pub(in crate::render) fn new() -> &'static Witness {
        static TABLE: OnceLock<Table> = OnceLock::new();
        let table = TABLE.get_or_init(|| {
            // SAFETY: a table is nothing but addresses of functions.
            let mut t = unsafe { std::mem::transmute::<[usize; FUNCTIONS], Table>([unexpected as *const () as usize; FUNCTIONS]) };
            t.Barrier = does!(|list, count: u32, groups: *const D3D12_BARRIER_GROUP| {
                let all = things(groups, count).iter().map(|g| {
                    if g.Type == D3D12_BARRIER_TYPE_GLOBAL {
                        format!("memory {:?}", things(g.Anonymous.pGlobalBarriers, g.NumBarriers).iter().map(|b| b.SyncBefore.0).collect::<Vec<_>>())
                    } else {
                        format!("textures {:?}", things(g.Anonymous.pTextureBarriers, g.NumBarriers).iter().map(|b| b.Subresources.NumMipLevels).collect::<Vec<_>>())
                    }
                });
                says(list, format!("barriers {}", all.collect::<Vec<_>>().join(", ")))
            });
            t.base__.DispatchMesh = said!(mesh(x: u32, y: u32, z: u32));
            t.base__.base__.base__.BuildRaytracingAccelerationStructure = does!(|list, what: *const Build, asks: u32, asked: *const Asks| {
                let what = &*what;
                let of_files = what.Inputs.Type == D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL;
                let geometries: Vec<i32> =
                    if of_files { things(what.Inputs.Anonymous.pGeometryDescs, what.Inputs.NumDescs).iter().map(|g| g.Flags.0).collect() } else { Vec::new() };
                says(list, format!("build {} {} {geometries:?} {asks} {}", what.DestAccelerationStructureData, what.Inputs.NumDescs, asked.is_null()))
            });
            t.base__.base__.base__.base__.base__.base__.OMSetDepthBounds = said!(bounds(from: f32, to: f32));
            let first = &mut first!(t);
            first.SetGraphicsRoot32BitConstants = does!(|list, param: u32, count: u32, words: *const c_void, at: u32| {
                says(list, format!("words {param} {:?} {at}", things(words.cast::<u32>(), count)))
            });
            first.RSSetScissorRects = does!(|list, count: u32, all: *const RECT| {
                says(list, format!("scissors {:?}", things(all, count).iter().map(|r| r.right).collect::<Vec<_>>()))
            });
            first.IASetVertexBuffers = does!(|list, slot: u32, count: u32, all: *const D3D12_VERTEX_BUFFER_VIEW| {
                says(list, format!("vertices {slot} {:?}", things(all, count).iter().map(|v| v.BufferLocation).collect::<Vec<_>>()))
            });
            first.OMSetBlendFactor = does!(|list, to: *const f32| says(list, format!("blend {:?}", things(to, 4))));
            first.IASetIndexBuffer = does!(|list, to: *const D3D12_INDEX_BUFFER_VIEW| says(list, format!("index {:?}", to.as_ref().map(|v| (v.BufferLocation, v.SizeInBytes)))));
            first.OMSetRenderTargets = does!(|list, count: u32, colours: *const Slot, one_row: BOOL, depth: *const Slot| {
                let there = things(colours, if one_row.as_bool() { 1 } else { count });
                let there: Vec<_> = there.iter().map(|c| c.ptr).collect();
                says(list, format!("targets {count} {there:?} {} {:?}", one_row.as_bool(), depth.as_ref().map(|d| d.ptr)))
            });
            first.CopyTextureRegion = does!(|list, to: *const Place, x: u32, y: u32, z: u32, from: *const Place, part: *const D3D12_BOX| {
                let [to, from] = [to, from].map(|place| (*place).Anonymous.SubresourceIndex);
                says(list, format!("texture {to} {x} {y} {z} {from} {:?}", part.as_ref().map(|p| p.right)))
            });
            first.Dispatch = said!(dispatch(x: u32, y: u32, z: u32));
            // (What the recorder's own tests have to be told of a dispatch or draw.)
            first.SetPipelineState = said!(state(to: *mut c_void));
            first.SetComputeRootSignature = said!(signature(to: *mut c_void));
            first.SetComputeRootDescriptorTable = does!(|list, param: u32, to: D3D12_GPU_DESCRIPTOR_HANDLE| says(list, format!("table {param} {}", to.ptr)));
            first.SetComputeRootConstantBufferView = said!(constants(param: u32, to: u64));
            first.SetComputeRootShaderResourceView = said!(read(param: u32, to: u64));
            first.SetComputeRootUnorderedAccessView = said!(written(param: u32, to: u64));
            first.SetComputeRoot32BitConstants = does!(|list, param: u32, count: u32, words: *const c_void, at: u32| {
                says(list, format!("computing words {param} {:?} {at}", things(words.cast::<u32>(), count)))
            });
            first.SetGraphicsRootSignature = said!(graphics_signature(to: *mut c_void));
            first.SetGraphicsRootDescriptorTable = does!(|list, param: u32, to: D3D12_GPU_DESCRIPTOR_HANDLE| says(list, format!("graphics table {param} {}", to.ptr)));
            first.SetGraphicsRootConstantBufferView = said!(graphics_constants(param: u32, to: u64));
            first.SetGraphicsRootShaderResourceView = said!(graphics_read(param: u32, to: u64));
            first.SetGraphicsRootUnorderedAccessView = said!(graphics_written(param: u32, to: u64));
            first.IASetPrimitiveTopology = does!(|list, topo: D3D_PRIMITIVE_TOPOLOGY| says(list, format!("topology {}", topo.0)));
            first.RSSetViewports = does!(|list, count: u32, all: *const D3D12_VIEWPORT| {
                says(list, format!("viewports {:?}", things(all, count).iter().map(|v| (v.Width, v.Height)).collect::<Vec<_>>()))
            });
            first.OMSetStencilRef = said!(stencil(value: u32));
            first.DrawInstanced = said!(draw_vertices(a: u32, b: u32, c: u32, d: u32));
            first.DrawIndexedInstanced = said!(draw(a: u32, b: u32, c: u32, d: i32, e: u32));
            // Not written down: with numbers in every kind of place, some of them on the stack.
            first.ClearDepthStencilView = does!(|list, view: Slot, what: D3D12_CLEAR_FLAGS, depth: f32, stencil: u8, count: u32, rects: *const RECT| {
                says(list, format!("clear {} {} {depth} {stencil} {count} {}", view.ptr, what.0, rects.is_null()))
            });
            first.Close = closes;
            t
        });
        Box::leak(Box::new(Witness { table, said: Mutex::default() }))
    }

    fn list(&'static self) -> std::mem::ManuallyDrop<Api> {
        // SAFETY: it begins with a table of such an object; nothing that is called on it is not in there, and nobody lets go of it.
        std::mem::ManuallyDrop::new(unsafe { Api::from_raw((&raw const *self).cast_mut().cast()) })
    }

    pub(in crate::render) fn told(&self) -> Vec<String> {
        std::mem::take(&mut self.said.lock().unwrap())
    }
}

/// A desk of the test's, with nobody behind it.
pub(in crate::render) fn alone(witness: &'static Witness) -> &'static Desk {
    let desk: &'static Desk = Box::leak(Box::new(Desk::new()));
    desk.list.store(witness.list().as_raw(), Release);
    desk
}

/// Every kind of call once.
fn all_of(l: &Api) {
    let texture = |n: u32| D3D12_TEXTURE_BARRIER { Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { NumMipLevels: n, ..Default::default() }, ..Default::default() };
    let place = |n: u32| D3D12_TEXTURE_COPY_LOCATION {
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: n },
        ..Default::default()
    };
    let at = |n: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: n };
    let geometry = |n: i32| D3D12_RAYTRACING_GEOMETRY_DESC { Flags: D3D12_RAYTRACING_GEOMETRY_FLAGS(n), ..Default::default() };
    // SAFETY: a list of the test's, and arrays that live for the calls.
    unsafe {
        l.DispatchMesh(1, 2, 3);
        l.OMSetDepthBounds(0.25, 0.75);
        l.SetGraphicsRoot32BitConstants(5, 3, [7u32, 8, 9].as_ptr().cast(), 2);
        l.SetGraphicsRoot32BitConstants(6, 0, std::ptr::null(), 0);
        l.RSSetScissorRects(&[4, 5].map(|right| RECT { right, ..Default::default() }));
        l.IASetVertexBuffers(1, Some(&[11u64, 12, 13].map(|at| D3D12_VERTEX_BUFFER_VIEW { BufferLocation: at, ..Default::default() })));
        l.OMSetBlendFactor(Some(&[1.0, 0.5, 0.25, 0.0]));
        l.OMSetBlendFactor(None);
        l.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW { BufferLocation: 99, SizeInBytes: 6, ..Default::default() }));
        l.IASetIndexBuffer(None);
        l.OMSetRenderTargets(2, Some([at(21), at(22)].as_ptr()), false, Some(&at(23)));
        l.OMSetRenderTargets(0, None, false, None);
        l.OMSetRenderTargets(3, Some([at(31)].as_ptr()), true, None);
        l.CopyTextureRegion(&place(3), 1, 2, 3, &place(4), Some(&D3D12_BOX { right: 77, ..Default::default() }));
        l.CopyTextureRegion(&place(5), 0, 0, 0, &place(6), None);
        let memory = D3D12_GLOBAL_BARRIER { SyncBefore: D3D12_BARRIER_SYNC(41), ..Default::default() };
        // As many textures as fit, and one more than that.
        for count in [2, 17, 40] {
            let textures: Vec<_> = (0..count).map(texture).collect();
            let groups = [
                D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &memory } },
                D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_TEXTURE, NumBarriers: count, Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: textures.as_ptr() } },
            ];
            l.Barrier(&groups);
            l.Barrier(&groups[1..]);
        }
        // One of none, which says nothing of where they are.
        l.Barrier(&[D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_TEXTURE, NumBarriers: 0, Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: std::ptr::null() } }]);
        let geometries = [geometry(61), geometry(62)];
        let mut build = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC { DestAccelerationStructureData: 1000, ..Default::default() };
        build.Inputs.Type = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL;
        build.Inputs.DescsLayout = D3D12_ELEMENTS_LAYOUT_ARRAY;
        build.Inputs.NumDescs = 2;
        build.Inputs.Anonymous.pGeometryDescs = geometries.as_ptr();
        l.BuildRaytracingAccelerationStructure(&build, None);
        build.Inputs.Type = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL;
        build.Inputs.NumDescs = 500;
        build.Inputs.Anonymous.InstanceDescs = 0x18;
        l.BuildRaytracingAccelerationStructure(&build, None);
        l.DrawIndexedInstanced(1, 2, 3, -4, 5);
        l.ClearDepthStencilView(at(51), D3D12_CLEAR_FLAGS(3), 0.125, 9, None);
        l.Dispatch(6, 6, 6);
    }
}

#[test]
fn the_list_is_told_what_the_recorder_said() {
    let (straight, behind) = (Witness::new(), Witness::new());
    all_of(&straight.list());
    let desk = alone(behind);
    all_of(&desk.list());
    desk.settle();
    let (straight, behind) = (straight.told(), behind.told());
    assert_eq!(straight, behind);
    assert_eq!(behind.len(), 27);
    assert!(behind.contains(&"clear 51 3 0.125 9 0 true".to_string()) && behind.contains(&"build 1000 2 [61, 62] 0 true".to_string()), "{behind:?}");
}

#[test]
fn a_function_with_an_answer_has_it_from_the_list_and_everything_before_it_is_done() {
    let witness = Witness::new();
    let desk = alone(witness);
    let l = desk.list();
    // SAFETY: a list of the test's.
    unsafe {
        l.Dispatch(1, 1, 1);
        assert!(witness.told().is_empty(), "written down");
        l.Close().expect("the answer of the witness is no error");
        assert_eq!(witness.told(), ["dispatch 1 1 1", "close"]);
    }
    // Whoever has it does not count.
    drop(l.clone());
    drop(l);
    desk.settle();
}

/// Rounds and rounds of the ring, with entries of all lengths, with a scribe and without one: nothing is lost, and nothing changes its place.
#[test]
fn everything_comes_in_its_order_with_a_scribe_and_without_one() {
    for scribes in [0, 1] {
        let witness = Witness::new();
        let desk = alone(witness);
        let over = &*Box::leak(Box::new(AtomicBool::new(false)));
        let served: Vec<_> = (0..scribes)
            .map(|_| {
                std::thread::spawn(move || {
                    while !over.load(Acquire) {
                        desk.serves();
                    }
                })
            })
            .collect();
        let l = desk.list();
        let words: Vec<u32> = (0..61).collect();
        let mut wanted = Vec::new();
        for n in 0..40_000u32 {
            let some = &words[..(n * 7 % 61) as usize];
            // SAFETY: a list of the test's.
            unsafe {
                if n % 3 == 0 {
                    l.SetGraphicsRoot32BitConstants(n, some.len() as u32, some.as_ptr().cast(), 0);
                    wanted.push(format!("words {n} {some:?} 0"));
                } else {
                    l.Dispatch(n, 0, 1);
                    wanted.push(format!("dispatch {n} 0 1"));
                }
            }
            if n % 10_007 == 0 {
                // A pause in which the scribe goes to sleep.
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            if n % 1_501 == 0 {
                desk.settle();
                assert_eq!(witness.told(), std::mem::take(&mut wanted));
            }
        }
        desk.settle();
        assert_eq!(witness.told(), wanted);
        over.store(true, Release);
        served.into_iter().for_each(|s| s.join().unwrap());
    }
}

#[test]
fn the_table_is_the_apis() {
    assert_eq!(FUNCTIONS, 81);
    let desk = Desk::new();
    assert_eq!((&raw const desk.table) as usize, (&raw const desk) as usize, "what makes it an object stands first");
    let first = &first!(desk.table);
    assert_eq!(first.base__.base__.base__.base__.QueryInterface as usize, forward::<0> as *const () as usize);
    assert_eq!(first.Close as usize, forward::<9> as *const () as usize);
}

/// One of them is there for the lighting whatever the others are busy with, and nobody else gets it.
#[test]
fn one_desk_is_kept_for_the_lighting() {
    let [a, b, c] = std::array::from_fn(|_| -> &'static Desk { &*Box::leak(Box::new(Desk::new())) });
    // Nobody asked for that: the last one put back is the first to go, for the lighting too.
    assert_eq!([true, false].map(|light| which(&[a, b, c], None, light)), [Some(2); 2]);
    for all in [[a, b, c], [b, a, c], [c, b, a]] {
        let n = which(&all, Some(a), true).unwrap();
        assert!(std::ptr::eq(all[n], a));
        let n = which(&all, Some(a), false).unwrap();
        assert!(!std::ptr::eq(all[n], a));
    }
    // The lighting has it already (a list of its own behind another's): then any, if there is one. The others never get it.
    assert_eq!((which(&[b, c], Some(a), true), which(&[a], Some(a), false)), (Some(1), None));
    assert_eq!([true, false].map(|light| which(&[], Some(a), light)), [None; 2]);
}

/// The driver's own list, filled by way of a desk.
#[test]
fn the_card_does_what_was_written_down() {
    let Some(gpu) = Gpu::get() else { return };
    let buffer = |kind, state| {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: 65536,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: a plain creation.
        unsafe { gpu.device.CreateCommittedResource(&D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() }, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) }.expect("a buffer");
        made.expect("a buffer")
    };
    let (from, to) = (buffer(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ), buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST));
    let words = |of: &ID3D12Resource| {
        let mut at = std::ptr::null_mut();
        // SAFETY: a buffer the processor sees, of 64 KiB.
        unsafe {
            of.Map(0, None, Some(&mut at)).expect("mapped");
            std::slice::from_raw_parts_mut(at.cast::<u32>(), 16384)
        }
    };
    words(&from).iter_mut().enumerate().for_each(|(n, word)| *word = n as u32 * 3);
    begin(1).unwrap();
    gpu.run(|real| {
        let desk = some(real, false).expect("one that is free");
        let l = desk.list();
        // The words the other way round.
        for n in 0..16384u64 {
            // SAFETY: places in both buffers.
            unsafe { l.CopyBufferRegion(&to, n * 4, &from, (16383 - n) * 4, 4) };
        }
        desk.done();
    });
    assert!(words(&to).iter().enumerate().all(|(n, &word)| word == (16383 - n as u32) * 3));
    assert!(gpu.complaints().is_empty());
}
