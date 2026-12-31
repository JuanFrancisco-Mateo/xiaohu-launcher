use super::*;
use Rule::{Count, Power, Share, Step};

/// The places are the process's: one test at a time.
static ONE: Mutex<()> = Mutex::new(());

fn alone() -> std::sync::MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// After `frames` frames at `rate`.
fn after(rate: f64, frames: usize) -> Clock {
    let mut clock = Clock::new();
    (0..frames).for_each(|_| clock.add((1.0 / rate) as f32));
    clock
}

fn edits() -> impl Iterator<Item = (Rule, f32)> {
    ROWS.iter().flat_map(|row| row.edits).map(|&(_, rule, number)| (rule, number))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

// ---- The table -----------------------------------------------------------------------------------------------------------------------------

#[test]
fn each_place_has_a_word_of_its_own_and_lies_in_its_function() {
    assert_eq!(ROWS.len(), 38);
    assert!(first(ROWS, ROWS.len()) <= PLACES.len(), "a number is one byte");
    for (n, row) in ROWS.iter().enumerate() {
        let (start, len) = row.function;
        assert!(!row.word.is_empty() && row.word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'), "{}", row.word);
        assert!(ROWS[..n].iter().all(|other| other.word != row.word), "{}", row.word);
        assert!(row.word.starts_with(&format!("{:04x}-", row.script >> 16)), "{}", row.word);
        assert!(start + len <= row.code_len && !row.edits.is_empty());
        assert!(row.digest.len() == 64 && row.digest.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        let mut free = start;
        for &(at, rule, number) in row.edits {
            assert!(at >= free, "{}: +{at:#x} meets the one before", row.word);
            free = at + Instruction::own(rule, number).len;
            // What the rule is made for, and what the clock remembers.
            assert!(match rule {
                Count => (1.0..=500.0).contains(&number) && number.fract() == 0.0,
                Step => number > 0.0 && number < 1.0,
                Share | Power => number > 0.0 && number < 1.0,
            });
        }
        assert!(free <= start + len, "{}", row.word);
        // Two functions of one script never meet.
        assert!(ROWS[..n].iter().filter(|other| other.script == row.script).all(|other| {
            let (theirs, long) = other.function;
            other.code_len == row.code_len && (theirs + long <= start || start + len <= theirs)
        }));
    }
}

#[test]
fn an_instruction_is_written_as_the_game_has_it() {
    // By the bytes that stand in the scripts, as EngineHook's table has them.
    for (rule, number, bytes) in [
        (Count, 10.0, "b93e77"),
        (Count, 100.0, "b93ef1"),
        (Count, 180.0, "b93e81"),
        (Count, 500.0, "f6c2c1f1a7b6"),
        (Step, 0.001, "f6c24e8e0854"),
        (Step, 0.3, "f6c247c9fac0"),
        (Share, 0.025, "f6c264e8db1a"),
        (Share, 0.125, "f6c28594a7c0"),
        (Power, 0.8, "f6c264e85b6d"),
    ] {
        assert_eq!(hex(Instruction::own(rule, number).bytes()), bytes, "{number}");
    }
    assert_eq!(hex(Instruction::own(Count, 10.0).ours(0).bytes()), "e85e85");
    assert_eq!(hex(Instruction::own(Count, 10.0).ours(17).bytes()), "e85e30");
    assert_eq!(hex(Instruction::own(Step, 0.001).ours(3).bytes()), "ef4daa94a7b6");
    // The kinds, by the title's own reckoning.
    let kind = |bytes: [u8; 2]| usize::from(u16::from_le_bytes(bytes).wrapping_mul(0x3315));
    assert_eq!([PUTS_BYTE, PUTS_32, OURS_3, OURS_6].map(kind), [45, 46, TAKEN[0].0, TAKEN[1].0]);
}

#[test]
fn the_code_names_what_the_places_say() {
    let reaches = |site: usize, end: usize| {
        let (at, code) = SITES[site];
        at + end + i32::from_le_bytes(code[end - 4..end].try_into().unwrap()) as usize
    };
    assert_eq!([(0, 5), (1, 8), (3, 7), (6, 10), (10, 6), (11, 7)].map(|(site, end)| reaches(site, end)), [UPDATE, READY, TABLE, 0x3DE_929F, TIMER_STEP, TIMER_FRAMES - 4]);
    assert!(!MEND.by_itself);
}

// ---- The clock -----------------------------------------------------------------------------------------------------------------------------

#[test]
fn at_30_frames_a_second_or_fewer_every_number_is_the_scripts_own() {
    let own = |clock: &Clock, what: &str| {
        assert!(!clock.fast(), "{what}");
        for (rule, number) in edits() {
            assert_eq!(rule.now(number, clock), rule.own(number), "{number} {what}");
        }
    };
    for rate in [15.0, 20.0, 24.0, 29.95, 30.0, 30.05, 31.0] {
        for frames in [0, 1, 7, 600, 20_000] {
            own(&after(rate, frames), &format!("at {rate} after {frames}"));
        }
    }
    // A limit of 30 that wavers, as on a PC: every other frame a quarter too long, the next one as much too short.
    let mut clock = Clock::new();
    for n in 0..5000 {
        clock.add(if n % 2 == 0 { 1.25 / 30.0 } else { 0.75 / 30.0 });
        own(&clock, "wavering");
    }
}

#[test]
fn a_wait_takes_as_long_at_every_rate() {
    for (rate, ten, long) in [(40.0, 13, 667), (60.0, 20, 1000), (90.0, 30, 1500), (120.0, 40, 2000), (240.0, 80, 4000)] {
        let clock = after(rate, 9000);
        assert_eq!([10.0, 500.0].map(|number| Count.now(number, &clock)), [ten, long], "{rate}");
    }
}

#[test]
fn a_wait_is_never_shorter_than_the_scripts_own_and_always_ends() {
    // All rates mixed, long frames among them: the limit stays between what the script has and what 480 a second would need.
    let mut clock = Clock::new();
    for n in 0..60_000u32 {
        clock.add([1.0 / 144.0, 1.0 / 60.0, 1.0 / 15.0, 1.0 / 30.0, 1.0 / 480.0][(n / 97 + n * n % 7) as usize % 5]);
        let limit = Count.now(50.0, &clock);
        assert!((50..=800).contains(&limit), "{n}: {limit}");
    }
}

#[test]
fn steps_and_shares_come_to_the_same_in_a_second() {
    for rate in [40.0f64, 60.0, 120.0, 240.0] {
        let clock = after(rate, 100);
        let of = |rule: Rule, number| f64::from(f32::from_bits(rule.now(number, &clock)));
        let (mut sum, mut left, mut speed) = (0.0, 1.0, 1.0);
        for _ in 0..rate as usize {
            sum += of(Step, 0.03);
            left *= 1.0 - of(Share, 0.125);
            speed *= of(Power, 0.8);
        }
        assert!((sum - 0.9).abs() < 1e-3, "{rate}: {sum}");
        assert!((left / 0.875f64.powi(30) - 1.0).abs() < 5e-3, "{rate}: {left}");
        assert!((speed / 0.8f64.powi(30) - 1.0).abs() < 1e-2, "{rate}: {speed}");
    }
}

#[test]
fn no_update_does_more_than_the_script_meant() {
    let mut clock = after(120.0, 500);
    clock.add(1.0 / 15.0);
    assert!(clock.fast());
    for (rule, number) in edits().filter(|edit| edit.0 != Count) {
        assert_eq!(rule.now(number, &clock), rule.own(number));
    }
    // What is no frame is left out.
    let before = Count.now(100.0, &clock);
    [0.0, -1.0, f32::NAN, f32::INFINITY, 1.0].into_iter().for_each(|step| clock.add(step));
    assert_eq!(Count.now(100.0, &clock), before);
}

// ---- A script ------------------------------------------------------------------------------------------------------------------------------

const SCRIPT: u32 = 0x1234_5678;

/// A script made up here, with one wait and one share in a function, and its row.
fn script() -> (Vec<u8>, Vec<Row>) {
    static EDITS: [(usize, Rule, f32); 2] = [(0x110, Count, 10.0), (0x120, Share, 0.025)];
    let mut code: Vec<u8> = (0..0x400).map(|n| (n * 7 + n / 256) as u8).collect();
    for &(at, rule, number) in &EDITS {
        let own = Instruction::own(rule, number);
        code[at..at + own.len].copy_from_slice(own.bytes());
    }
    let digest = blake3::hash(&code[0x100..0x140]).to_hex().to_string().leak();
    let row = Row { word: "test", script: SCRIPT, code_len: code.len(), function: (0x100, 0x40), digest, edits: &EDITS };
    (code, vec![row])
}

fn free_places() {
    for place in &PLACES {
        place.at.iter().for_each(|at| at.store(0, Relaxed));
        place.value.store(0, Relaxed);
        place.reads.store(0, Relaxed);
    }
}

#[test]
fn a_row_changes_its_instructions_alone_and_only_once() {
    let _alone = alone();
    free_places();
    let (own, rows) = script();
    let mut code = own.clone();
    assert_eq!(apply(&rows[0], 7, &mut code), Ok(()));
    let mut want = own.clone();
    want[0x110..0x113].copy_from_slice(Instruction::own(Count, 10.0).ours(7).bytes());
    want[0x120..0x126].copy_from_slice(Instruction::own(Share, 0.025).ours(8).bytes());
    assert_eq!(code, want);
    let at = code.as_ptr() as usize;
    assert_eq!([7, 8].map(|n: usize| PLACES[n].at[0].load(Relaxed)), [at + 0x112, at + 0x122]);
    assert_eq!([7, 8].map(|n: usize| PLACES[n].value.load(Relaxed)), [10, 0.025f32.to_bits()]);
    assert!(apply(&rows[0], 7, &mut code).is_err());
    assert_eq!(code, want);
    // Loaded again somewhere else: both are known.
    let mut again = own;
    assert_eq!(apply(&rows[0], 7, &mut again), Ok(()));
    assert_eq!([0, 1].map(|n: usize| PLACES[7].at[n].load(Relaxed)), [again.as_ptr() as usize + 0x112, at + 0x112]);
    free_places();
}

#[test]
fn a_script_of_a_mod_is_left_alone() {
    let _alone = alone();
    free_places();
    let (own, rows) = script();
    let mut in_function = own.clone();
    in_function[0x13F] ^= 1;
    let mut longer = own.clone();
    longer.push(0);
    for other in [in_function, longer, own[..0x20].to_vec(), Vec::new()] {
        let mut code = other.clone();
        assert!(apply(&rows[0], 0, &mut code).is_err());
        assert_eq!(code, other);
        assert_eq!(PLACES[0].at[0].load(Relaxed), 0);
    }
    // Changed elsewhere, it is still the function that is known.
    let mut elsewhere = own;
    elsewhere[0x300] ^= 1;
    assert_eq!(apply(&rows[0], 0, &mut elsewhere), Ok(()));
    free_places();
}

#[test]
fn a_program_says_which_script_it_is_and_where_its_code_lies() {
    let _alone = alone();
    free_places();
    let (own, rows) = script();
    let mut run = |number: u32, len: usize, code: *mut u8, wanted: bool| {
        let mut program = [0u64; 0x28];
        program[NUMBER / 8] = u64::from(number);
        program[CODE / 8] = code as u64;
        // (What lies behind the length is something else.)
        program[CODE_LEN / 8] = 0xFFFF_FFFF_0000_0000 | len as u64;
        let mut said = Vec::new();
        // SAFETY: a program made up here, whose code is this test's own, or none.
        unsafe { correct(program.as_mut_ptr().cast(), &rows, |_| wanted, |_, outcome| said.push(outcome.is_ok())) };
        said
    };
    let mut code = own.clone();
    assert!(run(SCRIPT + 1, code.len(), code.as_mut_ptr(), true).is_empty());
    assert!(run(SCRIPT, code.len(), code.as_mut_ptr(), false).is_empty());
    assert_eq!(run(SCRIPT, code.len() - 1, code.as_mut_ptr(), true), [false]);
    assert_eq!(run(SCRIPT, code.len(), std::ptr::null_mut(), true), [false]);
    assert_eq!(code, own);
    assert_eq!(run(SCRIPT, code.len(), code.as_mut_ptr(), true), [true]);
    assert_ne!(code, own);
    free_places();
}

// ---- The instructions ----------------------------------------------------------------------------------------------------------------------

/// Goes into one of ours as the title's machine does: a jump, with `rsi`, what the instruction names at `[rsp+30h]`, and `r13`. Where it goes on, and what
/// the title has there itself, both lead back here; the answer is 1 or 2.
#[cfg(windows)]
#[unsafe(naked)]
unsafe extern "system" fn machine(_ours: usize, _names: u64, _end: *mut *mut u64, _at: usize) -> u64 {
    core::arch::naked_asm!(
        "push r13",
        "push rsi",
        "sub rsp, 0x48",
        "mov qword ptr [rsp + 0x30], rdx",
        "mov r13, r8",
        "mov rsi, r9",
        "lea rax, [rip + 2f]",
        "mov qword ptr [rip + {go_on}], rax",
        "mov qword ptr [rip + {go_on} + 8], rax",
        "lea rax, [rip + 3f]",
        "mov qword ptr [rip + {title}], rax",
        "mov qword ptr [rip + {title} + 8], rax",
        "jmp rcx",
        "2:",
        "mov eax, 1",
        "jmp 4f",
        "3:",
        "mov eax, 2",
        "4:",
        "add rsp, 0x48",
        "pop rsi",
        "pop r13",
        "ret",
        go_on = sym GO_ON,
        title = sym TITLES,
    )
}

#[cfg(windows)]
#[test]
fn our_instructions_answer_at_our_places_alone() {
    let _alone = alone();
    free_places();
    const FULL: u64 = 0xAAAA_AAAA_AAAA_AAAA;
    let place = &PLACES[250];
    place.value.store(0x8123_4567, Relaxed);
    place.at[0].store(0x5000, Relaxed);
    place.at[1].store(0x7000, Relaxed);
    let run = |ours: unsafe extern "system" fn(), at: usize| {
        let mut stack = [FULL; 4];
        let start = &raw mut stack[1];
        let mut end = start;
        // SAFETY: as the title's machine goes there; behind the byte that is named are those of the next instructions.
        let way = unsafe { machine(ours as *const () as usize, 0xFFFF_FFFF_FFFF_FF00 | 250, &mut end, at) };
        // SAFETY: both point into `stack`.
        (way, stack, unsafe { end.offset_from(start) })
    };
    for at in [0x5000, 0x7000] {
        assert_eq!(run(load_3, at), (1, [FULL, 0x8123_4567, FULL, FULL], 1), "64 bits, and the stack grows");
        assert_eq!(run(load_6, at), (1, [FULL, 0xAAAA_AAAA_8123_4567, FULL, FULL], 0), "32 bits; the title moves the stack's end");
    }
    assert_eq!(place.reads.load(Relaxed), 4);
    // Some other script's instruction of that kind: the title does what it always did.
    for at in [0x5001, 0x6000] {
        assert_eq!(run(load_3, at), (2, [FULL; 4], 0));
        assert_eq!(run(load_6, at), (2, [FULL; 4], 0));
    }
    assert_eq!(place.reads.load(Relaxed), 4);
    free_places();
}

// ---- A frame, and the title ----------------------------------------------------------------------------------------------------------------

#[test]
fn a_frame_gives_the_places_in_use_their_numbers_once() {
    let _alone = alone();
    free_places();
    let (mut code, rows) = script();
    let mut going = Going::new();
    going.frame(&rows, 1, 1.0 / 60.0);
    assert_eq!(PLACES[0].value.load(Relaxed), 0, "its script is not loaded");
    apply(&rows[0], 0, &mut code).unwrap();
    (2..400).for_each(|n| going.frame(&rows, n, 1.0 / 60.0));
    let values = || [0, 1].map(|n: usize| PLACES[n].value.load(Relaxed));
    let [wait, share] = values();
    assert_eq!(wait, 20);
    assert!((f64::from(f32::from_bits(share)) - (1.0 - 0.975f64.sqrt())).abs() < 1e-6);
    // The timer stands: paused.
    (0..100).for_each(|_| going.frame(&rows, 399, 1.0 / 15.0));
    assert_eq!(values(), [wait, share]);
    // A limit of 30 from now on.
    (400..500).for_each(|n| going.frame(&rows, n, 1.0 / 30.0));
    assert_eq!(values(), [10, 0.025f32.to_bits()]);
    free_places();
}

#[test]
fn the_log_has_how_often_a_place_was_read() {
    let mut reads = Reads::default();
    assert!((0..1000).all(|_| reads.frame(0).is_none()), "never read");
    // Forty frames, one of them left out and one with two.
    let said: Vec<_> = (0..40).map(|n| match n { 7 => 0, 9 => 2, _ => 1 }).chain([0; 500]).filter_map(|many| reads.frame(many)).collect();
    assert_eq!(said, [(39, 40, 2)]);
    // One that never is quiet; and not for ever.
    let said: Vec<_> = (0..LONG * 9).filter_map(|_| reads.frame(1)).collect();
    assert_eq!(said, [(LONG, LONG, 1); 2]);
}

#[test]
fn a_word_leaves_out_one_place() {
    for out in ROWS {
        let said = format!("nothing, {} ", out.word.to_uppercase());
        assert!(ROWS.iter().all(|row| wanted(&said, row.word) == (row.word != out.word)));
        assert_eq!(unknown(&said), ["nothing"]);
    }
    assert!(ROWS.iter().all(|row| wanted("", row.word)) && unknown("").is_empty());
}

#[cfg(windows)]
#[test]
fn it_goes_in_where_the_title_is_as_known() {
    use crate::engine::title_ends::tests::Image;
    let _alone = alone();
    // The pointers of the table are where the title is mapped, which is known only then. (The last site lies far off, and is only read.)
    let pointers = TAKEN.map(|(kind, _)| (TABLE + 8 * kind, [0u8; 8]));
    let more: Vec<(usize, &[u8])> = SITES[1..10].iter().chain(&SITES[..1]).copied().chain(pointers.iter().map(|(at, zero)| (*at, &zero[..]))).collect();
    let image = Image::of(&[], &more);
    let read = |at: usize| {
        // SAFETY: inside the image.
        unsafe { (image.at(at) as *const usize).read_unaligned() }
    };
    let (update_call, ready_call) = (read(UPDATE_CALL), read(READY_CALL));
    // SAFETY: the memory of this test; nothing runs in it.
    assert!(unsafe { place(image.base) }.is_err(), "a table with other pointers");
    assert_eq!((read(UPDATE_CALL), read(READY_CALL)), (update_call, ready_call));
    for (kind, title) in TAKEN {
        // SAFETY: as above.
        unsafe { (image.at(TABLE + 8 * kind) as *mut usize).write_unaligned(image.at(title)) };
    }
    // SAFETY: as above.
    unsafe { place(image.base) }.expect("placed");
    assert_eq!(TAKEN.map(|(kind, _)| read(TABLE + 8 * kind)), [load_3 as *const () as usize, load_6 as *const () as usize]);
    assert!(read(UPDATE_CALL) != update_call && read(READY_CALL) != ready_call);
    assert_eq!([0, 1].map(|n: usize| GO_ON[n].load(Relaxed)), [image.at(AFTER_3), image.at(AFTER_6)]);
    assert_eq!([0, 1].map(|n: usize| TITLES[n].load(Relaxed)), TAKEN.map(|(_, title)| image.at(title)));
}
/// Runs a script at `code` as the title does, from [`AFTER_3`] on (as if an instruction of 3 bytes had just been done), until its kind 2, whose pointer
/// `leave` is.
#[cfg(windows)]
#[unsafe(naked)]
unsafe extern "system" fn run_script(_after_3: usize, _code: usize, _end: *mut *mut u64, _table: usize, _leave: *mut usize) {
    core::arch::naked_asm!(
        "push rbx",
        "push rsi",
        "push r12",
        "push r13",
        "push r15",
        "sub rsp, 0x60",
        "vmovups xmmword ptr [rsp + 0x40], xmm6",
        "mov r10, qword ptr [rsp + 0xb0]",
        "lea rax, [rip + 2f]",
        "mov qword ptr [r10], rax",
        "mov eax, 0x6d006d",
        "vmovd xmm6, eax",
        "vpshufd xmm6, xmm6, 0",
        "lea rsi, [rdx - 1]",
        "mov r13, r8",
        "mov r12, r9",
        "jmp rcx",
        "2:",
        "vmovups xmm6, xmmword ptr [rsp + 0x40]",
        "add rsp, 0x60",
        "pop r15",
        "pop r13",
        "pop r12",
        "pop rsi",
        "pop rbx",
        "ret",
    )
}

/// The title's own machine, as far as these instructions need it, runs a script before and after.
#[cfg(windows)]
#[test]
#[rustfmt::skip]
fn the_titles_machine_runs_a_script_with_ours_in_it() {
    use crate::engine::title_ends::tests::Image;
    if !std::arch::is_x86_feature_detected!("avx") {
        return;
    }
    let _alone = alone();
    free_places();
    // From one instruction to the next, whole.
    const NEXT: [u8; 66] = [
        0xC5, 0xFB, 0x10, 0x46, 0x03, 0x49, 0x89, 0xF7, 0x48, 0xFF, 0xC6, 0x49, 0x83, 0xC7, 0x03, 0xC5, 0xF9, 0xEF, 0x05, 0x8D, 0x68, 0x39,
        0x02, 0xC4, 0xE2, 0x79, 0x30, 0xC0, 0xC5, 0xF9, 0xD5, 0xC6, 0xC4, 0xE2, 0x79, 0x00, 0x05, 0xFB, 0x9F, 0x37, 0x02, 0xC5, 0xF9, 0xD6,
        0x44, 0x24, 0x30, 0x0F, 0xB7, 0x06, 0x4C, 0x89, 0xFE, 0x69, 0xC0, 0x15, 0x33, 0x00, 0x00, 0x0F, 0xB7, 0xD8, 0x41, 0xFF, 0x24, 0xDC,
    ];
    const PUT_BYTE: (usize, [u8; 22]) = (0x3DE_5430, [
        0x0F, 0xB6, 0x44, 0x24, 0x30, 0x49, 0x8B, 0x4D, 0x00, 0x48, 0x89, 0x01, 0x49, 0x83, 0x45, 0x00, 0x08, 0xE9, 0xF6, 0xD1, 0xFF, 0xFF,
    ]);
    const PUT_32: (usize, [u8; 15]) = (0x3DE_441A, [0x8B, 0x44, 0x24, 0x30, 0x49, 0x8B, 0x4D, 0x00, 0x89, 0x01, 0xE9, 0x8E, 0x2B, 0x00, 0x00]);
    let key = [0x85, 0x94, 0xA7, 0xB6, 0xC1, 0xD0, 0xE3, 0xF2, 0, 0, 0, 0, 0, 0, 0, 0];
    let every_other = [0, 2, 4, 6, 8, 10, 12, 14, 0, 0, 0, 0, 0, 0, 0, 0];
    let pointers = [0u8; 8 * 530];
    let image = Image::of(&[], &[
        SITES[0], SITES[1], (AFTER_3, &NEXT), SITES[6], SITES[7], (0x3DE_92AF, &[0xE9, 0x97, 0x93, 0xFF, 0xFF]), (PUT_BYTE.0, &PUT_BYTE.1), (PUT_32.0, &PUT_32.1),
        (0x617_8EE0, &key), (0x615_C660, &every_other), (TABLE, &pointers),
    ]);
    let pointer = |kind: usize| image.at(TABLE + 8 * kind) as *mut usize;
    for (kind, to) in [(45, PUT_BYTE.0), (46, PUT_32.0), TAKEN[0], TAKEN[1]] {
        // SAFETY: inside the image.
        unsafe { pointer(kind).write_unaligned(image.at(to)) };
    }
    // SAFETY: the title's code stands there, and nothing runs it now.
    unsafe { place(image.base) }.expect("placed");

    // Ten, a fortieth, and the end.
    static EDITS: [(usize, Rule, f32); 2] = [(0x100, Count, 10.0), (0x103, Share, 0.025)];
    let mut code = vec![0u8; 0x200];
    code[0x100..0x103].copy_from_slice(Instruction::own(Count, 10.0).bytes());
    code[0x103..0x109].copy_from_slice(Instruction::own(Share, 0.025).bytes());
    code[0x109..0x10B].copy_from_slice(&[0x7A, 0x08]);
    let digest = blake3::hash(&code[0x100..0x140]).to_hex().to_string().leak();
    let row = Row { word: "test", script: SCRIPT, code_len: code.len(), function: (0x100, 0x40), digest, edits: &EDITS };
    let run = |code: &[u8]| {
        let mut stack = [0u64; 4];
        let mut end = &raw mut stack[0];
        // SAFETY: the title's instructions and ours, with a stack of a script's that has room for the two numbers.
        unsafe { run_script(image.at(AFTER_3), code.as_ptr() as usize + 0x100, &mut end, image.at(TABLE), pointer(2)) };
        // SAFETY: both point into `stack`.
        (stack, unsafe { end.offset_from(&raw const stack[0]) })
    };
    let own = [10, u64::from(0.025f32.to_bits()), 0, 0];
    assert_eq!(run(&code), (own, 2));
    apply(&row, 40, &mut code).unwrap();
    assert_eq!(run(&code), (own, 2), "until the first frame");
    PLACES[40].value.store(300, Relaxed);
    PLACES[41].value.store(0.0125f32.to_bits(), Relaxed);
    assert_eq!(run(&code), ([300, u64::from(0.0125f32.to_bits()), 0, 0], 2));
    assert_eq!([40, 41].map(|n: usize| PLACES[n].reads.load(Relaxed)), [2, 2]);
    free_places();
}