//! What the game's pools of textures have packed, laid on the drive unpacked ahead of time (docs/PC_SYSTEM.md, "Textures prepared in advance"). Only with
//! `XIAOHU_NATIVE_TEXTURES_AHEAD=1`; without it nothing here is asked, kept in memory or written.
//!
//! **A piece** is one block of a file as the engine reads it. It is known by an [`Id`]: a sum over the file's plain name, its size, when it was written, the
//! place in it, both lengths and the packing. A file that is another one after an update has other Ids, and what was laid in of the old one is never found.
//!
//! **On the drive** there are parts of a gigabyte. `part-000.bin` has the pieces one behind the other, each from a multiple of 64 bytes on. `part-000.idx` has an
//! entry for each, in the order of the Ids, and a sum over all of them. It is written whole under another name and put in place when its data is there: a part
//! is as its index says, and what lies behind that is nothing. Both begin with a number for how things are unpacked ([`made_by`]); with another one they are void.
//!
//! **Who writes:** one at a time ([`Writer`]): the command that prepares, or the game while it is played ([`Prepared::keep`], off by itself).
//!
//! **Who reads** ([`Prepared`]): the threads of [`super::reads`]. The index is looked through beside the start. A thread of the engine's that asks never waits for
//! the thread that writes here: if that one has something in hand just then, the piece counts as not there. What is not what was laid in is read from the game's
//! own file, as if there were nothing here; and if the drive is slower with this than unpacking is, nobody asks any more.
#![allow(dead_code, reason = "some of it is for the command that prepares")]

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fs::OpenOptions;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, RwLock};
use std::time::{Duration, Instant};

use zlib_rs::crc32::crc32;

use super::files::File;
use super::packed;
use super::reads::{Packing, Read, Source};
use super::store::{self, write_at};
use super::{Patience, free_on_disk};

const LETTERS: &[u8; 16] = b"xiaohu prepared\0";
/// How the files are laid out, and a number that goes up when what unpacks streams gives other bytes than before.
const LAYOUT: [u32; 2] = [1, 1];
/// How the pieces of a store lie there. Each kind has a folder and a number of its own; the rest is the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    /// As they are once unpacked.
    Raw,
    /// Packed once more ([`packed`]).
    Packed,
}

impl Form {
    /// Where such a store lies in the folder of what is prepared.
    pub(super) fn folder(self, ahead: &Path) -> PathBuf {
        match self {
            Form::Raw => ahead.to_owned(),
            Form::Packed => ahead.join(packed::FOLDER),
        }
    }

    pub(super) fn other(self) -> Form {
        match self {
            Form::Raw => Form::Packed,
            Form::Packed => Form::Raw,
        }
    }
}

/// A piece begins at a multiple of so many bytes of its part. (The first unit of a part says what it is.)
const UNIT: u64 = 64;
/// Bytes of a part at the most, and how many parts there may be. The number of the part and the unit in it are one word: so many bits are for the unit.
const PART: u64 = 1 << 30;
const PARTS: u32 = 256;
const UNITS: u32 = 24;
/// Maximum total size of the prepared store when bounded by the player's choice (250 GiB).
const STORE_CAP: u64 = 250 << 30;
/// Subfolder inside `<cache>\textures-ahead` for runtime-learned world parts (`Fill::Learn`), kept separate from offline textures.
pub(super) const WORLD_LEARN: &str = "world";
/// Soft headroom kept free beyond `STAYS` (20 GiB) when sizing `Fill::Learn` on small drives.
const LEARN_HEADROOM: u64 = if cfg!(test) { 0 } else { 25 << 30 };
const LEARN_MIN_FREE: u64 = if cfg!(test) { 0 } else { 30 << 30 };
/// Max distinct piece Ids remembered for 2nd-asking admission in `Fill::Learn` (~6 MiB).
const LEARN_SEEN_CAP: usize = 400_000;
/// Coalesced write buffer for runtime filling (`flush == false`): 256 KiB sequential writes instead of 64 KiB bursts.
const RUNTIME_WRITE_BUF: usize = 256 << 10;
/// Runtime fill write pacing: ~32 MiB/s ceiling so SSD write amplification does not disturb active play.
const PACE_BURST: u64 = 4 << 20;
const PACE_MIB_PER_SEC: u64 = 32;
/// Seal learned data at least every 15 s or 64 MiB so short sessions and crashes lose little.
const SEAL_BYTES: u64 = 64 << 20;

/// How much the game itself may lay into the prepared store while playing (`XIAOHU_NATIVE_TEXTURES_AHEAD_FILL`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// Nothing is laid in while playing (unset or `0`).
    Off,
    /// Up to so many runtime-filled bytes on top of what was prepared offline (`<GB>`).
    Extra(u64),
    /// Up to so many bytes in the whole store (`upto:<GB>`), never exceeding what the player chose.
    Total(u64),
    /// Up to the size written in `plan.txt` (`plan`: `choice` + optional `world`, or for `everything` what was planned).
    Plan,
    /// Learns repeated `.rpf` archive pieces while playing into `<store>\world\` (`learn:<GB>`, 2nd-asking gate, ring rotation on start).
    Learn(u64),
}

impl Fill {
    pub(crate) fn parse(said: Option<&str>) -> Fill {
        let Some(text) = said.map(str::trim).filter(|text| !text.is_empty()) else {
            return Fill::Off;
        };
        let lower = text.to_ascii_lowercase();
        if lower == "plan" {
            return Fill::Plan;
        }
        if let Some(rest) = lower.strip_prefix("upto:") {
            return rest
                .trim()
                .parse::<u64>()
                .ok()
                .filter(|&gb| gb > 0)
                .map_or(Fill::Off, |gb| Fill::Total(gb.min(250) << 30));
        }
        if let Some(rest) = lower.strip_prefix("learn:") {
            return rest
                .trim()
                .parse::<u64>()
                .ok()
                .filter(|&gb| gb > 0)
                .map_or(Fill::Off, |gb| Fill::Learn(gb.min(250) << 30));
        }
        lower
            .parse::<u64>()
            .ok()
            .filter(|&gb| gb > 0)
            .map_or(Fill::Off, |gb| Fill::Extra(gb.min(256) << 30))
    }
}

/// Total byte limit the player chose in `plan.txt` (`choice` + optional `world`, capped at [`STORE_CAP`]; `0` if none).
fn plan_limit(folder: &Path) -> u64 {
    let Ok(text) = std::fs::read_to_string(folder.join("plan.txt")) else { return 0 };
    let field = |name: &str| text.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(' ')).map(str::trim);
    let Some(choice) = field("choice") else { return 0 };
    if choice == "everything" {
        // (So much as the player was told it takes, and not the drive up to what fits into the parts.)
        return field("planned").and_then(|bytes| bytes.parse::<u64>().ok()).unwrap_or(0).min(STORE_CAP);
    }
    let Ok(base) = choice.parse::<u64>() else { return 0 };
    let world = field("world").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    base.saturating_add(world).min(STORE_CAP)
}

/// Effective cap for `Fill::Learn` respecting drive headroom (`min(chosen, free + existing - 25 GiB)`; `0` if total headroom `< 30 GiB`).
fn learn_cap(chosen: u64, existing: u64, free: u64) -> u64 {
    let headroom = free.saturating_add(existing);
    if headroom < LEARN_MIN_FREE {
        return 0;
    }
    chosen.min(headroom.saturating_sub(LEARN_HEADROOM)).min(STORE_CAP)
}

/// Rotates out the oldest sealed part(s) of a learned `world\` store before `Reader::open`, so 10-hour play and game updates never freeze it full.
fn trim_ring(dir: &Path, cap: u64) -> io::Result<usize> {
    if cap == 0 || !dir.is_dir() {
        return Ok(0);
    }
    let _alone = alone(dir)?;
    let mut parts: Vec<(u32, u64, std::time::SystemTime)> = Vec::new();
    let mut total = 0u64;
    for part in numbers(dir)? {
        let idx = name_of(dir, part, "idx");
        let Ok(file) = patiently(|| std::fs::File::open(&idx)) else { continue };
        let mut head = [0u8; HEAD];
        if !matches!(file.seek_read(&mut head, 0), Ok(HEAD)) {
            continue;
        }
        if let Ok(says) = says(&head, Form::Raw) {
            let bytes = u64::from(says.units) * UNIT;
            let modified = file.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            parts.push((part, bytes, modified));
            total += bytes;
        }
    }
    let high = cap.saturating_mul(9) / 10;
    if total <= cap && (total < high || parts.len() < 2) {
        return Ok(0);
    }
    let target = cap.saturating_mul(85) / 100;
    parts.sort_by(|a, b| a.2.cmp(&b.2).then(a.0.cmp(&b.0)));
    let mut removed = 0usize;
    for (part, bytes, _) in parts {
        if total <= target {
            break;
        }
        remove_part(dir, part)?;
        total = total.saturating_sub(bytes);
        removed += 1;
    }
    if removed > 0 {
        let _ = write_filled(dir, total);
    }
    Ok(removed)
}
/// How an index begins: the letters, the number, how many entries, how many units of the data they are about, and a sum.
const HEAD: usize = 64;
const ENTRY: usize = 24;
/// What is smaller is unpacked as soon as it is found here: the game does not lay it in by itself.
const LEAST: usize = 16 << 10;
/// So many bytes may wait to be laid in. What is more is not kept this time.
const WAITING: usize = 64 << 20;

/// So much of the drive stays free, whoever writes: Windows' page file and the driver's own store live on it as a rule. (Where tests run there may be less.)
const STAYS: u64 = if cfg!(test) { 0 } else { 20 << 30 };

const SHARE_NOTHING: u32 = 0;
/// Windows' "somebody has it for himself".
const HELD: i32 = 32;

/// What a piece is known by. (Packed, so that an [`Entry`] has no holes in memory either: they are 24 MB for three million.)
#[repr(C, packed(4))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct Id(u64, u32);

impl Id {
    pub(super) fn to_bytes(self) -> [u8; 12] {
        let mut out = [0; 12];
        let (first, second) = (self.0, self.1);
        out[..8].copy_from_slice(&first.to_le_bytes());
        out[8..].copy_from_slice(&second.to_le_bytes());
        out
    }

