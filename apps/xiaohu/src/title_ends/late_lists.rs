//! Three places where the title goes on with what is over, or gives up what is not.
//!
//! - `requests`: the title goes through the open requests of its things (`+0x1EC84F0`). It has seen that
//!   one still holds something, tells whoever listens and waits for a lock; meanwhile the request can be
//!   emptied, and what it held is read at 0x28 all the same (`+0x1EC8C3D`). An empty one is passed over
//!   now, as one is that is not due.
//! - `uploads`: a job goes round the queues that still have work (`+0x53FEA70`, 64 at the most) and takes out
//!   those that are through. Whether to go on it asks of a count all threads share. When another thread
//!   gives a queue work just as the last one goes out, the job goes on with an empty list, takes one more
//!   out and moves memory past the end of its stack (`+0x53FEB76`). It ends with its own list now.
//! - `saves`: the title waits 100 of its frames for the memory a save needs (`+0x1420E90`) and then says that
//!   it could not save: 3.3 seconds on the console, less than one at 120 frames a second. Now it waits
//!   four times as many. Every wait of this kind with an end is one of a save's.
//!
//! The findings are in `CREDITS.md`. Read again in the title here; the code is our own.

use xiaohu_loader::DetourError;

use super::{Guard, Site};

pub(super) const REQUESTS: Guard = Guard {
    name: "requests",
    ends: "a request emptied while the game works on it can end the game",
    sites: &REQUESTS_SITES,
    place: place_requests,
};
pub(super) const UPLOADS: Guard = Guard {
    name: "uploads",
    ends: "a list of loading work can go on behind its end, most of all after a jump to another place",
    sites: &UPLOADS_SITES,
    place: place_uploads,
};
pub(super) const SAVES: Guard = Guard {
    name: "saves",
    ends: "with many frames a second a save can be given up too early",
    sites: &SAVES_SITES,
    place: place_saves,
};

/// `cmp byte ptr [rax+28h], 0`, `js` to the next request; rax is what the request holds.
const HOLDS: usize = 0x1EC_8C3D;
const HOLDS_CODE: [u8; 10] = [0x80, 0x78, 0x28, 0x00, 0x0F, 0x88, 0x0C, 0x01, 0x00, 0x00];
const NEXT_REQUEST: usize = 0x1EC_8D53;
#[rustfmt::skip]
static REQUESTS_SITES: [Site; 3] = [
    Site { at: 0x1EC_8C2F, code: &[
        0x48, 0x8B, 0x47, 0x10,                                     // mov rax, [rdi+10h]
        0x49, 0xBC, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, // mov r12, FFFFFFFF00000000h
    ] },
    Site { at: HOLDS, code: &HOLDS_CODE },
    // mov eax, [how many]; inc r13d; cmp r13d, eax; jb
    Site { at: NEXT_REQUEST, code: &[0x8B, 0x05, 0x67, 0xA0, 0x74, 0x05, 0x41, 0xFF, 0xC5, 0x41, 0x39, 0xC5, 0x0F, 0x82] },
];

/// Called there: back to the title for a request it goes on with, else to the next one, with the way
/// back dropped from the stack.
fn holds(base: usize) -> Vec<u8> {
    let mut code = vec![
        0x48, 0x85, 0xC0, // test rax, rax
        0x74, 0x07, // je to the next
        0x80, 0x78, 0x28, 0x00, // cmp byte ptr [rax+28h], 0
        0x78, 0x01, // js to the next
        0xC3, // ret
        0x48, 0x83, 0xC4, 0x08, // add rsp, 8
    ];
    code.extend(super::jump_to(base.wrapping_add(NEXT_REQUEST)));
    code
}

/// # Safety
/// [`Guard::place`].
unsafe fn place_requests(base: usize) -> Result<(), DetourError> {
    // SAFETY: whole instructions, just compared; no branch of the function goes between them.
    unsafe { xiaohu_loader::call_stub_sized(base.wrapping_add(HOLDS), &HOLDS_CODE, &holds(base), false) }
}

