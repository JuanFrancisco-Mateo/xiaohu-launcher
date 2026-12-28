//! `vehicles`: a vehicle's list of places, kept as short as the title has room to read it.
//!
//! **What goes wrong.** The title's update of how finely a vehicle is drawn (`+0x3D43BD0`) measures the
//! way from every camera to the vehicle and to each place in a list the vehicle keeps (its count at
//! `+0x4CC`, its entries at `+0x4D0`). The ways go into 256 floats on the stack (`+0x3D43CE7`), and the
//! two places that write them look at no end (`+0x51ECE45`, `+0x51ECF70`). What adds to the list
//! (`+0x314BC94`) looks at no end either, nor whether the place is there already, and the update alone
//! empties it (`+0x3D44BD4`). While the game is paused its frames go on and the update does not: the
//! list grows by an entry a frame, nearly all of them the same, and the first update after the pause
//! writes over its own saved registers and return address. The more frames a second the menu runs at,
//! the shorter the pause that ends the game. The same goes for whatever else holds the title's time
//! still while pictures are drawn.
//!
//! **What this does.** Before an entry is added to a list that is as long as can be read with every
//! camera there can be, the list is thinned to its latest entries that differ. The update is not
//! touched, and a list that never gets there is as it was.
//!
//! The finding is in `CREDITS.md`. Read again in the title here; the code is our own.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use xiaohu_native_loader::DetourError;

use super::{Guard, Site};

pub(super) const GUARD: Guard = Guard {
    name: "vehicles",
    ends: "a pause of some seconds beside a vehicle can end the game when it goes on",
    sites: &SITES,
    place,
};

/// `mov rdx, [rsp+40h]`, the two instructions the call takes the place of, and `jne` to [`STORES`].
/// Nothing jumps between them: the branch before (`+0x314BC62`) goes to the first.
const ADDS: usize = 0x314_BC8F;
const COUNTS: usize = ADDS + 5;
#[rustfmt::skip]
const COUNTS_CODE: [u8; 12] = [
    0x8B, 0x85, 0xCC, 0x04, 0x00, 0x00, // mov eax, [rbp+4CCh]
    0x3B, 0x85, 0xC8, 0x04, 0x00, 0x00, // cmp eax, [rbp+4C8h]
];
/// Where the entry is written: 16 bytes, a float and a byte.
const STORES: usize = 0x314_BF57;

#[rustfmt::skip]
static SITES: [Site; 9] = [
    Site { at: ADDS, code: &[
        0x48, 0x8B, 0x54, 0x24, 0x40, 0x8B, 0x85, 0xCC, 0x04, 0x00, 0x00, 0x3B, 0x85, 0xC8, 0x04, 0x00, 0x00,
        0x0F, 0x85, 0xB1, 0x02, 0x00, 0x00,
    ] },
    Site { at: STORES, code: &[
        0x48, 0x8B, 0xBD, 0xD0, 0x04, 0x00, 0x00, 0x8D, 0x48, 0x01, 0x89, 0xC0, 0x89, 0x8D, 0xCC, 0x04, 0x00, 0x00,
        0x48, 0x8B, 0x8C, 0x24, 0xC8, 0x00, 0x00, 0x00, 0x48, 0xC1, 0xE0, 0x05, 0xC5, 0xF8, 0x29, 0x3C, 0x07,
        0xC5, 0xFA, 0x11, 0x74, 0x07, 0x10, 0x88, 0x4C, 0x07, 0x14,
    ] },
    // The update: room for 256 floats, the count, the entries, whether there are more cameras, the list emptied.
    Site { at: 0x3D4_3CE7, code: &[0x48, 0xC7, 0x84, 0x24, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00] },
    Site { at: 0x3D4_3E00, code: &[0x44, 0x8B, 0xA6, 0xCC, 0x04, 0x00, 0x00] },
    Site { at: 0x3D4_3E15, code: &[0x4C, 0x8B, 0xAE, 0xD0, 0x04, 0x00, 0x00] },
    Site { at: 0x3D4_4284, code: &[0x83, 0x3D, 0x19, 0x2D, 0xE1, 0x06, 0x00] },
    Site { at: 0x3D4_4BD4, code: &[0xC7, 0x86, 0xCC, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00] },
    // The two writes to the 256 floats.
    Site { at: 0x51E_CE45, code: &[
        0x41, 0x8B, 0x4E, 0x04, 0x8D, 0x41, 0x01, 0x41, 0x89, 0x46, 0x04, 0xC4, 0xC1, 0x7A, 0x11, 0x44, 0x8E, 0x08,
    ] },
    Site { at: 0x51E_CF70, code: &[
        0x41, 0x89, 0xC1, 0xFF, 0xC0, 0x41, 0x89, 0x46, 0x04, 0xC4, 0x81, 0x7A, 0x11, 0x6C, 0x8E, 0x08,
    ] },
];