    pub(super) fn from_bytes(bytes: [u8; 12]) -> Id {
        Id(u64::from_le_bytes(std::array::from_fn(|i| bytes[i])), u32::from_le_bytes(std::array::from_fn(|i| bytes[8 + i])))
    }
}

/// A file's name as everybody writes it: what stands behind the drive, in small letters, with one `\` between two steps and none that lead nowhere.
pub(super) fn plain(name: &str) -> String {
    let name = name.split_once(':').map_or(name, |(_, name)| name).to_lowercase();
    let mut steps = Vec::new();
    for step in name.split(['\\', '/']) {
        match step {
            "" | "." => {}
            ".." => _ = steps.pop(),
            step => steps.push(step),
        }
    }
    steps.join("\\")
}

/// What a file adds to the Ids of its pieces ([`File::sum`]).
fn sum_of(name: &str, bytes: u64, time: u64) -> [u8; 16] {
    let mut sum = blake3::Hasher::new();
    sum.update(&bytes.to_le_bytes()).update(&time.to_le_bytes()).update(plain(name).as_bytes());
    let sum = sum.finalize();
    std::array::from_fn(|i| sum.as_bytes()[i])
}

/// The Id of these bytes of a file. Nothing: they are not packed.
pub(super) fn id(file: &File, at: u64, stored: u32, bytes: u32, packing: Packing) -> Option<Id> {
    let packing: u32 = match packing {
        Packing::None => return None,
        Packing::Stream => 0,
        Packing::Blocks(format) => 0x100 | u32::from(format),
    };
    let mut all = [0; 36];
    all[..16].copy_from_slice(file.sum.get_or_init(|| sum_of(&file.name, file.bytes, file.time)));
    all[16..24].copy_from_slice(&at.to_le_bytes());
    for (to, word) in all[24..].chunks_exact_mut(4).zip([stored, bytes, packing]) {
        to.copy_from_slice(&word.to_le_bytes());
    }
    let sum = blake3::hash(&all);
    let sum = sum.as_bytes();
    Some(Id(u64::from_le_bytes(std::array::from_fn(|i| sum[i])), u32::from_le_bytes(std::array::from_fn(|i| sum[8 + i]))))
}

/// What a piece of so many unpacked bytes takes on the drive.
pub(super) fn takes(bytes: u32) -> u64 {
    u64::from(bytes).next_multiple_of(UNIT)
}

/// The number of all that decides which bytes come of unpacking, and how they are laid in here.
pub(super) fn made_by() -> [u8; 32] {
    static NUMBER: OnceLock<[u8; 32]> = OnceLock::new();
    *NUMBER.get_or_init(|| {
        let mut sum = blake3::Hasher::new();
        for number in LAYOUT {
            sum.update(&number.to_le_bytes());
        }
        sum.update(&store::start());
        *sum.finalize().as_bytes()
    })
}

/// The same of a store whose pieces lie there packed: never the number of the other kind.
fn packed_by() -> [u8; 32] {
    static NUMBER: OnceLock<[u8; 32]> = OnceLock::new();
    *NUMBER.get_or_init(|| *blake3::Hasher::new().update(b"packed").update(&packed::LAYOUT.to_le_bytes()).update(&made_by()).finalize().as_bytes())
}

/// How every file here begins.
fn start() -> [u8; 48] {
    start_of(Form::Raw)
}

fn start_of(form: Form) -> [u8; 48] {
    let mut start = [0; 48];
    start[..16].copy_from_slice(LETTERS);
    start[16..].copy_from_slice(&match form {
        Form::Raw => made_by(),
        Form::Packed => packed_by(),
    });
    start
}

/// Where a piece lies, how long it is, and the sum over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    id: Id,
    sum: u32,
    place: u32,
    bytes: u32,
}

const _: () = assert!(size_of::<Entry>() == ENTRY);

impl Entry {
    fn part(&self) -> u32 {
        self.place >> UNITS
    }

    fn at(&self) -> u64 {
        u64::from(self.place & ((1 << UNITS) - 1)) * UNIT
    }

    fn write(&self) -> [u8; ENTRY] {
        let mut out = [0; ENTRY];
        out[..8].copy_from_slice(&self.id.0.to_le_bytes());
        for (to, word) in out[8..].chunks_exact_mut(4).zip([self.id.1, self.sum, self.place, self.bytes]) {
            to.copy_from_slice(&word.to_le_bytes());
        }
        out
    }

    fn read(from: &[u8]) -> Entry {
        let word = |i: usize| u32::from_le_bytes(std::array::from_fn(|n| from[8 + 4 * i + n]));
        Entry { id: Id(u64::from_le_bytes(std::array::from_fn(|n| from[n])), word(0)), sum: word(1), place: word(2), bytes: word(3) }
    }
}

/// Entries by their Ids. The first bits of one say where to look, for they are as good as thrown: eight to sixteen entries lie there.
struct Index {
    all: Vec<Entry>,
    first: Vec<u32>,
    shift: u32,
}

impl Index {
    fn new(mut all: Vec<Entry>) -> Index {
        // (It grew by doubling, and stays for as long as the game runs.)
        all.shrink_to_fit();
        all.sort_unstable_by_key(|entry| entry.id);
        let bits = (all.len() / 8).max(2).ilog2();
        let shift = u64::BITS - bits;
        let mut first = vec![0u32; (1 << bits) + 1];
        for entry in &all {
            first[(entry.id.0 >> shift) as usize + 1] += 1;
        }
        for i in 1..first.len() {
            first[i] += first[i - 1];
        }
        Index { all, first, shift }
    }

    fn find(&self, id: Id) -> Option<&Entry> {
        let i = (id.0 >> self.shift) as usize;
        self.all[self.first[i] as usize..self.first[i + 1] as usize].iter().find(|entry| entry.id == id)
    }
}

// ---- The files.

fn name_of(folder: &Path, part: u32, end: &str) -> PathBuf {
    folder.join(format!("part-{part:03}.{end}"))
}

/// The numbers of the parts of which there is any file, the first one in front.
fn numbers(folder: &Path) -> io::Result<Vec<u32>> {
    let mut all = BTreeSet::new();
    for file in std::fs::read_dir(folder)? {
        let name = file?.file_name();
        let number = name.to_str().and_then(|name| name.strip_prefix("part-")?.split_once('.')?.0.parse::<u32>().ok());
        all.extend(number.filter(|&part| part < PARTS));
    }
    Ok(all.into_iter().collect())
}

/// Tried for two seconds: a virus scanner looks into every file that is a moment old, and the launcher asks how far it is.
fn patiently<T>(does: impl Fn() -> io::Result<T>) -> io::Result<T> {
    Patience::of(Duration::from_secs(2)).with(does)
}

/// `None` for what is not there.
fn if_there<T>(does: impl Fn() -> io::Result<T>) -> io::Result<Option<T>> {
    match patiently(does) {
        Ok(there) => Ok(Some(there)),
        Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(why) => Err(why),
    }
}

fn remove(file: &Path) -> io::Result<()> {
    if_there(|| std::fs::remove_file(file)).map(drop)
}

/// All of a part goes, its index first: what no index names is not there.
fn remove_part(folder: &Path, part: u32) -> io::Result<()> {
    ["idx", "new", "bin"].iter().try_for_each(|end| remove(&name_of(folder, part, end)))
}

/// Writes a file whole: under another name first, and then in its place. `flush`: when all of it is on the drive itself.
fn write_whole(new: &Path, file: &Path, bytes: &[u8], flush: bool) -> io::Result<()> {
    let wrote = (|| {
        let to = patiently(|| std::fs::File::create(new))?;
        write_at(&to, bytes, 0)?;
        if flush {
            to.sync_all()?;
        }
        drop(to);
        patiently(|| std::fs::rename(new, file))
    })();
    if wrote.is_err() {
        let _ = remove(new);
    }
    wrote
}

/// What the beginning of an index says: how many entries, and how many units of data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Says {
    entries: u32,
    units: u32,
}

/// `Err(true)`: this is an index, of another way to unpack. `Err(false)`: it is none.
fn says(head: &[u8], form: Form) -> Result<Says, bool> {
    if head.len() < HEAD || head[..16] != LETTERS[..] {
        return Err(false);
    }
    if head[..48] != start_of(form) {
        return Err(true);
    }
    let word = |at: usize| u32::from_le_bytes(std::array::from_fn(|n| head[at + n]));
    Ok(Says { entries: word(48), units: word(52) })
}

fn sum(says: Says, entries: &[u8]) -> [u8; 8] {
    let mut sum = blake3::Hasher::new();
    sum.update(&says.entries.to_le_bytes()).update(&says.units.to_le_bytes()).update(entries);
    let sum = sum.finalize();
    std::array::from_fn(|i| sum.as_bytes()[i])
}

fn index_of(entries: &[Entry], units: u32) -> Vec<u8> {
    index_as(Form::Raw, entries, units)
}

fn index_as(form: Form, entries: &[Entry], units: u32) -> Vec<u8> {
    let mut sorted: Vec<&Entry> = entries.iter().collect();
    sorted.sort_unstable_by_key(|entry| entry.id);
    let says = Says { entries: entries.len() as u32, units };
    let mut out = vec![0; HEAD];
    out.reserve(entries.len() * ENTRY);
    sorted.iter().for_each(|entry| out.extend_from_slice(&entry.write()));
    out[..48].copy_from_slice(&start_of(form));
    out[48..52].copy_from_slice(&says.entries.to_le_bytes());
    out[52..56].copy_from_slice(&says.units.to_le_bytes());
    let sum = sum(says, &out[HEAD..]);
    out[56..HEAD].copy_from_slice(&sum);
    out
}

