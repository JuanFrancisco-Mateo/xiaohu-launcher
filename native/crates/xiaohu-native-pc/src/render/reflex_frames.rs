//! What NVIDIA's driver itself makes of our frames (`XIAOHU_NATIVE_REFLEX_FRAMES=1`, a tool, off by itself; `docs/PC_RENDER.md`, "Reflex").
//!
//! Its sleep before a tick is right only if it knows which work is which frame's. `NvAPI_D3D_GetLatency` says what it knows: of each of the last 64 frames when
//! our markers came, when it was given the first work, when that lay in the queue, and when the card was at it. With the log's regular lines that is added up
//! here. Work that came before the marker that is to stand in front of all of it says that the driver counts something for a frame that is not its, or that the
//! marker is in the wrong place.
use std::ffi::c_void;
use std::sync::OnceLock;

use super::driver_profile::Driver;

const SWITCH: &str = "XIAOHU_NATIVE_REFLEX_FRAMES";
const GET_LATENCY: u32 = 0x1a58_7f9c;

/// `FrameReport` of `NV_LATENCY_RESULT_PARAMS_V1`: moments in microseconds.
#[repr(C)]
#[derive(Clone, Copy)]
struct Frame {
    _number: u64,
    _input: u64,
    tick_begins: u64,
    tick_ends: u64,
    submit_begins: u64,
    submit_ends: u64,
    present_begins: u64,
    _present_ends: u64,
    driver_begins: u64,
    _driver_ends: u64,
    queue_begins: u64,
    _queue_ends: u64,
    card_begins: u64,
    card_ends: u64,
    /// What the card worked between its two moments, and what lies between the last frame's end and this one's.
    worked: u32,
    every: u32,
    _rest: [u64; 15],
}

#[repr(C)]
struct Report {
    version: u32,
    frames: [Frame; 64],
    _rest: [u8; 32],
}

const _: () = assert!(size_of::<Frame>() == 240 && size_of::<Report>() == 15_400);

const VERSION: u32 = size_of::<Report>() as u32 | 1 << 16;

/// Means in milliseconds; the moments are counted from the tick's beginning.
#[derive(Debug, PartialEq)]
struct Means {
    frames: u32,
    tick: f64,
    told: f64,
    given: f64,
    queued: f64,
    began: f64,
    last: f64,
    present: f64,
    through: f64,
    every: f64,
    worked: f64,
    /// So often the driver was given something before the marker for the first lists, and by how much then.
    before: u32,
    early: f64,
}

/// Longer is a pause, and no frame.
const PAUSE: u64 = 250_000;

fn means(frames: &[Frame]) -> Option<Means> {
    let whole = |f: &&Frame| f.tick_begins != 0 && f.submit_begins != 0 && f.driver_begins != 0 && f.card_ends.checked_sub(f.tick_begins).is_some_and(|us| us < PAUSE);
    let all: Vec<&Frame> = frames.iter().filter(whole).collect();
    if all.is_empty() {
        return None;
    }
    let mean = |of: &dyn Fn(&Frame) -> f64| all.iter().map(|f| of(f)).sum::<f64>() / 1000.0 / all.len() as f64;
    let since = |at: fn(&Frame) -> u64| mean(&|f| at(f) as f64 - f.tick_begins as f64);
    let early: Vec<u64> = all.iter().filter_map(|f| f.submit_begins.checked_sub(f.driver_begins)).filter(|us| *us > 0).collect();
    Some(Means {
        frames: all.len() as u32,
        tick: since(|f| f.tick_ends),
        told: since(|f| f.submit_begins),
        given: since(|f| f.driver_begins),
        queued: since(|f| f.queue_begins),
        began: since(|f| f.card_begins),
        last: since(|f| f.submit_ends),
        present: since(|f| f.present_begins),
        through: since(|f| f.card_ends),
        every: mean(&|f| f64::from(f.every)),
        worked: mean(&|f| f64::from(f.worked)),
        before: early.len() as u32,
        early: early.iter().sum::<u64>() as f64 / 1000.0 / early.len().max(1) as f64,
    })
}

