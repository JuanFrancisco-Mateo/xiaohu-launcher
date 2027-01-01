//! More of a frame's blocks for commands are spare ones, for whichever recording job asks first (`XIAOHU_NATIVE_PC_WIDE_SPARE=1`; off until a run has shown it;
//! the part `wide_spare`).
//!
//! **What the engine does** ([`super::blocks`] has how it was read). A frame shares out 212 blocks of 128 KiB. A fifth of them and what the shares leave are
//! spare (46 with six recording threads). The others go by place to the first jobs that are not done: 44, 35, 28, 23, 19 and 17 (reckoned from the constants of
//! its code, `+0x7D1550`; the log's line "recording:" has what a run finds). A job that is not among
//! those, or has used its share up, takes spare ones, and where none is left its thread sleeps until a job in front of it ends and leaves it something, or until
//! its turn comes. A spare block does not come back when its job ends.
//!
//! On the console the threads take the jobs in the frame's order, so who records is among the first that are not done. Here the longest jobs go ahead of their
//! turn ([`super::order`]): the lighting's two from far back, and with `tail_first` the frame's last ones. And while jobs in front wait for what is seen of them,
//! all that is recorded meanwhile is out of place too. Those all live on the 46, and the 122 that the places behind the first have lie with jobs that are
//! waiting. The water, taken ahead of its turn, stood so for 2 ms of 3.9 (reckoned from the log's times and the engine's code; [`super::blocks`] measures it).
//!
//! **What this does.** Right behind the engine's own share-out of a frame, half of what each place behind the first has goes to the spare ones: 105 spare, and
//! 44, 18, 14, 12, 10 and 9 by place. As many blocks as before, and nobody may take fewer than before as long as spare ones are left: a job that has used its
//! share up takes those, as the engine has it. The first place keeps its share: half of it is also from how many blocks on a job hands over what it has at the
//! end of a pass, which a job ahead of its turn has to wait for (`+0x43C3A4A` copies it for that, behind the call this stands at).
//!
//! What it can cost: a job near the front finds the spare ones gone, taken by jobs far back, and sleeps where it had a share. It is near the front, so its turn
//! is near; the job whose turn it is takes without a limit either way.
//!
//! It takes turns ([`super::parts`]): held off, the frame's shares are the engine's own, from the next frame on.
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use super::parts::WIDE_SPARE;

/// The call that shares a frame's blocks out, `(blocks, recording threads)`, and the function it is to.
const SHARES_OUT: (usize, [u8; 5]) = (0x43C_3A45, [0xE8, 0x06, 0xDB, 0x40, 0xFC]);
const SHARE: usize = 0x7D_1550;
/// How that begins: five pushes and the frame's allocation.
const SHARE_BEGINS: [u8; 11] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x60];
/// Where it writes how many are spare: `mov [spare], ecx`.
const WRITES_SPARE: (usize, [u8; 6]) = (0x7D_159A, [0x89, 0x0D, 0x4C, 0xC2, 0x46, 0x09]);
const SPARE: usize = 0x9C3_D7EC;
/// Right behind the call: `mov eax, [the first place's share]`. The four bytes behind these two say where the shares are; with more recording threads than
/// the title's five they are in memory of ours ([`super::threads`] aims every such instruction there).
const READS_FIRST: (usize, [u8; 2]) = (0x43C_3A4A, [0x8B, 0x05]);
/// No more places than this have a share: the title's five, and three more threads at the most.
const MOST: usize = 8;

static BASE: AtomicUsize = AtomicUsize::new(0);

/// Half of what each place behind the first has leaves `shares`. How many blocks that is.
fn widen(shares: &mut [u32]) -> u32 {
    shares
        .iter_mut()
        .skip(1)
        .map(|share| {
            let gives = *share / 2;
            *share -= gives;
            gives
        })
        .sum()
}

