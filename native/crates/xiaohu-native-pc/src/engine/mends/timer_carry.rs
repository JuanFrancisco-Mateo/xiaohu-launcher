//! Whole-millisecond timer steps without losing what each frame leaves over: on with
//! `XIAOHU_NATIVE_TIMER_CARRY=1` or `XIAOHU_NATIVE_OVER_60=1`, off by itself until verified in play. (Classic has the same as
//! `XIAOHU_TIMER_CARRY`.)
//!
//! Each of the title's timers keeps its total in milliseconds (`+0`), what a frame left of a
//! millisecond (`+0x18`, added to the next one), its last step in seconds (`+0xC`) and that step
//! in whole milliseconds (`+0x10`). The total uses what was left over, the step's milliseconds do
//! not: they are cut from this frame's length alone. Whatever adds up or takes off `+0x10`
//! therefore runs slow by about half a millisecond a frame on average (about 1 % at 30 fps, 3 %
//! at 60, 4 to 6 % at 120, and up to 13.6 % at steady 144). Both whole numbers are in registers
//! where `+0x10` is written; one byte writes the total's (`eax`) in place of the cut one (`edx`),
//! so the steps add up to the total exactly.

use xiaohu_native_loader::DetourError;

use super::{Mend, Site};

pub(super) const MEND: Mend = Mend {
    switch: "XIAOHU_NATIVE_TIMER_CARRY",
    by_itself: false,
    does: "what a frame leaves of a millisecond counts in the next step",
    sites: &SITES,
    place,
};

/// End of the timers' step (`+0x2226040`), from the step in seconds on (`xmm0`) to its return.
const TIMER_END: usize = 0x222_60B3;
#[rustfmt::skip]
const TIMER_END_CODE: [u8; 115] = [
    0xC5, 0xFA, 0x10, 0x49, 0x18, 0xC5, 0xFA, 0x10, 0x15, 0x68, 0x3B, 0xF3, //
    0x03, 0xC4, 0xE2, 0x79, 0x99, 0x0D, 0xFB, 0x3D, 0xF3, 0x03, 0xC5, 0xF2, //
    0x59, 0xCA, 0xC4, 0xE3, 0x71, 0x0A, 0xD9, 0x0B, 0xC4, 0xE1, 0xFA, 0x2C, //
    0xC1, 0xC5, 0xF2, 0x5C, 0xCB, 0xC5, 0xFA, 0x11, 0x49, 0x18, 0xC5, 0xFA, //
    0x59, 0xCA, 0xC5, 0xFA, 0x11, 0x41, 0x0C, 0xC4, 0xE1, 0xFA, 0x2C, 0xD1, //
    0xC5, 0xFA, 0x10, 0x0D, 0xE1, 0x0D, 0xDA, 0x03, 0x89, 0x51, 0x10, 0xC5, //
    0xF2, 0x5E, 0xC0, 0xC4, 0xE2, 0x79, 0x58, 0x0D, 0x71, 0xD6, 0xD1, 0x03, //
    0xC4, 0xE3, 0x71, 0x22, 0xC8, 0x00, 0xC5, 0xFA, 0x11, 0x41, 0x14, 0x48, //
    0x8B, 0x11, 0xC4, 0xE1, 0xF9, 0x6E, 0xC2, 0x89, 0x51, 0x08, 0xC5, 0xF9, //
    0xFE, 0xC1, 0xC5, 0xF9, 0xD6, 0x01, 0xC3,
];
/// In [`TIMER_END_CODE`]: `mov [rcx+0x10], edx`.
const STEP_MS_AT: usize = 0x44;
const STEP_MS_CUT: [u8; 3] = [0x89, 0x51, 0x10];
/// `mov [rcx+0x10], eax`.
const STEP_MS_CARRIED: [u8; 3] = [0x89, 0x41, 0x10];

static SITES: [Site; 1] = [(TIMER_END, &TIMER_END_CODE)];

/// # Safety
/// `at` is mapped code, [`TIMER_END_CODE`]'s length of it, that no thread executes; if it is that
/// block, `eax` holds the carried whole milliseconds where [`STEP_MS_CUT`] stands.
unsafe fn patch(at: usize) -> Result<(), DetourError> {
    // SAFETY: mapped, by contract. The whole end of the step is compared before writing.
    if unsafe { std::slice::from_raw_parts(at as *const u8, TIMER_END_CODE.len()) } != TIMER_END_CODE {
        return Err(DetourError::OtherCode(at));
    }
    // SAFETY: checked above; same-length store from `eax` instead of `edx`; no title thread runs yet.
    unsafe { xiaohu_native_loader::patch(at + STEP_MS_AT, &STEP_MS_CUT, &STEP_MS_CARRIED) }
}

