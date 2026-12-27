//! Depth of field under an editor's camera (`XIAOHU_EDITOR_TITLE_CAMERA=1`, build 1.0.2.1):
//! off with `XIAOHU_EDITOR_NO_DOF=0`, to compare.
//!
//! **Where DoF gets its strength.** Main-thread `0x163_0267` (`call 0x983_660`) reads
//! `g_DofManager = *(base + 0x9E2_4E70)` and fills per-frame DoF constants (`[frame + 0x10E00]`)
//! from the active `CameraFrame` (`+0x60..+0x6F` focus planes, `+0x70` focal length, `+0x74`
//! aperture/blur, `+0x78` strength) mixed with timecycle DoF (`+0x154/+0x158`).
//!
//! **Where DoF runs.** Every DoF GPU pass runs on the render thread inside PostFX `0x17B_D7F0`
//! (and its sole callee `0x28F_E780`), gated by four `call 0x6170(DWORD [g_DofManager + 0x1B8])`
//! checks (`0x6170` is `test ecx, ecx; setne al; ret`):
//! - `0x17B_DE24`: pre-TAA setup (`0x28E_A780`, sets `[g_DofManager + 0x278] = 1`).
//! - `0x28F_E872`: adaptive prep (`0x28E_AD60`, leaves `ebp = 0` when skipped).
//! - `0x17B_E003`: main pre-composite DoF passes (`0x28E_A9B0 -> 0x28E_ABF0`); leaving
//!   `[rsp + 0x218] = 0` makes composite `0x327_ACE0` pick the sharp scene (`0x261_7FF0`) and
//!   the non-DoF composite pipeline (`0x327_B4E1`).
//! - `0x17B_E497`: post-composite fallback DoF (`0xC99_D70 -> 0xC99_DE0 -> 0xC9A_010`).
//!
//! **What this does.** Never writes `g_DofManager + 0x1B8` (zero cross-thread race with
//! main-thread `0x163_0267` and zero stale state on transitions). Instead, `0x17B_DDF1`
//! (`call 0x1FB_3DD0`, which strictly dominates all four gates with zero bypass jumps) latches
//! `xiaohu_gpu::editor_camera_active()` once per render pass in a thread-local flag, and all four
//! `call 0x6170` gates return `0` while that pass is suppressed. With no editor camera active,
//! every gate returns `mode != 0` unchanged, leaving gameplay and cutscenes untouched.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// `call 0x1FB_3DD0` inside `0x17B_D7F0`, unconditionally executed before all four DoF gates.
const PASS_BEGIN_SITE: usize = 0x017B_DDF1;
const PASS_BEGIN_CODE: [u8; 5] = [0xE8, 0xDA, 0x5F, 0x7F, 0x00];
const PASS_BEGIN_TARGET: usize = 0x01FB_3DD0;
const PASS_BEGIN_TARGET_CODE: [u8; 18] = [
    0x48, 0x8B, 0x05, 0xF1, 0x05, 0xBE, 0x05, 0x8A, 0x88, 0x79, 0x01, 0x00, 0x00, 0xE9, 0x8E, 0x1B,
    0x05, 0xFE,
];

/// `test ecx, ecx; setne al; ret` (`mode != 0`).
const MODE_ACTIVE_FN: usize = 0x0000_6170;
const MODE_ACTIVE_CODE: [u8; 6] = [0x85, 0xC9, 0x0F, 0x95, 0xC0, 0xC3];

/// The four render-thread `call 0x6170(g_DofManager.mode)` gates in `0x17B_D7F0` / `0x28F_E780`.
const GATE_SITES: [(usize, [u8; 5]); 4] = [
    (0x017B_DE24, [0xE8, 0x47, 0x83, 0x84, 0xFE]),
    (0x028F_E872, [0xE8, 0xF9, 0x78, 0x70, 0xFD]),
    (0x017B_E003, [0xE8, 0x68, 0x81, 0x84, 0xFE]),
    (0x017B_E497, [0xE8, 0xD4, 0x7C, 0x84, 0xFE]),
];

static BASE: AtomicUsize = AtomicUsize::new(0);
static ENABLED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static SUPPRESS_PASS: Cell<bool> = const { Cell::new(false) };
}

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
    check(MODE_ACTIVE_FN, &MODE_ACTIVE_CODE)
        && check(PASS_BEGIN_SITE, &PASS_BEGIN_CODE)
        && check(PASS_BEGIN_TARGET, &PASS_BEGIN_TARGET_CODE)
        && GATE_SITES
            .iter()
            .all(|(rva, expected)| check(*rva, expected))
}

/// Latches whether this render pass suppresses title DoF, then forwards to `0x1FB_3DD0`.
unsafe extern "system" fn on_dof_pass_begin() -> u8 {
    let suppress = ENABLED.load(Ordering::Acquire) && xiaohu_gpu::editor_camera_active();
    SUPPRESS_PASS.with(|cell| cell.set(suppress));
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: `PASS_BEGIN_TARGET` (`0x1FB_3DD0`) was byte-verified in the mapped image before this
    // call site was patched, and matches `extern "system" fn() -> u8`.
    unsafe {
        let orig: unsafe extern "system" fn() -> u8 =
            std::mem::transmute(base + PASS_BEGIN_TARGET);
        u8::from(orig() & 1 != 0)
    }
}

