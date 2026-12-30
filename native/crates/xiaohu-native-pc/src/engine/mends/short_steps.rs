//! Movements with a per-frame least step follow shorter frames: on with
//! `XIAOHU_NATIVE_SHORT_STEPS=1` or `XIAOHU_NATIVE_OVER_60=1`, off by itself until verified in play. (Classic has the same as
//! `XIAOHU_SHORT_STEPS`.)
//!
//! Nine movements take the frame's length but never less than a 30th, 60th, 100th or 120th of a
//! second of it (`clamp(step, least, most)`), so in shorter frames they go too far: how people
//! turn, change pace and follow the ground (up to twice as fast at 120 fps), and people in water
//! (twice as fast at 60, four times at 120). The 18 instructions that read those five constants
//! are aimed at five numbers of ours, which hold the title's own value, or this frame's real
//! length where that is shorter than a 60th of a second. The frame's length is taken from the title's
//! timer without slow motion (`+0x22268F2`), so slow motion keeps its console least steps.
//!
//! **Up to 60 frames a second nothing changes at all**: a 60th is a console's shortest frame, and what
//! the title does there is right by definition, also in water, where 60 are twice as fast as 30. Above
//! 60 everything goes at the pace it has at 60 (the 30th for water shrinks with the frame: half of it
//! at 120). So whoever plays at 60 or below cannot see this.

use std::sync::atomic::{
    AtomicU32, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};

use xiaohu_native_loader::DetourError;

use super::{Mend, Site};

pub(super) const MEND: Mend = Mend {
    switch: "XIAOHU_NATIVE_SHORT_STEPS",
    by_itself: false,
    does: "movements with a least step follow shorter frames",
    sites: &SITES,
    place,
};

/// The timers' step: `(timer, seconds, scale, bounded)`.
const TIMER_STEP: usize = 0x222_6040;
/// The update's last timer step of a frame: the timer without slow motion.
const LAST_STEP: usize = 0x222_68F2;
const LAST_STEP_CALL: [u8; 5] = [0xE8, 0x49, 0xF7, 0xFF, 0xFF];
/// In a timer: the last step in seconds (`f32`).
const STEP_SECONDS: usize = 0xC;

/// The shortest frame followed. Some of the movements divide by their step.
const SHORTEST: f32 = 1.0 / 1000.0;

/// The shortest frame of a console. Longer ones have the title's own values.
const CONSOLES: f32 = 1.0 / 60.0;

/// One of the title's least steps: a time, and what the code multiplies it by.
struct Least {
    seconds: f32,
    times: f32,
}

impl Least {
    /// The value to use in a frame of `step` seconds: the title's own unless the frame is shorter than
    /// a console's (or its length is no length); then what gives the pace the title has at 60.
    fn within(&self, step: f32) -> f32 {
        let short = step.max(SHORTEST);
        let seconds = match () {
            () if !(step > 0.0 && step < CONSOLES) => self.seconds,
            () if self.seconds > CONSOLES => self.seconds * (short / CONSOLES),
            () => self.seconds.min(short),
        };
        seconds * self.times
    }

    const fn own_bytes(&self) -> [u8; 4] {
        (self.seconds * self.times).to_le_bytes()
    }
}

const LEASTS: [Least; 5] = [
    Least { seconds: 1.0 / 30.0, times: 1.0 },
    Least { seconds: 1.0 / 60.0, times: 1.0 },
    Least { seconds: 1.0 / 100.0, times: 1.0 },
    Least { seconds: 1.0 / 120.0, times: 1.0 },
    // The same 120th, already multiplied: compared with it, then ten of it used.
    Least { seconds: 1.0 / 120.0, times: 10.0 },
];

const CONST_RVAS: [usize; 5] = [0x615_B6B4, 0x615_9E10, 0x615_9EF4, 0x615_9BEC, 0x615_A234];
const CONST_BYTES: [[u8; 4]; 5] = [
    LEASTS[0].own_bytes(),
    LEASTS[1].own_bytes(),
    LEASTS[2].own_bytes(),
    LEASTS[3].own_bytes(),
    LEASTS[4].own_bytes(),
];

/// An instruction that reads one of the constants, and which one.
struct Read {
    rva: usize,
    code: &'static [u8],
    least: usize,
}

