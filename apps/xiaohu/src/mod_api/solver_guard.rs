//! Guards the retail 1.0.2.1 physics island solver against a null-constraint write
//! (`title+0x4BAFF01`, write to `0x48`) exposed when a mod freezes the title clock.
//!
//! **Root cause (proven in retail 1.0.2.1 PE + crash logs `opus-film39-234214` / `235410`).**
//! When a mod stops the title clock (`mod_clock == 1`, `mod_api.rs` `game_step` zeroes
//! `[0xABBEF4C]` `dt = 0.0f` while leaving physics running), multiple unguarded `1 / dt` paths
//! produce `+Inf` and `0 * +Inf = -nan(ind)` (`0xFFC00000`) forces and torques on active
//! rigid-body colliders (notably vehicle suspension `0x51396F0` -> `0x4EBD140` -> `0x5135720`
//! -> `0x5134930` -> `0x26E6C0` -> `phCollider::ApplyForceAndTorque` `0x4448330`, as well as
//! hitch/attachment springs `0x389DA10` -> `0x850E10` and object physics `0x3AF45E0` /
//! `0x3AEF270`). Because `0x26E6C0` calls `vtable+0x48` (`0x4448330`) before `vtable+0x78`
//! (`0x55C2500`, `SaveVelocity`), both `[collider+0xD0/+0xE0]` (`vel_lin`/`vel_ang`) and
//! `[collider+0x150/+0x160]` (`saved_vel_lin`/`saved_vel_ang`) become `-nan(ind)`.
//!
//! On iteration 0 of the island constraint solver (`0x4BAEF60`), `0x5336410` computes
//! `lin_err = -nan(ind)` and `ang_err = -nan(ind)`. For a 0-constraint, 1-collider island
//! (`[island+0x00] == 0`, `[island+0x08] == 0`, `[workspace+0x14] == 1`), `r13`
//! (`worst_constraint`) is never assigned and stays NULL. At `0x4BAF432`, `0x4BAEF60` calls
//! `0x4BAFE10(&conv_state, island, workspace, worst_constraint=NULL, lin_err, ang_err, 0)`.
//! Seeing non-finite error with `skip_recovery == 0`, `0x4BAFE10` enters divergence recovery
//! at `0x4BAFEFE` without checking `r9 != NULL` and faults at `0x4BAFF01`:
//! `mov qword ptr [r9+0x48], 0`.
//!
//! **What this guard does.**
//! Installed only inside `mod_api::attach()` (zero effect when the camera suite / mod host
//! API is off), gated by `XIAOHU_FREEZE_SOLVER_GUARD` (default on; `0`/`off`/`false`/`no`
//! disables). After verifying exact bytes at `0x4BAF410..0x4BAF44F`, `0x4BAFE10..0x4BAFE30`,
//! and `0x4BAFEF3..0x4BAFF1B`, redirects the sole `skip_recovery == 0` call site `0x4BAF432`:
//! - Non-null `worst_constraint` (or `skip_recovery != 0`): forwards directly to `0x4BAFE10`.
//! - Null `worst_constraint` with `skip_recovery == 0`: calls `0x4BAFE10` with
//!   `skip_recovery = 1`. When the title returns `0` (normal finite iteration), returns `0`
//!   unchanged. When it returns non-zero (proving `0x4BAFE10` would have entered `0x4BAFEFE`
//!   and crashed on `[0x48]`), sets `conv_state->flags |= 0x02` (the title's own loop-exit bit
//!   checked at `0x4BAF437..0x4BAF44D`), resets `conv_state->div_count = 0`, scrubs non-finite
//!   `x/y/z` velocity/force lanes on the island's colliders (restoring finite saved velocities
//!   when available, else zeroing, never touching lane 3), and logs once.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use xiaohu_core::mod_api::mod_clock_command;

const SWITCH: &str = "XIAOHU_FREEZE_SOLVER_GUARD";

