//! The game's own way to its texture files, for mods that change what is read (docs/PC_SYSTEM.md, "Mods that change textures").
//!
//! On the console the game's program asks the system's storage service for a factory (`DStorageGetFactory`); the factory opens files and makes queues, and
//! a queue takes the requests. Here nobody needs that service: the engine's functions that asked it are ours (`files.rs`, `streams.rs`, `reads.rs`). But a
//! mod for textures knows that service, for it is what the game's program asks for: it puts functions of its own in front of "open a file", "make a queue"
//! and "take a request", shows the game longer tables and answers the reads of what it has added.
//!
//! So where the player has switched mods on, the service is there, with just those three functions. If somebody has put something in front of them by the
//! time the game opens its first texture file, texture files are opened through them, and what is not packed in them is read through them. Everything else
//! goes the way it always goes. Without mods the game's program is told what it was always told, that there is no such service, and nothing here is looked at.
//!
//! The form of the request, the places of the three functions and the name of the factory are those the mods go by: VISE's texture plugin
//! (letilav0/VISE, MIT; native/NOTICE.md).
use std::cell::Cell;
use std::ffi::{c_char, c_void};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
use windows_sys::core::{GUID, HRESULT};

use super::file_reads;
use super::files::File;

/// What the game's program calls the function that gives the factory.
pub(super) const NAME: &str = "DStorageGetFactory";
/// The factory as the game's program asks for it.
const FACTORY_IS: GUID = GUID::from_u128(0x62959D11_D45F_4884_A0A3_F7862EA243AE);

const FINE: HRESULT = 0;
const NOT_THERE: HRESULT = 0x8000_4001_u32 as i32;
const NO_SUCH_KIND: HRESULT = 0x8000_4002_u32 as i32;
const NO_PLACE: HRESULT = 0x8000_4003_u32 as i32;

/// Which of a factory's functions opens a file, which makes a queue, and which of a queue's takes a request.
const OPEN: usize = 4;
const MAKE: usize = 10;
const TAKE: usize = 3;

/// An object's functions. Others may put theirs in the place of ours at any time, so each is read anew whenever it is called.
type Table = [AtomicPtr<()>; 16];

/// An object as others know one: first of all it says where its functions are.
#[repr(C)]
pub(super) struct Object {
    _functions: &'static Table,
}

const fn ours(function: *const ()) -> AtomicPtr<()> {
    AtomicPtr::new(function.cast_mut())
}

/// The functions every object has first: nobody asks one of these for another kind, and none of them ever goes.
const KIND: *const () = kind as *const ();
const STAYS: *const () = stays as *const ();
const NONE: *const () = none as *const ();

static FACTORY_DOES: Table = [
    ours(KIND),
    ours(STAYS),
    ours(STAYS),
    ours(NONE),
    ours(open_file as *const ()),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(make_queue as *const ()),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
];
static QUEUE_DOES: Table = [
    ours(KIND),
    ours(STAYS),
    ours(STAYS),
    ours(take_request as *const ()),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
];
static FILE_DOES: Table = [
    ours(KIND),
    ours(STAYS),
    ours(STAYS),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
    ours(NONE),
];
static FACTORY: Object = Object { _functions: &FACTORY_DOES };
static QUEUE: Object = Object { _functions: &QUEUE_DOES };

impl Object {
    /// What a file begins with, so that others can take it for an object.
    pub(super) fn of_a_file() -> Object {
        Object { _functions: &FILE_DOES }
    }
}

/// A request to a queue. (The console's: a place in memory, not one on the card.)
#[repr(C)]
struct Request {
    how: u64,
    to: *mut u8,
    _to_page: u64,
    bytes: u32,
    _0: u32,
    from: *const c_void,
    at: u64,
    stored: u32,
    _between: u32,
    _tag: u64,
    _name: *const c_char,
}
const _: () = assert!(size_of::<Request>() == 0x48 && std::mem::offset_of!(Request, from) == 0x20);

/// The bytes are packed as zlib has them. (Not here: ours are asked for as they lie in the file.)
const PACKED: u64 = 1;
/// They are in memory, at `from`, and not in a file.
const IN_MEMORY: u64 = 1 << 22;

/// What a queue is to be. (Ours takes everything; a function in front of ours may look at it.)
#[repr(C)]
struct About {
    _from_memory: u64,
    _room: u16,
    _urgent: i8,
    _name: *const c_char,
    _one: u64,
}

