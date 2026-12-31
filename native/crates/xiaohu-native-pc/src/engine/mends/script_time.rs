//! Scripts that count their own updates, at more than 30 frames a second: asked for with `XIAOHU_NATIVE_SCRIPT_TIME=1`, off by itself until it was tried
//! in play. `XIAOHU_NATIVE_SCRIPT_TIME_WITHOUT=<word>,<word>` leaves single places as they are ([`places::ROWS`] has the words).
//!
//! The title runs each script once a frame, and its scripts were made at 30 a second. One that counts to 10 waits a third of a second there and a
//! sixth at 60; one that goes a fortieth of the way with each update gets there in half the time.
//!
//! **How a place is found.** The title unpacks a script and readies it with one call (`+0x2994ACF`), before anything can run it. After that call the
//! script's number is looked up in [`places::ROWS`]. Its length, a sum over the whole function and the very instructions must be the ones known. If
//! not, as with a mod's own script or another version of the game, that place is left alone and the log says so. The script is changed in memory alone.
//!
//! **What is changed.** The title goes from one instruction of a script to the next by a table of 530 pointers. The instruction that puts a fixed number
//! on the stack becomes one of the same length that puts there a number of ours, chosen anew in every frame ([`clock`]). Two of the 530 lead to
//! [`load_3`] and [`load_6`] for that. They go by the instruction's own address: anywhere else than at our places they do what the title has there,
//! so it does not matter whether some script uses those two itself.
//!
//! **At 30 frames a second or fewer** every number is the script's own.
//!
//! Whether a place really runs once in every update cannot be seen without the game. So each says in the log how often it was read
//! ("script time: .. read in 40 of 40 frames, once at the most").
//!
//! From **EngineHook** 3.3 by SavageCore and the EngineHook contributors (`script_fixes`, GPL-3.0-or-later): the finding, the two calls, the way through the
//! table, the places and the rules. Read again in the title here and written anew; the look at the address, the least and the log of the reads are ours.

mod clock;
mod places;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

use xiaohu_native_loader::DetourError;

use super::{Mend, Site};
use clock::{Clock, Rule};
use places::{ROWS, Row};

pub(super) const MEND: Mend = Mend {
    switch: "XIAOHU_NATIVE_SCRIPT_TIME",
    by_itself: false,
    does: "scripts that count their updates take as long above 30 frames a second as at 30",
    sites: &SITES,
    place,
};
const WITHOUT: &str = "XIAOHU_NATIVE_SCRIPT_TIME_WITHOUT";

/// The one call that runs all scripts for a frame, and what it calls.
const UPDATE_CALL: usize = 0x29E_D097;
const UPDATE_CALL_CODE: [u8; 5] = [0xE8, 0x74, 0xF0, 0x3F, 0x01];
const UPDATE: usize = 0x3DE_C110;
/// The one call that readies a script just unpacked, and what it calls: `(program, context) -> program`.
const READY_CALL: usize = 0x299_4ACF;
const READY_CALL_CODE: [u8; 5] = [0xE8, 0xEC, 0x46, 0x47, 0x01];
const READY: usize = 0x3E0_91C0;
/// Of a program: its number (`u32`), its code, and the code's length (`u32`).
const NUMBER: usize = 0x10;
const CODE: usize = 0xE8;
const CODE_LEN: usize = 0xF8;

/// The table of what each kind of instruction does.
const TABLE: usize = 0x655_3900;
/// Kinds whose pointers are taken, of 3 and of 6 bytes, and what the title has there.
const TAKEN: [(usize, usize); 2] = [(264, 0x3DE_365D), (411, 0x3DE_3EC1)];
/// Where the title goes on after an instruction of 3 bytes, and of 6 (which moves the stack's end as well).
const AFTER_3: usize = 0x3DE_263C;
const AFTER_6: usize = 0x3DE_6FB7;

/// The timer that goes by real time and stands while the game is paused; slow motion does not change it. Its count of frames, and its last step.
const TIMER_FRAMES: usize = 0xA94_376C;
const TIMER_STEP: usize = 0xA94_3774;