/// Code block in `0x4BAEF60` spanning argument setup, `call 0x4BAFE10` at `+34` (`0x4BAF432`),
/// and the post-call `conv_state->flags & 0x02` loop-exit check (`0x4BAF437..0x4BAF44F`).
const CALL_BLOCK_RVA: usize = 0x04BA_F410;
const CALL_AT_OFFSET: usize = 34;
const CALL_SITE_RVA: usize = CALL_BLOCK_RVA + CALL_AT_OFFSET; // 0x04BA_F432
const CALL_BLOCK_CODE: [u8; 63] = [
    // 0x4baf410: lea rcx, [rsp+0x98]
    0x48, 0x8D, 0x8C, 0x24, 0x98, 0x00, 0x00, 0x00,
    // 0x4baf418: mov rdx, rbx
    0x48, 0x89, 0xDA,
    // 0x4baf41b: mov r8, rsi
    0x49, 0x89, 0xF0,
    // 0x4baf41e: mov r9, r13
    0x4D, 0x89, 0xE9,
    // 0x4baf421: mov byte ptr [rsp+0x30], 0
    0xC6, 0x44, 0x24, 0x30, 0x00,
    // 0x4baf426: vmovss [rsp+0x28], xmm1
    0xC5, 0xFA, 0x11, 0x4C, 0x24, 0x28,
    // 0x4baf42c: vmovss [rsp+0x20], xmm0
    0xC5, 0xFA, 0x11, 0x44, 0x24, 0x20,
    // 0x4baf432: call 0x4bafe10
    0xE8, 0xD9, 0x09, 0x00, 0x00,
    // 0x4baf437: mov sil, [rsp+0x98]
    0x40, 0x8A, 0xB4, 0x24, 0x98, 0x00, 0x00, 0x00,
    // 0x4baf43f: and sil, 0x2
    0x40, 0x80, 0xE6, 0x02,
    // 0x4baf443: shr sil, 1
    0x40, 0xD0, 0xEE,
    // 0x4baf446: or sil, dil
    0x40, 0x08, 0xFE,
    // 0x4baf449: test sil, 0x1
    0x40, 0xF6, 0xC6, 0x01,
    // 0x4baf44d: je 0x4baf46f
    0x74, 0x20,
];

/// Prologue of `0x4BAFE10` (`check_convergence_and_recover`).
const TARGET_RVA: usize = 0x04BA_FE10;
const TARGET_ENTRY_CODE: [u8; 32] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53,
    0x48, 0x83, 0xEC, 0x28,
    0xC5, 0xF9, 0x6E, 0x84, 0x24, 0x88, 0x00, 0x00, 0x00,
    0xC5, 0xF9, 0x6E, 0x8C, 0x24, 0x80, 0x00, 0x00, 0x00,
    0x8A, 0x01,
];

/// Divergence recovery entry in `0x4BAFE10`: `skip_recovery` check (`0x4BAFEF6`) followed by
/// the unguarded null write `mov qword ptr [r9+0x48], 0` at `0x4BAFF01`.
const NULL_SITE_RVA: usize = 0x04BA_FEF3;
const NULL_SITE_CODE: [u8; 40] = [
    // 0x4bafef3: mov bpl, 1
    0x40, 0xB5, 0x01,
    // 0x4bafef6: test cl, cl; jne 0x4baffb1
    0x84, 0xC9, 0x0F, 0x85, 0xB3, 0x00, 0x00, 0x00,
    // 0x4bafefe: mov rcx, r9; mov qword ptr [r9+0x48], 0
    0x4C, 0x89, 0xC9, 0x49, 0xC7, 0x41, 0x48, 0x00, 0x00, 0x00, 0x00,
    // 0x4baff09: call 0x9b3a80
    0xE8, 0x72, 0x3B, 0xE0, 0xFB,
    // 0x4baff0e: or byte ptr [rbx], 1
    0x80, 0x0B, 0x01,
    // 0x4baff11: mov dword ptr [rbx+0xc], 0
    0xC7, 0x43, 0x0C, 0x00, 0x00, 0x00, 0x00,
    // 0x4baff18: mov eax, [rdi+0x14]
    0x8B, 0x47, 0x14,
];

/// `conv_state` offsets (verified at `0x4BAF437`, `0x4BAFF0E`, `0x4BAFF11`).
const CONV_FLAGS_OFF: usize = 0x00;
const CONV_FLAG_ABORT_LOOP: u8 = 0x02;
const CONV_DIV_COUNT_OFF: usize = 0x0C;

/// `island` constraint counts (verified at `0x4BAFF5C`, `0x4BAFF81`).
const ISLAND_PTR_CONSTRAINTS_OFF: usize = 0x00;
const ISLAND_INLINE_CONSTRAINTS_OFF: usize = 0x08;

/// `workspace` collider array (verified at `0x4BAFF18`, `0x4BAFF25`, `0x4BAFF50`).
const WORKSPACE_NUM_COLLIDERS_OFF: usize = 0x14;
const WORKSPACE_ENTRIES_OFF: usize = 0x30;
const WORKSPACE_ENTRY_STRIDE: usize = 0x20;
const MAX_SCRUB_COLLIDERS: usize = 4096;

