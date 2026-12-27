//! Five places that go to something that is not there, or not any more.
//!
//! - `model`: the check "is this model loaded" (`+0x4E68560`) takes the handle that means no model, makes
//!   its number -1 and reads 16 GB behind its table (`+0x4E68581`). It answers "no" for it now, which
//!   its callers know from a model that has not come yet.
//! - `interior`: the search through the interiors (`+0x50E7310`) reads the bounds of one that is not made
//!   whole yet at address 0x70. It gets an empty box for it now, which it passes over by itself.
//! - `page`: what shows a page of the menus (`+0x2A2ECF0`) asks whether the page's last animation still
//!   plays, though the page may have come to another screen and the old one is gone with its
//!   animations. An animation of another screen is forgotten first now.
//! - `child`: a thing made of others passes its state on to each of them (`+0xDAB0C0`, `+0xDAB153`), also to
//!   one that is gone and whose memory was cleared. That one is passed over now.
//! - `settings`: when a setting of the picture changes, the title frees a program (`+0x328F9A1`) that a frame
//!   on its way still draws with, and makes another. The old one is kept now: some kilobytes a change.
//!
//! The findings are in `CREDITS.md`. Read again in the title here; the code is our own.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

use xiaohu_loader::DetourError;

use super::{Guard, Site};

pub(super) const MODEL: Guard = Guard {
    name: "model",
    ends: "a thing without a model can end the game",
    sites: &MODEL_SITES,
    place: place_model,
};
pub(super) const INTERIOR: Guard = Guard {
    name: "interior",
    ends: "an interior that is still being made can end the game",
    sites: &INTERIOR_SITES,
    place: place_interior,
};
pub(super) const PAGE: Guard = Guard {
    name: "page",
    ends: "a change of pages in the menus can end the game",
    sites: &PAGE_SITES,
    place: place_page,
};
pub(super) const CHILD: Guard = Guard {
    name: "child",
    ends: "a part of a thing that is gone can end the game",
    sites: &CHILD_SITES,
    place: place_child,
};

pub(super) const SETTINGS: Guard = Guard {
    name: "settings",
    ends: "a change of the picture's settings while playing can end the game",
    sites: &SETTINGS_SITES,
    place: place_settings,
};

/// The whole check. Its last two instructions are for the handle of no model: `mov eax, -1` and `jmp`
/// to the read.
const CHECK: usize = 0x4E6_8560;
const NO_MODEL: usize = 0x4E6_85C1;
const NO_MODEL_CODE: [u8; 7] = [0xB8, 0xFF, 0xFF, 0xFF, 0xFF, 0xEB, 0xAE];
/// `xor ebx, ebx` (the answer), `jmp` to the check's end, three bytes never reached.
const ANSWERS_NO: [u8; 7] = [0x31, 0xDB, 0xEB, 0xCE, 0xCC, 0xCC, 0xCC];
#[rustfmt::skip]
static MODEL_SITES: [Site; 1] = [Site { at: CHECK, code: &[
    0x56, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x89, 0xC8, 0x89, 0xCE, 0x25, 0xFF, 0xFF, 0xFF, 0x0F, 0x3D, 0xFF, 0xFF,
    0xFF, 0x0F, 0x74, 0x4B, 0x48, 0x8B, 0x0D, 0x1B, 0x40, 0xD6, 0x05, 0x89, 0xC0, 0xB3, 0x01, 0x66, 0x83, 0x3C,
    0x81, 0xFF, 0x75, 0x0B, 0x89, 0xF1, 0xE8, 0x41, 0x00, 0x00, 0x00, 0x84, 0xC0, 0x74, 0x09, 0x89, 0xD8, 0x48,
    0x83, 0xC4, 0x28, 0x5B, 0x5E, 0xC3, 0x0F, 0xB7, 0x15, 0x65, 0x4C, 0xD6, 0x05, 0x48, 0x8B, 0x0D, 0x56, 0x4C,
    0xD6, 0x05, 0x41, 0x89, 0xF0, 0xE8, 0x7E, 0x9E, 0xF3, 0xFF, 0x48, 0x8D, 0x0D, 0x67, 0x23, 0x7E, 0x02, 0x48,
    0x39, 0xC8, 0x0F, 0x94, 0xC3, 0xEB, 0xD2, 0xB8, 0xFF, 0xFF, 0xFF, 0xFF, 0xEB, 0xAE,
] }];

