//! Startup capacity raises for 11 vehicle and component pools on build 1.0.2.1.
//!
//! Switch: `XIAOHU_NATIVE_RAISE_VEHICLE_POOLS` (off by default).
//! - `1` / `on` / `all`: raises the 3 vehicle component pools (`0x99A_ADE0` -> 400,
//!   `0x99A_B7A8` -> 500, `0x99A_ADA8` -> 550) and 8 vehicle gate pools
//!   (`0x99A_AD98`, `0x99A_ADB8`, `0x99A_ADB0`, `0x99A_AD80`, `0x99A_ADE8`,
//!   `0x99A_AD68` -> 550; `0xA4B_9970` -> 500; `0x99A_AD78` -> 3200; ~11 MiB RAM).
//! - `3`: raises only the 3 component pools (~1.1 MiB RAM).
//!
//! Pool `0xA21_B6A0` is intentionally kept at its shipped capacity (300): its
//! consumer splits capacity into 6 fixed 50-slot inline buckets at `+0xA4A_2A00`
//! with no bounds check.
//!
//! All sites are verified before any patch is written, and each pool pointer must
//! still be null at startup. Sources and authors are listed in `native/CREDITS.md`.

use xiaohu_native_loader::call_stub;

const SWITCH: &str = "XIAOHU_NATIVE_RAISE_VEHICLE_POOLS";

const CONFIG_LOOKUP_FN: usize = 0x050C_EF40;
const CONFIG_LOOKUP_BYTES: [u8; 16] = [
    0x85, 0xD2, 0x74, 0x2A, 0x41, 0x89, 0xD2, 0x44, 0x89, 0xC0, 0x31, 0xD2, 0x41, 0xF7, 0xF2, 0x48,
];
const RESUME_BYTES: [u8; 6] = [0x31, 0xC9, 0xB2, 0x05, 0x89, 0xC6];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    Off,
    Three,
    All,
}

fn parse_level(raw: Option<&str>) -> Level {
    let Some(text) = raw else { return Level::Off };
    match text.trim().trim_matches('"').trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" | "all" => Level::All,
        "3" => Level::Three,
        _ => Level::Off,
    }
}

struct PoolSite {
    name: &'static str,
    global_rva: usize,
    pre_rva: usize,
    pre_bytes: [u8; 7],
    hook_rva: usize,
    hook_bytes: &'static [u8],
    resume_rva: usize,
    size_sig: (usize, [u8; 6]),
    store_sig: (usize, [u8; 7]),
    trap_sig: (usize, [u8; 1]),
    target_cap: u32,
}

impl PoolSite {
    const fn call_rva(&self) -> usize {
        self.hook_rva + self.hook_bytes.len() - 5
    }

    fn call_bytes(&self) -> &[u8] {
        &self.hook_bytes[self.hook_bytes.len() - 5..]
    }
}