const fn read(rva: usize, code: &'static [u8], least: usize) -> Read {
    Read { rva, code, least }
}

const READS: [Read; 18] = [
    // People in water.
    read(0x088_EA1B, &[0xC5, 0x3A, 0xC2, 0x05, 0x90, 0xCC, 0x8C, 0x05, 0x01], 0),
    read(0x088_EA24, &[0xC4, 0x62, 0x79, 0x18, 0x25, 0x87, 0xCC, 0x8C, 0x05], 0),
    // An entity's own step, else the game's.
    read(0x0B7_4DF6, &[0xC4, 0xE2, 0x79, 0x18, 0x15, 0x11, 0x50, 0x5E, 0x05], 1),
    read(0x0B7_4E03, &[0xC5, 0xFA, 0xC2, 0x05, 0x04, 0x50, 0x5E, 0x05, 0x01], 1),
    read(0x124_21E0, &[0xC5, 0xB2, 0xC2, 0x0D, 0x27, 0x7C, 0xF1, 0x04, 0x01], 1),
    read(0x124_21E9, &[0xC4, 0xE2, 0x79, 0x18, 0x15, 0x1E, 0x7C, 0xF1, 0x04], 1),
    read(0x31E_5C7F, &[0xC5, 0xCA, 0xC2, 0x0D, 0x88, 0x41, 0xF7, 0x02, 0x01], 1),
    read(0x31E_5C88, &[0xC4, 0xE2, 0x79, 0x18, 0x15, 0x7F, 0x41, 0xF7, 0x02], 1),
    read(0x31E_69C7, &[0xC5, 0x82, 0xC2, 0x0D, 0x40, 0x34, 0xF7, 0x02, 0x01], 1),
    read(0x31E_69D0, &[0xC4, 0xE2, 0x79, 0x18, 0x15, 0x37, 0x34, 0xF7, 0x02], 1),
    read(0x199_03F9, &[0xC5, 0x72, 0x5F, 0x05, 0xF3, 0x9A, 0x7C, 0x04], 2),
    read(0x199_16EC, &[0xC5, 0xE2, 0x5F, 0x1D, 0x00, 0x88, 0x7C, 0x04], 2),
    read(0x083_3BA4, &[0xC4, 0xE2, 0x79, 0x18, 0x15, 0x3F, 0x60, 0x92, 0x05], 3),
    read(0x083_3BB9, &[0xC5, 0xFA, 0xC2, 0x05, 0x2A, 0x60, 0x92, 0x05, 0x01], 3),
    read(0x0F0_A7AD, &[0xC5, 0x42, 0xC2, 0x05, 0x36, 0xF4, 0x24, 0x05, 0x01], 3),
    read(0x0F0_A7B6, &[0xC4, 0x62, 0x79, 0x18, 0x25, 0x2D, 0xF4, 0x24, 0x05], 3),
    read(0x09E_5DAA, &[0xC5, 0xBA, 0xC2, 0x05, 0x39, 0x3E, 0x77, 0x05, 0x01], 3),
    read(0x09E_5DB3, &[0xC4, 0xE2, 0x79, 0x18, 0x0D, 0x78, 0x44, 0x77, 0x05], 4),
];

/// Every site checked before anything is written: the call, the 18 reads and the 5 constants.
static SITES: [Site; 24] = [
    (LAST_STEP, &LAST_STEP_CALL),
    (READS[0].rva, READS[0].code),
    (READS[1].rva, READS[1].code),
    (READS[2].rva, READS[2].code),
    (READS[3].rva, READS[3].code),
    (READS[4].rva, READS[4].code),
    (READS[5].rva, READS[5].code),
    (READS[6].rva, READS[6].code),
    (READS[7].rva, READS[7].code),
    (READS[8].rva, READS[8].code),
    (READS[9].rva, READS[9].code),
    (READS[10].rva, READS[10].code),
    (READS[11].rva, READS[11].code),
    (READS[12].rva, READS[12].code),
    (READS[13].rva, READS[13].code),
    (READS[14].rva, READS[14].code),
    (READS[15].rva, READS[15].code),
    (READS[16].rva, READS[16].code),
    (READS[17].rva, READS[17].code),
    (CONST_RVAS[0], &CONST_BYTES[0]),
    (CONST_RVAS[1], &CONST_BYTES[1]),
    (CONST_RVAS[2], &CONST_BYTES[2]),
    (CONST_RVAS[3], &CONST_BYTES[3]),
    (CONST_RVAS[4], &CONST_BYTES[4]),
];