#[rustfmt::skip]
static SITES: [Site; 12] = [
    (UPDATE_CALL, &UPDATE_CALL_CODE),
    (READY_CALL - 3, &[0x48, 0x89, 0xF9, 0xE8, 0xEC, 0x46, 0x47, 0x01]),        // mov rcx, rdi; call
    // The start of the scripts' machine: lea rsi, [the first instruction + 2]; lea r12, [the table].
    (0x3DE_259C, &[0x48, 0x8D, 0x71, 0x02]),
    (0x3DE_25D7, &[0x4C, 0x8D, 0x25, 0x22, 0x13, 0x77, 0x02]),
    // After 3 bytes: vmovsd xmm0, [rsi+3]; mov r15, rsi; inc rsi; add r15, 3.
    (AFTER_3, &[0xC5, 0xFB, 0x10, 0x46, 0x03, 0x49, 0x89, 0xF7, 0x48, 0xFF, 0xC6, 0x49, 0x83, 0xC7, 0x03]),
    // To the next: movzx eax, word [rsi]; mov rsi, r15; imul eax, eax, 3315h; movzx ebx, ax; jmp [r12+rbx*8].
    (0x3DE_266B, &[0x0F, 0xB7, 0x06, 0x4C, 0x89, 0xFE, 0x69, 0xC0, 0x15, 0x33, 0x00, 0x00, 0x0F, 0xB7, 0xD8, 0x41, 0xFF, 0x24, 0xDC]),
    // After 6 bytes: add qword [r13], 8; jmp to: vmovsd xmm0, [rsi+6]; mov r15, rsi; add rsi, 4; add r15, 6.
    (AFTER_6, &[0x49, 0x83, 0x45, 0x00, 0x08, 0xE9, 0xDE, 0x22, 0x00, 0x00]),
    (0x3DE_929F, &[0xC5, 0xFB, 0x10, 0x46, 0x06, 0x49, 0x89, 0xF7, 0x48, 0x83, 0xC6, 0x04, 0x49, 0x83, 0xC7, 0x06]),
    // What the two taken do: neither asks for rax, rcx or the flags.
    (TAKEN[0].1, &[0x48, 0x8B, 0x45, 0x48, 0x49, 0x89, 0xF7, 0x48, 0x8B, 0x40, 0x18]),
    (TAKEN[1].1, &[0x0F, 0xB7, 0x44, 0x24, 0x30, 0x49, 0x8B, 0x4D, 0x00]),
    // The timer's step, and the timer when it is moved on: with no slow motion (xmm9 is 1), and only while the game is not paused.
    (0x014_12F0, &[0x8B, 0x2D, 0x7E, 0x24, 0x80, 0x0A]),
    (0x222_678A, &[0x48, 0x8D, 0x0D, 0xD7, 0xCF, 0x71, 0x08, 0xC5, 0xF8, 0x28, 0xCF, 0x41, 0xB1, 0x01, 0xC5, 0x78, 0x29, 0xCA]),
];

// ---- The instructions ----------------------------------------------------------------------------------------------------------------------

/// What an instruction names is written so: `(plain * 0x65) ^ KEY`, by its place behind the two bytes of the kind.
const KEY: [u8; 4] = [0x85, 0x94, 0xA7, 0xB6];
/// The kind that puts a byte on the stack, and the one that puts 32 bits there. (Two bytes; times 0x3315 they are the number in the table: 45 and 46.)
const PUTS_BYTE: [u8; 2] = [0xB9, 0x3E];
const PUTS_32: [u8; 2] = [0xF6, 0xC2];
/// The two taken.
const OURS_3: [u8; 2] = [0xE8, 0x5E];
const OURS_6: [u8; 2] = [0xEF, 0x4D];

/// An instruction of a script: 3 or 6 bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Instruction {
    bytes: [u8; 6],
    len: usize,
}

impl Instruction {
    fn of(kind: [u8; 2], plain: &[u8]) -> Self {
        let mut bytes = [0; 6];
        bytes[..2].copy_from_slice(&kind);
        for (n, plain) in plain.iter().enumerate() {
            bytes[2 + n] = plain.wrapping_mul(0x65) ^ KEY[n];
        }
        Self { bytes, len: 2 + plain.len() }
    }

    /// The script's own, that puts `number` on the stack.
    fn own(rule: Rule, number: f32) -> Self {
        let bits = rule.own(number);
        if rule == Rule::Count && bits <= 255 { Self::of(PUTS_BYTE, &[bits as u8]) } else { Self::of(PUTS_32, &bits.to_le_bytes()) }
    }

    /// Ours in its place, that puts there what the place `n` has.
    fn ours(self, n: u8) -> Self {
        if self.len == 3 { Self::of(OURS_3, &[n]) } else { Self::of(OURS_6, &[n, 0, 0, 0]) }
    }

    fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

/// A place of a script that is loaded, as the two instructions read it.
#[repr(C, align(32))]
struct Place {
    /// Two bytes into the instruction, where the title's register points then: of the script as it is loaded now, and as it was before that.
    at: [AtomicUsize; 2],
    value: AtomicU32,
    /// How often it was read since the last look.
    reads: AtomicU32,
}
const _: () = assert!(size_of::<Place>() == 32 && std::mem::offset_of!(Place, value) == 16 && std::mem::offset_of!(Place, reads) == 20);

/// Whatever number an instruction names, there is one.
static PLACES: [Place; 256] = [const { Place { at: [const { AtomicUsize::new(0) }; 2], value: AtomicU32::new(0), reads: AtomicU32::new(0) } }; 256];

/// Where the title goes on after ours, and what it does itself for the two kinds.
static GO_ON: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static TITLES: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

/// Kind 264. The title jumps here: `rsi` is two bytes into the instruction, what it names is at `[rsp+30h]`, `r13` leads to the stack's end; `rax`, `rcx`
/// and the flags are free.
///
/// # Safety
/// Only the title's machine for scripts jumps here, with [`GO_ON`] and [`TITLES`] set.
#[unsafe(naked)]
unsafe extern "system" fn load_3() {
    core::arch::naked_asm!(
        "movzx eax, byte ptr [rsp + 0x30]",
        "shl eax, 5",
        "lea rcx, [rip + {places}]",
        "add rcx, rax",
        "cmp qword ptr [rcx], rsi",
        "je 2f",
        "cmp qword ptr [rcx + 8], rsi",
        "jne 3f",
        "2:",
        "inc dword ptr [rcx + 20]",
        "mov eax, dword ptr [rcx + 16]",
        "mov rcx, qword ptr [r13]",
        "mov qword ptr [rcx], rax",
        "add qword ptr [r13], 8",
        "jmp qword ptr [rip + {go_on}]",
        "3:",
        "jmp qword ptr [rip + {title}]",
        places = sym PLACES,
        go_on = sym GO_ON,
        title = sym TITLES,
    )
}

/// Kind 411: the same with 32 bits, as the title puts them; the stack's end is moved where the title goes on.
///
/// # Safety
/// As [`load_3`].
#[unsafe(naked)]
unsafe extern "system" fn load_6() {
    core::arch::naked_asm!(
        "movzx eax, byte ptr [rsp + 0x30]",
        "shl eax, 5",
        "lea rcx, [rip + {places}]",
        "add rcx, rax",
        "cmp qword ptr [rcx], rsi",
        "je 2f",
        "cmp qword ptr [rcx + 8], rsi",
        "jne 3f",
        "2:",
        "inc dword ptr [rcx + 20]",
        "mov eax, dword ptr [rcx + 16]",
        "mov rcx, qword ptr [r13]",
        "mov dword ptr [rcx], eax",
        "jmp qword ptr [rip + {go_on} + 8]",
        "3:",
        "jmp qword ptr [rip + {title} + 8]",
        places = sym PLACES,
        go_on = sym GO_ON,
        title = sym TITLES,
    )
}

// ---- A script is loaded --------------------------------------------------------------------------------------------------------------------

/// By row: whether it is wanted, and whether the log has it already. (A script is loaded many times.)
static WANTED: [AtomicBool; ROWS.len()] = [const { AtomicBool::new(false) }; ROWS.len()];
static TOLD: [AtomicBool; ROWS.len()] = [const { AtomicBool::new(false) }; ROWS.len()];
static IN_PLACE: AtomicU32 = AtomicU32::new(0);
static READY_OF_TITLE: AtomicUsize = AtomicUsize::new(0);

/// The number of the first place of `rows[row]`: places are counted through all rows, wanted or not.
fn first(rows: &[Row], row: usize) -> usize {
    rows[..row].iter().map(|row| row.edits.len()).sum()
}

/// Changes `code`, the script `row` is of, whose places are numbered from `first` on. All of the row or, if the code is another, nothing.
fn apply(row: &Row, first: usize, code: &mut [u8]) -> Result<(), &'static str> {
    if code.len() != row.code_len {
        return Err("the script has another length");
    }
    let (start, len) = row.function;
    let sum = code.get(start..start + len).map(blake3::hash).ok_or("the script has no such function")?;
    if sum.to_hex().as_str() != row.digest {
        return Err("the function is another");
    }
    let own = |&(_, rule, number): &(usize, Rule, f32)| Instruction::own(rule, number);
    if !row.edits.iter().all(|edit| code.get(edit.0..).is_some_and(|code| code.starts_with(own(edit).bytes()))) {
        return Err("an instruction is another");
    }
    for (n, edit) in row.edits.iter().enumerate() {
        let n = first + n;
        let (at, rule, number) = *edit;
        let (place, ours) = (&PLACES[n], own(edit).ours(n as u8));
        let address = code.as_ptr() as usize + at + 2;
        let last = place.at[0].load(Relaxed);
        if last != address {
            if last == 0 {
                // (Until the next frame.)
                place.value.store(rule.own(number), Relaxed);
            }
            place.at[1].store(last, Relaxed);
            place.at[0].store(address, Relaxed);
        }
        code[at..at + ours.len].copy_from_slice(ours.bytes());
    }
    Ok(())
}

