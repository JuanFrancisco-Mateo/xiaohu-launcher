//! Pictures of mods in place of the game's own textures: the `.dgtex` files in the folders of mods (docs/MODS.md; docs/PC_SYSTEM.md, "Files").
//!
//! The game has its textures in pools (`.ttpf`), packed files like others ([`super::files`]): a table, then blocks. The first block lists all textures of the
//! pool, with a record of sixteen bytes and a key of eight for each; the rest are the pictures. A `.dgtex` has one picture as the console's card wants it, and
//! says which pool and which key it is for. No file of the game's is touched. When the game opens such a pool, it sees a longer one: the table goes on behind
//! the file's own end, the records of the textures that are replaced name places there, and what is read there comes out of the mods' files ([`Laid::read`]).
//!
//! That one place is enough. The engine wants such a texture level by level like any other, and the threads that read do the rest: nobody waits for it, and
//! nothing of a picture stays in memory here. No store can take the one for the other, either. The textures kept unpacked ([`super::store`]) go by their place
//! in the pool's own file, where there is what always was there; the card's go by pool and number, and a number is one picture for as long as the game runs.
//!
//! A file counts if it is whole and has the size and format of a texture of the same pool, to the byte. All of that is looked at before the game begins; what
//! does not fit is left out and named in the log. What adds a texture instead of replacing one is left out, too: the engine never asks for the small levels
//! of such a one by itself.
//!
//! The textures in packages of VISE ([`crate::vise::packages`]) come along where single files replace something already, for then VISE's own plugin finds no way
//! in ([`super::mods_are_in`]), or where that plugin is not there. Else they are left to it: it can add textures, too. Single files win over packages, as in VISE.
//!
//! The format, and how a pool is made longer, are from VISE by letilav0 (`plugins/vise-textures`; MIT License, Copyright (c) 2026 letilav0), written anew here.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Instant;

use super::files::File;

/// `0`: the game has its own textures, whatever lies there. It is on by itself, and says nothing while mods are off. (`every`, a test's: a picture stands for
/// all textures of its pool that have its size and format, not only for its own.)
const SWITCH: &str = "XIAOHU_NATIVE_MOD_TEXTURES";
/// `1` (off by itself, until a run has shown such a texture in the game): a picture may also have a size and format that only other pools of the game have.
const OTHER_POOLS: &str = "XIAOHU_NATIVE_MOD_TEXTURES_OTHER_POOLS";
/// What a file says of its picture comes before it.
const HEAD: usize = 512;
/// So many files are taken, each of so many bytes, from folders so deep, and no more.
const FILES: usize = 4096;
const LARGEST: u64 = 1 << 30;
const DEEPEST: usize = 16;
/// So many are opened by one thread. (Whoever looks for viruses may take some milliseconds for each.)
const EACH: usize = 64;
/// Why one is left out that a plugin of VISE's could bring.
const ADDS: &str = "it adds a texture, and only one that replaces a texture of the game's can be used here";
/// So many of those left out are named in the log.
const NAMED: usize = 24;

/// The engine counts places in files by so many bytes, and places in what is unpacked by so many ([`super::files`]).
const STEP: u64 = 256;
const PAGE: u64 = 4096;
/// The last place of each kind a word of the table, and a texture's record, can name.
const STEPS: u64 = 0x3FF_FFFF;
const PAGES: u64 = 0x1F_FFFF;
/// In a pool's list, what is before the records, and how long one is.
const BEFORE: u64 = 16;
const RECORD: usize = 16;

/// A word of a pool's table: where a block that is not packed lies in the file, and which bytes of the whole it begins with.
fn word(place: u64, first: u64) -> u64 {
    place / STEP | first / PAGE << 30
}

fn place(word: u64) -> u64 {
    (word & STEPS) * STEP
}

fn first(word: u64) -> u64 {
    (word >> 30 & 0x3F_FFFF) * PAGE
}

