//! Textures unpacked before anybody plays: the command `textures-ahead` (docs/PC_SYSTEM.md, "Textures prepared ahead").
//!
//! The starter has it done by the program that makes the game's (`xiaohu-native-maker`), for here is what reads the game's files and unpacks them. It looks through the game's
//! pools of textures, chooses blocks, and lays them into the store where the game finds them ([`super::prepared`]). The game's own files are only read.
//!
//! **Which ones.** What the player's game has asked for goes first, by how often; then the other levels of the same textures; then a table, by the pool, by how coarse a
//! level is and by how long it takes to unpack. Everything is the same list to its end.
//!
//! **In which order.** The best first, a GiB at a time, and each of these as the blocks lie in their files. So one that was stopped has the best of it, and what lies one behind the
//! other in the game's files does so in the store, where the game has it with one read.
//!
//! **Beside what else is done here** it comes last: at idle rank, and never while the game runs. It ends within a second when it is asked to, when the game starts, when whoever waited
//! for it is gone, and when there is no more room than what stays free. What is done is kept, and the next one goes on there.
//!
//! **The world** (`--world`, only when it is asked for) is what the game's archives have: models, the map, collision, small textures. The running game has written down what it asked for,
//! how often, and where each packed piece of it lies ([`super::asked_archives`]; if it was told to, also what the archives say of themselves, [`super::archives`]). They have room of their own behind the textures', and lie in the same store.
//!
//! **Packed** (`XIAOHU_NATIVE_TEXTURES_AHEAD_PACKED=1`, off by itself): each piece is packed once more ([`super::packed`]), and all of them lie in a store of their own beside the first
//! one. There is one of the two when it is through; what lies there of the other kind stays until then, as far as the drive has room for both.
//!
//! What it says goes to the standard output, a JSON object a line. Any other line is for the log.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::ops::Range;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_NO_BUFFERING, FILE_FLAG_WRITE_THROUGH, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, IDLE_PRIORITY_CLASS, MEMORY_PRIORITY_INFORMATION, MEMORY_PRIORITY_VERY_LOW, OpenProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE, PROCESS_SYNCHRONIZE, ProcessMemoryPriority, ProcessPowerThrottling, SetPriorityClass,
    SetProcessInformation, WaitForSingleObject,
};
use xiaohu_native_deflate::Decompressor;
use xiaohu_native_formats::bcpack::{self, Tables};
use zlib_rs::crc32::crc32;

use super::archives;
use super::asked_archives;
use super::files::{Block, File};
use super::mod_textures::Pool;
use super::packed;
use super::prepared::{self as store, Form, Id, Reader, Writer};
use super::reads::{self, Packing, Read, Source};
use super::{Patience, free_on_disk};

/// Where the pools are in the game's folder, and where packs put theirs.
const POOLS: &str = r"data\ttdb";
const PACKS: &str = "pack";
/// Whoever wants it to end puts this file beside the pieces: with `game` in it, the start of the game; else the player.
const STOP: &str = "stop";
const NOTE: &str = "plan.txt";
/// The whole of a pool is counted in pages.
const PAGE: u64 = 4096;
/// What is smaller is unpacked as soon as it is found in the store.
const LEAST: u32 = 16 << 10;
/// `XIAOHU_NATIVE_TEXTURES_AHEAD_WHOLE=1` (off until a run has shown it): those go in as well, and everything lies there in the order of the game's files. A texture's
/// blocks lie one behind the other in its pool, and the threads that read have several with one read of the drive. With the small ones left out, and the large ones in
/// another order, there were a tenth more reads than without a store.
fn whole() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_TEXTURES_AHEAD_WHOLE"))
}
/// So much of the drive stays free. (Where tests run there may be less.)
const STAYS: u64 = if cfg!(test) { 0 } else { 20 << 30 };
/// So many bytes of the best are laid in as they lie in the game's files, then the next best.
const STEP: u64 = 1 << 30;
/// What a thread unpacks at a time.
const RUN: u64 = 8 << 20;
/// Consecutive pieces of a run separated by no more than this are read together, up to so many bytes at once.
const READ_GAP: u64 = 64 << 10;
const READ_MAX: u64 = 4 << 20;
const SAYS: Duration = Duration::from_millis(500);
/// So often it looks whether it is to end. (Tests want to know before each run.)
const LOOKS: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 500 });
/// So often what was laid in is sealed if a full part (1 GiB) has not done so already, and as soon as it is what the drive writes in about a second within these bounds (keeps stop <= 2 s on SATA).
const SEALS: Duration = Duration::from_secs(10);
const LOOSE: Range<u64> = 256 << 20..4 << 30;
/// So much may be missing of what was chosen: some blocks cannot be unpacked, and the last ones fit in one time and not another. (Tests want all of it.)
const LEFT_OUT: u64 = if cfg!(test) { 0 } else { 256 << 20 };
const MOMENT: Duration = Duration::from_millis(200);
/// So long a file of ours is tried that somebody else holds: a virus scanner looks into each that is a moment old.
const HELD: Duration = Duration::from_secs(2);

// ---- What is worth how much --------------------------------------------------------------------------------------------------------------

/// How near one has to stand for a block of a texture to be wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    Finest,
    Second,
    Tail,
}

/// Of a texture's blocks, by how many bytes each has: the largest one is the finest level, the next one the second, and the others are the coarse end. A texture with a single
/// one is a coarse end if it is small, else a finest level.
fn levels(bytes: &[u64]) -> Vec<Level> {
    const SMALL: u64 = 64 << 10;
    if let [one] = bytes {
        return vec![if *one <= SMALL { Level::Tail } else { Level::Finest }];
    }
    let mut order: Vec<usize> = (0..bytes.len()).collect();
    // (Of two as large the first is the finer one: a texture begins with that.)
    order.sort_by_key(|&i| std::cmp::Reverse(bytes[i]));
    let mut levels = vec![Level::Tail; bytes.len()];
    for (&i, level) in order.iter().zip([Level::Finest, Level::Second]) {
        levels[i] = level;
    }
    levels
}

/// How often a game asks for something of a pool, by how the pool's name begins; the first that fits counts.
const GROUPS: [(&str, f32); 16] = [
    ("ttdb_terrain_image_based", 0.8),
    ("ttdb_maps", 1.0),
    ("ttdb_terrain", 1.0),
    ("ttdb_props", 0.9),
    ("octa_imposters", 0.9),
    ("ttdb_vfx", 0.8),
    ("lighting", 0.8),
    ("ttdb_vehicles", 0.7),
    ("ttdb_peds", 0.7),
    ("peds_loose", 0.5),
    ("ttdb_graphics", 0.5),
    ("ttdb_interiors", 0.4),
    ("ttdb_ui", 0.3),
    ("ttdb_weapons", 0.3),
    ("decorations", 0.05),
    ("weapon_liveries", 0.05),
];
const ANOTHER: f32 = 0.3;

fn group(pool: &str) -> f32 {
    GROUPS.iter().find(|(begins, _)| pool.starts_with(begins)).map_or(ANOTHER, |(_, value)| *value)
}

/// `slower`: how much longer the console's own packing takes to unpack than a stream, byte for byte.
fn value(pool: &str, level: Level, packing: Packing, slower: f32) -> f32 {
    let level = match level {
        Level::Tail => 1.0,
        Level::Second => 0.85,
        Level::Finest => 0.15,
    };
    group(pool) * level * if matches!(packing, Packing::Blocks(_)) { slower } else { 1.0 }
}

// ---- The game's pools --------------------------------------------------------------------------------------------------------------------

/// A block of a pool that can be prepared.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Piece {
    /// The number of its pool here, and of its texture there.
    pool: u16,
    texture: u32,
    level: Level,
    at: u64,
    stored: u32,
    bytes: u32,
    packing: Packing,
}

/// A pool, open as the game has it.
struct Open {
    file: &'static File,
    /// Where the pool file lies on the drive (for unbuffered reads in [`Job::helps`]).
    path: PathBuf,
    /// Its file's name without its end, in small letters.
    name: String,
    /// Of an archive: what is in it, by the numbers its pieces have as [`Piece::texture`]. (A pool has none.)
    things: Vec<Whole>,
}

impl Open {
    fn id(&self, piece: &Piece) -> Option<Id> {
        store::id(self.file, piece.at, piece.stored, piece.bytes, piece.packing)
    }

    /// Whether the file on disk still has the size and write time it had when opened.
    fn is_same(&self) -> bool {
        std::fs::metadata(&self.path).is_ok_and(|about| about.len() == self.file.bytes && about.last_write_time() == self.file.time)
    }
}

/// What a piece takes in a store of this kind: [`store::takes`], or where it lies packed as much as it has there, and a guess until it is there. (`stored`: how many bytes one has that is.)
struct Takes<'a, S: Fn(Id) -> Option<u32>> {
    form: Form,
    open: &'a [Open],
    stored: S,
}

impl<'a, S: Fn(Id) -> Option<u32>> Takes<'a, S> {
    fn new(form: Form, open: &'a [Open], stored: S) -> Takes<'a, S> {
        Takes { form, open, stored }
    }

    fn of(&self, piece: &Piece) -> u64 {
        match self.form {
            Form::Raw => store::takes(piece.bytes),
            Form::Packed => {
                let there = self.open[usize::from(piece.pool)].id(piece).and_then(&self.stored);
                store::takes(there.unwrap_or_else(|| packed::guess(piece.stored, piece.bytes)))
            }
        }
    }
}

// ---- The world: the game's archives ------------------------------------------------------------------------------------------------------

/// How the name of an archive begins here. (No pool's does.)
const ARCHIVE: &str = "archive ";
/// How often a game asks for something of an archive that is named like this, held against the others: once in a story, or behind few doors.
const SELDOM: ([&str; 3], f32) = (["cutscene", "mission", "interior"], 0.3);

/// How often a game asks for something of an archive, by the engine's number for what it is.
fn of_kind(kind: u8) -> f32 {
    match kind {
        // (A piece of the map; then models: by themselves, that break, several together.)
        0x49 => 1.0,
        0x02..=0x04 => 0.9,
        archives::NO_TYPE => 0.3,
        _ => 0.7,
    }
}

/// Something in an archive. The game asks for it whole, so all of its pieces are worth the same.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Whole {
    /// Of all its packed pieces, unpacked.
    bytes: u32,
    worth: f32,
}

/// Whether it is of an archive, and not of a pool.
fn is_of_the_world(open: &[Open], piece: &Piece) -> bool {
    !open[usize::from(piece.pool)].things.is_empty()
}

/// Those of the pools: they stand in front of the archives'.
fn of_pools<'a>(open: &[Open], pieces: &'a [Piece]) -> &'a [Piece] {
    &pieces[..pieces.partition_point(|piece| !is_of_the_world(open, piece))]
}

