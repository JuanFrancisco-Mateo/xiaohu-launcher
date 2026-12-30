//! Instructions of the console's processor that others do not have, replaced before the program runs (`XIAOHU_NATIVE_PC_CONSOLE_ONLY`, on; `0`: not).
//!
//! The program is built for one processor of AMD's. Intel's do not know its `insertq` (a field of one register put into another), `monitorx` and
//! `mwaitx` (standing at an address): each time one comes along the processor raises an exception, and the loader's handler does what it stands for
//! (`xiaohu-native-loader`, `console_insn.rs`). That is right, and costs a microsecond or more every time, on the engine's own threads.
//!
//! So on a processor that lacks them the places get code that does the same without an exception:
//!
//! * The nineteen `insertq` all put whole bytes from the bottom of a register at a whole byte of another. That is one or two of the usual instructions
//!   for a word or a byte ([`insert`]), which leave the flags and all other registers alone. The upper half of the target, which AMD's manual calls undefined
//!   after an `insertq`, stays.
//! * The two loops with `monitorx` and `mwaitx` look at their word again behind each: an empty instruction and a pause.
//!
//! The rest (`clwb`, `clzero`) is the loader's as before. On AMD's processors nothing is changed. After our other engine's `clwb_patch.rs`, which finds the places
//! by itself; here they are written down, and compared.
use std::arch::x86_64::{__cpuid, __cpuid_count};

use super::parts::CONSOLE_ONLY;

/// `insertq to, from, bits, at`: where, and those four.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Insert {
    rva: usize,
    to: u8,
    from: u8,
    bits: u8,
    at: u8,
}

const fn i(rva: usize, to: u8, from: u8, bits: u8, at: u8) -> Insert {
    Insert { rva, to, from, bits, at }
}

const INSERTS: [Insert; 19] = [
    i(0x27_C8F2, 9, 7, 8, 0),
    i(0x27_E9F1, 8, 7, 24, 0),
    i(0x2E_7FF1, 0, 1, 16, 16),
    i(0x7F_1AC9, 11, 12, 16, 16),
    i(0x7F_1B29, 4, 3, 16, 16),
    i(0x7F_1B38, 5, 3, 16, 16),
    i(0x7F_1B44, 6, 3, 16, 16),
    i(0xF7_5FB3, 14, 13, 16, 16),
    i(0xF7_62B7, 14, 13, 16, 16),
    i(0xF7_65B5, 14, 13, 16, 16),
    i(0xF7_68B0, 14, 13, 16, 16),
    i(0x269_DCB2, 4, 5, 16, 48),
    i(0x32B_C150, 0, 2, 16, 16),
    i(0x43D_440E, 0, 0, 8, 8),
    i(0x43D_491B, 0, 0, 8, 8),
    i(0x455_BAC7, 1, 1, 8, 16),
    i(0x508_4782, 0, 0, 8, 24),
    i(0x546_D4A2, 0, 0, 8, 24),
    i(0x55B_1811, 1, 1, 8, 24),
];

const MONITORX: ([usize; 2], [u8; 3], [u8; 3]) = ([0x4FB_0BD7, 0x4FB_0D21], [0x0F, 0x01, 0xFA], [0x0F, 0x1F, 0x00]);
const MWAITX: ([usize; 2], [u8; 3], [u8; 3]) = ([0x4FB_0C00, 0x4FB_0D52], [0x0F, 0x01, 0xFB], [0xF3, 0x90, 0x90]);

/// Longest `tpause` wait in place of a timed `mwaitx`, in TSC cycles (~10 us at 3-4 GHz).
const TPAUSE_MOST: u32 = 32 << 10;

/// Whether the host processor advertises WAITPKG (`tpause`, CPUID leaf 7 ECX bit 5).
fn has_waitpkg() -> bool {
    __cpuid(0).eax >= 7 && (__cpuid_count(7, 0).ecx & (1 << 5)) != 0
}

fn parse_wait_tpause(val: Option<&str>) -> bool {
    val.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// `XIAOHU_NATIVE_WAIT_TPAUSE=1` (off by default): on WAITPKG processors, replace timed
/// `mwaitx` sites (`mov ecx, imm32; xor eax, eax; mwaitx`) with a bounded C0.1 `tpause`
/// stub instead of `pause`, cutting spin-wait CPU burn in the title's fence waits.
fn wait_tpause_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| has_waitpkg() && parse_wait_tpause(std::env::var("XIAOHU_NATIVE_WAIT_TPAUSE").ok().as_deref()))
}

