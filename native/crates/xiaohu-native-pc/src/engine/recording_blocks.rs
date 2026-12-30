//! Expands the title's recording constant-buffer block pool from 32 to 128
//! blocks, behind `XIAOHU_NATIVE_PC_RECORDING_BLOCKS=1` (off by default).
//!
//! With 6 to 8 recording threads and long jobs such as lighting started ahead
//! of their ring order, the console's 32-block pool can run dry while earlier
//! jobs are still open, stalling other recording threads. Adding 96 spare
//! blocks removes that pool starvation while keeping the title's own sharing
//! logic intact.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

const SWITCH: &str = "XIAOHU_NATIVE_PC_RECORDING_BLOCKS";

const SHARE_CALL: usize = 0x43C_3A45;
const SHARE: usize = 0x7D_1550;
const SPARE: usize = 0x9C3_D7EC;
const BLOCKS_READ: usize = 0x5C5_FF62;
/// `mov eax, dword ptr [rip + 0x4CE39AC]` (`+0xA94_3914`).
const BLOCKS_READER: [u8; 6] = [0x8B, 0x05, 0xAC, 0x39, 0xCE, 0x04];
const BLOCKS: usize = 0xA94_3914;
const BUILT_BLOCKS: u32 = 32;
const MORE_BLOCKS: u32 = 96;

struct Title {
    base: usize,
    share: extern "win64" fn(u32, u32),
}

static TITLE: OnceLock<Title> = OnceLock::new();

const fn call_bytes(at: usize, target: usize) -> [u8; 5] {
    let disp = (target as isize - (at as isize + 5)) as i32;
    let [a, b, c, d] = disp.to_le_bytes();
    [0xE8, a, b, c, d]
}

extern "win64" fn share(blocks: u32, workers: u32) {
    let title = TITLE.get().unwrap();
    // (Somebody may have written another number over ours meanwhile: then there are no more blocks than it says, and none are given out.)
    let ours = blocks == BUILT_BLOCKS + MORE_BLOCKS;
    (title.share)(if ours { BUILT_BLOCKS } else { blocks }, workers);
    if !ours {
        tracing::warn!("the engine: it has {blocks} recording blocks, not ours: left as they are ({SWITCH})");
        return;
    }
    // SAFETY: `SPARE` is the title's atomic spare-block counter verified at install time.
    unsafe { AtomicU32::from_ptr((title.base + SPARE) as *mut u32) }
        .fetch_add(MORE_BLOCKS, Ordering::Relaxed);
}

/// # Safety
/// `base` is the mapped title image and no title thread is running yet.
pub(super) unsafe fn install(base: usize) {
    if !xiaohu_native_core::switch::on(SWITCH) {
        return;
    }
    // SAFETY: by contract, `base` is the mapped retail image.
    let reader = unsafe { ((base + BLOCKS_READ) as *const [u8; 6]).read() };
    let blocks = (base + BLOCKS) as *mut u32;
    if reader != BLOCKS_READER || unsafe { blocks.read() } != 0 {
        tracing::warn!("the engine: {SWITCH}: recording block instructions differ, left as it is");
        return;
    }
    let title = Title {
        base,
        // SAFETY: `SHARE` is the retail call target checked below by `call_site`.
        share: unsafe { std::mem::transmute::<usize, extern "win64" fn(u32, u32)>(base + SHARE) },
    };
    if TITLE.set(title).is_err() {
        return;
    }
    let expected = call_bytes(SHARE_CALL, SHARE);
    // SAFETY: `blocks` is the title's zero-initialized block-count global.
    unsafe { blocks.write(BUILT_BLOCKS + MORE_BLOCKS) };
    // SAFETY: `SHARE_CALL` is verified against `expected` before patching.
    match unsafe {
        xiaohu_native_loader::call_site(base + SHARE_CALL, &expected, share as *const () as usize)
    } {
        Ok(()) => {
            tracing::info!(
                "the engine: recording constant blocks raised from {} to {} ({SWITCH}=0: not)",
                BUILT_BLOCKS,
                BUILT_BLOCKS + MORE_BLOCKS,
            );
        }
        Err(e) => {
            // SAFETY: restore the original zero value on failure.
            unsafe { blocks.write(0) };
            tracing::warn!("the engine: without {SWITCH}: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_reader_targets_blocks_global() {
        let disp = i32::from_le_bytes([
            BLOCKS_READER[2],
            BLOCKS_READER[3],
            BLOCKS_READER[4],
            BLOCKS_READER[5],
        ]);
        assert_eq!((BLOCKS_READ + 6).wrapping_add_signed(disp as isize), BLOCKS);
    }

    #[test]
    fn share_call_displacement_matches_target() {
        let bytes = call_bytes(SHARE_CALL, SHARE);
        assert_eq!(bytes[0], 0xE8);
        let disp = i32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
        assert_eq!((SHARE_CALL + 5).wrapping_add_signed(disp as isize), SHARE);
    }
}
