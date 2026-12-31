//! While no effect has pieces of its own in the picture, the card does not look for any (`XIAOHU_NATIVE_PC_EMPTY_EFFECTS=1`; off until it is measured).
//!
//! Effects made of solid pieces (what flies off a wall or a car, `vfxvbuffer` in the title) are not drawn like other things. In every frame one pass ([`PASS`])
//! empties a target of the picture's size and draws into it which piece is seen where; right behind it a second one ([`READER`]) goes through that target, sorts
//! the picture into tiles and shades those that have a piece. While there is none, both are done over nothing. Here
//!
//! * the target is not emptied again while it still is empty and no such effect is there;
//! * the second pass is left out while the target is empty.
//!
//! **What says that it is empty.** Only the pass draws into the target, and only what is in a set the title keeps. The title counts what is drawn in two numbers
//! of its own ([`DRAWN`]), which it puts back to nought when the pass begins. The set's own number ([`ENTRIES`]) goes up with each that is
//! put in, and back to nought when the title empties the whole set (`+0x55BE0B0`). The title makes its pipelines for fire (`firevbuffer`) for this target too,
//! and a pass of its own reads the target for them ([`FIRES`]): so a fire counts here as an effect in the set does. Behind a pass that began with neither and
//! drew nothing the target is as it was. And beyond that:
//!
//! * a frame with an effect or a fire empties the target, whatever we know of it;
//! * so does every [`AGAIN`]th in any case: a target that the card has lost meanwhile, or whose list never ran, is right again after a second;
//! * a target that is made anew is not known.
//!
//! The pass itself runs as before: that it binds the target without emptying it is what the title does itself when it runs twice in a frame. What the second
//! pass writes besides the shaded tiles are three lists that nobody else reads.
//!
//! Taken over from another project and changed; whose it is stands in `native/NOTICE.md`.
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*};

use super::hot_loops::same;
use super::parts::EMPTY_EFFECTS;

/// The function of the pass, and that of what reads its target; both have one caller, which calls them one behind the other.
#[cfg(test)]
const PASS: usize = 0x335_5630;
const READER: usize = 0x150_ED50;
/// Puts the two numbers of [`DRAWN`] back to nought, first of all in the pass.
const BEGIN: usize = 0x201_57A0;
/// `(list, how many targets, targets, depth, empty them, empty the depth, depth is only read)`: binds targets.
const BIND: usize = 0xCF_03F0;
/// Called first where the target is made.
const MAKE: usize = 0x7B_4DC0;

/// How many effects the set has.
const ENTRIES: usize = 0x918_8BCC;
/// What was drawn since the pass began: into the target itself, and elsewhere.
const DRAWN: [usize; 2] = [0x918_8BDC, 0x918_8BE0];
/// How many fires there are.
const FIRES: usize = 0xAB4_E914;
/// Where a target keeps its texture.
const TEXTURE: usize = 0x8;

/// The four calls, and what stands in front of or behind two of them, by which the arguments go.
const BEGIN_CALL: (usize, [u8; 5]) = (0x335_5677, [0xE8, 0x24, 0x01, 0xCC, 0xFE]);
const BIND_CALL: (usize, [u8; 5]) = (0xCF_0350, [0xE8, 0x9B, 0x00, 0x00, 0x00]);
const MAKE_CALL: (usize, [u8; 5]) = (0x577_A4DC, [0xE8, 0xDF, 0xA8, 0x03, 0xFB]);
const READ_CALL: (usize, [u8; 5]) = (0x329_6527, [0xE8, 0x24, 0x88, 0x27, 0xFE]);

