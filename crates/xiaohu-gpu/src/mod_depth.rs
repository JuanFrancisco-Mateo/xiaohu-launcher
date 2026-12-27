//! The depth picture of the frame being shown, for a mod that asks for it
//! (`xiaohu_picture_pass_v1`, `xiaohu_core::mod_api::picture_pass`). It is
//! the copy frame generation makes beside the upscaler's dispatch
//! (`crate::dlssfg::dispatched`). Nothing is copied and nothing kept while
//! no mod asks: one relaxed load per present.
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::dlssfg::InputCopies;

/// What a mod gets of one frame's upscaler dispatch.
#[derive(Clone)]
pub(crate) struct Shown {
    pub(crate) copies: Arc<InputCopies>,
    /// The part of the depth texture the frame uses.
    pub(crate) render: [u32; 2],
    pub(crate) near: f32,
    pub(crate) far: f32,
    /// Vertical, radians.
    pub(crate) fov: f32,
    pub(crate) inverted: bool,
    /// The render thread's number of the frame (`crate::turns`).
    pub(crate) begun: u64,
}

/// Presents a copy given to a mod is held for: more than are ever in flight.
const HELD: usize = 16;

struct Kept {
    now: Option<(u64, Shown)>,
    /// Of the present before: a frame without a dispatch leaves its inputs.
    last: u64,
    held: VecDeque<Arc<InputCopies>>,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept { now: None, last: 0, held: VecDeque::new() });
/// Something is in [`KEPT`].
static ANY: AtomicBool = AtomicBool::new(false);

fn kept() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the upscaler's dispatch copies its depth for a mod.
#[inline]
pub(crate) fn needs_inputs() -> bool {
    xiaohu_core::mod_api::picture_depth_wanted()
}

/// Present `frame` begins, before anyone takes the frame's inputs.
pub(crate) fn note_present(frame: u64) {
    let wanted = needs_inputs();
    xiaohu_core::mod_api::picture_pass_presented();
    if !wanted && !ANY.load(Relaxed) {
        return;
    }
    let mut kept = kept();
    kept.now = None;
    if wanted {
        if let Some(shown) = crate::dlssfg::mod_inputs()
            && shown.begun != kept.last
        {
            kept.last = shown.begun;
            if kept.held.len() >= HELD {
                kept.held.pop_front();
            }
            kept.held.push_back(shown.copies.clone());
            kept.now = Some((frame, shown));
        }
        ANY.store(true, Relaxed);
        return;
    }
    // One less each present; with the last, the textures go.
    kept.held.pop_front();
    if kept.held.is_empty() {
        kept.last = 0;
        ANY.store(false, Relaxed);
        drop(kept);
        crate::dlssfg::mod_let_go();
    }
}

/// The depth picture of present `frame`, if a mod asked for one.
pub(crate) fn shown(frame: u64) -> Option<Shown> {
    if !ANY.load(Relaxed) {
        return None;
    }
    kept().now.as_ref().filter(|(of, _)| *of == frame).map(|(_, shown)| shown.clone())
}
