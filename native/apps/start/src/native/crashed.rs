//! A process that converts the game's programs and crashes: what is left of it to read, and what is done then.
//!
//! The converter gives up on a program that is too much for it, and that one is left out (`xiaohu_native_pack`). A crash ends all of them at once: an
//! access violation, whoever's fault (ours, a library's that Windows or another program put into the process, a processor's or memory's that is not
//! stable). So the process writes beside the pack which program each thread has in hand ([`begin`], [`NOTE`]), before it begins with it, and where it
//! crashed. The one that started it reads that and starts it again ([`Tries`]): what was made is still there, those in hand at the crash come one at a
//! time, and one that takes the process with it again while it is alone is left out and named, as one the converter gives up on is. After [`MOST`]
//! crashes it is over.
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Write;
use std::os::windows::fs::FileExt;
use std::path::Path;
use std::process::{Command, ExitStatus};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use windows_sys::Win32::System::Diagnostics::Debug::{EXCEPTION_POINTERS, SetUnhandledExceptionFilter};
use xiaohu_native_pack::in_hand;

/// The note, in the folder of the packs. It is there while programs are made, and after a crash until the next time.
const NOTE: &str = "making.now.txt";
/// For the process that makes them: how many threads, and programs (numbers to base 16, `,` between them) that come alone, or not at all.
pub(super) const THREADS: &str = "XIAOHU_NATIVE_MAKE_THREADS";
const ALONE: &str = "XIAOHU_NATIVE_MAKE_ALONE";
const WITHOUT: &str = "XIAOHU_NATIVE_MAKE_WITHOUT";
/// `=0`: a process that crashed is not started again.
const AGAIN: &str = "XIAOHU_NATIVE_MAKE_AGAIN";

/// With so many crashes it is over, and with so many in which no program was in hand: starting it again does not help there.
const MOST: u32 = 8;
const NAMELESS: u32 = 3;

// ---- In the process that makes them -------------------------------------------------------------------------------------------------------

/// The note, and where the word of refused memory, the rows of the threads and the word of a crash begin in it.
struct Note {
    file: File,
    refused: u64,
    rows: u64,
    end: u64,
}

static OPEN: OnceLock<Note> = OnceLock::new();
/// `thread 000 0123456789abcdef alone`, and the end of the line.
const ROW: usize = 34;

/// A row, made without asking for memory. (The program's number is nought where the thread has none in hand.)
fn row(thread: usize, hash: u64, alone: bool) -> [u8; ROW] {
    let mut row = [b' '; ROW];
    let mut to = &mut row[..];
    let _ = writeln!(to, "thread {:03} {hash:016x} {}", thread % 1000, if alone { "alone" } else { "-----" });
    row
}

const REFUSED: &str = "memory refused ";

/// Its word, as long whatever the number. (Nought: none was refused.)
fn refusal(bytes: usize) -> [u8; 48] {
    let mut line = [b' '; 48];
    let mut to = &mut line[..47];
    let _ = write!(to, "{REFUSED}{bytes}");
    line[47] = b'\n';
    line
}

/// Windows had no memory of so many bytes for this process, which most often is its end. (Called where memory is asked for, so it asks for none. More than
/// `MEANT` nobody of ours means: that is a program the converter does not understand, and no want of memory.)
pub(crate) fn refused(bytes: usize) {
    const MEANT: usize = 4 << 30;
    if bytes <= MEANT
        && let Some(note) = OPEN.get()
    {
        let _ = note.file.seek_write(&refusal(bytes), note.refused);
    }
}

