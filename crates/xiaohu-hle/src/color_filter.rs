//! How strong the title's warm colour tint is (`XIAOHU_COLOR_FILTER`, the
//! menu's "Color filter", 0 to 100 %), build 1.0.2.1 only.
//!
//! Every frame the title mixes its time-of-day values, one `f32` a variable,
//! and one function takes two of them, `color_temperature_target` and
//! `color_temperature_tint`, for the picture. Nothing else in its code reads
//! those two. The one call of that function is redirected: with less than
//! 100 % asked for, the two values are made that share of themselves before
//! it, and when it returns they are put back, so nothing else changes and no
//! share is ever taken twice. 0 is neutral for both, and their default. At
//! 100 % nothing is written. No shader is touched; a change shows at once, or
//! over the moment the title takes to ease from one tint to the next.
//!
//! How a variable's index is known: as in `crate::screenfx`, from the title's
//! table of them, which holds the name's hash at that index. That is checked
//! before the call is touched.

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use xiaohu_loader::callhook::{self, Regs};

/// The first 16 hex digits of build 1.0.2.1's BLAKE3 hash.
const BUILD_1_0_2_1: &str = "b99f876b74d4a77f";

/// `0x1452a9bf6: call 0x140496bf0`, the colour temperature taken.
const CALL_SITE: usize = 0x052a_9bf6;
const READER: usize = 0x0049_6bf0;
/// The frame's values, one `f32` a variable, by the variable's index.
const VALUES: usize = 0x0ab4_8d40;
/// The table of the variables: 24 bytes each, its index, its name's hash.
const VARIABLES: usize = 0x065d_9a20;
/// The two variables: index, name's hash.
const TINT: [(usize, u32); 2] = [
    // color_temperature_target
    (0x471, 0x9130_f059),
    // color_temperature_tint
    (0x473, 0x9c27_e2f7),
];

/// What stays of the tint, in per cent; 100 is the title's own look.
static PERCENT: AtomicU32 = AtomicU32::new(100);
static BASE: AtomicUsize = AtomicUsize::new(0);
static RETURN_STUB: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// While the function runs: where it returns to, and the title's two values.
    static UNDER_WAY: Cell<Option<(u64, [f32; 2])>> = const { Cell::new(None) };
}

/// The menu's choice, from the next frame on.
pub fn ask(percent: u32) {
    PERCENT.store(percent.min(100), Ordering::Relaxed);
}

/// `found` with `percent` of it left; a value that is no number stays.
fn toned(found: f32, percent: u32) -> f32 {
    if found.is_finite() { found * (percent.min(100) as f32 / 100.0) } else { found }
}

/// Before the function: the two values made the share asked for.
unsafe extern "C" fn taking(regs: *mut Regs) {
    let percent = PERCENT.load(Ordering::Relaxed);
    if percent >= 100 {
        return;
    }
    let stub = RETURN_STUB.load(Ordering::Acquire);
    if stub == 0 || UNDER_WAY.get().is_some() {
        return;
    }
    let values = (BASE.load(Ordering::Acquire) + VALUES) as *mut f32;
    // SAFETY: the title's array, of the build `install` checked, on the thread
    // that fills it; `regs` is `callhook`'s saved registers, whose `ret` may be
    // replaced with a stub of its own.
    unsafe {
        let had = TINT.map(|(index, _)| values.add(index).read());
        for ((index, _), was) in TINT.into_iter().zip(had) {
            values.add(index).write(toned(was, percent));
        }
        UNDER_WAY.set(Some(((*regs).ret, had)));
        (*regs).ret = stub as u64;
    }
}

/// The function returned: the title's values back, and on to its caller.
unsafe extern "C" fn taken(_rax: u64, back_to: *mut u64) {
    // (Always there: only `taking` sends a return here, on this thread.)
    let Some((back, had)) = UNDER_WAY.take() else { std::process::abort() };
    let values = (BASE.load(Ordering::Acquire) + VALUES) as *mut f32;
    // SAFETY: as in `taking`; `back_to` is the stub's slot for the return address.
    unsafe {
        for ((index, _), was) in TINT.into_iter().zip(had) {
            values.add(index).write(was);
        }
        *back_to = back;
    }
}

/// Whether the title's table names the two variables where they are looked for.
fn named(entry: impl Fn(usize) -> [u32; 2]) -> bool {
    TINT.into_iter().all(|(index, name)| entry(index) == [index as u32, name])
}

