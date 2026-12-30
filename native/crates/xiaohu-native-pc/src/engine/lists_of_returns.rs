//! Expands the title's unchecked per-frame return lists from 40,000 to 262,144 entries
//! (`XIAOHU_NATIVE_LISTS_OF_RETURNS=1`, off by default).
//!
//! When a frame frees more than 40,000 draw records or pool entries (such as sudden area transitions
//! or high-FPS streaming), the title overflows one return list into the next and corrupts its counts.
//! Relocates both 2-frame lists into nearby memory via `xiaohu_native_loader::near_data` and rewrites
//! the 8 `lea`/`imul` instructions after verifying every byte, rolling back on any partial write error.

const SWITCH: &str = "XIAOHU_NATIVE_LISTS_OF_RETURNS";
const KNOWN_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

const BUILT: usize = 40_000;
const ROOM: usize = 1 << 18; // 262,144

const fn part(room: usize) -> usize {
    8 + 4 * room
}
const LIST: usize = 2 * part(ROOM);
const LONG: usize = 7;

type At = (usize, [u8; 3]);

struct List {
    first: usize,
    leads: [At; 2],
    parts: [At; 2],
}

const LISTS: [List; 2] = [
    List {
        first: 0x8F2_3D30,
        leads: [(0xB_44B5, [0x4C, 0x8D, 0x0D]), (0x524_4DC6, [0x48, 0x8D, 0x3D])],
        parts: [(0xB_44D3, [0x4D, 0x69, 0xC0]), (0x524_4DE6, [0x48, 0x69, 0xC0])],
    },
    List {
        first: 0x8F7_1F50,
        leads: [(0xB_4485, [0x4C, 0x8D, 0x05]), (0x524_4EA3, [0x48, 0x8D, 0x35])],
        parts: [(0xB_449A, [0x48, 0x69, 0xD2]), (0x524_4EBD, [0x48, 0x69, 0xC0])],
    },
];

struct Change {
    at: usize,
    old: [u8; LONG],
    new: [u8; LONG],
}

fn instruction([a, b, c]: [u8; 3], number: i32) -> [u8; LONG] {
    let [d, e, f, g] = number.to_le_bytes();
    [a, b, c, d, e, f, g]
}

fn changes(base: usize, ours: usize) -> Option<Vec<Change>> {
    let lead = |at: usize, does, to: usize| i32::try_from(to as i64 - (at + LONG) as i64).ok().map(|n| instruction(does, n));
    let mut all = Vec::with_capacity(8);
    for (list, ours) in LISTS.iter().zip([ours, ours + LIST]) {
        for (rva, does) in list.leads {
            let at = base + rva;
            all.push(Change { at, old: lead(at, does, base + list.first)?, new: lead(at, does, ours)? });
        }
        for (rva, does) in list.parts {
            all.push(Change { at: base + rva, old: instruction(does, part(BUILT) as i32), new: instruction(does, part(ROOM) as i32) });
        }
    }
    Some(all)
}

/// # Safety
/// `base` is the mapped retail 1.0.2.1 image and no title thread runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    if base == 0 {
        return Err("lists_of_returns: null image base".into());
    }
    let ours = xiaohu_native_loader::near_data(base + LISTS[0].first, 2 * LIST).map_err(|e| format!("lists_of_returns near_data: {e}"))?;
    let all = changes(base, ours).ok_or("lists_of_returns: allocated memory out of RIP-relative reach")?;
    for c in &all {
        // SAFETY: mapped image code verified read-only.
        if unsafe { std::slice::from_raw_parts(c.at as *const u8, LONG) } != c.old {
            return Err(format!("lists_of_returns: unexpected bytes at +{:#x}", c.at - base));
        }
    }
    for (n, c) in all.iter().enumerate() {
        // SAFETY: verified whole instructions; no title code runs yet.
        if let Err(e) = unsafe { xiaohu_native_loader::patch(c.at, &c.old, &c.new) } {
            for prev in &all[..n] {
                // SAFETY: restore prior bytes on partial failure.
                let _ = unsafe { xiaohu_native_loader::patch(prev.at, &prev.new, &prev.old) };
            }
            return Err(format!("lists_of_returns at +{:#x}: {e}", c.at - base));
        }
    }
    Ok(())
}

/// # Safety
/// `base` is the mapped retail 1.0.2.1 image and no title thread runs yet.
pub(super) unsafe fn install(base: usize) {
    if !xiaohu_native_core::switch::on(SWITCH) {
        return;
    }
    if crate::title::BUILD != KNOWN_BUILD {
        tracing::warn!("the engine: lists_of_returns skipped: unknown build");
        return;
    }
    // SAFETY: by contract.
    match unsafe { place(base) } {
        Ok(()) => tracing::info!("the engine: per-frame return lists expanded {BUILT} -> {ROOM} entries ({SWITCH}=1)"),
        Err(why) => tracing::warn!("the engine: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn return_list_geometry_and_instruction_rewrites_are_valid() {
        assert_eq!(LISTS[0].first + 2 * part(BUILT) + 0x10, LISTS[1].first);
        assert_eq!(LIST, 2 * (8 + 4 * 262_144));
        assert!(part(ROOM) <= i32::MAX as usize);
        assert!(changes(0, 1 << 40).is_none());

        let (base, ours) = (0x1_4000_0000usize, 0x1_5000_0000usize);
        let all = changes(base, ours).unwrap();
        assert_eq!(all.len(), 8);
        for (n, c) in all.iter().enumerate() {
            assert_eq!(&c.old[..3], &c.new[..3]);
            let target = ours + if n < 4 { 0 } else { LIST };
            match c.new[1] {
                0x8D => {
                    let disp = i32::from_le_bytes(c.new[3..7].try_into().unwrap()) as isize;
                    assert_eq!((c.at + LONG).wrapping_add_signed(disp), target);
                }
                0x69 => {
                    let old_imm = i32::from_le_bytes(c.old[3..7].try_into().unwrap()) as usize;
                    let new_imm = i32::from_le_bytes(c.new[3..7].try_into().unwrap()) as usize;
                    assert_eq!((old_imm, new_imm), (part(BUILT), part(ROOM)));
                }
                other => panic!("unexpected opcode {other:#x}"),
            }
        }
    }
}