/// A part's entries and how many units of its data they are about. Nothing: there is no such part, or it is not whole. (An error: that is not known just now.)
fn sealed(folder: &Path, part: u32, form: Form) -> io::Result<Option<(Vec<Entry>, u32)>> {
    let Some(all) = if_there(|| std::fs::read(name_of(folder, part, "idx")))? else { return Ok(None) };
    let Some(data) = if_there(|| std::fs::metadata(name_of(folder, part, "bin")))? else { return Ok(None) };
    let Ok(says) = says(&all, form) else { return Ok(None) };
    let entries = &all[HEAD..];
    let whole = entries.len() as u64 == u64::from(says.entries) * ENTRY as u64
        && all[56..HEAD] == sum(says, entries)
        && says.units <= 1 << UNITS
        && u64::from(says.units) * UNIT <= data.len();
    if !whole {
        return Ok(None);
    }
    let entries: Vec<Entry> = entries.chunks_exact(ENTRY).map(Entry::read).collect();
    let within = |entry: &Entry| entry.part() == part && entry.at() >= UNIT && entry.at() + u64::from(entry.bytes) <= u64::from(says.units) * UNIT;
    Ok(entries.iter().all(within).then_some((entries, says.units)))
}

/// What is there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct There {
    pub(super) pieces: u64,
    pub(super) bytes: u64,
    /// Some of it is of another way to unpack, and is not used.
    pub(super) old: bool,
}

/// What is there, by how the indexes begin.
pub(super) fn state(folder: &Path) -> There {
    state_of(folder, Form::Raw)
}

/// `folder`: that of the store itself ([`Form::folder`]).
pub(super) fn state_of(folder: &Path, form: Form) -> There {
    let mut there = There::default();
    for part in numbers(folder).unwrap_or_default() {
        let mut head = [0; HEAD];
        let Ok(index) = patiently(|| std::fs::File::open(name_of(folder, part, "idx"))) else { continue };
        if !matches!(index.seek_read(&mut head, 0), Ok(HEAD)) {
            continue;
        }
        match says(&head, form) {
            Ok(says) => {
                there.pieces += u64::from(says.entries);
                there.bytes += u64::from(says.units) * UNIT;
            }
            Err(old) => there.old |= old,
        }
    }
    there
}

/// Whoever has this open is the only one who writes.
fn alone(folder: &Path) -> io::Result<std::fs::File> {
    let file = OpenOptions::new().write(true).create(true).truncate(false).share_mode(SHARE_NOTHING).open(folder.join("writing"));
    file.map_err(|why| if why.raw_os_error() == Some(HELD) { io::Error::new(io::ErrorKind::WouldBlock, "somebody else is writing prepared textures") } else { why })
}

/// What lies there packed goes, with its folder.
pub(super) fn delete_packed(folder: &Path) -> io::Result<()> {
    let own = Form::Packed.folder(folder);
    if own.is_dir() {
        delete(&own)?;
        // (Somebody may have put something of his own there.)
        let _ = std::fs::remove_dir(&own);
    }
    Ok(())
}

/// All that was prepared goes, and what the command keeps of its plan. (Not what the game was asked for: [`forget`].)
pub(super) fn delete(folder: &Path) -> io::Result<()> {
    if !folder.exists() {
        return Ok(());
    }
    let alone = alone(folder)?;
    // (What the game learned as well: whoever deletes wants all of the room back. That goes first. While somebody plays the game holds it, and then nothing goes; nor does it while
    // others write here.)
    let learned = folder.join(WORLD_LEARN);
    if learned.is_dir() {
        delete(&learned)?;
        let _ = std::fs::remove_dir(&learned);
    }
    delete_packed(folder)?;
    for part in numbers(folder)? {
        remove_part(folder, part)?;
    }
    for file in std::fs::read_dir(folder)? {
        let file = file?;
        if file.file_name().to_str().is_some_and(|name| name.starts_with("plan.") || name.starts_with("filled.")) {
            remove(&file.path())?;
        }
    }
    drop(alone);
    remove(&folder.join("writing"))
}

// ---- Laying in.

/// Offline writes (`Writer::open`) are gathered into chunks of so many bytes before calling the OS: fewer syscalls and fewer file-size extensions without changing the format.
const WRITE_BUF: usize = 1 << 20;

/// The part that is written just now.
struct Now {
    part: u32,
    data: std::fs::File,
    /// The next piece goes to this unit.
    end: u32,
    entries: Vec<Entry>,
    /// Buffered bytes not yet written to `data`, starting at `buf_at` (used only when `Writer::flush` is true).
    buf: Vec<u8>,
    buf_at: u64,
}

impl Now {
    fn bytes(&self) -> u64 {
        u64::from(self.end) * UNIT
    }

    fn flush_buf(&mut self) -> io::Result<()> {
        if !self.buf.is_empty() {
            write_at(&self.data, &self.buf, self.buf_at)?;
            self.buf_at += self.buf.len() as u64;
            self.buf.clear();
        }
        Ok(())
    }
}

/// Lays pieces in. What was laid in counts from the next [`Self::seal`] on.
pub(super) struct Writer {
    folder: PathBuf,
    form: Form,
    _alone: std::fs::File,
    /// Bytes of a part at the most. ([`PART`]; tests have less.)
    most: u64,
    base: Index,
    new: HashSet<Id>,
    /// Bytes of the parts that are not written any more, and the number of the next one.
    before: u64,
    next: u32,
    now: Option<Now>,
    /// Something was laid in since the last seal.
    loose: bool,
    /// Bytes written since somebody looked how much room there is.
    unseen: u64,
    /// It is waited for until things are on the drive itself. (Not in the game: a sum that is not right does no harm there, and a drive that has to finish
    /// everything at once answers nobody else meanwhile.)
    flush: bool,
}

impl Writer {
    /// Goes on behind what is sealed. What is not whole, or of another way to unpack, goes. ([`io::ErrorKind::WouldBlock`]: somebody else writes.)
    pub(super) fn open(folder: &Path) -> io::Result<Writer> {
        Self::open_as(folder, Form::Raw)
    }

    /// `folder`: that of the store itself ([`Form::folder`]).
    pub(super) fn open_as(folder: &Path, form: Form) -> io::Result<Writer> {
        Self::open_all(folder, form, PART, true)
    }

    fn open_with(folder: &Path, most: u64, flush: bool) -> io::Result<Writer> {
        Self::open_all(folder, Form::Raw, most, flush)
    }

    fn open_all(folder: &Path, form: Form, most: u64, flush: bool) -> io::Result<Writer> {
        std::fs::create_dir_all(folder)?;
        let mut writer = Writer {
            folder: folder.to_owned(),
            form,
            _alone: alone(folder)?,
            most,
            base: Index::new(Vec::new()),
            new: HashSet::new(),
            before: 0,
            next: 0,
            now: None,
            loose: false,
            unseen: u64::MAX,
            flush,
        };
        writer.look()?;
        Ok(writer)
    }

    /// Takes everything up from what is sealed.
    fn look(&mut self) -> io::Result<()> {
        (self.now, self.before, self.next, self.loose) = (None, 0, 0, false);
        self.new.clear();
        let (mut all, mut last) = (Vec::new(), None);
        for part in numbers(&self.folder)? {
            let Some((entries, units)) = sealed(&self.folder, part, self.form)? else {
                remove_part(&self.folder, part)?;
                continue;
            };
            all.extend_from_slice(&entries);
            self.before += u64::from(units) * UNIT;
            self.next = part + 1;
            last = Some((part, entries, units));
        }
        self.base = Index::new(all);
        // (The last one goes on, if it has room. What no index names is cut off.)
        if let Some((part, entries, end)) = last
            && u64::from(end) * UNIT < self.most
        {
            let data = patiently(|| OpenOptions::new().read(true).write(true).open(name_of(&self.folder, part, "bin")))?;
            data.set_len(u64::from(end) * UNIT)?;
            self.before -= u64::from(end) * UNIT;
            self.now = Some(Now { part, data, end, entries, buf: Vec::new(), buf_at: u64::from(end) * UNIT });
        }
        Ok(())
    }

    pub(super) fn has(&self, id: Id) -> bool {
        self.base.find(id).is_some() || self.new.contains(&id)
    }

    /// How many bytes a piece has here as it lies there. Nothing: it is not there, or was laid in since [`Self::open`] or [`Self::settle`].
    pub(super) fn stored(&self, id: Id) -> Option<u32> {
        self.base.find(id).map(|entry| entry.bytes)
    }

    /// Seals, and takes all of it up anew: whatever was laid in is known by its size then.
    pub(super) fn settle(&mut self) -> io::Result<()> {
        self.seal()?;
        self.look()
    }

    /// `false`: it was there already (or has no bytes, or too many for a part).
    pub(super) fn lay(&mut self, id: Id, bytes: &[u8]) -> io::Result<bool> {
        Ok(self.lay_in(id, bytes)?.is_some())
    }

    /// As [`Self::lay`], with `sum = crc32(0, bytes)` already computed on the worker thread while `bytes` was hot in cache. (Of a packed piece: the sum over what comes of it, and that
    /// is the only way to lay one in.)
    pub(super) fn lay_sum(&mut self, id: Id, bytes: &[u8], sum: u32) -> io::Result<bool> {
        Ok(self.lay_inner(id, bytes, Some(sum))?.is_some())
    }

    fn lay_in(&mut self, id: Id, bytes: &[u8]) -> io::Result<Option<Entry>> {
        self.lay_inner(id, bytes, None)
    }

