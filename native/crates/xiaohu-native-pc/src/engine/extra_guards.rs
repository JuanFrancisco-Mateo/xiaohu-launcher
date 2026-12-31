//! Additional crash guards for single-player faults verified on build 1.0.2.1.
//!
//! Switch: `XIAOHU_NATIVE_EXTRA_CRASH_GUARDS=1` (off by default).
//! Every guard compares all code sites it relies on before patching a single byte,
//! uses the title's own clean fallback path, and adds no work on valid paths.
//! Sources and authors are listed in `native/CREDITS.md`.

use xiaohu_native_loader::{DetourError, call_stub_sized};

const SWITCH: &str = "XIAOHU_NATIVE_EXTRA_CRASH_GUARDS";

struct Site {
    at: usize,
    code: &'static [u8],
}

fn enabled() -> bool {
    std::env::var(SWITCH).ok().is_some_and(|v| is_on(&v))
}

fn is_on(text: &str) -> bool {
    matches!(text.trim().trim_matches('"').trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
}

/// `jmp [rip+0]` followed by an absolute 64-bit target.
fn jump_to(target: usize) -> [u8; 14] {
    let mut code = [0xFF, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    code[6..].copy_from_slice(&(target as u64).to_le_bytes());
    code
}

/// Indirect call preserving caller stack alignment and shadow space:
/// `call [rip+2]; jmp +8; <u64 target>`.
fn call_abs(target: usize) -> [u8; 16] {
    let mut code = [0xFF, 0x15, 0x02, 0x00, 0x00, 0x00, 0xEB, 0x08, 0, 0, 0, 0, 0, 0, 0, 0];
    code[8..].copy_from_slice(&(target as u64).to_le_bytes());
    code
}

/// # Safety
/// `base` is the mapped title image containing every site.
unsafe fn matches_all(base: usize, sites: &[Site]) -> Option<usize> {
    for site in sites {
        let ptr = base.wrapping_add(site.at) as *const u8;
        // SAFETY: caller guarantees `base` holds the verified retail image.
        if unsafe { std::slice::from_raw_parts(ptr, site.code.len()) } != site.code {
            return Some(site.at);
        }
    }
    None
}

// ---- 1. Full component pool (`+0xF9_7642`, pool `0x99AAEE8`) ---------------------------------------------------------------------------
// When the component pool's free list is empty (`0x1FFFE`), the title traps with `int3` at `+0xF9_7708`.
// Its caller handles a null return cleanly (`+0xF9_771F`).

const COMP_AT: usize = 0xF9_7642;
const COMP_BYTES: [u8; 15] = [0x3D, 0xFE, 0xFF, 0x01, 0x00, 0x0F, 0x84, 0xBB, 0x00, 0x00, 0x00, 0x48, 0x8B, 0x5A, 0x28];
const COMP_NONE: usize = 0xF9_771F;
const COMP_SITES: [Site; 3] = [
    Site { at: COMP_AT, code: &COMP_BYTES },
    Site { at: COMP_NONE, code: &[0x31, 0xDB, 0xEB, 0xD6] },
    Site { at: COMP_NONE - 0x26, code: &[0x48, 0x89, 0xD8, 0x48, 0x83, 0xC4, 0x20, 0x5B, 0x5F, 0x5E, 0x41, 0x5E, 0x41, 0x5F, 0xC3] },
];

fn stub_component_pool(base: usize) -> Vec<u8> {
    let mut code = vec![0x3D, 0xFE, 0xFF, 0x01, 0x00, 0x75, 14]; // cmp eax, 0x1FFFE; jne +14
    code.extend_from_slice(&jump_to(base.wrapping_add(COMP_NONE)));
    code.extend_from_slice(&COMP_BYTES[11..]); // mov rbx, [rdx+0x28]
    code.extend_from_slice(&jump_to(base.wrapping_add(COMP_AT + COMP_BYTES.len())));
    code
}

// ---- 2. World unload `int3` (`+0x81_0BB0`) ----------------------------------------------------------------------------------------------
// Loading a save destroys objects from a list; one can already be destroyed with another and hit `int3` at `+0x81_0BC2`.
// Keep the title's registration check (`+0x4F6_65E0`) and return cleanly when unregistered.

const UNLOAD_AT: usize = 0x81_0BB0;
const UNLOAD_BYTES: [u8; 19] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x89, 0xCE,
    0xE8, 0x22, 0x5A, 0x75, 0x04,
    0x84, 0xC0, 0x75, 0x01, 0xCC,
];
const UNLOAD_REGISTERED: usize = 0x4F6_65E0;
const UNLOAD_SITES: [Site; 1] = [Site { at: UNLOAD_AT, code: &UNLOAD_BYTES }];

fn stub_world_unload(base: usize) -> Vec<u8> {
    let mut code = UNLOAD_BYTES[..9].to_vec();
    code.extend_from_slice(&[0x48, 0xB8]); // mov rax, registered
    code.extend_from_slice(&(base.wrapping_add(UNLOAD_REGISTERED) as u64).to_le_bytes());
    code.extend_from_slice(&[0xFF, 0xD0, 0x84, 0xC0, 0x74, 14]); // call rax; test al, al; jz +14
    code.extend_from_slice(&jump_to(base.wrapping_add(UNLOAD_AT + UNLOAD_BYTES.len())));
    code.extend_from_slice(&[0x48, 0x83, 0xC4, 0x30, 0x5B, 0x5F, 0x5E, 0xC3]);
    code
}

// ---- 3. Frame flip deleted-vtable `ud2` (`+0x9B_2AF4`) ----------------------------------------------------------------------------------
// A double-buffer flip deletes `[rsi+18h]` through its vtable; if already torn down, its first vtable entry is the pure-virtual stop
// (`ud2` at `+0x21B_9C40`). Skip the virtual call while still clearing the slot.

const FLIP_AT: usize = 0x9B_2AF4;
const FLIP_BYTES: [u8; 17] = [
    0x48, 0x8B, 0x4E, 0x18, 0x48, 0x85, 0xC9, 0x74, 0x0A, 0x48, 0x8B, 0x01, 0xBA, 0x01, 0x00, 0x00, 0x00,
];
const FLIP_CALL_AT: usize = FLIP_AT + FLIP_BYTES.len();
const STOP_AT: usize = 0x21B_9C40;
const FLIP_SITES: [Site; 3] = [
    Site { at: FLIP_AT, code: &FLIP_BYTES },
    Site { at: FLIP_CALL_AT, code: &[0xFF, 0x10] },
    Site { at: STOP_AT, code: &[0x0F, 0x0B] },
];

fn stub_frame_flip(base: usize) -> Vec<u8> {
    let mut code = vec![
        0x48, 0x8B, 0x4E, 0x18, // mov rcx, [rsi+18h]
        0x48, 0x85, 0xC9,       // test rcx, rcx
        0x74, 37,               // jz skip
        0x48, 0x8B, 0x01,       // mov rax, [rcx]
        0x49, 0xB8,             // mov r8, stop
    ];
    code.extend_from_slice(&(base.wrapping_add(STOP_AT) as u64).to_le_bytes());
    code.extend_from_slice(&[
        0x4C, 0x39, 0x00,             // cmp [rax], r8
        0x74, 19,                     // je skip
        0xBA, 0x01, 0x00, 0x00, 0x00, // mov edx, 1
    ]);
    code.extend_from_slice(&jump_to(base.wrapping_add(FLIP_CALL_AT)));
    code.extend_from_slice(&jump_to(base.wrapping_add(FLIP_CALL_AT + 2)));
    code
}

// ---- 4. Ground check null contact list (`+0x33A_E923`) ----------------------------------------------------------------------------------
// A character's ground check can see a non-zero contact count at `[rsi+1Eh]` while `[rsi]` is already null (e.g. during a teleport).
// Treat a null list as zero contacts via the function's own no-contact path at `+0x33A_E9D3`.

const GROUND_AT: usize = 0x33A_E923;
const GROUND_BYTES: [u8; 21] = [
    0x0F, 0xB7, 0x5E, 0x1E, 0x66, 0x85, 0xDB, 0x0F, 0x84, 0xA3, 0x00, 0x00, 0x00,
    0x80, 0xBC, 0x24, 0xD8, 0x00, 0x00, 0x00, 0x00,
];
const GROUND_PATCH_LEN: usize = 13;
const GROUND_NONE: usize = 0x33A_E9D3;
const GROUND_SITES: [Site; 2] = [
    Site { at: GROUND_AT, code: &GROUND_BYTES },
    Site { at: GROUND_NONE, code: &[0x66, 0x85, 0xDB, 0x0F, 0x95, 0xC0] },
];

fn stub_ground_check(base: usize) -> Vec<u8> {
    let mut code = vec![
        0x0F, 0xB7, 0x5E, 0x1E, // movzx ebx, word [rsi+1Eh]
        0x66, 0x85, 0xDB,       // test bx, bx
        0x74, 20,               // jz none
        0x48, 0x83, 0x3E, 0x00, // cmp qword [rsi], 0
        0x74, 14,               // jz none
    ];
    code.extend_from_slice(&jump_to(base.wrapping_add(GROUND_AT + GROUND_PATCH_LEN)));
    code.extend_from_slice(&[0x31, 0xDB]); // xor ebx, ebx
    code.extend_from_slice(&jump_to(base.wrapping_add(GROUND_NONE)));
    code
}

// ---- 5. Vehicle contact surface null (`+0x2C_7B4C`) -------------------------------------------------------------------------------------
// The contact pass reloads the surface pointer into `rdx` and passes it to `+0x26_E850`, which faults reading `[r14+38h]` when null.
// Take the caller's own zero-contact path at `+0x2C_7808` before entering the sampler.

const CONTACT_AT: usize = 0x2C_7B4C;
const CONTACT_CALL: [u8; 5] = [0xE8, 0xFF, 0x6C, 0xFA, 0xFF];
const CONTACT_SAMPLER: usize = 0x26_E850;
const CONTACT_EMPTY: usize = 0x2C_7808;
const CONTACT_SITES: [Site; 4] = [
    Site {
        at: 0x2C_7B38,
        code: &[
            0x48, 0x8B, 0x14, 0x08, 0x8B, 0x4C, 0x24, 0x30, 0x89, 0x4C, 0x24, 0x20,
            0x48, 0x8D, 0x8C, 0x24, 0xC0, 0x00, 0x00, 0x00,
        ],
    },
    Site { at: 0x2C_75AE, code: &[0xC5, 0xC8, 0x57, 0xF6] },
    Site { at: CONTACT_AT, code: &[0xE8, 0xFF, 0x6C, 0xFA, 0xFF, 0xC5, 0xF8, 0x28, 0x84, 0x24, 0xC0, 0x00, 0x00, 0x00] },
    Site {
        at: CONTACT_EMPTY,
        code: &[
            0xC4, 0xC1, 0x78, 0x29, 0xB4, 0x3E, 0x50, 0x24, 0x00, 0x00,
            0x4D, 0x8D, 0x8C, 0x3E, 0x10, 0x1C, 0x00, 0x00,
        ],
    },
];

fn stub_contact_surface(base: usize) -> Vec<u8> {
    let mut code = vec![0x48, 0x85, 0xD2, 0x74, 30]; // test rdx, rdx; jz empty
    code.extend_from_slice(&call_abs(base.wrapping_add(CONTACT_SAMPLER)));
    code.extend_from_slice(&jump_to(base.wrapping_add(CONTACT_AT + CONTACT_CALL.len())));
    code.extend_from_slice(&jump_to(base.wrapping_add(CONTACT_EMPTY)));
    code
}

// ---- 6. Missing model info in ped flags (`+0x62_568F`) ----------------------------------------------------------------------------------
// Reads `[rax+15h]` without checking whether `+0x4EF_6280` returned null. Take the function's no-flags path at `+0x62_54D2`.

const MODEL_FLAGS_AT: usize = 0x62_568F;
const MODEL_FLAGS_BYTES: [u8; 14] = [
    0x48, 0x89, 0xCB, 0x8B, 0x89, 0x9C, 0x00, 0x00, 0x00, 0xE8, 0xE3, 0x0B, 0x8D, 0x04,
];
const MODEL_FLAGS_NONE: usize = 0x62_54D2;
const MODEL_INFO_FN: usize = 0x4EF_6280;
const MODEL_FLAGS_SITES: [Site; 2] = [
    Site { at: MODEL_FLAGS_AT, code: &MODEL_FLAGS_BYTES },
    Site { at: MODEL_FLAGS_NONE, code: &[0xE8, 0x89, 0x0C, 0x8D, 0x04] },
];

fn stub_model_flags(base: usize) -> Vec<u8> {
    let mut code = MODEL_FLAGS_BYTES[..9].to_vec();
    code.extend_from_slice(&call_abs(base.wrapping_add(MODEL_INFO_FN)));
    code.extend_from_slice(&[0x48, 0x85, 0xC0, 0x74, 14]); // test rax, rax; jz none
    code.extend_from_slice(&jump_to(base.wrapping_add(MODEL_FLAGS_AT + MODEL_FLAGS_BYTES.len())));
    code.extend_from_slice(&[0x48, 0x89, 0xD9]); // mov rcx, rbx
    code.extend_from_slice(&jump_to(base.wrapping_add(MODEL_FLAGS_NONE)));
    code
}

// ---- 7. Ranked-parts stack list overflow (`+0x388_B703`) --------------------------------------------------------------------------------
// Each frame's part-ranking loop writes into a stack array `[rdi .. rbp-0x40]` (16-byte entries) without checking bounds.
// Skip excess entries via the loop's own continuation at `+0x388_B749`.

const RANK_AT: usize = 0x388_B703;
const RANK_BYTES: [u8; 16] = [
    0x41, 0x0F, 0xB6, 0x54, 0x0E, 0x30, 0xC5, 0xEA, 0x2A, 0xC2, 0x49, 0x63, 0xD5, 0x41, 0xFF, 0xC5,
];
const RANK_NEXT: usize = 0x388_B749;
const RANK_SITES: [Site; 4] = [
    Site { at: RANK_AT, code: &RANK_BYTES },
    Site { at: RANK_NEXT, code: &[0x48, 0xFF, 0xC1, 0x48, 0x39, 0xC8, 0x75, 0x8B] },
    Site { at: 0x388_B57C, code: &[0x48, 0x83, 0xEC, 0x48, 0x48, 0x8D, 0x6C, 0x24, 0x40] },
    Site { at: 0x388_B5D1, code: &[0x48, 0x29, 0xC4, 0x48, 0x89, 0xE7, 0x4C, 0x89, 0x7D, 0xC8] },
];

fn stub_ranked_parts(base: usize) -> Vec<u8> {
    let mut code = vec![
        0x48, 0x8D, 0x55, 0xC0, // lea rdx, [rbp-40h]
        0x48, 0x29, 0xFA,       // sub rdx, rdi
        0x48, 0xC1, 0xEA, 0x04, // shr rdx, 4
        0x41, 0x39, 0xD5,       // cmp r13d, edx
        0x73, 30,               // jae full
    ];
    code.extend_from_slice(&RANK_BYTES);
    code.extend_from_slice(&jump_to(base.wrapping_add(RANK_AT + RANK_BYTES.len())));
    code.extend_from_slice(&jump_to(base.wrapping_add(RANK_NEXT)));
    code
}

struct Entry {
    name: &'static str,
    patch_at: usize,
    old: &'static [u8],
    sites: &'static [Site],
    build: fn(usize) -> Vec<u8>,
}

const ENTRIES: &[Entry] = &[
    Entry { name: "component_pool", patch_at: COMP_AT, old: &COMP_BYTES, sites: &COMP_SITES, build: stub_component_pool },
    Entry { name: "world_unload", patch_at: UNLOAD_AT, old: &UNLOAD_BYTES, sites: &UNLOAD_SITES, build: stub_world_unload },
    Entry { name: "frame_flip", patch_at: FLIP_AT, old: &FLIP_BYTES, sites: &FLIP_SITES, build: stub_frame_flip },
    Entry { name: "ground_check", patch_at: GROUND_AT, old: GROUND_BYTES.split_at(GROUND_PATCH_LEN).0, sites: &GROUND_SITES, build: stub_ground_check },
    Entry { name: "contact_surface", patch_at: CONTACT_AT, old: &CONTACT_CALL, sites: &CONTACT_SITES, build: stub_contact_surface },
    Entry { name: "model_flags", patch_at: MODEL_FLAGS_AT, old: &MODEL_FLAGS_BYTES, sites: &MODEL_FLAGS_SITES, build: stub_model_flags },
    Entry { name: "ranked_parts", patch_at: RANK_AT, old: &RANK_BYTES, sites: &RANK_SITES, build: stub_ranked_parts },
];

/// # Safety
/// `base` is the mapped title image of this build, and no title thread is running yet.
pub(super) unsafe fn install(base: usize) {
    if !enabled() {
        return;
    }
    let mut placed = 0usize;
    for entry in ENTRIES {
        if entry.name == "contact_surface" && super::title_ends::wheel_ground::is_placed() {
            tracing::info!("extra crash guards: contact_surface already placed by title_ends::wheel_ground");
            continue;
        }
        // SAFETY: verified retail image, idle at startup.
        if let Some(mismatch) = unsafe { matches_all(base, entry.sites) } {
            tracing::warn!("extra crash guards: {}: title+{mismatch:#x} did not match; skipped", entry.name);
            continue;
        }
        let stub = (entry.build)(base);
        // SAFETY: exact displaced bytes were just verified, and `stub` jumps back into the title or returns cleanly.
        let res: Result<(), DetourError> = unsafe { call_stub_sized(base.wrapping_add(entry.patch_at), entry.old, &stub, true) };
        match res {
            Ok(()) => {
                placed += 1;
                tracing::info!("extra crash guards: {} placed", entry.name);
            }
            Err(why) => tracing::warn!("extra crash guards: {}: skipped ({why})", entry.name),
        }
    }
    tracing::info!("extra crash guards: {placed}/{} placed ({SWITCH}=1)", ENTRIES.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_is_off_unless_explicitly_enabled() {
        for off in ["", "0", "off", "false", "no", "maybe"] {
            assert!(!is_on(off), "{off:?}");
        }
        for on in ["1", "on", "YES", " true ", "\"1\""] {
            assert!(is_on(on), "{on:?}");
        }
    }

    #[test]
    fn every_guard_fits_loader_limits_and_branches_to_exact_targets() {
        const BASE: usize = 0x1_4000_0000;
        for entry in ENTRIES {
            assert!((5..=19).contains(&entry.old.len()), "{}: old len {}", entry.name, entry.old.len());
            let stub = (entry.build)(BASE);
            assert!(!stub.is_empty() && stub.len() <= 256, "{}: stub len {}", entry.name, stub.len());
        }
        // Check exact branch landing offsets for each stub.
        let s = stub_component_pool(BASE);
        assert_eq!(&s[7 + usize::from(s[6])..][..4], &COMP_BYTES[11..]);
        let s = stub_world_unload(BASE);
        assert_eq!(&s[25 + usize::from(s[24])..], &[0x48, 0x83, 0xC4, 0x30, 0x5B, 0x5F, 0x5E, 0xC3]);
        let s = stub_frame_flip(BASE);
        assert_eq!(9 + usize::from(s[8]), 46);
        assert_eq!(27 + usize::from(s[26]), 46);
        assert_eq!(&s[46..], &jump_to(BASE + FLIP_CALL_AT + 2));
        let s = stub_ground_check(BASE);
        assert_eq!(9 + usize::from(s[8]), 29);
        assert_eq!(15 + usize::from(s[14]), 29);
        assert_eq!(&s[29..31], &[0x31, 0xDB]);
        let s = stub_contact_surface(BASE);
        assert_eq!(5 + usize::from(s[4]), 35);
        assert_eq!(&s[35..], &jump_to(BASE + CONTACT_EMPTY));
        let s = stub_model_flags(BASE);
        assert_eq!(30 + usize::from(s[29]), 44);
        assert_eq!(&s[44..47], &[0x48, 0x89, 0xD9]);
        let s = stub_ranked_parts(BASE);
        assert_eq!(16 + usize::from(s[15]), 46);
        assert_eq!(&s[46..], &jump_to(BASE + RANK_NEXT));
    }
}
