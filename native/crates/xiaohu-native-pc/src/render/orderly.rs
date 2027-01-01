//! Copies on a queue of our own that only copies, where one of them wants another before it to be over.
//!
//! On most cards a barrier in the list says so. AMD's driver for Windows stops the card for good at such a barrier on a queue that only copies
//! (0x887A0006, seen in our classic engine, which leaves it out there): the list ends in that place instead, and what comes behind goes to the queue
//! with a call of its own. Direct3D has everything that one call sent over and flushed before the next begins.
//!
//! `XIAOHU_NATIVE_COPY_BARRIERS`: `1` takes the barrier on every card, `0` on none.
use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use crate::d3d::err;

/// Whether a barrier stands in the list.
fn chosen(radeon: bool, wine: bool, asked: Option<bool>) -> bool {
    asked.unwrap_or(!radeon || wine)
}

fn by_barrier() -> bool {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    let asked = *ASKED.get_or_init(|| match std::env::var("XIAOHU_NATIVE_COPY_BARRIERS").ok()?.trim() {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    });
    chosen(super::card::radeon().is_some(), crate::panels::on_wine(), asked)
}

/// What one flight of copies is recorded with: the memory of its lists, and those, of which the last one used is open.
pub(super) struct Lists {
    allocator: ID3D12CommandAllocator,
    all: Vec<ID3D12GraphicsCommandList7>,
    /// How many of them are this flight's.
    used: usize,
    barrier: bool,
    /// The kind of queue they are for: one that only copies, but for [`Self::of`].
    kind: D3D12_COMMAND_LIST_TYPE,
    /// Why this flight must not be sent.
    fault: Option<String>,
}

/// So many lists are kept from flight to flight. (One with many copies over others takes many, and few have any.)
const KEPT: usize = 16;

impl Lists {
    pub(super) fn new(device: &ID3D12Device) -> Result<Lists, String> {
        Self::made(device, by_barrier(), D3D12_COMMAND_LIST_TYPE_COPY)
    }

    /// The same for a queue of another kind, one that computes or draws, which is given copies alone all the same (`carry.rs`). Where one copy wants
    /// another over first it goes as on a queue that only copies: a list that ends is right on any queue.
    pub(super) fn of(device: &ID3D12Device, kind: D3D12_COMMAND_LIST_TYPE) -> Result<Lists, String> {
        Self::made(device, by_barrier(), kind)
    }

    fn made(device: &ID3D12Device, barrier: bool, kind: D3D12_COMMAND_LIST_TYPE) -> Result<Lists, String> {
        // SAFETY: a plain creation.
        let allocator = unsafe { device.CreateCommandAllocator(kind) }.map_err(err("memory for a list of copies"))?;
        Ok(Lists { allocator, all: vec![closed(device, kind)?], used: 0, barrier, kind, fault: None })
    }

    /// Begins a flight. The card is through with the one before.
    pub(super) fn begin(&mut self) -> Result<(), String> {
        (self.used, self.fault) = (1, None);
        self.all.truncate(KEPT);
        // SAFETY: nobody uses the list or its memory any more.
        unsafe {
            self.allocator.Reset().map_err(err("memory for a list of copies again"))?;
            self.all[0].Reset(&self.allocator, None).map_err(err("a list of copies again"))
        }
    }

    /// The list copies go into now.
    pub(super) fn list(&self) -> &ID3D12GraphicsCommandList7 {
        &self.all[self.used.max(1) - 1]
    }

    /// Whether [`Self::order`] is but a barrier. Else it costs a call, and who knows that nothing before it matters leaves it out.
    pub(super) fn cheap(&self) -> bool {
        self.barrier
    }

