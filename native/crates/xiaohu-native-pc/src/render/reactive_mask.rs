//! Captures the title's particle reactive mask (`PS_AlphaPrepass*` target 1) for AMD FSR.
//!
//! Ahead of transparent objects the title binds three render-resolution targets
//! (`R32_FLOAT`, `R8_UNORM`, `R8_UNORM`), writing `0.9 * alpha` for particles, `0.5 * alpha`
//! for rain/snow, and `0` for objects with motion vectors (glass, hair) into target 1.
//! The title passes a null reactive mask in its FidelityFX dispatch; when
//! `XIAOHU_NATIVE_FSR_REACTIVE_MASK=1` (default off) is set, this module hands that existing
//! target straight to FSR with zero copies. DLSS Super Resolution never uses it.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use super::layouts::Bound;
use super::textures::Tex;

/// Formats of the three `PS_AlphaPrepass*` targets: `R32_FLOAT` (41), `R8_UNORM` (61), `R8_UNORM` (61).
const PREPASS: [u32; 3] = [41, 61, 61];
/// Target index of the particle reactive mask.
const PARTICLES: usize = 1;
/// Underlying DXGI formats accepted for the reactive mask: `R8_TYPELESS` (60) or `R8_UNORM` (61).
const MASK_FORMATS: [u32; 2] = [60, 61];

struct Seen {
    frame: u64,
    size: [u32; 2],
    tex: Weak<Tex>,
}

static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
static GIVEN_UP: AtomicBool = AtomicBool::new(false);

/// Opt-in `XIAOHU_NATIVE_FSR_REACTIVE_MASK=1` (default off): passes the title's particle mask
/// as FSR's reactive mask when the title passes null.
pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on("XIAOHU_NATIVE_FSR_REACTIVE_MASK");
        if on {
            tracing::info!("FSR: title particle reactive mask enabled (XIAOHU_NATIVE_FSR_REACTIVE_MASK=1)");
        }
        on
    })
}

/// Permanently disables mask injection for this run if FSR rejects a dispatch with it.
pub(super) fn give_up(why: &str) {
    if !GIVEN_UP.swap(true, Relaxed) {
        tracing::warn!("FSR: disabling title particle reactive mask after dispatch failure ({why})");
    }
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    *seen = None;
}

fn is_prepass(formats: &[u32]) -> bool {
    formats == PREPASS
}

fn mask_shape_ok(format: u32, samples: u32, slices: u32, volume: bool) -> bool {
    MASK_FORMATS.contains(&format) && samples <= 1 && slices == 1 && !volume
}

/// Recording threads can straddle a frame-counter advance by one frame.
fn is_fresh(bound_frame: u64, now_frame: u64) -> bool {
    now_frame.saturating_sub(bound_frame) <= 1
}

fn size_of(tex: &Tex) -> [u32; 2] {
    [tex.title.width as u32, tex.title.height]
}

/// Notes render targets bound by `Recorder::bind_targets`; remembers target 1 when the three
/// `PS_AlphaPrepass*` formats match, share dimensions, and target 1 is a live single-slice R8 2D texture.
pub(super) fn targets(formats: &[u32], bound: &[Bound], frame: u64) {
    if !enabled() || GIVEN_UP.load(Relaxed) || !is_prepass(formats) || bound.len() < PREPASS.len() {
        return;
    }
    let all = &bound[..PREPASS.len()];
    let mask = &all[PARTICLES].tex;
    let size = size_of(mask);
    if size[0] == 0
        || size[1] == 0
        || all.iter().any(|b| b.tex.depth() || size_of(&b.tex) != size)
        || mask.is_dead()
        || !mask_shape_ok(mask.format, mask.title.samples, mask.title.slices(), mask.title.volume())
    {
        return;
    }
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    *seen = Some(Seen { frame, size, tex: Arc::downgrade(mask) });
}

/// Returns the current frame's particle mask matching `render`, or `None` when disabled,
/// given up, stale, dead, aliasing `out_id`, resized, or absent (menus/loading).
pub(super) fn take(render: [u32; 2], now_frame: u64, out_id: u32) -> Option<Arc<Tex>> {
    if !enabled() || GIVEN_UP.load(Relaxed) {
        return None;
    }
    let tex = {
        let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        let seen = seen.as_ref()?;
        (seen.size == render && is_fresh(seen.frame, now_frame)).then(|| seen.tex.upgrade()).flatten()?
    };
    if tex.is_dead() || tex.id == out_id {
        return None;
    }
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::info!("FSR: passing title particle mask ({}x{}) as reactive mask (XIAOHU_NATIVE_FSR_REACTIVE_MASK=1)", render[0], render[1]);
    }
    Some(tex)
}

#[cfg(test)]
mod tests {
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8_TYPELESS, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R32_FLOAT};

    use super::*;

    #[test]
    fn matches_alpha_prepass_formats_shape_and_frame_freshness() {
        assert_eq!(PREPASS, [DXGI_FORMAT_R32_FLOAT.0 as u32, DXGI_FORMAT_R8_UNORM.0 as u32, DXGI_FORMAT_R8_UNORM.0 as u32]);
        assert_eq!(MASK_FORMATS, [DXGI_FORMAT_R8_TYPELESS.0 as u32, DXGI_FORMAT_R8_UNORM.0 as u32]);
        assert!(is_prepass(&[41, 61, 61]));
        assert!(!is_prepass(&[41, 61]));
        assert!(!is_prepass(&[29, 28, 34]));
        assert!(mask_shape_ok(61, 1, 1, false));
        assert!(mask_shape_ok(60, 1, 1, false));
        assert!(!mask_shape_ok(28, 1, 1, false));
        assert!(!mask_shape_ok(61, 4, 1, false));
        assert!(!mask_shape_ok(61, 1, 2, false));
        assert!(!mask_shape_ok(61, 1, 1, true));
        assert!(is_fresh(10, 10));
        assert!(is_fresh(10, 11));
        assert!(is_fresh(11, 10));
        assert!(!is_fresh(10, 12));
    }
}