/// Call-stub body for `mov ecx, imm32; xor eax, eax; mwaitx`: executes `tpause` (C0.1)
/// until the shorter of the title's timer in EBX (when `imm & 2 != 0`) and [`TPAUSE_MOST`]
/// TSC cycles, restores `rdx`, leaves `ecx = imm`, `eax = 0`, and returns.
fn tpause_stub(imm: u32) -> Vec<u8> {
    let most = TPAUSE_MOST.to_le_bytes();
    let mut code = vec![0x52, 0x0F, 0x31]; // push rdx; rdtsc
    if imm & 2 != 0 {
        code.extend([0x89, 0xD9, 0x81, 0xF9]); // mov ecx, ebx; cmp ecx, most
        code.extend(most);
        code.extend([0x76, 0x05]); // jbe +5 (skip mov ecx, most)
    }
    code.push(0xB9); // mov ecx, most
    code.extend(most);
    code.extend([0x01, 0xC8, 0x83, 0xD2, 0x00]); // add eax, ecx; adc edx, 0
    code.extend([0xB9, 1, 0, 0, 0]); // mov ecx, 1 (C0.1)
    code.extend([0x66, 0x0F, 0xAE, 0xF1]); // tpause ecx
    code.push(0x5A); // pop rdx
    code.push(0xB9); // mov ecx, imm
    code.extend(imm.to_le_bytes());
    code.extend([0x31, 0xC0, 0xC3]); // xor eax, eax; ret
    code
}

/// Attempts to replace `mov ecx, imm32; xor eax, eax; mwaitx` ending at `at + 3` with a
/// call to [`tpause_stub`]. Returns `Ok(true)` if patched, `Ok(false)` if the preceding
/// 7 bytes do not match the expected timed-wait sequence.
unsafe fn try_patch_mwaitx_tpause(at: usize) -> Result<bool, xiaohu_native_loader::DetourError> {
    let Some(start) = at.checked_sub(7) else { return Ok(false) };
    let mut seq = [0u8; 10];
    // SAFETY: `at` is inside the mapped title code and `start` is 7 bytes earlier in the same function.
    unsafe { std::ptr::copy_nonoverlapping(start as *const u8, seq.as_mut_ptr(), 10) };
    let [0xB9, a, b, c, d, 0x31 | 0x33, 0xC0, 0x0F, 0x01, 0xFB] = seq else { return Ok(false) };
    let imm = u32::from_le_bytes([a, b, c, d]);
    // SAFETY: bytes verified above; stub preserves rdx/rbx and leaves ecx=imm, eax=0.
    unsafe { xiaohu_native_loader::call_stub(start, &seq, &tpause_stub(imm)) }?;
    tracing::info!(at = format_args!("{at:#x}"), "console_only: timed mwaitx uses tpause (XIAOHU_NATIVE_WAIT_TPAUSE=1)");
    Ok(true)
}

impl Insert {
    /// The instruction itself.
    fn code(self) -> Vec<u8> {
        let rex = 0x40 | (self.to >> 3) << 2 | self.from >> 3;
        let mut code = vec![0xF2];
        code.extend((rex != 0x40).then_some(rex));
        code.extend([0x0F, 0x78, 0xC0 | (self.to & 7) << 3 | self.from & 7, self.bits, self.at]);
        code
    }
}

/// `66 [rex] 0f <of> <registers> <which>`, for a register `x` of the wide ones and `eax`; `below`: `x` is the second of the two in the code.
fn moves(code: &mut Vec<u8>, of: &[u8], x: u8, below: bool, which: u8) {
    code.push(0x66);
    if x >= 8 {
        code.push(if below { 0x41 } else { 0x44 });
    }
    code.push(0x0F);
    code.extend(of);
    code.extend([0xC0 | if below { x & 7 } else { (x & 7) << 3 }, which]);
}

/// What does the same, called in its place: word by word, and a byte at the end, by way of `eax`. (`from` may be `to`: a field is taken before it is put, and
/// of the one with more than one step the two are not the same.)
fn insert(of: Insert) -> Vec<u8> {
    let (bytes, at) = (of.bits / 8, of.at / 8);
    let mut code = vec![0x50]; // push rax
    let mut done = 0;
    while done < bytes {
        if bytes - done >= 2 && (at + done) % 2 == 0 {
            moves(&mut code, &[0xC5], of.from, true, done / 2); // pextrw eax, from, done / 2
            moves(&mut code, &[0xC4], of.to, false, (at + done) / 2); // pinsrw to, eax, ..
            done += 2;
        } else {
            moves(&mut code, &[0x3A, 0x14], of.from, false, done); // pextrb eax, from, done
            moves(&mut code, &[0x3A, 0x20], of.to, false, at + done); // pinsrb to, eax, ..
            done += 1;
        }
    }
    code.extend([0x58, 0xC3]); // pop rax; ret
    code
}

