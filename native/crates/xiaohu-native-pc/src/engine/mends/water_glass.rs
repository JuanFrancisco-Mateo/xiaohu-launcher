//! A window seen from under water shows what is behind it: on with `XIAOHU_NATIVE_WATER_GLASS=1`; off by itself until somebody
//! has seen it here. (Classic has the same, asked for as `glass`.)
//!
//! The title draws glass over a copy of the scene behind it. Two passes of plain glass, 0x0B and 0x2B, get
//! black in that copy's place (`+0x205046`). With the camera under water the glass is drawn once more behind the
//! water, by a caller that says so in the fourth argument, and then black is what one sees. In the eight bytes
//! of the test for the two passes there is room for one that asks for the fourth argument too.

use xiaohu_native_loader::DetourError;

use super::{Mend, Site};

pub(super) const MEND: Mend = Mend {
    switch: "XIAOHU_NATIVE_WATER_GLASS",
    by_itself: false,
    does: "glass seen from under water has the scene behind it",
    sites: &SITES,
    place,
};

const TEST: usize = 0x20_5046;
/// `mov eax, esi`; `or eax, 20h`; `cmp eax, 2Bh`: equal for 0x0B and 0x2B.
const TEST_CODE: [u8; 8] = [0x89, 0xF0, 0x83, 0xC8, 0x20, 0x83, 0xF8, 0x2B];
/// `lea eax, [rsi - 0Bh]`; `and al, 0DFh`; `or al, dil`: nought for those two when `dil` is nought.
const TEST_OURS: [u8; 8] = [0x8D, 0x46, 0xF5, 0x24, 0xDF, 0x40, 0x08, 0xF8];

static SITES: [Site; 4] = [
    (0x20_4CC0, &[0x89, 0xD6]),                                                       // mov esi, edx: the pass
    (0x20_4CD8, &[0x44, 0x89, 0xCF]),                                                 // mov edi, r9d: behind water
    (TEST, &TEST_CODE),
    (0x20_504E, &[0x0F, 0x84, 0xEA, 0x02, 0x00, 0x00, 0x89, 0xE9, 0x89, 0xFA, 0x41]), // je black; mov ecx, ebp; ..
];

/// # Safety
/// [`Mend::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    // SAFETY: whole instructions for whole instructions, just compared; nothing jumps in between, and neither
    // way behind the jump reads `eax`.
    unsafe { xiaohu_native_loader::patch(base + TEST, &TEST_CODE, &TEST_OURS) }
}

#[cfg(all(test, windows, target_arch = "x86_64"))]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree,
    };

    /// Whether `test`, run by the processor, goes to black for `pass`.
    fn black(test: &[u8; 8], pass: u32, behind_water: bool) -> bool {
        // push rsi; push rdi; mov esi, ecx; mov edi, edx; (the test); sete al; movzx eax, al; pop rdi; pop rsi; ret
        let mut code = vec![0x56, 0x57, 0x89, 0xCE, 0x89, 0xD7];
        code.extend(test);
        code.extend([0x0F, 0x94, 0xC0, 0x0F, 0xB6, 0xC0, 0x5F, 0x5E, 0xC3]);
        // SAFETY: a page of this test's own with whole instructions in it.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            assert!(!page.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), page.cast::<u8>(), code.len());
            let run: extern "system" fn(u32, u32) -> u32 = std::mem::transmute(page);
            // (Only the lowest byte of the argument is the caller's.)
            let answer = run(pass, 0xA5A5_A500 | u32::from(behind_water));
            VirtualFree(page, 0, MEM_RELEASE);
            answer != 0
        }
    }

    #[test]
    fn only_glass_behind_the_water_is_another() {
        for pass in 0..=0xFF {
            let glass = pass == 0x0B || pass == 0x2B;
            for water in [false, true] {
                assert_eq!(black(&TEST_CODE, pass, water), glass, "the title's, {pass:#x}");
                assert_eq!(black(&TEST_OURS, pass, water), glass && !water, "ours, {pass:#x} {water}");
            }
        }
    }
}
