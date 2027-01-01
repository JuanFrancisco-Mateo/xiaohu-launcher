//! Plain null-read faults of the title's own code (Series X 1.0.2.1, build b99f876b), answered with the
//! title's own result for "there is none". On by default (`XIAOHU_NATIVE_FAULT_GUARD=0` leaves them to
//! crash; `XIAOHU_NATIVE_FAULT_GUARD_SKIP` names groups to leave alone, separated by commas). Without a word of the player's two groups are left
//! alone ([`LEFT_ALONE`]); `none` leaves none.
//!
//! Covers the 16 missing plain null-read sites across 7 groups (`ground`, `nameless`, `legs`, `pair`,
//! `halves`, `collector`, `helper`) whose bytes are verified by exact length and 64-bit FNV-1a hash
//! before any recovery runs. Sites already guarded elsewhere (`entry_type`, `bare_vehicle`, `absent_part`,
//! `missing_parts`, `stale_job`, `frame_contexts`, `lost_entity`) and non-null / non-plain stops are left out.
//!
//! One more place has a switch of its own ([`CLOCK`], `XIAOHU_NATIVE_CLOCK_GUARD=0` leaves it alone): the script command that stops the
//! clock, called where no script of the title's runs or the running one has no handler. (Three crashes of one player in one afternoon, 4.2.3.)
//!
//! Nothing of the title is written, and nothing runs before the fault itself: the exception handler looks up
//! the faulting address in [`PLACES`], verifies the title's code at both the fault and continuation sites,
//! checks the null register and faulting address, and changes registers alone. Any other fault stays a crash,
//! and any place repeating without progress is given up and left to crash. The handler only counts;
//! [`title_fault_notices`] emits one log line per triggered place from a background thread.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

use crate::crash::diagnostic_read;

/// Code of the title's verified by its exact length and 64-bit FNV-1a hash: none of its bytes are kept here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Code {
    len: usize,
    fnv: u64,
}

impl Code {
    const fn new(len: usize, fnv: u64) -> Self {
        Self { len, fnv }
    }

    const fn length(&self) -> usize {
        self.len
    }

    fn is(&self, found: &[u8]) -> bool {
        let fnv = found.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, &byte| (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3));
        found.len() == self.len && fnv == self.fnv
    }
}

type Register = fn(&mut CONTEXT) -> &mut u64;

fn rax(ctx: &mut CONTEXT) -> &mut u64 {
    &mut ctx.Rax
}

fn rcx(ctx: &mut CONTEXT) -> &mut u64 {
    &mut ctx.Rcx
}

fn rdx(ctx: &mut CONTEXT) -> &mut u64 {
    &mut ctx.Rdx
}

fn rdi(ctx: &mut CONTEXT) -> &mut u64 {
    &mut ctx.Rdi
}

fn r8(ctx: &mut CONTEXT) -> &mut u64 {
    &mut ctx.R8
}

/// What is wrong at a place.
enum Fault {
    /// A read through `register`, which holds `holds` (0 for null), at `field` behind it.
    Reads { register: Register, holds: u64, field: u64 },
    /// The same where the register may hold either of these (e.g. empty or mark-only header word).
    ReadsEither { register: Register, holds: [u64; 2], field: u64 },
}

/// Zeroed bytes read in the place of an object that is not there, on a 64-byte boundary.
#[repr(C, align(64))]
struct Bytes([f32; 16]);

static ZEROS: Bytes = Bytes([0.; 16]);