/// `phCollider` layout (verified in `0x5336410`, `0x4F46BD0`, `0x4F46BE0`, `0x55C2500`, `0x4448330`).
const COLLIDER_VEL_LIN_OFF: usize = 0xD0;
const COLLIDER_VEL_ANG_OFF: usize = 0xE0;
const COLLIDER_SAVED_VEL_LIN_OFF: usize = 0x150;
const COLLIDER_SAVED_VEL_ANG_OFF: usize = 0x160;
const COLLIDER_FLAGS_OFF: usize = 0x26E;
const COLLIDER_FLAG_ARTICULATED: u8 = 0x02;
const COLLIDER_FORCE_OFF: usize = 0x270;
const COLLIDER_TORQUE_OFF: usize = 0x280;
const COLLIDER_ART_NUM_LINKS_OFF: usize = 0x30C;
const COLLIDER_ART_LINKS_OFF: usize = 0x310;

type CheckConvergenceFn = unsafe extern "system" fn(
    conv_state: *mut u8,
    island: *mut u8,
    workspace: *mut u8,
    worst_constraint: *mut u8,
    lin_err: f32,
    ang_err: f32,
    skip_recovery: u8,
) -> u8;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static AVERTED: AtomicU64 = AtomicU64::new(0);

fn switch_disabled(asked: Option<&str>) -> bool {
    asked.is_some_and(|raw| {
        let s = raw.trim();
        s == "0"
            || s.eq_ignore_ascii_case("off")
            || s.eq_ignore_ascii_case("false")
            || s.eq_ignore_ascii_case("no")
    })
}

fn signatures_ok<'a>(size: usize, read: impl Fn(usize, usize) -> &'a [u8]) -> bool {
    let check = |rva: usize, expected: &[u8]| {
        rva.checked_add(expected.len())
            .is_some_and(|end| end <= size)
            && read(rva, expected.len()) == expected
    };
    check(CALL_BLOCK_RVA, &CALL_BLOCK_CODE)
        && check(TARGET_RVA, &TARGET_ENTRY_CODE)
        && check(NULL_SITE_RVA, &NULL_SITE_CODE)
}

#[inline]
fn vec3_finite(v: [f32; 3]) -> bool {
    v[0].is_finite() && v[1].is_finite() && v[2].is_finite()
}

/// Replaces `x/y/z` at `dst` only if at least one lane is non-finite (never touches lane 3).
/// If `fallback` is `Some` and finite, copies it; otherwise writes `[0.0; 3]`.
///
/// # Safety
/// `dst` (and `fallback`, if `Some`) must point to valid, aligned or unaligned `[f32; 3]`.
unsafe fn scrub_vec3(dst: *mut u8, fallback: Option<*const u8>) -> bool {
    // SAFETY: caller guarantees valid `[f32; 3]` storage.
    unsafe {
        let cur = (dst as *const [f32; 3]).read_unaligned();
        if vec3_finite(cur) {
            return false;
        }
        let replacement = fallback
            .map(|fb| (fb as *const [f32; 3]).read_unaligned())
            .filter(|&v| vec3_finite(v))
            .unwrap_or([0.0; 3]);
        (dst as *mut [f32; 3]).write_unaligned(replacement);
        true
    }
}