    fn lay_inner(&mut self, id: Id, bytes: &[u8], sum: Option<u32>) -> io::Result<Option<Entry>> {
        /// So often somebody looks how much room the drive has left.
        const LOOKS: u64 = 64 << 20;
        let Some(room) = u32::try_from(bytes.len()).ok().map(takes).filter(|&room| room > 0 && room <= self.most - UNIT) else { return Ok(None) };
        if self.has(id) {
            return Ok(None);
        }
        if self.unseen >= LOOKS {
            if free_on_disk(&self.folder) < STAYS + LOOKS {
                return Err(io::Error::new(io::ErrorKind::StorageFull, "only 20 GB of the drive would be left free"));
            }
            self.unseen = 0;
        }
        if self.now.as_ref().is_some_and(|now| now.bytes() + room > self.most) {
            self.seal()?;
            self.before += self.now.take().map_or(0, |now| now.bytes());
        }
        if self.now.is_none() {
            self.now = Some(self.another()?);
        }
        let Some(now) = &mut self.now else { return Ok(None) };
        let at = now.bytes();
        let buf_limit = if self.flush { WRITE_BUF } else { RUNTIME_WRITE_BUF };
        if room as usize >= buf_limit {
            now.flush_buf()?;
            write_at(&now.data, bytes, at)?;
            now.buf_at = at + room;
        } else {
            if now.buf.len() + room as usize > buf_limit {
                now.flush_buf()?;
            }
            now.buf.extend_from_slice(bytes);
            now.buf.resize(now.buf.len() + (room as usize - bytes.len()), 0);
        }
        let sum = match sum {
            Some(sum) => {
                debug_assert!(self.form == Form::Packed || sum == crc32(0, bytes));
                sum
            }
            None => crc32(0, bytes),
        };
        let entry = Entry { id, sum, place: (now.part << UNITS) | now.end, bytes: bytes.len() as u32 };
        now.entries.push(entry);
        now.end += (room / UNIT) as u32;
        self.new.insert(id);
        self.unseen += room;
        self.loose = true;
        Ok(Some(entry))
    }

    /// Begins the next part (reusing the lowest free slot when older parts were rotated out).
    fn another(&mut self) -> io::Result<Now> {
        let used: BTreeSet<u32> = numbers(&self.folder)?.into_iter().collect();
        let part = (0..PARTS)
            .map(|off| (self.next + off) % PARTS)
            .find(|part| !used.contains(part))
            .ok_or_else(|| io::Error::new(io::ErrorKind::StorageFull, "there are as many parts as there may be"))?;
        let data = patiently(|| OpenOptions::new().read(true).write(true).create(true).truncate(true).open(name_of(&self.folder, part, "bin")))?;
        write_at(&data, &start_of(self.form), 0)?;
        self.next = (part + 1) % PARTS;
        Ok(Now { part, data, end: 1, entries: Vec::new(), buf: Vec::new(), buf_at: UNIT })
    }

    /// Flushes coalesced runtime write buffer to disk without rewriting the index yet.
    fn flush_buf(&mut self) -> io::Result<()> {
        if let Some(now) = &mut self.now {
            now.flush_buf()?;
        }
        Ok(())
    }

    /// What was laid in counts from now on, however this program ends.
    pub(super) fn seal(&mut self) -> io::Result<()> {
        if !self.loose {
            return Ok(());
        }
        if let Some(now) = &mut self.now {
            now.flush_buf()?;
            // (The last piece may end within its last unit.)
            now.data.set_len(now.bytes())?;
            if self.flush {
                now.data.sync_data()?;
            }
            let [new, index] = ["new", "idx"].map(|end| name_of(&self.folder, now.part, end));
            write_whole(&new, &index, &index_as(self.form, &now.entries, now.end), self.flush)?;
        }
        self.loose = false;
        Ok(())
    }

    pub(super) fn bytes(&self) -> u64 {
        self.before + self.now.as_ref().map_or(0, Now::bytes)
    }

    pub(super) fn pieces(&self) -> u64 {
        (self.base.all.len() + self.new.len()) as u64
    }

    /// The last parts go until there are no more than so many bytes.
    pub(super) fn shrink(&mut self, most: u64) -> io::Result<()> {
        self.seal()?;
        let before = self.bytes();
        while self.bytes() > most {
            // (Its file is closed first.)
            self.now = None;
            // (All that is too much goes before anybody looks through the rest: with millions of pieces that takes half a second, and it was done once for each gigabyte.)
            let size = |part: u32| std::fs::metadata(name_of(&self.folder, part, "bin")).map_or(0, |data| data.len());
            let parts: Vec<(u32, u64)> = numbers(&self.folder)?.into_iter().map(|part| (part, size(part))).collect();
            let mut left: u64 = parts.iter().map(|(_, bytes)| bytes).sum();
            let mut went = false;
            for &(part, bytes) in parts.iter().rev() {
                if went && left <= most {
                    break;
                }
                remove_part(&self.folder, part)?;
                left -= bytes;
                went = true;
            }
            if !went {
                break;
            }
            self.look()?;
        }
        if self.bytes() < before
            && let Some(filled) = read_filled(&self.folder)
        {
            let left = filled.saturating_sub(before - self.bytes()).min(self.bytes());
            if left == 0 {
                remove(&self.folder.join("filled.bin"))?;
            } else {
                write_filled(&self.folder, left)?;
            }
        }
        Ok(())
    }

    /// All parts and plan files go directly, while this writer still holds the store.
    pub(super) fn clear(&mut self) -> io::Result<()> {
        (self.now, self.before, self.next, self.loose) = (None, 0, 0, false);
        self.base = Index::new(Vec::new());
        self.new.clear();
        for part in numbers(&self.folder)? {
            remove_part(&self.folder, part)?;
        }
        for file in std::fs::read_dir(&self.folder)? {
            let file = file?;
            if file.file_name().to_str().is_some_and(|name| name.starts_with("plan.") || name.starts_with("filled.")) {
                remove(&file.path())?;
            }
        }
        Ok(())
    }
}

// ---- Reading.

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// `XIAOHU_NATIVE_TEXTURES_AHEAD_PAST=1` (off until a run has shown it): what is prepared is read past Windows' memory for files. The pieces are two to three times as
/// large as in the game's files and hardly one is read twice in a drive, and where memory is short they push out what is needed again.
fn past_the_cache() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = xiaohu_native_core::switch::on("XIAOHU_NATIVE_TEXTURES_AHEAD_PAST");
        if on {
            tracing::info!("files: prepared textures are read past Windows' memory for files (XIAOHU_NATIVE_TEXTURES_AHEAD_PAST=1)");
        }
        on
    })
}

/// What is sealed at one moment.
pub(super) struct Reader {
    form: Form,
    index: Index,
    /// By their numbers.
    parts: Vec<Option<File>>,
}

impl Reader {
    pub(super) fn open(folder: &Path) -> io::Result<Reader> {
        Self::open_as(folder, Form::Raw)
    }

    /// `folder`: that of the store itself ([`Form::folder`]).
    pub(super) fn open_as(folder: &Path, form: Form) -> io::Result<Reader> {
        let (mut all, mut parts) = (Vec::new(), Vec::new());
        for part in numbers(folder)? {
            let one = sealed(folder, part, form).and_then(|one| match one {
                Some((entries, _)) => File::open(&wide(&name_of(folder, part, "bin")), "").map(|file| Some((entries, file))),
                None => Ok(None),
            });
            let (entries, file) = match one {
                Ok(Some(one)) => one,
                Ok(None) => continue,
                // (One that cannot be read just now is left out, and not all the others with it.)
                Err(why) => {
                    tracing::warn!("files: part {part} of the prepared textures in {} is not used: {why}", folder.display());
                    continue;
                }
            };
            parts.resize_with(part as usize + 1, || None);
            parts[part as usize] = Some(if past_the_cache() { file.past_the_cache() } else { file });
            all.extend(entries);
        }
        Ok(Reader { form, index: Index::new(all), parts })
    }

    pub(super) fn has(&self, id: Id) -> bool {
        self.index.find(id).is_some()
    }

    /// How many bytes a piece has here as it lies there.
    pub(super) fn stored(&self, id: Id) -> Option<u32> {
        self.index.find(id).map(|entry| entry.bytes)
    }

    fn find(&self, id: Id) -> Option<(&File, Entry)> {
        let entry = *self.index.find(id)?;
        Some((self.parts.get(entry.part() as usize)?.as_ref()?, entry))
    }

    /// Puts a piece into `out`, unpacked, and says how many bytes it has. Nothing: it is not there, or not what was laid in.
    pub(super) fn get(&self, id: Id, out: &mut [u8]) -> Option<usize> {
        let (file, entry) = self.find(id)?;
        if self.form == Form::Packed {
            let mut stored = vec![0; entry.bytes as usize];
            file.read_once(entry.at(), &mut stored).ok()?;
            return packed::unpack(&stored, out, entry.sum);
        }
        let out = out.get_mut(..entry.bytes as usize)?;
        (file.read_once(entry.at(), out).is_ok() && crc32(0, out) == entry.sum).then_some(out.len())
    }
}

/// A piece that is here, for the threads that read.
#[derive(Clone, Copy)]
pub(super) struct Kept {
    pub(super) file: &'static File,
    pub(super) at: u64,
    /// So many bytes come of it (at the most, where it lies there packed), and so many lie there.
    pub(super) bytes: u32,
    pub(super) stored: u32,
    pub(super) form: Form,
    id: Id,
    sum: u32,
    pool: bool,
}

impl Kept {
    fn of(file: &'static File, entry: Entry, pool: bool) -> Kept {
        Kept { file, at: entry.at(), bytes: entry.bytes, stored: entry.bytes, form: Form::Raw, id: entry.id, sum: entry.sum, pool }
    }

    /// One that lies there packed, for a read of so many bytes. Nothing: it is longer than one of so many can be, however badly it packs.
    fn of_packed(file: &'static File, entry: Entry, pool: bool, bytes: u32) -> Option<Kept> {
        let fits = entry.bytes as usize > packed::HEAD && u64::from(entry.bytes) <= u64::from(bytes) + packed::HEAD as u64;
        fits.then(|| Kept { bytes, form: Form::Packed, ..Kept::of(file, entry, pool) })
    }

    /// Unpacks one that lies there packed into the beginning of `out`: how many bytes came of it, if they are what was laid in.
    pub(super) fn unpack(&self, stored: &[u8], out: &mut [u8]) -> Option<usize> {
        packed::unpack(stored, out, self.sum)
    }

    /// Whether these bytes are what was laid in. (Of one that is not packed.)
    pub(super) fn is(&self, bytes: &[u8]) -> bool {
        crc32(0, bytes) == self.sum
    }
}

/// Pieces are held against others about as long: up to twice as long is one kind.
const KINDS: usize = 14;
/// How many of a kind, and in how many microseconds.
type Sums = [[u64; 2]; KINDS];
/// So many of a kind say what one costs.
const OF_A_KIND: u64 = 200;
/// So often it is asked how it goes: each time so many more had their bytes from here.
const EACH: u64 = 1024;