/// The page of the whole a texture begins with, as its record has it.
fn page(record: &[u8; RECORD]) -> u64 {
    u64::from(u32::from_le_bytes([record[8], record[9], record[10], record[11]])) & PAGES
}

/// The same record for a texture that begins elsewhere.
fn moved(mut record: [u8; RECORD], page: u64) -> [u8; RECORD] {
    let others = u32::from_le_bytes([record[8], record[9], record[10], record[11]]) & !(PAGES as u32);
    record[8..12].copy_from_slice(&(others | page as u32).to_le_bytes());
    record
}

// ---- A mod's file ------------------------------------------------------------------------------------------------------------------------

/// A pool's place in the game's folder as it is spelled here: small letters, and `\` between two names. Nothing that leads out of that folder, and no other
/// kind of file.
fn pool_of(path: &str) -> Option<String> {
    let path = path.replace('/', "\\").to_ascii_lowercase();
    let is_name = |name: &str| !name.is_empty() && !name.ends_with(['.', ' ']) && name.bytes().all(|c| (0x20..0x7F).contains(&c) && !b"<>:\"|?*".contains(&c));
    (path.ends_with(".ttpf") && path.split('\\').all(is_name)).then_some(path)
}

/// The same of a file that the game opens, by what it calls it. (There may be steps in that which lead nowhere.)
fn opened_as(name: &str) -> Option<String> {
    let bare = [r"\??\", r"\\?\", r"\?\"].iter().find_map(|start| name.strip_prefix(start)).unwrap_or(name);
    let mut steps = Vec::new();
    for step in bare.strip_prefix("g:")?.split(['\\', '/']) {
        match step {
            "" | "." => {}
            ".." => _ = steps.pop(),
            step => steps.push(step),
        }
    }
    pool_of(&steps.join("\\"))
}

/// What a `.dgtex` says of its picture.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Says {
    pool: String,
    key: u64,
    /// The size and format, as the first half of a record has them.
    kind: Kind,
    bytes: u64,
    /// The blocks it is cut into, one behind the other.
    pieces: Vec<u64>,
}

impl Says {
    /// From how a file begins that has so many bytes.
    fn of(head: &[u8; HEAD], file: u64) -> Result<Says, String> {
        // (What the numbers below say of places and sizes in the file is looked at there: it is the check a file has to pass to be added in F1.)
        if !crate::mods::is_valid_dgtex_header(head, file) {
            return Err("it is no whole .dgtex file of version 2".into());
        }
        let number = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        if number(8) != 1 {
            return Err(ADDS.into());
        }
        let (bytes, count, name) = (u64::from(number(40)), number(44) as usize, usize::from(u16::from_le_bytes([head[176], head[177]])));
        if file != HEAD as u64 + bytes {
            return Err(format!("it has {file} bytes and says {}", HEAD as u64 + bytes));
        }
        let pieces = (0..count).map(|i| u64::from(number(48 + 4 * i))).collect();
        Ok(Says {
            pool: pool_of(&String::from_utf8_lossy(&head[178..178 + name])).ok_or("it names no pool of textures in the game's folder")?,
            key: u64::from(number(16)) | u64::from(number(20)) << 32,
            kind: std::array::from_fn(|i| head[24 + i]),
            bytes,
            pieces,
        })
    }
}

/// A file of a mod's that is whole. It stays open, for its picture is read from it.
struct Texture {
    path: PathBuf,
    /// As it may stand in the log.
    name: String,
    /// It is of a package of VISE's, and no single file.
    packed: bool,
    says: Says,
    file: File,
}

