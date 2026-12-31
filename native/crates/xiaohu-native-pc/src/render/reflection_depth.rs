//! Keeps the scene depth/stencil view bound in table 0, entry 56 (`t0.56`) for the reflections'
//! ray budget culler (`03e3e26783a5799b`) and screen-space reflection resolve (`130d3d04172e5456`).
//!
//! The opaque reflection pre-pass binds the scene depth/stencil texture into `t0.56` on its own
//! recording context. The water and glass passes dispatch both shaders without binding `t0.56`
//! anew, so on a recording context where that slot is empty (a null SRV), `t0.56` reads zero.
//! In `130d3d04172e5456`, the stencil test on `t0.56` runs for both opaque (layer 0) and glass
//! (layer 1), so an empty slot forces the stencil-bit-3 multiplier on for every resolved glass
//! reflection pixel in that frame.
//!
//! Empty slots are always counted in normal runs and reported in the periodic renderer log.
//! Filling an empty slot with the last live depth/stencil view seen in `t0.56` is opt-in via
//! `XIAOHU_NATIVE_KEEP_REFLECTION_DEPTH=1` (off by default until verified on pictures).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// Environment switch that enables filling an empty `t0.56` slot with the last live depth view.
pub(crate) const SWITCH: &str = "XIAOHU_NATIVE_KEEP_REFLECTION_DEPTH";

/// Reflection ray budget cull/bin (`CS_RayBudgeting_Cull_RayBinning`).
pub(super) const CULL: u64 = 0x03e3_e267_83a5_799b;
/// Screen-space reflection resolve (`CS_ResolveScreenSpace`).
pub(super) const RESOLVE: u64 = 0x130d_3d04_172e_5456;

/// Root table slot and entry index of the scene depth/stencil SRV (`t0.56`).
pub(super) const TABLE_SLOT: u8 = 0;
pub(super) const ENTRY: u32 = 56;

/// Maximum frame age of a remembered depth view before it is ignored.
const MAX_AGE_FRAMES: u64 = 60;

/// Which of the two reflection compute passes is dispatching.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pass {
    Cull,
    Resolve,
}

impl Pass {
    #[inline]
    pub(super) const fn of(hash: u64) -> Option<Self> {
        match hash {
            CULL => Some(Self::Cull),
            RESOLVE => Some(Self::Resolve),
            _ => None,
        }
    }
}

/// Last known live depth/stencil view seen in `t0.56`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Kept {
    pub(super) record: u64,
    pub(super) tex_object: usize,
    pub(super) tex_id: u32,
    pub(super) place: Option<u32>,
    pub(super) frame: u64,
}

/// Counts for periodic logging and tests.
#[derive(Default)]
pub(super) struct Counts {
    cull_seen: AtomicU64,
    cull_empty: AtomicU64,
    cull_filled: AtomicU64,
    resolve_seen: AtomicU64,
    resolve_empty: AtomicU64,
    resolve_filled: AtomicU64,
    said_empty: AtomicBool,
}

/// Snapshot of the counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub(super) cull_seen: u64,
    pub(super) cull_empty: u64,
    pub(super) cull_filled: u64,
    pub(super) resolve_seen: u64,
    pub(super) resolve_empty: u64,
    pub(super) resolve_filled: u64,
}

impl Counts {
    const fn new() -> Self {
        Self {
            cull_seen: AtomicU64::new(0),
            cull_empty: AtomicU64::new(0),
            cull_filled: AtomicU64::new(0),
            resolve_seen: AtomicU64::new(0),
            resolve_empty: AtomicU64::new(0),
            resolve_filled: AtomicU64::new(0),
            said_empty: AtomicBool::new(false),
        }
    }

    fn note_seen(&self, pass: Pass) {
        match pass {
            Pass::Cull => self.cull_seen.fetch_add(1, Relaxed),
            Pass::Resolve => self.resolve_seen.fetch_add(1, Relaxed),
        };
    }

    fn note_empty(&self, pass: Pass) -> bool {
        match pass {
            Pass::Cull => self.cull_empty.fetch_add(1, Relaxed),
            Pass::Resolve => self.resolve_empty.fetch_add(1, Relaxed),
        };
        !self.said_empty.swap(true, Relaxed)
    }