/// From here on this process writes down what it has in hand and where it crashes. `what`: the file it makes. (That it cannot is no reason not to make it.)
pub(super) fn begin(folder: &Path, what: &str, build: &str) {
    use windows_sys::Win32::System::ErrorReporting::{WER_FAULT_REPORTING_NO_UI, WerSetFlags};
    // (On some PCs Windows shows a window for a crash and keeps the process until somebody has closed it. It writes the crash down without one too.)
    // SAFETY: a plain wish for this process.
    unsafe { WerSetFlags(WER_FAULT_REPORTING_NO_UI) };
    let programs = |name: &str| std::env::var(name).map_or_else(|_| BTreeSet::new(), |said| numbers(&said));
    in_hand::one_at_a_time(programs(ALONE));
    in_hand::leave_out(programs(WITHOUT));
    let threads = super::programs::threads();
    let mut text = format!(
        "making {what}\nversion {} {}\nfor {}\nprocessor {}, {} threads\nmemory free {}\nconverting on {threads} threads\n",
        crate::build_name(),
        crate::commit(),
        build.split_once(' ').map_or("", |b| b.1),
        std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default(),
        std::thread::available_parallelism().map_or(0, |n| n.get()),
        crate::host::free_memory().map_or_else(|| "unknown".to_owned(), super::gigabytes),
    );
    let refused = text.len() as u64;
    text += &String::from_utf8_lossy(&refusal(0));
    let rows = text.len() as u64;
    (0..threads).for_each(|n| text += &String::from_utf8_lossy(&row(n, 0, false)));
    let written = File::create(folder.join(NOTE)).and_then(|mut file| file.write_all(text.as_bytes()).map(|()| file));
    let Ok(file) = written else { return };
    if OPEN.set(Note { file, refused, rows, end: text.len() as u64 }).is_err() {
        return;
    }
    in_hand::tell(|thread, hash, alone| {
        // (With Windows at once, and there also when this process is gone the next moment. Only a PC that goes down may lose it.)
        if let Some(note) = OPEN.get()
            && note.rows + ((thread + 1) * ROW) as u64 <= note.end
        {
            let _ = note.file.seek_write(&row(thread, hash, alone), note.rows + (thread * ROW) as u64);
        }
    });
    // SAFETY: a function that is always there.
    unsafe { SetUnhandledExceptionFilter(Some(crashed)) };
}

/// Writes down where it crashed. Without asking for memory: that may be what is broken. (Windows writes it down behind this, as any other crash.)
unsafe extern "system" fn crashed(all: *const EXCEPTION_POINTERS) -> i32 {
    static ONCE: AtomicBool = AtomicBool::new(false);
    let Some(note) = OPEN.get().filter(|_| !ONCE.swap(true, Relaxed)) else { return 0 };
    // SAFETY: Windows' own description of the crash.
    let (code, at, did) = unsafe {
        let record = &*(*all).ExceptionRecord;
        (record.ExceptionCode as u32, record.ExceptionAddress as usize, record.ExceptionInformation)
    };
    let (thread, hash) = in_hand::here();
    let say = |name: &str, behind: usize| {
        let mut line = [b' '; 256];
        let mut to = &mut line[..255];
        let _ = write!(to, "crash {code:#010x} in {name}+{behind:#x}, thread {thread:03}, program {hash:016x}");
        if code == 0xC000_0005 {
            let what = match did[0] {
                0 => "reading",
                1 => "writing",
                _ => "running",
            };
            let _ = write!(to, ", {what} {:#x}", did[1]);
        }
        line[255] = b'\n';
        let _ = note.file.seek_write(&line, note.end);
    };
    // (With the address alone first: Windows' list of the files in a process has a lock, and the crash may lie in there.)
    say("nowhere", at);
    let mut room = [0; 64];
    let (name, behind) = module(at, &mut room);
    say(name, behind);
    0
}

/// The file `at` lies in, by its name alone, and how far behind its beginning. (`nowhere`: in none, and the address itself.)
fn module(at: usize, name: &mut [u8; 64]) -> (&str, usize) {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
    };
    let mut module = std::ptr::null_mut();
    let mut path = [0u16; 512];
    // SAFETY: asks which module holds an address, and for its path with the room there is for it.
    let long = unsafe {
        if GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, at as *const u16, &mut module) == 0 {
            return ("nowhere", at);
        }
        GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) as usize
    };
    let path = &path[..long.min(path.len())];
    let first = path.iter().rposition(|&c| c == u16::from(b'\\')).map_or(0, |at| at + 1);
    let mut letters = 0;
    for (to, &c) in name.iter_mut().zip(&path[first..]) {
        *to = u8::try_from(c).ok().filter(|c| c.is_ascii_graphic()).unwrap_or(b'?');
        letters += 1;
    }
    (std::str::from_utf8(&name[..letters]).unwrap_or("?"), at.wrapping_sub(module as usize))
}