#[derive(Default)]
struct Took([[AtomicU64; 2]; KINDS]);

impl Took {
    /// The first kind is all below two KiB, the last all from eight MiB on.
    fn kind(bytes: usize) -> usize {
        (bytes.max(1).ilog2() as usize).clamp(10, 9 + KINDS) - 10
    }

    /// Says how many there are now.
    fn add(&self, bytes: usize, time: Duration) -> u64 {
        let [pieces, micros] = &self.0[Self::kind(bytes)];
        micros.fetch_add(time.as_micros() as u64, Relaxed);
        pieces.fetch_add(1, Relaxed);
        self.0.iter().map(|[pieces, _]| pieces.load(Relaxed)).sum()
    }

    fn all(&self) -> Sums {
        self.0.each_ref().map(|kind| kind.each_ref().map(|sum| sum.load(Relaxed)))
    }

    /// Whether there are too few about as long as this to say what one costs.
    fn few(&self, bytes: u32) -> bool {
        self.0[Self::kind(bytes as usize)][0].load(Relaxed) < OF_A_KIND
    }

    /// How many, and microseconds for one.
    fn each(&self) -> [u64; 2] {
        let [pieces, micros] = self.all().iter().fold([0, 0], |[n, us], kind| [n + kind[0], us + kind[1]]);
        [pieces, micros / pieces.max(1)]
    }
}

/// Whether pieces from here take clearly longer than others as long that are read and unpacked, as soon as there were enough of both. (Under half a millisecond for
/// one it is no matter: that is no slow drive.)
fn is_slower(here: &Sums, instead: &Sums) -> bool {
    const ENOUGH: u64 = 3000;
    const MATTERS: u64 = 500;
    // (Those under [`LEAST`] say nothing of the drive: each is a small part of a read for many. Counted in, a slow drive would look half as slow.)
    let both = here.iter().zip(instead).skip(Took::kind(LEAST)).filter(|(here, instead)| here[0] >= OF_A_KIND && instead[0] >= OF_A_KIND);
    let (n, took, would) = both.fold((0, 0, 0.0), |(n, took, would), (here, instead)| {
        (n + here[0], took + here[1], would + here[0] as f64 * instead[1] as f64 / instead[0] as f64)
    });
    n >= ENOUGH && took >= MATTERS * n && took as f64 > would * 1.25
}

/// `XIAOHU_NATIVE_TEXTURES_AHEAD_WHY=1` (off): the line of the prepared pieces also says which ones were asked for and are not there.
fn why() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    cfg!(test) || *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_TEXTURES_AHEAD_WHY"))
}

/// What was asked for and did not come from here, since the start.
#[derive(Default)]
struct Missing {
    /// Under 4 KiB, under 16, under 64, and larger: how many, and how many bytes unpacked.
    sizes: [[AtomicU64; 2]; 4],
    /// From [`LEAST`] on in a pool that belongs to a pack: the command does not look there.
    packs: AtomicU64,
    /// It is here, and was unpacked to compare; it was asked for before the index was looked through; it is here and was wrong before.
    compared: AtomicU64,
    early: AtomicU64,
    wrong: AtomicU64,
    /// The first ones from [`LEAST`] on, in words: such ones should be here, if everything was prepared.
    first: Mutex<Vec<String>>,
}

impl Missing {
    fn note(&self, read: &Read) {
        const TOLD: usize = 6;
        let Source::File(file, at) = read.from else { return };
        let size = [4 << 10, 16 << 10, 64 << 10].iter().filter(|&&size| read.bytes >= size).count();
        self.sizes[size][0].fetch_add(1, Relaxed);
        self.sizes[size][1].fetch_add(u64::from(read.bytes), Relaxed);
        if (read.bytes as usize) < LEAST {
            return;
        }
        if plain(&file.name).starts_with("pack\\") {
            self.packs.fetch_add(1, Relaxed);
        }
        if let Ok(mut first) = self.first.try_lock()
            && first.len() < TOLD
        {
            first.push(format!("{} at {at:#x}, {} bytes, {} unpacked, {:?}", file.name, read.stored, read.bytes, read.packing));
        }
    }

    fn line(&self) -> String {
        let n = |of: &AtomicU64| of.load(Relaxed);
        let [tiny, small, usual, large] = self.sizes.each_ref().map(|size| n(&size[0]));
        let mib = |sizes: &[[AtomicU64; 2]]| sizes.iter().map(|size| n(&size[1])).sum::<u64>() as f64 / 1048576.0;
        let first = lock(&self.first);
        format!(
            "; missing: {tiny} under 4 KiB and {small} under 16 ({:.1} MiB), {usual} under 64 and {large} larger ({:.1} MiB; {} of these in pools of packs); {} there but unpacked to compare, {} there but wrong, {} before the index was read{}{}",
            mib(&self.sizes[..2]),
            mib(&self.sizes[2..]),
            n(&self.packs),
            n(&self.compared),
            n(&self.wrong),
            n(&self.early),
            if first.is_empty() { "" } else { "; the first from 16 KiB on: " },
            first.join(" | ")
        )
    }
}

/// A piece to be laid in.
struct New {
    id: Id,
    bytes: Vec<u8>,
    pool: bool,
}

/// Those that wait, and how many bytes they have.
#[derive(Default)]
struct Queue {
    new: VecDeque<New>,
    bytes: usize,
}

/// Bounded ring of recently seen piece Ids for 2nd-asking admission in [`Fill::Learn`].
#[derive(Default)]
struct Seen {
    set: HashSet<Id>,
    ring: VecDeque<Id>,
}

impl Seen {
    /// Returns `true` if `id` was already seen before (2nd+ asking), `false` on its first sight.
    fn saw_before(&mut self, id: Id) -> bool {
        if self.set.contains(&id) {
            return true;
        }
        if self.set.capacity() == 0 {
            // (All of its room at once: to grow with some hundred thousand in it takes milliseconds, and the threads that read wait here for each other.)
            self.set.reserve(LEARN_SEEN_CAP);
            self.ring.reserve(LEARN_SEEN_CAP);
        }
        if self.ring.len() >= LEARN_SEEN_CAP
            && let Some(old) = self.ring.pop_front()
        {
            self.set.remove(&old);
        }
        if self.set.insert(id) {
            self.ring.push_back(id);
        }
        false
    }
}

/// Writer-side pacing and deferred `fresh` publication (entries enter `fresh` only after `now.buf` is flushed to disk).
struct Pace {
    pending: Vec<(Id, Entry, bool)>,
    unsealed: u64,
    window: Instant,
    bytes: u64,
}

impl Default for Pace {
    fn default() -> Pace {
        Pace { pending: Vec::new(), unsealed: 0, window: Instant::now(), bytes: 0 }
    }
}

/// Read-only `.rpf` archive of the game itself (`g:\` or `xg:\`), excluding read-once startup shaders and mod folders.
pub(super) fn is_game_rpf(name: &str) -> bool {
    let Some((drive, _)) = name.split_once(':') else { return false };
    let drive = drive.rsplit(['\\', '/']).next().unwrap_or(drive);
    if !drive.eq_ignore_ascii_case("g") && !drive.eq_ignore_ascii_case("xg") {
        return false;
    }
    let rest = plain(name);
    rest.ends_with(".rpf")
        && rest != "shaders.rpf"
        && !rest.ends_with("\\shaders.rpf")
        && !rest.starts_with("mods\\")
        && !rest.contains("\\mods\\")
}

/// What the game has of all this while it runs.
pub(super) struct Prepared {
    folder: PathBuf,
    /// Policy for runtime filling (`XIAOHU_NATIVE_TEXTURES_AHEAD_FILL`).
    fill: Fill,
    /// Up to so many bytes the game lays in what it has unpacked. (0: nothing.)
    fills: AtomicU64,
    /// Total store size cap while laying in (`u64::MAX` for [`Fill::Extra`], chosen cap for [`Fill::Total`] and [`Fill::Plan`]).
    total: AtomicU64,
    /// Also keeps and serves read-only game `.rpf` streams (`XIAOHU_NATIVE_TEXTURES_AHEAD_RPF=1`, off by itself).
    rpf: bool,
    /// Takes what lies there packed as well ([`packed`], off by itself).
    packs: bool,
    /// For good: whoever reads names its files.
    there: OnceLock<&'static Reader>,
    /// What lies there packed. (Known before the others are: those are what a thread looks for first.)
    packed: OnceLock<&'static Reader>,
    /// Optional separate reader for learned world parts in `<folder>\world\`.
    learned: OnceLock<&'static Reader>,
    /// Laid in since the start.
    fresh: RwLock<BTreeMap<Id, Kept>>,
    wrong: RwLock<BTreeSet<Id>>,
    any_wrong: AtomicBool,
    /// Nobody asks any more: it cannot be read, or is slower.
    off: AtomicBool,
    /// Archive streams alone are slower than unpacking: textures stay on.
    rpf_off: AtomicBool,
    /// Whether `keep()` can still lay in pieces (false once the fill cap is reached, the drive is full, or another start holds `writing`).
    writing: AtomicBool,
    /// Whether mods were looked for again before the first archive stream read.
    rpf_checked: AtomicBool,
    /// Whether somebody has come with the mods who may change what is read ([`super::file_reads::came_with_mods`]; a test's own).
    mods: fn() -> bool,
    unread: AtomicU32,
    asked: Mutex<Vec<Id>>,
    seen: Mutex<Seen>,
    pace: Mutex<Pace>,
    queue: Mutex<Queue>,
    more: Condvar,
    asks: AtomicU64,
    asked_bytes: AtomicU64,
    hit_bytes: AtomicU64,
    here: Took,
    instead: Took,
    rpf_asks: AtomicU64,
    rpf_asked_bytes: AtomicU64,
    rpf_hit_bytes: AtomicU64,
    rpf_here: Took,
    rpf_instead: Took,
    laid: AtomicU64,
    /// Of the pools, and of the archives.
    missing: [Missing; 2],
    /// The game ends; and what was asked for is written down.
    ending: AtomicBool,
    ended: (Mutex<bool>, Condvar),
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

impl Prepared {
    #[cfg(test)]
    pub(super) fn new(folder: PathBuf, fills: u64) -> Prepared {
        Self::with_fill(folder, if fills == 0 { Fill::Off } else { Fill::Extra(fills) })
    }

