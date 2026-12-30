//! Fallback empty top-level acceleration structure with one distant triangle (`XIAOHU_NATIVE_RT_EMPTY_FAR=1`, off by default).
//!
//! Where the engine traces rays against a structure nobody built yet, a 0-instance top-level acceleration structure is valid by specification,
//! but Radeon cards under Windows (RX 6000 / 7000) have been observed to hang walking a 0-instance structure shortly after entering the world.
//! With one opaque triangle ten thousand kilometres away (mask `0xff`), traversal takes the normal BVH path and every ray still misses.
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R32G32B32_FLOAT, DXGI_FORMAT_UNKNOWN};

use super::*;

const SWITCH: &str = "XIAOHU_NATIVE_RT_EMPTY_FAR";

/// How far out the triangle lies on each axis, in metres. Below 2^24, so corners a metre apart stay distinct in f32.
const FAR: f32 = 1.0e7;
const TRIANGLE: [f32; 9] = [FAR, -FAR, FAR, FAR + 1.0, -FAR, FAR, FAR, -FAR, FAR + 1.0];
/// Where the instance descriptor sits behind the three vertices, and total upload bytes.
const INSTANCE_AT: usize = 64;
const BYTES: usize = INSTANCE_AT + size_of::<D3D12_RAYTRACING_INSTANCE_DESC>();
const _: () = assert!(size_of::<[f32; 9]>() <= INSTANCE_AT);

fn wanted_for(asked: Option<&str>, radeon: Option<Radeon>, wine: bool) -> bool {
    match asked.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "yes") => radeon.is_some() && !wine,
        Some("all") => true,
        _ => false,
    }
}

/// Whether the empty top-level structure should contain the distant triangle on this card.
pub(super) fn far(radeon: Option<Radeon>) -> bool {
    wanted_for(std::env::var(SWITCH).ok().as_deref(), radeon, crate::panels::on_wine())
}

/// The single instance: identity transform, full ray mask `0xff` so every ray walks it normally.
fn instance(bottom: u64) -> D3D12_RAYTRACING_INSTANCE_DESC {
    D3D12_RAYTRACING_INSTANCE_DESC {
        Transform: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
        _bitfield1: 0xff << 24,
        _bitfield2: 0,
        AccelerationStructure: bottom,
    }
}

/// The distant triangle's bottom-level structure and upload buffer used to build the empty top-level structure.
pub(super) struct Far {
    from: Mapped,
    geometry: [D3D12_RAYTRACING_GEOMETRY_DESC; 1],
    bottom: u64,
    scratch: ID3D12Resource,
}

impl Far {
    pub(super) fn new(device: &ID3D12Device, own: &ID3D12Device5, structures: &Field) -> Result<Far, String> {
        let from = Mapped::new(device, BYTES as u64)?;
        let geometry = [D3D12_RAYTRACING_GEOMETRY_DESC {
            Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
            Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
            Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                    Transform3x4: 0,
                    IndexFormat: DXGI_FORMAT_UNKNOWN,
                    VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                    IndexCount: 0,
                    VertexCount: 3,
                    IndexBuffer: 0,
                    VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: from.va, StrideInBytes: 12 },
                },
            },
        }];
        let [bytes, notes, _] = ask(own, &inputs(BOTTOM, FAST_TRACE, 1, 0, &geometry));
        let (bottom, scratch) = (structures.va + structures.take(bytes)?, own_buffer(device, notes)?);
        // SAFETY: `from` owns `BYTES` bytes; `TRIANGLE` fits before `INSTANCE_AT` and the instance fits within `BYTES`.
        unsafe {
            std::ptr::copy_nonoverlapping(TRIANGLE.as_ptr().cast::<u8>(), from.cpu as *mut u8, size_of_val(&TRIANGLE));
            ((from.cpu + INSTANCE_AT) as *mut D3D12_RAYTRACING_INSTANCE_DESC).write_unaligned(instance(bottom));
        }
        Ok(Far { from, geometry, bottom, scratch })
    }

    /// Top-level build inputs referencing the single distant-triangle instance.
    pub(super) fn top(&self) -> D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        inputs(TOP, FAST_TRACE, 1, self.from.va + INSTANCE_AT as u64, &[])
    }

    /// Records the bottom-level structure build and barrier before the top-level build.
    ///
    /// # Safety
    /// `list` is open for recording and `self` remains alive until execution completes.
    pub(super) unsafe fn build(&self, list: &ID3D12GraphicsCommandList7) {
        let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: self.bottom,
            Inputs: inputs(BOTTOM, FAST_TRACE, 1, 0, &self.geometry),
            SourceAccelerationStructureData: 0,
            // SAFETY: `self.scratch` is a live buffer owned by `self`.
            ScratchAccelerationStructureData: unsafe { self.scratch.GetGPUVirtualAddress() },
        };
        // SAFETY: caller guarantees `list` is open and `self` outlives GPU execution.
        unsafe { list.BuildRaytracingAccelerationStructure(&desc, None) };
        barrier(list);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn far_empty_tlas_switch_is_off_by_default_and_gates_radeon() {
        if std::env::var_os(SWITCH).is_none() {
            assert!(!far(Some(Radeon::Rdna3)));
        }
        assert!(!wanted_for(None, Some(Radeon::Rdna2), false));
        assert!(!wanted_for(Some("0"), Some(Radeon::Rdna2), false));
        assert!(wanted_for(Some("1"), Some(Radeon::Rdna2), false));
        assert!(wanted_for(Some("on"), Some(Radeon::Rdna3), false));
        assert!(wanted_for(Some("1"), Some(Radeon::Later), false));
        assert!(!wanted_for(Some("1"), Some(Radeon::Rdna3), true), "Wine is excluded for =1");
        assert!(!wanted_for(Some("1"), None, false), "non-AMD is excluded for =1");
        assert!(wanted_for(Some("all"), None, true), "=all enables on any card");
    }

    #[test]
    fn the_triangle_is_out_of_reach_and_has_an_area() {
        assert!(TRIANGLE.iter().all(|v| v.abs() >= 1.0e6));
        let edge = |i: usize| [0, 1, 2].map(|n| TRIANGLE[3 * i + n] - TRIANGLE[n]);
        assert_eq!((edge(1), edge(2)), ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]));
        let one = instance(0x1234_5600);
        assert_eq!((one._bitfield1 >> 24, one._bitfield2, one.AccelerationStructure), (0xff, 0, 0x1234_5600));
    }
}