/// # Safety
/// [`Guard::place`].
unsafe fn place_model(base: usize) -> Result<(), DetourError> {
    // SAFETY: whole instructions for whole instructions, just compared; one branch comes there, to the first.
    unsafe { xiaohu_loader::patch(base.wrapping_add(NO_MODEL), &NO_MODEL_CODE, &ANSWERS_NO) }
}

/// `call` of [`BOUNDS`], whose answer is the address of two corners: the least and the greatest.
const ASKS_BOUNDS: usize = 0x50E_7329;
const ASKS_BOUNDS_CODE: [u8; 5] = [0xE8, 0xE2, 0x02, 0x00, 0x00];
const BOUNDS: usize = 0x50E_7610;
#[rustfmt::skip]
static INTERIOR_SITES: [Site; 2] = [
    // The interior's bounds are asked for and compared, and an empty box goes to the next.
    Site { at: 0x50E_7316, code: &[
        0x45, 0x8B, 0x6F, 0x08, 0x49, 0x8B, 0x1F, 0x45, 0x0F, 0xAF, 0xEC, 0x4A, 0x8B, 0x8C, 0x2B, 0x88, 0x01, 0x00, 0x00,
        0xE8, 0xE2, 0x02, 0x00, 0x00, 0xC5, 0xF8, 0x28, 0x08, 0xC5, 0xF8, 0x28, 0x50, 0x10, 0xC5, 0xF0, 0xC2, 0xC2, 0x02,
        0xC5, 0xF8, 0x50, 0xC0, 0xF6, 0xD0, 0xA8, 0x07, 0x0F, 0x85, 0x9C, 0x00, 0x00, 0x00,
    ] },
    Site { at: BOUNDS, code: &[0x48, 0x8D, 0x41, 0x70, 0xC3] }, // lea rax, [rcx+70h]; ret
];

/// In the place of [`BOUNDS`] at that call: the same for an interior with bounds, else the address of an
/// empty box behind the code (on 16 bytes, as the code itself stands on 16). `rax` alone is changed.
fn bounds() -> Vec<u8> {
    #[rustfmt::skip]
    let mut code = vec![
        0x48, 0x8D, 0x41, 0x70,                   // lea rax, [rcx+70h]
        0x48, 0x85, 0xC9,                         // test rcx, rcx
        0x75, 0x07,                               // jne to the end
        0x48, 0x8D, 0x05, 0x10, 0x00, 0x00, 0x00, // lea rax, [the box]
        0xC3,                                     // ret
    ];
    code.resize(32, 0xCC);
    for corner in [f32::MAX, f32::MIN] {
        code.extend([corner; 4].iter().flat_map(|c| c.to_le_bytes()));
    }
    code
}

/// # Safety
/// [`Guard::place`].
unsafe fn place_interior(base: usize) -> Result<(), DetourError> {
    // SAFETY: a whole call, just compared, whose callee `bounds` stands in for.
    unsafe {
        xiaohu_loader::call_stub_sized(base.wrapping_add(ASKS_BOUNDS), &ASKS_BOUNDS_CODE, &bounds(), false)
    }
}

