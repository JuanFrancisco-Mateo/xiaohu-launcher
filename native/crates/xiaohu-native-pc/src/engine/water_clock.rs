//! Drives shallow-water simulation with real frame delta time instead of a fixed 1/30 s step per frame.
//!
//! At `+0xAA_2A00` the retail engine passes a constant `1/30` second step to both water compute passes (`xmm3` and
//! `[r9]`), making shore ripples and splashes run twice as fast at 60 fps and nearly 5x fast at 144 fps. Hooking the
//! per-frame dispatch call and the two inner call sites feeds real elapsed time clamped to `[0.001, 1/30]` seconds.
//!
//! On by default (`XIAOHU_NATIVE_WATER_CLOCK=0` or `=game` restores the title's fixed 1/30 s step per frame).
//! Whom it is from stands in `native/NOTICE.md`.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, Once};
use std::time::Instant;

const SWITCH: &str = "XIAOHU_NATIVE_WATER_CLOCK";

const MAX_STEP_SECS: f32 = 1.0 / 30.0;
const MIN_STEP_SECS: f32 = 0.001;

struct CallSite {
    rva: usize,
    bytes: [u8; 5],
    callee_rva: usize,
}

/// Retail call sites: outer water dispatch, inner pass setup (`xmm3` = dt), inner step (`[r9]` = dt).
const CALL_SITES: [CallSite; 3] = [
    CallSite { rva: 0x0262_66F3, bytes: [0xE8, 0xF8, 0x1F, 0x85, 0x00], callee_rva: 0x02E7_86F0 },
    CallSite { rva: 0x00AA_2A63, bytes: [0xE8, 0x88, 0xAA, 0xDE, 0xFF], callee_rva: 0x0088_D4F0 },
    CallSite { rva: 0x00AA_2A9A, bytes: [0xE8, 0xA1, 0x02, 0x00, 0x00], callee_rva: 0x00AA_2D40 },
];

/// Additional retail invariants verified before patching: the wave-step callee prologue and the fixed 1/30 s constant.
const EXTRA_CHECKS: [(usize, &[u8]); 2] = [
    (0x00AA_2D40, &[0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28]),
    (0x0615_B6B4, &[0x89, 0x88, 0x08, 0x3D]),
];

static CURRENT_STEP_BITS: AtomicU32 = AtomicU32::new(MAX_STEP_SECS.to_bits());
static TARGET_ADDRS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

fn enabled_from(raw: Option<&str>) -> bool {
    !raw.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no" | "game"))
}

struct StepClock {
    last_tick: Option<Instant>,
}

impl StepClock {
    const fn new() -> Self {
        Self { last_tick: None }
    }

    fn clamp_step(elapsed_secs: f32) -> f32 {
        elapsed_secs.clamp(MIN_STEP_SECS, MAX_STEP_SECS)
    }

    fn sample(&mut self, now: Instant) -> f32 {
        let dt = self.last_tick.replace(now).map_or(MAX_STEP_SECS, |prev| now.saturating_duration_since(prev).as_secs_f32());
        Self::clamp_step(dt)
    }
}

extern "system" fn on_dispatch_waters(waters: usize, list: usize) {
    static CLOCK: Mutex<StepClock> = Mutex::new(StepClock::new());
    static LOGGED: Once = Once::new();
    let step = {
        let mut clock = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
        clock.sample(Instant::now())
    };
    LOGGED.call_once(|| tracing::info!("the engine: shallow-water simulation paced by real frame time ({SWITCH}=0 or game: title default)"));
    CURRENT_STEP_BITS.store(step.to_bits(), Relaxed);
    let target = TARGET_ADDRS[0].load(Relaxed);
    // SAFETY: verified retail callee address with identical Win64 signature.
    unsafe { std::mem::transmute::<usize, extern "system" fn(usize, usize)>(target)(waters, list) };
}

#[unsafe(naked)]
extern "system" fn on_start_pass() {
    core::arch::naked_asm!(
        "movss xmm3, dword ptr [rip + {step}]",
        "jmp qword ptr [rip + {targets} + 8]",
        step = sym CURRENT_STEP_BITS,
        targets = sym TARGET_ADDRS,
    );
}

#[unsafe(naked)]
extern "system" fn on_sim_step() {
    core::arch::naked_asm!(
        "mov eax, dword ptr [rip + {step}]",
        "mov dword ptr [r9], eax",
        "jmp qword ptr [rip + {targets} + 16]",
        step = sym CURRENT_STEP_BITS,
        targets = sym TARGET_ADDRS,
    );
}

/// # Safety
/// Retail image for [`crate::title::BUILD`] mapped at `base`; no title threads running.
unsafe fn verify(base: usize) -> Result<(), String> {
    for site in &CALL_SITES {
        // SAFETY: read-only byte verification in mapped retail `.text`.
        let actual = unsafe { std::slice::from_raw_parts((base + site.rva) as *const u8, site.bytes.len()) };
        if actual != site.bytes {
            return Err(format!("unexpected call bytes at +{:#x}", site.rva));
        }
    }
    for (rva, expected) in EXTRA_CHECKS {
        // SAFETY: read-only byte verification in mapped retail image.
        let actual = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) };
        if actual != expected {
            return Err(format!("unexpected bytes at +{rva:#x}"));
        }
    }
    Ok(())
}