impl Read {
    /// Where the 32-bit displacement stands: after a two- or three-byte VEX
    /// prefix, the opcode and its operand byte.
    fn field(&self) -> usize {
        if self.code[0] == 0xC4 { 5 } else { 4 }
    }

    /// The constant's place in the image.
    fn constant(&self) -> usize {
        let f = self.field();
        let away = i32::from_le_bytes([self.code[f], self.code[f + 1], self.code[f + 2], self.code[f + 3]]);
        (self.rva + self.code.len()).wrapping_add_signed(away as isize)
    }

    /// The same instruction, in an image at `base`, reading `data`.
    fn aimed(&self, base: usize, data: usize) -> Option<Vec<u8>> {
        let next = base.wrapping_add(self.rva).wrapping_add(self.code.len()) as i128;
        let away = i32::try_from(data as i128 - next).ok()?;
        let mut code = self.code.to_vec();
        let f = self.field();
        code[f..f + 4].copy_from_slice(&away.to_le_bytes());
        Some(code)
    }
}

/// The title's timer step, for [`last_step`].
static OWN_STEP: AtomicUsize = AtomicUsize::new(0);
/// The five numbers the reads are aimed at (0: they are not).
static LEASTS_AT: AtomicUsize = AtomicUsize::new(0);

/// Writes the least steps for a frame of `step` seconds.
///
/// # Safety
/// `at` is a block of [`LEASTS`]`.len()` aligned `f32` of ours.
unsafe fn hold(at: usize, step: f32) {
    for (n, least) in LEASTS.iter().enumerate() {
        // SAFETY: the caller's block; title threads read it meanwhile, one aligned number at a time.
        unsafe { AtomicU32::from_ptr((at as *mut u32).add(n)) }.store(least.within(step).to_bits(), Relaxed);
    }
}

/// In place of the update's last timer step: the step, then the frame's real length to the clamps.
///
/// # Safety
/// Called by the title there: `timer` is its timer, [`OWN_STEP`] its function.
unsafe extern "system" fn last_step(timer: *mut u8, seconds: f32, scale: f32, bounded: u8) {
    // SAFETY: the timer's fields are aligned `f32`, written by this thread alone; the function is
    // the title's own.
    unsafe {
        let own = std::mem::transmute::<usize, unsafe extern "system" fn(*mut u8, f32, f32, u8)>(OWN_STEP.load(Acquire));
        own(timer, seconds, scale, bounded);
        let at = LEASTS_AT.load(Acquire);
        if at != 0 {
            hold(at, timer.add(STEP_SECONDS).cast::<f32>().read_volatile());
        }
    }
}

/// Aims `reads` at numbers of ours, which hold the title's own values until
/// [`last_step`] tells of a shorter frame. All or none.
///
/// # Safety
/// `base` is the mapped title image (holding every read and its constant) before any title thread
/// executes.
unsafe fn aim(base: usize, reads: &[Read]) -> Result<(usize, Vec<Vec<u8>>), DetourError> {
    for r in reads {
        let at = base.wrapping_add(r.rva);
        // SAFETY: mapped code, by contract.
        if unsafe { std::slice::from_raw_parts(at as *const u8, r.code.len()) } != r.code {
            return Err(DetourError::OtherCode(at));
        }
        let own = LEASTS[r.least].own_bytes();
        let constant = base.wrapping_add(r.constant());
        // SAFETY: mapped read-only data of the image, by contract.
        if unsafe { std::slice::from_raw_parts(constant as *const u8, own.len()) } != own {
            return Err(DetourError::OtherCode(constant));
        }
    }
    let Some(first) = reads.first() else {
        return Err(DetourError::Length(0));
    };
    let at = xiaohu_native_loader::near_data(base.wrapping_add(first.rva), LEASTS.len() * size_of::<f32>())?;
    // SAFETY: the block just allocated, page aligned.
    unsafe { hold(at, f32::MAX) };
    let aimed: Option<Vec<Vec<u8>>> = reads.iter().map(|r| r.aimed(base, at + r.least * size_of::<f32>())).collect();
    let Some(aimed) = aimed else {
        return Err(DetourError::Reach(at));
    };
    for (n, (r, new)) in reads.iter().zip(&aimed).enumerate() {
        // SAFETY: checked above; the same instruction with another address; no title thread runs yet.
        if let Err(e) = unsafe { xiaohu_native_loader::patch(base.wrapping_add(r.rva), r.code, new) } {
            for (r, new) in reads.iter().zip(&aimed).take(n) {
                // SAFETY: rolling back to the title's own instruction.
                let _ = unsafe { xiaohu_native_loader::patch(base.wrapping_add(r.rva), new, r.code) };
            }
            return Err(e);
        }
    }
    Ok((at, aimed))
}

