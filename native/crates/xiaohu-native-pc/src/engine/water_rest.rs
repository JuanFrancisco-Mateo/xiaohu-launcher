//! The water is worked out at the console's pace while none is in the picture (`XIAOHU_NATIVE_PC_WATER_REST=1`; off until it is measured).
//!
//! Render phase 17 ([`SIMULATE`]) works out the sea's waves, what disturbs them, the shallow water around that, and the heights the processor reads for boats
//! and swimmers. It runs in every frame near water, also when the title itself draws no water at all, and leaves itself out only inside a building that shows
//! none. At the start of a frame the title marks whether there is water and whether any is in the picture; what draws water asks for both ([`IN_PICTURE`]).
//! While they say no, the phase is left out of a frame here unless it is due, 30 times a second. A frame that shows water always runs it, and so does a frame
//! of a cutscene, for its camera jumps. The rows that go back to the processor behind it are not written then, and not carried either.
//!
//! **Time.** In the phase each of the title's two managers of water adds the frame's step to two clocks, `sum += min(step, 1/30)`, and ticks at most once a
//! run. That takes the phase to run in every frame, so the steps of the frames left out are kept ([`Owed`]) and put into the sums before the next run.
//!
//! The places and the rules are Classic's (`crates/xiaohu-game/src/water_rest.rs`, `XIAOHU_WATER_UNSEEN_HZ`), of the same build.
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use xiaohu_native_game::hooks::Function;

use super::parts::WATER_REST;

/// `simulate(flag)`: all of render phase 17 (push rbx; sub rsp, 20h).
const SIMULATE: Function = Function { rva: 0xA8_DDE0, entry: &[0x53, 0x48, 0x83, 0xEC, 0x20], rip_relative: &[] };
/// The two bytes that both say "water is in the picture".
const IN_PICTURE: [usize; 2] = [0x76A_AAB6, 0x76A_AAB4];
/// A part of the phase goes to the second queue, and others wait for it: then nothing is left out.
const SECOND_QUEUE: usize = 0x76A_AABA;
/// The byte with which the phase leaves itself out.
const NOTHING_TO_DO: usize = 0x76A_AABB;
/// The frame's step (f32, seconds). It counts as nought while one of [`PAUSED`] is set or [`PAUSED_IF_ONE`] is 1.
const STEP: usize = 0xABB_EF4C;
const PAUSED: [usize; 2] = [0xABB_E2E0, 0x744_6278];
const PAUSED_IF_ONE: usize = 0xABB_E2E1;
/// The two managers; in each the byte that stops its clocks alone, and the sums of its two clocks (f32).
const MANAGERS: [usize; 2] = [0xA4D_C080, 0xA6F_C7E0];
const STOPPED: usize = 0x34;
const SUMS: [usize; 2] = [0x2_D2C8, 0x2_D248];

/// The engine's code that reads all of this, compared before anything is put in place.
const READ_BY: [(usize, &[u8]); 12] = [
    // movzx eax, byte ptr [76AAAB6h]; and al, byte ptr [76AAAB4h]; ret.
    (0x4DB_CD50, &[0x0F, 0xB6, 0x05, 0x5F, 0xDD, 0x8E, 0x02, 0x22, 0x05, 0x57, 0xDD, 0x8E, 0x02, 0xC3]),
    // mov al, byte ptr [76AAABAh]; ret.
    (0xA7_4F40, &[0x8A, 0x05, 0x74, 0x5B, 0xC3, 0x06, 0xC3]),
    // cmp byte ptr [76AAABBh], 0; jne (the end of `simulate`).
    (0xA8_DDE5, &[0x80, 0x3D, 0xCF, 0xCC, 0xC1, 0x06, 0x00, 0x75, 0x57]),
    // lea rdi, [A4DC080h], and lea rcx, [A6FC7E0h].
    (0x2E7_97C7, &[0x48, 0x8D, 0x3D, 0xB2, 0x28, 0x66, 0x07]),
    (0x2E7_97DE, &[0x48, 0x8D, 0x0D, 0xFB, 0x2F, 0x88, 0x07]),
    // cmp byte ptr [rcx+34h], 0.
    (0x2E6_9470, &[0x80, 0x79, 0x34, 0x00]),
    // cmp byte ptr [ABBE2E0h], 0; jne; call 4F7B6A0h.
    (0x2E6_9487, &[0x80, 0x3D, 0x52, 0x4E, 0xD5, 0x07, 0x00, 0x75, 0x1A, 0xE8, 0x0B, 0x22, 0x11, 0x02]),
    // cmp byte ptr [7446278h], 0; setne al; ret.
    (0x4F7_B6A0, &[0x80, 0x3D, 0xD1, 0xAB, 0x4C, 0x02, 0x00, 0x0F, 0x95, 0xC0, 0xC3]),
    // cmp byte ptr [ABBE2E1h], 1; je; vmovss xmm6, dword ptr [ABBEF4Ch].
    (0x2E6_9499, &[0x80, 0x3D, 0x41, 0x4E, 0xD5, 0x07, 0x01, 0x74, 0x08, 0xC5, 0xFA, 0x10, 0x35, 0xA2, 0x5A, 0xD5, 0x07]),
    // lea rcx, [rsi+2D2C0h], and lea rcx, [rsi+2D240h].
    (0x2E6_94B1, &[0x48, 0x8D, 0x8E, 0xC0, 0xD2, 0x02, 0x00]),
    (0x2E6_94CF, &[0x48, 0x8D, 0x8E, 0x40, 0xD2, 0x02, 0x00]),
    // vminss xmm1, xmm1, xmm0; vaddss xmm1, xmm1, dword ptr [rcx+8].
    (0x4FE_FB54, &[0xC5, 0xF2, 0x5D, 0xC8, 0xC5, 0xF2, 0x58, 0x49, 0x08]),
];