fn says(m: &Means, how: &str) -> String {
    format!(
        "Reflex, by the driver's own account of the last {} frames ({how}), ms from the tick's beginning: the tick over {:.1}, our word that the frame's lists begin {:.1}, \
         the first work given to the driver {:.1}, in the queue {:.1}, the card at it {:.1}, our word that it was the last {:.1}, the present {:.1}, the card through {:.1}; \
         a frame every {:.2}, of which the card worked {:.2}; in {} of them the driver was given work before our word, by {:.2} ms on average ({SWITCH})",
        m.frames, m.tick, m.told, m.given, m.queued, m.began, m.last, m.present, m.through, m.every, m.worked, m.before, m.early
    )
}

type Ask = unsafe extern "C" fn(*mut c_void, *mut Report) -> i32;

/// For the log; none without the switch, and where the driver is not told of the frames by us.
pub(super) fn line() -> Option<String> {
    static ON: OnceLock<bool> = OnceLock::new();
    static ASK: OnceLock<Option<Ask>> = OnceLock::new();
    if !*ON.get_or_init(|| xiaohu_native_core::switch::on(SWITCH)) {
        return None;
    }
    let device = super::reflex::device_told()?;
    // SAFETY: the driver's function of that number, with its signature from `nvapi.h`.
    let ask = (*ASK.get_or_init(|| Driver::load().and_then(|driver| unsafe { driver.get::<Ask>(GET_LATENCY) }).ok()))?;
    // SAFETY: numbers alone, for which nought is good.
    let mut report: Box<Report> = Box::new(unsafe { std::mem::zeroed() });
    report.version = VERSION;
    // SAFETY: the renderer's device, and a structure of the version it names.
    let answer = unsafe { ask(device as *mut c_void, &mut *report) };
    if answer != 0 {
        return Some(format!("Reflex: the driver gives no account of the frames: {answer} ({SWITCH})"));
    }
    means(&report.frames).map(|m| says(&m, &super::reflex::how()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(at: u64, submit: u64, driver: u64) -> Frame {
        Frame {
            _number: 1,
            _input: 0,
            tick_begins: at,
            tick_ends: at + 10_000,
            submit_begins: at + submit,
            submit_ends: at + 16_000,
            present_begins: at + 16_100,
            _present_ends: at + 16_200,
            driver_begins: at + driver,
            _driver_ends: at + 16_300,
            queue_begins: at + driver + 100,
            _queue_ends: at + 27_000,
            card_begins: at + 12_000,
            card_ends: at + 27_000,
            worked: 14_000,
            every: 16_500,
            _rest: [0; 15],
        }
    }

    #[test]
    fn the_report_lies_as_the_header_has_it() {
        assert_eq!(VERSION, 0x1_3c28);
        assert_eq!((std::mem::offset_of!(Report, frames), std::mem::offset_of!(Report, _rest)), (8, 15_368));
        assert_eq!((std::mem::offset_of!(Frame, card_ends), std::mem::offset_of!(Frame, worked), std::mem::offset_of!(Frame, _rest)), (104, 112, 120));
    }

    #[test]
    fn work_before_our_word_is_counted_and_empty_frames_are_not() {
        // SAFETY: numbers alone.
        let none: Frame = unsafe { std::mem::zeroed() };
        assert_eq!(means(&[none]), None);
        let pause = Frame { card_ends: 9_000_000, ..frame(1_000, 11_000, 11_500) };
        let m = means(&[none, frame(50_000, 11_000, 11_500), frame(66_500, 11_000, 3_000), pause]).expect("two frames");
        assert_eq!((m.frames, m.before, m.early), (2, 1, 8.0));
        assert_eq!((m.tick, m.told, m.given, m.began, m.through), (10.0, 11.0, 7.25, 12.0, 27.0));
        assert_eq!((m.every, m.worked), (16.5, 14.0));
        let said = says(&m, "on");
        assert!(said.contains("last 2 frames (on)") && said.contains("in 1 of them the driver was given work before our word, by 8.00 ms"), "{said}");
    }
}
