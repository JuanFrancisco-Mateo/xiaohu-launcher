//! AMD's Anti-Lag 2 (`XIAOHU_NATIVE_ANTILAG2=1`, off): the driver holds each tick of the game until the card can take its frame, as Reflex does on
//! NVIDIA's. From Classic's `antilag2.rs` (GPL-3.0-or-later); the interface is that of AMD's header `ffx_antilag2_dx12.h`, which carries the notice below.
//!
//! The driver's library is in the process already, for it made the device; nothing is loaded and no file of AMD's is needed. On any other card, and
//! without the switch, nobody is asked anything. It is called once before each tick ([`tick`]), first with the mode when that changed, and then to wait.
//! Anything it answers but "done" ends it for the run, with one line in the log. Where another library holds the ticks (Intel's, with its frame generation)
//! the driver is told that it is off ([`rests`]).
//!
//! It gets no limit of the frame rate: `pace.rs` keeps that, and two that do it would each wait for the other's time. (AMD's own example gives none
//! either, and Classic does not by default.)
//!
//! It is not told which presents are generated pictures: a driver of late 2026 stops on an RX 9060 XT when it is, and Classic leaves it out by default for
//! that. While it is on nobody else holds a tick ([`super::hold`]).
//!
//! Copyright (c) 2024 Advanced Micro Devices, Inc. All rights reserved.
//! SPDX-License-Identifier: MIT
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to
//! deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or
//! sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions: The above
//! copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS
//! IN THE SOFTWARE.
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};

use windows::core::{GUID, Interface};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

const INTERFACE: GUID = GUID::from_u128(0x44085fbe_e839_40c5_bf38_0ebc5ab4d0a6);

const DONE: i32 = 0;
/// Done, and nothing was to be done.
const NOTHING: i32 = 1;

const ON: u32 = 1;
const OFF: u32 = 2;

/// `APIData_v1`.
#[repr(C)]
struct Mode {
    size: u32,
    version: u32,
    mode: u32,
    text: *const c_char,
    length: u32,
    /// The driver's own limit of the frame rate; 0: none.
    most: u32,
}
const _: () = assert!(size_of::<Mode>() == 32 && std::mem::offset_of!(Mode, text) == 16 && std::mem::offset_of!(Mode, most) == 28);

type Update = unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32;

type Release = unsafe extern "system" fn(*mut c_void) -> u32;

/// The functions of `IAmdExtAntiLagApi`: the first three are those of every object of COM's.
#[repr(C)]
struct Table {
    asks: usize,
    takes: usize,
    release: Option<Release>,
    update: Option<Update>,
}

type Create = unsafe extern "C" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32;

/// The driver's object. One that works lives as long as the process, as the device does.
struct Api {
    object: usize,
    update: Update,
}

impl Api {
    /// # Safety
    /// `create` is AMD's function of that name, and `device` a live device of its card's.
    unsafe fn new(create: Create, device: *mut c_void) -> Result<Api, String> {
        let mut object = std::ptr::null_mut();
        // SAFETY: the caller's; a place for the answer.
        let said = unsafe { create(device, &INTERFACE, &mut object) };
        if said != DONE || object.is_null() {
            return Err(format!("the driver has none for this card ({:#010x})", said as u32));
        }
        // SAFETY: an object of COM's begins with where its functions are.
        let table = unsafe { *object.cast::<*const Table>() };
        // SAFETY: as above.
        let (update, release) = if table.is_null() { (None, None) } else { unsafe { ((*table).update, (*table).release) } };
        let begun = update.ok_or("the driver's object has no such function".to_owned()).and_then(|update| {
            let api = Api { object: object as usize, update };
            match api.mode(OFF) {
                DONE => Ok(api),
                said => Err(format!("the driver does not begin with it ({:#010x})", said as u32)),
            }
        });
        if let (Err(_), Some(release)) = (&begun, release) {
            // SAFETY: ours, and nobody has it any more.
            unsafe { release(object) };
        }
        begun
    }

