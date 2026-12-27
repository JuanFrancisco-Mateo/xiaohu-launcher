//! Idle camera timer gate under an editor's camera (`XIAOHU_EDITOR_TITLE_CAMERA=1`, build 1.0.2.1):
//! off with `XIAOHU_EDITOR_NO_IDLE_CAMERA=0`, to compare.
//!
//! **How the 54-60 s idle camera starts.** Every camera update (`0x31F_123`) calls
//! `camManager::UpdateIdleMode` (`0x420_DE10`), which calls `0x20B_8730` at `0x420_DE4C`. When
//! `0x20B_8730` returns `1` (true whenever no script camera renders, `[camScriptDirector+0x258]==3`,
//! including `XIAOHU_EDITOR_SCRIPT_CAM=focus|0` or `XIAOHU_EDITOR_SCENE=0`), `0x420_DE10` adds
//! `dt_ms` (`0x19E_4B80(1)`) to `DWORD [camManager + 0xA7C]` and sets `BYTE [camManager + 0xA90] = 1`
//! once it passes the timeout (`[metadata + 0x204/0x20C/0x214]`). That flag propagates via
//! `0xC75_A10` -> `camGameplayDirector + 0x297` bit 2 -> `0x1A1_9D0` -> `0x506_96F0` (`ebx = 1`),
//! activating a non-auto cinematic shot even when auto-starting shots are held back.
//!
//! **What this does.** Hooks `0x420_DE4C` (`call 0x20B_8730`, the sole caller of `0x20B_8730`).
//! While `xiaohu_gpu::editor_camera_active()` is true, returns `0`, so the title's own code at
//! `0x420_DE70` zeroes `DWORD [camManager + 0xA7C] = 0` and writes `BYTE [camManager + 0xA90] = 0`
//! without us mutating any title state. When inactive, forwards directly to `0x20B_8730`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// `call 0x20B_8730` inside `camManager::UpdateIdleMode` (`0x420_DE10`).
const IDLE_ALLOW_SITE: usize = 0x0420_DE4C;
const IDLE_ALLOW_CODE: [u8; 5] = [0xE8, 0xDF, 0xA8, 0xEA, 0xFD];
const IDLE_ALLOW_TARGET: usize = 0x020B_8730;
const IDLE_ALLOW_TARGET_CODE: [u8; 12] = [
    0x48, 0x83, 0xEC, 0x28, 0xE8, 0xA7, 0xA3, 0x45, 0xFE, 0x48, 0x89, 0xC1,
];

static BASE: AtomicUsize = AtomicUsize::new(0);
static ENABLED: AtomicBool = AtomicBool::new(false);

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
    check(IDLE_ALLOW_SITE, &IDLE_ALLOW_CODE) && check(IDLE_ALLOW_TARGET, &IDLE_ALLOW_TARGET_CODE)
}

/// Replaces `0x20B_8730` at `0x420_DE4C`: disallows idle accumulation while the editor camera is on.
unsafe extern "system" fn idle_timer_allowed() -> u8 {
    if ENABLED.load(Ordering::Acquire) && xiaohu_gpu::editor_camera_active() {
        return 0;
    }
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: `IDLE_ALLOW_TARGET` (`0x20B_8730`) was byte-verified before `IDLE_ALLOW_SITE` was
    // patched, takes no arguments, and returns a `u8` boolean in `al`.
    unsafe {
        let orig: unsafe extern "system" fn() -> u8 =
            std::mem::transmute(base + IDLE_ALLOW_TARGET);
        orig()
    }
}

/// Called at attach before title threads run, on the hash-verified retail 1.0.2.1 image.
pub(super) fn install(base: usize, size: usize) {
    let asked = std::env::var("XIAOHU_EDITOR_NO_IDLE_CAMERA").ok();
    if switch_disabled(asked.as_deref()) {
        tracing::info!(
            "editor world camera: title idle timer stays on (XIAOHU_EDITOR_NO_IDLE_CAMERA=0)"
        );
        return;
    }
    // SAFETY: `signatures_ok` bounds-checks every `(rva, len)` against `size` before calling the
    // reader; `base..base + size` is the mapped, verified retail image and no title thread runs yet.
    if !signatures_ok(size, |rva, len| unsafe {
        std::slice::from_raw_parts((base + rva) as *const u8, len)
    }) {
        tracing::warn!("editor world camera: idle timer gate signatures unavailable");
        return;
    }
    BASE.store(base, Ordering::Release);
    // SAFETY: verified retail call site before title start; detour matches `fn() -> u8` ABI.
    match unsafe {
        xiaohu_loader::call_site(
            base + IDLE_ALLOW_SITE,
            &IDLE_ALLOW_CODE,
            idle_timer_allowed as *const () as usize,
        )
    } {
        Ok(()) => {
            ENABLED.store(true, Ordering::Release);
            tracing::info!(
                "editor world camera: title idle camera timer held at 0 while active (XIAOHU_EDITOR_NO_IDLE_CAMERA)"
            );
        }
        Err(err) => {
            tracing::warn!("editor world camera: idle timer gate hook unavailable: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_defaults_on_and_honors_off_words() {
        assert!(!switch_disabled(None));
        assert!(!switch_disabled(Some("1")));
        assert!(switch_disabled(Some("0")));
        assert!(switch_disabled(Some("off")));
        assert!(switch_disabled(Some("false")));
        assert!(switch_disabled(Some("no")));
    }

    #[test]
    fn signatures_require_full_image_and_exact_bytes() {
        let min_size = IDLE_ALLOW_SITE + IDLE_ALLOW_CODE.len();
        let expected_at = |rva: usize, len: usize| -> &'static [u8] {
            if rva == IDLE_ALLOW_SITE {
                &IDLE_ALLOW_CODE[..len]
            } else {
                &IDLE_ALLOW_TARGET_CODE[..len]
            }
        };
        assert!(signatures_ok(min_size, expected_at));
        assert!(!signatures_ok(min_size - 1, expected_at));
        assert!(!signatures_ok(min_size, |rva, len| {
            if rva == IDLE_ALLOW_SITE {
                &[0x90; 5][..len]
            } else {
                expected_at(rva, len)
            }
        }));
    }
}