/// Corrects the script `program`, if `rows` have something for it and `wanted` says so.
///
/// # Safety
/// The title has just readied `program`, and nothing else uses it yet.
unsafe fn correct(program: *mut u8, rows: &[Row], wanted: impl Fn(usize) -> bool, mut said: impl FnMut(usize, Result<(), &'static str>)) {
    // SAFETY: a program's own fields, by contract, as the two below.
    let number = unsafe { program.add(NUMBER).cast::<u32>().read() };
    for (n, row) in rows.iter().enumerate().filter(|(n, row)| row.script == number && wanted(*n)) {
        // SAFETY: as above.
        let (code, len) = unsafe { (program.add(CODE).cast::<*mut u8>().read(), program.add(CODE_LEN).cast::<u32>().read() as usize) };
        if code.is_null() || len != row.code_len {
            said(n, Err("the script has another length"));
            continue;
        }
        // SAFETY: a script's code is one run of bytes that can be written, and nobody else has it yet.
        said(n, apply(row, first(rows, n), unsafe { std::slice::from_raw_parts_mut(code, len) }));
    }
}

/// In place of the title's call that readies a script.
///
/// # Safety
/// As the title's own, which [`READY_OF_TITLE`] is.
unsafe extern "system" fn ready(program: *mut u8, context: usize) -> *mut u8 {
    // SAFETY: the function this stands in for.
    let made = unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(*mut u8, usize) -> *mut u8>(READY_OF_TITLE.load(Relaxed))(program, context) };
    let said = |n: usize, outcome: Result<(), &'static str>| {
        if TOLD[n].swap(true, Relaxed) {
            return;
        }
        let Row { word, script, .. } = ROWS[n];
        match outcome {
            Ok(()) => {
                let (now, all) = (IN_PLACE.fetch_add(1, Relaxed) + 1, WANTED.iter().filter(|wanted| wanted.load(Relaxed)).count());
                tracing::info!("script time: {word} is in place (script {script:#010x}); {now} of {all} so far");
            }
            Err(why) => tracing::warn!("script time: {word} is left as it is in script {script:#010x}: {why} (a mod's, or another version)"),
        }
    };
    // SAFETY: the title hands the program out only after this call.
    unsafe { correct(program, ROWS, |n| WANTED[n].load(Relaxed), said) };
    made
}

// ---- A frame -------------------------------------------------------------------------------------------------------------------------------

/// How often a place was read, from the first time on until it is quiet.
#[derive(Clone, Copy, Default)]
struct Reads {
    /// Frames since then, those it was read in, and the most reads in one.
    since: u32,
    frames: u32,
    most: u32,
    quiet: u32,
    said: u32,
}

/// A place is quiet after so many frames without a read; and one that never is gets its line after so many.
const QUIET: u32 = 120;
const LONG: u32 = 900;
/// So many lines for a place.
const LINES: u32 = 3;

impl Reads {
    /// A frame with `reads`. What there is to say, if it is time: the frames it was read in, of how many, and the most in one.
    fn frame(&mut self, reads: u32) -> Option<(u32, u32, u32)> {
        if self.frames == 0 && reads == 0 {
            return None;
        }
        self.since += 1;
        self.quiet = if reads == 0 { self.quiet + 1 } else { 0 };
        self.frames += u32::from(reads != 0);
        self.most = self.most.max(reads);
        if self.quiet < QUIET && self.since < LONG {
            return None;
        }
        let line = (self.said < LINES).then_some((self.frames, self.since - self.quiet, self.most));
        *self = Self { said: self.said + 1, ..Self::default() };
        line
    }
}

/// What goes on from frame to frame.
struct Going {
    clock: Clock,
    /// The timer's count of frames at the last look.
    frame: Option<u32>,
    reads: Vec<Reads>,
}

static GOING: Mutex<Option<Going>> = Mutex::new(None);
static BASE: AtomicUsize = AtomicUsize::new(0);

impl Going {
    fn new() -> Self {
        Self { clock: Clock::new(), frame: None, reads: vec![Reads::default(); PLACES.len()] }
    }