/// Adds the archives of these lists, open, and their packed pieces: of each that is still the file it was. `asked`: how often the player's game has asked for something, by the first of
/// its packed pieces. How many lists were of use, and how many not.
fn with_archives(game: &Path, mut lists: Vec<archives::List>, asked: &HashMap<Id, u8>, open: &mut Vec<Open>, pieces: &mut Vec<Piece>) -> [usize; 2] {
    /// (More than the others can have; and what is like something that was asked for goes before the rest.)
    const ASKED: f32 = 1000.0;
    /// (What stands in the list that comes with the program: behind all the player's game asked for, before all others.)
    const GIVEN: f32 = 500.0;
    const LIKE_IT: f32 = 100.0;
    // (An archive that lies in another one has a list of its own, and the file is the same: they stand together.)
    lists.sort_by(|one, other| store::plain(&one.name).cmp(&store::plain(&other.name)));
    let (mut there, mut counts): (HashMap<String, Option<usize>>, _) = (HashMap::new(), [0, 0]);
    // (What was asked for may stand in the archive's own list as well.)
    let mut seen: HashSet<(usize, u64)> = HashSet::new();
    for list in &lists {
        let rel = (!list.name.contains(':') || store::is_game_rpf(&list.name)).then(|| store::plain(&list.name)).filter(|rel| !rel.is_empty());
        let Some(rel) = rel else {
            counts[1] += 1;
            continue;
        };
        let number = *there.entry(rel.clone()).or_insert_with(|| {
            let (path, name) = (game.join(&rel), format!(r"g:\{rel}"));
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            // (Only what the game has from here when it plays.)
            let file = store::is_game_rpf(&name).then(|| File::open(&wide, &name).ok()).flatten()?;
            open.push(Open { file: Box::leak(Box::new(file)), path, name: format!("{ARCHIVE}{rel}"), things: Vec::new() });
            Some(open.len() - 1)
        });
        let number = number.filter(|&number| (open[number].file.bytes, open[number].file.time) == (list.bytes, list.time));
        let Some((number, pool)) = number.and_then(|number| Some((number, u16::try_from(number).ok()?))) else {
            counts[1] += 1;
            continue;
        };
        counts[0] += 1;
        let archive = &mut open[number];
        let own = |thing: &archives::Thing| &list.pieces[thing.first as usize..][..thing.count as usize];
        let often = |thing: &archives::Thing| {
            if asked.is_empty() {
                return 0;
            }
            let mut at = thing.place;
            for piece in own(thing) {
                if piece.packed() {
                    return store::id(archive.file, at, piece.stored(), piece.bytes(), Packing::Stream).and_then(|id| asked.get(&id)).copied().unwrap_or_default();
                }
                at += u64::from(piece.step());
            }
            0
        };
        let often: Vec<u8> = list.things.iter().map(often).collect();
        // (Of each kind in this list: how many there are, and how many of them were asked for. The others of it are worth more the more those are.)
        let mut kinds = [[0u32; 2]; 256];
        for (thing, &often) in list.things.iter().zip(&often) {
            let kind = &mut kinds[usize::from(thing.kind)];
            *kind = [kind[0] + 1, kind[1] + u32::from(often != 0)];
        }
        let seldom = if SELDOM.0.iter().any(|word| rel.contains(word)) { SELDOM.1 } else { 1.0 };
        for (thing, &often) in list.things.iter().zip(&often) {
            if !seen.insert((number, thing.place)) {
                continue;
            }
            let (before, mut at, mut bytes) = (pieces.len(), thing.place, 0u32);
            for piece in own(thing) {
                // (The small ones as well: a thing that lies there whole is had with one read.)
                if piece.packed() {
                    bytes = bytes.saturating_add(piece.bytes());
                    pieces.push(Piece { pool, texture: archive.things.len() as u32, level: Level::Tail, at, stored: piece.stored(), bytes: piece.bytes(), packing: Packing::Stream });
                }
                at += u64::from(piece.step());
            }
            // (One that is small as a whole is unpacked as soon as it is found. What was asked for goes in all the same: so its neighbours are had with one read.)
            if bytes < LEAST && often == 0 {
                pieces.truncate(before);
            }
            let [all, some] = kinds[usize::from(thing.kind)];
            let worth = if often != 0 {
                ASKED + f32::from(often)
            } else if thing.given != 0 {
                GIVEN + f32::from(thing.given)
            } else {
                some as f32 / all as f32 * LIKE_IT + of_kind(thing.kind) * seldom
            };
            archive.things.push(Whole { bytes, worth });
        }
    }
    counts
}

/// Of those of the archives the best things for which there is room, the best first and among equals the smaller one; and how many bytes they take. A thing goes whole or not at all, its
/// pieces as they lie. (`takes`: how many one piece takes.)
fn best_of_the_world_by(open: &[Open], pieces: &[Piece], room: u64, takes: impl Fn(&Piece) -> u64) -> (Vec<Piece>, u64) {
    let (mut all, mut sum) = (Vec::new(), 0);
    if room == 0 {
        return (all, sum);
    }
    // (The pieces of a thing stand together.)
    let same = |one: &Piece, other: &Piece| (one.pool, one.texture) == (other.pool, other.texture);
    let (mut things, mut first): (Vec<(f32, u32, u32)>, _) = (Vec::new(), 0u32);
    for thing in pieces.chunk_by(same) {
        let whole = open[usize::from(thing[0].pool)].things[thing[0].texture as usize];
        things.push((whole.worth, whole.bytes, first));
        first += thing.len() as u32;
    }
    things.sort_unstable_by(|one, other| other.0.total_cmp(&one.0).then(one.1.cmp(&other.1)).then(one.2.cmp(&other.2)));
    for (_, _, first) in things {
        let Some(thing) = pieces[first as usize..].chunk_by(same).next() else { continue };
        let takes: u64 = thing.iter().map(&takes).sum();
        if sum + takes <= room {
            all.extend_from_slice(thing);
            sum += takes;
        }
    }
    (all, sum)
}

/// The same where nothing is packed.
#[cfg(test)]
fn best_of_the_world(open: &[Open], pieces: &[Piece], room: u64) -> (Vec<Piece>, u64) {
    best_of_the_world_by(open, pieces, room, |piece| store::takes(piece.bytes))
}

/// The files of the pools below a folder.
fn find(folder: &Path, all: &mut Vec<PathBuf>) -> io::Result<()> {
    for item in std::fs::read_dir(folder)? {
        let item = item?;
        let path = item.path();
        if item.file_type()?.is_dir() {
            find(&path, all)?;
        } else if path.extension().is_some_and(|end| end.eq_ignore_ascii_case("ttpf")) {
            all.push(path);
        }
    }
    Ok(())
}

/// How many bytes the files in a folder have.
fn bytes_in(folder: &Path) -> u64 {
    std::fs::read_dir(folder).map_or(0, |files| files.flatten().filter_map(|file| Some(file.metadata().ok()?.len())).sum())
}

/// A number for these files as they are. With another one, what was prepared is of files that are gone.
fn sum_of(game: &Path, files: &[PathBuf]) -> io::Result<String> {
    let mut sum = blake3::Hasher::new();
    for path in files {
        let about = std::fs::metadata(path)?;
        sum.update(path.strip_prefix(game).unwrap_or(path).to_string_lossy().to_lowercase().as_bytes());
        for number in [0, about.len(), about.last_write_time()] {
            sum.update(&number.to_le_bytes());
        }
    }
    Ok(sum.finalize().to_hex().to_string())
}

/// The blocks of a pool that can be prepared, in their order. The first block is the pool's list of its textures: never that one.
fn pieces_of(number: u16, pool: &Pool) -> Vec<Piece> {
    pieces_from(number, pool, if whole() { 1 } else { LEAST })
}

/// Those that have at least so many bytes unpacked.
fn pieces_from(number: u16, pool: &Pool, least: u32) -> Vec<Piece> {
    let mut blocks = pool.words.windows(2).skip(1).map(|two| Block::between(two[0], two[1])).peekable();
    let mut all = Vec::new();
    for (texture, pages) in pool.pages().windows(2).enumerate() {
        let mut own = Vec::new();
        while let Some(block) = blocks.next_if(|block| block.first < pages[1] * PAGE) {
            own.push(block);
        }
        let levels = levels(&own.iter().map(|block| block.bytes).collect::<Vec<_>>());
        all.extend(own.iter().zip(levels).filter_map(|(block, level)| {
            let packing = block.packing.filter(|&packing| packing != Packing::None)?;
            let (stored, bytes) = (u32::try_from(block.stored).ok()?, u32::try_from(block.bytes).ok()?);
            (stored != 0 && bytes >= least).then_some(Piece { pool: number, texture: texture as u32, level, at: block.place, stored, bytes, packing })
        }));
    }
    all
}

/// All of them, the best first. `asked`: how often the player's game has asked for a piece.
fn ordered(open: &[Open], pieces: &[Piece], asked: &HashMap<Id, u8>, slower: f32) -> Vec<Piece> {
    /// (More than any value of the table.)
    const ASKED: f32 = 1000.0;
    const BESIDE: f32 = 500.0;
    let of = |piece: &Piece| &open[usize::from(piece.pool)];
    let times = |piece: &Piece| if asked.is_empty() { None } else { asked.get(&of(piece).id(piece)?).copied().filter(|&often| often > 0) };
    let textures: HashSet<(u16, u32)> = if asked.is_empty() { HashSet::new() } else { pieces.iter().filter(|piece| times(piece).is_some()).map(|piece| (piece.pool, piece.texture)).collect() };
    let mut order: Vec<(f32, usize)> = pieces
        .iter()
        .enumerate()
        .map(|(i, piece)| {
            let worth = match times(piece) {
                Some(often) => ASKED + f32::from(often),
                None if piece.level != Level::Finest && textures.contains(&(piece.pool, piece.texture)) => BESIDE,
                None => value(&of(piece).name, piece.level, piece.packing, slower),
            };
            (worth, i)
        })
        .collect();
    // (Among equals the smaller one, then as they lie: always the same order for the same files.)
    order.sort_unstable_by(|(one, i), (other, k)| other.total_cmp(one).then(pieces[*i].bytes.cmp(&pieces[*k].bytes)).then(i.cmp(k)));
    order.into_iter().map(|(_, i)| pieces[i]).collect()
}

/// In the order of the game's files.
fn as_they_lie(pieces: &mut [Piece]) {
    pieces.sort_unstable_by_key(|piece| (piece.pool, piece.at));
}

/// The best of these that are not there yet, as far as `room` goes, a step of the best at a time and each step in the order of the game's files; and how many bytes they take.
/// (`takes`: how many one piece takes.)
fn chosen_by(pieces: &[Piece], is_there: impl Fn(&Piece) -> bool, room: u64, takes: impl Fn(&Piece) -> u64) -> (Vec<Piece>, u64) {
    let (mut all, mut from, mut sum, mut step) = (Vec::new(), 0, 0, 0);
    let in_order = |step: &mut [Piece]| step.sort_unstable_by_key(|piece: &Piece| (piece.pool, piece.at));
    for piece in pieces {
        let takes = takes(piece);
        // (One that is too large for what is left leaves its place to the next that is not.)
        if sum + takes > room || is_there(piece) {
            continue;
        }
        all.push(*piece);
        sum += takes;
        step += takes;
        if step >= STEP {
            in_order(&mut all[from..]);
            (from, step) = (all.len(), 0);
        }
    }
    in_order(&mut all[from..]);
    (all, sum)
}

/// The same where nothing is packed.
#[cfg(test)]
fn chosen(pieces: &[Piece], is_there: impl Fn(&Piece) -> bool, room: u64) -> (Vec<Piece>, u64) {
    chosen_by(pieces, is_there, room, |piece| store::takes(piece.bytes))
}

/// What one thread does at a time: neighbours of one pool.
fn runs(pieces: &[Piece]) -> Vec<Range<usize>> {
    let (mut all, mut from, mut bytes) = (Vec::new(), 0, 0);
    for (i, piece) in pieces.iter().enumerate() {
        // (Where a step ends the places begin anew.)
        if i > from && (bytes + u64::from(piece.bytes) > RUN || pieces[i - 1].pool != piece.pool || pieces[i - 1].at > piece.at) {
            all.push(from..i);
            (from, bytes) = (i, 0);
        }
        bytes += u64::from(piece.bytes);
    }
    if from < pieces.len() {
        all.push(from..pieces.len());
    }
    all
}