/// How the title goes on.
enum Answer {
    /// Continue at this RVA, setting `eax` to `Some(v)` where the title reads an answer there.
    At(usize, Option<u32>),
    /// Continue at the first RVA if `eax` is 0, else at the second.
    ByAnswer(usize, usize),
    /// Re-run the same read against these static bytes by pointing the null register at them.
    Instead(&'static Bytes),
}

struct Place {
    /// Its name in `XIAOHU_NATIVE_FAULT_GUARD_SKIP`; places of one cause share it.
    name: &'static str,
    /// The instruction RVA that faults.
    at: usize,
    fault: Fault,
    answer: Answer,
    /// The code slices around the fault and continuation sites, verified before acting.
    code: &'static [(usize, Code)],
    /// What happened, for the log.
    what: &'static str,
}

const fn reads(register: Register, field: u64) -> Fault {
    Fault::Reads { register, holds: 0, field }
}

const fn legs(at: usize, code: &'static [(usize, Code)]) -> Place {
    Place {
        name: "legs",
        at,
        fault: reads(rax, 0x28),
        answer: Answer::Instead(&ZEROS),
        code,
        what: "a character's shape was gone as its legs were set on the ground: height 0",
    }
}

const PAIR: &[(usize, Code)] =
    &[(0x51c_350a, Code::new(38, 0xa2fe_3893_e16e_58ca)), (0x51c_3534, Code::new(17, 0x0c72_a106_9512_953b))];

static PLACES: [Place; 17] = [
    // The ground under a character: the list of what the character touches is gone while its count is not yet 0.
    // The three searches in it answer as for a character that touches nothing.
    Place {
        name: "ground",
        at: 0x33a_e9a0,
        fault: reads(rcx, 0x8),
        answer: Answer::At(0x33a_e9d9, Some(0)),
        code: &[
            (0x33a_e999, Code::new(13, 0x0b10_2c3a_6d1e_63f9)),
            (0x33a_e9d3, Code::new(18, 0xe187_0399_b519_cbe2)),
        ],
        what: "a character's list of contacts was gone while its count was not: no ground",
    },
    Place {
        name: "ground",
        at: 0x33a_e356,
        fault: reads(rcx, 0x8),
        answer: Answer::At(0x33a_e309, Some(0)),
        code: &[
            (0x33a_e34f, Code::new(13, 0x0b10_2c3a_6d1e_63f9)),
            (0x33a_e304, Code::new(9, 0xe4c8_61e2_cf55_d2f1)),
        ],
        what: "a character's list of contacts was gone while its count was not: no ground",
    },
    Place {
        name: "ground",
        at: 0x33a_db05,
        fault: reads(rax, 0x30),
        answer: Answer::At(0x33a_dee9, None),
        code: &[
            (0x33a_daf5, Code::new(22, 0xbcf2_3255_4b55_43e0)),
            (0x33a_dee9, Code::new(11, 0x0949_e920_3832_50a2)),
        ],
        what: "a character's list of contacts was gone while its count was not: the first, as in an empty list",
    },
    // The hash of the script's name that asks for it, where no script of the title's runs: 0 is what the title has for no name.
    Place {
        name: "nameless",
        at: 0x20f_36d9,
        fault: reads(rax, 0x2b8),
        answer: Answer::At(0x20f_36df, Some(0)),
        code: &[(0x20f_36c0, Code::new(37, 0x8a06_0e3a_bea3_3cbf))],
        what: "a script's name was asked for where no script ran: none",
    },
    // The legs of a character on uneven ground: how high its shape stands is read from the shape, which another thread
    // takes away while a character is put together anew. Six functions read it; without a shape it is 0. None of them
    // uses the register again.
    legs(0x202_1665, &[(0x202_1659, Code::new(17, 0xdfd3_8f8f_ed0c_8300))]),
    legs(0x340_a489, &[(0x340_a482, Code::new(12, 0x0de4_2586_d2b4_f8bc))]),
    legs(0xd_6458, &[(0xd_644c, Code::new(17, 0xd406_106a_73bd_30d8))]),
    legs(0xd_1823, &[(0xd_181c, Code::new(12, 0x0dff_a586_d2cc_99f4))]),
    legs(0xc_aa81, &[(0xc_aa76, Code::new(17, 0xcc0f_fa49_b339_4a33))]),
    legs(0x202_6fde, &[(0x202_6fd2, Code::new(17, 0xcb97_13ca_beac_2226))]),
    // Two fast bodies that may have met: one was taken away by another thread since the pair was noted. A pair that did
    // not meet is ended as it always is (its slot given back); of one that did, nothing is left to do.
    Place {
        name: "pair",
        at: 0x51c_3516,
        fault: reads(rdx, 0x156),
        answer: Answer::ByAnswer(0x51c_3534, 0x51c_3539),
        code: PAIR,
        what: "one of two fast bodies was gone before their meeting was worked out: no meeting",
    },
    Place {
        name: "pair",
        at: 0x51c_351f,
        fault: reads(r8, 0x156),
        answer: Answer::ByAnswer(0x51c_3534, 0x51c_3539),
        code: PAIR,
        what: "one of two fast bodies was gone before their meeting was worked out: no meeting",
    },
    // What was fixed to an object that broke in two goes over to its other half; one of the halves is gone already.
    // The title goes on to the next thing that was fixed to it.
    Place {
        name: "halves",
        at: 0x131_a8c5,
        fault: reads(rcx, 0),
        answer: Answer::At(0x131_ab2a, None),
        code: &[
            (0x131_a8c2, Code::new(12, 0xaa62_1d85_6bdd_61df)),
            (0x131_ab2a, Code::new(15, 0x5453_661f_fa67_a653)),
        ],
        what: "an object that broke was gone before what was fixed to it went over to its other half: left out",
    },
    Place {
        name: "halves",
        at: 0x131_a90e,
        fault: reads(rcx, 0),
        answer: Answer::At(0x131_ab2a, None),
        code: &[
            (0x131_a906, Code::new(11, 0xafdc_fee3_d693_4374)),
            (0x131_ab2a, Code::new(15, 0x5453_661f_fa67_a653)),
        ],
        what: "the other half of an object that broke was gone before what was fixed to it went over: left out",
    },
    // The scripts' collector marks what is still in use. An object whose first word is empty, or has nothing but the mark (2) for which the function
    // leaves by its other way, has no kind to look up: it leaves here too.
    Place {
        name: "collector",
        at: 0x6e_03db,
        fault: Fault::ReadsEither { register: rax, holds: [0, 2], field: 8 },
        answer: Answer::At(0x6e_039a, None),
        code: &[
            (0x6e_03db, Code::new(4, 0xcabe_17da_68a2_95a4)),
            (0x6e_039a, Code::new(17, 0xd3ea_d9d8_62df_e0a1)),
        ],
        what: "the scripts' collector met an object without a kind: passed over",
    },
    // A thread shares its work on moving bodies with others, and its own part can end the sharing and take away what is shared before one of them has
    // begun. That one leaves as the title has it leave who comes when the work is over, and takes back what it had counted until here.
    Place {
        name: "helper",
        at: 0x4ba_e4fb,
        fault: reads(rdi, 0x170),
        answer: Answer::At(0x4ba_e5ff, None),
        code: &[
            (0x4ba_e4fb, Code::new(6, 0xaca6_f1d6_93cf_154c)),
            (0x4ba_e5ff, Code::new(6, 0x9397_ec04_b950_36fa)),
        ],
        what: "a thread came to help with moving bodies when that work was over and gone: it leaves again",
    },
    // The script command that stops the clock or lets it go (`+0x3cd53c0`, through `+0x3ce0480`) asks for the running script's handler (`+0xa54d90`:
    // the thread of the script that runs, by its number, and the handler at 0x378 of it) and jumps into `+0x29974e0` without a look at the answer.
    // That function writes the clock's own byte (`+0x92e0031`) first and then marks the handler (bit 1 of the byte at 0x123), so that the clock goes
    // on when the script ends (`+0x19037bf`). Without a handler the mark is the fault: nothing runs that could be marked, or the script that runs is
    // ended, or has no handler yet or any more. The function is left at its `ret`: the clock does as it was asked, and no script is marked. (Its only
    // other caller, `+0x19037cd`, has read the same byte of the same handler just before.) A handler that is there but bad is not this fault.
    Place {
        name: CLOCK,
        at: 0x299_74e8,
        fault: reads(rcx, 0x123),
        answer: Answer::At(0x299_74f8, None),
        code: &[(0x299_74e0, Code::new(25, 0x845c_3565_57d4_5abe))],
        what: "the clock was stopped or let go where no script with a handler ran: it does as asked, and no script is marked to let it go again",
    },
];

/// Where the known image is, 0 without it or with the guard off.
static BASE: AtomicUsize = AtomicUsize::new(0);
/// The places left alone, a bit each.
static SKIPPED: AtomicU64 = AtomicU64::new(0);
/// Answers so far at each place, and the places given up.
static COUNTS: [AtomicU64; PLACES.len()] = [const { AtomicU64::new(0) }; PLACES.len()];
static GIVEN_UP: AtomicU64 = AtomicU64::new(0);

/// Left to crash until somebody has seen what follows. `collector`: an object of the scripts without a kind may be memory that is damaged already, and what the
/// scripts have is written into a save. `helper`: if what it takes back is not what it had counted, the game stands still for good, and nothing says why.
pub const LEFT_ALONE: &str = "collector,helper";

/// The place with a switch of its own (by itself since 4.3.0): a clock that no script stopped is let go by none when that script ends. It stands until a
/// script lets it go or a game is loaded, and what waits for an hour of the day waits with it.
pub const CLOCK: &str = "clock";

/// `skip` with `name` in it where the place's own switch is off, and without it where that is on: such a place goes by its own switch alone, whatever
/// else is named (`none` too).
pub fn by_its_own_switch(skip: &str, name: &str, on: bool) -> String {
    let skip = if skip.trim().eq_ignore_ascii_case("none") { "" } else { skip };
    let mut names: Vec<&str> = skip.split(',').map(str::trim).filter(|other| !other.is_empty() && !other.eq_ignore_ascii_case(name)).collect();
    if !on {
        names.push(name);
    }
    if names.is_empty() { "none".to_owned() } else { names.join(",") }
}

/// The places whose names `skip` has (with commas between them), and the names it has that match none.
fn skipped(skip: &str) -> (u64, Vec<&str>) {
    let skip = if skip.trim().eq_ignore_ascii_case("none") { "" } else { skip };
    let names = || skip.split(',').map(str::trim).filter(|name| !name.is_empty());
    let named = |place: &Place| names().any(|name| name.eq_ignore_ascii_case(place.name));
    let bits = PLACES.iter().enumerate().filter(|(_, place)| named(place)).fold(0, |bits, (i, _)| bits | 1 << i);
    (bits, names().filter(|name| !PLACES.iter().any(|place| name.eq_ignore_ascii_case(place.name))).collect())
}

/// Turns the guard on for the image at `base` whose BLAKE3 is `hash`, if it is the known build; returns
/// whether it turned on and any unknown names in `skip`. Call before the title runs.
pub fn enable_title_faults<'a>(hash: &str, base: usize, skip: &'a str) -> (bool, Vec<&'a str>) {
    let on = hash.starts_with(crate::hooks::BUILD_B99F876B) && base != 0;
    let (bits, unknown) = skipped(skip);
    SKIPPED.store(bits, Relaxed);
    BASE.store(if on { base } else { 0 }, Relaxed);
    (on, unknown)
}