type GetFactory = unsafe extern "system" fn(*const GUID, *mut *mut c_void) -> HRESULT;
type OpenFile = unsafe extern "system" fn(*mut c_void, *const u16, *const GUID, *mut *mut c_void) -> HRESULT;
type MakeQueue = unsafe extern "system" fn(*mut c_void, *const About, *const GUID, *mut *mut c_void) -> HRESULT;
type TakeRequest = unsafe extern "system" fn(*mut c_void, *const Request);

extern "system" fn kind(_this: *mut c_void, _which: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if !out.is_null() {
        // SAFETY: the caller's place for an answer.
        unsafe { out.write(std::ptr::null_mut()) };
    }
    NO_SUCH_KIND
}

extern "system" fn stays(_this: *mut c_void) -> u32 {
    1
}

extern "system" fn none() -> HRESULT {
    NOT_THERE
}

/// Mods are wanted at this start ([`come`]).
static COME: AtomicBool = AtomicBool::new(false);

/// What stands where the game's program has the address of [`NAME`].
pub(super) extern "system" fn get_factory(_which: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if !COME.load(Relaxed) {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!("the game calls {NAME}, which there is none of");
        }
        return NOT_THERE;
    }
    if out.is_null() {
        return NO_PLACE;
    }
    // SAFETY: the caller's place for an answer.
    unsafe { out.write((&raw const FACTORY).cast_mut().cast()) };
    FINE
}

extern "system" fn make_queue(_factory: *mut c_void, _about: *const About, _which: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() {
        return NO_PLACE;
    }
    // SAFETY: the caller's place for an answer.
    unsafe { out.write((&raw const QUEUE).cast_mut().cast()) };
    FINE
}

thread_local! {
    /// The file this thread has just opened for [`open`].
    static OPENED: Cell<Option<&'static File>> = const { Cell::new(None) };
    /// The file this thread reads from in [`read`], and how that went.
    static READS: Cell<*const File> = const { Cell::new(std::ptr::null()) };
    static WENT: Cell<Option<io::Result<()>>> = const { Cell::new(None) };
}

extern "system" fn open_file(_factory: *mut c_void, path: *const u16, _which: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if path.is_null() || out.is_null() {
        return NO_PLACE;
    }
    // SAFETY: the caller's text with its end.
    let path = unsafe { super::files::wide(path) };
    let (answer, file) = match File::for_others(&path) {
        Ok(file) => {
            OPENED.set(Some(file));
            (FINE, std::ptr::from_ref(file))
        }
        // (An error of Windows' in the form of such an answer; 31: "a device does not work".)
        Err(why) => ((0x8007_0000 | (why.raw_os_error().unwrap_or(31) as u32 & 0xFFFF)) as i32, std::ptr::null()),
    };
    // SAFETY: the caller's place for an answer.
    unsafe { out.write(file.cast_mut().cast()) };
    answer
}

/// Does a request at once, on the thread that has it.
extern "system" fn take_request(_queue: *mut c_void, request: *const Request) {
    // SAFETY: the caller's request, or nothing.
    let Some(request) = (unsafe { request.as_ref() }) else { return };
    let from = READS.get();
    // (Only what [`read`] has asked for, whoever hands it on: nobody else has a file of ours to read from, or a place to read to.)
    if from.is_null() {
        return;
    }
    let bytes = request.bytes as usize;
    let fits = !request.to.is_null() && !request.from.is_null() && request.how & PACKED == 0 && request.stored == request.bytes;
    let went = if !fits {
        Err(io::Error::from(io::ErrorKind::InvalidInput))
    } else if request.how & IN_MEMORY != 0 {
        // SAFETY: `from` has as many bytes, says who put it there, and `to` has room for as many as were asked for.
        unsafe { std::ptr::copy(request.from.cast::<u8>().add(request.at as usize), request.to, bytes) };
        Ok(())
    } else if request.from != from.cast::<c_void>() {
        Err(io::Error::from(io::ErrorKind::InvalidInput))
    } else {
        // SAFETY: the file `read` was given, which is there for good, and its place.
        unsafe { (*from).read(request.at, std::slice::from_raw_parts_mut(request.to, bytes)) }
    };
    WENT.set(Some(went));
}

/// The factory and the queue as they are with what others have put in front of them.
struct Way {
    factory: usize,
    queue: usize,
}