/// Scrubs non-finite velocities and accumulated forces on every collider in `workspace`.
/// Returns `(colliders_seen, colliders_scrubbed)`.
///
/// # Safety
/// `workspace` must be null or a live `0x4BAEF60` solver workspace on the current worker thread.
unsafe fn scrub_workspace_colliders(workspace: *mut u8) -> (usize, usize) {
    if workspace.is_null() {
        return (0, 0);
    }
    // SAFETY: verified offsets from `0x4BAFF18..0x4BAFF5A` and `0x53364D3..0x5336690`.
    unsafe {
        let count = usize::from((workspace.add(WORKSPACE_NUM_COLLIDERS_OFF) as *const u16).read_unaligned())
            .min(MAX_SCRUB_COLLIDERS);
        if count == 0 {
            return (0, 0);
        }
        let entries = (workspace.add(WORKSPACE_ENTRIES_OFF) as *const *const u8).read_unaligned();
        if entries.is_null() {
            return (count, 0);
        }
        let mut scrubbed = 0usize;
        for i in 0..count {
            let entry = entries.add(i * WORKSPACE_ENTRY_STRIDE);
            let collider = (entry as *const *mut u8).read_unaligned();
            if collider.is_null() {
                continue;
            }
            let flags = *collider.add(COLLIDER_FLAGS_OFF);
            let mut touched = false;
            if (flags & COLLIDER_FLAG_ARTICULATED) == 0 {
                touched |= scrub_vec3(
                    collider.add(COLLIDER_VEL_LIN_OFF),
                    Some(collider.add(COLLIDER_SAVED_VEL_LIN_OFF)),
                );
                touched |= scrub_vec3(
                    collider.add(COLLIDER_VEL_ANG_OFF),
                    Some(collider.add(COLLIDER_SAVED_VEL_ANG_OFF)),
                );
                touched |= scrub_vec3(collider.add(COLLIDER_SAVED_VEL_LIN_OFF), None);
                touched |= scrub_vec3(collider.add(COLLIDER_SAVED_VEL_ANG_OFF), None);
                touched |= scrub_vec3(collider.add(COLLIDER_FORCE_OFF), None);
                touched |= scrub_vec3(collider.add(COLLIDER_TORQUE_OFF), None);
            } else {
                let num_links = usize::from(*collider.add(COLLIDER_ART_NUM_LINKS_OFF));
                for j in 0..num_links {
                    let link = (collider.add(COLLIDER_ART_LINKS_OFF + j * size_of::<usize>())
                        as *const *mut u8)
                        .read_unaligned();
                    if link.is_null() {
                        continue;
                    }
                    touched |= scrub_vec3(link.add(COLLIDER_VEL_LIN_OFF), None);
                    touched |= scrub_vec3(link.add(COLLIDER_VEL_ANG_OFF), None);
                }
            }
            if touched {
                scrubbed += 1;
            }
        }
        (count, scrubbed)
    }
}

/// Pure core of the `0x4BAF432` detour, parameterized on `orig` and `on_averted` for unit testing.
///
/// # Safety
/// Arguments must satisfy `0x4BAFE10`'s contract.
#[allow(clippy::too_many_arguments)]
unsafe fn handle_convergence(
    orig: CheckConvergenceFn,
    conv_state: *mut u8,
    island: *mut u8,
    workspace: *mut u8,
    worst_constraint: *mut u8,
    lin_err: f32,
    ang_err: f32,
    skip_recovery: u8,
    on_averted: impl FnOnce(usize, usize),
) -> u8 {
    if !worst_constraint.is_null() || skip_recovery != 0 {
        // SAFETY: fast passthrough to the verified title function.
        return unsafe {
            orig(
                conv_state,
                island,
                workspace,
                worst_constraint,
                lin_err,
                ang_err,
                skip_recovery,
            )
        };
    }

    // With `worst_constraint == NULL` and `skip_recovery == 0`, probe `0x4BAFE10` using its own
    // `skip_recovery = 1` flag (`0x4BAFEF6`):
    // - returns 0: normal finite iteration (would not have reached `0x4BAFEFE`); no side effects.
    // - returns 1: `0x4BAFE10` would have executed `0x4BAFF01: mov [r9+0x48], 0` with r9 == NULL.
    // SAFETY: verified target function; `skip_recovery = 1` skips `0x4BAFEFE..0x4BAFFB0`.
    let diverged = unsafe {
        orig(
            conv_state,
            island,
            workspace,
            worst_constraint,
            lin_err,
            ang_err,
            1,
        )
    };
    if diverged == 0 {
        return 0;
    }

    // SAFETY: `conv_state` is the caller's stack struct (`[rsp+0x98]`); bit 1 (`0x02`) is checked
    // immediately after return at `0x4BAF437..0x4BAF44D` to exit the solver loop cleanly.
    if !conv_state.is_null() {
        unsafe {
            *conv_state.add(CONV_FLAGS_OFF) |= CONV_FLAG_ABORT_LOOP;
            (conv_state.add(CONV_DIV_COUNT_OFF) as *mut u32).write_unaligned(0);
        }
    }

    // SAFETY: `workspace` belongs exclusively to this island on the current worker thread.
    let (colliders, scrubbed) = unsafe { scrub_workspace_colliders(workspace) };
    on_averted(colliders, scrubbed);
    diverged
}