    /// What was copied so far is over before what is copied from here on. (`reads`: that reads it, else it writes over it.) `false`: there is no list to go
    /// on with. Nothing more may be recorded then, and [`Self::end`] says why.
    #[must_use]
    pub(super) fn order(&mut self, reads: bool) -> bool {
        if self.barrier {
            let after = if reads { D3D12_BARRIER_ACCESS_COPY_SOURCE } else { D3D12_BARRIER_ACCESS_COPY_DEST };
            let all = [D3D12_GLOBAL_BARRIER {
                SyncBefore: D3D12_BARRIER_SYNC_COPY,
                SyncAfter: D3D12_BARRIER_SYNC_COPY,
                AccessBefore: D3D12_BARRIER_ACCESS_COPY_DEST,
                AccessAfter: after,
            }];
            let group = D3D12_BARRIER_GROUP {
                Type: D3D12_BARRIER_TYPE_GLOBAL,
                NumBarriers: 1,
                Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: all.as_ptr() },
            };
            // SAFETY: one barrier, which lives for the call.
            unsafe { self.list().Barrier(&[group]) };
        } else if self.fault.is_none()
            && let Err(why) = self.cut()
        {
            self.fault = Some(why);
        }
        self.fault.is_none()
    }

    /// The open list ends, and another goes on in the same memory.
    fn cut(&mut self) -> Result<(), String> {
        // (The next one first: without it the open one stays open, and takes what still comes.)
        if self.all.len() == self.used {
            let mut device: Option<ID3D12Device> = None;
            // SAFETY: a plain question.
            unsafe { self.allocator.GetDevice(&mut device) }.map_err(err("the device of a list of copies"))?;
            self.all.push(closed(&device.ok_or("a list of copies without a device")?, self.kind)?);
        }
        // SAFETY: a list of our own, open since `begin` or the last cut; the next one is closed, and its last flight is over.
        unsafe {
            self.list().Close().map_err(err("a list of copies"))?;
            self.all[self.used].Reset(&self.allocator, None).map_err(err("another list of copies"))?;
        }
        self.used += 1;
        Ok(())
    }

    /// Nothing more is copied in this flight. An error: it must not be sent.
    pub(super) fn end(&mut self) -> Result<(), String> {
        // (Which list is open then, if one is, nobody knows. Whoever hears of it lets them all go.)
        if let Some(why) = self.fault.take() {
            return Err(why);
        }
        // SAFETY: the list that is open.
        unsafe { self.list().Close() }.map_err(err("a list of copies"))
    }

    /// The flight's lists, each of which wants a call of its own, in their order.
    fn calls(&self) -> Result<Vec<ID3D12CommandList>, String> {
        self.all[..self.used].iter().map(|l| l.cast().map_err(err("a list of copies"))).collect()
    }

    /// Sends what [`Self::end`] ended to `queue`. An error: nothing was sent.
    ///
    /// # Safety
    /// What the lists name lives until the queue is through with them, and so does this.
    pub(super) unsafe fn send(&self, queue: &ID3D12CommandQueue) -> Result<(), String> {
        for list in self.calls()? {
            // SAFETY: the caller's; a closed list.
            unsafe { queue.ExecuteCommandLists(&[Some(list)]) };
        }
        Ok(())
    }
}

fn closed(device: &ID3D12Device, kind: D3D12_COMMAND_LIST_TYPE) -> Result<ID3D12GraphicsCommandList7, String> {
    let device: ID3D12Device4 = device.cast().map_err(err("a device that makes closed lists"))?;
    // SAFETY: a plain creation.
    unsafe { device.CreateCommandList1(0, kind, D3D12_COMMAND_LIST_FLAG_NONE) }.map_err(err("a list of copies"))
}

#[cfg(test)]
mod tests {
    use super::super::testgpu::{Gpu, committed};
    use super::*;

    #[test]
    fn amds_cards_under_windows_alone_go_without_the_barrier() {
        assert_eq!([(false, false), (false, true), (true, true), (true, false)].map(|(radeon, wine)| chosen(radeon, wine, None)), [true, true, true, false]);
        for (radeon, wine) in [(false, false), (true, false), (true, true)] {
            assert_eq!([Some(true), Some(false)].map(|asked| chosen(radeon, wine, asked)), [true, false], "{radeon} {wine}");
        }
    }