    fn note_filled(&self, pass: Pass) {
        match pass {
            Pass::Cull => self.cull_filled.fetch_add(1, Relaxed),
            Pass::Resolve => self.resolve_filled.fetch_add(1, Relaxed),
        };
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            cull_seen: self.cull_seen.load(Relaxed),
            cull_empty: self.cull_empty.load(Relaxed),
            cull_filled: self.cull_filled.load(Relaxed),
            resolve_seen: self.resolve_seen.load(Relaxed),
            resolve_empty: self.resolve_empty.load(Relaxed),
            resolve_filled: self.resolve_filled.load(Relaxed),
        }
    }
}

/// Core state shared across recording threads (opaque populates `t0.56` on one context,
/// while water and glass often record on another).
pub(super) struct Tracker {
    kept: Mutex<Option<Kept>>,
    counts: Counts,
}

impl Tracker {
    const fn new() -> Self {
        Self { kept: Mutex::new(None), counts: Counts::new() }
    }

    pub(super) fn reset(&self) {
        *self.kept.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub(super) fn remember(&self, pass: Pass, kept: Kept) {
        self.counts.note_seen(pass);
        *self.kept.lock().unwrap_or_else(|e| e.into_inner()) = Some(kept);
    }

    pub(super) fn saw_other(&self, pass: Pass) {
        self.counts.note_seen(pass);
    }

    /// Records an empty `t0.56` slot and, when `fill` is enabled, returns the last live view
    /// if it is within [`MAX_AGE_FRAMES`].
    pub(super) fn on_empty(&self, pass: Pass, frame: u64, fill: bool) -> (Option<Kept>, bool) {
        self.counts.note_seen(pass);
        let first = self.counts.note_empty(pass);
        if !fill {
            return (None, first);
        }
        let guard = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let valid = (*guard).filter(|k| frame.saturating_sub(k.frame) <= MAX_AGE_FRAMES);
        (valid, first)
    }

    pub(super) fn mark_filled(&self, pass: Pass) {
        self.counts.note_filled(pass);
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        self.counts.snapshot()
    }
}

static TRACKER: Tracker = Tracker::new();

fn parse_switch(raw: Option<&str>) -> bool {
    matches!(raw.map(|s| s.trim().to_ascii_lowercase()).as_deref(), Some("1" | "on" | "true" | "yes"))
}

/// Whether `XIAOHU_NATIVE_KEEP_REFLECTION_DEPTH=1` is enabled (off by default).
pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_switch(std::env::var(SWITCH).ok().as_deref());
        if on {
            tracing::info!("PC renderer: reflection depth slot t0.56 will keep its last live view when empty ({SWITCH}=1)");
        }
        on
    })
}

/// Clears any remembered depth view across a renderer reset or resize.
pub(super) fn reset() {
    TRACKER.reset();
}

pub(super) fn remember(pass: Pass, kept: Kept) {
    TRACKER.remember(pass, kept);
}

pub(super) fn saw_other(pass: Pass) {
    TRACKER.saw_other(pass);
}

pub(super) fn on_empty(pass: Pass, frame: u64) -> Option<Kept> {
    let fill = enabled();
    let (kept, first) = TRACKER.on_empty(pass, frame, fill);
    if first {
        let which = match pass {
            Pass::Cull => "03e3e26783a5799b",
            Pass::Resolve => "130d3d04172e5456",
        };
        tracing::info!("PC renderer: reflection depth slot t0.56 was empty in cs={which} (frame {frame}; {SWITCH}={})", u8::from(fill));
    }
    kept
}

pub(super) fn mark_filled(pass: Pass) {
    TRACKER.mark_filled(pass);
}

fn format_line(s: Snapshot, on: bool) -> Option<String> {
    if s.cull_seen == 0 && s.resolve_seen == 0 {
        return None;
    }
    let filled = s.cull_filled + s.resolve_filled;
    Some(format!(
        "PC renderer: reflection depth t0.56: cull {} empty of {}, resolve {} empty of {} (filled {filled}; {SWITCH}={})",
        s.cull_empty,
        s.cull_seen,
        s.resolve_empty,
        s.resolve_seen,
        u8::from(on),
    ))
}