unsafe extern "system" fn check_convergence_guarded(
    conv_state: *mut u8,
    island: *mut u8,
    workspace: *mut u8,
    worst_constraint: *mut u8,
    lin_err: f32,
    ang_err: f32,
    skip_recovery: u8,
) -> u8 {
    let orig_addr = ORIGINAL.load(Ordering::Acquire);
    // SAFETY: `ORIGINAL` is written before `call_site` patches `0x4BAF432` and never cleared,
    // matching `TARGET_RVA` (`0x4BAFE10`) whose ABI was byte-verified at attach.
    let orig: CheckConvergenceFn = unsafe { std::mem::transmute(orig_addr) };
    unsafe {
        handle_convergence(
            orig,
            conv_state,
            island,
            workspace,
            worst_constraint,
            lin_err,
            ang_err,
            skip_recovery,
            |colliders, scrubbed| {
                if AVERTED.fetch_add(1, Ordering::Relaxed) == 0 {
                    let frozen = mod_clock_command() >> 32 == 1;
                    let (ptr_constraints, inline_constraints) = if island.is_null() {
                        (0u32, 0u32)
                    } else {
                        (
                            (island.add(ISLAND_PTR_CONSTRAINTS_OFF) as *const u32).read_unaligned(),
                            (island.add(ISLAND_INLINE_CONSTRAINTS_OFF) as *const u32)
                                .read_unaligned(),
                        )
                    };
                    tracing::warn!(
                        frozen,
                        lin_err_bits = format_args!("{:#010x}", lin_err.to_bits()),
                        ang_err_bits = format_args!("{:#010x}", ang_err.to_bits()),
                        colliders,
                        scrubbed,
                        ptr_constraints,
                        inline_constraints,
                        "freeze solver guard: averted null-constraint recovery write at title+0x4baff01 \
                         and scrubbed non-finite island velocities (said once; {SWITCH}=0 to disable)"
                    );
                }
            },
        )
    }
}