impl Texture {
    fn open(path: &Path, name: &str) -> Result<Texture, String> {
        // (Not one that somebody is still writing. And the picture stays what it is now, though the player switches the mod off or puts another file there while the
        // game runs.)
        let file = File::open_for_good(&wide(path), name).map_err(|why| why.to_string())?;
        if !(HEAD as u64 + 1..=LARGEST).contains(&file.bytes) {
            return Err(format!("it has {} bytes, too few or too many for a texture", file.bytes));
        }
        let mut head = [0; HEAD];
        file.read(0, &mut head).map_err(|why| why.to_string())?;
        Ok(Texture { path: path.to_owned(), name: name.to_owned(), packed: false, says: Says::of(&head, file.bytes)?, file })
    }
}

/// With its end, as Windows wants it.
fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// The `.dgtex` files in a folder and in those below it. Not what a link leads to, and nothing in a folder that is put aside: one whose name begins with a
/// point or ends with `.off`, or where a mod went that was removed.
fn find(folder: &Path, deep: usize, all: &mut Vec<PathBuf>) {
    let Ok(items) = std::fs::read_dir(folder) else { return };
    for item in items.flatten() {
        let Ok(kind) = item.file_type() else { continue };
        let name = item.file_name().to_string_lossy().to_lowercase();
        if kind.is_dir() {
            let aside = name.starts_with('.') || name.ends_with(".off") || name.starts_with("removed-");
            if !aside && deep < DEEPEST {
                find(&item.path(), deep + 1, all);
            }
        } else if kind.is_file() && name.ends_with(".dgtex") {
            all.push(item.path());
        }
    }
}

