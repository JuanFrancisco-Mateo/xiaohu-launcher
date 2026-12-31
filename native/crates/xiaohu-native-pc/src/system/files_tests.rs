use super::*;
use std::path::PathBuf;

/// A folder of a test's own, which goes with it.
pub(in crate::system) struct Folder(pub(in crate::system) PathBuf);
impl Folder {
    pub(in crate::system) fn new(name: &str) -> Folder {
        let folder = std::env::temp_dir().join(format!("xiaohu-native-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }

    /// Makes a file of these bytes and opens it as the engine does.
    pub(in crate::system) fn file(&self, name: &str, bytes: &[u8]) -> &'static GameFile {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        open_at(&path)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A file whose copy in memory is another than what the drive has: `kept` is what reads get, `drive` what is there past Windows' memory.
pub(in crate::system) fn went_bad(kept: &Path, drive: &Path) -> &'static File {
    let wide = |path: &Path| path.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let mut file = File::open(&wide(kept), &format!("g:\\{}", kept.file_name().unwrap().to_string_lossy())).unwrap();
    file.path = wide(drive).into();
    Box::leak(Box::new(file))
}

/// Any part of a file is had from the drive as it is from memory, and what is behind its end is not.
#[test]
fn the_drive_gives_the_same_bytes() {
    let folder = Folder::new("drive");
    let all = bytes(20_000, 3);
    let file = folder.file("a.bin", &all).file();
    for (at, n) in [(0, 20_000), (0, 1), (4096, 4096), (4095, 2), (5000, 9001), (19_999, 1)] {
        assert_eq!(file.from_drive(at, n).unwrap(), all[at as usize..][..n], "{at} {n}");
    }
    for (at, n) in [(19_999, 2), (20_000, 1), (16_384, 4096), (40_960, 10)] {
        assert!(file.from_drive(at, n).is_err(), "{at} {n}");
    }
}

/// Read past Windows' memory a file has the same bytes, wherever a read begins and ends, for many threads at once; and behind its end there is nothing.
#[test]
fn a_file_read_past_the_cache_is_the_same() {
    let folder = Folder::new("past");
    let all = bytes(300_001, 7);
    let path = folder.0.join("a.bin");
    std::fs::write(&path, &all).unwrap();
    let wide = path.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let file = File::open(&wide, "").unwrap().past_the_cache();
    assert!(file.past, "the drive for temporary files can be read so");
    std::thread::scope(|s| {
        for t in 0..4 {
            let (file, all) = (&file, &all);
            s.spawn(move || {
                for (at, n) in [(0, 1), (0, 300_001), (4096, 4096), (4095, 2), (64 * 77, 70_000), (300_000, 1), (8191, 4097), (5, 0)] {
                    let mut out = vec![t; n];
                    file.read_once(at, &mut out).unwrap();
                    assert!(out == all[at as usize..][..n], "{at} {n}");
                }
            });
        }
    });
    for (at, n) in [(300_000, 2), (300_001, 1), (400_000, 10), (299_000, 5000)] {
        assert!(file.read_once(at, &mut vec![0; n]).is_err(), "{at} {n}");
    }
}

/// Whatever Windows is told of how a file is read, its bytes are the same.
#[test]
fn a_file_read_here_and_there_is_the_same() {
    let folder = Folder::new("random");
    let all = bytes(300_000, 5);
    let path = folder.0.join("a.bin");
    std::fs::write(&path, &all).unwrap();
    let wide = path.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let mut file = File::open(&wide, "g:\\a.bin").unwrap();
    file.free = Mutex::new(vec![File::opened(&wide, FILE_FLAG_RANDOM_ACCESS).unwrap()]);
    for (at, n) in [(200_000, 100_000), (0, 1), (299_999, 1), (4095, 70_000), (0, 300_000)] {
        let mut out = vec![0; n];
        file.read(at, &mut out).unwrap();
        assert!(out == all[at as usize..][..n], "{at} {n}");
    }
}

/// Somebody has a file for himself for a moment: it is not one that is not there. One that is not there is not waited for.
#[test]
fn a_file_somebody_holds_is_waited_for() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let folder = Folder::new("held");
    let path = folder.0.join("a.bin");
    std::fs::write(&path, b"there").unwrap();
    let wide = |path: &Path| path.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
    assert!(File::open(&wide(&path), "g:\\a.bin").is_err_and(|why| is_held(&why)));
    let ends = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        drop(held);
    });
    assert_eq!(open_patiently(&wide(&path), "g:\\a.bin").unwrap().bytes, 5);
    ends.join().unwrap();
    let began = std::time::Instant::now();
    assert!(open_patiently(&wide(&folder.0.join("none.bin")), "g:\\none.bin").is_err());
    assert!(began.elapsed() < Duration::from_millis(200));
}

