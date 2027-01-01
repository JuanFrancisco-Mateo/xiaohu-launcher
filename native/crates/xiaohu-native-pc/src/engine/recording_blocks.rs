//! `XIAOHU_NATIVE_PC_RECORDING_BLOCKS=<pages>` (1 to 128; off by itself, and
//! with 0): the frames' data has so many pages more than the title's settings
//! say, for the constants its recording jobs write. With 6 to 8 recording
//! threads and long jobs such as the lighting started ahead of their ring
//! order, a job can run dry of them while earlier jobs are still open, and its
//! thread sleeps (`order.rs`, "That memory, as the program has it"). No run
//! has shown yet that a job stands for it: this is to find out.
//!
//! How the title has it (read on 31 Dec 2026):
//!
//! * The count is a setting (`+0xA943914`, beside the size of the frames'
//!   data). Every log of ours has "the frames' data (216 pages of 131072
//!   bytes" (`render/hooks.rs`, `arena`). The 32 of 256 KiB in the title's
//!   code (`+0x5C5FF4A`) are for settings that say nothing.
//! * A frame shares out four fewer than there are (`+0x43C3A32`): 212. A fifth
//!   of them and what the shares leave are spare ones, for every job; the
//!   others go by place to the first jobs that are not done.
//!
//! So the pages are added to the settings' own number once that is there, and
//! before the block is laid out: `render/hooks.rs`, `frames_laid_out`, which
//! stands in front of the function that reads the count (`+0x5C5FF62`). The
//! title shares the larger number out by its own rule, and nothing of that is
//! ours. What grows with the count by itself: the arena in the card's memory
//! (128 KiB for each page, 16 MiB for 128; `render/space.rs`), a page's
//! record (0x58 bytes, `+0x247AC20`), and one command allocator of each kind
//! for each page (`render/tokens.rs`).
//!
//! (As it was before, `=1` wrote 128 over the count at the start, where the
//! settings had not said theirs yet, and took a call of the title's to give 96
//! of them out as spare ones. The settings wrote 216 over it, so it gave the
//! title no page more; and had ours stayed, the title would have had 128 where
//! it has 216. That call is the title's own again.)

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

const SWITCH: &str = "XIAOHU_NATIVE_PC_RECORDING_BLOCKS";

/// No more pages than this are added.
const MOST: u32 = 128;
/// More pages than this the settings never say (216 in every log): what is
/// there then is no count, and nothing is added to it.
const SANE: u32 = 1024;

/// Where the title shares the pages out (a call to `+0x7D1550`).
const SHARE_CALL: usize = 0x43C_3A45;
/// `add ecx, -4` in front of that call: the title keeps four of its pages back
/// and shares out the others.
const KEEPS_BACK: (usize, [u8; 3]) = (0x43C_3A32, [0x83, 0xC1, 0xFC]);
const KEPT_BACK: u32 = 4;
// (The three bytes lie just in front of the call.)
const _: () = assert!(KEEPS_BACK.0 + KEEPS_BACK.1.len() <= SHARE_CALL && SHARE_CALL - KEEPS_BACK.0 < 0x20);
const BLOCKS_READ: usize = 0x5C5_FF62;
/// `mov eax, dword ptr [rip + 0x4CE39AC]` (`+0xA94_3914`).
const BLOCKS_READER: [u8; 6] = [0x8B, 0x05, 0xAC, 0x39, 0xCE, 0x04];
const BLOCKS: usize = 0xA94_3914;

/// How many pages are still to be added (nought: none, or they are there).
static MORE: AtomicU32 = AtomicU32::new(0);

/// How many pages the switch asks for: a number, no more than [`MOST`]. What
/// is no number asks for none, and says why.
fn asked(said: Option<&str>) -> Result<u32, String> {
    let Some(said) = said.map(str::trim).filter(|said| !said.is_empty()) else { return Ok(0) };
    match said.parse::<u32>() {
        Ok(pages) => Ok(pages.min(MOST)),
        Err(_) => Err(format!("`{said}` is no number of pages (0 to {MOST})")),
    }
}