const COUNT: usize = 0x4CC;
const ENTRIES: usize = 0x4D0;
const FLOATS: usize = 256;
/// The first camera, and the six more the title has places for.
const CAMERAS: usize = 1 + 6;
/// The most entries that can be read beside the vehicle's own place.
const MOST: usize = FLOATS / CAMERAS - 1;
const _: () = assert!(MOST == 35 && (1 + MOST) * CAMERAS <= FLOATS);

/// A place (16 bytes), a float and a byte; the rest is never written.
type Entry = [u8; 32];
const WRITTEN: usize = 21;

static THINNED: AtomicU64 = AtomicU64::new(0);

/// The latest `MOST - 1` entries that differ, moved to the front in their order. Says how many.
fn thin(entries: &mut [Entry]) -> usize {
    let mut kept: [Entry; MOST - 1] = [[0; 32]; MOST - 1];
    let mut first = kept.len();
    for entry in entries.iter().rev() {
        if first == 0 {
            break;
        }
        if kept[first..].iter().all(|k| k[..WRITTEN] != entry[..WRITTEN]) {
            first -= 1;
            kept[first] = *entry;
        }
    }
    let kept = &kept[first..];
    entries[..kept.len()].copy_from_slice(kept);
    kept.len()
}

/// Called by [`stub`] for a list with no more room to be read. Answers its count.
///
/// # Safety
/// `vehicle` is what the title has in `rbp` at [`COUNTS`]; its list is this thread's there, as the
/// title adds to it next.
unsafe extern "system" fn make_room(vehicle: *mut u8) -> u32 {
    // SAFETY: the title's own fields, by contract; there are as many entries as the count says.
    let (before, after) = unsafe {
        let count = vehicle.add(COUNT).cast::<u32>();
        let entries = vehicle.add(ENTRIES).cast::<*mut Entry>().read();
        let before = count.read();
        if entries.is_null() {
            return before;
        }
        let after = thin(std::slice::from_raw_parts_mut(entries, before as usize)) as u32;
        count.write(after);
        (before, after)
    };
    let times = THINNED.fetch_add(1, Relaxed) + 1;
    if super::said(times) {
        tracing::info!(times, before, after, "title ends: vehicles: a vehicle's list of places was thinned");
    }
    after
}

/// In the place of [`COUNTS_CODE`]: the same, behind a call of `make_room` when the list is at its
/// end.
///
/// The title needs `rdx` behind it, `xmm6` and `xmm7` (which a call keeps) and the flags of the
/// second instruction. Nothing else a call may change: both ways on (`+0x314BCA6`, a larger list, and
/// [`STORES`]) write `rcx` first and call a function next (`+0x4D9C140`, `+0x502B780`), and neither reads
/// `r8` to `r11` or `xmm0` to `xmm5` before. The stack is on 16 bytes in the title's function, so it is in the call.
fn stub(make_room: usize) -> Vec<u8> {
    let mut code = COUNTS_CODE[..6].to_vec();
    code.extend([0x83, 0xF8, MOST as u8]); // cmp eax, MOST
    code.extend([0x72, 0x00]); // jb behind
    let from = code.len();
    code.push(0x52); // push rdx
    code.extend([0x48, 0x83, 0xEC, 0x20]); // sub rsp, 20h
    code.extend([0x48, 0x89, 0xE9]); // mov rcx, rbp
    code.extend([0x48, 0xB8]); // mov rax, make_room
    code.extend((make_room as u64).to_le_bytes());
    code.extend([0xFF, 0xD0]); // call rax
    code.extend([0x48, 0x83, 0xC4, 0x20]); // add rsp, 20h
    code.push(0x5A); // pop rdx
    code[from - 1] = (code.len() - from) as u8;
    code.extend(&COUNTS_CODE[6..]); // behind: cmp eax, [rbp+4C8h]
    code.push(0xC3); // ret
    code
}