/// `show(shows, what it starts, which)`, and its two calls: a page comes, a page goes.
const SHOW: usize = 0x2A2_ECF0;
const COMES: (usize, [u8; 5]) = (0x2A2_E99A, [0xE8, 0x51, 0x03, 0x00, 0x00]);
const GOES: (usize, [u8; 5]) = (0x2A2_EBEE, [0xE8, 0xFD, 0x00, 0x00, 0x00]);
/// The page a reference names, or 0; the animations of the screen a page is on. `show` asks both.
const PAGE_OF: usize = 0x2A2_C040;
const ANIMATIONS_OF: usize = 0x1A3_47F0;
#[rustfmt::skip]
static PAGE_SITES: [Site; 5] = [
    Site { at: SHOW, code: &[
        0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x38, 0x48, 0x89, 0xCB, 0x48, 0x89, 0xD1,
        0x44, 0x89, 0xC7, 0x48, 0x89, 0xD6, 0xE8, 0x42, 0x3F, 0xAD, 0xFE, 0x48, 0x8B, 0x8B, 0x08, 0x03, 0x00, 0x00,
        0xE8, 0x26, 0xD3, 0xFF, 0xFF, 0x48, 0x85, 0xC0, 0x0F, 0x84, 0x94, 0x00, 0x00, 0x00, 0x8B, 0x8B, 0xD8, 0x02, 0x00,
        0x00, 0x48, 0x8B, 0x93, 0xE0, 0x02, 0x00, 0x00,
    ] },
    Site { at: COMES.0, code: &COMES.1 },
    Site { at: GOES.0, code: &GOES.1 },
    Site { at: PAGE_OF, code: &[
        0x48, 0x85, 0xC9, 0x74, 0x09, 0x48, 0x8B, 0x49, 0x08, 0xE9, 0x12, 0x53, 0xB6, 0xFD, 0x31, 0xC0, 0xC3,
    ] },
    Site { at: ANIMATIONS_OF, code: &[
        0x48, 0x83, 0xEC, 0x28, 0xE8, 0x77, 0x77, 0xD3, 0xFE, 0x48, 0x89, 0xC1, 0x48, 0x83, 0xC4, 0x28, 0xE9, 0x6B, 0x8C,
        0x8D, 0x03,
    ] },
];
/// In what shows pages: the last animation's number (-1 or no address: none), the address of its
/// screen's animations, the reference to the page.
const NUMBER: usize = 0x2D8;
const ANIMATIONS: usize = 0x2E0;
const REFERENCE: usize = 0x308;

type Show = unsafe extern "system" fn(usize, usize, u32) -> usize;
type Ask = unsafe extern "system" fn(usize) -> usize;

static BASE: AtomicUsize = AtomicUsize::new(0);
static FORGOTTEN: AtomicU64 = AtomicU64::new(0);

/// Whether the animation kept belongs to another screen than the one the page is on.
fn of_another_screen(kept: usize, page: usize, animations_of: impl FnOnce(usize) -> usize) -> bool {
    kept != 0 && page != 0 && kept != animations_of(page)
}

/// # Safety
/// The title's own arguments, in the image at [`BASE`] whose sites were compared.
unsafe extern "system" fn show(shows: usize, starts: usize, which: u32) -> usize {
    let at = |rva: usize| BASE.load(Relaxed).wrapping_add(rva);
    // SAFETY: functions of the title, compared before the calls came here; `show` reads the same three
    // fields next, on this thread.
    unsafe {
        let page_of = std::mem::transmute::<usize, Ask>(at(PAGE_OF));
        let animations_of = std::mem::transmute::<usize, Ask>(at(ANIMATIONS_OF));
        let kept = (shows + ANIMATIONS) as *mut usize;
        let page = page_of(((shows + REFERENCE) as *const usize).read());
        if of_another_screen(kept.read(), page, |page| animations_of(page)) {
            ((shows + NUMBER) as *mut u32).write(u32::MAX);
            kept.write(0);
            let times = FORGOTTEN.fetch_add(1, Relaxed) + 1;
            if super::said(times) {
                tracing::info!(times, "title ends: page: a page came to another screen, its last animation is forgotten");
            }
        }
        std::mem::transmute::<usize, Show>(at(SHOW))(shows, starts, which)
    }
}