const SITES: [PoolSite; 11] = [
    // Indices 0..3: vehicle component pools.
    PoolSite {
        name: "comp_99aade0",
        global_rva: 0x099A_ADE0,
        pre_rva: 0x05B0_8176,
        pre_bytes: [0x48, 0x8B, 0x05, 0x73, 0x6D, 0x0B, 0x05],
        hook_rva: 0x05B0_817D,
        hook_bytes: &[
            0x41, 0xB8, 0xCF, 0xB4, 0xC9, 0x69, 0x41, 0xB9, 0x01, 0x00, 0x00, 0x00,
            0x48, 0x8B, 0x48, 0x08, 0x8B, 0x50, 0x10, 0xE8, 0xAB, 0x6D, 0x5C, 0xFF,
        ],
        resume_rva: 0x05B0_8195,
        size_sig: (0x05B0_81C4, [0x41, 0xB8, 0x00, 0x0A, 0x00, 0x00]),
        store_sig: (0x05B0_81DC, [0x48, 0x89, 0x3D, 0xFD, 0x2B, 0xEA, 0x03]),
        trap_sig: (0x0142_1821, [0xCC]),
        target_cap: 400,
    },
    PoolSite {
        name: "comp_99ab7a8",
        global_rva: 0x099A_B7A8,
        pre_rva: 0x05B1_1536,
        pre_bytes: [0x48, 0x8B, 0x05, 0xB3, 0xD9, 0x0A, 0x05],
        hook_rva: 0x05B1_153D,
        hook_bytes: &[
            0x41, 0xB8, 0xB9, 0x1A, 0x3C, 0x34, 0x41, 0xB9, 0x01, 0x00, 0x00, 0x00,
            0x48, 0x8B, 0x48, 0x08, 0x8B, 0x50, 0x10, 0xE8, 0xEB, 0xD9, 0x5B, 0xFF,
        ],
        resume_rva: 0x05B1_1555,
        size_sig: (0x05B1_1584, [0x41, 0xB8, 0xE0, 0x01, 0x00, 0x00]),
        store_sig: (0x05B1_159C, [0x48, 0x89, 0x3D, 0x05, 0xA2, 0xE9, 0x03]),
        trap_sig: (0x011C_3EC8, [0xCC]),
        target_cap: 500,
    },
    PoolSite {
        name: "comp_99aada8",
        global_rva: 0x099A_ADA8,
        pre_rva: 0x05B0_8416,
        pre_bytes: [0x48, 0x8B, 0x05, 0xD3, 0x6A, 0x0B, 0x05],
        hook_rva: 0x05B0_841D,
        hook_bytes: &[
            0x41, 0xB8, 0x3C, 0xBC, 0xAF, 0x15, 0x41, 0xB9, 0x01, 0x00, 0x00, 0x00,
            0x48, 0x8B, 0x48, 0x08, 0x8B, 0x50, 0x10, 0xE8, 0x0B, 0x6B, 0x5C, 0xFF,
        ],
        resume_rva: 0x05B0_8435,
        size_sig: (0x05B0_8464, [0x41, 0xB8, 0x60, 0x05, 0x00, 0x00]),
        store_sig: (0x05B0_847C, [0x48, 0x89, 0x3D, 0x25, 0x29, 0xEA, 0x03]),
        trap_sig: (0x0133_0144, [0xCC]),
        target_cap: 550,
    },
    // Indices 3..11: safe vehicle gate pools (excluding 0xA21_B6A0).
    PoolSite {
        name: "gate_99aad98",
        global_rva: 0x099A_AD98,
        pre_rva: 0x05B1_A916,
        pre_bytes: [0x48, 0x8B, 0x05, 0xD3, 0x45, 0x0A, 0x05],
        hook_rva: 0x05B1_A91D,
        hook_bytes: &[
            0x41, 0xB8, 0x8E, 0x17, 0xB2, 0x21, 0x41, 0xB9, 0x01, 0x00, 0x00, 0x00,
            0x48, 0x8B, 0x70, 0x08, 0x8B, 0x78, 0x10, 0x48, 0x89, 0xF1, 0x89, 0xFA,
            0xE8, 0x06, 0x46, 0x5B, 0xFF, 0x48, 0x89, 0xF1, 0x89, 0xFA, 0x41, 0xB8,
            0x8E, 0x17, 0xB2, 0x21, 0x41, 0x89, 0xC1, 0xE8, 0xF3, 0x45, 0x5B, 0xFF,
        ],
        resume_rva: 0x05B1_A94D,
        size_sig: (0x05B1_A97C, [0x41, 0xB8, 0xE0, 0x05, 0x00, 0x00]),
        store_sig: (0x05B1_A994, [0x48, 0x89, 0x3D, 0xFD, 0x03, 0xE9, 0x03]),
        trap_sig: (0x007C_BC43, [0xCC]),
        target_cap: 550,
    },
    PoolSite {
        name: "gate_99aadb8",
        global_rva: 0x099A_ADB8,
        pre_rva: 0x05B0_86B6,
        pre_bytes: [0x48, 0x8B, 0x05, 0x33, 0x68, 0x0B, 0x05],
        hook_rva: 0x05B0_86BD,
        hook_bytes: &[
            0x41, 0xB8, 0x7D, 0x57, 0x53, 0x52, 0x41, 0xB9, 0x01, 0x00, 0x00, 0x00,
            0x48, 0x8B, 0x48, 0x08, 0x8B, 0x50, 0x10, 0xE8, 0x6B, 0x68, 0x5C, 0xFF,
        ],
        resume_rva: 0x05B0_86D5,
        size_sig: (0x05B0_8704, [0x41, 0xB8, 0x18, 0x02, 0x00, 0x00]),
        store_sig: (0x05B0_871C, [0x48, 0x89, 0x3D, 0x95, 0x26, 0xEA, 0x03]),
        trap_sig: (0x0076_5F54, [0xCC]),
        target_cap: 550,
    },
    PoolSite {
        name: "gate_99aadb0",
        global_rva: 0x099A_ADB0,
        pre_rva: 0x05B0_84F6,
        pre_bytes: [0x48, 0x8B, 0x05, 0xF3, 0x69, 0x0B, 0x05],
        hook_rva: 0x05B0_84FD,
        hook_bytes: &[
            0x41, 0xB8, 0xC3, 0xE3, 0xFD, 0x8C, 0x41, 0xB9, 0x01, 0x00, 0x00, 0x00,
            0x48, 0x8B, 0x48, 0x08, 0x8B, 0x50, 0x10, 0xE8, 0x2B, 0x6A, 0x5C, 0xFF,
        ],
        resume_rva: 0x05B0_8515,
        size_sig: (0x05B0_8544, [0x41, 0xB8, 0x08, 0x01, 0x00, 0x00]),
        store_sig: (0x05B0_855C, [0x48, 0x89, 0x3D, 0x4D, 0x28, 0xEA, 0x03]),
        trap_sig: (0x00F6_1024, [0xCC]),
        target_cap: 550,
    },
    PoolSite {
        name: "gate_99aad80",
        global_rva: 0x099A_AD80,
        pre_rva: 0x05B0_30B6,
        pre_bytes: [0x48, 0x8B, 0x05, 0x33, 0xBE, 0x0B, 0x05],
        hook_rva: 0x05B0_30BD,
        hook_bytes: &[
            0x41, 0xB8, 0x13, 0x49, 0x24, 0x69, 0x41, 0xB9, 0x01, 0x00, 0x00, 0x00,
            0x48, 0x8B, 0x48, 0x08, 0x8B, 0x50, 0x10, 0xE8, 0x6B, 0xBE, 0x5C, 0xFF,
        ],
        resume_rva: 0x05B0_30D5,
        size_sig: (0x05B0_3104, [0x41, 0xB8, 0xC0, 0x02, 0x00, 0x00]),
        store_sig: (0x05B0_311C, [0x48, 0x89, 0x3D, 0x5D, 0x7C, 0xEA, 0x03]),
        trap_sig: (0x00DD_7AE5, [0xCC]),
        target_cap: 550,
    },
    PoolSite {
        name: "gate_99aade8",
        global_rva: 0x099A_ADE8,
        pre_rva: 0x05B0_9D76,
        pre_bytes: [0x48, 0x8B, 0x05, 0x73, 0x51, 0x0B, 0x05],
        hook_rva: 0x05B0_9D7D,
        hook_bytes: &[
            0x41, 0xB8, 0x03, 0x03, 0xB2, 0x0E, 0x41, 0xB9, 0x01, 0x00, 0x00, 0x00,
            0x48, 0x8B, 0x48, 0x08, 0x8B, 0x50, 0x10, 0xE8, 0xAB, 0x51, 0x5C, 0xFF,
        ],
        resume_rva: 0x05B0_9D95,
        size_sig: (0x05B0_9DC4, [0x41, 0xB8, 0x00, 0x04, 0x00, 0x00]),
        store_sig: (0x05B0_9DDC, [0x48, 0x89, 0x3D, 0x05, 0x10, 0xEA, 0x03]),
        trap_sig: (0x005E_C474, [0xCC]),
        target_cap: 550,
    },
    PoolSite {
        name: "gate_a4b9970",
        global_rva: 0x0A4B_9970,
        pre_rva: 0x05B0_8956,
        pre_bytes: [0x48, 0x8B, 0x05, 0x93, 0x65, 0x0B, 0x05],
        hook_rva: 0x05B0_895D,
        hook_bytes: &[
            0x41, 0xB8, 0x82, 0x92, 0x38, 0x2D, 0x41, 0xB9, 0x01, 0x00, 0x00, 0x00,
            0x48, 0x8B, 0x48, 0x08, 0x8B, 0x50, 0x10, 0xE8, 0xCB, 0x65, 0x5C, 0xFF,
        ],
        resume_rva: 0x05B0_8975,
        size_sig: (0x05B0_89A4, [0x41, 0xB8, 0x58, 0x00, 0x00, 0x00]),
        store_sig: (0x05B0_89BC, [0x48, 0x89, 0x3D, 0xAD, 0x0F, 0x9B, 0x04]),
        trap_sig: (0x0174_7714, [0xCC]),
        target_cap: 500,
    },
    PoolSite {
        name: "gate_99aad68",
        global_rva: 0x099A_AD68,
        pre_rva: 0x05B0_8CD6,
        pre_bytes: [0x48, 0x8B, 0x05, 0x13, 0x62, 0x0B, 0x05],
        hook_rva: 0x05B0_8CDD,
        hook_bytes: &[
            0x41, 0xB8, 0x87, 0x9B, 0x1B, 0xC2, 0x41, 0xB9, 0x01, 0x00, 0x00, 0x00,
            0x48, 0x8B, 0x48, 0x08, 0x8B, 0x50, 0x10, 0xE8, 0x4B, 0x62, 0x5C, 0xFF,
        ],
        resume_rva: 0x05B0_8CF5,
        size_sig: (0x05B0_8D24, [0x41, 0xB8, 0x70, 0x09, 0x00, 0x00]),
        store_sig: (0x05B0_8D3C, [0x48, 0x89, 0x3D, 0x25, 0x20, 0xEA, 0x03]),
        trap_sig: (0x0152_6DE4, [0xCC]),
        target_cap: 550,
    },
    PoolSite {
        name: "gate_99aad78",
        global_rva: 0x099A_AD78,
        pre_rva: 0x05CA_E7C6,
        pre_bytes: [0x48, 0x8B, 0x05, 0x23, 0x07, 0xF1, 0x04],
        hook_rva: 0x05CA_E7CD,
        hook_bytes: &[
            0x41, 0xB8, 0x45, 0xC4, 0x5A, 0x97, 0x41, 0xB9, 0x01, 0x00, 0x00, 0x00,
            0x48, 0x8B, 0x48, 0x08, 0x8B, 0x50, 0x10, 0xE8, 0x5B, 0x07, 0x42, 0xFF,
        ],
        resume_rva: 0x05CA_E7E5,
        size_sig: (0x05CA_E814, [0x41, 0xB8, 0xE0, 0x13, 0x00, 0x00]),
        store_sig: (0x05CA_E82C, [0x48, 0x89, 0x3D, 0x45, 0xC5, 0xCF, 0x03]),
        trap_sig: (0x0533_0348, [0xCC]),
        target_cap: 3200,
    },
];