/// A path as Windows takes it: one file has one of these.
fn spelled(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// All of them in these folders, one folder after the other, each by name: of two for the same texture the later one counts. (One of the folders may lie in
/// another. Each file is there once.)
fn files_in(folders: &[PathBuf]) -> Vec<PathBuf> {
    let (mut all, mut seen) = (Vec::new(), HashSet::new());
    for folder in folders.iter().filter(|folder| std::fs::symlink_metadata(folder).is_ok_and(|about| about.file_type().is_dir())) {
        let mut here = Vec::new();
        find(folder, 0, &mut here);
        here.sort_by_cached_key(|path| spelled(path));
        all.extend(here.into_iter().filter(|path| seen.insert(spelled(path))));
    }
    if all.len() > FILES {
        tracing::warn!("mods: there are {} texture files, and only the last {FILES} of them count", all.len());
        // (The later one counts, so those that go are the first.)
        all.drain(..all.len() - FILES);
    }
    all
}

/// Those in these packages, and then the single `files`, which so win over them, and how many are of packages: no more than there is room for beside the others.
fn with_packages(packages: &[PathBuf], files: &[PathBuf]) -> (Vec<PathBuf>, usize) {
    let single: HashSet<String> = files.iter().map(|path| spelled(path)).collect();
    let mut all = files_in(packages);
    all.retain(|path| !single.contains(&spelled(path)));
    let room = FILES.saturating_sub(files.len());
    if all.len() > room {
        tracing::warn!("mods: with the single files there are more than {FILES} texture files, and only the last {room} of VISE's packages count");
        all.drain(..all.len() - room);
    }
    let of_packages = all.len();
    all.extend_from_slice(files);
    (all, of_packages)
}

/// Opens them, several at once. In the same order.
fn opened(paths: &[PathBuf]) -> Vec<(String, Result<Texture, String>)> {
    let open = |path: &PathBuf| {
        let name = crate::mods::shown(&path.file_name().unwrap_or_default().to_string_lossy());
        let texture = Texture::open(path, &name);
        (name, texture)
    };
    std::thread::scope(|scope| {
        let parts: Vec<_> = paths.chunks(EACH).map(|part| scope.spawn(move || part.iter().map(open).collect::<Vec<_>>())).collect();
        parts.into_iter().flat_map(|part| part.join().unwrap_or_default()).collect()
    })
}

// ---- A pool of the game's ----------------------------------------------------------------------------------------------------------------

/// What has to be known of a pool to lay something over it, or to unpack what is in it.
pub(super) struct Pool {
    /// The file: how long, and when it was written.
    bytes: u64,
    time: u64,
    pub(super) words: Vec<u64>,
    /// How many bytes it has unpacked.
    all: u64,
    /// Where in the file the list of its textures is.
    list: u64,
    records: Vec<[u8; RECORD]>,
    /// In their order.
    keys: Vec<u64>,
    /// Sizes and formats that other pools of the game have and this one does not, and how many bytes a texture of each has ([`kinds_elsewhere`]).
    elsewhere: HashMap<Kind, u64>,
}

/// A texture's size and format: the first half of its record.
type Kind = [u8; 8];

/// Whether all of a record but its place follows from its size and format. In the game's 352,461 records the rest is nought in every one of the 38,842 whose
/// kind ends in nought; in others it says something of that one texture, which nobody can make up.
fn is_plain(kind: &Kind) -> bool {
    kind[7] == 0
}

/// A file's name with why something with it did not go.
type Left = (String, String);

impl Pool {
    pub(super) fn of(file: &File) -> Result<Pool, String> {
        // (Any number in it may be wrong: what the file does not have is not asked for.)
        let read = |at: u64, bytes: u64| {
            if at.checked_add(bytes).is_none_or(|end| end > file.bytes) {
                return Err("it is cut off".to_owned());
            }
            let mut out = vec![0; bytes as usize];
            file.read(at, &mut out).map(|()| out).map_err(|why| why.to_string())
        };
        let long = |bytes: &[u8]| u64::from_le_bytes(std::array::from_fn(|i| bytes[i]));
        let head = read(0, 16)?;
        let (count, all) = (long(&head) >> 32, long(&head[8..]) & 0xFF_FFFF_FFFF);
        if !head.starts_with(b"RDS5") || !(3..=1 << 22).contains(&count) {
            return Err("it is no pool of textures".into());
        }
        let words: Vec<u64> = read(16, count * 8)?.chunks_exact(8).map(long).collect();
        let (list, room, end) = (words[0], first(words[1]), words[words.len() - 1]);
        // The list is the first block and not packed, and the last word says where the file ends, and the whole.
        if list >> 26 & 0xF != 0 || first(list) != 0 || (place(end), first(end)) != (file.bytes, all) {
            return Err("it is laid out otherwise than the pools known here".into());
        }
        let list = place(list);
        let head = read(list, BEFORE)?;
        let (version, count) = (long(&head) >> 32, long(&head[8..]) & 0xFFFF_FFFF);
        if !head.starts_with(b"ETPF") || version != 634 || !(1..=1 << 20).contains(&count) || BEFORE + count * 24 > room {
            return Err("its list of textures is of a kind not known here".into());
        }
        let records: Vec<[u8; RECORD]> = read(list + BEFORE, count * 16)?.chunks_exact(RECORD).map(|record| std::array::from_fn(|i| record[i])).collect();
        let keys: Vec<u64> = read(list + BEFORE + count * 16, count * 8)?.chunks_exact(8).map(long).collect();
        if !keys.is_sorted_by(|one, next| one < next) {
            return Err("its textures are not in their order".into());
        }
        Ok(Pool { bytes: file.bytes, time: file.time, words, all, list, records, keys, elsewhere: HashMap::new() })
    }

    /// Where its textures begin, in order, and where the last one ends.
    pub(super) fn pages(&self) -> Vec<u64> {
        let mut pages: Vec<u64> = self.records.iter().map(page).chain([self.all / PAGE]).collect();
        pages.sort_unstable();
        pages
    }

    /// How many bytes the texture of this record has.
    fn bytes_of(record: &[u8; RECORD], pages: &[u64]) -> u64 {
        let from = page(record);
        pages.get(pages.partition_point(|&page| page <= from)).map_or(0, |next| (next - from) * PAGE)
    }

    /// Which of its textures this is for, and the record of one with its size and format. `pages`: [`Self::pages`].
    ///
    /// (They lie one behind the other without a gap, and all of one size and format have the same number of bytes: so it is with the game's 352,000.)
    fn fits(&self, says: &Says, pages: &[u64]) -> Result<(usize, [u8; RECORD]), String> {
        let own = self.keys.binary_search(&says.key).map_err(|_| format!("{} has no texture {:016X}", says.pool, says.key))?;
        // (It may be another one's size: what the engine has to know of that it knows then. One that no texture here has would be new to it.)
        let is_like = |i: &usize| self.records[*i][..8] == says.kind;
        let (record, bytes) = match Some(own).filter(is_like).or_else(|| (0..self.records.len()).find(is_like)) {
            Some(like) => (self.records[like], Self::bytes_of(&self.records[like], pages)),
            // (The game has it, only not in this pool. All that such a record says beside its place is known then.)
            None => {
                let bytes = *self.elsewhere.get(&says.kind).ok_or("no texture of its pool has this size and format")?;
                let mut record = [0; RECORD];
                record[..8].copy_from_slice(&says.kind);
                (record, bytes)
            }
        };
        if bytes != says.bytes {
            return Err(format!("its picture has {} bytes, and one of this size and format has {bytes}", says.bytes));
        }
        Ok((own, record))
    }

    /// With these over it, by their keys (nothing: with none), and those that do not fit. `every`: see [`SWITCH`].
    fn under(self, textures: BTreeMap<u64, Texture>, every: bool) -> (Option<Laid>, Vec<Left>) {
        let (mut left, pages) = (Vec::new(), self.pages());
        // The new blocks begin where the last one of the pool's own ends, in the file and in the whole. The table's last word says where; it goes to the new end.
        let (mut words, end) = (self.words.clone(), self.words[self.words.len() - 1]);
        words.pop();
        let (mut at, mut all) = (self.bytes, self.all);
        let (mut records, mut pictures, mut also) = (BTreeMap::new(), Vec::new(), Vec::new());
        // (Single files first: if the pool has no room for all, what stays out is of a package.)
        let mut textures: Vec<Texture> = textures.into_values().collect();
        textures.sort_by_key(|texture| texture.packed);
        for Texture { path, name, says, file, .. } in textures {
            let (own, like) = match self.fits(&says, &pages) {
                Ok(found) => found,
                Err(why) => {
                    left.push((name, why));
                    continue;
                }
            };
            if (all + says.bytes) / PAGE > PAGES || (at + says.bytes) / STEP > STEPS {
                left.push((name, "its pool cannot be any larger".to_owned()));
                continue;
            }
            let record = moved(like, all / PAGE);
            records.insert(own, record);
            if every {
                also.extend((0..self.records.len()).filter(|&i| self.records[i][..8] == says.kind).map(|i| (i, record)));
            }
            pictures.push(Picture { at, bytes: says.bytes, path, name, file });
            for piece in says.pieces {
                words.push(word(at, all));
                at += piece;
                all += piece;
            }
        }
        for (i, record) in also {
            records.entry(i).or_insert(record);
        }
        if records.is_empty() {
            return (None, left);
        }
        // (With what else the last word has: how the last block of the pool's own is packed.)
        words.push(word(at, all) | end & 0xF << 26 | end >> 52 << 52);
        let records = records.into_iter().map(|(i, record)| (self.list + BEFORE + (i * RECORD) as u64, record)).collect();
        (Some(Laid { bytes: self.bytes, time: self.time, words: words.into(), all, records, pictures }), left)
    }
}

/// Of these sizes and formats those that some of the pools have, with the bytes of a texture of each.
fn kinds_elsewhere<'a>(wanted: &HashSet<Kind>, pools: impl Iterator<Item = &'a Pool>) -> HashMap<Kind, u64> {
    let mut there = HashMap::new();
    for pool in pools {
        if there.len() == wanted.len() {
            break;
        }
        let pages = pool.pages();
        for record in &pool.records {
            let kind: Kind = std::array::from_fn(|i| record[i]);
            if wanted.contains(&kind) {
                there.entry(kind).or_insert_with(|| Pool::bytes_of(record, &pages));
            }
        }
    }
    there
}