/// Whether `code` stands at `at` now. No use of the heap.
fn stands(at: usize, code: &Code) -> bool {
    let mut found = [0u8; 64];
    found.get_mut(..code.length()).is_some_and(|found| diagnostic_read(at, found) && code.is(found))
}

/// For the exception handler: whether `ctx` now goes on past the fault. If not, nothing was changed.
pub(crate) fn recover(fault: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    let base = BASE.load(Relaxed);
    if base == 0 || fault.ExceptionCode != EXCEPTION_ACCESS_VIOLATION {
        return false;
    }
    let at = (fault.ExceptionAddress as usize).wrapping_sub(base);
    let Some(i) = PLACES.iter().position(|place| place.at == at) else { return false };
    if SKIPPED.load(Relaxed) >> i & 1 != 0 {
        return false;
    }
    let before = *ctx;
    if !answer(&PLACES[i], base, fault, ctx, stands) {
        return false;
    }
    if !gets_on(i, Instant::now()) {
        GIVEN_UP.fetch_add(1, Relaxed);
        *ctx = before;
        return false;
    }
    COUNTS[i].fetch_add(1, Relaxed);
    true
}

/// Whether a read at `address` is what failed.
fn read_failed(fault: &EXCEPTION_RECORD, address: usize) -> bool {
    fault.ExceptionCode == EXCEPTION_ACCESS_VIOLATION
        && fault.NumberParameters == 2
        && fault.ExceptionInformation[0] == 0
        && fault.ExceptionInformation[1] == address
}

