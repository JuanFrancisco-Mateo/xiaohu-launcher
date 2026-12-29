//! The frame rate that the title tells its scripts: `XIAOHU_NATIVE_SCRIPT_RATE=0` gives them the title's own answer back.
//!
//! One of a script's commands (`+0x3E87E50`) answers how many frames a second the title runs for. On a console that is 30, 40 or
//! 60. Without a limit the title is asked for 1,000 here, and that is what the scripts heard: one that makes frames of seconds
//! with it waits many times too long at the rate a PC really has. Without a limit they hear 60 now, the fastest of the title's
//! own modes. A limit that is set is told as it is, and the rate itself stays what the player chose.
//!
//! That is still wrong where a limit above 60 is set and the PC draws fewer: a script that is told 120 where 60 are drawn waits twice as long. With
//! `XIAOHU_NATIVE_SCRIPT_RATE_REAL=1` or `XIAOHU_NATIVE_OVER_60=1` (off by itself) it hears then how many there really are ([`crate::render::frames::real_rate`]), never more than
//! the limit. Up to a limit of 60, as on a console, nothing changes.
//!
//! The finding is in `CREDITS.md`. Read again in the title here; the code is our own.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering::Relaxed};

use xiaohu_native_loader::DetourError;

use super::{Mend, Site};

pub(super) const MEND: Mend = Mend {
    switch: "XIAOHU_NATIVE_SCRIPT_RATE",
    by_itself: true,
    does: "scripts are told 60 frames a second where there is no limit",
    sites: &SITES,
    place,
};

/// `call` of [`RATE`] in the command.
const ASKS: usize = 0x3E8_7E6E;
const ASKS_CODE: [u8; 5] = [0xE8, 0x5D, 0x77, 0x02, 0x00];
/// One second over the time a frame is to take, as a whole number.
const RATE: usize = 0x3EA_F5D0;
#[rustfmt::skip]
static SITES: [Site; 2] = [
    (0x3E8_7E66, &[
        0x48, 0x89, 0xF9, 0xE8, 0xD2, 0xCC, 0x17, 0xFC, // mov rcx, rdi; call a lock's
        0xE8, 0x5D, 0x77, 0x02, 0x00,                   // call the rate
        0x48, 0x8B, 0x4E, 0x08,                         // mov rcx, [rsi+8]: where the script wants it
        0x48, 0x98, 0x48, 0x89, 0x01,                   // cdqe; mov [rcx], rax
    ]),
    (RATE, &[
        0x8B, 0x05, 0xD6, 0x8E, 0xA4, 0x05,             // mov eax, [the time of a frame]
        0xC5, 0xFA, 0x10, 0x0D, 0x36, 0xA8, 0x2A, 0x02, // vmovss xmm1, [a second]
        0xC4, 0xE1, 0xFA, 0x2A, 0xC0,                   // vcvtsi2ss xmm0, xmm0, rax
        0xC5, 0xF2, 0x5E, 0xC0,                         // vdivss xmm0, xmm1, xmm0
        0xC4, 0xE1, 0xFA, 0x2C, 0xC0, 0xC3,             // vcvttss2si rax, xmm0; ret
    ]),
];

/// The highest limit a player can set. (None is 1,000 for the title.)
const HIGHEST: i32 = 300;
/// The fastest of the title's own modes.
const FASTEST: i32 = 60;
/// Scripts hear the real rate where the limit is above [`FASTEST`].
const REAL: &str = "XIAOHU_NATIVE_SCRIPT_RATE_REAL";
/// Fewer than that nobody is told: the console's slowest mode is 30, and a wait of no frames would be none.
const FEWEST: i32 = 20;

static TITLES: AtomicUsize = AtomicUsize::new(0);
static FOLLOWS: AtomicBool = AtomicBool::new(false);
/// How often scripts asked, and what they heard last.
static ASKED: AtomicU32 = AtomicU32::new(0);
static HEARD: AtomicI32 = AtomicI32::new(0);

pub(super) fn so_far() -> (u32, i32) {
    (ASKED.load(Relaxed), HEARD.load(Relaxed))
}

fn told(asked: i32) -> i32 {
    if asked > HIGHEST { FASTEST } else { asked }
}

/// The same where scripts hear how many frames there really are. (None: not known yet, before the world is there. Then the fastest of the title's own.)
fn told_real(asked: i32, real: Option<i32>) -> i32 {
    if asked <= FASTEST { asked } else { real.map_or(FASTEST, |real| real.clamp(FEWEST, asked)) }
}