/// A mod's picture behind the end of a pool's own file: from which byte on, and how many.
struct Picture {
    at: u64,
    bytes: u64,
    path: PathBuf,
    name: String,
    file: File,
}

/// What mods have laid over a pool of the game's.
pub(super) struct Laid {
    /// The pool's own file as it was when this was made: how long, and when it was written.
    bytes: u64,
    time: u64,
    /// The table, with the new blocks, and how many bytes the whole has unpacked with them.
    pub(super) words: Box<[u64]>,
    pub(super) all: u64,
    /// The records that are others now, by their places in the file.
    records: Vec<(u64, [u8; RECORD])>,
    /// By their places, one right behind the other.
    pictures: Vec<Picture>,
}

impl Laid {
    /// All of `out` as the game is to see the pool, from byte `at` on. `own` reads the pool's own file.
    pub(super) fn read(&self, at: u64, out: &mut [u8], own: impl FnOnce(u64, &mut [u8]) -> io::Result<()>) -> io::Result<()> {
        let split = self.bytes.saturating_sub(at).min(out.len() as u64) as usize;
        let (there, behind) = out.split_at_mut(split);
        if !there.is_empty() {
            own(at, there)?;
            self.change(at, there);
        }
        self.pictures(at + split as u64, behind)
    }

    /// The changed records over what was read from `at` on. (Nearly always there are none: it is a picture that was read.)
    pub(super) fn change(&self, at: u64, out: &mut [u8]) {
        let end = at + out.len() as u64;
        let before = self.records.partition_point(|&(place, _)| at >= place + RECORD as u64);
        for &(place, record) in self.records[before..].iter().take_while(|&&(place, _)| place < end) {
            let (from, to) = (place.max(at), (place + RECORD as u64).min(end));
            out[(from - at) as usize..(to - at) as usize].copy_from_slice(&record[(from - place) as usize..(to - place) as usize]);
        }
    }