/// Periodic log line counting empty `t0.56` dispatches in a normal run.
pub(super) fn line() -> Option<String> {
    format_line(TRACKER.snapshot(), enabled())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_kept(frame: u64) -> Kept {
        Kept { record: 0x1_0000_2000, tex_object: 0x5555, tex_id: 44, place: Some(128), frame }
    }

    #[test]
    fn switch_defaults_off_and_parses_values() {
        assert!(!parse_switch(None));
        assert!(!parse_switch(Some("")));
        assert!(!parse_switch(Some("0")));
        assert!(!parse_switch(Some("off")));
        assert!(!parse_switch(Some("false")));
        assert!(parse_switch(Some("1")));
        assert!(parse_switch(Some(" ON ")));
        assert!(parse_switch(Some("true")));
        assert!(parse_switch(Some("yes")));
    }

    #[test]
    fn matches_only_target_reflection_shaders() {
        assert_eq!(Pass::of(CULL), Some(Pass::Cull));
        assert_eq!(Pass::of(RESOLVE), Some(Pass::Resolve));
        assert_eq!(Pass::of(0x7188_3e40_620a_567a), None);
        assert_eq!(Pass::of(0x3499_2f2b_65a7_89a5), None);
        assert_eq!(Pass::of(0), None);
    }

    #[test]
    fn counts_empty_slots_when_switch_is_off_without_substituting() {
        let tracker = Tracker::new();
        tracker.remember(Pass::Cull, sample_kept(100));
        let (sub, first) = tracker.on_empty(Pass::Cull, 100, false);
        assert_eq!(sub, None, "switch off must never substitute");
        assert!(first, "first empty event should be flagged once");
        let (sub2, first2) = tracker.on_empty(Pass::Resolve, 100, false);
        assert_eq!(sub2, None);
        assert!(!first2, "subsequent empty events should not re-trigger first log");

        let s = tracker.snapshot();
        assert_eq!(s.cull_seen, 2);
        assert_eq!(s.cull_empty, 1);
        assert_eq!(s.cull_filled, 0);
        assert_eq!(s.resolve_seen, 1);
        assert_eq!(s.resolve_empty, 1);
        assert_eq!(s.resolve_filled, 0);

        let line = format_line(s, false).expect("log line emitted when seen > 0");
        assert!(line.contains("cull 1 empty of 2"), "{line}");
        assert!(line.contains("resolve 1 empty of 1"), "{line}");
        assert!(line.contains("filled 0"), "{line}");
        assert!(line.contains("XIAOHU_NATIVE_KEEP_REFLECTION_DEPTH=0"), "{line}");
    }

    #[test]
    fn substitutes_last_live_depth_when_switch_is_on_and_expires_after_reset_or_age() {
        let tracker = Tracker::new();
        // Nothing remembered yet -> no substitution.
        let (sub0, _) = tracker.on_empty(Pass::Cull, 10, true);
        assert_eq!(sub0, None);

        // Opaque binds a live depth view on frame 10.
        let kept = sample_kept(10);
        tracker.remember(Pass::Cull, kept);

        // Water/glass on another context sees empty t0.56 on frame 10 -> gets kept view.
        let (sub1, _) = tracker.on_empty(Pass::Cull, 10, true);
        assert_eq!(sub1, Some(kept));
        tracker.mark_filled(Pass::Cull);

        let (sub2, _) = tracker.on_empty(Pass::Resolve, 10 + MAX_AGE_FRAMES, true);
        assert_eq!(sub2, Some(kept));
        tracker.mark_filled(Pass::Resolve);

        // Too old -> rejected.
        let (sub_old, _) = tracker.on_empty(Pass::Resolve, 10 + MAX_AGE_FRAMES + 1, true);
        assert_eq!(sub_old, None);

        // Reset clears remembered depth so resized/recreated textures are never reused.
        tracker.reset();
        let (sub_after_reset, _) = tracker.on_empty(Pass::Cull, 11, true);
        assert_eq!(sub_after_reset, None);

        let s = tracker.snapshot();
        assert_eq!(s.cull_filled, 1);
        assert_eq!(s.resolve_filled, 1);
        let line = format_line(s, true).unwrap();
        assert!(line.contains("filled 2"), "{line}");
        assert!(line.contains("XIAOHU_NATIVE_KEEP_REFLECTION_DEPTH=1"), "{line}");
    }

    #[test]
    fn log_line_is_omitted_when_neither_shader_ran() {
        assert_eq!(format_line(Snapshot::default(), false), None);
        assert_eq!(format_line(Snapshot::default(), true), None);
    }
}