/// Whether this processor lacks the two kinds: the fields, and the standing at an address.
fn lacks() -> [bool; 2] {
    const MORE: u32 = 0x8000_0001;
    let has = if __cpuid(0x8000_0000).eax >= MORE { __cpuid(MORE).ecx } else { 0 };
    [has >> 6 & 1 == 0, has >> 29 & 1 == 0]
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    let [fields, standing] = lacks();
    if !(fields || standing) || !CONSOLE_ONLY.wanted() {
        return;
    }
    let mut left = 0;
    let mut placed = |done: Result<(), xiaohu_native_loader::DetourError>| {
        if let Err(e) = done {
            left += 1;
            CONSOLE_ONLY.is_not(&e.to_string());
        }
    };
    // SAFETY (all of it): by contract; the bytes are compared, nothing jumps into them, and what comes in their place does the same. One that is left out
    // stays the handler's.
    unsafe {
        for one in INSERTS.into_iter().filter(|_| fields) {
            placed(xiaohu_native_loader::call_stub(base + one.rva, &one.code(), &insert(one)));
        }
        if standing {
            for at in MONITORX.0 {
                placed(xiaohu_native_loader::patch(base + at, &MONITORX.1, &MONITORX.2));
            }
            let use_tpause = wait_tpause_enabled();
            for at in MWAITX.0 {
                if use_tpause {
                    match try_patch_mwaitx_tpause(base + at) {
                        Ok(true) => continue,
                        Ok(false) => {}
                        Err(e) => {
                            placed(Err(e));
                            continue;
                        }
                    }
                }
                placed(xiaohu_native_loader::patch(base + at, &MWAITX.1, &MWAITX.2));
            }
        }
    }
    if left == 0 {
        CONSOLE_ONLY.is_there("what this processor does not know of the console's is done without an exception");
    }
}

#[cfg(test)]
mod tests {
    use std::arch::asm;