/// # Safety
/// [`Guard::place`].
unsafe fn place_page(base: usize) -> Result<(), DetourError> {
    BASE.store(base, Relaxed);
    for (at, code) in [&COMES, &GOES] {
        // SAFETY: direct calls of the title's function, just compared; ours has its signature and calls it. Each
        // is right without the other.
        unsafe { xiaohu_loader::call_site(base.wrapping_add(*at), code, show as *const () as usize) }?;
    }
    Ok(())
}

/// `mov rax, [r15]`, `call [rax+28h]`: the state for one child.
const TELLS: usize = 0xDA_B0EE;
const TELLS_CODE: [u8; 6] = [0x49, 0x8B, 0x07, 0xFF, 0x50, 0x28];
/// Behind what the title writes to that child: is there another?
const TOLD: usize = 0xDA_B11F;
/// `mov rax, [rdi]`, `mov rcx, rdi`, `call [rax+90h]`: what is this child?
const ASKS: usize = 0xDA_B15C;
const ASKS_CODE: [u8; 12] = [0x48, 0x8B, 0x07, 0x48, 0x89, 0xF9, 0xFF, 0x90, 0x90, 0x00, 0x00, 0x00];
const ASKED: usize = 0xDA_B196;
#[rustfmt::skip]
static CHILD_SITES: [Site; 2] = [
    Site { at: 0xDA_B0C0, code: &[
        0x48, 0x8B, 0x86, 0x70, 0x01, 0x00, 0x00, 0x0F, 0xB7, 0x56, 0x0A, 0x48, 0x89, 0xD9, 0x4C, 0x8B, 0x3C, 0xF8,
        0x48, 0xFF, 0xC7, 0x41, 0x89, 0xF8, 0xC5, 0xF8, 0x77, 0xE8, 0x80, 0xFF, 0xFF, 0xFF, 0x8B, 0x44, 0x24, 0x30,
        0x4C, 0x89, 0xF9, 0x4C, 0x89, 0xF2, 0x89, 0x44, 0x24, 0x2C, 0x49, 0x8B, 0x07, 0xFF, 0x50, 0x28,
        0x41, 0x8B, 0x44, 0x24, 0x40, 0x41, 0x89, 0x87, 0x48, 0x01, 0x00, 0x00, 0xC4, 0xC1, 0x7C, 0x10, 0x04, 0x24,
        0xC4, 0xC1, 0x7C, 0x10, 0x4C, 0x24, 0x20, 0xC4, 0xC1, 0x7C, 0x11, 0x8F, 0x28, 0x01, 0x00, 0x00,
        0xC4, 0xC1, 0x7C, 0x11, 0x87, 0x08, 0x01, 0x00, 0x00, 0x8B, 0x86, 0x6C, 0x01, 0x00, 0x00, 0x48, 0x39, 0xC7,
        0x72, 0x96,
    ] },
    Site { at: 0xDA_B153, code: &[
        0x4B, 0x8B, 0x3C, 0x3E, 0xBA, 0x90, 0x82, 0x45, 0x1D, 0x48, 0x8B, 0x07, 0x48, 0x89, 0xF9, 0xFF, 0x90, 0x90,
        0x00, 0x00, 0x00, 0x84, 0xC0, 0x75, 0x41,
    ] },
];

/// Called in the place of `load` and a call through what it loaded: the same where there is something to
/// call (the call goes on from here and comes back to the title), else on to `next`, with the way
/// back dropped from the stack.
fn call_or_go_on(load: &[u8], call: &[u8], next: usize) -> Vec<u8> {
    let mut code = load.to_vec();
    code.extend([0x48, 0x85, 0xC0]); // test rax, rax
    code.extend([0x74, call.len() as u8]); // je over the call
    code.extend(call);
    code.extend([0x48, 0x83, 0xC4, 0x08]); // add rsp, 8
    code.extend(super::jump_to(next));
    code
}

fn tells(base: usize) -> Vec<u8> {
    // jmp qword ptr [rax+28h]
    call_or_go_on(&TELLS_CODE[..3], &[0xFF, 0x60, 0x28], base.wrapping_add(TOLD))
}