/// The console's frame, in microseconds, and how early a run may come: a frame rate just above 30 is not to lose every second one.
pub(super) const PERIOD_US: u64 = 33_333;
const EARLY_US: u64 = 1_500;

/// When the phase is due next.
#[derive(Debug)]
pub(super) struct Turn {
    pub(super) due_us: u64,
}

impl Turn {
    /// Whether it runs at `now_us`: always if it `must`, else 30 times a second on average.
    pub(super) fn runs(&mut self, must: bool, now_us: u64) -> bool {
        if must {
            self.due_us = now_us + PERIOD_US;
            return true;
        }
        if now_us + EARLY_US < self.due_us {
            return false;
        }
        // (From when it was due, so that the average holds; behind by a whole period, from now.)
        let next = self.due_us + PERIOD_US;
        self.due_us = if next <= now_us { now_us + PERIOD_US } else { next };
        true
    }
}

/// The tick of the title's clocks, which is also the longest step they take in, and what is kept free under two ticks for rounding (seconds).
const TICK: f32 = 1.0 / 30.0;
const SPARE: f32 = 0.000_1;

/// What the four clocks are owed of the frames left out, a tick at most, as a run ticks only once.
#[derive(Debug, Default)]
struct Owed([f32; 4]);

impl Owed {
    fn left_out(&mut self, clock: usize, step: f32) {
        if step > 0.0 {
            self.0[clock] = (self.0[clock] + step.min(TICK)).min(TICK);
        }
    }

    /// The sum to put in before a run with a frame of `step`, if the clock is owed something. What would bring a second tick, which the title drops, stays owed.
    /// A clock that stands gets nothing: the sum alone could make it tick.
    fn paid(&mut self, clock: usize, sum: f32, step: f32) -> Option<f32> {
        let owed = self.0[clock];
        if owed <= 0.0 || step.is_nan() || step <= 0.0 || !(0.0..TICK).contains(&sum) {
            return None;
        }
        let paid = owed.min(2.0 * TICK - SPARE - sum - step.min(TICK));
        if paid <= 0.0 {
            return None;
        }
        self.0[clock] = owed - paid;
        Some(sum + paid)
    }
}

/// The step a manager's clocks get.
fn step_of(step: f32, paused: [u8; 2], paused_if_one: u8, stopped: u8) -> f32 {
    if stopped != 0 || paused != [0, 0] || paused_if_one == 1 { 0.0 } else { step }
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static TURN: Mutex<(Turn, Owed)> = Mutex::new((Turn { due_us: 0 }, Owed([0.0; 4])));
/// Frames since the last line: with water in the picture, without and run, left out.
static FRAMES: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn byte(at: usize) -> u8 {
    // SAFETY: a byte of the title's own data, which its code reads on this thread in the function we stand in for.
    unsafe { (*((BASE.load(Acquire) + at) as *const AtomicU8)).load(Acquire) }
}

fn word(at: usize) -> &'static AtomicU32 {
    // SAFETY: an aligned word of the title's own data, written on this thread alone while the phase is under way.
    unsafe { &*((BASE.load(Acquire) + at) as *const AtomicU32) }
}