/// The engine's code all of this was read in.
const READ_IN: [(usize, &[u8]); 9] = [
    // mov [r8], rdi (the target); mov byte ptr [rsp+28h], 0; mov rcx, [rax+12A8h]; mov al, 1; mov [rsp+30h], al; mov [rsp+20h], al (empty it).
    (
        0xCF_0337,
        &[
            0x49, 0x89, 0x38, 0xC6, 0x44, 0x24, 0x28, 0x00, 0x48, 0x8B, 0x88, 0xA8, 0x12, 0x00, 0x00, 0xB0, 0x01, 0x88, 0x44, 0x24, 0x30, 0x88, 0x44, 0x24, 0x20,
        ],
    ),
    // call PASS, right in front of the call of READER.
    (0x329_6522, &[0xE8, 0x09, 0xF1, 0x0B, 0x00]),
    // jmp to the reader itself.
    (READER, &[0xE9, 0x0B, 0x00, 0x00, 0x00]),
    // inc dword ptr [ENTRIES].
    (0x44_5AA0, &[0xFF, 0x05, 0x26, 0x31, 0xD4, 0x08]),
    // mov r14d, [DRAWN[0]]; lea eax, [r14+1]; mov [DRAWN[0]], eax; and the same for the other.
    (0x4F8_0411, &[0x44, 0x8B, 0x35, 0xC4, 0x87, 0x20, 0x04, 0x41, 0x8D, 0x46, 0x01, 0x89, 0x05, 0xBA, 0x87, 0x20, 0x04]),
    (0x4F8_0520, &[0x44, 0x8B, 0x35, 0xB9, 0x86, 0x20, 0x04, 0x41, 0x8D, 0x46, 0x01, 0x89, 0x05, 0xAF, 0x86, 0x20, 0x04]),
    // mov qword ptr [DRAWN], 0.
    (0x201_57DD, &[0x48, 0xC7, 0x05, 0xF4, 0x33, 0x17, 0x07, 0x00, 0x00, 0x00, 0x00]),
    // cmp dword ptr [FIRES], 0; je (the pass that reads the target for fire).
    (0x3A2_25C4, &[0x83, 0x3D, 0x49, 0xC3, 0x12, 0x07, 0x00, 0x74, 0x3C]),
    // mov r9, [the target].
    (0x3A2_25D4, &[0x4C, 0x8B, 0x0D, 0xAD, 0x65, 0x76, 0x05]),
];
const BIND_LEN: usize = 0x9E;
const BIND_SUM: &str = "045d290f4285b753834eaa6b5338ac8f2a3fa5639212f74f0f182294d1446229";

/// So often the target is emptied in any case: every so many passes.
const AGAIN: u32 = 64;

/// What is known of the target. The thread that records the pass writes it, and whoever makes the target anew, while no pass is recorded.
#[derive(Debug, Default)]
struct Known {
    /// The texture that was emptied and has had nothing drawn into it since; nought: none.
    empty: AtomicUsize,
    /// How many effects and fires there were when the pass under way began.
    effects: AtomicU32,
    /// Passes since it was last emptied.
    since: AtomicU32,
}

impl Known {
    const fn new() -> Known {
        Known { empty: AtomicUsize::new(0), effects: AtomicU32::new(0), since: AtomicU32::new(0) }
    }

    /// A pass begins with so many `effects`; `drawn`: something was drawn since the one before began.
    fn begins(&self, drawn: bool, effects: u32) {
        if drawn || self.effects.swap(effects, Relaxed) != 0 {
            self.empty.store(0, Relaxed);
        }
        self.effects.store(effects, Relaxed);
    }

    /// The pass is about to empty `texture`: whether that can be left out. It is empty behind this either way.
    fn is_empty(&self, texture: usize, may: bool) -> bool {
        let known = self.empty.swap(texture, Relaxed) == texture && texture != 0;
        let since = self.since.load(Relaxed);
        let leave = may && known && self.effects.load(Relaxed) == 0 && since + 1 < AGAIN;
        self.since.store(if leave { since + 1 } else { 0 }, Relaxed);
        leave
    }

    /// The pass is over, and now there are so many `effects`: whether there is nothing in the target. If not, it is not known to be empty any more.
    fn stays_empty(&self, drawn: bool, effects: u32) -> bool {
        let empty = !drawn && effects == 0 && self.effects.load(Relaxed) == 0 && self.empty.load(Relaxed) != 0;
        if !empty {
            self.forget();
        }
        empty
    }

    fn forget(&self) {
        self.empty.store(0, Relaxed);
    }
}

static KNOWN: Known = Known::new();
static BASE: AtomicUsize = AtomicUsize::new(0);
/// Since the last line: passes, those with an empty set, targets not emptied, readers left out.
static COUNTED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn count(n: usize) {
    COUNTED[n].fetch_add(1, Relaxed);
}

fn number(at: usize) -> u32 {
    // SAFETY: an aligned number of the title's own data, which its code reads on this thread in the pass we stand in.
    unsafe { (*((BASE.load(Relaxed) + at) as *const AtomicU32)).load(Relaxed) }
}

/// Effects in the set, and fires.
fn effects() -> u32 {
    number(ENTRIES).saturating_add(number(FIRES))
}

fn drawn() -> bool {
    DRAWN.iter().any(|&at| number(at) != 0)
}

type Any = unsafe extern "system" fn(usize, usize, usize, usize) -> usize;
type Bind = unsafe extern "system" fn(usize, u32, *const usize, usize, u8, u8, u8) -> usize;

