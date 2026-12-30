//! What stands for constants, raw bytes and what shaders write where nobody bound anything ([`Unbound`]).
//!
//! On every card it is one buffer of 1 MiB. Two things of it are not as Direct3D wants them. A view given by its address has no end: the converter sends an
//! offset out of all bounds to 64 bytes less than 2 GiB behind the beginning, which is somebody else's memory then, or nobody's, and a Radeon may stop for
//! good at an address that is nobody's. And a program that writes there writes into a buffer that was not made for it, where the next one reads its noughts.
//!
//! With `XIAOHU_NATIVE_RADEON_UNBOUND=1` a Radeon gets two stretches of 4 GiB of addresses, as far as 32 bits reach, each with one tile of memory behind
//! all of it: one of noughts, which nobody writes, and one for what is written. So there is memory wherever a program looks. (`RX9000_NOTHING` has no memory
//! there at all, which Direct3D allows as well; an RX 9070 XT hung with that and three more things on, and which of them it was nobody knows.) Off by
//! itself: no Radeon has run it.
use windows::Win32::Graphics::Direct3D12::*;

use super::careful;
use super::space::buffer_desc;
use super::views::Mapped;
use crate::d3d::err;

const BYTES: u64 = 4 << 30;
const TILE: u64 = 64 << 10;

/// Addresses that all show the same tile.
struct Window {
    buffer: ID3D12Resource,
    va: u64,
    /// (A buffer of this kind does not keep what it shows.)
    _heap: ID3D12Heap,
}

pub(super) struct Unbound {
    /// For what is read.
    pub(super) va: u64,
    /// For what a program may write.
    pub(super) written: u64,
    _plain: Option<Mapped>,
    _windows: Option<[Window; 2]>,
}

// SAFETY: D3D12 objects are free-threaded, the rest numbers.
unsafe impl Send for Unbound {}
// SAFETY: as above.
unsafe impl Sync for Unbound {}

fn wanted(radeon: bool, asked: impl FnOnce() -> bool) -> bool {
    radeon && asked()
}

impl Unbound {
    /// `plain`: what every other card has. It stops no start that a card has no such windows.
    pub(super) fn new(device: &ID3D12Device, plain: impl FnOnce() -> Result<Mapped, String>) -> Result<Unbound, String> {
        if wanted(super::card::radeon().is_some(), || xiaohu_native_core::switch::on("XIAOHU_NATIVE_RADEON_UNBOUND")) {
            match windows(device) {
                Ok(windows) => {
                    tracing::info!("PC renderer: what nobody bound has memory as far as a program can look (XIAOHU_NATIVE_RADEON_UNBOUND)");
                    windows.iter().for_each(|w| careful::lies(w.va, BYTES, careful::NOTHING, 0));
                    return Ok(Unbound { va: windows[0].va, written: windows[1].va, _plain: None, _windows: Some(windows) });
                }
                Err(why) => tracing::warn!("PC renderer: what nobody bound is as on other cards: {why}"),
            }
        }
        let plain = plain()?;
        Ok(Unbound { va: plain.va, written: plain.va, _plain: Some(plain), _windows: None })
    }
}

/// For what is read, and for what is written. The memory is there when this returns.
fn windows(device: &ID3D12Device) -> Result<[Window; 2], String> {
    // SAFETY: plain creations; the queue is through before it goes.
    unsafe {
        let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COPY, ..Default::default() };
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&desc).map_err(err("a queue for what nobody bound"))?;
        let both = [window(device, &queue)?, window(device, &queue)?];
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(err("a fence"))?;
        queue.Signal(&fence, 1).map_err(err("a signal"))?;
        // (Without an event the call returns when it has come so far.)
        fence.SetEventOnCompletion(1, Default::default()).map_err(err("a wait"))?;
        device.GetDeviceRemovedReason().map_err(err("the card, after what nobody bound"))?;
        Ok(both)
    }
}

fn window(device: &ID3D12Device, queue: &ID3D12CommandQueue) -> Result<Window, String> {
    let desc = buffer_desc(BYTES, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
    // (New memory is noughts unless somebody says that it need not be.)
    let of_heap = D3D12_HEAP_DESC {
        SizeInBytes: TILE,
        Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
        Alignment: D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT.into(),
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    };
    let (mut heap, mut buffer): (Option<ID3D12Heap>, Option<ID3D12Resource>) = (None, None);
    // SAFETY: plain creations and a query; the arrays live for the call, and both objects are kept by who gets them.
    unsafe {
        device.CreateHeap(&of_heap, &mut heap).map_err(err("a tile for what nobody bound"))?;
        device.CreateReservedResource(&desc, D3D12_RESOURCE_STATE_COMMON, None, &mut buffer).map_err(err("addresses for what nobody bound"))?;
        let (Some(heap), Some(buffer)) = (heap, buffer) else { return Err("nothing for what nobody bound".into()) };
        super::card::stays(device, &heap, false);
        let tiles = (BYTES / TILE) as u32;
        let (to, size) = (D3D12_TILED_RESOURCE_COORDINATE::default(), D3D12_TILE_REGION_SIZE { NumTiles: tiles, ..Default::default() });
        let (again, first) = (D3D12_TILE_RANGE_FLAG_REUSE_SINGLE_TILE, 0u32);
        queue.UpdateTileMappings(&buffer, 1, Some(&to), Some(&size), &heap, 1, Some(&again), Some(&first), Some(&tiles), D3D12_TILE_MAPPING_FLAG_NONE);
        Ok(Window { va: buffer.GetGPUVirtualAddress(), buffer, _heap: heap })
    }
}

#[cfg(test)]
mod tests {
    use super::super::testgpu::Gpu;
    use super::*;

    #[test]
    fn no_other_makers_card_is_asked() {
        assert!(!wanted(false, || unreachable!("nobody looks at the switch then")));
        assert_eq!([true, false].map(|asked| wanted(true, || asked)), [true, false]);
    }

    #[test]
    fn what_nobody_bound_has_memory_as_far_as_a_program_looks() {
        let Some(gpu) = Gpu::get() else { return };
        let [read, written] = windows(&gpu.device).expect("two windows");
        assert!(read.va != 0 && written.va != 0 && read.va != written.va);
        gpu.write_buffer(&written.buffer, 5 * TILE + 16, &[7; 16]);
        assert_eq!(gpu.read_buffer(&written.buffer, BYTES - TILE + 16, 16), [7; 16], "one tile, everywhere");
        // (The second is where the converter sends an offset out of all bounds.)
        for at in [0, 0x7fff_ffc0, BYTES - 64] {
            assert_eq!(gpu.read_buffer(&read.buffer, at, 64), [0; 64], "{at:#x}");
        }
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }

    #[test]
    fn without_a_radeon_it_is_the_buffer_every_card_has() {
        let Some(gpu) = Gpu::get() else { return };
        if super::super::card::radeon().is_some() {
            return;
        }
        let made = Unbound::new(&gpu.device, || Mapped::new(&gpu.device, 1 << 20)).expect("a buffer");
        assert!(made.va == made.written && made._windows.is_none() && made._plain.is_some_and(|plain| plain.va == made.va));
    }
}