/// Where the game's program has the address of [`NAME`]: from where the program is mapped.
static SLOT: AtomicUsize = AtomicUsize::new(0);
/// The same in the process, once mods are in ([`are_in`]).
static AT: AtomicUsize = AtomicUsize::new(0);
/// Somebody is to come who changes textures.
static AWAITED: AtomicBool = AtomicBool::new(false);
/// Known from the first texture file on; nothing: nobody has put anything in front of ours, and nobody can any more.
static WAY: OnceLock<Option<Way>> = OnceLock::new();

/// Who is awaited gets so long, from the first texture file on. (They come on a thread of their own, usually long before. The game stands meanwhile.)
const LONGEST: Duration = Duration::from_secs(15);

pub(super) fn slot_is(slot: u32) {
    SLOT.store(slot as usize, Relaxed);
}

/// Mods are wanted at this start. Before the first of them.
pub(super) fn come() {
    COME.store(true, Relaxed);
}

/// They are in, and nothing of the game has run. `awaited`: one of them brings textures.
pub(super) fn are_in(base: usize, awaited: bool) {
    let slot = SLOT.load(Relaxed);
    if COME.load(Relaxed) && slot != 0 {
        AWAITED.store(awaited, Relaxed);
        AT.store(base + slot, Release);
    }
}

/// A function of an object of anybody's.
///
/// # Safety
/// `object` is one, and has so many.
unsafe fn function(object: usize, which: usize) -> usize {
    // SAFETY: by the contract.
    unsafe { (*(*(object as *const *const AtomicUsize)).add(which)).load(Acquire) }
}