    use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};

    use super::*;

    /// (From the image, by a disassembler.)
    #[test]
    fn the_instructions_are_those_of_the_program() {
        assert_eq!(INSERTS[0].code(), [0xF2, 0x44, 0x0F, 0x78, 0xCF, 0x08, 0x00]);
        assert_eq!(INSERTS[3].code(), [0xF2, 0x45, 0x0F, 0x78, 0xDC, 0x10, 0x10]);
        assert_eq!(INSERTS[4].code(), [0xF2, 0x0F, 0x78, 0xE3, 0x10, 0x10]);
        assert_eq!(INSERTS[11].code(), [0xF2, 0x0F, 0x78, 0xE5, 0x10, 0x30]);
        assert_eq!(INSERTS[18].code(), [0xF2, 0x0F, 0x78, 0xC9, 0x08, 0x18]);
        for one in INSERTS {
            assert!(one.bits % 8 == 0 && one.at % 8 == 0 && one.bits + one.at <= 64 && (one.bits <= 16 || one.from != one.to), "{one:?}");
            assert!((5..=19).contains(&one.code().len()) && insert(one).len() <= 48, "{one:?}");
        }
    }

    /// Runs the code for each with all sixteen registers filled: the field is in its place, and nothing else has changed.
    #[test]
    fn a_field_is_put_and_nothing_else_changes() {
        for (n, one) in INSERTS.into_iter().enumerate() {
            let code = insert(one);
            // SAFETY: a page of the test's own with whole instructions in it.
            let run = unsafe {
                let page = VirtualAlloc(None, 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
                assert!(!page.is_null());
                std::ptr::copy_nonoverlapping(code.as_ptr(), page.cast(), code.len());
                page as usize
            };
            let mut before = [0u128; 16];
            let mut word = 0x9E37_79B9_7F4A_7C15u64.wrapping_mul(n as u64 + 1);
            before.iter_mut().for_each(|x| {
                for _ in 0..2 {
                    word = word.rotate_left(23).wrapping_mul(0xBF58_476D_1CE4_E5B9) ^ 0x94D0_49BB_1331_11EB;
                    *x = *x << 64 | u128::from(word);
                }
            });
            let mut after = before;
            let (kept, flags_before, flags_after): (u64, u64, u64);
            // SAFETY: the code changes one of the registers that are named here, and the stack below, which nobody uses.
            unsafe {
                asm!(
                    "movdqu xmm0, [{x}]", "movdqu xmm1, [{x} + 16]", "movdqu xmm2, [{x} + 32]", "movdqu xmm3, [{x} + 48]",
                    "movdqu xmm4, [{x} + 64]", "movdqu xmm5, [{x} + 80]", "movdqu xmm6, [{x} + 96]", "movdqu xmm7, [{x} + 112]",
                    "movdqu xmm8, [{x} + 128]", "movdqu xmm9, [{x} + 144]", "movdqu xmm10, [{x} + 160]", "movdqu xmm11, [{x} + 176]",
                    "movdqu xmm12, [{x} + 192]", "movdqu xmm13, [{x} + 208]", "movdqu xmm14, [{x} + 224]", "movdqu xmm15, [{x} + 240]",
                    "cmp {run}, 1",
                    "pushfq",
                    "pop {f0}",
                    "call {run}",
                    "pushfq",
                    "pop {f1}",
                    "movdqu [{x}], xmm0", "movdqu [{x} + 16], xmm1", "movdqu [{x} + 32], xmm2", "movdqu [{x} + 48], xmm3",
                    "movdqu [{x} + 64], xmm4", "movdqu [{x} + 80], xmm5", "movdqu [{x} + 96], xmm6", "movdqu [{x} + 112], xmm7",
                    "movdqu [{x} + 128], xmm8", "movdqu [{x} + 144], xmm9", "movdqu [{x} + 160], xmm10", "movdqu [{x} + 176], xmm11",
                    "movdqu [{x} + 192], xmm12", "movdqu [{x} + 208], xmm13", "movdqu [{x} + 224], xmm14", "movdqu [{x} + 240], xmm15",
                    x = in(reg) after.as_mut_ptr(),
                    run = in(reg) run,
                    f0 = out(reg) flags_before,
                    f1 = out(reg) flags_after,
                    inout("rax") 0x1234_5678_9ABC_DEF0u64 => kept,
                    out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm3") _, out("xmm4") _, out("xmm5") _, out("xmm6") _, out("xmm7") _,
                    out("xmm8") _, out("xmm9") _, out("xmm10") _, out("xmm11") _, out("xmm12") _, out("xmm13") _, out("xmm14") _, out("xmm15") _,
                );
            }
            let mask = ((1u128 << one.bits) - 1) << one.at;
            let mut wanted = before;
            wanted[one.to as usize] = before[one.to as usize] & !mask | (before[one.from as usize] << one.at) & mask;
            assert_eq!(after, wanted, "{one:?}");
            assert_eq!((kept, flags_before), (0x1234_5678_9ABC_DEF0, flags_after), "{one:?}");
        }
    }

    #[test]
    fn tpause_stub_defaults_off_and_encodes_bounded_wait() {
        assert!(!parse_wait_tpause(None));
        assert!(!parse_wait_tpause(Some("0")));
        assert!(parse_wait_tpause(Some("1")));
        let timed = tpause_stub(2);
        let untimed = tpause_stub(0);
        assert!(timed.len() > untimed.len(), "timed stub checks EBX timer against TPAUSE_MOST");
        assert!(timed.windows(4).any(|w| w == [0x66, 0x0F, 0xAE, 0xF1]), "contains tpause ecx");
        assert_eq!(*timed.last().unwrap(), 0xC3, "ends with ret");
        if has_waitpkg() {
            // SAFETY: executable page owned by the test; stub waits <= 10 us and returns ecx=2, eax=0.
            unsafe {
                let page = VirtualAlloc(None, 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
                assert!(!page.is_null());
                std::ptr::copy_nonoverlapping(timed.as_ptr(), page.cast(), timed.len());
                let (out_eax, out_ecx, out_rdx): (u32, u32, u64);
                asm!(
                    "push rbx",
                    "mov ebx, 64",
                    "call {run}",
                    "pop rbx",
                    run = in(reg) page as usize,
                    inout("rdx") 0xCAFE_BABE_1234_5678u64 => out_rdx,
                    lateout("eax") out_eax,
                    lateout("ecx") out_ecx,
                );
                assert_eq!((out_eax, out_ecx, out_rdx), (0, 2, 0xCAFE_BABE_1234_5678));
            }
        }
    }
}
