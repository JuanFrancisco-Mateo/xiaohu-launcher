//! A draw of the title's whose pass has no pipeline (build b99f876b), left out instead of ending the game. On by default,
//! `XIAOHU_NATIVE_EMPTY_DRAWS=0` leaves the crash.
//!
//! The title draws a mesh pass by pass (`+0x4e7e620`): it takes the pass's pipeline from its effect's list and compares it with the bound one, to
//! see what has to be set again. Whether there is one at all it looks at for the bound one alone. An empty place in the list ended the game there
//! (`+0x4e7e9a4`, read of 0x30), or, with none bound either, where the draw begins (`+0x33d53`, read of 0x79). Why the place was empty is not known.
//! The first goes on with the next pass, as after any other; the second gives the answer the title has there for a pipeline that is not compiled yet:
//! nothing was drawn.
use crate::script_null::read;
use std::ffi::OsStr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

/// `mov r11, [r8 + 0x30] ; test r11, r11`: the next pass's pipeline read.
const COMPARED: (usize, [u8; 7]) = (0x4e7_e9a4, [0x4d, 0x8b, 0x58, 0x30, 0x4d, 0x85, 0xdb]);
/// `mov [rsp + 0x20], rdi`: a register put away on the way to that.
const PUT_AWAY: (usize, [u8; 5]) = (0x4e7_e987, [0x48, 0x89, 0x7c, 0x24, 0x20]);
/// `inc r13 ; mov qword [rdx + 0x12748], 0 ; cmp r15d, r13d`: on to the next pass. (`al` says there that the thread's own data is ready.)
const NEXT: (usize, [u8; 17]) = (0x4e7_e8c7, [0x49, 0xff, 0xc5, 0x48, 0xc7, 0x82, 0x48, 0x27, 1, 0, 0, 0, 0, 0, 0x45, 0x39, 0xef]);
/// `mov al, [rsi + 0x79] ; cmp [rbx + 0x1237d], al`: the bound pipeline read as a draw begins.
const BOUND: (usize, [u8; 9]) = (0x3_3d53, [0x8a, 0x46, 0x79, 0x38, 0x83, 0x7d, 0x23, 1, 0]);
/// `add rsp, 0x48 ; pop rbx ; ...`: the end of that function, its answer in `eax`.
const END: (usize, [u8; 8]) = (0x3_444c, [0x48, 0x83, 0xc4, 0x48, 0x5b, 0x5d, 0x5f, 0x5e]);

/// Where the title is mapped; nought: such a draw is left to crash.
static TITLE: AtomicUsize = AtomicUsize::new(0);
static LEFT_OUT: AtomicU64 = AtomicU64::new(0);

fn wanted_of(value: Option<&OsStr>) -> bool {
    !value.is_some_and(|v| matches!(v.to_string_lossy().trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// Has such draws left out in the title mapped at `base`, the build these places are of; whether it does.
pub fn leave_out_empty_draws(base: usize) -> bool {
    let wanted = wanted_of(std::env::var_os("XIAOHU_NATIVE_EMPTY_DRAWS").as_deref());
    let on = wanted && base != 0 && is_the_build(base);
    TITLE.store(if on { base } else { 0 }, Relaxed);
    on
}

fn is_the_build(base: usize) -> bool {
    fn there<const N: usize>(base: usize, (at, bytes): (usize, [u8; N])) -> bool {
        read(base + at) == Some(bytes)
    }
    there(base, COMPARED) && there(base, PUT_AWAY) && there(base, NEXT) && there(base, BOUND) && there(base, END)
}

/// Leaves such a draw out and lets the thread go on: whether it did.
pub(crate) fn recover(record: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    let base = TITLE.load(Relaxed);
    if base == 0 || record.ExceptionCode != EXCEPTION_ACCESS_VIOLATION || record.NumberParameters != 2 || !recover_at(base, &record.ExceptionInformation[..2], ctx) {
        return false;
    }
    let n = LEFT_OUT.fetch_add(1, Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::warn!("a draw of the title's without a pipeline is left out ({n} so far; XIAOHU_NATIVE_EMPTY_DRAWS=0 leaves the crash)");
    }
    true
}

fn recover_at(base: usize, access: &[usize], ctx: &mut CONTEXT) -> bool {
    match (ctx.Rip as usize).wrapping_sub(base) {
        at if at == COMPARED.0 && access == [0, 0x30] && ctx.R8 == 0 => {
            let Some(rdi) = read(ctx.Rsp as usize + 0x20) else { return false };
            ctx.Rdi = u64::from_le_bytes(rdi);
            ctx.Rax = 1;
            ctx.Rip = (base + NEXT.0) as u64;
            true
        }
        at if at == BOUND.0 && access == [0, 0x79] && ctx.Rsi == 0 => {
            ctx.Rax = 0;
            ctx.Rip = (base + END.0) as u64;
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_draws_switch_defaults_on_and_zero_disables() {
        assert!(wanted_of(None) && wanted_of(Some(OsStr::new("1"))) && wanted_of(Some(OsStr::new(""))));
        for off in ["0", "off", " FALSE ", "no"] {
            assert!(!wanted_of(Some(OsStr::new(off))), "{off}");
        }
    }

    #[test]
    fn a_draw_without_a_pipeline_is_left_out_and_nothing_else() {
        let stack = [0u64, 0, 0, 0, 0x1234, 0];
        // SAFETY: plain numbers.
        let new = || unsafe { std::mem::zeroed::<CONTEXT>() };
        let base = 0x1_0000;
        let mut ctx = CONTEXT { Rip: (base + COMPARED.0) as u64, Rsp: stack.as_ptr() as u64, Rax: 9, Rdi: 7, R13: 2, ..new() };
        assert!(!recover_at(base, &[1, 0x30], &mut ctx) && !recover_at(base, &[0, 0x38], &mut ctx));
        ctx.R8 = 8;
        assert!(!recover_at(base, &[0, 0x30], &mut ctx));
        ctx.R8 = 0;
        assert!(recover_at(base, &[0, 0x30], &mut ctx));
        assert_eq!((ctx.Rip as usize, ctx.Rdi, ctx.Rax, ctx.R13), (base + NEXT.0, 0x1234, 1, 2));
        let mut ctx = CONTEXT { Rip: (base + BOUND.0) as u64, Rax: 5, Rsi: 1, ..new() };
        assert!(!recover_at(base, &[0, 0x79], &mut ctx));
        ctx.Rsi = 0;
        assert!(recover_at(base, &[0, 0x79], &mut ctx));
        assert_eq!((ctx.Rip as usize, ctx.Rax), (base + END.0, 0));
        ctx.Rip = 0x5555;
        assert!(!recover_at(base, &[0, 0x79], &mut ctx));
    }
}