/// The function of the title's at `at`, with up to four numbers.
///
/// # Safety
/// One of the functions above, with the arguments the title gave.
unsafe fn title(at: usize, a: [usize; 4]) -> usize {
    // SAFETY: by contract.
    unsafe { std::mem::transmute::<usize, Any>(BASE.load(Relaxed) + at)(a[0], a[1], a[2], a[3]) }
}

unsafe extern "system" fn begins(a: usize, b: usize, c: usize, d: usize) -> usize {
    let effects = effects();
    KNOWN.begins(drawn(), effects);
    count(0);
    if effects == 0 {
        count(1);
    }
    // SAFETY: the function this call was for.
    unsafe { title(BEGIN, [a, b, c, d]) }
}

unsafe extern "system" fn binds(list: usize, count_of: u32, targets: *const usize, depth: usize, empty: u8, empty_depth: u8, only_read: u8) -> usize {
    // SAFETY: the title's own list of one target (nought: it has none), which is alive while it is bound.
    let texture = unsafe {
        match if count_of == 0 { 0 } else { targets.read() } {
            0 => 0,
            target => ((target + TEXTURE) as *const usize).read(),
        }
    };
    let leave = KNOWN.is_empty(texture, EMPTY_EFFECTS.works());
    if leave {
        count(2);
    }
    // SAFETY: the function this call was for; with "do not empty them" it does what the title asks for when the pass runs twice in a frame.
    unsafe { std::mem::transmute::<usize, Bind>(BASE.load(Relaxed) + BIND)(list, count_of, targets, depth, if leave { 0 } else { empty }, empty_depth, only_read) }
}

unsafe extern "system" fn made(a: usize, b: usize, c: usize, d: usize) -> usize {
    KNOWN.forget();
    // SAFETY: the function this call was for.
    unsafe { title(MAKE, [a, b, c, d]) }
}

unsafe extern "system" fn reads(a: usize, b: usize, c: usize, d: usize) -> usize {
    if KNOWN.stays_empty(drawn(), effects()) && EMPTY_EFFECTS.works() {
        count(3);
        return 0;
    }
    // SAFETY: the function this call was for.
    unsafe { title(READER, [a, b, c, d]) }
}