/// Whether `fault` is the exact null read expected at this place.
fn is_the_fault(kind: &Fault, fault: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    match *kind {
        Fault::Reads { register, holds, field } => {
            read_failed(fault, (holds + field) as usize) && *register(ctx) == holds
        }
        Fault::ReadsEither { register, holds, field } => {
            let holds_now = *register(ctx);
            holds.contains(&holds_now) && read_failed(fault, (holds_now + field) as usize)
        }
    }
}

/// Has `ctx` go on with `place`'s answer if the fault and code match exactly.
fn answer(
    place: &Place,
    base: usize,
    fault: &EXCEPTION_RECORD,
    ctx: &mut CONTEXT,
    stands: impl Fn(usize, &Code) -> bool,
) -> bool {
    let there = fault.ExceptionFlags == 0 && fault.ExceptionAddress as usize == ctx.Rip as usize;
    if !there
        || !is_the_fault(&place.fault, fault, ctx)
        || !place.code.iter().all(|(at, code)| stands(base + at, code))
    {
        return false;
    }
    match place.answer {
        Answer::At(at, value) => {
            if let Some(value) = value {
                ctx.Rax = value.into();
            }
            ctx.Rip = (base + at) as u64;
        }
        Answer::ByAnswer(none, some) => ctx.Rip = (base + if ctx.Rax as u32 == 0 { none } else { some }) as u64,
        Answer::Instead(bytes) => {
            let Fault::Reads { register, .. } = place.fault else { return false };
            *register(ctx) = bytes.0.as_ptr() as u64;
        }
    }
    true
}