/// A queue is out: the list gets shorter by one, and on. The job's end is right behind it.
const SHORTER: usize = 0x53F_EB7B;
const SHORTER_CODE: [u8; 10] = [
    0x8B, 0x46, 0x04, // mov eax, [rsi+4]
    0xFF, 0xC8, // dec eax
    0x89, 0x46, 0x04, // mov [rsi+4], eax
    0xEB, 0xAF, // jmp on
];
const SHORTER_OR_OVER: [u8; 10] = [
    0xFF, 0x4E, 0x04, // dec dword ptr [rsi+4]
    0x8B, 0x46, 0x04, // mov eax, [rsi+4]
    0x75, 0xB1, // jne on
    0x66, 0x90,
];
#[rustfmt::skip]
static UPLOADS_SITES: [Site; 3] = [
    // mov eax, eax; mov cl, [the count all share]; lea rax, [r15+rax*8]
    Site { at: 0x53F_EB34, code: &[0x89, 0xC0, 0x8A, 0x0D, 0xFC, 0xBD, 0x23, 0x02, 0x49, 0x8D, 0x04, 0xC7] },
    Site { at: SHORTER, code: &SHORTER_CODE },
    // add rsp, 30h; pop rbx; pop rbp
    Site { at: 0x53F_EB85, code: &[0x48, 0x83, 0xC4, 0x30, 0x5B, 0x5D] },
];

/// # Safety
/// [`Guard::place`].
unsafe fn place_uploads(base: usize) -> Result<(), DetourError> {
    // SAFETY: whole instructions for whole instructions, just compared, entered at the first alone.
    unsafe { xiaohu_loader::patch(base.wrapping_add(SHORTER), &SHORTER_CODE, &SHORTER_OR_OVER) }
}

/// `mov ebp, [rsp+80h]`: the frames to wait, 0 for no end.
const FRAMES: usize = 0x142_0E9C;
const FRAMES_CODE: [u8; 7] = [0x8B, 0xAC, 0x24, 0x80, 0x00, 0x00, 0x00];
/// The same (behind the way back), four times: `mov ebp, [rsp+88h]`, `shl ebp, 2`, `ret`.
const FOUR_TIMES: [u8; 11] = [0x8B, 0xAC, 0x24, 0x88, 0x00, 0x00, 0x00, 0xC1, 0xE5, 0x02, 0xC3];
#[rustfmt::skip]
static SAVES_SITES: [Site; 2] = [
    Site { at: FRAMES, code: &FRAMES_CODE },
    // add eax, ebp; test ebp, ebp; cmove eax, ebp; mov [rsi+4], eax
    Site { at: 0x142_0EF1, code: &[0x01, 0xE8, 0x85, 0xED, 0x0F, 0x44, 0xC5, 0x89, 0x46, 0x04] },
];