    /// What lies behind the end of the pool's own file.
    fn pictures(&self, mut at: u64, mut out: &mut [u8]) -> io::Result<()> {
        while !out.is_empty() {
            let i = self.pictures.partition_point(|picture| picture.at + picture.bytes <= at);
            let Some(picture) = self.pictures.get(i).filter(|picture| picture.at <= at) else { return Err(io::ErrorKind::UnexpectedEof.into()) };
            let within = at - picture.at;
            let bytes = (picture.bytes - within).min(out.len() as u64) as usize;
            let (now, later) = std::mem::take(&mut out).split_at_mut(bytes);
            picture.file.read(HEAD as u64 + within, now)?;
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::info!("mods: the game has read the first bytes of a mod's texture ({})", picture.name);
            }
            at += bytes as u64;
            out = later;
        }
        Ok(())
    }
}

// ---- At the start ------------------------------------------------------------------------------------------------------------------------

/// What came of the texture files of mods.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    /// So many textures of the game's are a mod's now.
    pub(crate) replaced: usize,
    /// So many files do not fit.
    pub(crate) not: usize,
}

static LAID: OnceLock<HashMap<String, Laid>> = OnceLock::new();
static FOUND: OnceLock<Found> = OnceLock::new();
/// The files whose pictures are in the game.
static USED: OnceLock<HashSet<PathBuf>> = OnceLock::new();

/// What was found at this start. Nothing: there is no such file, or nobody was to look for one.
pub(crate) fn found() -> Option<Found> {
    FOUND.get().copied()
}

/// Whether Native brings textures of mods itself at this start, so that no mod has to.
pub(crate) fn come() -> bool {
    found().is_some_and(|found| found.replaced != 0)
}