/// Looks for somebody in front of ours, for so long. On the console the game asked for the factory first of all, and there are mods that wait for that: so
/// it is asked for here as the game's program would, by the address that stands in it.
fn look(slot: usize, longest: Duration) -> Option<Way> {
    let began = Instant::now();
    let own = (&raw const FACTORY) as usize;
    let mut asked = get_factory as *const () as usize;
    loop {
        let mut factory = own;
        // SAFETY: the program's own word for that address, which is there for good.
        let now = unsafe { (*(slot as *const AtomicUsize)).load(Acquire) };
        if now != asked && now != 0 {
            asked = now;
            let mut out = std::ptr::null_mut();
            // SAFETY: what stands there takes what the console's function takes, or the game could not call it either.
            let answer = unsafe { std::mem::transmute::<usize, GetFactory>(now)(&FACTORY_IS, &mut out) };
            if answer >= 0 && !out.is_null() {
                factory = out as usize;
            }
        }
        if factory != own || FACTORY_DOES[OPEN].load(Acquire).cast_const() != open_file as *const () {
            let about = About { _from_memory: 0, _room: 128, _urgent: 0, _name: c"textures".as_ptr(), _one: 1 };
            let mut queue = std::ptr::null_mut();
            // SAFETY: a factory, ours or one put before it, and its function that makes a queue.
            let answer = unsafe { std::mem::transmute::<usize, MakeQueue>(function(factory, MAKE))(factory as *mut c_void, &about, std::ptr::null(), &mut queue) };
            if answer < 0 || queue.is_null() {
                tracing::warn!("files: a mod wants to change textures, but gives no queue for them ({answer:#010x}): the textures stay the game's own");
                return None;
            }
            tracing::info!("files: a mod reads the game's texture files along with it (known after {} ms)", began.elapsed().as_millis());
            return Some(Way { factory, queue: queue as usize });
        }
        // (The other way: it has put itself before the functions we open and read files with, and shows us its files by those.)
        file_reads::look_again();
        if file_reads::is_in_ours() {
            return None;
        }
        if began.elapsed() >= longest {
            if !longest.is_zero() {
                tracing::warn!("files: the mod that brings textures was not ready after {} s: its textures do not come at this start. Its own log may say why", longest.as_secs());
            }
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn is_of_textures(path: &str) -> bool {
    const END: &str = ".ttpf";
    path.len().checked_sub(END.len()).and_then(|at| path.get(at..)).is_some_and(|end| end.eq_ignore_ascii_case(END))
}

/// Whether the file `path` of the game's is to be opened with [`open`] as well. Asked before it is opened at all; the first of them waits for who is awaited.
pub(super) fn wanted(path: &str) -> bool {
    if !is_of_textures(path) {
        return false;
    }
    let at = AT.load(Acquire);
    if at == 0 {
        // (Where Native brings the textures of mods itself nobody is let in here, and [`look`] does not run. Who changes the reads and came late is looked for all the same.)
        file_reads::look_again();
        return false;
    }
    let longest = if AWAITED.load(Relaxed) { LONGEST } else { Duration::ZERO };
    WAY.get_or_init(|| look(at, longest)).is_some()
}

/// Whether a mod has its hand in the game's texture files, by this way or by the functions we open and read files with. Then nobody of ours changes them
/// too. It is known from the first of these files on, behind [`wanted`].
pub(super) fn taken() -> bool {
    WAY.get().is_some_and(Option::is_some) || file_reads::is_in_ours()
}

/// Opens a file the way the console's game did, by the name it has there. Who is in front of ours sees it, and may keep the thread until it is ready.
pub(super) fn open(path: &str) -> Option<&'static File> {
    let way = WAY.get()?.as_ref()?;
    // (Steps that lead nowhere would keep the others from knowing the name.)
    let mut path = path.to_owned();
    while path.contains(r"\.\") {
        path = path.replace(r"\.\", r"\");
    }
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let mut out = std::ptr::null_mut();
    OPENED.set(None);
    // SAFETY: the factory and its function that opens a file, a name with its end and a place for the answer.
    let answer = unsafe { std::mem::transmute::<usize, OpenFile>(function(way.factory, OPEN))(way.factory as *mut c_void, wide.as_ptr(), std::ptr::null(), &mut out) };
    // (It has to be the one of ours: what the game reads from it goes through our reads.)
    let file = OPENED.take().filter(|&file| answer >= 0 && std::ptr::from_ref(file).cast::<c_void>() == out.cast_const());
    if file.is_none() {
        tracing::warn!("files: {path} did not come through the mod ({answer:#010x}): its textures stay the game's own");
    }
    file
}

/// Bytes of such a file as they lie in it, or as somebody in front of ours has them.
pub(super) fn read(file: &'static File, at: u64, out: &mut [u8]) -> io::Result<()> {
    let Some(way) = WAY.get().and_then(Option::as_ref) else { return file.read(at, out) };
    let Ok(bytes) = u32::try_from(out.len()) else { return Err(io::ErrorKind::InvalidInput.into()) };
    let from = std::ptr::from_ref(file);
    let request = Request { how: 0, to: out.as_mut_ptr(), _to_page: 0, bytes, _0: 0, from: from.cast(), at, stored: bytes, _between: 0, _tag: 0, _name: std::ptr::null() };
    WENT.set(None);
    READS.set(from);
    // SAFETY: the queue and its function that takes a request; the place is there until it comes back, and by then the request is done.
    unsafe { std::mem::transmute::<usize, TakeRequest>(function(way.queue, TAKE))(way.queue as *mut c_void, &request) };
    READS.set(std::ptr::null());
    WENT.take().unwrap_or_else(|| Err(io::Error::other("a mod has swallowed the read")))
}

/// Room for an object that others look for in all of the process's memory, from its beginning on: as low as there is any. Else each such search goes through
/// gigabytes. For good; whoever gets it writes all of it before it is read.
pub(super) fn low(bytes: usize) -> *mut u8 {
    const BLOCK: usize = 64 << 10;
    /// (Below that, all addresses are the renderer's: `render::space::keep_low`.)
    const FROM: usize = 0x8000_0000;
    const TO: usize = 0x1_0000_0000;
    static FREE: Mutex<(usize, usize)> = Mutex::new((0, 0));
    let bytes = bytes.next_multiple_of(16);
    let mut free = FREE.lock().unwrap_or_else(|e| e.into_inner());
    if free.1 - free.0 < bytes {
        // SAFETY: memory of our own, wherever it is.
        let block = |at: usize| unsafe { VirtualAlloc(at as *const c_void, BLOCK, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        let at = (FROM..TO).step_by(BLOCK * 16).map(block).find(|&at| at != 0).unwrap_or(0);
        if at == 0 || bytes > BLOCK {
            return Box::leak(vec![0u128; bytes / 16].into_boxed_slice()).as_mut_ptr().cast();
        }
        *free = (at, at + BLOCK);
    }
    let at = free.0;
    free.0 += bytes;
    at as *mut u8
}