/// # Safety
/// [`Guard::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    let stub = stub(make_room as *const () as usize);
    // SAFETY: two whole instructions, just compared, which nothing enters but at the first; `stub`
    // does what they do.
    unsafe { xiaohu_native_loader::call_stub(base.wrapping_add(COUNTS), &COUNTS_CODE, &stub) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(place: u32, byte: u8, rest: u8) -> Entry {
        let mut entry = [rest; 32];
        for (n, value) in [place as f32, 2.0, 0.5, 1.0, 0.75f32].into_iter().enumerate() {
            entry[n * 4..][..4].copy_from_slice(&value.to_le_bytes());
        }
        entry[20] = byte;
        entry
    }

    fn thinned(entries: impl IntoIterator<Item = Entry>) -> Vec<Entry> {
        let mut entries: Vec<Entry> = entries.into_iter().collect();
        let n = thin(&mut entries);
        entries.truncate(n);
        entries
    }

    #[test]
    fn a_pause_leaves_one_entry_of_each_place() {
        // One place a frame, whatever lies in the bytes nobody writes.
        assert_eq!(thinned((0..986u32).map(|n| entry(7, 1, n as u8))), [entry(7, 1, 985u32 as u8)]);
        let three = thinned((0..900).map(|n| entry(n % 3, 0, 0)));
        assert_eq!(three, [entry(0, 0, 0), entry(1, 0, 0), entry(2, 0, 0)]);
        // All of them different: the latest, in their order.
        let latest = thinned((0..200).map(|n| entry(n, 0, 0)));
        assert_eq!(latest, (166..200).map(|n| entry(n, 0, 0)).collect::<Vec<_>>());
        // The byte counts too, and one that comes again stands where it came last.
        assert_eq!(
            thinned([entry(1, 0, 0), entry(1, 1, 0), entry(2, 0, 0), entry(1, 0, 0)]),
            [entry(1, 1, 0), entry(2, 0, 0), entry(1, 0, 0)]
        );
        assert!(thinned([]).is_empty());
    }

    #[test]
    fn the_call_takes_the_place_of_the_two_instructions() {
        assert_eq!(SITES[0].code[COUNTS - ADDS..][..12], COUNTS_CODE);
        let to = i32::from_le_bytes(SITES[0].code[19..23].try_into().unwrap());
        assert_eq!(ADDS + 23 + to as usize, STORES);
        // The count and the entries are the same fields where they are added and where they are read.
        assert_eq!(COUNTS_CODE[2..6], (COUNT as u32).to_le_bytes());
        assert_eq!(SITES[1].code[3..7], (ENTRIES as u32).to_le_bytes());
        assert_eq!(SITES[2].code[8..], (FLOATS as u32).to_le_bytes());
        assert_eq!(SITES[3].code[3..], (COUNT as u32).to_le_bytes());
        assert_eq!(SITES[4].code[3..], (ENTRIES as u32).to_le_bytes());
        let code = stub(0x1122_3344_5566_7788);
        // The jump over the call lands on the title's comparison.
        assert_eq!(code[11 + code[10] as usize..][..6], COUNTS_CODE[6..]);
    }

    #[test]
    fn the_piece_fits_where_such_pieces_are_kept() {
        assert!(stub(0).len() <= 48);
    }

    /// The title's own instructions, with the guard in them: a list that would grow for good stays
    /// short enough, and what the title needs behind them is there.
    #[cfg(windows)]
    #[test]
    fn the_titles_own_code_adds_to_a_list_that_stays_short() {
        if !std::arch::is_x86_feature_detected!("avx") {
            return;
        }
        #[rustfmt::skip]
        let before = [
            &[0x55u8, 0x57][..],                                // push rbp; push rdi
            &[0x48, 0x81, 0xEC, 0x08, 0x01, 0x00, 0x00],        // sub rsp, 108h
            &[0x0F, 0x29, 0x74, 0x24, 0x50],                    // movaps [rsp+50h], xmm6
            &[0x0F, 0x29, 0x7C, 0x24, 0x60],                    // movaps [rsp+60h], xmm7
            &[0x48, 0x89, 0xCD],                                // mov rbp, rcx
            &[0x4C, 0x89, 0x44, 0x24, 0x40],                    // mov [rsp+40h], r8
            &[0x0F, 0x10, 0x3A],                                // movups xmm7, [rdx]
            &[0xF3, 0x0F, 0x10, 0x72, 0x10],                    // movss xmm6, [rdx+10h]
            &[0x0F, 0xB6, 0x42, 0x14],                          // movzx eax, byte ptr [rdx+14h]
            &[0x48, 0x89, 0x84, 0x24, 0xC8, 0x00, 0x00, 0x00],  // mov [rsp+0C8h], rax
        ].concat();
        #[rustfmt::skip]
        let after = [
            &[0x48u8, 0x89, 0xD0][..],                          // mov rax, rdx
            &[0x0F, 0x28, 0x74, 0x24, 0x50],                    // movaps xmm6, [rsp+50h]
            &[0x0F, 0x28, 0x7C, 0x24, 0x60],                    // movaps xmm7, [rsp+60h]
            &[0x48, 0x81, 0xC4, 0x08, 0x01, 0x00, 0x00],        // add rsp, 108h
            &[0x5F, 0x5D, 0xC3],                                // pop rdi; pop rbp; ret
        ].concat();
        let more = [(ADDS - before.len(), &before[..]), (STORES + 45, &after[..])];
        let image = super::super::tests::Image::of(&SITES[..2], &more);
        // SAFETY: the two sites stand there, and nothing runs them yet.
        unsafe { place(image.base) }.expect("placed");
        // SAFETY: the code just put together, for this signature.
        let add: extern "system" fn(*mut u8, *const Entry, usize) -> usize =
            unsafe { std::mem::transmute(image.at(ADDS - before.len())) };

        #[repr(align(32))]
        struct Room([Entry; 64]);
        let mut room = Box::new(Room([[0; 32]; 64]));
        let entries = room.0.as_mut_ptr();
        let mut vehicle = vec![0u64; 0x500 / 8];
        let at = vehicle.as_mut_ptr().cast::<u8>();
        // SAFETY: inside the vehicle.
        unsafe {
            at.add(COUNT - 4).cast::<u32>().write(64);
            at.add(ENTRIES).cast::<*mut Entry>().write(entries);
        }
        let list = || {
            // SAFETY: inside the vehicle, and as many entries as its count says.
            unsafe {
                let count = at.add(COUNT).cast::<u32>().read_volatile() as usize;
                assert!(count <= MOST, "{count}");
                (0..count).map(|n| entries.add(n).read_volatile()).collect::<Vec<_>>()
            }
        };
        for n in 0..1000u32 {
            let new = entry(n, (n % 2) as u8, 0);
            assert_eq!(add(at, &new, 0x1234 + n as usize), 0x1234 + n as usize, "rdx");
            let list = list();
            assert_eq!(list.len(), (n as usize + 1).min(MOST), "after {n}");
            assert_eq!(list[list.len() - 1][..WRITTEN], new[..WRITTEN]);
        }
        // The latest of them, in their order.
        let place = |e: &Entry| f32::from_le_bytes(e[..4].try_into().unwrap()) as u32;
        assert_eq!(list().iter().map(place).collect::<Vec<_>>(), (965..1000).collect::<Vec<_>>());
        // The same place over and over, as in a pause.
        for _ in 0..1000 {
            add(at, &entry(5, 1, 0), 1);
        }
        assert!(list().iter().rev().take(2).all(|e| place(e) == 5));
        assert!(THINNED.load(Relaxed) > 0);
    }
}
