//! Queues of ours that do not keep step with the frames, and NVIDIA's driver told so (`XIAOHU_NATIVE_REFLEX_QUEUES`, off; `docs/PC_RENDER.md`, "Reflex").
//!
//! Reflex reckons a tick's sleep from when a frame's work came to the card and when the card was at it. What is a frame's work it is not told list by list:
//! whatever any queue of the device is given until a present counts for that present's frame, unless its queue "runs out of band from the application's frame
//! cadence" (`NvAPI_D3D12_NotifyOutOfBandCommandQueue` in NVIDIA's `nvapi.h`; the rule itself stands in Vulkan's text for the same thing, `VK_NV_low_latency2`,
//! "Frame Attribution", and is taken to hold here too). We have three such queues: files' textures go to the card on one, memory is put behind addresses on
//! another, and on the third goes what the processor wrote, which may be long before the lists that read it. Each can be the first the driver sees of a frame:
//! then the frame looks as if it had lain in front of the card for long, and the next tick may be held for longer than it should be.
//!
//! The compute queues are not among them: their lists are a part of the frame, and the draws wait for them.
//!
//! It cannot be taken back, so it does not take turns: a run has it or not. From the first word on the driver takes the marker behind a present, and no
//! more the present itself, for the end of a frame.
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};

use windows::Win32::Graphics::Direct3D12::ID3D12CommandQueue;
use windows::core::Interface;

use super::driver_profile::Driver;

const SWITCH: &str = "XIAOHU_NATIVE_REFLEX_QUEUES";
const NOTIFY: u32 = 0x03d6_e8cb;

/// `NV_OUT_OF_BAND_CQ_TYPE`: nothing on it is anything of a frame's; and its work is, but of a frame that is named by markers of its own, of which we send none.
const IGNORE: i32 = 2;
const RENDER: i32 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Of {
    Files,
    Mappings,
    /// What the processor wrote.
    Copies,
}

impl Of {
    /// From which word of the switch's on.
    fn from(self) -> u8 {
        match self {
            Of::Files | Of::Mappings => 1,
            Of::Copies => 2,
        }
    }
}

/// `1`: files and mappings. `2`: the processor's copies too. Anything else: the driver is told of none.
fn word(said: Option<&str>) -> u8 {
    match said.map(str::trim) {
        Some("1") => 1,
        Some("2") => 2,
        _ => 0,
    }
}

fn wanted() -> u8 {
    static WANTED: OnceLock<u8> = OnceLock::new();
    *WANTED.get_or_init(|| word(std::env::var(SWITCH).ok().as_deref()))
}

/// Queues the driver has not been told of. (Each with a reference that is never given back: the driver may look at it as long as the game runs.)
static UNTOLD: Mutex<Vec<(Of, usize)>> = Mutex::new(Vec::new());
static ANY: AtomicBool = AtomicBool::new(false);

/// A queue was made. (Nothing is kept of it without the switch.)
pub(super) fn made(queue: &ID3D12CommandQueue, of: Of) {
    if wanted() < of.from() {
        return;
    }
    let mut untold = UNTOLD.lock().unwrap_or_else(PoisonError::into_inner);
    untold.push((of, queue.clone().into_raw() as usize));
    ANY.store(true, Release);
}

/// Before a tick that NVIDIA's driver is asked about: it is told of those it does not know yet.
#[inline]
pub(super) fn tell() {
    if ANY.load(Relaxed) {
        tells();
    }
}

#[cold]
fn tells() {
    let queues = {
        let mut untold = UNTOLD.lock().unwrap_or_else(PoisonError::into_inner);
        ANY.store(false, Relaxed);
        std::mem::take(&mut *untold)
    };
    // SAFETY: the driver's function of that number, with its signature from `nvapi.h`.
    let notify = Driver::load().and_then(|driver| unsafe { driver.get::<unsafe extern "C" fn(*mut c_void, i32) -> i32>(NOTIFY) });
    let notify = match notify {
        Ok(notify) => notify,
        Err(why) => {
            tracing::info!("Reflex: no queue is told apart: {} ({SWITCH})", why.0);
            return;
        }
    };
    for (of, queue) in queues {
        // SAFETY: a queue that lives, by the reference that `made` kept.
        let say = |kind: i32| unsafe { notify(queue as *mut c_void, kind) };
        let (mut kind, mut answer) = (IGNORE, say(IGNORE));
        if answer != 0 {
            (kind, answer) = (RENDER, say(RENDER));
        }
        tracing::info!("Reflex: the driver is told that the queue of {of:?} does not keep step with the frames (kind {kind}): answer {answer} ({SWITCH})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn none_is_told_apart_without_a_word_and_the_copies_only_with_the_second() {
        assert_eq!([None, Some("0"), Some(""), Some("yes"), Some(" 1 "), Some("2"), Some("3")].map(word), [0, 0, 0, 0, 1, 2, 0]);
        let told = |word: u8| [Of::Files, Of::Mappings, Of::Copies].map(|of| word >= of.from());
        assert_eq!([0, 1, 2].map(told), [[false; 3], [true, true, false], [true; 3]]);
    }
}
