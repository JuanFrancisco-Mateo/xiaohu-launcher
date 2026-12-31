//! Enables the engine's built-in opacity fade-in for near buildings/geometry and props loaded in sight.
//!
//! At `+0x03E5_7175` the engine clears its per-LOD fade mask to 0 each frame so buildings and walls pop in
//! instantaneously. Setting bits 0 (near geometry) and 5 (props) while leaving intermediate LOD bits 1..4 off
//! enables smooth crossfade without causing coarse LOD shells to linger over detailed meshes. Adjusting the
//! per-frame opacity step at `+0x0262_865B` from 51 (`0x33`, 5 frames) to 32 (`0x20`, 8 frames) softens the
//! transition at higher framerates with zero runtime CPU cost.
//!
//! Switch: `XIAOHU_NATIVE_FADE_IN=1` (off by default).
//! Whom it is from stands in `native/NOTICE.md`.

const SWITCH: &str = "XIAOHU_NATIVE_FADE_IN";

const LEVEL_NEAR: u8 = 1 << 0;
const LEVEL_PROPS: u8 = 1 << 5;
const FADE_MASK: u8 = LEVEL_NEAR | LEVEL_PROPS;

struct ByteEdit {
    rva: usize,
    old: &'static [u8],
    new: &'static [u8],
}

/// Retail instructions: `mov dword ptr [rip+0x5FA01B1], 0` and `add ecx, 0x33`.
const EDITS: [ByteEdit; 2] = [
    ByteEdit {
        rva: 0x03E5_7175,
        old: &[0xC7, 0x05, 0xB1, 0x01, 0xFA, 0x05, 0x00, 0x00, 0x00, 0x00],
        new: &[0xC7, 0x05, 0xB1, 0x01, 0xFA, 0x05, FADE_MASK, 0x00, 0x00, 0x00],
    },
    ByteEdit {
        rva: 0x0262_865B,
        old: &[0x83, 0xC1, 0x33],
        new: &[0x83, 0xC1, 0x20],
    },
];

/// # Safety
/// Retail image for [`crate::title::BUILD`] mapped at `base`; no title threads running.
unsafe fn apply(base: usize) -> Result<(), String> {
    for edit in &EDITS {
        // SAFETY: read-only byte check on mapped retail `.text`.
        let actual = unsafe { std::slice::from_raw_parts((base + edit.rva) as *const u8, edit.old.len()) };
        if actual != edit.old {
            return Err(format!("unexpected bytes at +{:#x}", edit.rva));
        }
    }
    let mut done = 0usize;
    for edit in &EDITS {
        // SAFETY: verified whole instructions; title is idle.
        if let Err(why) = unsafe { super::change(base, edit.rva, edit.old, edit.new, "world fade-in") } {
            for prev in EDITS[..done].iter().rev() {
                // SAFETY: rolling back bytes just written above.
                let _ = unsafe { super::change(base, prev.rva, prev.new, prev.old, "world fade-in rollback") };
            }
            return Err(why);
        }
        done += 1;
    }
    Ok(())
}

/// Installs the world fade-in byte patches when `XIAOHU_NATIVE_FADE_IN=1`, the speed bundle or [`super::far_detail`] is set.
///
/// # Safety
/// Same as [`apply`].
pub(super) unsafe fn install(base: usize) {
    if !super::mends::own_or(SWITCH, super::at_speed::BUNDLE) && !super::far_detail::softer(SWITCH) {
        return;
    }
    // SAFETY: forwarded from caller.
    match unsafe { apply(base) } {
        Ok(()) if super::at_speed::bundled() || super::far_detail::bundled() => tracing::info!("the engine: near geometry and prop fade-in enabled ({SWITCH}=0: off)"),
        Ok(()) => tracing::info!("the engine: near geometry and prop fade-in enabled ({SWITCH}=1)"),
        Err(why) => tracing::warn!("the engine: world fade-in skipped ({why})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_includes_only_near_and_props_never_intermediate_lods() {
        assert_eq!(FADE_MASK, 0x21);
        assert_eq!(FADE_MASK & 0b0001_1110, 0, "intermediate LOD bits must stay cleared");
        for edit in &EDITS {
            assert_eq!(edit.old.len(), edit.new.len());
        }
        assert_eq!(&EDITS[0].old[..6], &EDITS[0].new[..6]);
        assert_eq!(&EDITS[0].new[6..], &[0x21, 0, 0, 0]);
        assert_eq!(&EDITS[1].old[..2], &EDITS[1].new[..2]);
        assert_eq!(EDITS[1].new[2], 0x20);
    }
}