/// More answers for one place on one thread within [`TIGHT`] indicate a loop without progress.
const MOST: u32 = 4096;
const TIGHT: Duration = Duration::from_millis(100);

thread_local! {
    // Plain data: nothing runs when a thread exits. (place index, window start, count)
    static REPEAT: Cell<(usize, Option<Instant>, u32)> = const { Cell::new((0, None, 0)) };
}

/// Counts an answer for `place` on this thread; returns false once it repeats without progress.
fn gets_on(place: usize, now: Instant) -> bool {
    REPEAT
        .try_with(|repeat| {
            let (last, since, times) = repeat.get();
            let again = last == place && since.is_some_and(|since| now.saturating_duration_since(since) < TIGHT);
            let (since, times) = if again { (since, times + 1) } else { (Some(now), 1) };
            repeat.set((place, since, times));
            times <= MOST
        })
        .unwrap_or(false)
}

fn format_place(place: &Place, count: u64) -> String {
    format!("fault guard: {} ({}, title+{:#x}, {count} times)", place.what, place.name, place.at)
}

fn should_report(prev: u64, now: u64) -> bool {
    now > prev && (prev < 8 || now >= 2 * prev)
}

/// Collects one log line per place whose count crossed a reporting step (`1..=8`, then doublings).
fn collect_notices(
    counts: &[u64; PLACES.len()],
    said: &mut [u64; PLACES.len()],
    given_up: u64,
    said_given_up: &mut u64,
) -> Vec<String> {
    let mut lines = Vec::new();
    for ((place, &n), prev) in PLACES.iter().zip(counts).zip(said.iter_mut()) {
        if should_report(*prev, n) {
            *prev = n;
            lines.push(format_place(place, n));
        }
    }
    if should_report(*said_given_up, given_up) {
        *said_given_up = given_up;
        lines.push(format!("fault guard: gave up {given_up} times"));
    }
    lines
}

/// One crash-report line per place that has answered at least once.
pub(crate) fn for_the_report() -> Vec<String> {
    let mut lines = Vec::new();
    for (place, count) in PLACES.iter().zip(&COUNTS) {
        let n = count.load(Relaxed);
        if n != 0 {
            lines.push(format!("  {}", format_place(place, n)));
        }
    }
    let given_up = GIVEN_UP.load(Relaxed);
    if given_up != 0 {
        lines.push(format!("  fault guard: gave up {given_up} times"));
    }
    lines
}