fn asks(base: usize) -> Vec<u8> {
    // jmp qword ptr [rax+90h]
    call_or_go_on(&ASKS_CODE[..6], &[0xFF, 0xA0, 0x90, 0x00, 0x00, 0x00], base.wrapping_add(ASKED))
}

/// # Safety
/// [`Guard::place`].
unsafe fn place_child(base: usize) -> Result<(), DetourError> {
    // SAFETY: whole instructions, just compared, entered at the first; each piece is called with the stack as the
    // title's own call leaves it.
    unsafe {
        let at = |at: usize| base.wrapping_add(at);
        xiaohu_loader::call_stub_sized(at(TELLS), &TELLS_CODE, &tells(base), false)?;
        xiaohu_loader::call_stub_sized(at(ASKS), &ASKS_CODE, &asks(base), false)
    }
}

/// Where the title frees the program, between a look whether there is one and the store that forgets it:
/// its insides, then its 64 bytes.
const FREES: usize = 0x328_F9A1;
const FREES_CODE: [u8; 21] = [
    0x48, 0x89, 0xF1, 0xE8, 0x87, 0x06, 0xD2, 0x01, // mov rcx, rsi; call
    0xBA, 0x40, 0x00, 0x00, 0x00, 0x48, 0x89, 0xF1, 0xE8, 0x7A, 0xC7, 0xB0, 0x01, // mov edx, 64; mov rcx, rsi; call
];
/// `jmp` over both.
const KEEPS: [u8; 3] = [0xEB, 0x13, 0x90];
#[rustfmt::skip]
static SETTINGS_SITES: [Site; 3] = [
    Site { at: 0x328_F990, code: &[
        0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0x35, 0x84, 0xD0, 0x24, 0x05, 0x48, 0x85, 0xF6, 0x74, 0x20,
    ] },
    Site { at: FREES, code: &FREES_CODE },
    Site { at: 0x328_F9B6, code: &[0x48, 0xC7, 0x05, 0x5F, 0xD0, 0x24, 0x05, 0x00, 0x00, 0x00, 0x00] },
];