// ---- In the one that starts it --------------------------------------------------------------------------------------------------------------

/// Whether a process that ended so crashed. (-1 is somebody who ended it.)
pub(super) fn is_crash(ended: ExitStatus) -> bool {
    ended.code() != Some(-1) && super::prepare::crashed(ended, false)
}

/// What an earlier process wrote down is not the next one's.
pub(super) fn forget(folder: &Path) {
    let _ = std::fs::remove_file(folder.join(NOTE));
}

/// What a process that crashed left.
#[derive(Default)]
pub(super) struct Left {
    /// The programs in hand, and whether each was alone.
    in_hand: Vec<(u64, bool)>,
    /// Its own word of the crash. (None where even that was not possible.)
    pub(super) crash: Option<String>,
    /// The program the thread that crashed had in hand, if it could say. (0: none, so it was a thread that converts nothing.)
    named: Option<u64>,
    /// Windows had no memory for it.
    refused: bool,
    pub(super) text: String,
}

impl Left {
    /// Whether it ended because there was no memory: that is no crash, and another start would find as little.
    pub(super) fn wanted_memory(&self, ended: ExitStatus) -> bool {
        /// `STATUS_NO_MEMORY`, `STATUS_INSUFFICIENT_RESOURCES`, `STATUS_COMMITMENT_LIMIT`.
        const NONE_LEFT: [u32; 3] = [0xC000_0017, 0xC000_009A, 0xC000_012D];
        ended.code().is_some_and(|code| NONE_LEFT.contains(&(code as u32))) || self.refused && is_crash(ended)
    }
}

pub(super) fn left(folder: &Path) -> Left {
    read(std::fs::read(folder.join(NOTE)).map_or_else(|_| String::new(), |bytes| String::from_utf8_lossy(&bytes).into_owned()))
}

fn read(text: String) -> Left {
    let program = |line: &str| {
        let mut words = line.strip_prefix("thread ")?.split(' ').skip(1);
        let hash = u64::from_str_radix(words.next()?, 16).ok().filter(|&hash| hash != 0)?;
        Some((hash, words.next()? == "alone"))
    };
    let in_hand = text.lines().filter_map(program).collect();
    let crash = text.lines().find_map(|line| line.strip_prefix("crash ")).map(|said| said.trim().to_owned());
    let named = crash.as_deref().and_then(|said| u64::from_str_radix(said.split_once(", program ")?.1.get(..16)?, 16).ok());
    let refused = text.lines().filter_map(|line| line.strip_prefix(REFUSED)).any(|bytes| bytes.trim() != "0");
    Left { in_hand, crash, named, refused, text }
}

fn numbers(said: &str) -> BTreeSet<u64> {
    said.split(',').filter_map(|number| u64::from_str_radix(number.trim(), 16).ok()).collect()
}

fn words(numbers: &BTreeSet<u64>) -> String {
    numbers.iter().map(|hash| format!("{hash:016x}")).collect::<Vec<_>>().join(",")
}

/// The crashes so far, and what follows from them for the next start.
pub(super) struct Tries {
    most: u32,
    /// A program is left out when it was alone at so many crashes.
    enough: u32,
    pub(super) crashes: u32,
    nameless: u32,
    /// Crashes with several programs in hand, or none.
    unexplained: u32,
    alone: BTreeSet<u64>,
    was_alone: BTreeMap<u64, u32>,
    without: BTreeSet<u64>,
}

impl Tries {
    /// For the pack, which the game cannot do without.
    pub(super) fn of_the_pack() -> Self {
        Self::asked(MOST, 2)
    }