/// Before a run the clocks get what they are owed; of a frame left out they are owed the step.
fn see_to_clocks(owed: &mut Owed, runs: bool) {
    if byte(NOTHING_TO_DO) != 0 {
        *owed = Owed::default();
        return;
    }
    let step = f32::from_bits(word(STEP).load(Acquire));
    let (paused, if_one) = (PAUSED.map(byte), byte(PAUSED_IF_ONE));
    for (m, manager) in MANAGERS.into_iter().enumerate() {
        let step = step_of(step, paused, if_one, byte(manager + STOPPED));
        for (s, sum) in SUMS.into_iter().enumerate() {
            let clock = m * SUMS.len() + s;
            if !runs {
                owed.left_out(clock, step);
                continue;
            }
            let sum = word(manager + sum);
            if let Some(now) = owed.paid(clock, f32::from_bits(sum.load(Acquire)), step) {
                sum.store(now.to_bits(), Release);
            }
        }
    }
}

unsafe extern "system" fn simulate(flag: u32) {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    let now_us = BEGAN.get_or_init(Instant::now).elapsed().as_micros() as u64;
    let seen = IN_PICTURE.map(byte).iter().all(|&mark| mark != 0);
    let must = seen || !WATER_REST.works() || byte(SECOND_QUEUE) != 0 || crate::script_watch::cutscene_plays();
    let runs = {
        let mut both = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let runs = both.0.runs(must, now_us);
        see_to_clocks(&mut both.1, runs);
        runs
    };
    // (Counted by what the picture shows, also while it is held off: so one run says how often there is anything to win.)
    FRAMES[if seen { 0 } else { 1 + usize::from(!runs) }].fetch_add(1, Relaxed);
    if runs {
        // SAFETY: the function this stands in for, with its argument.
        unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(u32)>(ORIGINAL.load(Acquire))(flag) };
    }
}

/// For the log: in how many frames since the last time it ran for nobody, and how many were left out.
pub(crate) fn line() -> Option<String> {
    let [seen, unseen, left_out] = [0, 1, 2].map(|n: usize| FRAMES[n].swap(0, Relaxed));
    (seen + unseen + left_out > 0)
        .then(|| format!("the water: in the picture in {seen} frames; not in it in {}, and left out of {left_out} of those", unseen + left_out))
}

/// The pieces of [`READ_BY`] that read the two bytes [`goes_beside`] goes by.
const BESIDE: std::ops::Range<usize> = 1..3;

/// Whether the title's word for this frame is that the water goes to the second queue, and there is some to work out. (`second`: [`SECOND_QUEUE`].)
fn is_beside(second: u8, nothing_to_do: u8) -> bool {
    second != 0 && nothing_to_do == 0
}