/// # Safety
/// [`Guard::place`].
unsafe fn place_settings(base: usize) -> Result<(), DetourError> {
    // SAFETY: a whole instruction, just compared; what is behind it is not reached any more.
    unsafe { xiaohu_loader::patch(base.wrapping_add(FREES), &FREES_CODE[..3], &KEEPS) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inside(sites: &'static [Site], at: usize, code: &[u8]) -> bool {
        sites.iter().any(|s| at >= s.at && s.code.get(at - s.at..).is_some_and(|rest| rest.starts_with(code)))
    }

    #[test]
    fn what_is_changed_is_what_was_compared() {
        assert!(inside(&MODEL_SITES, NO_MODEL, &NO_MODEL_CODE));
        assert!(inside(&INTERIOR_SITES, ASKS_BOUNDS, &ASKS_BOUNDS_CODE));
        assert!(inside(&CHILD_SITES, TELLS, &TELLS_CODE) && inside(&CHILD_SITES, ASKS, &ASKS_CODE));
        for (at, code) in [&COMES, &GOES] {
            assert_eq!(at + 5 + i32::from_le_bytes(code[1..].try_into().unwrap()) as usize, SHOW);
        }
        assert_eq!(ASKS_BOUNDS + 5 + ASKS_BOUNDS_CODE[1] as usize + (ASKS_BOUNDS_CODE[2] as usize) * 256, BOUNDS);
        assert_eq!(FREES + 2 + KEEPS[1] as usize, SETTINGS_SITES[2].at);
        // Both name the same place: the look whether there is a program, and the store that forgets it.
        let named = |site: &Site, end: usize, len: usize| {
            site.at + len + u32::from_le_bytes(site.code[end - 4..end].try_into().unwrap()) as usize
        };
        assert_eq!(named(&SETTINGS_SITES[0], 12, 12), named(&SETTINGS_SITES[2], 7, 11));
        // On the way past a child: the loop's own test, and the step to the next.
        assert!(inside(&CHILD_SITES, TOLD, &[0x8B, 0x86, 0x6C, 0x01, 0x00, 0x00, 0x48, 0x39, 0xC7, 0x72, 0x96]));
        assert_eq!(TOLD + 11 - 0x6A, CHILD_SITES[0].at);
    }

    #[test]
    fn an_animation_is_forgotten_for_another_screen_alone() {
        let of = |kept, page| of_another_screen(kept, page, |page| page + 1);
        assert!(!of(0, 5) && !of(6, 0) && !of(6, 5));
        assert!(of(7, 5));
    }

    #[cfg(windows)]
    mod run {
        use super::super::super::tests::Image;
        use super::*;

        #[test]
        fn the_titles_check_says_no_for_no_model() {
            // The table's address stands far off in the title: the read before it is left out here.
            let image = Image::of(&MODEL_SITES, &[]);
            // SAFETY: the site stands there, and nothing runs it yet.
            unsafe { place_model(image.base) }.expect("placed");
            // SAFETY: the title's own check. The handle of no model comes to no other memory now.
            let check: extern "system" fn(u32) -> u32 = unsafe { std::mem::transmute(image.at(CHECK)) };
            assert_eq!(check(0x0FFF_FFFF) as u8, 0);
            assert_eq!(check(u32::MAX) as u8, 0);
        }

        #[test]
        fn an_interior_without_bounds_is_an_empty_box() {
            // ask(the interior): its first corner's x less its second's.
            #[rustfmt::skip]
            let before = [0x48u8, 0x83, 0xEC, 0x28]; // sub rsp, 28h
            #[rustfmt::skip]
            let after = [
                0x0F, 0x28, 0x00,             // movaps xmm0, [rax]
                0xF3, 0x0F, 0x5C, 0x40, 0x10, // subss xmm0, [rax+10h]
                0x48, 0x83, 0xC4, 0x28, 0xC3, // add rsp, 28h; ret
            ];
            let more = [
                (ASKS_BOUNDS - 4, &before[..]),
                (ASKS_BOUNDS, &ASKS_BOUNDS_CODE[..]),
                (ASKS_BOUNDS + 5, &after[..]),
            ];
            let image = Image::of(&INTERIOR_SITES[1..], &more);
            // SAFETY: the call stands there, and nothing runs it yet.
            unsafe { place_interior(image.base) }.expect("placed");
            // SAFETY: the code just put together, for this signature.
            let ask: extern "system" fn(*const Interior) -> f32 =
                unsafe { std::mem::transmute(image.at(ASKS_BOUNDS - 4)) };
            #[repr(C, align(16))]
            struct Interior([f32; 40]);
            let mut interior = Interior([0.0; 40]);
            interior.0[0x70 / 4] = 2.0;
            interior.0[0x80 / 4] = 5.0;
            assert_eq!(ask(&interior), -3.0);
            // The least corner lies above the greatest: empty in every direction.
            assert!(ask(std::ptr::null()) > 0.0);
            let code = bounds();
            let number = |at: usize| f32::from_le_bytes(code[at..at + 4].try_into().unwrap());
            assert!((0..4).all(|n| number(32 + n * 4) > number(48 + n * 4)) && code.len() == 64);
        }

        #[repr(C, align(32))]
        struct Child {
            methods: *const [usize; 32],
            rest: [u8; 0x178],
        }
        extern "system" fn told(child: *mut Child, _with: *const u32) {
            // SAFETY: the test's own child.
            unsafe { (*child).rest[0] += 1 };
        }
        extern "system" fn asked(child: *mut Child, _what: u32) -> u8 {
            // SAFETY: the test's own child.
            unsafe { (*child).rest[1] += 1 };
            0
        }

        /// The title's own loop over the children, with one that is gone among them.
        #[test]
        fn a_child_that_is_gone_is_passed_over() {
            if !std::arch::is_x86_feature_detected!("avx") {
                return;
            }
            // tell(the thing): as the title comes to its loop.
            #[rustfmt::skip]
            let before = [
                &[0x41u8, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x38][..],
                &[0x48, 0x89, 0xCE],                               // mov rsi, rcx
                &[0x4C, 0x8D, 0xA6, 0x08, 0x01, 0x00, 0x00],       // lea r12, [rsi+108h]
                &[0x31, 0xFF],                                     // xor edi, edi
                &[0x48, 0x8D, 0x5C, 0x24, 0x30],                   // lea rbx, [rsp+30h]
                &[0x4C, 0x8D, 0x74, 0x24, 0x2C],                   // lea r14, [rsp+2Ch]
                &[0x0F, 0x1F, 0x44, 0x00, 0x00],                   // nop
            ].concat();
            // Then as it comes to the second.
            #[rustfmt::skip]
            let between = [
                &[0x8Bu8, 0x9E, 0x6C, 0x01, 0x00, 0x00][..],       // mov ebx, [rsi+16Ch]
                &[0x4C, 0x8B, 0xB6, 0x70, 0x01, 0x00, 0x00],       // mov r14, [rsi+170h]
                &[0x48, 0xC1, 0xE3, 0x03, 0x45, 0x31, 0xFF],       // shl rbx, 3; xor r15d, r15d
                &[0xEB, 0x13],                                     // jmp to the loop
            ].concat();
            assert_eq!(0xDA_B12A + between.len() + 0x13, 0xDA_B153);
            #[rustfmt::skip]
            let rest = [
                (0xDA_B060, &[0xC7u8, 0x01, 0, 0, 0, 0, 0xC3][..]), // the number for a child: mov dword ptr [rcx], 0; ret
                (0xDA_B0C0 - before.len(), &before[..]),
                (0xDA_B12A, &between[..]),
                (0xDA_B16C, &[0xEB, 0x28][..]),                    // jmp to the step
                (ASKED, &[0x49, 0x83, 0xC7, 0x08, 0x4C, 0x39, 0xFB, 0x75, 0xB4][..]),
                (0xDA_B19F, &[0x48, 0x83, 0xC4, 0x38, 0x5B, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5E, 0x41, 0x5F, 0xC3][..]),
            ];
            let image = Image::of(&CHILD_SITES, &rest);
            // SAFETY: the sites stand there, and nothing runs them yet.
            unsafe { place_child(image.base) }.expect("placed");
            // SAFETY: the code just put together, for this signature.
            let tell: extern "system" fn(*mut u8) = unsafe { std::mem::transmute(image.at(0xDA_B0C0 - before.len())) };

            let mut methods = [0usize; 32];
            methods[0x28 / 8] = told as *const () as usize;
            methods[0x90 / 8] = asked as *const () as usize;
            let mut children: [Child; 4] =
                std::array::from_fn(|n| Child { methods: if n == 2 { std::ptr::null() } else { &methods }, rest: [0; 0x178] });
            let mut of: Vec<*mut Child> = children.iter_mut().map(|c| &raw mut *c).collect();
            #[repr(C, align(32))]
            struct Thing([u8; 0x200]);
            let mut thing = Thing([7; 0x200]);
            thing.0[0x16C..0x170].copy_from_slice(&4u32.to_le_bytes());
            thing.0[0x170..0x178].copy_from_slice(&(of.as_mut_ptr() as usize).to_le_bytes());
            tell(thing.0.as_mut_ptr());
            for (n, child) in children.iter().enumerate() {
                let there = u8::from(n != 2);
                assert_eq!((child.rest[0], child.rest[1]), (there, there), "child {n}");
                // What the title writes to a child, and nothing to the one that is gone.
                assert_eq!(child.rest[0x108 - 8], 7 * there, "child {n}");
            }
        }
    }
}