/// Replaces `0x6170` (`mode != 0`) at the four render-thread DoF gates.
unsafe extern "system" fn dof_mode_active(mode: u32) -> u8 {
    if SUPPRESS_PASS.with(Cell::get) {
        return 0;
    }
    u8::from(mode != 0)
}

/// Called at attach before title threads run, on the hash-verified retail 1.0.2.1 image.
pub(super) fn install(base: usize, size: usize) {
    let asked = std::env::var("XIAOHU_EDITOR_NO_DOF").ok();
    if switch_disabled(asked.as_deref()) {
        tracing::info!(
            "editor world camera: title depth of field stays on (XIAOHU_EDITOR_NO_DOF=0)"
        );
        return;
    }
    // SAFETY: `signatures_ok` bounds-checks every `(rva, len)` against `size` before calling the
    // reader; `base..base + size` is the mapped, verified retail image and no title thread runs yet.
    if !signatures_ok(size, |rva, len| unsafe {
        std::slice::from_raw_parts((base + rva) as *const u8, len)
    }) {
        tracing::warn!("editor world camera: depth-of-field signatures unavailable");
        return;
    }
    BASE.store(base, Ordering::Release);
    // SAFETY: every call site was byte-verified above before title start; each detour matches the
    // exact calling convention and register contract of the replaced target.
    if let Err(err) = unsafe {
        xiaohu_loader::call_site(
            base + PASS_BEGIN_SITE,
            &PASS_BEGIN_CODE,
            on_dof_pass_begin as *const () as usize,
        )
    } {
        tracing::warn!("editor world camera: depth-of-field pass hook unavailable: {err}");
        return;
    }
    for (site, code) in GATE_SITES {
        // SAFETY: as above; if a later site fails, `ENABLED` stays false so any earlier site acts
        // as an exact passthrough (`SUPPRESS_PASS` remains false).
        if let Err(err) = unsafe {
            xiaohu_loader::call_site(base + site, &code, dof_mode_active as *const () as usize)
        } {
            tracing::warn!(
                site = format_args!("{site:#x}"),
                "editor world camera: depth-of-field gate hook unavailable: {err}"
            );
            return;
        }
    }
    ENABLED.store(true, Ordering::Release);
    tracing::info!(
        "editor world camera: title depth of field is 0 while active (XIAOHU_EDITOR_NO_DOF)"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_defaults_on_and_honors_off_words() {
        assert!(!switch_disabled(None));
        assert!(!switch_disabled(Some("1")));
        assert!(!switch_disabled(Some("on")));
        assert!(switch_disabled(Some("0")));
        assert!(switch_disabled(Some(" 0 ")));
        assert!(switch_disabled(Some("off")));
        assert!(switch_disabled(Some("FALSE")));
        assert!(switch_disabled(Some("No")));
    }

    #[test]
    fn signatures_require_full_image_and_exact_bytes() {
        let min_size = 0x028F_E872 + 5;
        let expected_at = |rva: usize, len: usize| -> &'static [u8] {
            if rva == MODE_ACTIVE_FN {
                &MODE_ACTIVE_CODE[..len]
            } else if rva == PASS_BEGIN_SITE {
                &PASS_BEGIN_CODE[..len]
            } else if rva == PASS_BEGIN_TARGET {
                &PASS_BEGIN_TARGET_CODE[..len]
            } else {
                GATE_SITES
                    .iter()
                    .find(|(s, _)| *s == rva)
                    .map(|(_, b)| &b[..len])
                    .unwrap()
            }
        };
        assert!(signatures_ok(min_size, expected_at));
        assert!(!signatures_ok(min_size - 1, expected_at));
        assert!(!signatures_ok(min_size, |rva, len| {
            if rva == GATE_SITES[2].0 {
                &[0x90; 5][..len]
            } else {
                expected_at(rva, len)
            }
        }));
    }

    #[test]
    fn gate_passes_through_or_suppresses_per_thread_pass() {
        SUPPRESS_PASS.with(|cell| cell.set(false));
        // SAFETY: pure thread-local + scalar check, no pointers dereferenced.
        unsafe {
            assert_eq!(dof_mode_active(0), 0);
            assert_eq!(dof_mode_active(2), 1);
            assert_eq!(dof_mode_active(4), 1);
        }
        SUPPRESS_PASS.with(|cell| cell.set(true));
        // SAFETY: as above.
        unsafe {
            assert_eq!(dof_mode_active(0), 0);
            assert_eq!(dof_mode_active(2), 0);
            assert_eq!(dof_mode_active(4), 0);
        }
        SUPPRESS_PASS.with(|cell| cell.set(false));
    }
}
