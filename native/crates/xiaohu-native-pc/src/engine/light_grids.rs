//! Keeps indirect-lighting grids across frame resets when their shape has not
//! changed, behind `XIAOHU_NATIVE_KEEP_LIGHT_GRIDS=1` (off by default).
//!
//! Every frame reset (for example changing the upscaler mode or render scale)
//! calls `+0xCD_3B40` to rebuild the bounced-light grids from scratch, leaving
//! unlit areas dark for one to two seconds while they refill. Because the grid
//! layout depends only on the global-illumination level and ray-tracing list
//! length rather than output resolution, skipping the rebuild whenever both
//! existing grids are present and all four shape parameters match removes the
//! black flash and rebuild hitch.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

const SWITCH: &str = "XIAOHU_NATIVE_KEEP_LIGHT_GRIDS";

const LIGHT_GRIDS_CALL: usize = 0x570_97CC;
const LIGHT_GRIDS_CALL_OLD: [u8; 5] = [0xE8, 0x6F, 0xA3, 0x5C, 0xFB];
const LIGHT_GRIDS: usize = 0xCD_3B40;

const LEVEL_ROWS: usize = 0x6B4_D760;
const LEVEL_ROW: usize = 0x100;
const LEVEL_GRIDS: usize = 0xF0;
const LIGHT_GRIDS_LIST: usize = 0x842_0A54;
/// First and last grid pointers, null when not yet created or freed.
const LIGHT_GRIDS_MADE: [usize; 2] = [0x876_C7B0, 0x876_C6C0];

static BASE: AtomicUsize = AtomicUsize::new(0);
static LAST_SHAPE: Mutex<Option<[u32; 4]>> = Mutex::new(None);

fn grids_serve(last: &mut Option<[u32; 4]>, present: bool, asked: [u32; 4]) -> bool {
    last.replace(asked) == Some(asked) && present
}

extern "system" fn light_grids(level: i32) {
    let base = BASE.load(Ordering::Acquire);
    let row = base + LEVEL_ROWS + (level.clamp(0, 3) as usize) * LEVEL_ROW + LEVEL_GRIDS;
    // SAFETY: retail globals verified by `LIGHT_GRIDS_CALL_OLD` at install time.
    let (asked, present) = unsafe {
        let word = |at: usize| (at as *const u32).read_volatile();
        let asked = [word(row), word(row + 4) & 0xFF, word(row + 8), word(base + LIGHT_GRIDS_LIST)];
        let present = LIGHT_GRIDS_MADE
            .iter()
            .all(|&at| ((base + at) as *const usize).read_volatile() != 0);
        (asked, present)
    };
    if grids_serve(&mut LAST_SHAPE.lock().unwrap_or_else(|e| e.into_inner()), present, asked) {
        tracing::info!("the engine: indirect-light grids kept across frame reset");
        return;
    }
    // SAFETY: calling the verified retail target with its original argument.
    let orig: extern "system" fn(i32) = unsafe { std::mem::transmute(base + LIGHT_GRIDS) };
    orig(level);
}

/// # Safety
/// `base` is the mapped title image and no title thread is running yet.
pub(super) unsafe fn install(base: usize) {
    if !xiaohu_native_core::switch::on(SWITCH) {
        return;
    }
    BASE.store(base, Ordering::Release);
    // SAFETY: `call_site` checks all five expected bytes before patching.
    match unsafe {
        xiaohu_native_loader::call_site(
            base + LIGHT_GRIDS_CALL,
            &LIGHT_GRIDS_CALL_OLD,
            light_grids as *const () as usize,
        )
    } {
        Ok(()) => {
            tracing::info!(
                "the engine: indirect-light grids stay through unchanged resets ({SWITCH}=0: not)",
            );
        }
        Err(e) => tracing::warn!("the engine: without {SWITCH}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_site_targets_light_grids_builder() {
        let disp = i32::from_le_bytes(LIGHT_GRIDS_CALL_OLD[1..].try_into().unwrap());
        assert_eq!((LIGHT_GRIDS_CALL + 5).wrapping_add_signed(disp as isize), LIGHT_GRIDS);
    }

    #[test]
    fn grids_are_rebuilt_only_when_shape_changes_or_missing() {
        let medium = [16, 0, 5, 3];
        let ultra = [32, 0, 5, 3];
        let mut last = None;
        assert!(!grids_serve(&mut last, false, medium), "not created yet");
        assert!(grids_serve(&mut last, true, medium), "same shape across upscaler change");
        assert!(!grids_serve(&mut last, true, ultra), "quality level changed");
        assert!(grids_serve(&mut last, true, ultra), "same new shape");
        assert!(!grids_serve(&mut last, true, medium), "reverted quality level");
        assert!(!grids_serve(&mut last, false, medium), "grid pointers null");
        assert!(!grids_serve(&mut None, true, medium), "no prior recorded shape");
    }
}