    /// Before the scripts run: the numbers for this frame, the timer's `frame`-th, which moves the game on by `step`.
    fn frame(&mut self, rows: &[Row], frame: u32, step: f32) {
        // (Paused, the timer stands, and what runs then goes on with the numbers it had.)
        if self.frame.replace(frame) == Some(frame) {
            return;
        }
        self.clock.add(step);
        let edits = rows.iter().flat_map(|row| row.edits.iter().map(move |edit| (row, edit)));
        for (((row, &(at, rule, number)), place), reads) in edits.zip(&PLACES).zip(&mut self.reads) {
            if place.at[0].load(Relaxed) == 0 {
                continue;
            }
            let now = rule.now(number, &self.clock);
            let last = place.value.swap(now, Relaxed);
            let many = if place.reads.load(Relaxed) == 0 { 0 } else { place.reads.swap(0, Relaxed) };
            if let Some((read, of, most)) = reads.frame(many) {
                let last = if rule == Rule::Count { last as f32 } else { f32::from_bits(last) };
                let most = if most == 1 { "once".to_owned() } else { format!("{most} times") };
                let rate = if self.clock.fast() { "above 30 fps" } else { "at 30 fps or fewer" };
                tracing::info!("script time: {} (+{at:#x}) was read in {read} of {of} frames, {most} in one at the most; its number {number} was {last} ({rate})", row.word);
            }
        }
    }
}

/// In place of the title's call that runs all scripts.
///
/// # Safety
/// As the title's own.
unsafe extern "system" fn update(flag: u64) -> u64 {
    let base = BASE.load(Relaxed);
    // SAFETY: two numbers of the title's timer, by the code compared; the timers were moved on before this frame's scripts.
    let (frame, step) = unsafe { (((base + TIMER_FRAMES) as *const u32).read_volatile(), ((base + TIMER_STEP) as *const f32).read_volatile()) };
    GOING.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_with(Going::new).frame(ROWS, frame, step);
    // SAFETY: the function this stands in for, with what it was given.
    unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(u64) -> u64>(base + UPDATE)(flag) }
}

// ---- The switches --------------------------------------------------------------------------------------------------------------------------

/// Whether a row is wanted, by [`WITHOUT`]'s value.
fn wanted(without: &str, word: &str) -> bool {
    !without.split(',').any(|out| out.trim().eq_ignore_ascii_case(word))
}

/// The words of it that name no row: one written wrong does nothing, and nobody sees it.
fn unknown(without: &str) -> Vec<&str> {
    without.split(',').map(str::trim).filter(|out| !out.is_empty() && !ROWS.iter().any(|row| row.word.eq_ignore_ascii_case(out))).collect()
}

/// # Safety
/// [`Mend::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    let without = std::env::var(WITHOUT).unwrap_or_default();
    let without = without.trim().trim_matches('"');
    for word in unknown(without) {
        tracing::warn!("script time: {WITHOUT} names no place \"{word}\"");
    }
    for (row, on) in ROWS.iter().zip(&WANTED) {
        on.store(wanted(without, row.word), Relaxed);
    }
    let at = |rva: usize| base.wrapping_add(rva);
    BASE.store(base, Relaxed);
    READY_OF_TITLE.store(at(READY), Relaxed);
    for (n, after) in [AFTER_3, AFTER_6].into_iter().enumerate() {
        GO_ON[n].store(at(after), Relaxed);
        TITLES[n].store(at(TAKEN[n].1), Relaxed);
    }
    let ours = [load_3 as *const () as usize, load_6 as *const () as usize];
    // The call that readies scripts goes last. Without it no script is changed, and all before it does what the title did.
    // SAFETY: pointers of the title's table, compared by `patch`, and two direct calls just compared, of functions with the signatures of ours. Nothing of
    // the title runs yet, by contract.
    unsafe {
        for ((kind, title), ours) in TAKEN.into_iter().zip(ours) {
            xiaohu_native_loader::patch(at(TABLE + 8 * kind), &at(title).to_le_bytes(), &ours.to_le_bytes())?;
        }
        xiaohu_native_loader::call_site(at(UPDATE_CALL), &UPDATE_CALL_CODE, update as *const () as usize)?;
        xiaohu_native_loader::call_site(at(READY_CALL), &READY_CALL_CODE, ready as *const () as usize)?;
    }
    let on = WANTED.iter().filter(|on| on.load(Relaxed)).count();
    tracing::info!("script time: {on} of {} places wait for their scripts, which the game loads as it needs them ({WITHOUT}=<word>,<word> leaves some out)", ROWS.len());
    Ok(())
}

#[cfg(test)]
#[path = "script_time/tests.rs"]
mod tests;