/// Groups consecutive pieces of a run into coalesced drive reads (gap <= [`READ_GAP`], total span <= [`READ_MAX`]).
fn read_spans(run: &[Piece]) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    let mut i = 0;
    while i < run.len() {
        let from = run[i].at;
        let mut end = from + u64::from(run[i].stored);
        let mut j = i + 1;
        while j < run.len() {
            let next = &run[j];
            let next_end = next.at + u64::from(next.stored);
            if next.at < end || next.at - end > READ_GAP || next_end - from > READ_MAX {
                break;
            }
            end = next_end;
            j += 1;
        }
        spans.push(i..j);
        i = j;
    }
    spans
}

// ---- Unpacking ---------------------------------------------------------------------------------------------------------------------------

/// Unpacks with the same code as the threads that read for the game ([`super::reads`]).
struct Unpacker<'a> {
    tables: &'a Tables,
    streams: Option<Decompressor>,
    packed: Vec<u8>,
}

/// Whether the whole drive has stopped answering (not error 1117, `ERROR_IO_DEVICE`, which can be a single bad sector).
fn drive_gone(why: &io::Error) -> bool {
    // (Windows' names: INVALID_HANDLE, NOT_READY, DEV_NOT_EXIST, NETNAME_DELETED, NO_SUCH_DEVICE, FILE_INVALID, DEVICE_NOT_CONNECTED.)
    [6, 21, 55, 64, 433, 1006, 1167].map(Some).contains(&why.raw_os_error())
}

impl<'a> Unpacker<'a> {
    fn new(tables: &'a Tables) -> Unpacker<'a> {
        Unpacker { tables, streams: Decompressor::new(), packed: Vec::new() }
    }

    /// What comes of these bytes, and no more than that: what the game has behind it is noughts.
    fn unpack(&mut self, packing: Packing, packed: &[u8], bytes: u32) -> Result<Vec<u8>, String> {
        let mut out = vec![0; bytes as usize];
        let n = match packing {
            Packing::Blocks(format) => {
                bcpack::decode(format, packed, &mut out, self.tables).map_err(|why| format!("a packed texture: {why:?}"))?;
                out.len()
            }
            Packing::Stream => self.streams.as_mut().ok_or("no memory to unpack it")?.zlib(packed, &mut out).map_err(|why| format!("a packed stream: {why:?}"))?,
            Packing::None => return Err("it is not packed".into()),
        };
        out.truncate(n);
        Ok(out)
    }

    /// The pieces of a run, which lie one behind the other in this file, with each piece's CRC-32 computed while its bytes are hot in cache.
    /// `Err(Some(_))`: the game's drive stopped answering; `Err(None)`: stopped before the run finished.
    fn run(&mut self, file: &File, run: &[Piece], stop: &AtomicBool) -> RunResult {
        if run.is_empty() {
            return Ok(Vec::new());
        }
        let mut packed = std::mem::take(&mut self.packed);
        let mut done = Vec::with_capacity(run.len());
        for span in read_spans(run) {
            if stop.load(Relaxed) {
                self.packed = packed;
                return Err(None);
            }
            let from = run[span.start].at;
            let last = &run[span.end - 1];
            let len = (last.at + u64::from(last.stored) - from) as usize;
            packed.resize(len, 0);
            match file.read(from, &mut packed) {
                Ok(()) => {
                    for piece in &run[span] {
                        if stop.load(Relaxed) {
                            self.packed = packed;
                            return Err(None);
                        }
                        let at = (piece.at - from) as usize;
                        let stored = piece.stored as usize;
                        done.push(self.unpack(piece.packing, &packed[at..at + stored], piece.bytes).map(|bytes| {
                            let sum = crc32(0, &bytes);
                            (bytes, sum)
                        }));
                    }
                }
                Err(why) if drive_gone(&why) => {
                    self.packed = packed;
                    return Err(Some(format!("the game's drive stopped answering while reading {}: {why}", file.name)));
                }
                Err(why) if span.len() == 1 => done.push(Err(why.to_string())),
                Err(_) => {
                    for piece in &run[span] {
                        if stop.load(Relaxed) {
                            self.packed = packed;
                            return Err(None);
                        }
                        packed.resize(piece.stored as usize, 0);
                        let one = match file.read(piece.at, &mut packed) {
                            Ok(()) => self.unpack(piece.packing, &packed, piece.bytes).map(|bytes| {
                                let sum = crc32(0, &bytes);
                                (bytes, sum)
                            }),
                            Err(why) if drive_gone(&why) => {
                                self.packed = packed;
                                return Err(Some(format!("the game's drive stopped answering while reading {}: {why}", file.name)));
                            }
                            Err(why) => Err(why.to_string()),
                        };
                        done.push(one);
                    }
                }
            }
        }
        self.packed = packed;
        Ok(done)
    }
}

/// How much longer the console's own packing takes here than a stream, byte for byte: 1 to 8. (Some blocks of both kinds from everywhere, a second's work.)
fn slower(open: &[Open], pieces: &[Piece], tables: &Tables) -> f32 {
    const OF_EACH: usize = 64;
    let mut unpacker = Unpacker::new(tables);
    let mut pace = |blocks: bool| {
        let fits = |piece: &&Piece| matches!(piece.packing, Packing::Blocks(_)) == blocks && (64 << 10..=2 << 20).contains(&piece.bytes);
        let all: Vec<&Piece> = pieces.iter().filter(fits).collect();
        let (mut bytes, mut took) = (0u64, Duration::ZERO);
        for piece in all.iter().step_by((all.len() / OF_EACH).max(1)) {
            let mut packed = vec![0; piece.stored as usize];
            if open[usize::from(piece.pool)].file.read(piece.at, &mut packed).is_err() {
                continue;
            }
            let began = Instant::now();
            if unpacker.unpack(piece.packing, &packed, piece.bytes).is_ok() {
                (bytes, took) = (bytes + u64::from(piece.bytes), took + began.elapsed());
            }
        }
        // (Milliseconds for each MiB; nothing without a single one.)
        (bytes != 0).then(|| took.as_secs_f32() * 1e3 / (bytes as f32 / (1 << 20) as f32))
    };
    let (streams, blocks) = (pace(false), pace(true));
    say(format_args!("textures ahead: a MiB takes {:.2} ms to unpack as a stream, and {:.2} ms in the console's own packing", streams.unwrap_or_default(), blocks.unwrap_or_default()));
    match (streams, blocks) {
        (Some(streams), Some(blocks)) if streams > 0.0 => (blocks / streams).clamp(1.0, 8.0),
        _ => 1.0,
    }
}

// ---- Many threads that unpack, and one that lays in --------------------------------------------------------------------------------------

type Done = Vec<Result<(Vec<u8>, u32), String>>;
type RunResult = Result<Done, Option<String>>;

/// The same pieces as they are to lie there packed. The sum of each stays the one over what comes of it.
fn packs(packer: &mut packed::Packer, done: Done, stop: &AtomicBool) -> RunResult {
    let mut all = Vec::with_capacity(done.len());
    for one in done {
        if stop.load(Relaxed) {
            return Err(None);
        }
        all.push(one.and_then(|(bytes, sum)| Ok((packer.pack(&bytes).ok_or("there is nothing in it")?, sum))));
    }
    Ok(all)
}

/// What is unpacked and not laid in yet, by the numbers of the runs; and how many runs are laid in.
#[derive(Default)]
struct There {
    done: BTreeMap<usize, RunResult>,
    laid: usize,
}

struct Line<'a> {
    open: &'a [Open],
    pieces: &'a [Piece],
    runs: &'a [Range<usize>],
    next: AtomicUsize,
    /// No thread is further ahead of what is laid in than so many runs: else all of it would lie in memory while the drive writes.
    ahead: usize,
    /// They pack each piece again.
    packs: bool,
    there: Mutex<There>,
    wakes: Condvar,
    stop: AtomicBool,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

impl Line<'_> {
    /// What each thread does that unpacks.
    fn unpacks(&self, tables: &Tables) {
        let mut unpacker = Unpacker::new(tables);
        let mut packer = self.packs.then(packed::Packer::default);
        loop {
            let n = self.next.fetch_add(1, Relaxed);
            let Some(run) = self.runs.get(n).map(|run| &self.pieces[run.clone()]) else { return };
            let mut there = lock(&self.there);
            while n >= there.laid + self.ahead {
                if self.stop.load(Relaxed) {
                    return;
                }
                there = self.wakes.wait_timeout(there, MOMENT).unwrap_or_else(|e| e.into_inner()).0;
            }
            drop(there);
            if self.stop.load(Relaxed) {
                return;
            }
            let file = self.open[usize::from(run[0].pool)].file;
            // (Whoever lays in waits for each run without an end. One that fails in a way nobody thought of counts as one that cannot be unpacked.)
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let done = unpacker.run(file, run, &self.stop)?;
                match &mut packer {
                    Some(packer) => packs(packer, done, &self.stop),
                    None => Ok(done),
                }
            }));
            let done = done.unwrap_or_else(|_| {
                unpacker = Unpacker::new(tables);
                packer = self.packs.then(packed::Packer::default);
                Ok(run.iter().map(|_| Err("unpacking it failed".to_owned())).collect())
            });
            lock(&self.there).done.insert(n, done);
            self.wakes.notify_all();
        }
    }

    /// What came of a run, if it is there within a moment. The threads may go on by one then.
    fn take(&self, n: usize) -> Option<RunResult> {
        let waits = self.wakes.wait_timeout_while(lock(&self.there), MOMENT, |there| !there.done.contains_key(&n));
        let (mut there, _) = waits.unwrap_or_else(|e| e.into_inner());
        let done = there.done.remove(&n)?;
        there.laid = n + 1;
        drop(there);
        self.wakes.notify_all();
        Some(done)
    }
}

/// However whoever lays in is through, the others end.
struct Stops<'a, 'b>(&'a Line<'b>);

impl Drop for Stops<'_, '_> {
    fn drop(&mut self) {
        self.0.stop.store(true, Relaxed);
        self.0.wakes.notify_all();
    }
}

// ---- What it says ------------------------------------------------------------------------------------------------------------------------

/// Whether anybody still hears what is said here. (A launcher that is gone hears nothing: [`Job::is_ended`].)
static IS_HEARD: AtomicBool = AtomicBool::new(true);

/// A line for whoever started this: a JSON object, or a word for the log. (No `println!`: without somebody who hears it that one fails in the middle of the work.)
fn say(line: std::fmt::Arguments) {
    let mut out = io::stdout().lock();
    if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
        IS_HEARD.store(false, Relaxed);
    }
}

/// A text as JSON has it.
fn quoted(text: &str) -> String {
    let mut out = String::from('"');
    for letter in text.chars() {
        match letter {
            '"' | '\\' => out.extend(['\\', letter]),
            letter if letter < ' ' => _ = write!(out, "\\u{:04x}", letter as u32),
            letter => out.push(letter),
        }
    }
    out.push('"');
    out
}

/// Free bytes for JSON: `-1` when Windows could not tell (a drive that is gone or unreachable; `u64::MAX` would overflow signed 64-bit readers).
fn json_free(free: u64) -> i64 {
    if free == u64::MAX { -1 } else { i64::try_from(free).unwrap_or(i64::MAX) }
}