pub(in crate::system) fn open_at(path: &Path) -> &'static GameFile {
    let there: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let name = format!("g:\\{}", path.file_name().unwrap().to_string_lossy());
    Box::leak(Box::new(GameFile::new(File::open(&there, &name).unwrap()).unwrap()))
}

/// The same of a pool of textures with something of mods laid over it.
pub(in crate::system) fn open_over(path: &Path, laid: &'static Laid) -> &'static GameFile {
    let there: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    Box::leak(Box::new(GameFile::new(File::open(&there, "g:\\pool.ttpf").unwrap().under(Some(laid))).unwrap()))
}

/// The threads that read, for all tests.
pub(in crate::system) fn threads() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| reads::install(3, None).unwrap());
}

/// Bytes that are not alike.
pub(in crate::system) fn bytes(n: usize, seed: u32) -> Vec<u8> {
    let mut x = seed | 1;
    let next = || {
        x = x.wrapping_mul(0x9E37_79B1).rotate_left(13) ^ 0x5bd1_e995;
        (x >> 7) as u8
    };
    std::iter::repeat_with(next).take(n).collect()
}

/// A zlib stream that says these bytes as they are.
pub(in crate::system) fn stream(bytes: &[u8]) -> Vec<u8> {
    let mut all = vec![0x78, 0x01];
    let mut parts = bytes.chunks(0xFFFF).peekable();
    while let Some(part) = parts.next() {
        all.push(u8::from(parts.peek().is_none()));
        all.extend_from_slice(&(part.len() as u16).to_le_bytes());
        all.extend_from_slice(&(!(part.len() as u16)).to_le_bytes());
        all.extend_from_slice(part);
    }
    let (a, b) = bytes.iter().fold((1u32, 0u32), |(a, b), &byte| {
        let a = (a + u32::from(byte)) % 65521;
        (a, (b + a) % 65521)
    });
    all.extend_from_slice(&(b << 16 | a).to_be_bytes());
    all
}