/// # Safety
/// [`Guard::place`].
unsafe fn place_saves(base: usize) -> Result<(), DetourError> {
    // SAFETY: a whole instruction, just compared; the stub reads the same argument past its way back.
    unsafe { xiaohu_loader::call_stub_sized(base.wrapping_add(FRAMES), &FRAMES_CODE, &FOUR_TIMES, false) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_jumps_end_where_the_titles_do() {
        let next = HOLDS + HOLDS_CODE.len() + i32::from_le_bytes(HOLDS_CODE[6..].try_into().unwrap()) as usize;
        assert_eq!(next, NEXT_REQUEST);
        let on = |code: &[u8; 10], at: usize| (SHORTER + at + 2).wrapping_add_signed(code[at + 1] as i8 as isize);
        assert_eq!((on(&SHORTER_CODE, 8), on(&SHORTER_OR_OVER, 6)), (0x53F_EB34, 0x53F_EB34));
        assert_eq!(UPLOADS_SITES[2].at, SHORTER + SHORTER_CODE.len());
        // Of the stub: both ways out go to the end that drops the way back.
        let code = holds(0);
        assert_eq!((5 + usize::from(code[4]), 11 + usize::from(code[10])), (12, 12));
        assert_eq!(code[12..16], [0x48, 0x83, 0xC4, 0x08]);
    }

    #[cfg(windows)]
    mod run {
        use super::super::super::tests::Image;
        use super::*;

        #[test]
        fn an_emptied_request_is_passed_over_and_the_others_go_as_before() {
            // The title's place stands between a head and two ends of the test's own.
            let image = Image::of(&REQUESTS_SITES[1..2], &[
                // mov rax, rcx: the test's argument is what the request holds
                (HOLDS - 3, &[0x48, 0x89, 0xC8]),
                (HOLDS + 10, &[0x31, 0xC0, 0xC3]), // xor eax, eax; ret
                (NEXT_REQUEST, &[0xB8, 1, 0, 0, 0, 0xC3]), // mov eax, 1; ret
            ]);
            // SAFETY: the code above, which takes one argument and keeps every register it has to.
            let passed = |held: usize| unsafe {
                std::mem::transmute::<usize, extern "system" fn(usize) -> u32>(image.at(HOLDS - 3))(held) == 1
            };
            let mut held = [0u8; 0x40];
            let states = [(0u8, false), (1, false), (0x7F, false), (0x80, true), (0xFF, true)];
            for guarded in [false, true] {
                if guarded {
                    // SAFETY: the site stands there, and nothing runs it now.
                    unsafe { place_requests(image.base) }.expect("placed");
                }
                for (state, want) in states {
                    held[0x28] = state;
                    assert_eq!(passed(held.as_ptr() as usize), want, "{state:#x}");
                }
            }
            assert!(passed(0));
        }

        #[test]
        fn a_list_of_loading_work_ends_with_its_last() {
            let image = Image::of(&UPLOADS_SITES[1..2], &[
                (SHORTER - 4, &[0x56, 0x48, 0x89, 0xCE]), // push rsi; mov rsi, rcx
                // On: bts eax, 31; pop rsi; ret
                (0x53F_EB34, &[0x0F, 0xBA, 0xE8, 0x1F, 0x5E, 0xC3]),
                (SHORTER + 10, &[0x5E, 0xC3]), // the end: pop rsi; ret
            ]);
            let run = |count: u32| {
                let mut list = [64u32, count];
                // SAFETY: the code above, given a list of the test's own.
                let said = unsafe {
                    std::mem::transmute::<usize, extern "system" fn(*mut [u32; 2]) -> u32>(image.at(SHORTER - 4))(&mut list)
                };
                (said >> 31 == 1, said & 0xFFFF, list[1])
            };
            assert_eq!(run(1), (true, 0, 0), "the mistake");
            // SAFETY: the site stands there, and nothing runs it now.
            unsafe { place_uploads(image.base) }.expect("placed");
            assert_eq!(run(1), (false, 0, 0));
            for count in [2, 3, 64] {
                assert_eq!(run(count), (true, count - 1, count - 1));
            }
        }

        #[test]
        fn a_save_waits_four_times_as_many_frames_and_no_end_stays_none() {
            // sub rsp, 58h; push rbp ... : the fifth argument stands at rsp+28h of the caller's call.
            let image = Image::of(&SAVES_SITES[..1], &[
                (FRAMES - 5, &[0x55, 0x48, 0x83, 0xEC, 0x50]), // push rbp; sub rsp, 50h: 28h + 58h = 80h
                (FRAMES + 7, &[0x89, 0xE8, 0x48, 0x83, 0xC4, 0x50, 0x5D, 0xC3]), // mov eax, ebp; add rsp, 50h; pop rbp; ret
            ]);
            // SAFETY: the code above.
            let frames = |n: u32| unsafe {
                std::mem::transmute::<usize, extern "system" fn(u64, u64, u64, u64, u32) -> u32>(image.at(FRAMES - 5))(1, 2, 3, 4, n)
            };
            assert_eq!([0, 100].map(frames), [0, 100]);
            // SAFETY: the site stands there, and nothing runs it now.
            unsafe { place_saves(image.base) }.expect("placed");
            assert_eq!([0, 100].map(frames), [0, 400]);
        }
    }
}