/// # Safety
/// [`Mend::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    // SAFETY: mapped retail image, sites checked; no title thread runs yet.
    let (at, aimed) = unsafe { aim(base, &READS) }?;
    OWN_STEP.store(base.wrapping_add(TIMER_STEP), Release);
    LEASTS_AT.store(at, Release);
    // SAFETY: a direct call of the timers' step, whose signature `last_step` has; no title thread runs yet.
    if let Err(e) = unsafe { xiaohu_native_loader::call_site(base.wrapping_add(LAST_STEP), &LAST_STEP_CALL, last_step as *const () as usize) } {
        LEASTS_AT.store(0, Release);
        for (r, new) in READS.iter().zip(&aimed) {
            // SAFETY: rolling back to the title's own instruction.
            let _ = unsafe { xiaohu_native_loader::patch(base.wrapping_add(r.rva), new, r.code) };
        }
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn constant_of(rva: usize, code: &[u8]) -> usize {
        let f = if code[0] == 0xC4 { 5 } else { 4 };
        let away = i32::from_le_bytes([code[f], code[f + 1], code[f + 2], code[f + 3]]);
        (rva + code.len()).wrapping_add_signed(away as isize)
    }

    #[test]
    fn a_least_step_is_the_titles_own_until_a_frame_is_shorter() {
        for least in &LEASTS {
            let own = least.seconds * least.times;
            // (A 50th is shorter than the 30th for water, and changes nothing: up to 60 frames all is as it was.)
            for step in [f32::MAX, 1.0, 1.0 / 15.0, 1.0 / 30.0, 1.0 / 50.0, 1.0 / 60.0, 0.0, -1.0, f32::NAN] {
                assert_eq!(least.within(step).to_bits(), own.to_bits(), "{step}");
            }
            // Above that each goes so far in a second as at 60: as many steps more as they are shorter.
            let at_60 = least.seconds.max(1.0 / 60.0) * 60.0;
            for rate in [121.0f32, 144.0, 240.0] {
                let a_second = least.within(1.0 / rate) / least.times * rate;
                assert!((a_second - at_60).abs() < 1.0e-4, "{rate}: {a_second}, at 60 {at_60}");
            }
            assert!((least.within(1.0e-6) - SHORTEST * at_60 * least.times).abs() < 1.0e-6);
        }
    }

    /// The displacements of the build reach the constants found there, each one's own, no two
    /// instructions overlap, and all sites are listed for pre-patch verification.
    #[test]
    fn the_reads_name_five_constants() {
        assert!(!MEND.by_itself);
        assert_eq!(SITES[0], (LAST_STEP, &LAST_STEP_CALL[..]));
        for (i, r) in READS.iter().enumerate() {
            assert_eq!(r.constant(), CONST_RVAS[r.least], "title+{:#x}", r.rva);
            assert_eq!(SITES[1 + i], (r.rva, r.code));
            let new = r.aimed(0, 0x900_0000).unwrap();
            let f = r.field();
            assert_eq!((&new[..f], &new[f + 4..]), (&r.code[..f], &r.code[f + 4..]), "only the address");
            assert_eq!(constant_of(r.rva, &new), 0x900_0000);
            assert!(READS.iter().all(|o| o.rva == r.rva || o.rva + o.code.len() <= r.rva || r.rva + r.code.len() <= o.rva));
        }
        for i in 0..LEASTS.len() {
            assert_eq!(SITES[19 + i], (CONST_RVAS[i], &CONST_BYTES[i][..]));
        }
        assert!(READS[0].aimed(0, 1 << 40).is_none());
        let end = LAST_STEP + LAST_STEP_CALL.len();
        let away = i32::from_le_bytes(LAST_STEP_CALL[1..].try_into().unwrap());
        assert_eq!(end.wrapping_add_signed(away as isize), TIMER_STEP);
    }

    /// The title's clamp to a 60th and a tenth of a second (title+0xb74dee),
    /// run before and after, and the hook that tells it the frame's length.
    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn an_aimed_clamp_follows_short_frames_and_keeps_long_ones() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree,
        };
        if !std::arch::is_x86_feature_detected!("avx") {
            return;
        }
        const CLAMP: [u8; 37] = [
            0xC5, 0xFA, 0x10, 0x0D, 0xF8, 0, 0, 0, // vmovss xmm1, [0x100]
            0xC4, 0xE2, 0x79, 0x18, 0x15, 0xF3, 0, 0, 0, // vbroadcastss xmm2, [0x104]
            0xC5, 0xF2, 0x5D, 0xC8, // vminss xmm1, xmm1, xmm0
            0xC5, 0xFA, 0xC2, 0x05, 0xE6, 0, 0, 0, 0x01, // vcmpltss xmm0, xmm0, [0x104]
            0xC4, 0xE3, 0x71, 0x4A, 0xC2, 0x00, // vblendvps xmm0, xmm1, xmm2, xmm0
            0xC3,
        ];
        const HERE: [Read; 2] = [
            read(0x08, &[0xC4, 0xE2, 0x79, 0x18, 0x15, 0xF3, 0, 0, 0], 1),
            read(0x15, &[0xC5, 0xFA, 0xC2, 0x05, 0xE6, 0, 0, 0, 0x01], 1),
        ];
        unsafe extern "system" fn own(timer: *mut u8, seconds: f32, scale: f32, _: u8) {
            // SAFETY: the test's eight words.
            unsafe {
                timer.add(STEP_SECONDS).cast::<f32>().write(seconds * scale);
            }
        }
        let least = 1f32 / 60.0;
        // SAFETY: private RWX page and words; the statics are used by this test alone.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as usize;
            assert_ne!(page, 0);
            std::ptr::copy_nonoverlapping(CLAMP.as_ptr(), page as *mut u8, CLAMP.len());
            let data = [0.1f32.to_bits(), least.to_bits()];
            std::ptr::copy_nonoverlapping(data.as_ptr(), (page + 0x100) as *mut u32, data.len());

            let clamp = std::mem::transmute::<usize, extern "system" fn(f32) -> f32>(page);
            assert_eq!([0.01, 1.0 / 30.0, 0.5].map(|step| clamp(step)), [least, 1.0 / 30.0, 0.1]);

            let wrong = [read(0x08, HERE[0].code, 1), read(0x15, &[0x90; 9], 1)];
            assert!(aim(page, &wrong).is_err());
            assert!(aim(page, &[read(0x08, HERE[0].code, 2)]).is_err(), "another constant");
            assert_eq!(std::slice::from_raw_parts(page as *const u8, CLAMP.len()), CLAMP, "a refusal writes nothing");

            let (at, _) = aim(page, &HERE).unwrap();
            assert_eq!([0.01, 1.0 / 30.0, 0.5].map(|step| clamp(step)), [least, 1.0 / 30.0, 0.1], "the title's own at first");
            OWN_STEP.store(own as *const () as usize, Release);
            LEASTS_AT.store(at, Release);
            let mut timer = [0u32; 8];
            for rate in [100.0f32, 144.0, 240.0] {
                last_step(timer.as_mut_ptr().cast(), 1.0 / rate, 1.0, 1);
                assert_eq!([1.0 / rate, 1.0 / 30.0, 0.5].map(|step| clamp(step)), [1.0 / rate, 1.0 / 30.0, 0.1]);
            }
            last_step(timer.as_mut_ptr().cast(), 1.0 / 30.0, 1.0, 1);
            assert_eq!(clamp(0.01), least, "a long frame has the title's own least step");
            LEASTS_AT.store(0, Release);
            OWN_STEP.store(0, Release);
            assert_ne!(VirtualFree(page as *mut _, 0, MEM_RELEASE), 0);
        }
    }
}