    /// For the small packs, which it can: they are not waited for so long.
    pub(super) fn of_a_few() -> Self {
        Self::asked(4, 1)
    }

    fn asked(most: u32, enough: u32) -> Self {
        let again = std::env::var_os(AGAIN).is_none() || xiaohu_native_core::switch::on(AGAIN);
        Self::of(if again { most } else { 1 }, enough)
    }

    fn of(most: u32, enough: u32) -> Self {
        Self { most, enough, crashes: 0, nameless: 0, unexplained: 0, alone: BTreeSet::new(), was_alone: BTreeMap::new(), without: BTreeSet::new() }
    }

    /// It crashed. Whether it is to be started again.
    pub(super) fn crashed(&mut self, left: &Left) -> bool {
        self.crashes += 1;
        self.nameless += u32::from(left.in_hand.is_empty());
        // (A thread that converts nothing, as another program's library may bring one, says nothing against the program that was alone just then.)
        let blamed = |hash: u64, alone: bool| alone && left.named.is_none_or(|named| named == hash);
        self.unexplained += u32::from(!left.in_hand.iter().any(|&(hash, alone)| blamed(hash, alone)));
        for &(hash, alone) in &left.in_hand {
            let times = self.was_alone.entry(hash).or_default();
            *times += u32::from(blamed(hash, alone));
            if *times >= self.enough {
                self.without.insert(hash);
                self.alone.remove(&hash);
            } else {
                self.alone.insert(hash);
            }
        }
        self.crashes < self.most && self.nameless < NAMELESS
    }

    /// How many threads the next one has. `None`: as many as ever. (What crashes with no single program to blame may be too much at once for this PC.)
    fn threads(&self) -> Option<usize> {
        match self.unexplained {
            0 | 1 => None,
            2 => Some(2),
            _ => Some(1),
        }
    }

    /// Says all that to the process that is started next.
    pub(super) fn tell(&self, next: &mut Command) {
        let threads = self.threads().map_or(String::new(), |n| n.to_string());
        for (name, value) in [(ALONE, words(&self.alone)), (WITHOUT, words(&self.without)), (THREADS, threads)] {
            if value.is_empty() {
                next.env_remove(name);
            } else {
                next.env(name, value);
            }
        }
    }