    fn mode(&self, mode: u32) -> i32 {
        let mut wanted = Mode { size: size_of::<Mode>() as u32, version: 1, mode, text: std::ptr::null(), length: 0, most: 0 };
        // SAFETY: the driver's object, and the structure of the version it names.
        unsafe { (self.update)(self.object as *mut c_void, (&raw mut wanted).cast()) }
    }

    /// The driver sleeps here.
    fn wait(&self) -> i32 {
        // SAFETY: as above; without a structure it is the wait.
        unsafe { (self.update)(self.object as *mut c_void, std::ptr::null_mut()) }
    }
}

/// Whether it was told that it is on. And how often it would not.
#[derive(Default)]
struct Told {
    on: bool,
    refused: u32,
}

/// The mode is asked for so often, one tick after the other, before it is left alone.
const TRIES: u32 = 3;

impl Told {
    /// One tick. An error: it is over for the run. `false`: not on yet, and nobody waited.
    fn tick(&mut self, api: &Api) -> Result<bool, String> {
        if !self.on {
            match api.mode(ON) {
                DONE => (self.on, self.refused) = (true, 0),
                said => {
                    self.refused += 1;
                    let why = format!("the driver does not turn it on ({:#010x})", said as u32);
                    return if self.refused < TRIES { Ok(false) } else { Err(why) };
                }
            }
        }
        match api.wait() {
            DONE | NOTHING => Ok(true),
            said => Err(format!("the driver's wait failed ({:#010x})", said as u32)),
        }
    }

    /// Somebody else holds the ticks from here on, or nobody.
    fn off(&mut self, api: &Api) {
        if std::mem::take(&mut self.on) {
            let said = api.mode(OFF);
            tracing::info!("Anti-Lag 2: off{}", if said == DONE { String::new() } else { format!(" (the driver says {:#010x})", said as u32) });
        }
    }
}

fn wanted() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_ANTILAG2"))
}

static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Looked for at the first tick.
static API: OnceLock<Option<Api>> = OnceLock::new();
/// None: not there, or over for the run.
static TOLD: Mutex<Option<Told>> = Mutex::new(None);

/// It holds the ticks.
pub(super) fn is_active() -> bool {
    ACTIVE.load(Relaxed)
}

fn open() -> Result<Api, String> {
    let device = &super::card::get().ok_or("there is no device")?.device;
    if !super::card::is_amds() {
        return Err("the card is not AMD's".into());
    }
    // SAFETY: names that end with a nought; this finds a library that is here and loads none.
    let create = unsafe {
        let library = GetModuleHandleA(c"amdxc64.dll".as_ptr().cast());
        if library.is_null() {
            return Err("the driver's library is not in the program".into());
        }
        GetProcAddress(library, c"AmdExtD3DCreateInterface".as_ptr().cast()).ok_or("this driver does not have it")?
    };
    // SAFETY: AMD's function of that name has this signature.
    let create = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(create) };
    // SAFETY: as above, and the renderer's device.
    unsafe { Api::new(create, device.as_raw()) }
}

/// Right before a tick of the game, on its thread: the driver waits.
pub(super) fn tick() {
    if !wanted() {
        return;
    }
    let api = API.get_or_init(|| {
        let api = open().inspect_err(|why| tracing::info!("Anti-Lag 2: not there: {why}")).ok()?;
        tracing::info!("Anti-Lag 2: on (XIAOHU_NATIVE_ANTILAG2)");
        *TOLD.lock().unwrap_or_else(PoisonError::into_inner) = Some(Told::default());
        Some(api)
    });
    let mut told = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
    let (Some(api), Some(state)) = (api, told.as_mut()) else { return };
    // (Before it waits: whoever asks meanwhile holds nothing.)
    ACTIVE.store(true, Relaxed);
    if let Err(why) = state.tick(api) {
        tracing::warn!("Anti-Lag 2: not again in this run: {why}");
        state.off(api);
        ACTIVE.store(false, Relaxed);
        *told = None;
    }
}