/// How far it is, twice a second.
struct Says {
    planned: u64,
    began: Instant,
    /// When the last line was, and how much there was at some times before, for the pace.
    last: Option<Instant>,
    before: std::collections::VecDeque<(Instant, u64)>,
}

impl Says {
    fn new(planned: u64, started: u64) -> Says {
        let began = Instant::now();
        let mut before = std::collections::VecDeque::new();
        before.push_back((began, started));
        Says { planned, began, last: None, before }
    }

    fn pace_and_seconds(&mut self, now: Instant, bytes: u64) -> (u64, u64) {
        /// (The pace of the last twenty seconds: a drive writes the first gigabytes faster than the others.)
        const OVER: usize = 40;
        self.before.push_back((now, bytes));
        if self.before.len() > OVER + 1 {
            self.before.pop_front();
        }
        let pace = self
            .before
            .front()
            .map(|&(then, before)| (bytes.saturating_sub(before), now.saturating_duration_since(then).as_secs_f64()))
            .filter(|&(_, secs)| secs >= 0.4)
            .map_or(0, |(done, secs)| (done as f64 / secs) as u64);
        let seconds = if pace == 0 { 0 } else { self.planned.saturating_sub(bytes) / pace };
        (pace, seconds)
    }

    fn step(&mut self, to: &Writer, folder: &Path) {
        if self.last.is_some_and(|last| last.elapsed() < SAYS) {
            return;
        }
        let (now, bytes) = (Instant::now(), to.bytes());
        self.last = Some(now);
        let (pace, seconds) = self.pace_and_seconds(now, bytes);
        say(format_args!(
            r#"{{"ahead":"step","bytes":{bytes},"planned":{},"pieces":{},"pace":{pace},"seconds":{seconds},"free":{}}}"#,
            self.planned,
            to.pieces(),
            json_free(free_on_disk(folder))
        ));
    }
}

// ---- What is remembered ------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    /// What is needed most, in so many bytes.
    Room(u64),
    Everything,
}

impl Choice {
    fn of(word: &str) -> Option<Choice> {
        if word == "everything" { Some(Choice::Everything) } else { word.parse().ok().map(Choice::Room) }
    }

    fn most(self) -> u64 {
        match self {
            Choice::Room(bytes) => bytes,
            Choice::Everything => u64::MAX,
        }
    }
}

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Choice::Room(bytes) => write!(f, "{bytes}"),
            Choice::Everything => f.write_str("everything"),
        }
    }
}

/// What the next one has to know of this one.
#[derive(Clone, Debug, PartialEq)]
struct Note {
    /// The game's files it was prepared from ([`sum_of`]).
    pools: String,
    choice: Choice,
    /// So many bytes of the world as well.
    world: Option<u64>,
    /// [`slower`]: measured once, or the next one would choose others.
    slower: f32,
    /// How many bytes there are to be, and whether there are.
    planned: u64,
    done: bool,
}

impl Note {
    fn of(text: &str) -> Option<Note> {
        let field = |name: &str| text.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(' '));
        Some(Note {
            pools: field("pools")?.to_owned(),
            choice: Choice::of(field("choice")?)?,
            world: field("world").and_then(|bytes| bytes.parse().ok()),
            slower: field("slower")?.parse::<f32>().ok().filter(|slower| (1.0..=8.0).contains(slower))?,
            planned: field("planned")?.parse().ok()?,
            done: field("done")? == "1",
        })
    }

    fn text(&self) -> String {
        let Note { pools, choice, world, slower, planned, done } = self;
        let world = world.map_or_else(String::new, |bytes| format!("world {bytes}\n"));
        format!("pools {pools}\nchoice {choice}\n{world}slower {slower}\nplanned {planned}\ndone {}\n", u8::from(*done))
    }

    fn read(folder: &Path) -> Option<Note> {
        Note::of(&std::fs::read_to_string(folder.join(NOTE)).ok()?)
    }

    /// Whole or not at all.
    fn write(&self, folder: &Path) -> io::Result<()> {
        let new = folder.join("plan.new");
        Patience::of(HELD).with(|| std::fs::write(&new, self.text()))?;
        Patience::of(HELD).with(|| std::fs::rename(&new, folder.join(NOTE)))
    }
}

// ---- The command -------------------------------------------------------------------------------------------------------------------------

/// Another process, to see when it ends.
struct Process(HANDLE);

impl Process {
    fn of(number: u32) -> Option<Process> {
        // SAFETY: a plain question; the handle says no more than whether that one still runs.
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, number) };
        (!handle.is_null()).then_some(Process(handle))
    }

    fn has_ended(&self) -> bool {
        // SAFETY: our own handle.
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: ours, once.
        unsafe { CloseHandle(self.0) };
    }
}

/// Whether a program of this name runs, wherever it lies. (Its file is left alone: one that somebody has open for writing at that moment cannot be started.)
fn runs_now(program: &Path) -> bool {
    let Some(name) = program.file_name().map(|name| name.to_string_lossy().to_lowercase()) else { return false };
    // SAFETY: a list of our own, closed again; the entry says its size as asked for.
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if all == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut one = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..std::mem::zeroed() };
        let (mut runs, mut more) = (false, Process32FirstW(all, &mut one) != 0);
        while more && !runs {
            let long = one.szExeFile.iter().position(|&letter| letter == 0).unwrap_or(one.szExeFile.len());
            runs = String::from_utf16_lossy(&one.szExeFile[..long]).to_lowercase() == name;
            more = Process32NextW(all, &mut one) != 0;
        }
        CloseHandle(all);
        runs
    }
}

/// Whether a `STORAGE_DEVICE_DESCRIPTOR` says the drive sits on USB (`BusTypeUsb = 7`) or uses removable media.
fn is_usb_or_removable(desc: &[u8]) -> bool {
    const BUS_USB: u32 = 7;
    desc.len() >= 32 && (desc[10] != 0 || u32::from_le_bytes([desc[28], desc[29], desc[30], desc[31]]) == BUS_USB)
}

/// Whether the drive of a folder is one that turns. Nothing: it does not say, or it is a USB or removable drive.
pub(super) fn turns(folder: &Path) -> Option<bool> {
    /// (IOCTL_STORAGE_QUERY_PROPERTY: seek penalty, and the device's bus and kind.)
    const QUERY: u32 = 0x2D_1400;
    const DEVICE: u32 = 0;
    const SEEKS: u32 = 7;
    let folder = std::path::absolute(folder).ok()?;
    let letter = folder.components().find_map(|part| match part {
        Component::Prefix(prefix) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => Some(char::from(letter)),
            _ => None,
        },
        _ => None,
    })?;
    let path: Vec<u16> = format!(r"\\.\{letter}:").encode_utf16().chain([0]).collect();
    let (asks, mut says, mut n) = ([SEEKS, 0, 0], [0u32; 3], 0);
    let (dev_asks, mut desc, mut m) = ([DEVICE, 0, 0], [0u8; 512], 0);
    // SAFETY: a path with its end, three words to ask with and room for each answer; the handle is ours and is closed again. It may read nothing of the drive.
    let (answered, dev_answered) = unsafe {
        let drive = CreateFileW(path.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut());
        if drive == INVALID_HANDLE_VALUE {
            return None;
        }
        let answered = DeviceIoControl(drive, QUERY, asks.as_ptr().cast(), 12, says.as_mut_ptr().cast(), 12, &mut n, std::ptr::null_mut());
        let dev_answered = DeviceIoControl(drive, QUERY, dev_asks.as_ptr().cast(), 12, desc.as_mut_ptr().cast(), size_of_val(&desc) as u32, &mut m, std::ptr::null_mut());
        CloseHandle(drive);
        (answered, dev_answered)
    };
    // (The version, the size, and one byte.)
    if answered == 0 || n < 9 {
        return None;
    }
    if says[2] & 0xFF != 0 {
        return Some(true);
    }
    if dev_answered != 0 && is_usb_or_removable(&desc[..(m as usize).min(desc.len())]) {
        return None;
    }
    Some(false)
}

/// Behind everything else that wants the processor or memory. (Not so for the drive: Windows lets such a one stand for half a second whenever somebody else reads.)
fn low_rank() {
    // (Somebody waits for it, so Windows is not to keep it on slow cores. `somebody_waits` asks for that only at a usual rank, and the launcher has given this one the idle rank
    // before it began. On a battery Windows saves power on it as on any other work behind the rest: asked once, as it begins.)
    let speed = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED, StateMask: 0 };
    let memory = MEMORY_PRIORITY_INFORMATION { MemoryPriority: MEMORY_PRIORITY_VERY_LOW };
    // SAFETY: plain settings of this process.
    unsafe {
        SetPriorityClass(GetCurrentProcess(), IDLE_PRIORITY_CLASS);
        if super::on_battery() != Some(true) {
            SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, (&raw const speed).cast(), size_of_val(&speed) as u32);
        }
        SetProcessInformation(GetCurrentProcess(), ProcessMemoryPriority, (&raw const memory).cast(), size_of_val(&memory) as u32);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    State,
    Prepare,
    Check,
    Delete,
}

/// Why it ended before it was through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ends {
    Game,
    Asked,
    Room,
}

impl Ends {
    fn word(self) -> &'static str {
        match self {
            Ends::Game => "game",
            Ends::Asked => "asked",
            Ends::Room => "room",
        }
    }
}

struct Job {
    what: What,
    choice: Option<Choice>,
    /// So many bytes of the world, too.
    world: Option<u64>,
    /// How the pieces are to lie there. (All numbers of bytes are bytes as they lie there.)
    form: Form,
    /// The game's folder, that of the store, and the game's program.
    game: PathBuf,
    folder: PathBuf,
    program: PathBuf,
    /// Whoever waits for this.
    waits: Option<Process>,
}