/// For the log: how many frames had none, and what was left out of them.
pub(crate) fn line() -> Option<String> {
    let [passes, none, kept, left_out] = [0, 1, 2, 3].map(|n: usize| COUNTED[n].swap(0, Relaxed));
    (passes > 0).then(|| {
        format!("the pieces of effects: {passes} frames, {none} of them without an effect or a fire; the target was not emptied again in {kept}, and nobody looked for them in {left_out}")
    })
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    if !EMPTY_EFFECTS.wanted() {
        return;
    }
    // SAFETY: code of the program mapped at `base`, by contract.
    let is = |at: usize, code: &[u8]| unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) } == code;
    // The one that forgets goes in first and the one that leaves the reader out last: if one cannot be placed, those before it change nothing that is seen.
    let calls: [(usize, [u8; 5], usize); 4] = [
        (MAKE_CALL.0, MAKE_CALL.1, made as *const () as usize),
        (BEGIN_CALL.0, BEGIN_CALL.1, begins as *const () as usize),
        (BIND_CALL.0, BIND_CALL.1, binds as *const () as usize),
        (READ_CALL.0, READ_CALL.1, reads as *const () as usize),
    ];
    let other = READ_IN.iter().find(|(at, code)| !is(*at, code)).map(|(at, _)| *at).or_else(|| calls.iter().find(|(at, code, _)| !is(*at, code)).map(|(at, ..)| *at));
    if let Some(at) = other {
        EMPTY_EFFECTS.is_not(&format!("+{at:#x} is not the code expected"));
        return;
    }
    // SAFETY: as above.
    if let Err(why) = unsafe { same(base, BIND, BIND_LEN, BIND_SUM) } {
        EMPTY_EFFECTS.is_not(&why);
        return;
    }
    BASE.store(base, Release);
    for (at, call, ours) in calls {
        // SAFETY: by contract; the bytes are compared, and ours has the arguments of what the call is for.
        if let Err(e) = unsafe { xiaohu_native_loader::call_site(base + at, &call, ours) } {
            EMPTY_EFFECTS.is_not(&format!("+{at:#x}: {e}"));
            return;
        }
    }
    EMPTY_EFFECTS.is_there("while no effect has pieces of its own, the card does not look for any");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame: how many effects there are, and whether the pass draws. Whether the target was left as it is, and the reader out.
    fn frame(known: &Known, before: &mut bool, effects: u32, draws: bool) -> (bool, bool) {
        known.begins(*before, effects);
        let kept = known.is_empty(0x1000, true);
        *before = draws;
        (kept, known.stays_empty(draws, effects))
    }

    #[test]
    fn only_what_is_empty_is_left_out() {
        let (known, mut before) = (Known::new(), false);
        // The first is emptied: nobody knows what is in it. Then it is empty.
        assert_eq!(frame(&known, &mut before, 0, false), (false, true));
        assert_eq!(frame(&known, &mut before, 0, false), (true, true));
        // An effect: emptied, though it was, and looked for.
        assert_eq!(frame(&known, &mut before, 1, true), (false, false));
        assert_eq!(frame(&known, &mut before, 1, true), (false, false));
        // It is in the set and draws nothing: all as the title has it.
        assert_eq!(frame(&known, &mut before, 1, false), (false, false));
        // It is gone: emptied once more, and nothing to look for already.
        assert_eq!(frame(&known, &mut before, 0, false), (false, true));
        assert_eq!(frame(&known, &mut before, 0, false), (true, true));
        // Something draws though the set was empty.
        assert_eq!(frame(&known, &mut before, 0, true), (true, false));
        assert_eq!(frame(&known, &mut before, 0, false), (false, true));
    }

    #[test]
    fn it_is_emptied_now_and_then_in_any_case() {
        let (known, mut before) = (Known::new(), false);
        let kept: Vec<bool> = (0..10 * AGAIN).map(|_| frame(&known, &mut before, 0, false).0).collect();
        assert!(kept.iter().enumerate().all(|(n, kept)| *kept == (n as u32 % AGAIN != 0)));
    }

    #[test]
    fn a_target_made_anew_is_not_known() {
        let (known, mut before) = (Known::new(), false);
        (0..3).for_each(|_| _ = frame(&known, &mut before, 0, false));
        known.forget();
        assert!(!known.stays_empty(false, 0));
        assert_eq!(frame(&known, &mut before, 0, false), (false, true));
        // Another texture, and none at all.
        assert!(!known.is_empty(0x2000, true) && known.is_empty(0x2000, true));
        assert!(!known.is_empty(0, true) && !known.is_empty(0, true) && !known.stays_empty(false, 0));
    }

    #[test]
    fn held_off_it_is_emptied_every_time_and_known_all_the_same() {
        let known = Known::new();
        known.begins(false, 0);
        assert!((0..3).all(|_| !known.is_empty(7, false)));
        assert!(known.is_empty(7, true));
    }

    /// An effect that comes into the set while the pass runs counts at once.
    #[test]
    fn what_came_in_meanwhile_is_looked_for() {
        let known = Known::new();
        known.begins(false, 0);
        known.is_empty(7, true);
        assert!(known.stays_empty(false, 0) && !known.stays_empty(false, 1));
        // It has gone again before the next frame, and nobody counted what it drew: the target is emptied all the same.
        known.begins(false, 0);
        assert!(!known.is_empty(7, true));
    }

    /// What the four bytes at `at` of the code at `rva` reach; `after` bytes of the instruction follow them.
    fn reached(rva: usize, code: &[u8], at: usize, after: usize) -> usize {
        (rva + at + 4 + after).wrapping_add_signed(i32::from_le_bytes(code[at..at + 4].try_into().unwrap()) as isize)
    }

    #[test]
    fn the_places_are_the_ones_the_engines_code_names() {
        for ((at, code), function) in [(BEGIN_CALL, BEGIN), (BIND_CALL, BIND), (MAKE_CALL, MAKE), (READ_CALL, READER)] {
            assert_eq!((code[0], reached(at, &code, 1, 0)), (0xE8, function));
        }
        let names = |piece: usize, at: usize, after: usize| reached(READ_IN[piece].0, READ_IN[piece].1, at, after);
        assert_eq!((names(1, 1, 0), READ_IN[1].0 + 5), (PASS, READ_CALL.0));
        assert!((PASS..PASS + 0x681).contains(&BEGIN_CALL.0));
        assert_eq!(names(3, 2, 0), ENTRIES);
        assert_eq!([names(4, 3, 0), names(4, 13, 0), names(5, 3, 0), names(5, 13, 0)], [DRAWN[0], DRAWN[0], DRAWN[1], DRAWN[1]]);
        assert_eq!((names(6, 3, 4), names(7, 2, 1)), (DRAWN[0], FIRES));
        assert_eq!(READ_IN[0].0 + READ_IN[0].1.len(), BIND_CALL.0);
    }
}