/// A tick that somebody else holds: the driver is not to go on by itself beside that.
pub(super) fn rests() {
    if !ACTIVE.swap(false, Relaxed) {
        return;
    }
    let mut told = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
    if let (Some(Some(api)), Some(state)) = (API.get(), told.as_mut()) {
        state.off(api);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        /// How often its object was let go.
        static LET_GO: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        /// What the driver of the tests was called with (mode and limit; none: to wait), and what it says to the next calls.
        static CALLS: RefCell<(Vec<Option<(u32, u32)>>, Vec<i32>)> = const { RefCell::new((Vec::new(), Vec::new())) };
    }

    unsafe extern "system" fn update(_: *mut c_void, data: *mut c_void) -> i32 {
        // SAFETY: what `Api` gives is a `Mode` or nothing.
        let mode = unsafe { data.cast::<Mode>().as_ref() };
        CALLS.with_borrow_mut(|(calls, says)| {
            calls.push(mode.map(|m| (m.mode, m.most)));
            if says.is_empty() { DONE } else { says.remove(0) }
        })
    }

    unsafe extern "system" fn release(_: *mut c_void) -> u32 {
        LET_GO.set(LET_GO.get() + 1);
        0
    }

    static TABLE: Table = Table { asks: 0, takes: 0, release: Some(release), update: Some(update) };
    struct Object(*const Table);
    // SAFETY: it is only read.
    unsafe impl Sync for Object {}
    static OBJECT: Object = Object(&TABLE);

    unsafe extern "C" fn create(device: *mut c_void, id: *const GUID, out: *mut *mut c_void) -> i32 {
        // SAFETY: `Api::new`'s own arguments.
        unsafe {
            assert_eq!(*id, INTERFACE);
            if device.is_null() {
                return -1;
            }
            *out = (&raw const OBJECT).cast_mut().cast();
        }
        DONE
    }

    fn calls(says: &[i32], f: impl FnOnce()) -> Vec<Option<(u32, u32)>> {
        LET_GO.set(0);
        CALLS.with_borrow_mut(|c| *c = (Vec::new(), says.to_vec()));
        f();
        CALLS.with_borrow(|c| c.0.clone())
    }

    fn api() -> Result<Api, String> {
        // SAFETY: the tests' own function; it only looks whether there is a device.
        unsafe { Api::new(create, 8 as *mut c_void) }
    }

    #[test]
    fn the_driver_hears_of_the_mode_once_and_never_of_a_limit() {
        let said = calls(&[], || {
            let (api, mut told) = (api().unwrap(), Told::default());
            (0..2).for_each(|_| assert_eq!(told.tick(&api), Ok(true)));
            // Another library holds the ticks for a while: it is told so once, and that it is on again behind that.
            (0..2).for_each(|_| told.off(&api));
            assert_eq!(told.tick(&api), Ok(true));
        });
        assert_eq!(said, [Some((OFF, 0)), Some((ON, 0)), None, None, Some((OFF, 0)), Some((ON, 0)), None]);
        assert_eq!(LET_GO.get(), 0, "it stays");
    }

    #[test]
    fn a_driver_that_will_not_is_left_alone() {
        // SAFETY: as above.
        assert!(unsafe { Api::new(create, std::ptr::null_mut()) }.is_err());
        calls(&[-5], || assert!(api().is_err_and(|why| why.contains("0xfffffffb"))));
        assert_eq!(LET_GO.get(), 1, "nobody has its object any more");
        // It is asked three times for the mode, and never to wait.
        let said = calls(&[DONE, -1, -1, -1], || {
            let (api, mut told) = (api().unwrap(), Told::default());
            assert_eq!([told.tick(&api), told.tick(&api)], [Ok(false), Ok(false)]);
            assert!(told.tick(&api).is_err());
        });
        assert_eq!(said.iter().filter(|c| c.is_none()).count(), 0);
        // A wait that did nothing is none that failed.
        calls(&[DONE, DONE, NOTHING, -7], || {
            let (api, mut told) = (api().unwrap(), Told::default());
            assert_eq!(told.tick(&api), Ok(true));
            assert!(told.tick(&api).is_err());
        });
    }
}