/// Installs the `0x4BAF432` call-site guard on the hash-verified retail 1.0.2.1 image.
/// Called only from `mod_api::attach()` after the mod clock hook succeeds.
pub(super) fn install(base: usize, size: usize) {
    let asked = std::env::var(SWITCH).ok();
    if switch_disabled(asked.as_deref()) {
        tracing::info!(
            "freeze solver guard: title+0x4baf432 stays unguarded ({SWITCH}=0)"
        );
        return;
    }
    // SAFETY: `signatures_ok` bounds-checks every `(rva, len)` against `size` before invoking the
    // reader; `base..base + size` is the mapped retail 1.0.2.1 image and no title thread runs yet.
    if !signatures_ok(size, |rva, len| unsafe {
        std::slice::from_raw_parts((base + rva) as *const u8, len)
    }) {
        tracing::warn!(
            "freeze solver guard: code at title+0x4baf410 / 0x4bafe10 did not match expected retail 1.0.2.1 bytes; not installed"
        );
        return;
    }
    let call_bytes: &[u8; 5] = CALL_BLOCK_CODE[CALL_AT_OFFSET..CALL_AT_OFFSET + 5]
        .try_into()
        .expect("five-byte direct call");
    ORIGINAL.store(base + TARGET_RVA, Ordering::Release);
    // SAFETY: byte-verified direct call to `0x4BAFE10` before any title thread runs; detour ABI
    // matches Win64 7-argument `(rcx, rdx, r8, r9, [rsp+0x20], [rsp+0x28], [rsp+0x30]) -> al`.
    match unsafe {
        xiaohu_loader::call_site(
            base + CALL_SITE_RVA,
            call_bytes,
            check_convergence_guarded as *const () as usize,
        )
    } {
        Ok(()) => {
            tracing::info!(
                "freeze solver guard: installed at title+{CALL_SITE_RVA:#x} ({SWITCH})"
            );
        }
        Err(err) => {
            tracing::warn!("freeze solver guard: title+{CALL_SITE_RVA:#x} not guarded: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn switch_defaults_on_and_honors_off_words() {
        assert!(!switch_disabled(None));
        assert!(!switch_disabled(Some("")));
        assert!(!switch_disabled(Some("1")));
        assert!(!switch_disabled(Some("on")));
        assert!(switch_disabled(Some("0")));
        assert!(switch_disabled(Some(" 0 ")));
        assert!(switch_disabled(Some("off")));
        assert!(switch_disabled(Some("FALSE")));
        assert!(switch_disabled(Some("No")));
    }

    #[test]
    fn table_bytes_encode_exact_call_and_null_deref_site() {
        // Call at 0x4baf432 targets 0x4bafe10.
        let call = &CALL_BLOCK_CODE[CALL_AT_OFFSET..CALL_AT_OFFSET + 5];
        assert_eq!(call[0], 0xE8);
        let rel = i32::from_le_bytes(call[1..5].try_into().unwrap());
        assert_eq!((CALL_SITE_RVA + 5).wrapping_add_signed(rel as isize), TARGET_RVA);

        // `jne 0x4baffb1` at 0x4bafef8 skips recovery when `skip_recovery != 0`.
        assert_eq!(NULL_SITE_CODE[5..7], [0x0F, 0x85]);
        let skip_rel = i32::from_le_bytes(NULL_SITE_CODE[7..11].try_into().unwrap());
        assert_eq!((NULL_SITE_RVA + 11).wrapping_add_signed(skip_rel as isize), 0x04BA_FFB1);

        // `mov qword ptr [r9+0x48], 0` at 0x4baff01 (offset 14 inside NULL_SITE_CODE).
        assert_eq!(NULL_SITE_RVA + 14, 0x04BA_FF01);
        assert_eq!(
            NULL_SITE_CODE[14..22],
            [0x49, 0xC7, 0x41, 0x48, 0x00, 0x00, 0x00, 0x00]
        );

        // `and sil, 0x2` at 0x4baf43f checks CONV_FLAG_ABORT_LOOP.
        assert_eq!(CALL_BLOCK_CODE[47..51], [0x40, 0x80, 0xE6, CONV_FLAG_ABORT_LOOP]);
    }

    #[test]
    fn signatures_require_full_image_and_exact_bytes() {
        let min_size = NULL_SITE_RVA + NULL_SITE_CODE.len();
        let read_ok = |rva: usize, len: usize| -> &'static [u8] {
            if rva == CALL_BLOCK_RVA {
                &CALL_BLOCK_CODE[..len]
            } else if rva == TARGET_RVA {
                &TARGET_ENTRY_CODE[..len]
            } else {
                &NULL_SITE_CODE[..len]
            }
        };
        assert!(signatures_ok(min_size, read_ok));
        assert!(!signatures_ok(min_size - 1, read_ok));
        assert!(!signatures_ok(min_size, |rva, len| {
            if rva == NULL_SITE_RVA {
                &[0x90; 40][..len]
            } else {
                read_ok(rva, len)
            }
        }));
    }

    thread_local! {
        static LAST_SKIP: Cell<u8> = const { Cell::new(0xFF) };
        static CALL_COUNT: Cell<u32> = const { Cell::new(0) };
    }

    /// Faithfully models `0x4BAFE10`'s null-deref behavior: panics if `skip_recovery == 0`
    /// and `worst_constraint.is_null()` when an error is non-finite or `div_count >= 8`.
    unsafe extern "system" fn mock_check_convergence(
        conv_state: *mut u8,
        _island: *mut u8,
        _workspace: *mut u8,
        worst_constraint: *mut u8,
        lin_err: f32,
        ang_err: f32,
        skip_recovery: u8,
    ) -> u8 {
        LAST_SKIP.set(skip_recovery);
        CALL_COUNT.set(CALL_COUNT.get() + 1);
        let div_count = unsafe { (conv_state.add(CONV_DIV_COUNT_OFF) as *const u32).read_unaligned() };
        let non_finite = !lin_err.is_finite() || !ang_err.is_finite();
        if !non_finite && div_count < 8 {
            return 0;
        }
        unsafe {
            (conv_state.add(CONV_DIV_COUNT_OFF) as *mut u32).write_unaligned(div_count + 1);
        }
        if skip_recovery != 0 {
            return 1;
        }
        assert!(
            !worst_constraint.is_null(),
            "simulated 0x4baff01 AV: write to [r9+0x48] with null worst_constraint"
        );
        unsafe {
            *conv_state.add(CONV_FLAGS_OFF) |= 0x01;
            (conv_state.add(CONV_DIV_COUNT_OFF) as *mut u32).write_unaligned(0);
        }
        1
    }

    #[repr(C, align(16))]
    struct FakeCollider {
        raw: [u8; 0x380],
    }

    impl FakeCollider {
        fn new() -> Self {
            Self { raw: [0; 0x380] }
        }
        fn write_vec4(&mut self, off: usize, v: [f32; 4]) {
            unsafe { (self.raw.as_mut_ptr().add(off) as *mut [f32; 4]).write_unaligned(v) };
        }
        fn read_vec4(&self, off: usize) -> [f32; 4] {
            unsafe { (self.raw.as_ptr().add(off) as *const [f32; 4]).read_unaligned() }
        }
    }

    #[test]
    fn non_null_constraint_and_normal_finite_null_constraint_pass_through_untouched() {
        let mut conv = [0u8; 16];
        let mut fake_constraint = [0u8; 96];
        let mut averted = false;

        CALL_COUNT.set(0);
        // Non-null constraint with NaN passes straight through with skip_recovery = 0.
        let r = unsafe {
            handle_convergence(
                mock_check_convergence,
                conv.as_mut_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fake_constraint.as_mut_ptr(),
                f32::NAN,
                f32::NAN,
                0,
                |_, _| averted = true,
            )
        };
        assert_eq!(r, 1);
        assert_eq!(LAST_SKIP.get(), 0);
        assert_eq!(CALL_COUNT.get(), 1);
        assert!(!averted);
        assert_eq!(conv[CONV_FLAGS_OFF], 0x01);

        // Null constraint with finite errors probes with skip_recovery = 1, returns 0, sets no abort flag.
        conv = [0u8; 16];
        let r2 = unsafe {
            handle_convergence(
                mock_check_convergence,
                conv.as_mut_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0.01,
                0.02,
                0,
                |_, _| averted = true,
            )
        };
        assert_eq!(r2, 0);
        assert_eq!(LAST_SKIP.get(), 1);
        assert!(!averted);
        assert_eq!(conv[CONV_FLAGS_OFF], 0);
    }

    #[test]
    fn null_constraint_with_nan_averts_crash_aborts_loop_and_scrubs_colliders() {
        let mut conv = [0u8; 16];
        let mut c0 = FakeCollider::new();
        let mut c1 = FakeCollider::new();
        let neg_nan = f32::from_bits(0xFFC0_0000);
        let lane3_tag = f32::from_bits(0x3F80_1234);

        // c0: poisoned vel & saved_vel (both -nan(ind)) + poisoned force/torque, preserving w-lane.
        c0.write_vec4(COLLIDER_VEL_LIN_OFF, [neg_nan, 0.0, 0.0, lane3_tag]);
        c0.write_vec4(COLLIDER_VEL_ANG_OFF, [0.0, neg_nan, 0.0, lane3_tag]);
        c0.write_vec4(COLLIDER_SAVED_VEL_LIN_OFF, [neg_nan, neg_nan, neg_nan, lane3_tag]);
        c0.write_vec4(COLLIDER_SAVED_VEL_ANG_OFF, [f32::INFINITY, 0.0, 0.0, lane3_tag]);
        c0.write_vec4(COLLIDER_FORCE_OFF, [f32::INFINITY, 0.0, 0.0, lane3_tag]);
        c0.write_vec4(COLLIDER_TORQUE_OFF, [0.0, 0.0, neg_nan, lane3_tag]);

        // c1: poisoned vel_lin with finite saved_vel_lin (should restore finite saved), finite vel_ang (untouched).
        c1.write_vec4(COLLIDER_VEL_LIN_OFF, [neg_nan, 1.0, 2.0, lane3_tag]);
        c1.write_vec4(COLLIDER_SAVED_VEL_LIN_OFF, [3.0, -4.0, 5.0, lane3_tag]);
        c1.write_vec4(COLLIDER_VEL_ANG_OFF, [0.5, -0.25, 0.125, lane3_tag]);
        c1.write_vec4(COLLIDER_SAVED_VEL_ANG_OFF, [0.5, -0.25, 0.125, lane3_tag]);

        // Workspace with 2 entries (stride 0x20).
        let mut entries = [0u8; 2 * WORKSPACE_ENTRY_STRIDE];
        unsafe {
            (entries.as_mut_ptr() as *mut usize).write_unaligned(c0.raw.as_mut_ptr() as usize);
            (entries.as_mut_ptr().add(WORKSPACE_ENTRY_STRIDE) as *mut usize)
                .write_unaligned(c1.raw.as_mut_ptr() as usize);
        }
        let mut workspace = [0u8; 0x40];
        unsafe {
            (workspace.as_mut_ptr().add(WORKSPACE_NUM_COLLIDERS_OFF) as *mut u16)
                .write_unaligned(2);
            (workspace.as_mut_ptr().add(WORKSPACE_ENTRIES_OFF) as *mut usize)
                .write_unaligned(entries.as_ptr() as usize);
        }

        let mut reported = None;
        let r = unsafe {
            handle_convergence(
                mock_check_convergence,
                conv.as_mut_ptr(),
                std::ptr::null_mut(),
                workspace.as_mut_ptr(),
                std::ptr::null_mut(),
                neg_nan,
                neg_nan,
                0,
                |count, scrubbed| reported = Some((count, scrubbed)),
            )
        };
        assert_eq!(r, 1);
        assert_eq!(reported, Some((2, 2)));
        assert_ne!(conv[CONV_FLAGS_OFF] & CONV_FLAG_ABORT_LOOP, 0);
        assert_eq!(
            unsafe { (conv.as_ptr().add(CONV_DIV_COUNT_OFF) as *const u32).read_unaligned() },
            0
        );

        // c0 zeroed x/y/z on every poisoned vector while keeping w-lane intact.
        for off in [
            COLLIDER_VEL_LIN_OFF,
            COLLIDER_VEL_ANG_OFF,
            COLLIDER_SAVED_VEL_LIN_OFF,
            COLLIDER_SAVED_VEL_ANG_OFF,
            COLLIDER_FORCE_OFF,
            COLLIDER_TORQUE_OFF,
        ] {
            let v = c0.read_vec4(off);
            assert_eq!([v[0], v[1], v[2]], [0.0, 0.0, 0.0], "offset {off:#x}");
            assert_eq!(v[3].to_bits(), lane3_tag.to_bits(), "w-lane clobbered at {off:#x}");
        }

        // c1 restored finite saved_vel_lin and kept finite vel_ang intact.
        let v_lin = c1.read_vec4(COLLIDER_VEL_LIN_OFF);
        assert_eq!([v_lin[0], v_lin[1], v_lin[2]], [3.0, -4.0, 5.0]);
        assert_eq!(v_lin[3].to_bits(), lane3_tag.to_bits());
        let v_ang = c1.read_vec4(COLLIDER_VEL_ANG_OFF);
        assert_eq!([v_ang[0], v_ang[1], v_ang[2]], [0.5, -0.25, 0.125]);
        assert_eq!(v_ang[3].to_bits(), lane3_tag.to_bits());
    }

    #[test]
    fn articulated_collider_links_are_scrubbed_only_when_non_finite() {
        let mut art = FakeCollider::new();
        let mut link0 = FakeCollider::new();
        let mut link1 = FakeCollider::new();
        let neg_nan = f32::from_bits(0xFFC0_0000);
        let lane3_tag = f32::from_bits(0x4123_4567);

        art.raw[COLLIDER_FLAGS_OFF] = COLLIDER_FLAG_ARTICULATED;
        art.raw[COLLIDER_ART_NUM_LINKS_OFF] = 2;
        unsafe {
            (art.raw.as_mut_ptr().add(COLLIDER_ART_LINKS_OFF) as *mut usize)
                .write_unaligned(link0.raw.as_mut_ptr() as usize);
            (art.raw.as_mut_ptr().add(COLLIDER_ART_LINKS_OFF + size_of::<usize>()) as *mut usize)
                .write_unaligned(link1.raw.as_mut_ptr() as usize);
        }
        link0.write_vec4(COLLIDER_VEL_LIN_OFF, [neg_nan, 0.0, 0.0, lane3_tag]);
        link0.write_vec4(COLLIDER_VEL_ANG_OFF, [1.0, 2.0, 3.0, lane3_tag]);
        link1.write_vec4(COLLIDER_VEL_LIN_OFF, [4.0, 5.0, 6.0, lane3_tag]);
        link1.write_vec4(COLLIDER_VEL_ANG_OFF, [7.0, 8.0, 9.0, lane3_tag]);

        let mut entries = [0u8; WORKSPACE_ENTRY_STRIDE];
        unsafe {
            (entries.as_mut_ptr() as *mut usize).write_unaligned(art.raw.as_mut_ptr() as usize);
        }
        let mut workspace = [0u8; 0x40];
        unsafe {
            (workspace.as_mut_ptr().add(WORKSPACE_NUM_COLLIDERS_OFF) as *mut u16)
                .write_unaligned(1);
            (workspace.as_mut_ptr().add(WORKSPACE_ENTRIES_OFF) as *mut usize)
                .write_unaligned(entries.as_ptr() as usize);
        }

        let (count, scrubbed) = unsafe { scrub_workspace_colliders(workspace.as_mut_ptr()) };
        assert_eq!((count, scrubbed), (1, 1));
        assert_eq!(link0.read_vec4(COLLIDER_VEL_LIN_OFF)[..3], [0.0, 0.0, 0.0]);
        assert_eq!(link0.read_vec4(COLLIDER_VEL_LIN_OFF)[3].to_bits(), lane3_tag.to_bits());
        assert_eq!(link0.read_vec4(COLLIDER_VEL_ANG_OFF)[..3], [1.0, 2.0, 3.0]);
        assert_eq!(link1.read_vec4(COLLIDER_VEL_LIN_OFF)[..3], [4.0, 5.0, 6.0]);
        assert_eq!(link1.read_vec4(COLLIDER_VEL_ANG_OFF)[..3], [7.0, 8.0, 9.0]);
    }
}
