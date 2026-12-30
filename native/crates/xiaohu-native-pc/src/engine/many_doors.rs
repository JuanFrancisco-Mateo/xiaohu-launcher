//! Widens the visible-door loop counter from 8-bit `r14b` to 32-bit `r14d` (`XIAOHU_NATIVE_MANY_DOORS=1`, off by default).
//!
//! For each frame the title walks visible doors and windows (up to 350) while counting them in
//! 8-bit `r14b`: with more than 255 in view the counter wraps to 0 before the end and hangs the
//! thread in an infinite loop. The upper 24 bits of `r14d` are already zeroed before the loop, so
//! widening the two read/increment sites to `r14d` fixes the hang without changing layout.

const SWITCH: &str = "XIAOHU_NATIVE_MANY_DOORS";
const KNOWN_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

const fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut i = 0;
    while i < bytes.len() {
        hash = (hash ^ bytes[i] as u64).wrapping_mul(0x0000_0100_0000_01b3);
        i += 1;
    }
    hash
}

/// Surrounding retail instructions verified read-only before patching.
const KNOWN: [(usize, usize, u64); 3] = [
    (0x4D_B3BC, 7, 0x9d57_922f_8fe7_510a),
    (0x4D_B448, 3, 0xd828_a319_8d5a_33af),
    (0x4D_B549, 5, 0x6827_31dc_27da_a092),
];

/// Two patched sites: widen `r14b` reads/increment to 32-bit `r14d`.
const PLACES: [(usize, usize, u64, &[u8]); 2] = [
    // mov eax, r14d; nop
    (0x4D_B4E2, 4, 0x5b9e_fb8c_a6f5_17c1, &[0x44, 0x89, 0xF0, 0x90]),
    // inc r14d; mov eax, r14d; nop
    (0x4D_BD4E, 7, 0xa448_9b14_e956_f2f0, &[0x41, 0xFF, 0xC6, 0x44, 0x89, 0xF0, 0x90]),
];

/// # Safety
/// `base` is the mapped retail 1.0.2.1 image and no title code runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    if base == 0 {
        return Err("many_doors: null image base".into());
    }
    for (rva, len, want) in KNOWN {
        // SAFETY: mapped code, read-only verification.
        let bytes = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, len) };
        if fnv1a(bytes) != want {
            return Err(format!("many_doors: unexpected code at +{rva:#x}"));
        }
    }
    let mut originals = Vec::with_capacity(PLACES.len());
    for (rva, len, want, new) in PLACES {
        debug_assert_eq!(len, new.len());
        // SAFETY: mapped code, read-only verification.
        let bytes = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, len) };
        if fnv1a(bytes) != want {
            return Err(format!("many_doors: unexpected code at +{rva:#x}"));
        }
        originals.push((rva, bytes.to_vec(), new));
    }
    for (rva, old, new) in originals {
        // SAFETY: whole instructions of equal length, verified above; no title thread runs yet.
        unsafe { xiaohu_native_loader::patch(base + rva, &old, new) }
            .map_err(|e| format!("many_doors at +{rva:#x}: {e}"))?;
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
        tracing::warn!("the engine: many_doors skipped: unknown build");
        return;
    }
    // SAFETY: by contract.
    match unsafe { place(base) } {
        Ok(()) => tracing::info!("the engine: >255 visible-door loop counter widened to 32-bit ({SWITCH}=1)"),
        Err(why) => tracing::warn!("the engine: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn door_counter_patches_encode_32bit_r14d_with_matching_lengths() {
        // `44 89 F0` = `mov eax, r14d`, `90` = `nop` (4 bytes).
        assert_eq!(PLACES[0].1, PLACES[0].3.len());
        assert_eq!(PLACES[0].3, &[0x44, 0x89, 0xF0, 0x90]);

        // `41 FF C6` = `inc r14d`, `44 89 F0` = `mov eax, r14d`, `90` = `nop` (7 bytes).
        assert_eq!(PLACES[1].1, PLACES[1].3.len());
        assert_eq!(PLACES[1].3, &[0x41, 0xFF, 0xC6, 0x44, 0x89, 0xF0, 0x90]);
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
    }
}