/// # Safety
/// [`Mend::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    // SAFETY: the title's own timer step, just compared, which nothing runs yet.
    unsafe { patch(base.wrapping_add(TIMER_END)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cut_store_lies_at_its_offset_in_the_timer_end() {
        assert!(!MEND.by_itself);
        assert_eq!(TIMER_END_CODE[STEP_MS_AT..STEP_MS_AT + 3], STEP_MS_CUT);
        assert_eq!(STEP_MS_CUT.len(), STEP_MS_CARRIED.len());
        assert_eq!(SITES, [(TIMER_END, &TIMER_END_CODE[..])]);
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    mod code {
        use super::*;
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree,
        };

        /// A private RWX page with `code` at 0 and `data` at 0x100. Freed by the caller.
        unsafe fn page(code: &[u8], data: &[u32]) -> usize {
            // SAFETY: fresh private page, written before execution.
            unsafe {
                let page = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
                assert!(!page.is_null() && code.len() <= 0x100);
                std::ptr::copy_nonoverlapping(code.as_ptr(), page.cast(), code.len());
                std::ptr::copy_nonoverlapping(data.as_ptr(), page.cast::<u8>().add(0x100).cast(), data.len());
                page as usize
            }
        }

        unsafe fn free(page: usize) {
            // SAFETY: page allocated in `page`.
            assert_ne!(unsafe { VirtualFree(page as *mut _, 0, MEM_RELEASE) }, 0);
        }

        /// The title's own end of a timer step, run with and without the byte:
        /// the total is the same, and only with it do the steps add up to it.
        #[test]
        fn the_steps_in_milliseconds_add_up_to_the_total() {
            if !std::arch::is_x86_feature_detected!("avx2") || !std::arch::is_x86_feature_detected!("fma") {
                return;
            }
            let run = |carried: bool, rate: f32| {
                // `fn(timer: rcx, step: xmm1)`: move step into xmm0 first.
                let mut code = vec![0xC5, 0xF8, 0x28, 0xC1];
                code.extend_from_slice(&TIMER_END_CODE);
                // Its four constants (1000, 0.001, 1.0 and integer 1) at 0x100.
                for (n, field) in [0x9, 0x12, 0x40, 0x50].into_iter().enumerate() {
                    let field = field + 4;
                    let away = (0x100 + 4 * n - (field + 4)) as i32;
                    code[field..field + 4].copy_from_slice(&away.to_le_bytes());
                }
                if carried {
                    code[4 + STEP_MS_AT..][..3].copy_from_slice(&STEP_MS_CARRIED);
                }
                // SAFETY: private page of whole instructions writing 0x1C bytes at its first argument.
                unsafe {
                    let mem = page(&code, &[1000f32.to_bits(), 0.001f32.to_bits(), 1f32.to_bits(), 1]);
                    let step = std::mem::transmute::<usize, extern "system" fn(*mut u32, f32)>(mem);
                    let mut timer = [0u32; 8];
                    let (mut steps, mut real) = (0u64, 0f64);
                    for n in 0..5000u32 {
                        let seconds = (1.0 + 0.2 * ((n * 7919 % 1000) as f32 / 1000.0 - 0.5)) / rate;
                        step(timer.as_mut_ptr(), seconds);
                        steps += u64::from(timer[4]);
                        real += f64::from(seconds) * 1000.0;
                        assert_eq!((timer[1], timer[3]), (n + 1, seconds.to_bits()));
                    }
                    free(mem);
                    assert!((f64::from(timer[0]) - real).abs() < 30.0, "{} ms of {real}", timer[0]);
                    (u64::from(timer[0]), steps)
                }
            };
            for rate in [30.0, 60.0, 90.0, 120.0, 144.0] {
                let (total, steps) = run(false, rate);
                assert!(total - steps > 1500, "at {rate}: the title loses {} ms of {total}", total - steps);
                let (same, steps) = run(true, rate);
                assert_eq!((same, steps), (total, total), "at {rate}");
            }
        }

        #[test]
        fn patch_writes_only_the_carried_store_and_refuses_other_code() {
            // SAFETY: private page holding exact retail bytes.
            unsafe {
                let mem = page(&TIMER_END_CODE, &[]);
                patch(mem).expect("retail bytes patch cleanly");
                let now = std::slice::from_raw_parts(mem as *const u8, TIMER_END_CODE.len());
                assert_eq!(&now[..STEP_MS_AT], &TIMER_END_CODE[..STEP_MS_AT]);
                assert_eq!(&now[STEP_MS_AT..STEP_MS_AT + 3], &STEP_MS_CARRIED);
                assert_eq!(&now[STEP_MS_AT + 3..], &TIMER_END_CODE[STEP_MS_AT + 3..]);
                free(mem);

                let mut other = TIMER_END_CODE;
                other[0] ^= 1;
                let mem = page(&other, &[]);
                assert!(matches!(patch(mem), Err(DetourError::OtherCode(_))));
                assert_eq!(std::slice::from_raw_parts(mem as *const u8, other.len()), other);
                free(mem);
            }
        }
    }
}