    pub(super) fn with_fill(folder: PathBuf, fill: Fill) -> Prepared {
        let rpf = !cfg!(test) && xiaohu_native_core::switch::on("XIAOHU_NATIVE_TEXTURES_AHEAD_RPF");
        let (fills, total) = match fill {
            Fill::Off | Fill::Plan => (0, 0),
            Fill::Extra(bytes) => (bytes, u64::MAX),
            Fill::Total(bytes) | Fill::Learn(bytes) => (bytes, bytes),
        };
        Prepared {
            folder,
            fill,
            fills: AtomicU64::new(fills),
            total: AtomicU64::new(total),
            rpf,
            packs: packed::on(),
            there: OnceLock::new(),
            packed: OnceLock::new(),
            learned: OnceLock::new(),
            fresh: RwLock::default(),
            wrong: RwLock::default(),
            any_wrong: AtomicBool::new(false),
            off: AtomicBool::new(false),
            rpf_off: AtomicBool::new(false),
            writing: AtomicBool::new(fill != Fill::Off),
            rpf_checked: AtomicBool::new(false),
            // (Tests of files change Windows' reads for all tests that run beside them.)
            mods: if cfg!(test) { || false } else { super::file_reads::came_with_mods },
            unread: AtomicU32::new(0),
            asked: Mutex::default(),
            seen: Mutex::default(),
            pace: Mutex::default(),
            queue: Mutex::default(),
            more: Condvar::new(),
            asks: AtomicU64::new(0),
            asked_bytes: AtomicU64::new(0),
            hit_bytes: AtomicU64::new(0),
            here: Took::default(),
            instead: Took::default(),
            rpf_asks: AtomicU64::new(0),
            rpf_asked_bytes: AtomicU64::new(0),
            rpf_hit_bytes: AtomicU64::new(0),
            rpf_here: Took::default(),
            rpf_instead: Took::default(),
            laid: AtomicU64::new(0),
            missing: Default::default(),
            ending: AtomicBool::new(false),
            ended: Default::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn with_rpf(mut self) -> Prepared {
        self.rpf = true;
        self
    }

    #[cfg(test)]
    pub(super) fn with_packed(mut self) -> Prepared {
        self.packs = true;
        self
    }

    #[cfg(test)]
    pub(super) fn with_mods(mut self, mods: fn() -> bool) -> Prepared {
        self.mods = mods;
        self
    }

    /// A mod may change what is read, of pools and archives alike, and it goes first: from then on nothing is taken from here and nothing laid in, until the next start. It is
    /// asked at each piece, for mods come on threads of their own, when they like.
    fn gives_way(&self) -> bool {
        let came = (self.mods)();
        if came && !self.off.load(Relaxed) && !self.off.swap(true, Relaxed) {
            tracing::info!("files: a mod, or what came with it, has a hand in how files are read: nothing that was prepared is used until the next start");
        }
        came
    }

    #[cfg(test)]
    pub(super) fn laid_count(&self) -> u64 {
        self.laid.load(Relaxed)
    }

    /// The Id of what a read wants, and whether it is of a texture pool (vs a game `.rpf` archive).
    fn id_of(&self, read: &Read) -> Option<(Id, bool)> {
        let Source::File(file, at) = read.from else { return None };
        if read.packing == Packing::None || read.to == 0 || read.bytes == 0 || file.each_by_itself() || file.others || self.gives_way() {
            return None;
        }
        let pool = file.name.ends_with(".ttpf");
        if !pool {
            if !self.rpf || read.packing != Packing::Stream || !is_game_rpf(&file.name) {
                return None;
            }
            if !self.rpf_checked.swap(true, Relaxed) {
                super::file_reads::look_again();
                if file.each_by_itself() {
                    return None;
                }
            }
            // (Models and collision hang on it: whoever may change what is read goes first, and nothing of an archive is taken from here or laid in any more.)
            if !cfg!(test) && !self.rpf_off.load(Relaxed) && super::file_reads::is_written_over() && !self.rpf_off.swap(true, Relaxed) {
                tracing::info!("files: another program has a hand in how files are read: what lies in archives is unpacked as ever");
            }
        }
        id(file, at, read.stored, read.bytes, read.packing).map(|id| (id, pool))
    }

    /// Where a piece lies packed, if it does.
    fn find_packed(&self, id: Id) -> Option<(&'static File, Entry)> {
        self.packed.get().copied()?.find(id)
    }

    /// What is here of this read, if there is something. (Threads of the engine's ask. They wait for nobody.)
    pub(super) fn look(&self, read: &Read) -> Option<Kept> {
        /// So many may wait to be counted.
        const MOST: usize = 1 << 17;
        /// Once so many were asked for, one in so many is unpacked though it is here, until there are [`OF_A_KIND`] about as long. (Where everything was
        /// prepared nobody would ever know that the drive is slower than unpacking.)
        const BEGINS: u64 = 2048;
        const ONE_IN: u64 = 8;
        let (id, pool) = self.id_of(read)?;
        let before = if pool {
            self.asked_bytes.fetch_add(u64::from(read.bytes), Relaxed);
            let before = self.asks.fetch_add(1, Relaxed);
            if let Ok(mut asked) = self.asked.try_lock()
                && asked.len() < MOST
            {
                asked.push(id);
            }
            before
        } else {
            self.rpf_asked_bytes.fetch_add(u64::from(read.bytes), Relaxed);
            self.rpf_asks.fetch_add(1, Relaxed)
        };
        if self.off.load(Relaxed) || (!pool && self.rpf_off.load(Relaxed)) {
            return None;
        }
        let missing = &self.missing[usize::from(!pool)];
        let Some(&there) = self.there.get() else {
            missing.early.fetch_add(1, Relaxed);
            return None;
        };
        let kept = match there.find(id) {
            Some((file, entry)) => Some(Kept::of(file, entry, pool)),
            None => match self.learned.get().and_then(|learned| learned.find(id)) {
                Some((file, entry)) => Some(Kept::of(file, entry, pool)),
                None => match self.find_packed(id).and_then(|(file, entry)| Kept::of_packed(file, entry, pool, read.bytes)) {
                    Some(kept) => Some(kept),
                    None if self.fill == Fill::Off => None,
                    None => self.fresh.try_read().ok()?.get(&id).copied(),
                },
            },
        };
        let Some(kept) = kept else {
            if why() {
                missing.note(read);
            }
            return None;
        };
        let is_wrong = self.any_wrong.load(Relaxed) && !self.wrong.try_read().is_ok_and(|wrong| !wrong.contains(&id));
        let instead = if pool { &self.instead } else { &self.rpf_instead };
        let compares = before >= BEGINS && before.is_multiple_of(ONE_IN) && instead.few(kept.bytes);
        if is_wrong || compares {
            let why = if is_wrong { &missing.wrong } else { &missing.compared };
            why.fetch_add(1, Relaxed);
            return None;
        }
        (kept.bytes <= read.bytes).then_some(kept)
    }

    /// Nobody is to read what is here any more, those that were told of it before included.
    pub(super) fn is_off(&self) -> bool {
        self.off.load(Relaxed)
    }

    /// How many pieces of textures were asked for since the start, and how many had their bytes from here; nothing: nobody reads what is here any more.
    pub(super) fn so_far(&self) -> Option<[u64; 2]> {
        (!self.is_off()).then(|| [self.asks.load(Relaxed), self.here.each()[0]])
    }

    /// Nobody is to read what is here for this piece any more (all of it, or archive streams alone).
    pub(super) fn is_off_for(&self, kept: &Kept) -> bool {
        // (Somebody may have come who changes what is read, behind the moment in which this read was told of its piece.)
        self.off.load(Relaxed) || super::file_reads::changed() || (!kept.pool && self.rpf_off.load(Relaxed)) || self.gives_way()
    }

    /// A read had its bytes from here.
    pub(super) fn was_there(&self, kept: &Kept, time: Duration) {
        if kept.pool {
            self.hit_bytes.fetch_add(u64::from(kept.bytes), Relaxed);
            let n = self.here.add(kept.bytes as usize, time);
            self.forgives(n);
            if n.is_multiple_of(EACH) && is_slower(&self.here.all(), &self.instead.all()) && !self.off.swap(true, Relaxed) {
                tracing::warn!("files: prepared textures come slower from this drive than others are unpacked: they are not used any more until the next start");
            }
        } else {
            self.rpf_hit_bytes.fetch_add(u64::from(kept.bytes), Relaxed);
            let n = self.rpf_here.add(kept.bytes as usize, time);
            self.forgives(n);
            if n.is_multiple_of(EACH) && is_slower(&self.rpf_here.all(), &self.rpf_instead.all()) && !self.rpf_off.swap(true, Relaxed) {
                tracing::warn!("files: prepared archive streams come slower from this drive than others are unpacked: they are not used any more until the next start");
            }
        }
    }

    /// The drive answers: what could not be read before that was a moment without memory for it (Windows' error 1450), and some of those in hours of play are no lost drive.
    fn forgives(&self, there: u64) {
        if there.is_multiple_of(EACH) {
            self.unread.store(0, Relaxed);
        }
    }

    /// What is here was not to be had. `read`: it could be read, and is not what was laid in.
    pub(super) fn was_wrong(&self, kept: &Kept, read: bool) {
        /// So many reads that do not work among [`EACH`] that do, and it is the drive.
        const GONE: u32 = 4;
        if !read && self.unread.fetch_add(1, Relaxed) + 1 >= GONE && !self.off.swap(true, Relaxed) {
            tracing::warn!("files: prepared textures cannot be read in {}: they are not used any more until the next start", self.folder.display());
        }
        self.wrong.write().unwrap_or_else(|e| e.into_inner()).insert(kept.id);
        self.any_wrong.store(true, Relaxed);
    }

    /// Whether the game may lay something in at all.
    pub(super) fn may_fill(&self) -> bool {
        self.fill != Fill::Off
    }

    /// Whether what is unpacked now is laid in for the next time ([`Self::keep`]).
    pub(super) fn lays_in(&self) -> bool {
        self.fill != Fill::Off && self.writing.load(Relaxed)
    }

    /// This was not here, and is had otherwise. `time`: so long it took to read and unpack it (nothing: nobody had to unpack it, for the older store had it). The
    /// game may lay it in for the next time.
    pub(super) fn keep(&self, read: &Read, bytes: &[u8], time: Option<Duration>) {
        let Some((id, pool)) = self.id_of(read) else { return };
        if let Some(time) = time {
            if pool {
                self.instead.add(bytes.len(), time);
            } else {
                self.rpf_instead.add(bytes.len(), time);
            }
        }
        let is_learn = matches!(self.fill, Fill::Learn(_));
        if self.fill == Fill::Off
            || (is_learn && pool)
            || !self.writing.load(Relaxed)
            || self.off.load(Relaxed)
            || (!pool && self.rpf_off.load(Relaxed))
            || bytes.len() < LEAST
            || self.there.get().is_none_or(|there| there.find(id).is_some())
            || self.learned.get().is_some_and(|learned| learned.find(id).is_some())
            || self.find_packed(id).is_some()
        {
            return;
        }
        // (In `Fill::Learn`, lay in on the 2nd asking so 1x streaming reads do not churn the SSD.)
        if is_learn && !lock(&self.seen).saw_before(id) {
            return;
        }
        // (First the room for it, then the copy: nobody waits while that is made. Smaller queue on <= 16 GB PCs.)
        let max_waiting = if super::ram::is_careful() { 16 << 20 } else { WAITING };
        {
            let mut queue = lock(&self.queue);
            if queue.bytes + bytes.len() > max_waiting {
                return;
            }
            queue.bytes += bytes.len();
        }
        let new = New { id, bytes: bytes.to_vec(), pool };
        lock(&self.queue).new.push_back(new);
        self.more.notify_one();
    }

    /// What one thread does, until the game ends ([`Self::ends`]).
    pub(super) fn work(&self) {
        let mut hand = self.begin();
        while !self.ending.load(Relaxed) {
            self.turn(&mut hand, Duration::from_secs(10));
        }
        // (Seal written parts before saving asked counts so short sessions do not lose newly learned data.)
        hand.seal();
        hand.save(&self.folder);
        *lock(&self.ended.0) = true;
        self.ended.1.notify_all();
    }

    /// The game ends: what was asked for is written down, and what was laid in is sealed. Waits so long for that at the most, and says whether it was done. (What
    /// still waits to be laid in is not worth waiting for.)
    pub(super) fn ends(&self, limit: Duration) -> bool {
        {
            let _queue = lock(&self.queue);
            self.ending.store(true, Relaxed);
        }
        self.more.notify_one();
        let ended = lock(&self.ended.0);
        *self.ended.1.wait_timeout_while(ended, limit, |ended| !*ended).unwrap_or_else(|e| e.into_inner()).0
    }

    /// Looks through what is there.
    pub(super) fn begin(&self) -> Hand {
        let began = Instant::now();
        let world_dir = self.folder.join(WORLD_LEARN);
        let is_learn = matches!(self.fill, Fill::Learn(_));
        let write_dir = if is_learn { &world_dir } else { &self.folder };
        if self.fill == Fill::Plan {
            let cap = plan_limit(&self.folder);
            self.fills.store(cap, Relaxed);
            self.total.store(cap, Relaxed);
        } else if let Fill::Learn(chosen) = self.fill {
            let existing = if world_dir.is_dir() { state(&world_dir).bytes } else { 0 };
            let probe = world_dir.ancestors().find(|dir| dir.is_dir()).unwrap_or(&self.folder);
            let cap = learn_cap(chosen, existing, free_on_disk(probe));
            self.fills.store(cap, Relaxed);
            self.total.store(cap, Relaxed);
            // (Rotate out oldest learned parts before `Reader::open` so 10-hour play and game updates stay fresh.)
            if let Ok(removed) = trim_ring(&world_dir, cap)
                && removed > 0
            {
                tracing::info!("files: rotated {removed} oldest learned world part(s) in {}", world_dir.display());
            }
        }
        let (fills, total) = (self.fills.load(Relaxed), self.total.load(Relaxed));
        let least = takes(LEAST as u32);
        let on_hdd = !cfg!(test) && fills > 0 && super::textures_ahead::turns(write_dir.ancestors().find(|dir| dir.is_dir()).unwrap_or(write_dir)) == Some(true);
        if on_hdd {
            tracing::info!("files: runtime filling is off on a hard disk ({})", write_dir.display());
        }
        // (First who writes: he takes away what is void. Skip opening if the store is already at the player's chosen cap or on a hard disk.)
        let wants_write = !on_hdd && fills > 0 && total > 0 && state(write_dir).bytes.saturating_add(least) <= total;
        let to = wants_write.then(|| Writer::open_with(write_dir, PART, false));
        let to = to.and_then(|to| to.inspect_err(|why| tracing::warn!("files: nothing is laid in for the next run: {why}")).ok());
        let filled = match &to {
            Some(to) => read_filled(&to.folder)
                .map_or_else(|| if to.folder.join("plan.txt").exists() { 0 } else { to.bytes() }, |n| n.min(to.bytes())),
            None => 0,
        };
        let room_for_one = to.as_ref().is_some_and(|to| filled.saturating_add(least) <= fills && to.bytes().saturating_add(least) <= total);
        self.writing.store(room_for_one, Relaxed);
        let learned_count = if self.rpf && world_dir.is_dir() {
            match Reader::open(&world_dir) {
                Ok(learned) if !learned.index.all.is_empty() => {
                    let count = learned.index.all.len();
                    let _ = self.learned.set(Box::leak(Box::new(learned)));
                    count
                }
                Ok(_) => 0,
                Err(why) => {
                    tracing::warn!("files: learned world in {} cannot be read: {why}", world_dir.display());
                    0
                }
            }
        } else {
            0
        };
        let folder = Form::Packed.folder(&self.folder);
        if self.packs && folder.is_dir() {
            match Reader::open_as(&folder, Form::Packed) {
                Ok(packed) => {
                    tracing::info!(
                        "files: {} prepared pieces lie packed in {}, looked through in {} ms (XIAOHU_NATIVE_TEXTURES_AHEAD_PACKED=1)",
                        packed.index.all.len(),
                        folder.display(),
                        began.elapsed().as_millis()
                    );
                    let _ = self.packed.set(Box::leak(Box::new(packed)));
                }
                Err(why) => tracing::warn!("files: nothing that lies packed is used, for {} cannot be read: {why}", folder.display()),
            }
        }
        match Reader::open(&self.folder) {
            Ok(there) => {
                let old = if state(&self.folder).old { "; some were prepared by another version and are not used" } else { "" };
                let world = if learned_count > 0 { format!(" (+ {learned_count} learned world pieces)") } else { String::new() };
                tracing::info!(
                    "files: {} prepared pieces of textures are there in {}{world}, looked through in {} ms{old} (XIAOHU_NATIVE_TEXTURES_AHEAD=1{})",
                    there.index.all.len(),
                    self.folder.display(),
                    began.elapsed().as_millis(),
                    if self.rpf { "; XIAOHU_NATIVE_TEXTURES_AHEAD_RPF=1" } else { "" }
                );
                let _ = self.there.set(Box::leak(Box::new(there)));
            }
            Err(why) => tracing::warn!("files: no prepared textures are used, for {} cannot be read: {why}", self.folder.display()),
        }
        Hand { to, files: HashMap::new(), asked: asked(&self.folder), changed: false, filled, filled_changed: false, saved: Instant::now(), sealed: Instant::now() }
    }

    /// Publishes entries whose coalesced bytes are now written to disk into `self.fresh`.
    fn publish_fresh(&self, hand: &mut Hand) {
        let Some(to) = &hand.to else { return };
        let pending = std::mem::take(&mut lock(&self.pace).pending);
        if pending.is_empty() {
            return;
        }
        let mut fresh = self.fresh.write().unwrap_or_else(|e| e.into_inner());
        for (id, entry, pool) in pending {
            let part = entry.part();
            let file = match hand.files.get(&part) {
                Some(&file) => file,
                None => {
                    let Ok(file) = File::open(&wide(&name_of(&to.folder, part, "bin")), "") else { continue };
                    let file: &'static File = Box::leak(Box::new(file));
                    hand.files.insert(part, file);
                    file
                }
            };
            fresh.insert(id, Kept::of(file, entry, pool));
        }
    }

    /// Lays in what waits, and counts what was asked for. `patience`: how long it waits for something to do.
    pub(super) fn turn(&self, hand: &mut Hand, patience: Duration) {
        /// So often what was asked for is written down, and what was laid in is sealed.
        const SAVES: Duration = Duration::from_secs(60);
        const SEALS: Duration = Duration::from_secs(15);
        // (The threads that read wait for this lock.)
        let new = super::reads::ahead(|| {
            let mut queue = lock(&self.queue);
            if queue.new.is_empty() && !self.ending.load(Relaxed) {
                queue = self.more.wait_timeout(queue, patience).unwrap_or_else(|e| e.into_inner()).0;
            }
            std::mem::take(&mut queue.new)
        });
        for New { id, bytes, pool } in new {
            if self.ending.load(Relaxed) {
                break;
            }
            self.lay_in(hand, id, &bytes, pool);
            super::reads::ahead(|| lock(&self.queue).bytes -= bytes.len());
        }
        if let Some(to) = &mut hand.to
            && to.flush_buf().is_ok()
        {
            self.publish_fresh(hand);
        }
        let asked = std::mem::take(&mut *lock(&self.asked));
        hand.count(&asked);
        if hand.saved.elapsed() >= SAVES {
            hand.save(&self.folder);
        }
        let unsealed = lock(&self.pace).unsealed;
        if hand.sealed.elapsed() >= SEALS || unsealed >= SEAL_BYTES {
            hand.seal();
            lock(&self.pace).unsealed = 0;
        }
    }

    fn lay_in(&self, hand: &mut Hand, id: Id, bytes: &[u8], pool: bool) {
        let Some(to) = &mut hand.to else {
            self.writing.store(false, Relaxed);
            return;
        };
        let (fills, total) = (self.fills.load(Relaxed), self.total.load(Relaxed));
        let size = takes(bytes.len() as u32);
        let least = takes(LEAST as u32);
        let fits = |to: &Writer, filled: u64, extra: u64| {
            let head = if to.now.as_ref().is_none_or(|now| now.bytes() + extra > to.most) { UNIT } else { 0 };
            filled.saturating_add(extra) <= fills && to.bytes().saturating_add(extra).saturating_add(head) <= total
        };
        if !fits(to, hand.filled, size) {
            if !fits(to, hand.filled, least) {
                self.writing.store(false, Relaxed);
            }
            return;
        }
        // (The game's own reads always go first: wait briefly, and drop this piece rather than forcing writes onto a busy SSD.)
        if !cfg!(test) {
            let began = Instant::now();
            while super::reads::busy_now() && !self.ending.load(Relaxed) {
                if began.elapsed() >= Duration::from_millis(200) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let prev_part = to.now.as_ref().map(|now| now.part);
        let entry = match to.lay_in(id, bytes) {
            Ok(Some(entry)) => entry,
            Ok(None) => return,
            Err(why) => {
                tracing::warn!("files: nothing more is laid in for the next run: {why}");
                self.writing.store(false, Relaxed);
                hand.seal();
                hand.to = None;
                return;
            }
        };
        // (When a part filled up and `to.lay_in` sealed it, persist the exact sealed filled count right away so a crash cannot leak past the cap.)
        if prev_part.is_some_and(|before| before != entry.part())
            && let Err(why) = write_filled(&to.folder, hand.filled)
        {
            tracing::warn!("files: how much was laid in for the next run is not written down: {why}");
        }
        hand.filled += size;
        hand.filled_changed = true;
        if !fits(to, hand.filled, least) {
            self.writing.store(false, Relaxed);
        }
        self.laid.fetch_add(1, Relaxed);
        let flushed = to.now.as_ref().is_none_or(|now| now.buf.is_empty());
        let pace_sleep = {
            let mut pace = lock(&self.pace);
            pace.pending.push((id, entry, pool));
            pace.unsealed += size;
            pace.bytes += size;
            if !cfg!(test) && pace.bytes >= PACE_BURST {
                let want = Duration::from_millis(pace.bytes.saturating_mul(1000) / (PACE_MIB_PER_SEC << 20));
                let elapsed = pace.window.elapsed();
                pace.window = Instant::now();
                pace.bytes = 0;
                want.checked_sub(elapsed)
            } else {
                None
            }
        };
        if flushed {
            self.publish_fresh(hand);
        }
        if let Some(wait) = pace_sleep
            && !self.ending.load(Relaxed)
        {
            std::thread::sleep(wait.min(Duration::from_millis(250)));
        }
    }

    /// How it goes, for the log. (Since the start: a store none of whose pieces is ever found was prepared for another spelling, or another game.)
    pub(super) fn line(&self) -> String {
        let (asked, [n, each], [others, theirs]) = (self.asks.load(Relaxed), self.here.each(), self.instead.each());
        let pool_bytes = if super::reads::ahead_measure() {
            let (hit_b, asked_b) = (self.hit_bytes.load(Relaxed), self.asked_bytes.load(Relaxed));
            format!(" ({:.1}/{:.1} MiB, {} %)", hit_b as f64 / 1_048_576.0, asked_b as f64 / 1_048_576.0, hit_b * 100 / asked_b.max(1))
        } else {
            String::new()
        };
        let mut out = format!(
            "prepared: {n} of {asked} pieces were there ({} %), {} us each; {others} were unpacked, {} us each; {} laid in{}{}",
            n * 100 / asked.max(1),
            each,
            theirs,
            self.laid.load(Relaxed),
            pool_bytes,
            if self.off.load(Relaxed) { "; not used any more" } else { "" }
        );
        if self.rpf {
            let (ra, [rn, re], [ro, rt]) = (self.rpf_asks.load(Relaxed), self.rpf_here.each(), self.rpf_instead.each());
            let (hit_b, asked_b) = (self.rpf_hit_bytes.load(Relaxed), self.rpf_asked_bytes.load(Relaxed));
            out.push_str(&format!(
                "; rpf: {rn} of {ra} ({} %), {re} us each; {ro} unpacked, {rt} us each ({:.1}/{:.1} MiB, {} %){}",
                rn * 100 / ra.max(1),
                hit_b as f64 / 1_048_576.0,
                asked_b as f64 / 1_048_576.0,
                hit_b * 100 / asked_b.max(1),
                if self.rpf_off.load(Relaxed) { "; rpf not used any more" } else { "" }
            ));
        }
        if why() {
            out.push_str(&self.missing[0].line());
            if self.rpf {
                out.push_str("; of archives");
                out.push_str(&self.missing[1].line());
            }
        }
        out
    }
}

/// What the thread that works here has in hand.
pub(super) struct Hand {
    to: Option<Writer>,
    /// The parts it writes, for those who read.
    files: HashMap<u32, &'static File>,
    asked: HashMap<Id, u8>,
    changed: bool,
    /// Bytes laid in by the game itself (separate from what `textures-ahead` prepared).
    filled: u64,
    filled_changed: bool,
    saved: Instant,
    sealed: Instant,
}

impl Hand {
    fn count(&mut self, asked: &[Id]) {
        /// So many different ones are counted: more than a player meets, and some ten megabytes.
        const MOST: usize = 400_000;
        for id in asked {
            if self.asked.len() < MOST || self.asked.contains_key(id) {
                let n = self.asked.entry(*id).or_default();
                self.changed |= *n < u8::MAX;
                *n = n.saturating_add(1);
            }
        }
    }

    fn save(&mut self, folder: &Path) {
        self.saved = Instant::now();
        if std::mem::take(&mut self.changed)
            && let Err(why) = write_asked(folder, &self.asked)
        {
            tracing::warn!("files: which textures were asked for is not written down: {why}");
        }
    }

    fn seal(&mut self) {
        self.sealed = Instant::now();
        if let Some(to) = &mut self.to {
            if let Err(why) = to.seal() {
                tracing::warn!("files: what was laid in for the next run is not there then: {why}");
                self.to = None;
            } else if std::mem::take(&mut self.filled_changed)
                && let Err(why) = write_filled(&to.folder, self.filled)
            {
                tracing::warn!("files: how much was laid in for the next run is not written down: {why}");
            }
        }
    }

    #[cfg(test)]
    pub(super) fn seal_now(&mut self) {
        self.seal();
    }
}

const FILLED: &[u8; 16] = b"xiaohu filled\0\0\0";

fn write_filled(folder: &Path, bytes: u64) -> io::Result<()> {
    let mut out = [0u8; 28];
    out[..16].copy_from_slice(FILLED);
    out[16..24].copy_from_slice(&bytes.to_le_bytes());
    let sum = crc32(0, &out[16..24]);
    out[24..28].copy_from_slice(&sum.to_le_bytes());
    write_whole(&folder.join("filled.new"), &folder.join("filled.bin"), &out, false)
}

fn read_filled(folder: &Path) -> Option<u64> {
    let all = std::fs::read(folder.join("filled.bin")).ok()?;
    if all.len() != 28 || all[..16] != FILLED[..] {
        return None;
    }
    let body = &all[16..24];
    let sum = u32::from_le_bytes(std::array::from_fn(|i| all[24 + i]));
    (crc32(0, body) == sum).then(|| u64::from_le_bytes(std::array::from_fn(|i| body[i])))
}

/// How many bytes the game itself has laid in (`filled.bin`; 0 when none).
pub(super) fn filled(folder: &Path) -> u64 {
    read_filled(folder).unwrap_or(0)
}

// ---- What the game was asked for.

const ASKED: &[u8; 16] = b"xiaohu asked\0\0\0\0";
/// The letters, how many, a sum.
const ASKED_HEAD: usize = 24;
/// An Id, and how often.
const COUNT: usize = 13;

pub(super) fn write_asked(folder: &Path, asked: &HashMap<Id, u8>) -> io::Result<()> {
    let mut out = [&ASKED[..], &(asked.len() as u32).to_le_bytes(), &[0; 4]].concat();
    for (id, n) in asked {
        out.extend_from_slice(&id.0.to_le_bytes());
        out.extend_from_slice(&id.1.to_le_bytes());
        out.push(*n);
    }
    let sum = crc32(0, &out[ASKED_HEAD..]);
    out[20..ASKED_HEAD].copy_from_slice(&sum.to_le_bytes());
    write_whole(&folder.join("asked.new"), &folder.join("asked.bin"), &out, false)
}

/// How often the game asked for each piece, in all runs with this on: 1 to 255.
pub(super) fn asked(folder: &Path) -> HashMap<Id, u8> {
    let all = std::fs::read(folder.join("asked.bin")).unwrap_or_default();
    if all.len() < ASKED_HEAD || all[..16] != ASKED[..] {
        return HashMap::new();
    }
    let word = |at: usize| u32::from_le_bytes(std::array::from_fn(|n| all[at + n]));
    let counts = &all[ASKED_HEAD..];
    if counts.len() as u64 != u64::from(word(16)) * COUNT as u64 || crc32(0, counts) != word(20) {
        return HashMap::new();
    }
    let id = |one: &[u8]| Id(u64::from_le_bytes(std::array::from_fn(|n| one[n])), u32::from_le_bytes(std::array::from_fn(|n| one[8 + n])));
    counts.chunks_exact(COUNT).map(|one| (id(one), one[12])).collect()
}

/// That goes, too.
pub(super) fn forget(folder: &Path) -> io::Result<()> {
    remove(&folder.join("asked.bin"))
}

#[cfg(test)]
#[path = "prepared_tests.rs"]
mod tests;