    /// The programs that are left out, for the log.
    pub(super) fn left_out(&self) -> Option<String> {
        (!self.without.is_empty()).then(|| words(&self.without))
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::process::ExitStatusExt;

    use super::*;

    fn at(in_hand: &[(u64, bool)]) -> Left {
        Left { in_hand: in_hand.to_vec(), ..Left::default() }
    }

    #[test]
    fn a_crash_is_what_windows_ends_a_process_for() {
        let is = |code: u32| is_crash(ExitStatus::from_raw(code));
        // An access violation, an order the processor does not know, a broken heap, a full stack, memory that was refused.
        assert!([0xC000_0005, 0xC000_001D, 0xC000_0374, 0xC000_00FD, 0xC000_0409].into_iter().all(is));
        // Done, our own refusal, a panic, ended by somebody, a console that was closed.
        assert!(![0, 1, 101, u32::MAX, 0xC000_013A].into_iter().any(is));
    }

    #[test]
    fn a_note_is_read_as_it_is_written() {
        let rows = [row(0, 0x0123_4567_89ab_cdef, false), row(1, 0, false), row(2, 7, true)].concat();
        let rows = String::from_utf8(rows).unwrap();
        assert!(rows.lines().count() == 3 && rows.lines().all(|line| line.len() == ROW - 1));
        let said = "0xc0000005 in some.dll+0x12, thread 002, program 0000000000000007, reading 0x8";
        let left = read(format!("making render.pack\nconverting on 3 threads\n{rows}crash {said}\n"));
        assert_eq!(left.in_hand, [(0x0123_4567_89ab_cdef, false), (7, true)]);
        assert_eq!((left.crash.as_deref(), left.named, left.refused), (Some(said), Some(7), false));
        // Cut anywhere, or none at all.
        assert!(read("thread 001 00".into()).in_hand.is_empty() && read(String::new()).crash.is_none());
    }

    /// Memory that was refused ends a process as a crash does, and is none.
    #[test]
    fn want_of_memory_is_no_crash() {
        let ended = |code: u32| ExitStatus::from_raw(code);
        let note = |bytes: usize| read(format!("making render.pack\n{}", String::from_utf8_lossy(&refusal(bytes))));
        assert!(note(4096).wanted_memory(ended(0xC000_0409)) && !note(0).wanted_memory(ended(0xC000_0409)));
        assert!(note(0).wanted_memory(ended(0xC000_012D)) && !note(4096).wanted_memory(ended(1)));
    }

    /// Another program's thread crashes while a good one is alone: that one is not left out for it.
    #[test]
    fn a_crash_in_another_thread_blames_no_program() {
        let mut t = Tries::of(MOST, 2);
        let other = Left { named: Some(0), ..at(&[(1, true)]) };
        assert_eq!((1..100).find(|_| !t.crashed(&other)), Some(MOST));
        assert_eq!((t.left_out(), t.threads()), (None, Some(1)));
    }

    /// One bad program among many: those in hand come alone, the bad one is there twice, and then the others go on as ever.
    #[test]
    fn a_program_that_crashes_twice_alone_is_left_out() {
        let mut t = Tries::of(MOST, 2);
        assert!(t.crashed(&at(&[(1, false), (2, false), (3, false)])));
        assert_eq!((words(&t.alone).as_str(), t.left_out(), t.threads()), ("0000000000000001,0000000000000002,0000000000000003", None, None));
        assert!(t.crashed(&at(&[(2, true)])));
        assert_eq!((t.alone.contains(&2), t.left_out()), (true, None), "once may be chance");
        assert!(t.crashed(&at(&[(2, true)])));
        assert_eq!((t.alone.contains(&2), t.left_out().as_deref(), t.threads()), (false, Some("0000000000000002"), None));
    }

    /// A PC that is not stable: another program each time. None is left out, and there are fewer threads.
    #[test]
    fn crashes_here_and_there_leave_nothing_out() {
        let mut t = Tries::of(MOST, 2);
        let threads: Vec<_> = (0..3).map(|n| (t.crashed(&at(&[(10 * n + 1, false), (10 * n + 2, false)])), t.threads())).collect();
        assert_eq!(threads, [(true, None), (true, Some(2)), (true, Some(1))]);
        assert!(t.crashed(&at(&[(41, true)])) && t.crashed(&at(&[(51, true)])));
        assert_eq!((t.left_out(), t.threads()), (None, Some(1)));
    }

    #[test]
    fn it_comes_to_an_end() {
        let count = |mut t: Tries, left: &dyn Fn(u32) -> Left| (1..100).find(|&n| !t.crashed(&left(n))).unwrap();
        assert_eq!(count(Tries::of(MOST, 2), &|n| at(&[(n.into(), true)])), MOST);
        assert_eq!(count(Tries::of(MOST, 2), &|_| at(&[])), NAMELESS, "no program was in hand");
        assert_eq!(count(Tries::of(4, 1), &|n| at(&[(n.into(), true)])), 4);
        assert_eq!(count(Tries::of(1, 2), &|_| at(&[(1, false)])), 1, "not again, if nobody wants that");
    }

    #[test]
    fn the_next_process_is_told() {
        let mut t = Tries::of(MOST, 1);
        t.crashed(&at(&[(1, false), (0xab, true)]));
        let mut next = Command::new("none");
        t.tell(&mut next);
        let told = |name: &str| next.get_envs().find(|(has, _)| *has == name).and_then(|(_, value)| value).map(|value| value.to_string_lossy().into_owned());
        assert_eq!([ALONE, WITHOUT, THREADS].map(told), [Some("0000000000000001".to_owned()), Some("00000000000000ab".to_owned()), None]);
        assert_eq!(numbers("0000000000000001,00000000000000ab, x"), [1, 0xab].into());
    }
}