/// `xiaohu-native-maker textures-ahead ...`, for the starter. How it ends: 0, it is done; 3, something ended it, and it can go on; 1, it cannot be done.
pub fn run(given: &[OsString]) -> i32 {
    let came = Job::of(given).ok_or_else(|| "no such job".to_owned()).and_then(|job| {
        // (Whatever fails, whoever waits hears of it.)
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.does())).unwrap_or_else(|_| Err("something of ours failed; the lines before this say what".to_owned()))
    });
    match came {
        Ok(None) => 0,
        Ok(Some(ends)) => {
            say(format_args!(r#"{{"ahead":"stopped","why":"{}"}}"#, ends.word()));
            3
        }
        Err(why) => {
            say(format_args!(r#"{{"ahead":"failed","why":{}}}"#, quoted(&why)));
            1
        }
    }
}

impl Job {
    /// What to do, the game's folder, the store's, the choice, the game's program, and the number of the process that waits. (`-`: none. Behind the choice there may be a `+` and how
    /// many bytes of the world.)
    fn of(given: &[OsString]) -> Option<Job> {
        let [what, game, folder, choice, program, waits] = given else { return None };
        let what = match what.to_str()? {
            "state" => What::State,
            "prepare" => What::Prepare,
            "check" => What::Check,
            "delete" => What::Delete,
            _ => return None,
        };
        let (choice, world) = match choice.to_str()? {
            "-" => (None, None),
            word => match word.split_once('+') {
                Some((word, world)) => (Some(Choice::of(word)?), Some(world.parse().ok()?)),
                None => (Some(Choice::of(word)?), None),
            },
        };
        let waits = match waits.to_str()? {
            "-" => None,
            number => Process::of(number.parse().ok()?),
        };
        let form = if packed::on() { Form::Packed } else { Form::Raw };
        Some(Job { what, choice, world, form, game: game.into(), folder: folder.into(), program: program.into(), waits })
    }

    fn does(&self) -> Result<Option<Ends>, String> {
        match self.what {
            What::State => {
                say(format_args!("{}", self.state()?));
                Ok(None)
            }
            What::Prepare => {
                // (The tests are not alone in their process.)
                if !cfg!(test) {
                    low_rank();
                }
                self.prepares(self.choice.ok_or("nobody said how much")?, &mut || self.ends())
            }
            What::Check => self.checks().map(|()| None),
            What::Delete => {
                if runs_now(&self.program) {
                    return Ok(Some(Ends::Game));
                }
                store::delete(&self.folder).map_err(|why| self.no(&why))?;
                say(format_args!(r#"{{"ahead":"done","bytes":0,"pieces":0,"seconds":0}}"#));
                Ok(None)
            }
        }
    }

    /// Where the pieces lie, and the plan with them. (What the game was asked for, its lists of archives and the file that ends all of this are in the folder above for both kinds.)
    fn lies(&self) -> PathBuf {
        self.form.folder(&self.folder)
    }

    /// The store cannot be used.
    fn no(&self, why: &io::Error) -> String {
        if why.kind() == io::ErrorKind::WouldBlock {
            return "another preparation is under way, or the game runs".into();
        }
        format!("{}: {why}", self.folder.display())
    }

    /// Whether it is to end now, and why.
    fn ends(&self) -> Option<Ends> {
        self.is_ended().or_else(|| (free_on_disk(&self.folder) < STAYS).then_some(Ends::Room))
    }

    /// The same, but for the room.
    fn is_ended(&self) -> Option<Ends> {
        if let Ok(said) = std::fs::read(self.folder.join(STOP)) {
            return Some(if said.starts_with(b"game") { Ends::Game } else { Ends::Asked });
        }
        if runs_now(&self.program) {
            return Some(Ends::Game);
        }
        // (In the tests many share one output, and none of them waits for it.)
        let is_heard = cfg!(test) || IS_HEARD.load(Relaxed);
        (!is_heard || self.waits.as_ref().is_some_and(Process::has_ended)).then_some(Ends::Asked)
    }

    /// The files of the pools, always in the same order, and their number ([`sum_of`]).
    fn files(&self) -> Result<(Vec<PathBuf>, String), String> {
        let folder = self.game.join(POOLS);
        let mut files = Vec::new();
        find(&folder, &mut files).map_err(|why| format!("the game's textures cannot be found in {}: {why}", folder.display()))?;
        if let Ok(packs) = std::fs::read_dir(self.game.join(PACKS)) {
            for pack in packs.flatten() {
                let pack_pools = pack.path().join(POOLS);
                if pack_pools.is_dir() {
                    let _ = find(&pack_pools, &mut files);
                }
            }
        }
        if files.is_empty() {
            return Err(format!("there are no pools of textures in {}", folder.display()));
        }
        files.sort_by_cached_key(|path| path.to_string_lossy().to_lowercase());
        let sum = sum_of(&self.game, &files).map_err(|why| format!("{}: {why}", folder.display()))?;
        Ok((files, sum))
    }

    /// Opens the pools as the game does, and what there is in them to prepare. `aloud`: whoever waits hears how far it is.
    fn open(&self, files: &[PathBuf], aloud: bool) -> Result<(Vec<Open>, Vec<Piece>), String> {
        match self.open_until(files, aloud, &mut || None)? {
            Ok(both) => Ok(both),
            Err(_) => unreachable!("nothing asked it to stop"),
        }
    }

    fn open_until(&self, files: &[PathBuf], aloud: bool, ends: &mut dyn FnMut() -> Option<Ends>) -> Result<Result<(Vec<Open>, Vec<Piece>), Ends>, String> {
        let (mut open, mut pieces) = (Vec::new(), Vec::new());
        for (i, path) in files.iter().enumerate() {
            if let Some(why) = ends() {
                return Ok(Err(why));
            }
            if aloud {
                say(format_args!(r#"{{"ahead":"looking","done":{i},"of":{}}}"#, files.len()));
            }
            let name = format!(r"g:\{}", path.strip_prefix(&self.game).unwrap_or(path).to_string_lossy());
            let there: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            let file = File::open(&there, &name).map_err(|why| why.to_string()).and_then(|file| Pool::of(&file).map(|pool| (file, pool)));
            let (file, pool) = match file {
                Ok(both) => both,
                // (The others are no worse for it.)
                Err(why) => {
                    say(format_args!("textures ahead: {name} is left out: {why}"));
                    continue;
                }
            };
            pieces.extend(pieces_of(open.len() as u16, &pool));
            open.push(Open { file: Box::leak(Box::new(file)), path: path.clone(), name: path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase(), things: Vec::new() });
        }
        if pieces.is_empty() {
            return Err("none of the game's pools of textures can be read".into());
        }
        Ok(Ok((open, pieces)))
    }

    /// The game's files are others than the last time, as after an update of it or with one more pack. A piece is known by the file it is of: those of files that are as they
    /// were are found as before, and nobody finds the rest any more. Whether that rest may stay among the `bytes` there are: it is a tenth at the most, and the drive has room for
    /// as much again. (It lies there for good. Without an end to it a few updates would fill the drive, and all the parts there may be.)
    fn stays_by(&self, bytes: u64, open: &[Open], pieces: &[Piece], stored: impl Fn(Id) -> Option<u32>) -> bool {
        let takes = Takes::new(self.form, open, &stored);
        let is_good = |piece: &&Piece| open[usize::from(piece.pool)].id(piece).and_then(&stored).is_some();
        let good: u64 = pieces.iter().filter(is_good).map(|piece| takes.of(piece)).sum();
        stays_with(bytes, store::filled(&self.lies()), good, free_on_disk(&self.folder))
    }

    /// The same where only whether a piece is there counts.
    #[cfg(test)]
    fn stays(&self, bytes: u64, open: &[Open], pieces: &[Piece], has: impl Fn(Id) -> bool) -> bool {
        self.stays_by(bytes, open, pieces, |id| has(id).then_some(0))
    }

    /// How many bytes of what lies there are still good for the game as it is now, and how many are of files that are others by now. (What the game laid in itself is no part of the second.)
    fn good_and_gone(&self, bytes: u64, open: &[Open], pieces: &[Piece], stored: impl Fn(Id) -> Option<u32>) -> [u64; 2] {
        let takes = Takes::new(self.form, open, &stored);
        let is_good = |piece: &&Piece| open[usize::from(piece.pool)].id(piece).and_then(&stored).is_some();
        let good: u64 = pieces.iter().filter(is_good).map(|piece| takes.of(piece)).sum();
        [good, bytes.saturating_sub(store::filled(&self.lies()).min(bytes)).saturating_sub(good)]
    }

    /// Adds what is in the game's archives, as the game has written it down (`archives.rs`), if that is wanted. So many lists are right, and so many are of files that are gone or others now.
    fn adds_the_world(&self, wanted: bool, open: &mut Vec<Open>, pieces: &mut Vec<Piece>) -> [usize; 2] {
        if !wanted {
            return [0, 0];
        }
        // (What was asked for in front. What is not whole at the end of the archives' own lists the game writes anew at its next start.)
        let mut lists = asked_archives::lists(&self.folder);
        lists.extend(archives::lists(&self.folder).0);
        let before = pieces.len();
        let [there, old] = with_archives(&self.game, lists, &store::asked(&self.folder.join(archives::FOLDER)), open, pieces);
        let bytes: u64 = pieces[before..].iter().map(|piece| store::takes(piece.bytes)).sum();
        say(format_args!(
            "textures ahead: the world has {} pieces of {} MiB, by {there} lists of archives; {old} lists are of files that are gone or others now{}",
            pieces.len() - before,
            bytes >> 20,
            if there == 0 { ". The game has to be played once with XIAOHU_NATIVE_ARCHIVES_ASKED=1: then it writes down what it needs of them" } else { "" }
        ));
        [there, old]
    }

    /// What goes in, the best first, and how many bytes it may take in all: the textures as far as `choice` goes, and behind them the world as far as its own room does. `had`: there was a
    /// world the last time (where there is to be none any more, its room goes with it). `takes`: how many bytes one piece takes.
    #[allow(clippy::too_many_arguments, reason = "what one choice hangs on")]
    fn best_by(&self, open: &[Open], pieces: &[Piece], asked: &HashMap<Id, u8>, slower: f32, choice: Choice, had: bool, takes: impl Fn(&Piece) -> u64) -> (Vec<Piece>, u64) {
        /// (There are 256 parts of a GiB at the most.)
        const MOST: u64 = 250 << 30;
        /// (And each has some bytes of its own.)
        const OWN: u64 = 16 << 10;
        let textures = of_pools(open, pieces);
        let best = ordered(open, textures, asked, slower);
        if self.world.is_none() && !had {
            return (best, choice.most());
        }
        let (mut best, sum) = chosen_by(&best, |_| false, choice.most(), &takes);
        let room = self.world.unwrap_or_default().min(MOST.saturating_sub(sum));
        let (world, bytes) = best_of_the_world_by(open, &pieces[textures.len()..], room, &takes);
        best.extend(world);
        (best, sum + bytes + OWN)
    }

    /// The same where nothing is packed.
    #[cfg(test)]
    fn best(&self, open: &[Open], pieces: &[Piece], asked: &HashMap<Id, u8>, slower: f32, choice: Choice, had: bool) -> (Vec<Piece>, u64) {
        self.best_by(open, pieces, asked, slower, choice, had, |piece| store::takes(piece.bytes))
    }

    /// How many bytes lie there of the other kind.
    fn beside(&self) -> u64 {
        let other = self.form.other();
        store::state_of(&other.folder(&self.folder), other).bytes
    }

    /// What there is, and with a choice how much that would be.
    fn state(&self) -> Result<String, String> {
        let beside = self.beside();
        // (Who names no choice wants to know whether there is something for the game. That takes both kinds, so either of them will do.)
        if self.choice.is_none() && self.form == Form::Packed && beside != 0 && store::state_of(&self.lies(), self.form).pieces == 0 {
            return self.state_with(Form::Raw, 0);
        }
        self.state_with(self.form, beside)
    }

    /// The same of one kind. `others`: so many bytes lie there of the other one, and go when this one is through.
    fn state_with(&self, form: Form, others: u64) -> Result<String, String> {
        let lies_in = form.folder(&self.folder);
        let (there, note, (files, pools)) = (store::state_of(&lies_in, form), Note::read(&lies_in), self.files()?);
        let pools_changed = there.pieces != 0 && note.as_ref().is_some_and(|note| note.pools != pools);
        let mut old = there.old;
        // (The lists of archives that are right; and how much of the world there is to be, and how much of that is missing.)
        let (mut lists, mut world, mut good) = (0, [0, 0], 0);
        let (planned, needs) = match self.choice {
            Some(choice) => {
                // (PLAY ends whoever asked, and that is another process than this one: nobody reads the drive beside the game's start.)
                let Ok((mut open, mut pieces)) = self.open_until(&files, false, &mut || self.waits.as_ref().is_some_and(Process::has_ended).then_some(Ends::Asked))? else { return Err("nobody waits for the answer any more".into()) };
                let (slower, had) = note.as_ref().map_or((1.0, false), |note| (note.slower, note.world.is_some()));
                [lists, _] = self.adds_the_world(self.world.is_some() || had, &mut open, &mut pieces);
                let from = if old { None } else { Reader::open_as(&lies_in, form).ok() };
                let takes = Takes::new(form, &open, |id| from.as_ref()?.stored(id));
                let (best, most) = self.best_by(&open, &pieces, &store::asked(&self.folder), slower, choice, had, |piece| takes.of(piece));
                let is_there = |piece: &Piece| from.as_ref().is_some_and(|from| open[usize::from(piece.pool)].id(piece).is_some_and(|id| from.has(id)));
                let gone;
                [good, gone] = self.good_and_gone(there.bytes, &open, &pieces, |id| from.as_ref()?.stored(id));
                let (wanted, planned) = chosen_by(&best, |_| false, beside(most, there.bytes, gone), |piece| takes.of(piece));
                if pools_changed && !from.as_ref().is_some_and(|from| self.stays_by(there.bytes, &open, &pieces, |id| from.stored(id))) {
                    old = true;
                }
                let needs = if old { planned } else { wanted.iter().filter(|piece| !is_there(*piece)).map(|piece| takes.of(piece)).sum() };
                for piece in wanted.iter().filter(|piece| is_of_the_world(&open, piece)) {
                    let takes = takes.of(piece);
                    world = [world[0] + takes, world[1] + if old || !is_there(piece) { takes } else { 0 }];
                }
                (planned, needs)
            }
            None => {
                // (PLAY asks like this and waits for the answer, so no pool is opened here, whatever has changed: that would be at each start until all is prepared anew. A piece of a
                // file that is another by now is not found, and is unpacked as ever. Whoever names a choice hears that it is old.)
                let planned = note.as_ref().map_or(0, |note| note.planned);
                (planned, planned.saturating_sub(if old { 0 } else { there.bytes }))
            }
        };
        // (What is of no use any more lies on the drive all the same, and goes as soon as the next one begins.)
        let (bytes, lies, goes) = if old { (0, bytes_in(&lies_in), bytes_in(&lies_in)) } else { (there.bytes, there.bytes, 0) };
        let goes = goes + others;
        // (Archives may have changed by themselves, others may have come, and the player's game asks for more things each time: up to a tenth of the world may be missing.)
        let is_most_of_it = world[1] <= (world[0] / 10).max(LEFT_OUT);
        // (All that was chosen is there, though the last bytes of the room fitted no piece.)
        let is_done = note.as_ref().is_some_and(|note| {
            note.done && note.pools == pools && bytes + LEFT_OUT >= note.planned && self.choice.is_none_or(|choice| choice == note.choice && self.world.filter(|_| lists != 0) == note.world) && is_most_of_it
        });
        let state = if old {
            "old"
        } else if there.pieces == 0 {
            "none"
        } else if is_done || needs == 0 && self.choice.is_some() {
            "ready"
        } else {
            "part"
        };
        // (What is ready needs something when the player's game has asked for others since: the next one makes room for those.)
        let needs = if state == "ready" && (needs <= LEFT_OUT || self.choice.is_none()) { 0 } else { needs };
        // (How much that is packed takes is a guess before. When all is there it is known.)
        let planned = if state == "ready" && form == Form::Packed { bytes } else { planned };
        // (Before the first one its folder may not be there: then the one above it says how much is free.)
        let there_is = self.folder.ancestors().find(|folder| folder.is_dir()).unwrap_or(&self.folder);
        let free = free_on_disk(there_is);
        let more = if self.choice == Some(Choice::Everything) { needs } else { planned.saturating_sub(bytes) };
        let own = self.world.map_or_else(String::new, |_| format!(r#","lists":{lists},"world":{},"world_needs":{}"#, world[0], world[1].min(needs)));
        // (After an update of the game: how much of what lies there is still good. Only who names a choice has it reckoned.)
        let update = if pools_changed && self.choice.is_some() { format!(r#","changed":true,"good":{}"#, good.min(lies)) } else { String::new() };
        let own = if others == 0 { own } else { format!(r#"{own},"beside":{others}"#) };
        Ok(format!(
            r#"{{"ahead":"state","state":"{state}","bytes":{lies},"pieces":{},"planned":{planned},"free":{},"needs":{needs},"fits":{},"drive":"{}","folder":{}{own}{update}}}"#,
            there.pieces,
            json_free(free),
            free.saturating_add(goes).saturating_sub(more) >= STAYS,
            match turns(there_is) {
                Some(true) => "disk",
                Some(false) => "ssd",
                None => "unknown",
            },
            quoted(&self.folder.to_string_lossy()),
        ))
    }

    /// `ends`: whether it is to end, asked again and again.
    fn prepares(&self, choice: Choice, ends: &mut dyn FnMut() -> Option<Ends>) -> Result<Option<Ends>, String> {
        let began = Instant::now();
        std::fs::create_dir_all(&self.folder).map_err(|why| self.no(&why))?;
        if runs_now(&self.program) {
            return Ok(Some(Ends::Game));
        }
        if turns(&self.folder) == Some(true) {
            return Err("this is a hard disk: with prepared textures on one the game would wait longer than it does now".into());
        }
        // (Hold the store before touching a stop file or old parts, so a second launcher cannot eat the first one's stop.)
        // (The first store is held whichever kind is made: by that everybody sees that somebody is at work here.)
        let first = Writer::open(&self.folder).map_err(|why| self.no(&why))?;
        let lies = self.lies();
        let (mut to, mut other) = match self.form {
            Form::Raw => {
                let packed = Form::Packed.folder(&self.folder);
                (first, if packed.is_dir() { Some(Writer::open_as(&packed, Form::Packed).map_err(|why| self.no(&why))?) } else { None })
            }
            Form::Packed => (Writer::open_as(&lies, Form::Packed).map_err(|why| self.no(&why))?, Some(first)),
        };
        // (One from before was for one from before.)
        let _ = Patience::of(HELD).with(|| std::fs::remove_file(self.folder.join(STOP)));
        // (Not for want of room: somebody who wants less of it than before is about to give some back.)
        if let Some(ends) = self.is_ended() {
            return Ok(Some(ends));
        }
        let (files, pools) = self.files()?;
        let mut before = Note::read(&lies);
        let (mut open, mut pieces) = match self.open_until(&files, true, &mut || ends().filter(|&why| why != Ends::Room))? {
            Ok(both) => both,
            Err(why) => return Ok(Some(why)),
        };
        // (Also where there was one and is to be none: `stays` has to know what is still good.)
        let had = before.as_ref().is_some_and(|note| note.world.is_some());
        let [lists, changed] = self.adds_the_world(self.world.is_some() || had, &mut open, &mut pieces);
        if before.as_ref().is_some_and(|note| note.pools != pools) {
            if self.stays_by(to.bytes(), &open, &pieces, |id| to.stored(id)) {
                say(format_args!("textures ahead: some of the game's files are new or changed: keeping what still fits and preparing the rest"));
            } else {
                say(format_args!("textures ahead: the game's files are others than those this was prepared from: it begins anew"));
                to.clear().map_err(|why| self.no(&why))?;
                before = None;
            }
        }
        if let Some(why) = ends().filter(|&why| why != Ends::Room) {
            return Ok(Some(why));
        }
        let tables = Tables::builtin().map_err(|why| format!("no packed texture can be read: {why:?}"))?;
        // (What the other kind was chosen by holds for this one, too.)
        let known = before.as_ref().map(|note| note.slower).or_else(|| Some(Note::read(&self.form.other().folder(&self.folder))?.slower));
        let slower = known.unwrap_or_else(|| slower(&open, of_pools(&open, &pieces), &tables));
        let asked = store::asked(&self.folder);
        let had = before.as_ref().is_some_and(|note| note.world.is_some());
        let takes = Takes::new(self.form, &open, |id| to.stored(id));
        let (best, most) = self.best_by(&open, &pieces, &asked, slower, choice, had, |piece| takes.of(piece));
        if self.world.is_some() {
            let own = || best.iter().filter(|piece| is_of_the_world(&open, piece));
            let bytes: u64 = own().map(|piece| takes.of(piece)).sum();
            say(format_args!(r#"{{"ahead":"world","lists":{lists},"old":{changed},"pieces":{},"bytes":{bytes}}}"#, own().count()));
        }
        let (mut sum, mut upto, mut needs_work) = (0u64, 0usize, false);
        for (i, piece) in best.iter().enumerate() {
            let takes = takes.of(piece);
            if sum.saturating_add(takes) > most {
                continue;
            }
            sum += takes;
            upto = i + 1;
            needs_work |= open[usize::from(piece.pool)].id(piece).is_some_and(|id| !to.has(id));
        }
        if let Some(why) = ends().filter(|&why| why != Ends::Room) {
            return Ok(Some(why));
        }
        if needs_work && free_on_disk(&self.folder) > STAYS {
            self.helps(&open, &tables, &best[..upto])?;
        }
        if let Some(why) = ends().filter(|&why| why != Ends::Room) {
            return Ok(Some(why));
        }
        // (From here on some of it may go.)
        if let Some(note) = &before {
            Note { done: false, ..note.clone() }.write(&lies).map_err(|why| self.no(&why))?;
        }
        // (Each part has some bytes of its own: for those nothing goes. A world that nobody wants any more goes.)
        if to.bytes() > most.saturating_add(if had && self.world.is_none() { 0 } else { 1 << 20 }) {
            to.shrink(most).map_err(|why| self.no(&why))?;
        }
        // (What is of no use any more, behind an update of the game, stays among the rest and takes its room from what is needed least. Else the parts would go until none of it is left,
        // and it is spread over all of them.)
        let [_, gone] = self.good_and_gone(to.bytes(), &open, &pieces, |id| to.stored(id));
        let wanted = beside(most, to.bytes(), gone);
        if most != u64::MAX
            && let Some(why) = self.makes_room(&open, &best, &mut to, [most, wanted], ends)?
        {
            return Ok(Some(why));
        }
        let is_there = |piece: &Piece| open[usize::from(piece.pool)].id(piece).is_none_or(|id| to.has(id));
        let takes = Takes::new(self.form, &open, |id| to.stored(id));
        let room = most.saturating_sub(to.bytes());
        let mut fits = free_on_disk(&self.folder).saturating_sub(STAYS);
        let (mut all, wanted) = chosen_by(&best, is_there, room, |piece| takes.of(piece));
        let planned = to.bytes() + wanted;
        // (What lies there of the other kind makes room as far as it has to; the rest of it goes when all is there in this one. Until then the game has both.)
        if let Some(other) = other.as_mut().filter(|other| wanted > fits && other.bytes() != 0) {
            let folder = self.form.other().folder(&self.folder);
            if let Some(note) = Note::read(&folder) {
                Note { done: false, ..note }.write(&folder).map_err(|why| self.no(&why))?;
            }
            say(format_args!("textures ahead: the drive has no room for both kinds: {} MiB of the other one go first", (wanted - fits) >> 20));
            other.shrink(other.bytes().saturating_sub(wanted - fits)).map_err(|why| self.no(&why))?;
            fits = free_on_disk(&self.folder).saturating_sub(STAYS);
        }
        let is_short = wanted > fits;
        if is_short {
            say(format_args!("textures ahead: {} MiB are wanted, and there is room for {}: the best of them", wanted >> 20, fits >> 20));
            all = chosen_by(&best, is_there, fits, |piece| takes.of(piece)).0;
        }
        if whole() && choice == Choice::Everything {
            // (All of it goes in, so nothing is lost by not beginning with the best.)
            as_they_lie(&mut all);
        }
        drop(best);
        if self.form == Form::Raw {
            pieces = Vec::new();
        }
        // (Without a list there is no world yet, and the next one knows that.)
        let note = Note { pools, choice, world: self.world.filter(|_| lists != 0), slower, planned, done: false };
        note.write(&lies).map_err(|why| self.no(&why))?;
        tell(&open, &all, &asked);
        let mut ended = self.lays_in(&open, &tables, &all, &mut to, (planned, most), ends)?;
        if self.form == Form::Packed && ended.is_none() && !is_short {
            drop(all);
            ended = self.fills_up((&open, &pieces, &tables), &asked, slower, choice, &mut to, ends)?;
        }
        let (bytes, there) = (to.bytes(), to.pieces());
        if let Some(why) = ended.or(is_short.then_some(Ends::Room)) {
            return Ok(Some(why));
        }
        if let Some(changed) = open.iter().find(|one| !one.is_same()) {
            return Err(format!("{} changed while preparing; start again once it is settled", changed.file.name));
        }
        // (How much that is packed takes is known now.)
        let planned = if self.form == Form::Packed { bytes } else { planned };
        Note { planned, done: true, ..note }.write(&lies).map_err(|why| self.no(&why))?;
        // (All is there. What lies there of the other kind is of no use any more, and the player wants its room.)
        match other.take() {
            Some(mut raw) if self.form == Form::Packed => raw.clear().map_err(|why| self.no(&why))?,
            Some(packed) => {
                drop(packed);
                store::delete_packed(&self.folder).map_err(|why| self.no(&why))?;
            }
            None => {}
        }
        drop(to);
        say(format_args!(r#"{{"ahead":"done","bytes":{bytes},"pieces":{there},"seconds":{}}}"#, began.elapsed().as_secs()));
        Ok(None)
    }

    /// How much a piece takes that is packed is a guess before. When the best are in by that there may be room for more: they go in now, so often at the most.
    fn fills_up(
        &self,
        (open, pieces, tables): (&[Open], &[Piece], &Tables),
        asked: &HashMap<Id, u8>,
        slower: f32,
        choice: Choice,
        to: &mut Writer,
        ends: &mut dyn FnMut() -> Option<Ends>,
    ) -> Result<Option<Ends>, String> {
        const TIMES: usize = 5;
        for _ in 0..TIMES {
            if let Some(why) = ends() {
                return Ok(Some(why));
            }
            to.settle().map_err(|why| self.no(&why))?;
            let there = to.bytes();
            let (all, wanted, most) = {
                let takes = Takes::new(self.form, open, |id| to.stored(id));
                let (best, most) = self.best_by(open, pieces, asked, slower, choice, false, |piece| takes.of(piece));
                let is_there = |piece: &Piece| open[usize::from(piece.pool)].id(piece).is_none_or(|id| to.has(id));
                let (all, wanted) = chosen_by(&best, is_there, most.saturating_sub(there), |piece| takes.of(piece));
                (all, wanted, most)
            };
            // (The last bytes of the room are not worth another one.)
            if all.is_empty() || wanted <= LEFT_OUT {
                break;
            }
            say(format_args!("textures ahead: packed, there is room for {} more pieces", all.len()));
            if let Some(why) = self.lays_in(open, tables, &all, to, (there + wanted, most), ends)? {
                return Ok(Some(why));
            }
            // (What cannot be unpacked is not there the next time either.)
            if to.bytes() == there {
                break;
            }
        }
        Ok(None)
    }

    /// All the room may be used and others wanted by now: what the player's game has asked for since. The last parts go until there is room for what is missing. (There lies
    /// what was worth least the first time. What goes and is wanted all the same is laid in once more.)
    /// `most`: all there may be, and so much of it may be pieces somebody wants ([`beside`]).
    fn makes_room(&self, open: &[Open], best: &[Piece], to: &mut Writer, [most, wanted]: [u64; 2], ends: &mut dyn FnMut() -> Option<Ends>) -> Result<Option<Ends>, String> {
        let wanted: Vec<(Id, u64)> = {
            let takes = Takes::new(self.form, open, |id| to.stored(id));
            let wanted = chosen_by(best, |_| false, wanted, |piece| takes.of(piece)).0;
            wanted.iter().filter_map(|piece| Some((open[usize::from(piece.pool)].id(piece)?, takes.of(piece)))).collect()
        };
        loop {
            if let Some(why) = ends().filter(|&why| why != Ends::Room) {
                return Ok(Some(why));
            }
            let missing: u64 = wanted.iter().filter(|(id, _)| !to.has(*id)).map(|(_, takes)| takes).sum();
            let (there, room) = (to.bytes(), most.saturating_sub(to.bytes()));
            if there == 0 || missing <= room + LEFT_OUT {
                return Ok(None);
            }
            to.shrink(there.saturating_sub(missing - room)).map_err(|why| self.no(&why))?;
        }
    }

    /// Unpacks these on all threads there are but one, and lays them in, in their order. `planned`: so many bytes there are to be, more or less; `most`: and never more of those that are
    /// packed, for how many each takes is known only when it is.
    fn lays_in(
        &self,
        open: &[Open],
        tables: &Tables,
        pieces: &[Piece],
        to: &mut Writer,
        (planned, most): (u64, u64),
        ends: &mut dyn FnMut() -> Option<Ends>,
    ) -> Result<Option<Ends>, String> {
        /// More of these than this, and it is the drive or the whole of the game's files, and not one of them.
        const WRONG: usize = 1000;
        let runs = runs(pieces);
        let threads = xiaohu_native_core::processors::usable().saturating_sub(1).clamp(1, 16);
        let line = Line { open, pieces, runs: &runs, next: AtomicUsize::new(0), ahead: (threads * 2).max(8), packs: self.form == Form::Packed, there: Mutex::default(), wakes: Condvar::new(), stop: AtomicBool::new(false) };
        let (mut says, mut sealed, mut looked, mut wrong) = (Says::new(planned, to.bytes()), (Instant::now(), to.bytes()), Instant::now(), 0);
        let mut loose = LOOSE.start;
        let came = std::thread::scope(|scope| {
            let _stops = Stops(&line);
            for _ in 0..threads {
                scope.spawn(|| line.unpacks(tables));
            }
            for (n, run) in runs.iter().enumerate() {
                let done = loop {
                    if looked.elapsed() >= LOOKS {
                        looked = Instant::now();
                        if let Some(why) = ends() {
                            return Ok(Some(why));
                        }
                    }
                    if let Some(done) = line.take(n) {
                        break done;
                    }
                };
                let done = match done {
                    Ok(done) => done,
                    Err(Some(why)) => return Err(why),
                    Err(None) => return Ok(Some(ends().unwrap_or(Ends::Asked))),
                };
                let run_pool = &open[usize::from(pieces[run.start].pool)];
                if !run_pool.is_same() {
                    return Err(format!("{} changed while preparing; start again once it is settled", run_pool.file.name));
                }
                for (piece, unpacked) in pieces[run.clone()].iter().zip(done) {
                    let pool = &open[usize::from(piece.pool)];
                    // (The beginning of another part counts, too.)
                    if let (Form::Packed, Ok((stored, _))) = (self.form, &unpacked)
                        && to.bytes().saturating_add(store::takes(stored.len() as u32) + 64) > most
                    {
                        return Ok(None);
                    }
                    match unpacked {
                        Ok((bytes, sum)) => match pool.id(piece).map_or(Ok(false), |id| to.lay_sum(id, &bytes, sum)) {
                            Ok(_) => {}
                            Err(why) if why.kind() == io::ErrorKind::StorageFull => return Ok(Some(Ends::Room)),
                            Err(why) => return Err(self.no(&why)),
                        },
                        Err(why) => {
                            wrong += 1;
                            if wrong <= 20 {
                                say(format_args!("textures ahead: {} bytes of {} at {:#x} are left out: {why}", piece.stored, pool.file.name, piece.at));
                            }
                            // (In front of the world all textures are in. What cannot be had of it the game unpacks itself.)
                            if wrong > WRONG && pool.things.is_empty() {
                                return Err(format!("more than {WRONG} of the game's textures cannot be read or unpacked, the last one because: {why}. Have the game's files looked through"));
                            }
                        }
                    }
                }
                says.step(to, &self.folder);
                let new = to.bytes() - sealed.1;
                if new >= loose || sealed.0.elapsed() >= SEALS {
                    let began = Instant::now();
                    match to.seal() {
                        Ok(()) => {}
                        Err(why) if why.kind() == io::ErrorKind::StorageFull => return Ok(Some(Ends::Room)),
                        Err(why) => return Err(self.no(&why)),
                    }
                    loose = ((new as f64 / began.elapsed().as_secs_f64().max(0.001)) as u64).clamp(LOOSE.start, LOOSE.end);
                    sealed = (Instant::now(), to.bytes());
                }
            }
            Ok(None)
        });
        // (Also what was laid in before something ended it.)
        let came = match to.seal() {
            Ok(()) => came,
            Err(_) if came.is_err() => came,
            Err(why) if why.kind() == io::ErrorKind::StorageFull => Ok(Some(Ends::Room)),
            Err(why) => Err(self.no(&why)),
        };
        say(format_args!("textures ahead: {} pieces looked at in {} s on {threads} threads, {wrong} left out", pieces.len(), says.began.elapsed().as_secs()));
        came
    }

    /// Short drive test before writing: what a texture costs on this drive as it is and prepared, each from the drive itself and not from Windows' memory.
    /// Refuses to start when the drive is too slow for prepared textures to help.
    fn helps(&self, open: &[Open], tables: &Tables, pieces: &[Piece]) -> Result<(), String> {
        const SOME: usize = 64;
        const PROBE_BYTES: u64 = if cfg!(test) { 256 << 10 } else { 16 << 20 };
        if pieces.is_empty() {
            return Ok(());
        }
        let sample: Vec<&Piece> = pieces.iter().step_by((pieces.len() / SOME).max(1)).take(SOME).collect();
        let largest = sample.iter().map(|piece| u64::from(piece.bytes.max(piece.stored))).max().unwrap_or(PAGE);
        let Ok((probe, probe_file, probe_bytes)) = make_probe(&self.folder, PROBE_BYTES.max(largest)) else { return Ok(()) };
        // (One sector buffer and one unbuffered handle per pool, opened before timing so neither open nor allocation distorts the drive's speed.)
        let mut buf = vec![Sector([0; PAGE as usize]); ((largest as usize) + PAGE as usize).div_ceil(PAGE as usize)];
        let mut raw: Vec<Option<std::fs::File>> = (0..open.len()).map(|_| None).collect();
        let (mut unpacker, mut today, mut prepared) = (Unpacker::new(tables), Vec::new(), Vec::new());
        // (What is to lie there packed is packed here, read as long as it is then, and unpacked again. How many bytes that were, before and after.)
        let mut packer = (self.form == Form::Packed).then(packed::Packer::default);
        let (mut again, mut sums) = (Vec::new(), [0u64; 2]);
        for (i, piece) in sample.iter().enumerate() {
            let pool_idx = usize::from(piece.pool);
            if raw[pool_idx].is_none() {
                raw[pool_idx] = open_unbuffered(&open[pool_idx].path).ok();
            }
            let Some(pool_file) = &raw[pool_idx] else { continue };
            let began = Instant::now();
            let Ok(packed) = read_unbuffered(pool_file, piece.at, piece.stored as usize, &mut buf) else { continue };
            let Ok(unpacked) = unpacker.unpack(piece.packing, packed, piece.bytes) else { continue };
            let one = began.elapsed();
            let ours = match &mut packer {
                Some(packer) => match packer.pack(&unpacked) {
                    Some(ours) => Some((ours, crc32(0, &unpacked))),
                    None => continue,
                },
                None => None,
            };
            let bytes = ours.as_ref().map_or(piece.bytes as usize, |(ours, _)| ours.len());
            let Some(places) = probe_bytes.checked_sub(bytes as u64).map(|last| last / PAGE + 1) else { continue };
            // (Any place of the probe file does: it is as many bytes, aligned to a sector. A multiplication spreads the reads across it.)
            let at = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) % places * PAGE;
            again.resize(unpacked.len(), 0);
            let began = Instant::now();
            let Ok(there) = read_unbuffered(&probe_file, at, bytes, &mut buf) else { continue };
            match &ours {
                // (The sum is looked at in there.)
                Some((ours, sum)) => _ = std::hint::black_box(packed::unpack(ours, &mut again, *sum)),
                None => _ = std::hint::black_box(crc32(0, there)),
            }
            prepared.push(began.elapsed());
            sums = [sums[0] + unpacked.len() as u64, sums[1] + bytes as u64];
            today.push(one);
        }
        drop(probe_file);
        drop(probe);
        let n = today.len();
        if n == 0 {
            return Ok(());
        }
        let [today_us, prepared_us] = [today, prepared].map(|times| usual(times).as_micros());
        say(format_args!(r#"{{"ahead":"helps","today_us":{today_us},"prepared_us":{prepared_us},"pieces":{n}}}"#));
        if packer.is_some() {
            say(format_args!("textures ahead: of these {n} pieces {} of 100 bytes stay when they are packed", sums[1] * 100 / sums[0].max(1)));
        }
        if !cfg!(test) && too_slow(today_us, prepared_us) {
            return Err(format!(
                "this drive is too slow for prepared textures to help: reading one prepared took {prepared_us} us, more than twice the {today_us} us to read and unpack it"
            ));
        }
        if today_us > 0 && prepared_us * 5 >= today_us * 4 {
            say(format_args!(
                "textures ahead: this drive is hardly faster than your processor, it may help little ({prepared_us} us prepared against {today_us} us unpacked on the fly)"
            ));
        }
        Ok(())
    }

    /// Some of every pool, of both kinds of packing: whether what was prepared of them is to the byte what the game's own threads bring without it, with the noughts behind it.
    fn checks(&self) -> Result<(), String> {
        const OF_EACH: usize = 40;
        // (Nothing is kept there and nothing prepared, so all of it comes from the pools.)
        #[cfg(not(test))]
        let _ = reads::install(1, None);
        // (All tests share theirs: whoever put in others first would let the next one that asks for them fail.)
        #[cfg(test)]
        super::files::tests::threads();
        // (Of both kinds what there is, the one the game asks first in front.)
        let mut from = vec![Reader::open(&self.folder).map_err(|why| self.no(&why))?];
        let packed = Form::Packed.folder(&self.folder);
        if packed.is_dir() {
            from.push(Reader::open_as(&packed, Form::Packed).map_err(|why| self.no(&why))?);
        }
        let (files, _) = self.files()?;
        let (mut open, mut pieces) = self.open(&files, true)?;
        let has_world = [&self.folder, &packed].iter().any(|folder| Note::read(folder).is_some_and(|note| note.world.is_some()));
        self.adds_the_world(has_world, &mut open, &mut pieces);
        let (mut all, mut wrong) = (0, 0);
        for (number, pool) in open.iter().enumerate() {
            // (They stand in the order of their pools and archives.)
            let [from_here, to_here] = [number, number + 1].map(|number| pieces.partition_point(|piece| usize::from(piece.pool) < number));
            let mut line = String::new();
            for blocks in [false, true] {
                let is_one = |piece: &&Piece| matches!(piece.packing, Packing::Blocks(_)) == blocks && pool.id(piece).is_some_and(|id| from.iter().any(|from| from.has(id)));
                let there: Vec<&Piece> = pieces[from_here..to_here].iter().filter(is_one).collect();
                let mut right = 0;
                let some: Vec<_> = there.iter().step_by((there.len() / OF_EACH).max(1)).collect();
                for piece in &some {
                    let [mut is, mut was] = [0xCC, 0xDD].map(|other| vec![other; piece.bytes as usize]);
                    let to = is.as_mut_ptr() as usize;
                    let came = reads::now(vec![Read { from: Source::File(pool.file, piece.at), stored: piece.stored, packing: piece.packing, to, bytes: piece.bytes, kept: None }]);
                    let n = pool.id(piece).and_then(|id| from.iter().find(|from| from.has(id))?.get(id, &mut was));
                    was[n.unwrap_or(0)..].fill(0);
                    if came && n.is_some() && is == was {
                        right += 1;
                    } else {
                        let first = is.iter().zip(&was).position(|(is, was)| is != was);
                        say(format_args!("textures ahead: {} at {:#x} is NOT what was prepared (read: {came}, prepared: {n:?} of {} bytes, the first other one: {first:?})", pool.file.name, piece.at, piece.bytes));
                    }
                }
                (all, wrong) = (all + some.len(), wrong + some.len() - right);
                let _ = write!(line, "; {right} of {} {} are the same, of {} there", some.len(), if blocks { "in the console's packing" } else { "streams" }, there.len());
            }
            say(format_args!("textures ahead: {}{line}", pool.name));
        }
        say(format_args!(r#"{{"ahead":"checked","pieces":{all},"wrong":{wrong}}}"#));
        if wrong != 0 { Err(format!("{wrong} of {all} pieces are not what the game's files say")) } else { Ok(()) }
    }
}

/// What one of these takes as a rule: without the longest eighth. (One moment in which something else had the drive or the processor must not speak for all of them.)
fn usual(mut times: Vec<Duration>) -> Duration {
    times.sort_unstable();
    times.truncate((times.len() - times.len() / 8).max(1));
    times.iter().sum::<Duration>() / times.len().max(1) as u32
}

/// One sector, aligned as Windows wants for unbuffered reads and writes.
#[repr(C, align(4096))]
#[derive(Clone, Copy)]
struct Sector([u8; PAGE as usize]);

/// Deletes the temporary probe file when the test ends, however it ends.
struct Probe(PathBuf);

impl Drop for Probe {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Opens a file so Windows' own memory never answers for it.
fn open_unbuffered(path: &Path) -> io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_NO_BUFFERING)
        .open(path)
}

/// Reads `bytes` from `at` past Windows' cache into an already-allocated sector buffer.
fn read_unbuffered<'a>(file: &std::fs::File, at: u64, bytes: usize, sectors: &'a mut [Sector]) -> io::Result<&'a [u8]> {
    const SECTOR: usize = size_of::<Sector>();
    let before = (at % SECTOR as u64) as usize;
    let count = (before + bytes).div_ceil(SECTOR);
    let from = at - before as u64;
    let buf = sectors.get_mut(..count).ok_or(io::ErrorKind::InvalidInput)?;
    // SAFETY: `Sector` is `#[repr(C, align(4096))]` wrapping `[u8; 4096]`, so `count` sectors are `count * SECTOR` contiguous bytes.
    let raw = unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), count * SECTOR) };
    let mut got = 0;
    while got < before + bytes {
        let n = file.seek_read(&mut raw[got..], from + got as u64)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        got += n;
    }
    Ok(&raw[before..before + bytes])
}

/// Writes a small file directly to the drive (never into Windows' cache) so reading it measures the drive itself.
fn make_probe(folder: &Path, bytes: u64) -> io::Result<(Probe, std::fs::File, u64)> {
    const SECTOR: usize = size_of::<Sector>();
    const CHUNK: usize = 256;
    let total = bytes.max(PAGE).next_multiple_of(PAGE);
    let path = folder.join("plan.probe");
    let probe = Probe(path.clone());
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH)
        .open(&path)?;
    let mut chunk = vec![Sector([0; SECTOR]); CHUNK];
    let mut left = (total / PAGE) as usize;
    let mut step = 0u64;
    while left > 0 {
        let take = left.min(CHUNK);
        for sector in &mut chunk[..take] {
            // (Every sector is distinct and non-zero so neither NTFS nor a drive can skip reading it.)
            step = step.wrapping_add(1);
            let word = step.wrapping_mul(0x9E37_79B9_7F4A_7C15).to_le_bytes();
            for slot in sector.0.chunks_exact_mut(8) {
                slot.copy_from_slice(&word);
            }
        }
        // SAFETY: `take` sectors are `take * SECTOR` contiguous, 4096-byte-aligned bytes.
        let raw = unsafe { std::slice::from_raw_parts(chunk.as_ptr().cast::<u8>(), take * SECTOR) };
        out.write_all(raw)?;
        left -= take;
    }
    drop(out);
    let file = open_unbuffered(&path)?;
    Ok((probe, file, total))
}

/// Whether reading unpacked pieces from this drive is so slow that the game itself would switch the store off:
/// at least a millisecond a piece and at least twice as long as reading and unpacking on the fly.
fn too_slow(today_us: u128, prepared_us: u128) -> bool {
    const MATTERS_US: u128 = 1000;
    today_us > 0 && prepared_us >= MATTERS_US && prepared_us >= today_us * 2
}

/// What is about to be prepared, for the log.
fn tell(open: &[Open], pieces: &[Piece], asked: &HashMap<Id, u8>) {
    let mut sums: BTreeMap<&str, [u64; 3]> = BTreeMap::new();
    let mut own = 0;
    for piece in pieces {
        let pool = &open[usize::from(piece.pool)];
        let others = if pool.things.is_empty() { "others" } else { "the world" };
        let name = GROUPS.iter().find(|(begins, _)| pool.name.starts_with(begins)).map_or(others, |(begins, _)| *begins);
        sums.entry(name).or_default()[piece.level as usize] += u64::from(piece.bytes);
        own += usize::from(!asked.is_empty() && pool.id(piece).is_some_and(|id| asked.contains_key(&id)));
    }
    say(format_args!("textures ahead: {} pieces to prepare, {own} of them on the player's own list of {}. MiB of the finest level, the second and the coarse end:", pieces.len(), asked.len()));
    for (name, [finest, second, tail]) in sums {
        say(format_args!("textures ahead:   {name}: {}, {}, {}", finest >> 20, second >> 20, tail >> 20));
    }
}

/// How many bytes of `most` are left for pieces somebody wants, beside the `gone` among the `bytes` there are. More than a tenth of those does not stay (`stays_with`): then as if there were none.
fn beside(most: u64, bytes: u64, gone: u64) -> u64 {
    if most == u64::MAX || gone > bytes / 10 { most } else { most.saturating_sub(gone) }
}

/// Whether the kept pieces of unchanged pools may stay when some files are new or changed: what is gone of the pools (leaving aside runtime-filled bytes) is a tenth at most.
fn stays_with(bytes: u64, filled: u64, good: u64, free: u64) -> bool {
    let pool_bytes = bytes.saturating_sub(filled.min(bytes));
    let gone = pool_bytes.saturating_sub(good);
    pool_bytes != 0 && good != 0 && gone <= pool_bytes / 10 && free.saturating_sub(STAYS) >= gone
}

#[cfg(test)]
#[path = "textures_ahead_tests.rs"]
mod tests;