/// # Safety
/// Retail image for [`crate::title::BUILD`] mapped at `base`; no title threads running.
unsafe fn apply(base: usize) -> Result<(), String> {
    // SAFETY: forwarded from caller.
    unsafe { verify(base) }?;
    let hooks = [
        on_dispatch_waters as *const () as usize,
        on_start_pass as *const () as usize,
        on_sim_step as *const () as usize,
    ];
    for ((site, slot), hook) in CALL_SITES.iter().zip(&TARGET_ADDRS).zip(hooks) {
        slot.store(base + site.callee_rva, Relaxed);
        // SAFETY: verified call site bytes, single-threaded startup.
        unsafe { xiaohu_native_loader::call_site(base + site.rva, &site.bytes, hook) }
            .map_err(|e| format!("call_site +{:#x}: {e}", site.rva))?;
    }
    Ok(())
}

/// Installs the real-time shallow-water step hooks unless opted out (`XIAOHU_NATIVE_WATER_CLOCK=0`/`game`)
/// or already paced by `wave_rest`.
///
/// # Safety
/// Same as [`apply`].
pub(super) unsafe fn install(base: usize) {
    if !enabled_from(std::env::var(SWITCH).ok().as_deref()) {
        return;
    }
    if super::parts::WAVE_REST.is_in_place() {
        tracing::info!("the engine: shallow-water clock skipped (shallow water is already paced by wave_rest)");
        return;
    }
    // SAFETY: forwarded from caller.
    if let Err(why) = unsafe { apply(base) } {
        tracing::warn!("the engine: shallow-water clock skipped ({why})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_on_and_opt_out_words_disable_it() {
        for on in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("real")] {
            assert!(enabled_from(on), "{on:?}");
        }
        for off in [Some("0"), Some("off"), Some(" OFF "), Some("false"), Some("no"), Some("game"), Some("GAME")] {
            assert!(!enabled_from(off), "{off:?}");
        }
    }

    #[test]
    fn simulated_time_matches_wall_clock_across_framerates() {
        for fps in [30.0f32, 48.0, 60.0, 120.0, 144.0] {
            let frames = (10.0 * fps) as u32;
            let total: f32 = (0..frames).map(|_| StepClock::clamp_step(1.0 / fps)).sum();
            assert!((total - 10.0).abs() < 0.05, "fps={fps} total={total}");
        }
    }

    #[test]
    fn clamps_stalls_and_sub_millisecond_frames() {
        assert_eq!(StepClock::clamp_step(0.5), MAX_STEP_SECS);
        assert_eq!(StepClock::clamp_step(0.0), MIN_STEP_SECS);
        assert_eq!(StepClock::clamp_step(0.0001), MIN_STEP_SECS);
        assert!((StepClock::clamp_step(0.016) - 0.016).abs() < 1e-6);
    }

    #[test]
    fn call_site_displacements_and_constant_match_retail() {
        for site in &CALL_SITES {
            assert_eq!(site.bytes[0], 0xE8);
            let rel = i32::from_le_bytes(site.bytes[1..5].try_into().unwrap());
            let target = (site.rva + 5).wrapping_add_signed(rel as isize);
            assert_eq!(target, site.callee_rva, "site +{:#x}", site.rva);
        }
        assert_eq!(EXTRA_CHECKS[1].1, MAX_STEP_SECS.to_le_bytes());
    }

    #[test]
    fn strict_byte_check_rejects_any_mismatch() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_NOACCESS, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        // SAFETY: isolated reserved address range owned by this test.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 0x0620_0000, MEM_RESERVE, PAGE_NOACCESS) } as usize;
        assert_ne!(base, 0);
        let regions: Vec<(usize, &[u8])> = CALL_SITES.iter().map(|s| (s.rva, &s.bytes[..])).chain(EXTRA_CHECKS).collect();
        for &(rva, bytes) in &regions {
            // SAFETY: committing pages inside our reserved region and writing expected retail bytes.
            unsafe {
                let page = (base + (rva & !0xFFF)) as *mut u8;
                assert!(!VirtualAlloc(page.cast(), 0x2000, MEM_COMMIT, PAGE_READWRITE).is_null());
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), (base + rva) as *mut u8, bytes.len());
            }
        }
        // SAFETY: all checked regions are committed and populated.
        assert!(unsafe { verify(base) }.is_ok());
        for &(rva, bytes) in &regions {
            // SAFETY: flip one byte inside our own test image and restore it.
            unsafe {
                let p = (base + rva + bytes.len() - 1) as *mut u8;
                *p ^= 1;
                assert!(verify(base).is_err(), "mismatch at +{rva:#x} must fail");
                *p ^= 1;
            }
        }
        // SAFETY: matching release of our reserved range.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
    }
}