/// In place of the engine's call that shares a frame's blocks out.
extern "system" fn shares_out(blocks: u32, threads: u32) {
    let base = BASE.load(Relaxed);
    // SAFETY: the function the call was to, with its arguments.
    unsafe { std::mem::transmute::<usize, extern "system" fn(u32, u32)>(base + SHARE)(blocks, threads) };
    if !WIDE_SPARE.works() {
        return;
    }
    // SAFETY: the engine's shares, where its own code reads the first of them, as many as it has just written, and its count of spare ones. The render thread
    // alone is at them here: the frame's jobs are queued behind this, and those of the frame before are done.
    unsafe {
        let at = ((base + READS_FIRST.0 + 2) as *const i32).read_unaligned();
        let shares = (base + READS_FIRST.0 + 6).wrapping_add_signed(at as isize) as *mut u32;
        let more = widen(std::slice::from_raw_parts_mut(shares, (threads as usize).min(MOST)));
        let spare = (base + SPARE) as *mut u32;
        spare.write_volatile(spare.read_volatile().saturating_add(more));
    }
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    if !WIDE_SPARE.wanted() {
        return;
    }
    // SAFETY: the mapped image, by contract.
    let is = |rva: usize, bytes: &[u8]| (unsafe { std::slice::from_raw_parts((base + rva) as *const u8, bytes.len()) }) == bytes;
    if !(is(SHARE, &SHARE_BEGINS) && is(WRITES_SPARE.0, &WRITES_SPARE.1) && is(READS_FIRST.0, &READS_FIRST.1)) {
        return WIDE_SPARE.is_not("where the engine shares a frame's blocks out is other code than this counts on");
    }
    BASE.store(base, Relaxed);
    // SAFETY: by contract; the call's bytes are compared, and ours takes what the engine's does.
    match unsafe { xiaohu_native_loader::call_site(base + SHARES_OUT.0, &SHARES_OUT.1, shares_out as *const () as usize) } {
        Ok(()) => WIDE_SPARE.is_there("half of the blocks that the places behind a frame's first job have are spare ones, for whichever recording job asks first"),
        Err(e) => WIDE_SPARE.is_not(&format!("the call at +{:#x}: {e}", SHARES_OUT.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_places_are_the_share_out_and_its_spare_count() {
        // The call is to the function that shares out, and the read of the first share stands right behind it.
        let to = i32::from_le_bytes(SHARES_OUT.1[1..].try_into().unwrap());
        assert_eq!((SHARES_OUT.0 + 5).wrapping_add_signed(to as isize), SHARE);
        assert_eq!(SHARES_OUT.0 + 5, READS_FIRST.0);
        // `mov [rip + d], ecx`: six bytes, the displacement in the last four.
        let d = i32::from_le_bytes(WRITES_SPARE.1[2..].try_into().unwrap());
        assert_eq!((WRITES_SPARE.0 + 6).wrapping_add_signed(d as isize), SPARE);
    }

    #[test]
    fn the_places_behind_the_first_give_half_and_no_block_is_lost() {
        // Six recording threads, as the engine shares 212 out: 46 spare.
        let mut shares = [44, 35, 28, 23, 19, 17];
        let before: u32 = shares.iter().sum();
        let more = widen(&mut shares);
        assert_eq!((shares, more), ([44, 18, 14, 12, 10, 9], 59));
        assert_eq!(shares.iter().sum::<u32>() + more, before);
        // The title's five.
        let mut shares = [46, 38, 32, 28, 24];
        assert_eq!((widen(&mut shares), shares), (61, [46, 19, 16, 14, 12]));
        // The first keeps what it has, whatever that is; one alone gives nothing, and none are none.
        let mut one = [44];
        assert_eq!((widen(&mut one), one), (0, [44]));
        assert_eq!(widen(&mut []), 0);
        // A share of one stays: half of it is nothing.
        let mut small = [3, 1, 0, 5];
        assert_eq!((widen(&mut small), small), (2, [3, 1, 0, 3]));
    }
}