/// # Safety
/// [`TITLES`] is the title's function.
unsafe extern "system" fn rate() -> i32 {
    // SAFETY: the function this stands in for: it takes nothing and answers a number.
    let asked = unsafe { std::mem::transmute::<usize, unsafe extern "system" fn() -> i32>(TITLES.load(Relaxed))() };
    let told = if FOLLOWS.load(Relaxed) { told_real(asked, crate::render::frames::real_rate()) } else { told(asked) };
    ASKED.fetch_add(1, Relaxed);
    // (It may go up and down all through the game.)
    static SAID: AtomicU32 = AtomicU32::new(0);
    if HEARD.swap(told, Relaxed) != told && SAID.fetch_add(1, Relaxed) < 30 {
        tracing::info!("the engine: a script asked for the frame rate and was told {told}; the title runs for {asked}");
    }
    told
}

/// # Safety
/// [`Mend::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    TITLES.store(base.wrapping_add(RATE), Relaxed);
    if super::for_over_60(REAL) {
        crate::render::frames::follow_real_rate();
        FOLLOWS.store(true, Relaxed);
        tracing::info!("the engine: where the limit is above {FASTEST}, scripts are told how many frames there really are ({REAL}=1)");
    }
    // SAFETY: a direct call, just compared, of a function with the signature of ours.
    unsafe { xiaohu_native_loader::call_site(base.wrapping_add(ASKS), &ASKS_CODE, rate as *const () as usize) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_call_is_that_of_the_rate() {
        let distance = i32::from_le_bytes(ASKS_CODE[1..].try_into().unwrap());
        assert_eq!((ASKS + 5).wrapping_add_signed(distance as isize), RATE);
        assert_eq!(SITES[0].1[ASKS - SITES[0].0..][..5], ASKS_CODE);
    }

    #[test]
    fn a_limit_is_told_as_it_is() {
        assert_eq!([0, 30, 40, 60, 120, 300, 1000].map(told), [0, 30, 40, 60, 120, 300, 60]);
    }

    #[test]
    fn a_limit_above_the_consoles_is_told_as_what_the_card_draws() {
        // As on a console: as before, whatever is drawn.
        assert_eq!([0, 20, 30, 40, 48, 60].map(|asked| told_real(asked, Some(35))), [0, 20, 30, 40, 48, 60]);
        // Above that what there is, never more than the limit, and without a limit too.
        assert_eq!([72, 120, 144, 300, 1000].map(|asked| told_real(asked, Some(118))), [72, 118, 118, 118, 118]);
        assert_eq!([72, 120, 1000].map(|asked| told_real(asked, Some(50))), [50; 3]);
        assert_eq!(told_real(120, Some(3)), FEWEST);
        // Not known yet.
        assert_eq!([30, 120, 1000].map(|asked| told_real(asked, None)), [30, 60, 60]);
    }

    /// The command's own instructions, with another rate behind them.
    #[cfg(windows)]
    #[test]
    fn a_script_hears_the_limit_and_without_one_the_fastest_mode() {
        use crate::engine::title_ends::tests::Image;
        let before = [0x56u8, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE]; // push rsi; sub rsp, 20h; mov rsi, rcx
        let after = [0x48u8, 0x83, 0xC4, 0x20, 0x5E, 0xC3]; // add rsp, 20h; pop rsi; ret
        for (asked, want) in [(30u32, 30i64), (300, 300), (1000, 60)] {
            let [a, b, c, d] = asked.to_le_bytes();
            let answers = [0xB8, a, b, c, d, 0xC3]; // mov eax, asked; ret
            let places = [(ASKS - before.len(), &before[..]), (ASKS, &SITES[0].1[8..]), (ASKS + 14, &after[..]), (RATE, &answers[..])];
            let image = Image::of(&[], &places);
            let hears = || {
                let mut answer = i64::MIN;
                let call = [0usize, &raw mut answer as usize];
                // SAFETY: the code just put together, given what the title gives its commands.
                unsafe { std::mem::transmute::<usize, extern "system" fn(*const usize)>(image.at(ASKS - before.len()))(call.as_ptr()) };
                answer
            };
            assert_eq!(hears(), i64::from(asked));
            // SAFETY: the call stands there, and nothing runs it now.
            unsafe { place(image.base) }.expect("placed");
            assert_eq!(hears(), want);
        }
    }
}