    /// Without another list the flight ends where it is, and one that took many lists does not keep them all.
    #[test]
    fn a_flight_without_another_list_goes_no_further() {
        let Some(gpu) = Gpu::get() else { return };
        let mut lists = Lists::made(&gpu.device, false, D3D12_COMMAND_LIST_TYPE_COPY).unwrap();
        lists.begin().unwrap();
        assert!((0..2 * KEPT).all(|_| lists.order(false)));
        assert!(lists.end().is_ok() && lists.all.len() == 2 * KEPT + 1);
        lists.begin().unwrap();
        assert_eq!((lists.all.len(), lists.used), (KEPT, 1));
        lists.fault = Some("no memory".into());
        assert!(!lists.order(false) && !lists.order(true) && lists.used == 1);
        assert_eq!(lists.end(), Err("no memory".into()));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Both ways: what lies over another copy wins, and what reads one finds it. Twice, as lists are used again.
    #[test]
    fn copies_in_an_order_come_out_in_it() {
        in_their_order(D3D12_COMMAND_LIST_TYPE_COPY);
    }

    /// The same on a queue that computes and on one that draws (`XIAOHU_NATIVE_RADEON_CARRY_QUEUE`): the lists are of the queue's kind, the copies the same.
    #[test]
    fn copies_in_an_order_come_out_in_it_on_other_queues() {
        in_their_order(D3D12_COMMAND_LIST_TYPE_COMPUTE);
        in_their_order(D3D12_COMMAND_LIST_TYPE_DIRECT);
    }

    fn in_their_order(kind: D3D12_COMMAND_LIST_TYPE) {
        let Some(gpu) = Gpu::get() else { return };
        const BYTES: u64 = 4 << 20;
        let from = committed(&gpu.device, D3D12_HEAP_TYPE_UPLOAD, 3 * BYTES, D3D12_RESOURCE_FLAG_NONE);
        let mut cpu = std::ptr::null_mut();
        // SAFETY: a buffer of `3 * BYTES`, mapped for the test.
        unsafe {
            from.Map(0, None, Some(&mut cpu)).unwrap();
            (0..3u32).for_each(|n| std::slice::from_raw_parts_mut(cpu.cast::<u32>().add(n as usize * (BYTES / 4) as usize), (BYTES / 4) as usize).fill(n + 1));
        }
        let to = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, BYTES, D3D12_RESOURCE_FLAG_NONE);
        let back = committed(&gpu.device, D3D12_HEAP_TYPE_READBACK, BYTES, D3D12_RESOURCE_FLAG_NONE);
        // SAFETY: plain creations.
        let (queue, fence): (ID3D12CommandQueue, ID3D12Fence) = unsafe {
            let desc = D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() };
            (gpu.device.CreateCommandQueue(&desc).unwrap(), gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap())
        };
        let mut turn = 0;
        for barrier in [true, false] {
            let mut lists = Lists::made(&gpu.device, barrier, kind).unwrap();
            for _ in 0..2 {
                lists.begin().unwrap();
                // SAFETY: inside the buffers, which live until the card is through.
                unsafe {
                    for n in 0..3 {
                        assert!(n == 0 || lists.order(false));
                        lists.list().CopyBufferRegion(&to, 0, &from, n * BYTES, BYTES);
                    }
                    assert!(lists.order(true));
                    lists.list().CopyBufferRegion(&back, 0, &to, 0, BYTES);
                    lists.end().unwrap();
                    assert_eq!(lists.calls().unwrap().len(), if barrier { 1 } else { 4 });
                    lists.send(&queue).unwrap();
                    turn += 1;
                    queue.Signal(&fence, turn).unwrap();
                    fence.SetEventOnCompletion(turn, Default::default()).unwrap();
                    gpu.device.GetDeviceRemovedReason().unwrap();
                    let mut there = std::ptr::null_mut();
                    back.Map(0, None, Some(&mut there)).unwrap();
                    let words = std::slice::from_raw_parts(there.cast::<u32>(), (BYTES / 4) as usize);
                    assert!(words.iter().all(|&w| w == 3), "barrier {barrier}, a queue of kind {}", kind.0);
                    back.Unmap(0, None);
                }
            }
        }
    }
}