/// Builds a 31-byte `call_stub` replacement for a 5-byte `call CONFIG_LOOKUP_FN`.
/// Calls `lookup_fn` with the caller's intact `rcx`/`edx`/`r8d`/`r9d` arguments
/// and clamps `eax = max(eax, target_cap)` (unsigned) before returning.
fn build_clamp_stub(lookup_fn: usize, target_cap: u32) -> [u8; 31] {
    let mut stub = [0u8; 31];
    stub[0..4].copy_from_slice(&[0x48, 0x83, 0xEC, 0x28]); // sub rsp, 0x28
    stub[4..6].copy_from_slice(&[0x48, 0xB8]); // mov rax, lookup_fn
    stub[6..14].copy_from_slice(&(lookup_fn as u64).to_le_bytes());
    stub[14..16].copy_from_slice(&[0xFF, 0xD0]); // call rax
    stub[16..20].copy_from_slice(&[0x48, 0x83, 0xC4, 0x28]); // add rsp, 0x28
    stub[20] = 0xB9; // mov ecx, target_cap
    stub[21..25].copy_from_slice(&target_cap.to_le_bytes());
    stub[25..27].copy_from_slice(&[0x39, 0xC8]); // cmp eax, ecx
    stub[27..30].copy_from_slice(&[0x0F, 0x42, 0xC1]); // cmovb eax, ecx
    stub[30] = 0xC3; // ret
    stub
}