/// What the count becomes where the settings said `had` and `more` are asked
/// for. Nothing where they said none (the title takes what its code has then)
/// or what is no count.
fn raised(had: u32, more: u32) -> Option<u32> {
    (more != 0 && (KEPT_BACK + 1..=SANE).contains(&had)).then(|| had + more)
}

/// # Safety
/// `base` is the mapped title image and no title thread is running yet.
pub(super) unsafe fn install(base: usize) {
    let more = match asked(std::env::var(SWITCH).ok().as_deref()) {
        Ok(0) => return,
        Ok(more) => more,
        Err(why) => {
            tracing::warn!("the engine: without {SWITCH}: {why}");
            return;
        }
    };
    // SAFETY: by contract, `base` is the mapped retail image.
    let (reader, keeps) = unsafe { (((base + BLOCKS_READ) as *const [u8; 6]).read(), ((base + KEEPS_BACK.0) as *const [u8; 3]).read()) };
    if reader != BLOCKS_READER || keeps != KEEPS_BACK.1 {
        tracing::warn!("the engine: {SWITCH}: recording block instructions differ, left as it is");
        return;
    }
    MORE.store(more, Relaxed);
    tracing::info!("the engine: {more} pages more are asked for the frames' data, on top of what its settings say ({SWITCH}=0: not)");
}

/// The title is about to lay the frames' data out (`render/hooks.rs`,
/// `frames_laid_out`): its settings have said how many pages, and the count
/// grows by what was asked for. Once; the log says what there is then, and
/// the renderer's line "the frames' data (… pages" says it again.
///
/// # Safety
/// `base` is the mapped title image of the build this is for, on the thread
/// that sets the frames' data up, before the title reads the count.
pub(crate) unsafe fn laid_out(base: usize) {
    let more = MORE.swap(0, Relaxed);
    if more == 0 {
        return;
    }
    let blocks = (base + BLOCKS) as *mut u32;
    // SAFETY: the title's count of pages, checked at install time to be where its code reads it; only this thread uses it while it sets things up.
    let had = unsafe { blocks.read() };
    match raised(had, more) {
        Some(now) => {
            // SAFETY: as above.
            unsafe { blocks.write(now) };
            tracing::info!(
                "the engine: the frames' data gets {now} pages, {more} more than its settings' {had}; a frame shares out {} ({SWITCH}=0: not)",
                now - KEPT_BACK
            );
        }
        None => tracing::warn!("the engine: its settings say {had} pages for the frames' data, which is no number to add to: left as it is ({SWITCH})"),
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
    fn nothing_is_added_by_itself_and_no_more_than_128() {
        // No word, an empty one, nought: none.
        assert_eq!([asked(None), asked(Some("")), asked(Some(" ")), asked(Some("0"))].map(Result::ok), [Some(0); 4]);
        // The value is the pages added.
        assert_eq!([asked(Some("1")), asked(Some(" 32 ")), asked(Some("128"))].map(Result::ok), [Some(1), Some(32), Some(128)]);
        assert_eq!([asked(Some("129")), asked(Some("4000000000"))].map(Result::ok), [Some(MOST); 2]);
        // What is no number adds none, and says so.
        for said in ["on", "yes", "-4", "3.5", "99999999999"] {
            assert!(asked(Some(said)).is_err(), "{said}");
        }
        // Nobody asked: the count is left alone, whatever it is.
        assert_eq!(MORE.load(Relaxed), 0);
    }

    #[test]
    fn the_pages_come_on_top_of_what_the_settings_say() {
        // The 216 of every log: a frame shares out four fewer than there are then.
        assert_eq!(raised(216, 32), Some(248));
        assert_eq!(raised(216, MOST).map(|now| now - KEPT_BACK), Some(340));
        // None asked for: as the title has it.
        assert_eq!(raised(216, 0), None);
        // The settings said nothing (the title takes the 32 of its code then), or what is there is no count: left alone.
        assert_eq!([raised(0, 32), raised(KEPT_BACK, 32), raised(SANE + 1, 32), raised(u32::MAX, 1)], [None; 4]);
        assert_eq!(raised(KEPT_BACK + 1, 1), Some(KEPT_BACK + 2));
    }
}