/// Whether the picture of this file is in the game.
pub(crate) fn is_used(path: &Path) -> bool {
    USED.get().is_some_and(|used| used.contains(path))
}

/// What mods have laid over this file, which the game is about to have for good.
pub(super) fn over(file: &File) -> Option<&'static Laid> {
    let pools = LAID.get()?;
    // (If none of them is ever found, this says how the game spells them.)
    static SAID: AtomicBool = AtomicBool::new(false);
    if file.name.ends_with(".ttpf") && !SAID.swap(true, Relaxed) {
        tracing::info!("mods: the first pool of textures the game opens is {}", file.name);
    }
    let laid = pools.get(&opened_as(&file.name)?)?;
    if (laid.bytes, laid.time) != (file.bytes, file.time) {
        tracing::warn!("mods: {} is another file than it was at the start, and stays without the textures of mods", file.name);
        return None;
    }
    tracing::info!("mods: {} has {} textures of mods", file.name, laid.records.len());
    Some(laid)
}

/// How many are left out for which reason, the most frequent first. (Numbers and paths in a reason are one file's own, and stand as `...`.)
fn reasons(left: &[Left]) -> String {
    let own = |word: &str| word.contains('\\') || word.len() > 1 && word.contains(|c: char| c.is_ascii_digit());
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for (_, why) in left {
        let kind: Vec<&str> = why.split_whitespace().map(|word| if own(word) { "..." } else { word }).collect();
        *kinds.entry(kind.join(" ")).or_default() += 1;
    }
    let mut kinds: Vec<(String, usize)> = kinds.into_iter().collect();
    kinds.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
    kinds.iter().map(|(kind, n)| format!("{n} x {kind}")).collect::<Vec<_>>().join("; ")
}

/// Whether the variable's word is no.
fn is_off(word: &str) -> bool {
    ["0", "off", "false", "no"].contains(&word.trim().to_ascii_lowercase().as_str())
}

/// Whether Native brings the textures of mods at all, by the variable. (A pack's are laid where somebody looks for them.)
pub(crate) fn is_wanted() -> bool {
    !is_off(&std::env::var(SWITCH).unwrap_or_default())
}

/// Looks for textures in these folders of mods and below them, and has those that fit stand in place of the game's from now on. The game opens a pool once and
/// keeps what it saw, so this comes before its first instruction. How many textures are replaced. `packages`: the folders with the textures of VISE's packages,
/// and `theirs`: VISE's own plugin brings those, if it finds a way in.
pub(crate) fn begin(folders: &[PathBuf], packages: &[PathBuf], theirs: bool, game: &Path) -> usize {
    let word = std::env::var(SWITCH).unwrap_or_default();
    if folders.is_empty() {
        return 0;
    }
    if is_off(&word) {
        tracing::info!("mods: Native brings no textures of mods ({SWITCH}=0)");
        return 0;
    }
    let began = Instant::now();
    let Some(Plan { pools, left, doubles, files, packed }) = Plan::made(folders, packages, theirs, game, word.trim().eq_ignore_ascii_case("every")) else { return 0 };
    let pictures = || pools.values().flat_map(|laid| &laid.pictures);
    let replaced: usize = pools.values().map(|laid| laid.records.len()).sum();
    tracing::info!(
        "mods: textures: {replaced} replaced in {} of the game's pools, {} files do not fit; {files} files ({packed} in packages of VISE's, {doubles} for a texture that a later one is for, too), {} MiB, \
         read when they are wanted and not kept in memory ({} ms; {SWITCH}=0: none)",
        pools.len(),
        left.len(),
        pictures().map(|picture| picture.bytes).sum::<u64>() >> 20,
        began.elapsed().as_millis(),
    );
    for (name, why) in left.iter().take(NAMED) {
        tracing::warn!("mods: the texture {name} is left out: {why}");
    }
    if left.len() > NAMED {
        tracing::warn!("mods: and {} more textures are left out. All {} by their reasons: {}", left.len() - NAMED, left.len(), reasons(&left));
    }
    if replaced != 0 && theirs && left.iter().any(|(_, why)| why == ADDS) {
        tracing::warn!("mods: textures that are added come only by VISE's plugin, and that one finds no way in while Native replaces others ({SWITCH}=0 leaves all of them to it)");
    }
    let _ = USED.set(pictures().map(|picture| picture.path.clone()).collect());
    let _ = FOUND.set(Found { replaced, not: left.len() });
    let _ = LAID.set(pools);
    replaced
}