/// The same for the frame the title has prepared last; `false` where its code is not the one expected. For counting alone: nothing goes by it.
///
/// # Safety
/// `base`: where the title's program is mapped.
pub(super) unsafe fn goes_beside(base: usize) -> bool {
    static KNOWN: OnceLock<bool> = OnceLock::new();
    // SAFETY: code and two bytes of data of the program mapped at `base`, by contract.
    unsafe {
        *KNOWN.get_or_init(|| READ_BY[BESIDE].iter().all(|(at, code)| std::slice::from_raw_parts((base + at) as *const u8, code.len()) == *code))
            && is_beside(
                (*((base + SECOND_QUEUE) as *const AtomicU8)).load(Acquire),
                (*((base + NOTHING_TO_DO) as *const AtomicU8)).load(Acquire),
            )
    }
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    if !WATER_REST.wanted() {
        return;
    }
    // SAFETY: code of the program mapped at `base`, by contract.
    let other = READ_BY.iter().find(|(at, code)| unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) } != *code);
    if let Some((at, _)) = other {
        WATER_REST.is_not(&format!("+{at:#x} is not the code expected"));
        return;
    }
    BASE.store(base, Release);
    // SAFETY: by contract; the bytes are compared, and ours takes what the engine's does.
    match unsafe { super::before(base, &SIMULATE, simulate as *const () as usize, &ORIGINAL, "the water") } {
        Ok(()) => WATER_REST.is_there("the water is worked out 30 times a second while none is in the picture"),
        Err(e) => WATER_REST.is_not(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(fps: u64, frames: u64) -> Vec<bool> {
        let mut turn = Turn { due_us: 0 };
        (0..frames).map(|n| turn.runs(false, n * 1_000_000 / fps)).collect()
    }

    #[test]
    fn unseen_it_runs_thirty_times_a_second_and_never_less_than_the_console() {
        for fps in [31, 45, 52, 60, 72, 90, 120, 144, 240] {
            let ran = runs(fps, fps * 20).into_iter().filter(|ran| *ran).count();
            assert!((590..=620).contains(&ran), "{fps}: {ran}");
        }
        for fps in [20, 25, 30] {
            assert!(runs(fps, 300).iter().all(|ran| *ran), "{fps}");
        }
    }

    #[test]
    fn a_frame_that_must_always_runs() {
        let mut turn = Turn { due_us: 0 };
        assert!((0..100).all(|n| turn.runs(true, n * 5_000)));
        // Out of the picture: the last run was just now. Back in it: at once.
        assert!(!turn.runs(false, 500_000) && turn.runs(true, 505_000));
        // Nothing for long: one run, and then by turns again.
        assert!(turn.runs(false, 9_000_000) && !turn.runs(false, 9_010_000));
    }

    /// The title's own clock (`+0x4FEFB40`): so many ticks in ten seconds, also with frames left out.
    #[test]
    fn the_waters_time_goes_on() {
        for fps in [31u64, 45, 60, 72, 90, 120, 240] {
            let (mut owed, mut sum, step) = (Owed::default(), 0.0f32, 1.0 / fps as f32);
            let mut ticks = 0;
            for ran in runs(fps, fps * 10) {
                if !ran {
                    owed.left_out(0, step);
                    continue;
                }
                sum = owed.paid(0, sum, step).unwrap_or(sum) + step.min(TICK);
                ticks += u32::from(sum >= TICK);
                while sum >= TICK {
                    sum -= TICK;
                }
            }
            assert!((294..=302).contains(&ticks), "{fps}: {ticks}");
        }
    }

    #[test]
    fn a_clock_that_stands_is_owed_and_paid_nothing() {
        let mut owed = Owed::default();
        for step in [0.0, -1.0, f32::NAN] {
            owed.left_out(0, step);
        }
        assert_eq!((owed.0, owed.paid(0, 0.01, 0.01)), ([0.0; 4], None));
        (0..9).for_each(|_| owed.left_out(0, 5.0));
        assert_eq!(owed.0[0], TICK);
        for (sum, step) in [(0.03, 0.0), (0.03, f32::NAN), (f32::NAN, 0.01), (0.5, 0.01), (-0.1, 0.01)] {
            assert_eq!(owed.paid(0, sum, step), None, "{sum} {step}");
        }
        let given = [([0, 0], 0, 0), ([0, 0], 2, 0), ([1, 0], 0, 0), ([0, 1], 0, 0), ([0, 0], 1, 0), ([0, 0], 0, 1)];
        assert_eq!(given.map(|(paused, one, stopped)| step_of(0.02, paused, one, stopped)), [0.02, 0.02, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn it_goes_beside_only_with_the_titles_word_and_something_to_do() {
        assert_eq!([(0, 0), (1, 0), (0, 1), (1, 1)].map(|(second, nothing)| is_beside(second, nothing)), [false, true, false, false]);
    }

    /// What the displacement at `at` of a piece of [`READ_BY`] reaches; the instruction has `after` bytes more behind it.
    fn reached(piece: usize, at: usize, after: usize) -> usize {
        let (rva, code) = READ_BY[piece];
        (rva + at + 4 + after).wrapping_add_signed(i32::from_le_bytes(code[at..at + 4].try_into().unwrap()) as isize)
    }

    #[test]
    fn the_places_are_the_ones_the_engines_code_names() {
        assert_eq!([reached(0, 3, 0), reached(0, 9, 0)], IN_PICTURE);
        assert_eq!((reached(1, 2, 0), reached(2, 2, 1)), (SECOND_QUEUE, NOTHING_TO_DO));
        assert_eq!([reached(3, 3, 0), reached(4, 3, 0)], MANAGERS);
        assert_eq!(usize::from(READ_BY[5].1[2]), STOPPED);
        assert_eq!((reached(6, 2, 1), reached(6, 10, 0), reached(7, 2, 1)), (PAUSED[0], READ_BY[7].0, PAUSED[1]));
        assert_eq!((reached(8, 2, 1), reached(8, 13, 0)), (PAUSED_IF_ONE, STEP));
        let within = usize::from(READ_BY[11].1[8]);
        assert_eq!([9, 10].map(|piece: usize| u32::from_le_bytes(READ_BY[piece].1[3..7].try_into().unwrap()) as usize + within), SUMS);
        // What counts the water on the second queue reads these two and no others.
        assert_eq!(READ_BY[BESIDE].iter().map(|(at, _)| *at).collect::<Vec<_>>(), [READ_BY[1].0, READ_BY[2].0]);
        // The first piece of the phase behind what our jump takes.
        assert_eq!(READ_BY[2].0, SIMULATE.rva + SIMULATE.entry.len());
    }
}
