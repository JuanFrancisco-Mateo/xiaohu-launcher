//! Dynamic ray-tracing vertex room at RT Low (`XIAOHU_NATIVE_RT_LOW_CORNER_ROOM=1`, off by default).
//!
//! Moving meshes (cars, peds) allocate skinned vertices from a shared per-frame buffer for dynamic BLAS builds.
//! At RT Low the engine sets this capacity to 1,048,576 (`0x10_0000`) vertices, compared to 3,145,728 (`0x30_0000`)
//! at Medium and High. In dense streets the Low budget overflows and drops moving objects from reflections and traced
//! shadows. When enabled, this patches the Low immediate at `+0x325_E759` to Medium's capacity (+40 MiB at Low only).

/// `mov dword ptr [rip + 0x51C2079], 0x100000` (sets `ROOM` at `+0x842_07DC` for RT Low).
const LOW_SET_AT: usize = 0x325_E759;
const LOW_OWN: [u8; 10] = [0xC7, 0x05, 0x79, 0x20, 0x1C, 0x05, 0x00, 0x00, 0x10, 0x00];
const LOW_MEDIUM: [u8; 10] = [0xC7, 0x05, 0x79, 0x20, 0x1C, 0x05, 0x00, 0x00, 0x30, 0x00];
const ROOM_RVA: usize = 0x842_07DC;

fn wanted(said: Option<&str>) -> bool {
    said.is_some_and(|v| v.trim() == "1")
}

/// # Safety
/// The game image of this build is mapped at `base` and no game thread runs yet.
pub(super) unsafe fn install(base: usize) {
    if !wanted(std::env::var("XIAOHU_NATIVE_RT_LOW_CORNER_ROOM").ok().as_deref()) {
        return;
    }
    // SAFETY: by contract; `super::mend` verifies all 10 original bytes before patching.
    match unsafe { super::mend(base, LOW_SET_AT, &LOW_OWN, &LOW_MEDIUM, "room for moving objects in rays at Low") } {
        Ok(()) => tracing::info!("the engine: rays at Low use Medium's moving-object vertex room (3M vs 1M; XIAOHU_NATIVE_RT_LOW_CORNER_ROOM=1)"),
        Err(why) => tracing::warn!("the engine: rays at Low keep default vertex room: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rt_low_corner_room_switch_and_rip_target() {
        assert!(!wanted(None) && !wanted(Some("0")) && !wanted(Some("")));
        assert!(wanted(Some("1")) && wanted(Some(" 1 ")));
        let disp = i32::from_le_bytes([LOW_OWN[2], LOW_OWN[3], LOW_OWN[4], LOW_OWN[5]]);
        assert_eq!((LOW_SET_AT + LOW_OWN.len()).wrapping_add_signed(disp as isize), ROOM_RVA);
        assert_eq!(&LOW_OWN[..6], &LOW_MEDIUM[..6]);
        assert_eq!(u32::from_le_bytes(LOW_OWN[6..10].try_into().unwrap()), 0x10_0000);
        assert_eq!(u32::from_le_bytes(LOW_MEDIUM[6..10].try_into().unwrap()), 0x30_0000);
    }
}
