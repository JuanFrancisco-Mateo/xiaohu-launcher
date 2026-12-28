//! What the engine does on the processor for its rays.
//!
//! **Without ray tracing its scene for them rests** (`XIAOHU_NATIVE_PC_RAY_REST`, on). On the console rays are always there. In every frame one recording
//! job goes through the scene and brings up to date what the rays would hit ([`PREPARES`]): instances, materials, poses. That was 3.9 ms of a recording
//! thread in the city. With ray tracing off nothing is built of it and no ray finds anything ([`crate::render`]), but the work is done all the same. The function
//! has a short form, for the engine's menus, which leaves the list of instances empty: it takes that one. As nothing goes to the queue beside then, the
//! engine is told that it is not in use for this either ([`OWN_QUEUE`]). In our other engine that took 0.76 ms of a frame of 18.3 ms with four cores and
//! 0.24 of 14.8 with six, the pictures the same.
//!
//! Ray tracing comes and goes only with a start ([`crate::render::finds_with_rays`]), so nothing is put in place with it on.
//!
//! NOTICE#09 found it; read again in the engine for our other engine, from which the code is.
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};

use super::parts::RAY_REST;

/// `fn(in full)`: brings the scene for the rays up to date.
const PREPARES: usize = 0x16E_F290;
const PREPARES_CALL: (usize, [u8; 5]) = (0x93_CD9C, [0xE8, 0xEF, 0x24, 0xDB, 0x00]);
/// `fn() -> bool`: whether that goes to a queue of its own. Asked once a frame, before the work.
const OWN_QUEUE: usize = 0x1F9_1A00;
const OWN_QUEUE_CALL: (usize, [u8; 5]) = (0x325_EDD8, [0xE8, 0x23, 0x2C, 0xD3, 0xFE]);
/// What shows that they are what they are.
#[rustfmt::skip]
const KNOWN: [(usize, &[u8]); 4] = [
    (0x93_CD9A, &[0x89, 0xD9]), // mov ecx, ebx
    (0x16E_F2FD, &[0x84, 0xC9, 0x0F, 0x84, 0xCF, 0x28, 0x00, 0x00]), // test cl, cl; je to the short form
    (OWN_QUEUE, &[0xB9, 0x40, 0x00, 0x00, 0x00, 0xE9]), // mov ecx, 40h; jmp to the question
    (0x325_EDE1, &[0x88, 0x05]), // mov [its answer], al
];

static BASE: AtomicUsize = AtomicUsize::new(0);
/// What was said for the frame under way.
static RESTS: AtomicBool = AtomicBool::new(false);

/// (Where the form changes in a run the answer is no in both: a frame at the border must not wait for a queue that got nothing.)
extern "system" fn own_queue() -> u8 {
    RESTS.store(RAY_REST.works(), Release);
    0
}

extern "system" fn prepares(in_full: u8) {
    let in_full = if RESTS.load(Acquire) { 0 } else { in_full };
    // SAFETY: the function this stands in for, with one of the two arguments the engine gives it.
    unsafe { std::mem::transmute::<usize, extern "system" fn(u8)>(BASE.load(Acquire) + PREPARES)(in_full) }
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    if crate::render::finds_with_rays() || !RAY_REST.wanted() {
        return;
    }
    // SAFETY: mapped code of the program.
    if let Some((at, _)) = KNOWN.iter().find(|(at, code)| unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) } != *code) {
        RAY_REST.is_not(&format!("the program is another at +{at:#x}"));
        return;
    }
    BASE.store(base, Release);
    // SAFETY: by contract; the bytes are compared, and ours take and give what the engine's do. (Without the second call the first gives the engine's own argument
    // on, for nothing ever rests.)
    let placed = unsafe {
        xiaohu_native_loader::call_site(base + PREPARES_CALL.0, &PREPARES_CALL.1, prepares as *const () as usize)
            .and_then(|()| xiaohu_native_loader::call_site(base + OWN_QUEUE_CALL.0, &OWN_QUEUE_CALL.1, own_queue as *const () as usize))
    };
    match placed {
        Ok(()) => RAY_REST.is_there("its scene for the rays rests, for ray tracing is off"),
        Err(e) => RAY_REST.is_not(&e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn to((at, call): (usize, [u8; 5])) -> usize {
        assert_eq!(call[0], 0xE8);
        (at + 5).wrapping_add_signed(i32::from_le_bytes(call[1..].try_into().unwrap()) as isize)
    }

    #[test]
    fn the_calls_go_where_it_says() {
        assert_eq!([to(PREPARES_CALL), to(OWN_QUEUE_CALL)], [PREPARES, OWN_QUEUE]);
        assert_eq!(KNOWN[0].0 + KNOWN[0].1.len(), PREPARES_CALL.0);
        assert_eq!(KNOWN[3].0, OWN_QUEUE_CALL.0 + 9, "behind the call: add rsp, 20h; mov");
    }

    /// Both calls as the engine makes them, without an engine: which argument comes through.
    #[test]
    fn it_gets_its_short_form_only_while_it_rests() {
        static GOT: Mutex<Vec<u8>> = Mutex::new(Vec::new());
        extern "system" fn engine(in_full: u8) {
            GOT.lock().unwrap().push(in_full);
        }
        BASE.store((engine as *const () as usize).wrapping_sub(PREPARES), Release);
        for (rests, in_full) in [(false, 1), (false, 0), (true, 1), (true, 0)] {
            RESTS.store(rests, Release);
            prepares(in_full);
        }
        assert_eq!(*GOT.lock().unwrap(), [1, 0, 0, 0]);
        assert_eq!((own_queue(), RESTS.load(Acquire)), (0, true));
    }
}