/// # Safety
/// `base` is the mapped title image for this build, idle at startup.
unsafe fn bytes_match(base: usize, rva: usize, expected: &[u8]) -> bool {
    // SAFETY: verified retail image range.
    unsafe { std::slice::from_raw_parts(base.wrapping_add(rva) as *const u8, expected.len()) == expected }
}

/// # Safety
/// `base` is the mapped title image of this build, and no title thread is running yet.
pub(super) unsafe fn install(base: usize) {
    let level = parse_level(std::env::var(SWITCH).ok().as_deref());
    let selected = match level {
        Level::Off => return,
        Level::Three => &SITES[..3],
        Level::All => &SITES[..],
    };
    // SAFETY: retail image verified before startup.
    if !unsafe { bytes_match(base, CONFIG_LOOKUP_FN, &CONFIG_LOOKUP_BYTES) } {
        tracing::warn!("vehicle pools: config lookup at +{CONFIG_LOOKUP_FN:#x} did not match; skipped");
        return;
    }
    // Validate every selected site and confirm all pool pointers are still null before patching any.
    for site in selected {
        let ok = unsafe {
            bytes_match(base, site.pre_rva, &site.pre_bytes)
                && bytes_match(base, site.hook_rva, site.hook_bytes)
                && bytes_match(base, site.resume_rva, &RESUME_BYTES)
                && bytes_match(base, site.size_sig.0, &site.size_sig.1)
                && bytes_match(base, site.store_sig.0, &site.store_sig.1)
                && bytes_match(base, site.trap_sig.0, &site.trap_sig.1)
                && (base.wrapping_add(site.global_rva) as *const usize).read_volatile() == 0
        };
        if !ok {
            tracing::warn!("vehicle pools: validation failed for {} (global +{:#x}); leaving all pools unchanged", site.name, site.global_rva);
            return;
        }
    }
    let lookup_fn = base.wrapping_add(CONFIG_LOOKUP_FN);
    let mut placed = 0usize;
    for site in selected {
        let stub = build_clamp_stub(lookup_fn, site.target_cap);
        // SAFETY: all sites were verified above, and the 5-byte `call` is replaced by a `call` to our 31-byte clamp stub.
        match unsafe { call_stub(base.wrapping_add(site.call_rva()), site.call_bytes(), &stub) } {
            Ok(()) => placed += 1,
            Err(why) => tracing::warn!("vehicle pools: {}: skipped ({why})", site.name),
        }
    }
    tracing::info!("vehicle pools: raised {placed}/{} pools ({SWITCH}={level:?})", selected.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_parsing_defaults_off_and_supports_three_or_all() {
        assert_eq!(parse_level(None), Level::Off);
        assert_eq!(parse_level(Some("0")), Level::Off);
        assert_eq!(parse_level(Some("off")), Level::Off);
        assert_eq!(parse_level(Some("3")), Level::Three);
        assert_eq!(parse_level(Some("1")), Level::All);
        assert_eq!(parse_level(Some("all")), Level::All);
        assert_eq!(parse_level(Some(" YES ")), Level::All);
    }

    #[test]
    fn every_site_calls_config_lookup_and_excludes_fixed_bucket_pool() {
        for site in &SITES {
            assert_ne!(site.global_rva, 0x0A21_B6A0, "0xA21_B6A0 must stay at 300");
            let call = site.call_bytes();
            assert_eq!(call[0], 0xE8, "{}: trailing call opcode", site.name);
            let rel = i32::from_le_bytes(call[1..5].try_into().unwrap()) as isize;
            let next = site.call_rva() + 5;
            assert_eq!(next, site.resume_rva, "{}: resume mismatch", site.name);
            assert_eq!(next.wrapping_add_signed(rel), CONFIG_LOOKUP_FN, "{}: call target mismatch", site.name);
            let stub = build_clamp_stub(0x1_450C_EF40, site.target_cap);
            assert_eq!(stub.len(), 31);
            assert_eq!(u32::from_le_bytes(stub[21..25].try_into().unwrap()), site.target_cap);
            assert_eq!(stub[30], 0xC3);
        }
    }
}