/// What some files make of the game's pools.
struct Plan {
    pools: HashMap<String, Laid>,
    left: Vec<Left>,
    /// So many are for a texture that another file is for as well.
    doubles: usize,
    /// So many files there were, and so many of them in packages of VISE's.
    files: usize,
    packed: usize,
}

impl Plan {
    /// What comes of the files in these folders and, where it is Native that has to bring them, in these packages ([`begin`]). Nothing: there is no file.
    ///
    /// Where VISE's plugin can come and no single file replaces anything, the packages are its own: it does all with them that Native does, and more.
    fn made(folders: &[PathBuf], packages: &[PathBuf], theirs: bool, game: &Path, every: bool) -> Option<Plan> {
        let files = files_in(folders);
        let plan = (!files.is_empty()).then(|| Plan::of(&files, 0, game, every));
        let replaces = plan.as_ref().is_some_and(|plan| !plan.pools.is_empty());
        if packages.is_empty() || (theirs && !replaces) {
            return plan;
        }
        let (all, packed) = with_packages(packages, &files);
        if packed == 0 { plan } else { Some(Plan::of(&all, packed, game, every)) }
    }

    /// The first `packed` of the files are of packages.
    fn of(files: &[PathBuf], packed: usize, game: &Path, every: bool) -> Plan {
        let mut wanted: BTreeMap<String, BTreeMap<u64, Texture>> = BTreeMap::new();
        let mut plan = Plan { pools: HashMap::new(), left: Vec::new(), doubles: 0, files: files.len(), packed };
        for (i, (name, texture)) in opened(files).into_iter().enumerate() {
            match texture {
                Ok(mut texture) => {
                    texture.packed = i < packed;
                    let before = wanted.entry(texture.says.pool.clone()).or_default().insert(texture.says.key, texture);
                    plan.doubles += usize::from(before.is_some());
                }
                Err(why) => plan.left.push((name, why)),
            }
        }
        let mut found = Vec::new();
        for (name, textures) in wanted {
            match File::open(&wide(&game.join(&name)), &name).map_err(|why| why.to_string()).and_then(|file| Pool::of(&file)) {
                Ok(pool) => found.push((name, pool, textures)),
                Err(why) => plan.left.extend(textures.into_values().map(|texture| (texture.name, format!("{name}: {why}")))),
            }
        }
        if xiaohu_native_core::switch::on(OTHER_POOLS) {
            let new = |pool: &Pool, kind: &Kind| is_plain(kind) && !pool.records.iter().any(|record| record[..8] == *kind);
            let missing: HashSet<Kind> =
                found.iter().flat_map(|(_, pool, textures)| textures.values().map(|texture| texture.says.kind).filter(move |kind| new(pool, kind))).collect();
            if !missing.is_empty() {
                // (Looked for in the pools that are open anyway: those the mods are for.)
                let there = kinds_elsewhere(&missing, found.iter().map(|(_, pool, _)| pool));
                found.iter_mut().for_each(|(_, pool, _)| pool.elsewhere.clone_from(&there));
            }
        }
        for (name, pool, textures) in found {
            let (laid, left) = pool.under(textures, every);
            plan.left.extend(left);
            plan.pools.extend(laid.map(|laid| (name, laid)));
        }
        plan
    }
}

#[cfg(test)]
#[path = "mod_textures_tests.rs"]
pub(super) mod tests;