/// A packed file of these blocks: each one's kind, and what it says.
pub(in crate::system) fn packed(blocks: &[(u64, Vec<u8>)]) -> Vec<u8> {
    let head = BEFORE + (blocks.len() + 1) * 8 + 16;
    let (mut place, mut first) = (head.next_multiple_of(STEP as usize), 0usize);
    let (mut words, mut data) = (Vec::new(), Vec::new());
    for (kind, says) in blocks {
        assert!(says.len().is_multiple_of(PART as usize));
        let stored = if *kind == 0 { says.clone() } else { stream(says) };
        let room = stored.len().next_multiple_of(STEP as usize);
        let unused = if *kind == 0 { 0 } else { (room - stored.len()) as u64 };
        words.push(place as u64 / STEP | kind << 26 | (first as u64 / PART) << 30 | unused << 52);
        data.resize(place, 0);
        data.extend_from_slice(&stored);
        place += room;
        first += says.len();
    }
    words.push(place as u64 / STEP | (first as u64 / PART) << 30);
    data.resize(place, 0);
    data[..4].copy_from_slice(PACKED);
    data[4..8].copy_from_slice(&(words.len() as u32).to_le_bytes());
    data[8..16].copy_from_slice(&(first as u64).to_le_bytes());
    for (i, word) in words.iter().enumerate() {
        data[BEFORE + i * 8..BEFORE + i * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }
    let first_bytes = BEFORE + words.len() * 8;
    data[first_bytes..first_bytes + 16].copy_from_slice(b"behind its table");
    data
}

#[test]
fn the_folder_for_photos_can_always_be_listed() {
    let home = std::env::temp_dir().join(format!("xiaohu_native_listed_{}", std::process::id()));
    let storage = home.join("storage");
    KEPT.set(storage.to_string_lossy().into_owned()).unwrap();
    let list = |folder: &Path| {
        let name: Vec<u16> = folder.join("*").as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: a structure of numbers, and room for the answer.
        let mut about: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
        let found = first_in(name.as_ptr(), &mut about);
        let why = io::Error::last_os_error().raw_os_error();
        if found == INVALID_HANDLE_VALUE {
            return Err(why);
        }
        // SAFETY: its own.
        unsafe { windows_sys::Win32::Storage::FileSystem::FindClose(found) };
        Ok(about.cFileName[0])
    };
    assert!(!storage.exists());
    assert_eq!(list(&storage), Ok(u16::from(b'.')));
    assert!(storage.is_dir());
    // Another is not made, and the engine can ask why it cannot be listed (3: there is no such path).
    assert_eq!(list(&home.join("other")), Err(Some(3)));
    assert!(!home.join("other").exists());
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn a_path_goes_to_its_drive() {
    let drives = [Drive::new(b'g', Path::new(r"C:\a game")), Drive::new(b't', Path::new(r"D:\while\"))];
    let real = |path: &str| String::from_utf16(&real(&drives, r"G:\Xiaohu Native\data\storage", &spelled(path))).unwrap();
    assert_eq!(real("g:/common/data.meta"), r"C:\a game\common\data.meta");
    assert_eq!(real(r"G:\one\two"), r"C:\a game\one\two");
    assert_eq!(real("G://settings/"), r"C:\a game\settings\");
    assert_eq!(real("xg:/xbs_splash.png"), r"C:\a game\xbs_splash.png");
    assert_eq!(real("XG:/Data/Levels/A.RPF"), r"C:\a game\Data\Levels\A.RPF");
    assert_eq!(real("/??/XG:/Data/A.RPF"), r"C:\a game\Data\A.RPF");
    assert_eq!(real(r"\??\xg:\data\a.rpf"), r"C:\a game\data\a.rpf");
    assert_eq!(real("g:"), r"C:\a game\");
    assert_eq!(real("/??/T:"), r"D:\while\");
    assert_eq!(real(r"\??\t:\x.tmp"), r"D:\while\x.tmp");
    assert_eq!(real("/?/T:"), r"D:\while\");
    assert_eq!(real(r"\\?\g:\x"), r"C:\a game\x");
    // A drive of the player's may have the same letter: what the game keeps there is where it was told.
    assert_eq!(real(r"G:\Xiaohu Native\data\storage\settings/settings.xml"), r"G:\Xiaohu Native\data\storage\settings\settings.xml");
    assert_eq!(real(r"g:\xiaohu native\data\STORAGE"), r"g:\xiaohu native\data\STORAGE");
    // (It is told of it with this start, or it would take the drive for its own.)
    assert_eq!(real(r"\\?\G:\Xiaohu Native\data\storage\settings/settings.xml"), r"G:\Xiaohu Native\data\storage\settings\settings.xml");
    assert_eq!(real(r"\\?\G:\Xiaohu Native\data\storage"), r"G:\Xiaohu Native\data\storage");
    assert_eq!(real(r"G:\Xiaohu Native\data\storages\x"), r"C:\a game\Xiaohu Native\data\storages\x");
    assert_eq!(real(r"G:\Xiaohu Native"), r"C:\a game\Xiaohu Native");
    // What is on none of them stays as it is.
    assert_eq!(real("D:/LocalDumps"), r"D:\LocalDumps");
    assert_eq!(real("a name.txt"), "a name.txt");
    assert_eq!(real(""), "");
}

/// A file that is not packed is read as it is, in pieces if it is long, and not beyond its end.
#[test]
fn a_plain_file_is_read_anywhere() {
    threads();
    let folder = Folder::new("plain");
    let says = bytes(70_000, 7);
    let file = folder.file("Plain.DAT", &says);
    assert_eq!((file.bytes, &*file.file.name, &file.mark[..]), (70_000, "g:\\plain.dat", &says[..16]));
    assert!(file.time > 0 && file.table().is_empty());
    let mut out = vec![0; 30_001];
    read(file, 12_345, out.as_mut_ptr(), 30_001);
    assert_eq!(out, says[12_345..42_346]);
    assert_eq!(file.reads(0, 0, 70_000).unwrap().len(), 1);
    assert!(file.reads(1, 0, 70_000).is_none());
    assert!(file.reads(70_000, 0, 0).unwrap().is_empty());
}

#[test]
fn a_read_past_the_end_fills_out_with_noughts() {
    threads();
    let folder = Folder::new("past-end");
    let file = folder.file("short.dat", &bytes(64, 3));
    let mut out = vec![0xCCu8; 16];
    read(file, 64, out.as_mut_ptr(), 16);
    assert!(out.iter().all(|&b| b == 0), "expected zeroes, got {out:?}");
}

#[test]
fn zero_past_eof_switch_defaults_on() {
    assert!(zero_past_eof_of(None));
    assert!(zero_past_eof_of(Some("1")));
    for off in ["0", "off", "false", "no"] {
        assert!(!zero_past_eof_of(Some(off)), "{off:?}");
    }
}

/// Of a packed one, the bytes asked for come out of its blocks.
#[test]
fn a_packed_file_is_read_by_its_blocks() {
    threads();
    let folder = Folder::new("packed");
    let parts = [(0, bytes(8192, 1)), (8, bytes(12_288, 2)), (10, bytes(4096, 3)), (0, bytes(4096, 4)), (0, bytes(16_384, 5)), (8, bytes(131_072, 6))];
    let says: Vec<u8> = parts.iter().flat_map(|(_, says)| says.clone()).collect();
    let file = folder.file("packed.bin", &packed(&parts));
    assert_eq!((file.bytes, file.table().len(), &file.mark), (says.len() as u64, 7, b"behind its table"));
    let get = |at: usize, n: usize| {
        let mut out = vec![0xCC; n];
        read(file, at as u64, out.as_mut_ptr(), n as u32);
        out
    };
    assert_eq!(get(0, says.len()), says);
    // How it begins is what its first block says. (What stands behind its table is something else.)
    assert_eq!(get(0, 16), says[..16]);
    // One packed block, and two that are not with what is between them.
    assert_eq!(get(8192, 12_288), says[8192..20_480]);
    assert_eq!(get(100, 8092 + 12_288 + 4096 + 50), says[100..24_626]);
    assert_eq!(get(24_600, 5000), says[24_600..29_600]);
    let count = |at: u64, n: u64| file.reads(at, 0, n).map(|reads| reads.len());
    assert_eq!((count(0, says.len() as u64), count(8192, 12_288), count(24_600, 5000)), (Some(6), Some(1), Some(2)));
    // A packed one can only be had whole, and there is nothing behind the last one.
    assert_eq!((count(8192, 100), count(9000, 11_480), count(0, says.len() as u64 + 1)), (None, None, None));
}

#[test]
fn a_file_with_a_table_beyond_its_end_is_not_opened() {
    let folder = Folder::new("broken");
    let path = folder.0.join("broken.bin");
    let mut all = PACKED.to_vec();
    all.extend_from_slice(&1000u32.to_le_bytes());
    all.resize(600, 0);
    std::fs::write(&path, all).unwrap();
    let there: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    assert!(GameFile::new(File::open(&there, "").unwrap()).is_err());
}

/// Many files at once, by several threads: each one's place gets its file, and who waits is told once.
#[test]
fn many_files_are_opened_at_once() {
    use windows_sys::Win32::System::Threading::CreateEventW;
    let folder = Folder::new("many");
    for i in 0..6 {
        std::fs::write(folder.0.join(format!("{i}.x")), vec![i as u8; 100 + i]).unwrap();
    }
    let names: Vec<_> = (0..8).map(|i| std::ffi::CString::new(folder.0.join(format!("{i}.x")).to_str().unwrap()).unwrap()).collect();
    let paths: Vec<*const c_char> = names.iter().map(|name| name.as_ptr()).chain([std::ptr::null()]).collect();
    // SAFETY: an event of this test's.
    let done = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    let left = Left { parts: std::sync::atomic::AtomicU32::new(3 | 0x8000_0000), _0: 0, done };
    let mut files = [std::ptr::dangling::<GameFile>(); 9];
    let there = files.as_mut_ptr() as usize;
    std::thread::scope(|scope| {
        for (i, paths) in paths.chunks(3).enumerate() {
            let many = Many { _0: [0; 4], paths: paths.as_ptr(), count: 3, left: &left, first: i * 3, files: there as *mut _ };
            let many = &raw const many as usize;
            assert_eq!(scope.spawn(move || open_many(many as *const Many)).join().unwrap(), 1);
        }
    });
    assert_eq!(left.parts.load(Relaxed), 0x8000_0000);
    // SAFETY: the event, and files that were opened for good.
    unsafe {
        assert_eq!(windows_sys::Win32::System::Threading::WaitForSingleObject(done, 0), 0);
        for (i, file) in files.iter().enumerate() {
            assert_eq!(file.as_ref().map(|file| file.bytes), (i < 6).then_some(100 + i as u64), "{i}");
        }
        CloseHandle(done);
    }
}

/// Every file of the game's can be opened, and a block of every kind in it be read.
#[test]
#[ignore = "needs the game's folder (XIAOHU_NATIVE_TEST_GAME)"]
fn the_games_own_files_can_be_read() {
    threads();
    let mut folders = vec![PathBuf::from(std::env::var("XIAOHU_NATIVE_TEST_GAME").unwrap())];
    let (mut files, mut blocks, mut bytes) = (0, [0; 16], 0);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap()) {
            if entry.file_type().unwrap().is_dir() {
                folders.push(entry.path());
                continue;
            }
            let file = open_at(&entry.path());
            files += 1;
            let table = file.table();
            let step = (table.len() / 150).max(1);
            for i in (0..table.len().saturating_sub(1)).step_by(step) {
                let block = Block::between(table[i], table[i + 1]);
                let mut out = vec![0; block.bytes as usize];
                let reads = file.reads(block.first, out.as_mut_ptr() as usize, block.bytes).unwrap();
                assert!(block.packing.is_some() && reads.len() == usize::from(block.bytes != 0), "{} block {i}: {block:?}", file.file.name);
                assert!(reads::now(reads), "{} block {i}: {block:?}", file.file.name);
                blocks[(table[i] >> 26 & 0xF) as usize] += 1;
                bytes += out.len();
            }
        }
    }
    println!("{files} files, blocks by kind {blocks:?}, {} MiB", bytes >> 20);
    assert!(files > 100 && blocks[8] > 1000 && blocks[1] > 100 && blocks[7] > 10);
}

/// Blocks of the game's files that lie one behind the other are the same whether many are asked for at once or each by itself.
#[test]
#[ignore = "needs the game's folder (XIAOHU_NATIVE_TEST_GAME)"]
fn the_games_own_files_are_the_same_read_together() {
    const LINE: usize = 64;
    threads();
    let mut folders = vec![PathBuf::from(std::env::var("XIAOHU_NATIVE_TEST_GAME").unwrap())];
    let (mut lines, mut blocks, before) = (0, 0, reads::together());
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap()) {
            if entry.file_type().unwrap().is_dir() {
                folders.push(entry.path());
                continue;
            }
            let file = open_at(&entry.path());
            let table = file.table();
            let count = table.len().saturating_sub(1);
            for first in (0..count.saturating_sub(LINE)).step_by((count / 4).max(LINE)) {
                let line: Vec<Block> = (first..first + LINE).map(|i| Block::between(table[i], table[i + 1])).collect();
                let read = |out: &mut [Vec<u8>], at_once: bool| {
                    let all = line.iter().zip(out).flat_map(|(block, out)| file.reads(block.first, out.as_mut_ptr() as usize, block.bytes).unwrap());
                    if at_once { reads::now(all.collect()) } else { all.collect::<Vec<_>>().into_iter().all(|one| reads::now(vec![one])) }
                };
                let mut out = [(); 2].map(|()| line.iter().map(|block| vec![1; block.bytes as usize]).collect::<Vec<_>>());
                assert!(read(&mut out[0], false) && read(&mut out[1], true), "{} from block {first} on", file.file.name);
                assert!(out[0] == out[1], "{} from block {first} on", file.file.name);
                (lines, blocks) = (lines + 1, blocks + LINE);
            }
        }
    }
    let together = reads::together() - before;
    println!("{lines} lines of {LINE} blocks, {together} of {blocks} blocks read together with the one before");
    assert!(lines > 50 && together > 0);
}

/// What a mod's own `NtReadFile` found: how many reads, and how many of them had not ended when Windows answered.
static SEEN: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static WINDOWS_OWN: AtomicU64 = AtomicU64::new(0);
/// Reads of this many bytes are the test's.
const ODD: u32 = 40_961;

type NtRead = unsafe extern "system" fn(HANDLE, HANDLE, usize, usize, *mut [usize; 2], *mut u8, u32, *const i64, *const u32) -> i32;

/// As mods do it: changes what was read, if it is there.
unsafe extern "system" fn mods_own(
    file: HANDLE, event: HANDLE, apc: usize, with: usize, status: *mut [usize; 2], out: *mut u8, bytes: u32, at: *const i64, key: *const u32,
) -> i32 {
    // SAFETY: Windows' function, called as it was to be; `out` has what it says was read.
    unsafe {
        let own: NtRead = std::mem::transmute(WINDOWS_OWN.load(Relaxed) as usize);
        let answer = own(file, event, apc, with, status, out, bytes, at, key);
        if bytes == ODD {
            SEEN[0].fetch_add(1, Relaxed);
            if answer == 0 {
                out.write(!out.read());
            } else {
                SEEN[1].fetch_add(1, Relaxed);
            }
        }
        answer
    }
}

/// Every read has ended when Windows answers: the reading thread has waited itself, none of Windows' own did. A mod can change what was read then.
#[test]
fn a_read_ends_before_windows_answers() {
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    let folder = Folder::new("mods-reads");
    let all = bytes(ODD as usize * 64, 77);
    let path = folder.0.join("a.bin");
    std::fs::write(&path, &all).unwrap();
    let there: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let file = File::open(&there, "g:\\a.bin").unwrap();
    let slot = crate::system::file_reads::slot().expect("kernelbase.dll reads by NtReadFile");
    let put = |to: usize| {
        let mut was = 0;
        // SAFETY: one word of a library's import table, which no thread sees half written.
        unsafe {
            assert_ne!(VirtualProtect(slot.cast(), 8, PAGE_READWRITE, &mut was), 0);
            let old = (*slot.cast::<AtomicU64>()).swap(to as u64, Relaxed);
            VirtualProtect(slot.cast(), 8, was, &mut was);
            old as usize
        }
    };
    // SAFETY: a plain read of that word.
    WINDOWS_OWN.store(unsafe { slot.read() } as u64, Relaxed);
    let own = put(mods_own as *const () as usize);
    let right = std::thread::scope(|threads| {
        let readers: Vec<_> = (0..8usize)
            .map(|lane| {
                let (file, all) = (&file, &all);
                threads.spawn(move || {
                    (lane..64).step_by(8).all(|i| {
                        let (at, mut out) = (i * ODD as usize, vec![0; ODD as usize]);
                        file.read(at as u64, &mut out).unwrap();
                        out[0] == !all[at] && out[1..] == all[at + 1..at + ODD as usize]
                    })
                })
            })
            .collect();
        readers.into_iter().all(|reader| reader.join().unwrap())
    });
    put(own);
    assert!(right, "changed, each at its own place");
    assert_eq!([SEEN[0].load(Relaxed), SEEN[1].load(Relaxed)], [64, 0]);
    // Behind the end there is nothing, and a read over the end says so.
    assert_eq!(file.some(all.len() as u64, &mut [0; 8]).unwrap(), 0);
    assert_eq!(file.read(all.len() as u64 - 4, &mut [0; 8]).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    // As many handles as there were reads at once, and all of them are free again.
    assert!((1..=8).contains(&file.free.lock().unwrap().len()));
}

/// A mod for textures, as the game's program meets one: it waits for the first call for the storage service and puts functions of its own before those that
/// open a file, make a queue and take a request.
mod a_mod {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};

    /// The program's own word for the service, behind another one.
    pub(super) static WORDS: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
    /// Ours that it calls on to: open, make, take.
    static OURS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
    pub(super) static FILE: AtomicUsize = AtomicUsize::new(0);
    pub(super) static NAME: Mutex<String> = Mutex::new(String::new());
    /// What it adds, and from which byte of the file on.
    pub(super) static ADDED: OnceLock<(u64, Vec<u8>)> = OnceLock::new();
    pub(super) static SEEN: AtomicUsize = AtomicUsize::new(0);
    pub(super) static SWALLOWS: AtomicBool = AtomicBool::new(false);

    type Get = extern "system" fn(usize, *mut usize) -> i32;
    type Open = extern "system" fn(usize, *const u16, usize, *mut usize) -> i32;
    type Make = extern "system" fn(usize, usize, usize, *mut usize) -> i32;
    type Take = extern "system" fn(usize, *const [u64; 9]);

    /// Function `which` of an object is its own from now on, once.
    unsafe fn before(object: usize, which: usize, own: usize, ours: &AtomicUsize) {
        // SAFETY: an object, which begins with where its functions are.
        let function = unsafe { &*(*(object as *const *const AtomicUsize)).add(which) };
        if function.load(SeqCst) != own {
            ours.store(function.swap(own, SeqCst), SeqCst);
        }
    }

    pub(super) fn arms() {
        WORDS[1].store(first as *const () as usize, SeqCst);
    }

    extern "system" fn first(which: usize, out: *mut usize) -> i32 {
        let ours = storage::get_factory as *const () as usize;
        // SAFETY: the service's function, and the caller's place.
        unsafe {
            let answer = std::mem::transmute::<usize, Get>(ours)(which, out);
            assert_eq!(answer, 0);
            before(*out, 10, make as *const () as usize, &OURS[1]);
            before(*out, 4, open as *const () as usize, &OURS[0]);
        }
        WORDS[1].store(ours, SeqCst);
        0
    }

    extern "system" fn open(factory: usize, path: *const u16, which: usize, out: *mut usize) -> i32 {
        // SAFETY: ours, called as it was to be.
        unsafe {
            let answer = std::mem::transmute::<usize, Open>(OURS[0].load(SeqCst))(factory, path, which, out);
            *NAME.lock().unwrap() = wide(path);
            FILE.store(*out, SeqCst);
            answer
        }
    }

    extern "system" fn make(factory: usize, about: usize, which: usize, out: *mut usize) -> i32 {
        // SAFETY: ours, called as it was to be.
        unsafe {
            let answer = std::mem::transmute::<usize, Make>(OURS[1].load(SeqCst))(factory, about, which, out);
            before(*out, 3, take as *const () as usize, &OURS[2]);
            answer
        }
    }

    extern "system" fn take(queue: usize, request: *const [u64; 9]) {
        SEEN.fetch_add(1, SeqCst);
        if SWALLOWS.load(SeqCst) {
            return;
        }
        // SAFETY: a request of nine words, and ours, which takes one.
        unsafe {
            let mut request = *request;
            let (from, at) = (request[4], request[5]);
            let (first, added) = ADDED.get().unwrap();
            if from == FILE.load(SeqCst) as u64 && at >= *first {
                request[0] |= 1 << 22;
                request[4] = added[(at - first) as usize..].as_ptr() as u64;
                request[5] = 0;
            }
            std::mem::transmute::<usize, Take>(OURS[2].load(SeqCst))(queue, &request);
        }
    }
}

/// A mod that comes a little late still shows the game a longer file; what is packed goes past it; and what it swallows is nought.
#[test]
fn a_mod_adds_to_a_file_of_textures() {
    use std::sync::atomic::Ordering::SeqCst;
    threads();
    let folder = Folder::new("a-mods-textures");
    let parts = [(0, bytes(8192, 11)), (8, bytes(12_288, 12)), (0, bytes(4096, 13))];
    let says: Vec<u8> = parts.iter().flat_map(|(_, says)| says.clone()).collect();
    let file = packed(&parts);
    let (stored, added) = (file.len() as u64, bytes(8192, 14));
    let path = folder.0.join("some.ttpf");
    std::fs::write(&path, &file).unwrap();
    a_mod::ADDED.set((stored, added.clone())).unwrap();

    // The word of the program's stands behind another, as if that were where it is mapped.
    a_mod::WORDS[1].store(storage::get_factory as *const () as usize, SeqCst);
    let mut out = 0usize;
    // SAFETY: the service's function, and a place.
    let ask = |out: &mut usize| unsafe { std::mem::transmute::<usize, extern "system" fn(usize, *mut usize) -> i32>(storage::get_factory as *const () as usize)(0, out) };
    assert!(ask(&mut out) < 0 && out == 0, "without mods there is no such service");
    storage::come();
    storage::slot_is(8);
    storage::are_in(a_mod::WORDS.as_ptr() as usize, true);
    assert!(!storage::wanted("g:\\some.rpf") && !storage::taken());
    let late = std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(60));
        a_mod::arms();
    });
    let name = path.to_str().unwrap().replace("some.ttpf", r".\some.ttpf");
    let there = opened(std::ffi::CString::new(name).unwrap().as_ptr());
    late.join().unwrap();
    assert!(storage::taken());
    assert_eq!(a_mod::NAME.lock().unwrap().as_str(), path.to_str().unwrap(), "without the step that leads nowhere");

    // The object as mods know it: the file, how many bytes, the table and how many words.
    let words = there as *mut u64;
    // SAFETY: the engine's object, which is there for good.
    let (is, long, table, count) = unsafe { (*words, *words.add(1), *words.add(4) as usize as *const u64, *words.add(5) as u32 as usize) };
    assert_eq!((is as usize, long, count), (a_mod::FILE.load(SeqCst), says.len() as u64, 4));
    let word = |place: u64, first: u64| place / STEP | (first / PART) << 30;
    let end = long + added.len() as u64;
    // SAFETY: as many words as it says.
    let mut longer = unsafe { std::slice::from_raw_parts(table, count - 1) }.to_vec();
    longer.extend([word(stored, long), word(stored + added.len() as u64, end)]);
    let longer: &'static [u64] = longer.leak();
    // SAFETY: as a mod does it: the table, how many, how many bytes.
    unsafe {
        words.add(4).write_volatile(longer.as_ptr() as u64);
        words.add(5).cast::<u32>().write_volatile(longer.len() as u32);
        words.add(1).write_volatile(end);
    }

    let get = |at: u64, n: usize| {
        let mut out = vec![0xCC; n];
        read(there, at, out.as_mut_ptr(), n as u32);
        out
    };
    let seen = a_mod::SEEN.load(SeqCst);
    assert_eq!(get(8192, 12_288), says[8192..20_480]);
    assert_eq!(a_mod::SEEN.load(SeqCst), seen, "what is packed goes past it");
    assert_eq!(get(long, 8192), added);
    assert_eq!(get(long + 4096, 100), added[4096..4196]);
    assert_eq!(get(0, end as usize), [says.clone(), added].concat());
    a_mod::SWALLOWS.store(true, SeqCst);
    assert_eq!(get(0, 4096), [0; 4096]);
    a_mod::SWALLOWS.store(false, SeqCst);
    assert_eq!(get(0, 4096), says[..4096]);
}