/// One log line per place that crossed a reporting step since the last call (first eight, then doublings).
/// Called periodically from the background notice thread.
pub fn title_fault_notices() -> Vec<String> {
    static SAID: [AtomicU64; PLACES.len()] = [const { AtomicU64::new(0) }; PLACES.len()];
    static SAID_GIVEN_UP: AtomicU64 = AtomicU64::new(0);
    let counts = std::array::from_fn(|i| COUNTS[i].load(Relaxed));
    let mut said = std::array::from_fn(|i| SAID[i].load(Relaxed));
    let mut said_given_up = SAID_GIVEN_UP.load(Relaxed);
    let lines = collect_notices(&counts, &mut said, GIVEN_UP.load(Relaxed), &mut said_given_up);
    for (slot, value) in SAID.iter().zip(said) {
        slot.store(value, Relaxed);
    }
    SAID_GIVEN_UP.store(said_given_up, Relaxed);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::EXCEPTION_BREAKPOINT;

    /// The program of the player's own copy (`XIAOHU_NATIVE_GAME_DIR`), read-only; skipped when absent.
    fn player_copy() -> Option<Vec<u8>> {
        let folder = std::env::var_os("XIAOHU_NATIVE_GAME_DIR").map(std::path::PathBuf::from);
        let file = folder.and_then(|folder| std::fs::read(folder.join("game_scarlett_master.exe")).ok());
        if file.is_none() {
            println!("SKIP: no copy of the game at XIAOHU_NATIVE_GAME_DIR");
        }
        file
    }

    /// The `len` bytes at `rva` of the PE image `file`, by its section table.
    fn in_file(file: &[u8], rva: usize, len: usize) -> Option<&[u8]> {
        let word = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?) as usize);
        let half = |at: usize| word(at).map(|w| w & 0xFFFF);
        let pe = word(0x3C)?;
        let sections = pe + 24 + half(pe + 20)?;
        (0..half(pe + 6)?).find_map(|n| {
            let at = sections + n * 40;
            let (start, size, from) = (word(at + 12)?, word(at + 16)?, word(at + 20)?);
            let inside = rva >= start && rva + len <= start + size;
            inside.then(|| file.get(from + rva - start..from + rva - start + len))?
        })
    }

    #[test]
    fn the_hash_is_the_published_one() {
        assert!(Code::new(0, 0xcbf2_9ce4_8422_2325).is(b""));
        assert!(Code::new(6, 0x8594_4171_f739_67e8).is(b"foobar"));
        assert!(!Code::new(5, 0x8594_4171_f739_67e8).is(b"foobar"));
    }

    const BASE_AT: usize = 0x1_8000_0000;

    fn place(at: usize) -> &'static Place {
        PLACES.iter().find(|place| place.at == at).expect("a place of the table")
    }

    /// The exact fault `place` is for, with every other register at a sentinel value.
    fn faulting(place: &Place) -> (EXCEPTION_RECORD, CONTEXT) {
        // SAFETY: plain integer fields.
        let (mut fault, mut ctx): (EXCEPTION_RECORD, CONTEXT) = unsafe { std::mem::zeroed() };
        (ctx.Rax, ctx.Rcx, ctx.Rdx, ctx.Rdi, ctx.R8) = (0x7777, 0x7777, 0x7777, 0x7777, 0x7777);
        ctx.Rip = (BASE_AT + place.at) as u64;
        fault.ExceptionAddress = ctx.Rip as *mut _;
        (fault.ExceptionCode, fault.NumberParameters) = (EXCEPTION_ACCESS_VIOLATION, 2);
        match place.fault {
            Fault::Reads { register, holds, field } => {
                *register(&mut ctx) = holds;
                fault.ExceptionInformation[1] = (holds + field) as usize;
            }
            Fault::ReadsEither { register, holds, field } => {
                *register(&mut ctx) = holds[0];
                fault.ExceptionInformation[1] = (holds[0] + field) as usize;
            }
        }
        (fault, ctx)
    }

    fn there(_: usize, _: &Code) -> bool {
        true
    }

    /// Where the title goes on after the fault at `at`, and what `rax` holds.
    fn goes_on(at: usize) -> (usize, u64) {
        let (fault, mut ctx) = faulting(place(at));
        assert!(answer(place(at), BASE_AT, &fault, &mut ctx, there), "{at:#x}");
        (ctx.Rip as usize - BASE_AT, ctx.Rax)
    }

    #[test]
    fn a_character_without_contacts_stands_on_nothing() {
        assert_eq!(goes_on(0x33a_e9a0), (0x33a_e9d9, 0));
        assert_eq!(goes_on(0x33a_e356), (0x33a_e309, 0));
        assert_eq!(goes_on(0x33a_db05), (0x33a_dee9, 0));
    }

    #[test]
    fn no_script_has_no_name() {
        assert_eq!(goes_on(0x20f_36d9), (0x20f_36df, 0));
    }

    #[test]
    fn a_shape_that_is_gone_stands_at_height_0() {
        let legs: Vec<_> = PLACES.iter().filter(|place| place.name == "legs").collect();
        assert_eq!(legs.len(), 6);
        for place in legs {
            let (at, shape) = goes_on(place.at);
            assert_eq!(at, place.at, "re-runs the same read");
            // SAFETY: static aligned `ZEROS` buffer.
            assert_eq!(unsafe { *((shape + 0x28) as *const f32) }, 0.0);
        }
    }

    #[test]
    fn a_pair_without_one_of_its_bodies_ends_by_what_was_found() {
        for at in [0x51c_3516, 0x51c_351f] {
            for (found, on) in [(0, 0x51c_3534), (1, 0x51c_3539), (2, 0x51c_3539)] {
                let (fault, mut ctx) = faulting(place(at));
                ctx.Rax = 0xffff_ffff_0000_0000 | found;
                assert!(answer(place(at), BASE_AT, &fault, &mut ctx, there));
                assert_eq!(ctx.Rip, (BASE_AT + on) as u64);
            }
        }
    }

    #[test]
    fn a_half_that_is_gone_gets_nothing() {
        for at in [0x131_a8c5, 0x131_a90e] {
            assert_eq!(goes_on(at).0, 0x131_ab2a);
        }
    }

    #[test]
    fn an_object_without_a_kind_is_passed_over_by_the_collector() {
        let place = place(0x6e_03db);
        for (holds, goes) in [(0u64, true), (2, true), (1, false), (0x1_0000, false)] {
            let (mut fault, mut ctx) = faulting(place);
            (ctx.Rax, fault.ExceptionInformation[1]) = (holds, holds as usize + 8);
            assert_eq!(answer(place, BASE_AT, &fault, &mut ctx, there), goes, "{holds:#x}");
            assert_eq!(ctx.Rip as usize - BASE_AT, if goes { 0x6e_039a } else { place.at });
        }
        let (mut fault, mut ctx) = faulting(place);
        fault.ExceptionInformation[1] = 0x10;
        assert!(!answer(place, BASE_AT, &fault, &mut ctx, there));
    }

    #[test]
    fn a_helper_that_comes_too_late_leaves_again() {
        assert_eq!(goes_on(0x4ba_e4fb).0, 0x4ba_e5ff);
    }

    #[test]
    fn a_clock_that_no_script_stopped_does_as_asked_and_marks_no_script() {
        let clock = place(0x299_74e8);
        // The function's `ret`, behind the three instructions of the mark; the clock's own byte is written before the read.
        let (fault, mut ctx) = faulting(clock);
        ctx.Rdx = 2;
        assert!(answer(clock, BASE_AT, &fault, &mut ctx, there));
        assert_eq!((ctx.Rip as usize - BASE_AT, ctx.Rax, ctx.Rcx, ctx.Rdx), (0x299_74f8, 0x7777, 0, 2), "no register but the place in the code");
        assert_eq!(clock.code[0].0 + clock.code[0].1.length(), 0x299_74f8 + 1, "the code compared goes up to that `ret`");
        // A handler that is there and bad is another fault, and stays a crash.
        let (mut fault, mut ctx) = faulting(clock);
        (ctx.Rcx, fault.ExceptionInformation[1]) = (0x5000, 0x5123);
        assert!(!answer(clock, BASE_AT, &fault, &mut ctx, there));
        assert_eq!(ctx.Rip as usize - BASE_AT, clock.at);
    }

    #[test]
    fn the_clock_goes_by_its_own_switch_alone() {
        assert_eq!(by_its_own_switch(LEFT_ALONE, CLOCK, false), "collector,helper,clock");
        assert_eq!(by_its_own_switch(LEFT_ALONE, CLOCK, true), LEFT_ALONE);
        assert_eq!(by_its_own_switch(" None ", CLOCK, false), "clock");
        assert_eq!(by_its_own_switch("none", CLOCK, true), "none");
        assert_eq!(by_its_own_switch("", CLOCK, true), "none");
        assert_eq!(by_its_own_switch("ground, Clock ,", CLOCK, true), "ground");
        assert_eq!(by_its_own_switch("clock,ground", CLOCK, false), "ground,clock");
        let bit = 1 << PLACES.iter().position(|place| place.name == CLOCK).expect("the clock's place");
        assert_eq!(PLACES.iter().filter(|place| place.name == CLOCK).count(), 1);
        for asked in ["none", "", LEFT_ALONE, "clock"] {
            assert_eq!(skipped(&by_its_own_switch(asked, CLOCK, false)).0 & bit, bit, "{asked}: left alone without its switch");
            assert_eq!(skipped(&by_its_own_switch(asked, CLOCK, true)).0 & bit, 0, "{asked}: answered with it");
            assert_eq!(skipped(&by_its_own_switch(asked, CLOCK, true)).0, skipped(asked).0 & !bit, "{asked}: the others as they were asked for");
        }
    }

    #[test]
    fn any_other_fault_stays_a_crash() {
        for place in &PLACES {
            let (fault, ctx) = faulting(place);
            assert!(answer(place, BASE_AT, &fault, &mut { ctx }, there), "{:#x}", place.at);
            assert!(!answer(place, BASE_AT, &fault, &mut { ctx }, |_, _| false), "other code there");
            let refused = |change: &dyn Fn(&mut EXCEPTION_RECORD, &mut CONTEXT)| {
                let (mut fault, mut ctx) = faulting(place);
                change(&mut fault, &mut ctx);
                let before = (ctx.Rip, ctx.Rax, ctx.Rcx, ctx.Rdx, ctx.Rdi, ctx.R8);
                assert!(!answer(place, BASE_AT, &fault, &mut ctx, there), "{:#x}", place.at);
                assert_eq!(before, (ctx.Rip, ctx.Rax, ctx.Rcx, ctx.Rdx, ctx.Rdi, ctx.R8), "nothing changed");
            };
            refused(&|fault, _| fault.ExceptionFlags = 1);
            refused(&|fault, _| {
                fault.ExceptionCode = EXCEPTION_BREAKPOINT;
                fault.NumberParameters = 0;
            });
            refused(&|_, ctx| ctx.Rip += 1);
            refused(&|fault, _| fault.ExceptionInformation[0] = 1); // write instead of read
            match place.fault {
                Fault::Reads { register, .. } | Fault::ReadsEither { register, .. } => {
                    refused(&|fault, _| fault.ExceptionInformation[1] += 8);
                    refused(&|_, ctx| *register(ctx) += 0x1000);
                }
            }
        }
    }

    #[test]
    fn a_place_that_comes_back_without_end_is_given_up() {
        let start = Instant::now();
        assert!((0..MOST).all(|_| gets_on(usize::MAX, start)));
        assert!(!gets_on(usize::MAX, start));
        assert!(gets_on(usize::MAX, start + TIGHT), "one in a while is fine");
    }

    #[test]
    fn the_places_to_leave_alone_go_by_their_names() {
        assert_eq!(skipped(""), (0, vec![]));
        assert_eq!(skipped(" Ground, ,nothing"), (0b111, vec!["nothing"]));
        assert_eq!(skipped(" None "), (0, vec![]));
        let alone = |i: usize| ["collector", "helper"].contains(&PLACES[i].name);
        assert_eq!(skipped(LEFT_ALONE), ((0..PLACES.len()).filter(|&i| alone(i)).fold(0, |bits, i| bits | 1 << i), vec![]));
        assert!(PLACES.len() <= 64, "a bit each");
        for (i, place) in PLACES.iter().enumerate() {
            assert!(PLACES[..i].iter().all(|other| other.at != place.at), "{:#x} twice", place.at);
        }
    }

    #[test]
    fn one_log_line_is_emitted_per_triggered_place() {
        let mut counts = [0u64; PLACES.len()];
        let mut said = [0u64; PLACES.len()];
        let mut said_given_up = 0u64;
        assert!(collect_notices(&counts, &mut said, 0, &mut said_given_up).is_empty());
        counts[0] = 1;
        counts[3] = 2;
        let lines = collect_notices(&counts, &mut said, 0, &mut said_given_up);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("(ground, title+0x33ae9a0, 1 times)"));
        assert!(lines[1].contains("(nameless, title+0x20f36d9, 2 times)"));
        // Nothing new until counts rise.
        assert!(collect_notices(&counts, &mut said, 0, &mut said_given_up).is_empty());
        // After 8 reports, only doublings emit a line.
        counts[0] = 8;
        assert_eq!(collect_notices(&counts, &mut said, 0, &mut said_given_up).len(), 1);
        counts[0] = 15;
        assert!(collect_notices(&counts, &mut said, 0, &mut said_given_up).is_empty());
        counts[0] = 16;
        let lines = collect_notices(&counts, &mut said, 1, &mut said_given_up);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("16 times"));
        assert!(lines[1].contains("gave up 1 times"));
    }

    /// Against the player's own copy (`XIAOHU_NATIVE_GAME_DIR`): every place and continuation target
    /// matches its FNV-1a code hash and starts on an instruction boundary.
    #[test]
    fn the_places_are_the_titles() {
        let Some(file) = player_copy() else { return };
        for place in &PLACES {
            let mut on: Vec<usize> = match &place.answer {
                Answer::At(at, _) => vec![*at],
                Answer::ByAnswer(none, some) => vec![*none, *some],
                Answer::Instead(_) => vec![],
            };
            on.push(place.at);
            for (at, code) in place.code {
                let found = in_file(&file, *at, code.length()).unwrap();
                assert!(code.is(found), "{at:#x}");
                let decoder = iced_x86::Decoder::with_ip(64, found, *at as u64, iced_x86::DecoderOptions::NONE);
                let begins: Vec<usize> = decoder.into_iter().map(|i| i.ip() as usize).collect();
                on.retain(|on| !begins.contains(on));
            }
            assert!(on.is_empty(), "{on:#x?}");
        }
    }
}