/// Redirects the call that takes the colour temperature, if the image is build
/// 1.0.2.1 (`blake3_hex`).
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    if !blake3_hex.to_ascii_lowercase().starts_with(BUILD_1_0_2_1) {
        tracing::warn!("color filter: not for this build, its row does nothing");
        return;
    }
    // SAFETY: the table lies in the image's data, whose build was checked.
    if !named(|index| unsafe { ((base + VARIABLES + 24 * index) as *const [u32; 2]).read_unaligned() }) {
        tracing::warn!("color filter: the title's values are not where they are looked for, its row does nothing");
        return;
    }
    let stub = match callhook::after_stub(taken) {
        Ok(stub) => stub,
        Err(e) => {
            tracing::warn!(error = %e, "color filter: no return stub, its row does nothing");
            return;
        }
    };
    BASE.store(base, Ordering::Release);
    RETURN_STUB.store(stub, Ordering::Release);
    // SAFETY: the caller's promise; the bytes are checked to be that call first.
    match unsafe { callhook::redirect_call(base + CALL_SITE, base + READER, taking) } {
        Ok(()) => tracing::info!("color filter: hook installed (XIAOHU_COLOR_FILTER)"),
        Err(e) => tracing::warn!(error = %e, "color filter: not hooked, its row does nothing"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The name hash the title's tables use.
    fn joaat(s: &str) -> u32 {
        let mut h: u32 = 0;
        for b in s.bytes() {
            h = h.wrapping_add(u32::from(b));
            h = h.wrapping_add(h << 10);
            h ^= h >> 6;
        }
        h = h.wrapping_add(h << 3);
        h ^= h >> 11;
        h.wrapping_add(h << 15)
    }

    #[test]
    fn the_two_variables_are_looked_for_by_their_names() {
        assert_eq!(TINT.map(|t| t.1), [joaat("color_temperature_target"), joaat("color_temperature_tint")]);
        let table = |index: usize| match index {
            0x471 => [0x471, 0x9130_f059],
            0x473 => [0x473, 0x9c27_e2f7],
            _ => [index as u32, 0],
        };
        assert!(named(table));
        assert!(!named(|index| [index as u32, 0]));
        assert!(!named(|index| [table(index)[0] + 1, table(index)[1]]));
    }

    #[test]
    fn a_share_of_the_tint_stays_and_all_of_it_at_a_hundred() {
        assert_eq!([0, 25, 50, 100, 250].map(|p| toned(-8.0, p)), [0.0, -2.0, -4.0, -8.0, -8.0]);
        assert!(toned(f32::NAN, 0).is_nan());
        assert_eq!(toned(f32::INFINITY, 0), f32::INFINITY);
    }

    /// The hook's two halves over an image of ours: the function finds the share, the title its own values after it.
    #[test]
    fn the_titles_values_come_back_behind_the_call() {
        let mut image = vec![0u8; VALUES + 4 * 0x480];
        let base = image.as_mut_ptr() as usize;
        let at = |n: usize| (base + VALUES + 4 * TINT[n].0) as *mut f32;
        // SAFETY: inside `image`.
        unsafe {
            at(0).write_unaligned(-6.0);
            at(1).write_unaligned(3.0);
        }
        BASE.store(base & !3, Ordering::Release);
        assert_eq!(base & 3, 0, "a large allocation is aligned");
        RETURN_STUB.store(0x1234, Ordering::Release);
        assert_eq!(PERCENT.load(Ordering::Relaxed), 100, "the title's own look until somebody asks");
        let mut regs = Regs { r11: 0, r10: 0, r9: 0, r8: 0, rdx: 0, rcx: 0, rax: 0, flags: 0, ret: 77 };
        // SAFETY: `regs` and the image are ours.
        unsafe {
            taking(&mut regs);
            assert_eq!((regs.ret, at(0).read(), at(1).read()), (77, -6.0, 3.0), "at 100 % nothing is done");
            ask(50);
            taking(&mut regs);
            assert_eq!((regs.ret, at(0).read(), at(1).read()), (0x1234, -3.0, 1.5));
            let mut back = 0;
            taken(0, &mut back);
            assert_eq!((back, at(0).read(), at(1).read()), (77, -6.0, 3.0));
        }
        ask(100);
        RETURN_STUB.store(0, Ordering::Release);
        BASE.store(0, Ordering::Release);
    }
}
