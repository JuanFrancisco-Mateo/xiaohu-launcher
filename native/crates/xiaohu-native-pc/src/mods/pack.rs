//! Multi-part mod packs added from a `.zip` archive or an unpacked folder.
//!
//! A pack may carry VISE Luau scripts (with `scripts/lib/` and subfolders), VISE plugins (`.asi`),
//! plain mods (`.dll`/`.asi`), companion config/data files, and `.dgtex` textures all at once.
//! It is listed as ONE entry in `F1 > Mods`, and its manifest (`.packs/<id>.pack`) records ONLY
//! the files that this install actually placed on disk: existing files of the player are never
//! overwritten and never recorded. Switching the pack off moves those exact files into a
//! same-volume stash (`.packs/<id>.off/...`) and prunes only empty directories, so a player's own
//! file is never touched.
//!
//! Batch files (`.cmd`, `.bat`) and other executables are never extracted, copied, or run.
//! Streaming zip parsing uses `zlib-rs` for raw deflate decompression and CRC-32 checks.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

use xiaohu_native_pe::{ImageInfo, ImportModule};

use super::{
    Added, COMPANIONS, Entry, Kind, LARGEST, MAX_SCRIPT_BYTES, Why, classify_library_bytes,
    clean_stem, helpers_on, here, is_a_folder, is_batch_name, is_loaded, is_valid_script_bytes, made, shown,
    vise_runs, whole,
};
use crate::vise::is_a_file;

/// Folder inside `mods` or `VISE` holding pack manifests and off-stashes.
/// Starts with `.` so loose-file scanners and texture scanners ignore it.
const PACKS_DIR: &str = ".packs";
const MANIFEST_EXT: &str = ".pack";
const STAGING_EXT: &str = ".staging";
const STASH_EXT: &str = ".off";
const MANIFEST_VERSION: &str = "v1";

/// Free disk headroom required on top of a pack's unpacked size before writing anything.
const MIN_FREE_HEADROOM: u64 = 2 << 30;

static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);
static JOB_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static CLEANED_ONCE: AtomicBool = AtomicBool::new(false);
static CLEANED_NAMES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Live progress and cancellation handle shared between a background pack worker and F1.
pub(crate) struct Progress {
    done: AtomicUsize,
    total: AtomicUsize,
    cancel: AtomicBool,
}

impl Progress {
    pub(crate) fn new() -> Self {
        Self {
            done: AtomicUsize::new(0),
            total: AtomicUsize::new(0),
            cancel: AtomicBool::new(false),
        }
    }

    pub(crate) fn snapshot(&self) -> (usize, usize) {
        (self.done.load(Ordering::Relaxed), self.total.load(Ordering::Relaxed))
    }

    pub(crate) fn set_total(&self, total: usize) {
        self.done.store(0, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }

    pub(crate) fn inc(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }

    #[cfg(test)]
    pub(crate) fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire) || SHUTTING_DOWN.load(Ordering::Acquire)
    }
}

/// Signals any running background pack job to stop and roll back cleanly as the process exits.
pub(super) fn cancel_background_jobs() {
    SHUTTING_DOWN.store(true, Ordering::Release);
}

pub(super) fn job_in_flight() -> bool {
    JOB_IN_FLIGHT.load(Ordering::Acquire)
}

pub(super) fn set_job_in_flight(active: bool) {
    JOB_IN_FLIGHT.store(active, Ordering::Release);
}

/// Names of unfinished packs cleaned up from an earlier interrupted run, once.
pub(super) fn take_cleaned_note() -> Option<String> {
    let mut names = CLEANED_NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if names.is_empty() {
        return None;
    }
    let out = std::mem::take(&mut *names).join(", ");
    Some(out)
}

const MAX_ZIP_ENTRIES: usize = 8192;
const MAX_ZIP_DIRECTORY: u64 = 32 << 20;
const MAX_ZIP_ENTRY: u64 = 512 << 20;
const MAX_ZIP_TOTAL: u64 = 2 << 30;
const MAX_ZIP_RATIO: u64 = 200;

const MAX_PACK_FILES: usize = 4096;
const MAX_PACK_BYTES: u64 = 2 << 30;
const MAX_DEPTH: usize = 16;
const MAX_REL_LEN: usize = 180;
const MAX_SEGMENT_LEN: usize = 100;

const DGTX_HEADER_LEN: usize = 512;
const DGTX_MAX_PIECES: usize = 32;
const DGTX_PAGE_SIZE: u32 = 4096;

/// Executables and Windows script types that must never be copied into `mods` or `VISE`.
const BLOCKED_EXECUTABLES: [&str; 10] = ["exe", "com", "msi", "ps1", "vbs", "js", "wsf", "scr", "lnk", "reg"];
/// Wrapper folders that must NOT be stripped when normalizing an archive's top level.
const KEEP_TOP_DIRS: [&str; 5] = ["scripts", "plugins", "mods", "textures", "lib"];
/// The folders in `mods` that VISE's plugin for files reads, in VISE's own folder and nowhere else: single files the game streams, and those that stand in place of
/// files in the game's `common:/`, `platform:/` and `g:/`.
const VISE_MODS: [&str; 4] = ["stream", "common", "platform", "g"];
/// A folder that has one of these in it is a pack by itself.
const PACK_DIRS: [&str; 4] = ["scripts", "plugins", "mods", "packages"];
/// What says that a folder is a package of VISE's.
const PACKAGE_SAYS: &str = "vise.mod.json";
/// VISE reads no longer one.
const PACKAGE_SAYS_BYTES: u64 = 64 << 10;
/// Subfolders at a pack's root that are documentation or VCS metadata, not runtime data.
const SKIP_DATA_DIRS: [&str; 5] = ["docs", "doc", "source", "src", ".git"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Root {
    Plain,
    Vise,
}

impl Root {
    fn tag(self) -> &'static str {
        match self {
            Root::Plain => "plain",
            Root::Vise => "vise",
        }
    }

    fn from_tag(tag: &str) -> Option<Self> {
        match tag {
            "plain" => Some(Root::Plain),
            "vise" => Some(Root::Vise),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileRole {
    Plain,
    Plugin,
    Script,
    Texture,
    Asset,
}

impl FileRole {
    fn tag(self) -> &'static str {
        match self {
            FileRole::Plain => "plain",
            FileRole::Plugin => "plugin",
            FileRole::Script => "script",
            FileRole::Texture => "texture",
            FileRole::Asset => "asset",
        }
    }

    fn from_tag(tag: &str) -> Option<Self> {
        match tag {
            "plain" => Some(FileRole::Plain),
            "plugin" => Some(FileRole::Plugin),
            "script" => Some(FileRole::Script),
            "texture" => Some(FileRole::Texture),
            "asset" => Some(FileRole::Asset),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct OwnedFile {
    root: Root,
    /// Safe forward-slash relative path inside `root`.
    rel: String,
    role: FileRole,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Manifest {
    name: String,
    on: bool,
    needs_vise: bool,
    skipped_batch: usize,
    files: Vec<OwnedFile>,
}

// ---- Path and format validation ----------------------------------------------------------------------------------------------------------

fn is_windows_device(segment: &str) -> bool {
    let first = segment.split('.').next().unwrap_or(segment).trim().to_ascii_uppercase();
    let numbered = |prefix: &str| {
        first
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.chars().count() == 1 && rest.chars().all(char::is_numeric))
    };
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "CLOCK$"].contains(&&*first) || numbered("COM") || numbered("LPT")
}

fn is_unsafe_filename_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '<' | '>' | ':' | '"' | '|' | '?' | '*'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

/// Validates a relative path (slash or backslash separated) and returns its safe path segments.
/// Rejects traversal (`..`), drive prefixes, NTFS streams (`:`), empty segments, very long
/// names, control/BiDi characters, and Windows reserved device names.
fn safe_rel_parts(raw: &str) -> Option<Vec<String>> {
    if raw.is_empty() || raw.len() > MAX_REL_LEN || raw.starts_with('/') || raw.starts_with('\\') {
        return None;
    }
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' {
        return None;
    }
    let mut parts = Vec::new();
    for seg in raw.split(['/', '\\']) {
        if seg.is_empty() || seg.len() > MAX_SEGMENT_LEN || seg == "." || seg == ".." {
            return None;
        }
        if seg.ends_with(' ') || seg.ends_with('.') || is_windows_device(seg) {
            return None;
        }
        if seg.chars().any(is_unsafe_filename_char) {
            return None;
        }
        parts.push(seg.to_owned());
        if parts.len() > MAX_DEPTH {
            return None;
        }
    }
    (!parts.is_empty()).then_some(parts)
}

/// Whether a file of a pack lies in one of [`VISE_MODS`].
fn is_in_vises_mods(parts: &[String]) -> bool {
    parts.len() >= 3 && parts[0].eq_ignore_ascii_case("mods") && VISE_MODS.iter().any(|name| parts[1].eq_ignore_ascii_case(name))
}

/// Whether a file of a pack lies in the folder for its textures.
fn is_in_textures(parts: &[String]) -> bool {
    let is = |at: usize, name: &str| parts.len() > at + 1 && parts[at].eq_ignore_ascii_case(name);
    is(0, "textures") || (is(0, "mods") && is(1, "textures"))
}

/// Whether a pack is added for this file: a program, a script, a texture, something for VISE. (Not what only lies beside those, and nothing of VISE itself.)
fn is_payload(parts: &[String]) -> bool {
    let Some((name, folders)) = parts.split_last() else { return false };
    let name = name.to_ascii_lowercase();
    !super::VISES.iter().any(|own| name.starts_with(own))
        && (["dll", "asi", "luau", "dgtex"].contains(&&*ext_lower(&name))
            || name == PACKAGE_SAYS
            || folders.windows(2).any(|two| two[0].eq_ignore_ascii_case("mods") && VISE_MODS.iter().any(|one| two[1].eq_ignore_ascii_case(one))))
}

/// Whether this file says of a package of VISE's, and in how many folders that lies: in `packages\<its name>`, in a folder at the top, or at the top itself.
fn package_at(parts: &[String]) -> Option<usize> {
    let (name, folders) = parts.split_last()?;
    if !name.eq_ignore_ascii_case(PACKAGE_SAYS) {
        return None;
    }
    let is_one = match folders {
        [] => true,
        [folder] => !KEEP_TOP_DIRS.contains(&&*folder.to_ascii_lowercase()),
        [packages, _] => packages.eq_ignore_ascii_case("packages"),
        _ => false,
    };
    is_one.then_some(folders.len())
}

/// Whether a package can be called so: what VISE takes for a name, and a folder of that name on Windows.
fn is_a_package_id(id: &str) -> bool {
    crate::vise::packages::is_an_id(id) && safe_rel_parts(id).is_some()
}

/// The file that says of VISE's own download (`VISE-Runner-Bundle-...-windows-x64.zip`) that it is that.
const BUNDLE_SAYS: &str = "vise-bundle.json";
/// Of VISE's folders those that it runs with. The others are for building mods, and for putting VISE into other programs.
const OF_BUNDLE: [&str; 4] = ["profiles", "plugins", "licenses", "scripts"];

/// Whether these files are VISE's own download: that has its core and what says of it at the top.
fn is_vises_own_bundle(items: &[RawItem]) -> bool {
    let has = |name: &str| items.iter().any(|item| matches!(&item.parts[..], [one] if one.eq_ignore_ascii_case(name)));
    has(BUNDLE_SAYS) && has(crate::vise::CORE)
}

/// Where a file of VISE's own download goes in its folder here, by docs/VISE.md. Nothing: it stays out, as its way into Classic (`xinput1_4.dll`), which would
/// start it twice, its installers, tools and examples. Its plugin for keyboard and mouse comes along switched off: Native has its own, and both would answer a key.
fn of_vises_own_bundle(parts: &[String]) -> Option<(String, FileRole)> {
    let low: Vec<String> = parts.iter().map(|part| part.to_ascii_lowercase()).collect();
    let low: Vec<&str> = low.iter().map(|part| &**part).collect();
    let rel = parts.join("/");
    match &low[..] {
        // (What a plugin asks for is looked for beside it, too: there no second way in may lie, nor a second core.)
        [_, .., name] if super::VISES.iter().any(|own| name.starts_with(own)) => None,
        // (It says whether VISE is in this process: [`pack_is_loaded`].)
        ["vise_core.dll"] => Some((rel, FileRole::Plugin)),
        ["vicehook.dll" | "vise.ini" | "vise-bundle.json"] => Some((rel, FileRole::Asset)),
        ["plugins", "vise-mnk.asi"] => Some((format!("{rel}{}", super::OFF), FileRole::Asset)),
        ["plugins", name] if name.ends_with(".asi") => Some((rel, FileRole::Plugin)),
        ["plugins", ".disabled", ..] | ["scripts", "examples", ..] => None,
        [top, _, ..] if OF_BUNDLE.contains(top) => Some((rel, FileRole::Asset)),
        _ => None,
    }
}

/// Whether a file beside VISE's own is a mod's, for somebody may give both in one zip: those go the ways of any pack's. (Of VISE's own there are only notes.)
fn is_a_mods_beside_vise(parts: &[String]) -> bool {
    let [top, .., name] = parts else { return false };
    ["mods", "packages"].iter().any(|folder| top.eq_ignore_ascii_case(folder)) && !["txt", "md"].contains(&&*ext_lower(name))
}

fn is_os_junk(parts: &[String]) -> bool {
    // (Nor our own folder of packs: what lies there says which files are a pack's, and no pack says so of others.)
    parts.iter().any(|p| p.eq_ignore_ascii_case("__MACOSX") || p.eq_ignore_ascii_case(PACKS_DIR))
        || parts.last().is_some_and(|name| {
            name.eq_ignore_ascii_case(".DS_Store")
                || name.eq_ignore_ascii_case("Thumbs.db")
                || name.eq_ignore_ascii_case("desktop.ini")
        })
}

fn ext_lower(name: &str) -> String {
    name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default()
}

fn stem_lower(name: &str) -> String {
    name.rsplit_once('.').map(|(stem, _)| stem.to_ascii_lowercase()).unwrap_or_else(|| name.to_ascii_lowercase())
}

fn rel_to_path(root: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(root.to_path_buf(), |acc, seg| acc.join(seg))
}

/// Validates a DGTX v2 texture header and checks all sizes and offsets against `total_len`.
pub(crate) fn is_valid_dgtex_header(header: &[u8], total_len: u64) -> bool {
    if header.len() < DGTX_HEADER_LEN || total_len < DGTX_HEADER_LEN as u64 {
        return false;
    }
    if &header[0..4] != b"DGTX" {
        return false;
    }
    let u32_at = |at: usize| u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
    let u16_at = |at: usize| u16::from_le_bytes([header[at], header[at + 1]]);
    let version = u32_at(0x04);
    let action = u32_at(0x08);
    let alignment = u32_at(0x0C);
    let data_size = u32_at(0x28);
    let piece_count = u32_at(0x2C) as usize;
    if version != 2 || !(1..=2).contains(&action) || !matches!(alignment, 4096 | 65536) {
        return false;
    }
    if data_size == 0 || piece_count == 0 || piece_count > DGTX_MAX_PIECES {
        return false;
    }
    let payload_room = total_len - DGTX_HEADER_LEN as u64;
    if u64::from(data_size) > payload_room {
        return false;
    }
    let mut sum: u32 = 0;
    for i in 0..piece_count {
        let piece = u32_at(0x30 + i * 4);
        if piece == 0 || piece % DGTX_PAGE_SIZE != 0 {
            return false;
        }
        let Some(next) = sum.checked_add(piece) else { return false };
        sum = next;
    }
    if sum != data_size {
        return false;
    }
    let path_len = usize::from(u16_at(0xB0));
    let Some(path_end) = 0xB2usize.checked_add(path_len) else { return false };
    if path_len == 0 || path_end > DGTX_HEADER_LEN {
        return false;
    }
    header[0xB2..path_end].iter().all(|&b| (0x20..0x7F).contains(&b))
}

// ---- Streaming zip reader ----------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct ZipEntry {
    parts: Vec<String>,
    method: u16,
    crc: u32,
    packed: u64,
    size: u64,
    header_at: u64,
}

struct ZipArchive {
    file_len: u64,
    entries: Vec<ZipEntry>,
}

fn read_u16_le(b: &[u8], at: usize) -> Option<u16> {
    let s = b.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32_le(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

impl ZipArchive {
    fn open(file: &mut File) -> Result<Self, String> {
        let file_len = file.metadata().map_err(|e| format!("cannot stat zip: {e}"))?.len();
        if file_len < 22 {
            return Err("not a zip file (too small)".into());
        }
        let tail_len = file_len.min(22 + 65_535) as usize;
        let mut tail = vec![0u8; tail_len];
        file.seek(SeekFrom::Start(file_len - tail_len as u64)).map_err(|e| format!("seek failed: {e}"))?;
        file.read_exact(&mut tail).map_err(|e| format!("read EOCD failed: {e}"))?;

        let end = (0..=tail.len() - 22)
            .rev()
            .find(|&i| {
                tail[i..i + 4] == [0x50, 0x4B, 0x05, 0x06]
                    && read_u16_le(&tail, i + 20).is_some_and(|comment| i + 22 + usize::from(comment) == tail.len())
            })
            .ok_or_else(|| "not a zip file (missing EOCD)".to_owned())?;

        if end >= 20 && tail[end - 20..end - 16] == [0x50, 0x4B, 0x06, 0x07] {
            return Err("zip64 archives are not supported".into());
        }

        let eocd_at = (file_len - tail_len as u64) + end as u64;
        let disk = read_u16_le(&tail, end + 4).ok_or("truncated EOCD")?;
        let cd_disk = read_u16_le(&tail, end + 6).ok_or("truncated EOCD")?;
        let disk_count = read_u16_le(&tail, end + 8).ok_or("truncated EOCD")? as usize;
        let count = read_u16_le(&tail, end + 10).ok_or("truncated EOCD")? as usize;
        let cd_size = u64::from(read_u32_le(&tail, end + 12).ok_or("truncated EOCD")?);
        let cd_at = u64::from(read_u32_le(&tail, end + 16).ok_or("truncated EOCD")?);

        if disk != 0 || cd_disk != 0 || disk_count != count {
            return Err("multi-part zip archives are not supported".into());
        }
        if count == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_at == 0xFFFF_FFFF {
            return Err("zip64 archives are not supported".into());
        }
        if cd_size > MAX_ZIP_DIRECTORY || cd_at.checked_add(cd_size).is_none_or(|e| e > eocd_at) {
            return Err("central directory out of bounds".into());
        }

        let mut dir = vec![0u8; cd_size as usize];
        file.seek(SeekFrom::Start(cd_at)).map_err(|e| format!("seek central dir failed: {e}"))?;
        file.read_exact(&mut dir).map_err(|e| format!("read central dir failed: {e}"))?;

        let mut entries = Vec::with_capacity(count.min(MAX_ZIP_ENTRIES));
        let mut seen_files = HashSet::new();
        let mut seen_dirs = HashSet::new();
        let mut spans: Vec<(u64, u64)> = Vec::with_capacity(count.min(MAX_ZIP_ENTRIES));
        let mut total = 0u64;
        let mut at = 0usize;

        for _ in 0..count {
            let Some(sig) = dir.get(at..at.checked_add(4).ok_or("central dir overflow")?) else {
                return Err("central directory truncated".into());
            };
            if sig != [0x50, 0x4B, 0x01, 0x02] {
                return Err("central directory header damaged".into());
            }
            let made_by = read_u16_le(&dir, at + 4).ok_or("truncated central entry")?;
            let flags = read_u16_le(&dir, at + 8).ok_or("truncated central entry")?;
            let method = read_u16_le(&dir, at + 10).ok_or("truncated central entry")?;
            let crc = read_u32_le(&dir, at + 16).ok_or("truncated central entry")?;
            let packed = u64::from(read_u32_le(&dir, at + 20).ok_or("truncated central entry")?);
            let size = u64::from(read_u32_le(&dir, at + 24).ok_or("truncated central entry")?);
            let name_len = usize::from(read_u16_le(&dir, at + 28).ok_or("truncated central entry")?);
            let extra_len = usize::from(read_u16_le(&dir, at + 30).ok_or("truncated central entry")?);
            let comment_len = usize::from(read_u16_le(&dir, at + 32).ok_or("truncated central entry")?);
            let attrs = read_u32_le(&dir, at + 38).ok_or("truncated central entry")?;
            let header_at = u64::from(read_u32_le(&dir, at + 42).ok_or("truncated central entry")?);

            let name_start = at.checked_add(46).ok_or("central entry overflow")?;
            let name_end = name_start.checked_add(name_len).ok_or("central entry overflow")?;
            let next_at = name_end
                .checked_add(extra_len)
                .and_then(|v| v.checked_add(comment_len))
                .ok_or("central entry overflow")?;
            let name_bytes = dir.get(name_start..name_end).ok_or("central entry name truncated")?;
            if next_at > dir.len() {
                return Err("central entry metadata truncated".into());
            }
            at = next_at;

            let name = std::str::from_utf8(name_bytes).map_err(|_| "non-UTF-8 file name in zip")?;
            if name.ends_with('/') || name.ends_with('\\') {
                let trimmed = name.trim_end_matches(['/', '\\']);
                if !trimmed.is_empty() && safe_rel_parts(trimmed).is_none() {
                    return Err(format!("unsafe directory path in zip: \"{name}\""));
                }
                continue;
            }
            if flags & 1 != 0 {
                return Err("zip is password-protected".into());
            }
            let host_os = made_by >> 8;
            let unix_symlink = host_os == 3 && ((attrs >> 16) & 0o170000) == 0o120000;
            let win_reparse = matches!(host_os, 0 | 10 | 11 | 14) && (attrs & 0x0400) != 0;
            if unix_symlink || win_reparse {
                return Err(format!("zip contains symbolic link \"{name}\""));
            }
            if packed == 0xFFFF_FFFF || size == 0xFFFF_FFFF || header_at == 0xFFFF_FFFF {
                return Err("zip64 entry is not supported".into());
            }
            if method != 0 && method != 8 {
                return Err(format!("unsupported compression method {method} for \"{name}\""));
            }
            let parts = safe_rel_parts(name).ok_or_else(|| format!("unsafe path in zip: \"{name}\""))?;
            if size > MAX_ZIP_ENTRY || packed > MAX_ZIP_ENTRY {
                return Err(format!("\"{name}\" exceeds entry size limit"));
            }
            if method == 0 && size != packed {
                return Err(format!("\"{name}\" stored size mismatch"));
            }
            if method == 8 && size == 0 && packed > 64 {
                return Err(format!("\"{name}\" has invalid empty deflate payload"));
            }
            if size > (1 << 20) && size / packed.max(1) > MAX_ZIP_RATIO {
                return Err(format!("\"{name}\" has an unsafe decompression ratio"));
            }
            let min_end = header_at
                .checked_add(30)
                .and_then(|v| v.checked_add(packed))
                .filter(|&end| end <= cd_at)
                .ok_or_else(|| format!("\"{name}\" local header out of bounds"))?;
            total = total.checked_add(size).filter(|&t| t <= MAX_ZIP_TOTAL).ok_or("zip exceeds total size limit")?;
            if entries.len() >= MAX_ZIP_ENTRIES {
                return Err("zip has too many files".into());
            }
            // Full Unicode case-insensitive duplicate & file-vs-directory collision check (NTFS).
            let key = parts.join("/").to_lowercase();
            if !seen_files.insert(key.clone()) || seen_dirs.contains(&key) {
                return Err(format!("duplicate or colliding entry \"{name}\" in zip"));
            }
            for depth in 1..parts.len() {
                let prefix = parts[..depth].join("/").to_lowercase();
                if seen_files.contains(&prefix) {
                    return Err(format!("path \"{name}\" collides with an existing file"));
                }
                seen_dirs.insert(prefix);
            }
            spans.push((header_at, min_end));
            entries.push(ZipEntry { parts, method, crc, packed, size, header_at });
        }
        if at != dir.len() {
            return Err("central directory has trailing bytes".into());
        }
        if total > (1 << 20) && total / file_len.max(1) > MAX_ZIP_RATIO {
            return Err("zip has an unsafe overall decompression ratio".into());
        }
        // Reject overlapping local entry spans (quoted-overlap zip bombs).
        spans.sort_unstable_by_key(|&(start, _)| start);
        for pair in spans.windows(2) {
            if pair[0].1 > pair[1].0 {
                return Err("zip contains overlapping entry payloads".into());
            }
        }
        Ok(ZipArchive { file_len, entries })
    }

    fn read_entry(&self, file: &mut File, entry: &ZipEntry) -> Result<Vec<u8>, String> {
        let header_end = entry.header_at.checked_add(30).ok_or("local header overflow")?;
        if header_end > self.file_len {
            return Err("local header out of bounds".into());
        }
        let mut header = [0u8; 30];
        file.seek(SeekFrom::Start(entry.header_at)).map_err(|e| format!("seek local header: {e}"))?;
        file.read_exact(&mut header).map_err(|e| format!("read local header: {e}"))?;
        if header[0..4] != [0x50, 0x4B, 0x03, 0x04] {
            return Err("damaged local header".into());
        }
        let local_flags = read_u16_le(&header, 6).ok_or("local header")?;
        let local_method = read_u16_le(&header, 8).ok_or("local header")?;
        let local_crc = read_u32_le(&header, 14).ok_or("local header")?;
        let local_packed = u64::from(read_u32_le(&header, 18).ok_or("local header")?);
        let local_size = u64::from(read_u32_le(&header, 22).ok_or("local header")?);
        let name_len = u64::from(read_u16_le(&header, 26).ok_or("local header")?);
        let extra_len = u64::from(read_u16_le(&header, 28).ok_or("local header")?);

        if local_flags & 1 != 0 {
            return Err("local header marks entry as encrypted".into());
        }
        if local_method != entry.method {
            return Err("local header compression method disagrees with central directory".into());
        }
        if local_packed == 0xFFFF_FFFF || local_size == 0xFFFF_FFFF {
            return Err("local header uses zip64".into());
        }
        if (local_flags & 0x08) == 0 && (local_crc != entry.crc || local_packed != entry.packed || local_size != entry.size) {
            return Err("local header size or checksum disagrees with central directory".into());
        }

        let data_at = header_end
            .checked_add(name_len)
            .and_then(|v| v.checked_add(extra_len))
            .ok_or("local data offset overflow")?;
        let data_end = data_at.checked_add(entry.packed).ok_or("local data size overflow")?;
        if data_end > self.file_len {
            return Err("entry payload truncated".into());
        }
        let mut packed = vec![0u8; entry.packed as usize];
        file.seek(SeekFrom::Start(data_at)).map_err(|e| format!("seek payload: {e}"))?;
        file.read_exact(&mut packed).map_err(|e| format!("read payload: {e}"))?;

        let data = if entry.method == 0 {
            packed
        } else if entry.size == 0 {
            let mut probe = [0u8; 1];
            let (got, rc) = zlib_rs::decompress_slice(&mut probe, &packed, zlib_rs::InflateConfig { window_bits: -15 });
            if rc != zlib_rs::ReturnCode::Ok || !got.is_empty() {
                return Err("empty entry deflate stream lied about its size".into());
            }
            Vec::new()
        } else {
            let mut out = vec![0u8; entry.size as usize];
            let (got, rc) = zlib_rs::decompress_slice(&mut out, &packed, zlib_rs::InflateConfig { window_bits: -15 });
            let n = got.len();
            if rc != zlib_rs::ReturnCode::Ok || n != entry.size as usize {
                return Err("deflate decompression failed".into());
            }
            out
        };
        if zlib_rs::crc32::crc32(0, &data) != entry.crc {
            return Err("CRC-32 mismatch".into());
        }
        Ok(data)
    }
}

// ---- Source abstraction (folder or zip) --------------------------------------------------------------------------------------------------

enum SourceItem {
    Disk(PathBuf),
    Zip(usize),
}

struct RawItem {
    parts: Vec<String>,
    size: u64,
    src: SourceItem,
}

enum SourceBackend<'a> {
    Disk,
    Zip(&'a ZipArchive, &'a mut File),
}

impl SourceBackend<'_> {
    fn read_bytes(&mut self, item: &SourceItem, limit: u64) -> Result<Vec<u8>, Why> {
        match (self, item) {
            (SourceBackend::Disk, SourceItem::Disk(path)) => {
                let f = File::open(path)?;
                let mut buf = Vec::new();
                f.take(limit.saturating_add(1)).read_to_end(&mut buf)?;
                if buf.len() as u64 > limit {
                    return Err(std::io::Error::other("file grew past size limit").into());
                }
                Ok(buf)
            }
            (SourceBackend::Zip(archive, file), SourceItem::Zip(idx)) => archive.read_entry(file, &archive.entries[*idx]).map_err(|why| {
                tracing::warn!("mods: zip entry read failed: {why}");
                Why::BadZip
            }),
            _ => Err(Why::Gone),
        }
    }

    fn read_disk_dgtex_header(path: &Path) -> Result<Vec<u8>, Why> {
        let f = File::open(path)?;
        let mut buf = Vec::with_capacity(DGTX_HEADER_LEN);
        f.take(DGTX_HEADER_LEN as u64).read_to_end(&mut buf)?;
        Ok(buf)
    }
}

fn path_key(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").to_ascii_lowercase()
}

fn collect_dir_items(
    dir: &Path,
    prefix: &[String],
    out: &mut Vec<RawItem>,
    total_bytes: &mut u64,
    progress: Option<&Progress>,
) -> Result<(), Why> {
    if progress.is_some_and(Progress::is_cancelled) {
        return Err(Why::Cancelled);
    }
    if prefix.len() >= MAX_DEPTH {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)?.flatten() {
        if progress.is_some_and(Progress::is_cancelled) {
            return Err(Why::Cancelled);
        }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if meta.file_type().is_symlink() {
            continue;
        }
        let Ok(name) = entry.file_name().into_string() else { continue };
        let mut parts = prefix.to_vec();
        parts.push(name);
        if safe_rel_parts(&parts.join("/")).is_none() {
            continue;
        }
        if meta.file_type().is_dir() {
            collect_dir_items(&path, &parts, out, total_bytes, progress)?;
        } else if meta.file_type().is_file() {
            if out.len() >= MAX_PACK_FILES {
                return Err(std::io::Error::other("folder exceeds mod pack file count limit").into());
            }
            let size = meta.len();
            *total_bytes = total_bytes
                .checked_add(size)
                .filter(|&t| t <= MAX_PACK_BYTES)
                .ok_or_else(|| std::io::Error::other("folder exceeds mod pack size limit"))?;
            out.push(RawItem { parts, size, src: SourceItem::Disk(path) });
        }
    }
    Ok(())
}

/// Strips up to 4 single-folder wrappers around a mod archive or unpacked folder, stopping when
/// a standard mod root (`scripts`, `plugins`, `mods`, `textures`, `lib`) is reached.
fn strip_wrappers(items: &mut [RawItem]) {
    for _ in 0..4 {
        let Some(first_top) = items.first().and_then(|it| (it.parts.len() >= 2).then(|| it.parts[0].clone())) else {
            break;
        };
        let lower = first_top.to_ascii_lowercase();
        // (A package of VISE's is a folder with its name, and `packages` is where such ones lie.)
        if KEEP_TOP_DIRS.contains(&&*lower) || items.iter().any(|it| package_at(&it.parts).is_some_and(|folders| folders > 0)) {
            break;
        }
        if items.iter().all(|it| it.parts.len() >= 2 && it.parts[0].eq_ignore_ascii_case(&first_top)) {
            for it in items.iter_mut() {
                it.parts.remove(0);
            }
        } else {
            break;
        }
    }
}

/// The folders at the top that have something of a pack in them, by their names in small letters: the name as it is, and which files.
type Tops = BTreeMap<String, (String, HashSet<String>)>;

/// Nothing: what is a pack's lies here already, and not only in folders.
fn tops(items: &[RawItem]) -> Option<Tops> {
    let mut tops = Tops::new();
    for item in items.iter().filter(|item| is_payload(&item.parts)) {
        let top = item.parts[0].to_lowercase();
        if item.parts.len() == 1 || KEEP_TOP_DIRS.contains(&&*top) || package_at(&item.parts) == Some(2) {
            return None;
        }
        if !SKIP_DATA_DIRS.contains(&&*top) {
            let (_, files) = tops.entry(top).or_insert_with(|| (item.parts[0].clone(), HashSet::new()));
            files.insert(item.parts[1..].join("/").to_lowercase());
        }
    }
    Some(tops)
}

/// Which of them are packs by themselves: those laid out like one, and those with the same library or texture as another one (`x64\Menu.dll`, `x86\Menu.dll`).
/// Folders that only sort a pack's textures or scripts are none.
fn packs_in(tops: &Tops) -> Vec<&str> {
    let mut times: HashMap<&str, usize> = HashMap::new();
    for file in tops.values().flat_map(|(_, files)| files) {
        *times.entry(file).or_default() += 1;
    }
    let is_a_packs = |file: &String| {
        let (first, deeper) = file.split_once('/').map_or((&**file, false), |(first, _)| (first, true));
        let is_like = if deeper { first == "textures" } else { first.ends_with(".dll") || first.ends_with(".asi") };
        (deeper && PACK_DIRS.contains(&first)) || file == PACKAGE_SAYS || (is_like && times[&**file] > 1)
    };
    tops.values().filter(|(_, files)| files.iter().any(is_a_packs)).map(|(name, _)| &**name).collect()
}

/// Goes into the folder where the pack lies, past those that only wrap it and past what lies beside it (a readme, pictures). Several packs side by side, a full and
/// a small one for instance, are refused by their names: laid in together, neither would be right, and which one is wanted only the player knows.
fn find_pack(items: &mut Vec<RawItem>) -> Result<(), Why> {
    const NAMED: usize = 4;
    for _ in 0..4 {
        strip_wrappers(items);
        let Some(tops) = tops(items) else { break };
        let packs = packs_in(&tops);
        if packs.len() > 1 {
            let more = packs.len().checked_sub(NAMED).filter(|&n| n > 0).map(|n| format!("+{n}"));
            return Err(Why::Several(packs.iter().take(NAMED).map(|name| shown(name)).chain(more).collect::<Vec<_>>().join(", ")));
        }
        // (One package of VISE's beside a readme: it keeps its folder.)
        if items.iter().any(|item| package_at(&item.parts) == Some(1)) {
            break;
        }
        let Some(top) = tops.keys().next().filter(|_| tops.len() == 1) else { break };
        // (Batch files stay, to be counted: the page says how many were left out.)
        items.retain_mut(|item| {
            let inside = item.parts.len() > 1 && item.parts[0].to_lowercase() == *top;
            if inside {
                item.parts.remove(0);
            }
            inside || item.parts.last().is_some_and(|name| is_batch_name(name))
        });
    }
    Ok(())
}

/// A package of VISE's in a pack: the folders it lies in there, and the name of the one it gets in `VISE\packages`.
struct Package {
    lies: Vec<String>,
    id: String,
}

/// The packages in a pack. VISE takes one only from a folder that is called as the package calls itself; the folder in a zip is often called otherwise.
fn packages_in(items: &[RawItem], backend: &mut SourceBackend<'_>) -> Result<Vec<Package>, Why> {
    let mut all: Vec<Package> = Vec::new();
    for item in items {
        let Some(folders) = package_at(&item.parts) else { continue };
        let lies = item.parts[..folders].to_vec();
        let says = if item.size <= PACKAGE_SAYS_BYTES { backend.read_bytes(&item.src, PACKAGE_SAYS_BYTES)? } else { Vec::new() };
        let said = std::str::from_utf8(&says).ok().and_then(|says| crate::vise::text(says, "id")).filter(|id| is_a_package_id(id)).map(str::to_owned);
        let Some(id) = said.or_else(|| lies.last().filter(|name| is_a_package_id(name)).cloned()) else {
            tracing::warn!("mods: {} names no package that VISE would take", shown(&item.parts.join("/")));
            continue;
        };
        if folders == 0 {
            // (All of it is that package.)
            return Ok(vec![Package { lies, id }]);
        }
        if all.iter().any(|there| there.id.eq_ignore_ascii_case(&id)) {
            return Err(Why::Several(format!("{}, {}", shown(&id), shown(&lies.join("/")))));
        }
        all.push(Package { lies, id });
    }
    Ok(all)
}

/// Where a file lies in `VISE\packages`, if it is one of a package's.
fn in_a_package(packages: &[Package], parts: &[String]) -> Option<String> {
    packages.iter().find_map(|Package { lies, id }| {
        let is_in = parts.len() > lies.len() && lies.iter().zip(parts).all(|(one, other)| one.to_lowercase() == other.to_lowercase());
        is_in.then(|| format!("packages/{id}/{}", parts[lies.len()..].join("/")))
    })
}

/// What a file of a package's is, with its text if that was read: by the checks that hold for files outside of one, too. Nothing: it is left out.
fn of_a_package(item: &RawItem, lower_name: &str, backend: &mut SourceBackend<'_>) -> Result<Option<(FileRole, Option<Vec<u8>>)>, Why> {
    Ok(match &*ext_lower(lower_name) {
        "luau" if item.size == 0 || item.size > MAX_SCRIPT_BYTES => None,
        "luau" => Some(backend.read_bytes(&item.src, MAX_SCRIPT_BYTES)?).filter(|bytes| is_valid_script_bytes(bytes)).map(|bytes| (FileRole::Script, Some(bytes))),
        "dll" | "asi" if item.size == 0 || item.size > LARGEST => None,
        "dll" | "asi" => {
            let bytes = backend.read_bytes(&item.src, LARGEST)?;
            let role = if lower_name.ends_with(".asi") { FileRole::Plugin } else { FileRole::Asset };
            classify_library_bytes(lower_name, &bytes).is_ok().then_some((role, None))
        }
        "dgtex" => {
            // (One in a zip is looked at as it is laid in: it is unpacked only once.)
            let is_one = match &item.src {
                SourceItem::Disk(path) => is_valid_dgtex_header(&SourceBackend::read_disk_dgtex_header(path)?, item.size),
                SourceItem::Zip(_) => item.size >= DGTX_HEADER_LEN as u64,
            };
            is_one.then_some((FileRole::Texture, None))
        }
        _ => Some((FileRole::Asset, None)),
    })
}

/// Where Windows looks first for what a library asks for: beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Beside {
    Mods,
    Plugins,
}

/// A library at the top of one of the two folders, by its name in small letters, and which others Windows loads with it (`asks`) or only once it calls something
/// of theirs (`later`).
#[derive(Clone, Debug)]
struct Library {
    name: String,
    lies: Beside,
    asks: Vec<String>,
    later: Vec<String>,
}

impl Library {
    fn of(name: &str, lies: Beside, bytes: &[u8]) -> Library {
        let info = ImageInfo::parse(bytes).unwrap_or_default();
        let names = |all: &[ImportModule]| all.iter().map(|module| module.dll.to_ascii_lowercase()).collect();
        Library { name: name.to_ascii_lowercase(), lies, asks: names(&info.imports), later: names(&info.delay_imports) }
    }
}

/// The libraries for `mods` that are only there for others of the pack, and whether one of VISE's plugins is among those. Only what an import table says counts, for
/// then Windows brings the one along with the other. A name alone says nothing: a mod that asks for such a one while it runs finds it only because it is loaded.
fn helpers(all: &[Library]) -> BTreeMap<String, bool> {
    let asked: HashSet<&String> = all.iter().flat_map(|one| &one.asks).collect();
    let later: HashSet<&String> = all.iter().flat_map(|one| &one.later).collect();
    let is_one = |one: &Library| one.lies == Beside::Mods && one.name.ends_with(".dll") && asked.contains(&one.name) && !later.contains(&one.name);
    let mut found = BTreeMap::new();
    // (From those that are loaded by themselves, step by step: two that only ask for one another help nobody.)
    for side in [Beside::Mods, Beside::Plugins] {
        let begins = |one: &&Library| one.lies == side && !is_one(one) && (side == Beside::Mods || one.name.ends_with(".asi"));
        let mut open: Vec<&Library> = all.iter().filter(begins).collect();
        let mut seen: HashSet<&String> = open.iter().map(|one| &one.name).collect();
        while let Some(one) = open.pop() {
            for name in &one.asks {
                let there = |lies: Beside| all.iter().find(|other| other.lies == lies && other.name == *name);
                // (One that lies beside a plugin already is that plugin's.)
                let Some(other) = there(side).or_else(|| there(Beside::Mods)) else { continue };
                if !seen.insert(&other.name) {
                    continue;
                }
                open.push(other);
                if is_one(other) {
                    *found.entry(other.name.clone()).or_insert(false) |= side == Beside::Plugins;
                }
            }
        }
    }
    found
}

/// Marks such libraries as what they are. They stay where they are without this; what a plugin of VISE's asks for lies beside that one, too.
fn mark_helpers(files: &mut Vec<PlannedFile>, helpers: &BTreeMap<String, bool>, pack: &str) {
    let mut beside_plugins = Vec::new();
    for file in files.iter_mut().filter(|file| file.root == Root::Plain && file.role == FileRole::Plain) {
        let Some(&for_a_plugin) = helpers.get(&file.rel.to_ascii_lowercase()) else { continue };
        tracing::info!("mods: {} in {} is there for its other libraries", shown(&file.rel), shown(pack));
        file.role = FileRole::Asset;
        if for_a_plugin {
            let rel = format!("plugins/{}", file.rel);
            beside_plugins.push(PlannedFile { root: Root::Vise, rel, role: FileRole::Asset, size: file.size, src: clone_src(&file.src), cached: None });
        }
    }
    files.extend(beside_plugins);
}

/// The libraries at the top of `mods` that packs which are on have there for their others ([`mark_helpers`]), in small letters.
pub(super) fn brought_along(plain: &Path) -> HashSet<String> {
    let folder = plain.join(PACKS_DIR);
    if !is_a_folder(&folder) {
        return HashSet::new();
    }
    let Ok(read) = std::fs::read_dir(&folder) else { return HashSet::new() };
    let lists = read.flatten().filter(|item| item.file_name().to_string_lossy().to_ascii_lowercase().ends_with(MANIFEST_EXT)).map(|item| item.path());
    let packs = lists.filter(|path| is_a_file(path)).filter_map(|path| parse_manifest(&std::fs::read_to_string(path).ok()?)).filter(|pack| pack.on);
    let is_one = |file: &OwnedFile| file.root == Root::Plain && file.role == FileRole::Asset && !file.rel.contains('/') && ext_lower(&file.rel) == "dll";
    packs.flat_map(|pack| pack.files).filter(is_one).map(|file| file.rel.to_lowercase()).collect()
}

// ---- Planning ----------------------------------------------------------------------------------------------------------------------------

struct PlannedFile {
    root: Root,
    rel: String,
    role: FileRole,
    size: u64,
    src: SourceItem,
    cached: Option<Vec<u8>>,
}

struct PackPlan {
    pack_id: String,
    display_name: String,
    files: Vec<PlannedFile>,
    needs_plain: bool,
    needs_vise: bool,
    skipped_batch: usize,
    /// The packages of VISE's in it, by their folders in `VISE\packages`.
    packages: Vec<String>,
    /// VISE itself is in it.
    is_vises_own: bool,
}

/// Where a pack's textures belong. Native looks in both folders, so they lie in `mods` where that is on. If its own way with them is switched off (`native`), only
/// VISE's plugin is left to bring them, and that one looks in VISE's folder alone.
fn root_of_textures(plain_on: bool, vise_on: bool, native: bool) -> Root {
    if plain_on && (native || !vise_on) { Root::Plain } else { Root::Vise }
}

fn plan_pack(
    pack_id: String,
    display_name: String,
    mut items: Vec<RawItem>,
    backend: &mut SourceBackend<'_>,
    plain_on: bool,
    vise_on: bool,
    progress: Option<&Progress>,
) -> Result<PackPlan, Why> {
    items.retain(|it| !is_os_junk(&it.parts));
    find_pack(&mut items)?;
    let is_vises_own = is_vises_own_bundle(&items);
    let packages = packages_in(&items, backend)?;

    let mut files: Vec<PlannedFile> = Vec::new();
    let mut skipped_batch = 0usize;
    let mut saw_vise_core = false;
    let mut has_payload = false;
    let mut needs_plain = false;
    let mut needs_vise = false;
    let mut has_textures = false;

    let mut plugin_stems: HashSet<String> = HashSet::new();
    let mut script_stems: HashSet<String> = HashSet::new();
    let mut plain_stems: HashSet<String> = HashSet::new();
    let mut deferred: Vec<usize> = Vec::new();
    let mut libraries: Option<Vec<Library>> = helpers_on().then(Vec::new);

    let tex_root = root_of_textures(plain_on, vise_on, crate::system::mod_textures::is_wanted());
    let tex_prefix = if tex_root == Root::Plain {
        format!("textures/{pack_id}")
    } else {
        format!("mods/textures/{pack_id}")
    };

    // (Whoever unpacks a pack by hand gets the textures in that folder. Those beside it are to choose from, as some faces are that a mod's author has taken out again.)
    let has_a_folder_for_them = items.iter().any(|item| is_in_textures(&item.parts) && item.parts.last().is_some_and(|name| ext_lower(name) == "dgtex"));

    // Pass 1: primary payloads (scripts, plugins, libraries, textures) and blocked files.
    for (idx, item) in items.iter().enumerate() {
        if progress.is_some_and(Progress::is_cancelled) {
            return Err(Why::Cancelled);
        }
        let Some(fname) = item.parts.last() else { continue };
        let lower_name = fname.to_ascii_lowercase();
        let ext = ext_lower(&lower_name);

        if is_batch_name(&lower_name) {
            skipped_batch += 1;
            continue;
        }
        if BLOCKED_EXECUTABLES.contains(&&*ext) {
            tracing::warn!("mods: skipping executable {} inside {}", shown(&item.parts.join("/")), shown(&display_name));
            continue;
        }
        // VISE's own download: all that it runs with goes into its folder, and only there. (Taken for a mod's pack it would come without its core.)
        if is_vises_own {
            if let Some((rel, role)) = of_vises_own_bundle(&item.parts).filter(|(rel, _)| safe_rel_parts(rel).is_some() && item.size <= LARGEST) {
                files.push(PlannedFile { root: Root::Vise, rel, role, size: item.size, src: clone_src(&item.src), cached: None });
                needs_vise = true;
                has_payload = true;
                continue;
            }
            if !is_a_mods_beside_vise(&item.parts) {
                continue;
            }
        }
        if super::VISES.iter().any(|own| lower_name.starts_with(own)) {
            saw_vise_core = true;
            continue;
        }

        // A package of VISE's stays whole, in its own folder: what of it is a script or a plugin only it knows, and VISE reads it there.
        if let Some(rel) = in_a_package(&packages, &item.parts) {
            let lies = of_a_package(item, &lower_name, backend)?.filter(|_| safe_rel_parts(&rel).is_some());
            let Some((role, cached)) = lies else {
                tracing::warn!("mods: {} of a package in {} is left out: it is damaged, too large or in too deep a folder", shown(&rel), shown(&display_name));
                continue;
            };
            files.push(PlannedFile { root: Root::Vise, rel, role, size: item.size, src: clone_src(&item.src), cached });
            needs_vise = true;
            has_payload = true;
            continue;
        }

        let top = item.parts[0].to_ascii_lowercase();
        if top == "packages" && !packages.is_empty() {
            tracing::warn!("mods: {} in {} is left out: it belongs to no package", shown(&item.parts.join("/")), shown(&display_name));
            continue;
        }

        if ext == "dgtex" {
            if has_a_folder_for_them && top != "mods" && !is_in_textures(&item.parts) {
                tracing::warn!("mods: the texture {} in {} is left out: it lies beside the pack's folder for textures", shown(&item.parts.join("/")), shown(&display_name));
                continue;
            }
            // For disk sources validate the 512-byte header cheaply; for zip sources defer
            // validation to the single streaming pass in `install_plan` so large textures are
            // never inflated twice.
            match &item.src {
                SourceItem::Disk(path) => {
                    let header = SourceBackend::read_disk_dgtex_header(path)?;
                    if !is_valid_dgtex_header(&header, item.size) {
                        tracing::warn!("mods: skipping invalid .dgtex {} in {}", shown(&item.parts.join("/")), shown(&display_name));
                        continue;
                    }
                }
                SourceItem::Zip(_) => {
                    if item.size < DGTX_HEADER_LEN as u64 {
                        tracing::warn!("mods: skipping truncated .dgtex {} in {}", shown(&item.parts.join("/")), shown(&display_name));
                        continue;
                    }
                }
            }
            let rel_parts: &[String] = if item.parts.len() >= 3
                && item.parts[0].eq_ignore_ascii_case("mods")
                && item.parts[1].eq_ignore_ascii_case("textures")
            {
                &item.parts[2..]
            } else if item.parts.len() >= 2 && item.parts[0].eq_ignore_ascii_case("textures") {
                &item.parts[1..]
            } else {
                &item.parts[..]
            };
            let rel = format!("{tex_prefix}/{}", rel_parts.join("/"));
            if safe_rel_parts(&rel).is_none() {
                continue;
            }
            // Stream textures one at a time during install so large texture packs do not stay in RAM.
            files.push(PlannedFile { root: tex_root, rel, role: FileRole::Texture, size: item.size, src: clone_src(&item.src), cached: None });
            has_textures = true;
            has_payload = true;
            if tex_root == Root::Plain {
                needs_plain = true;
            } else {
                needs_vise = true;
            }
            continue;
        }

        if ext == "luau" {
            if item.size == 0 || item.size > MAX_SCRIPT_BYTES {
                tracing::warn!("mods: skipping oversized or empty .luau {} in {}", shown(&item.parts.join("/")), shown(&display_name));
                continue;
            }
            let bytes = backend.read_bytes(&item.src, MAX_SCRIPT_BYTES)?;
            if !is_valid_script_bytes(&bytes) {
                tracing::warn!("mods: skipping invalid .luau {} in {}", shown(&item.parts.join("/")), shown(&display_name));
                continue;
            }
            let rel = if top == "scripts" && item.parts.len() >= 2 {
                if item.parts.len() == 2 {
                    script_stems.insert(stem_lower(fname));
                }
                format!("scripts/{}", item.parts[1..].join("/"))
            } else if top == "lib" && item.parts.len() >= 2 {
                format!("scripts/lib/{}", item.parts[1..].join("/"))
            } else {
                if item.parts.len() == 1 {
                    script_stems.insert(stem_lower(fname));
                }
                format!("scripts/{}", item.parts.join("/"))
            };
            if safe_rel_parts(&rel).is_none() {
                continue;
            }
            let is_top_script = rel.starts_with("scripts/") && !rel["scripts/".len()..].contains('/');
            let role = if is_top_script { FileRole::Script } else { FileRole::Asset };
            files.push(PlannedFile { root: Root::Vise, rel, role, size: item.size, src: clone_src(&item.src), cached: Some(bytes) });
            needs_vise = true;
            has_payload = true;
            continue;
        }

        if ext == "dll" || ext == "asi" {
            if item.size == 0 || item.size > LARGEST {
                tracing::warn!("mods: skipping oversized library {} in {}", shown(&item.parts.join("/")), shown(&display_name));
                continue;
            }
            let bytes = backend.read_bytes(&item.src, LARGEST)?;
            match classify_library_bytes(&lower_name, &bytes) {
                Err(Why::Vises) => {
                    saw_vise_core = true;
                    continue;
                }
                Err(_) => {
                    tracing::warn!("mods: skipping invalid library {} in {}", shown(&item.parts.join("/")), shown(&display_name));
                    continue;
                }
                Ok(Kind::Plugin) => {
                    let rest: Vec<String> = if top == "plugins" && item.parts.len() >= 2 {
                        item.parts[1..].to_vec()
                    } else {
                        vec![fname.clone()]
                    };
                    let mut last = rest.last().cloned().unwrap_or_default();
                    if last.to_ascii_lowercase().ends_with(".dll") {
                        let stem_len = last.len() - 4;
                        last.truncate(stem_len);
                        last.push_str(".asi");
                    }
                    let mut rel_parts = rest;
                    if let Some(slot) = rel_parts.last_mut() {
                        *slot = last;
                    }
                    let rel = format!("plugins/{}", rel_parts.join("/"));
                    if safe_rel_parts(&rel).is_none() {
                        continue;
                    }
                    if rel_parts.len() == 1 {
                        plugin_stems.insert(stem_lower(&rel_parts[0]));
                        if let Some(all) = &mut libraries {
                            all.push(Library::of(&rel_parts[0], Beside::Plugins, &bytes));
                        }
                    }
                    files.push(PlannedFile { root: Root::Vise, rel, role: FileRole::Plugin, size: item.size, src: clone_src(&item.src), cached: None });
                    needs_vise = true;
                    has_payload = true;
                }
                Ok(Kind::Plain) => {
                    if top == "plugins" && item.parts.len() >= 2 {
                        let rest = &item.parts[1..];
                        let rel = format!("plugins/{}", rest.join("/"));
                        if safe_rel_parts(&rel).is_none() {
                            continue;
                        }
                        if rest.len() == 1 && let Some(all) = &mut libraries {
                            all.push(Library::of(&lower_name, Beside::Plugins, &bytes));
                        }
                        let is_top_asi = rest.len() == 1 && ext == "asi";
                        if is_top_asi {
                            plugin_stems.insert(stem_lower(fname));
                            has_payload = true;
                        }
                        let role = if is_top_asi { FileRole::Plugin } else { FileRole::Asset };
                        files.push(PlannedFile { root: Root::Vise, rel, role, size: item.size, src: clone_src(&item.src), cached: None });
                        needs_vise = true;
                    } else {
                        let rest: &[String] = if top == "mods" && item.parts.len() >= 2 {
                            &item.parts[1..]
                        } else {
                            &item.parts[..]
                        };
                        let rel = rest.join("/");
                        if safe_rel_parts(&rel).is_none() {
                            continue;
                        }
                        let is_top = rest.len() == 1;
                        if is_top {
                            plain_stems.insert(stem_lower(fname));
                            if let Some(all) = &mut libraries {
                                all.push(Library::of(&lower_name, Beside::Mods, &bytes));
                            }
                        }
                        let role = if is_top { FileRole::Plain } else { FileRole::Asset };
                        files.push(PlannedFile { root: Root::Plain, rel, role, size: item.size, src: clone_src(&item.src), cached: None });
                        needs_plain = true;
                        has_payload = true;
                    }
                }
                Ok(Kind::Script | Kind::Pack) => {}
            }
            continue;
        }

        deferred.push(idx);
    }

    if let Some(all) = &libraries {
        mark_helpers(&mut files, &helpers(all), &display_name);
    }

    // Pass 2: companion configs and non-executable asset/data files.
    for idx in deferred {
        let item = &items[idx];
        let Some(fname) = item.parts.last() else { continue };
        let top = item.parts[0].to_ascii_lowercase();
        let ext = ext_lower(fname);
        let stem = stem_lower(fname);

        let routed: Option<(Root, String)> = if top == "scripts" && item.parts.len() >= 2 {
            needs_vise = true;
            Some((Root::Vise, format!("scripts/{}", item.parts[1..].join("/"))))
        } else if top == "lib" && item.parts.len() >= 2 {
            needs_vise = true;
            Some((Root::Vise, format!("scripts/lib/{}", item.parts[1..].join("/"))))
        } else if top == "plugins" && item.parts.len() >= 2 {
            needs_vise = true;
            Some((Root::Vise, format!("plugins/{}", item.parts[1..].join("/"))))
        } else if top == "mods" && item.parts.len() >= 2 {
            if item.parts[1].eq_ignore_ascii_case("textures") {
                None
            } else if is_in_vises_mods(&item.parts) {
                // (Notes beside the files are none: VISE passes them over in `stream`.)
                if item.parts[1].eq_ignore_ascii_case("stream") && ["txt", "md", "ini"].contains(&&*ext) {
                    None
                } else {
                    needs_vise = true;
                    has_payload = true;
                    Some((Root::Vise, format!("mods/{}", item.parts[1..].join("/"))))
                }
            } else {
                needs_plain = true;
                Some((Root::Plain, item.parts[1..].join("/")))
            }
        } else if item.parts.len() == 1 {
            if COMPANIONS.contains(&&*ext) {
                if plugin_stems.contains(&stem) {
                    Some((Root::Vise, format!("plugins/{fname}")))
                } else if script_stems.contains(&stem) {
                    Some((Root::Vise, format!("scripts/{fname}")))
                } else if plain_stems.contains(&stem) {
                    Some((Root::Plain, fname.clone()))
                } else {
                    None
                }
            } else {
                None
            }
        } else if plugin_stems.contains(&top) {
            Some((Root::Vise, format!("plugins/{}", item.parts.join("/"))))
        } else if script_stems.contains(&top) {
            Some((Root::Vise, format!("scripts/{}", item.parts.join("/"))))
        } else if plain_stems.contains(&top) {
            Some((Root::Plain, item.parts.join("/")))
        } else if !plain_stems.is_empty() && !SKIP_DATA_DIRS.contains(&&*top) && top != "textures" {
            Some((Root::Plain, item.parts.join("/")))
        } else {
            None
        };

        if let Some((root, rel)) = routed
            && safe_rel_parts(&rel).is_some()
        {
            files.push(PlannedFile { root, rel, role: FileRole::Asset, size: item.size, src: clone_src(&item.src), cached: None });
        }
    }

    // Deduplicate destinations case-insensitively (full Unicode for NTFS) while preserving order.
    let mut seen_dests = HashSet::new();
    files.retain(|f| seen_dests.insert((f.root, f.rel.to_lowercase())));

    if !has_payload {
        if saw_vise_core {
            return Err(Why::Vises);
        }
        if skipped_batch > 0 {
            return Err(Why::Batch);
        }
        return Err(Why::EmptyPack);
    }
    if needs_vise && !vise_on {
        return Err(Why::ViseOff);
    }
    if needs_plain && !plain_on {
        return Err(Why::PlainOff);
    }
    if has_textures && !plain_on && !vise_on {
        return Err(Why::PlainOff);
    }

    Ok(PackPlan {
        pack_id,
        display_name,
        files,
        needs_plain,
        needs_vise,
        skipped_batch,
        packages: packages.into_iter().map(|package| package.id).collect(),
        is_vises_own,
    })
}

fn clone_src(src: &SourceItem) -> SourceItem {
    match src {
        SourceItem::Disk(p) => SourceItem::Disk(p.clone()),
        SourceItem::Zip(i) => SourceItem::Zip(*i),
    }
}

// ---- Installing a pack -------------------------------------------------------------------------------------------------------------------

fn whole_bytes(bytes: &[u8], to: &Path) -> std::io::Result<()> {
    let mut new = to.as_os_str().to_owned();
    new.push(".new");
    let new = PathBuf::from(new);
    let done = std::fs::write(&new, bytes).and_then(|()| std::fs::rename(&new, to));
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        // Cross-device fallback (ERROR_NOT_SAME_DEVICE = 17 on Windows).
        Err(err) if err.raw_os_error() == Some(17) => {
            whole(from, to)?;
            std::fs::remove_file(from)
        }
        Err(err) => Err(err),
    }
}

fn manifest_path(root: &Path, pack_id: &str) -> PathBuf {
    root.join(PACKS_DIR).join(format!("{pack_id}{MANIFEST_EXT}"))
}

fn staging_path(root: &Path, pack_id: &str) -> PathBuf {
    root.join(PACKS_DIR).join(format!("{pack_id}{STAGING_EXT}"))
}

fn stash_root(root: &Path, pack_id: &str) -> PathBuf {
    root.join(PACKS_DIR).join(format!("{pack_id}{STASH_EXT}"))
}

fn existing_ancestor(path: &Path) -> Option<PathBuf> {
    let mut cur = Some(path);
    while let Some(p) = cur {
        if p.exists() {
            return Some(p.to_path_buf());
        }
        cur = p.parent();
    }
    None
}

fn free_disk_bytes(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let target = existing_ancestor(path)?;
    let wide: Vec<u16> = target.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    // SAFETY: NUL-terminated wide path and writable u64 out-pointer.
    (unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) } != 0).then_some(free)
}

fn volume_key(path: &Path) -> Option<String> {
    let anchor = existing_ancestor(path)?;
    let canon = std::fs::canonicalize(&anchor).unwrap_or(anchor);
    let text = canon.to_string_lossy();
    let stripped = text.strip_prefix(r"\\?\").unwrap_or(&text);
    stripped.get(..2).filter(|p| p.as_bytes().get(1) == Some(&b':')).map(str::to_ascii_uppercase)
}

/// Checks that each destination volume has at least `needed + MIN_FREE_HEADROOM` (2 GiB) free.
fn check_disk_space_with(
    plain: Option<(&Path, u64)>,
    vise: Option<(&Path, u64)>,
    mut free_of: impl FnMut(&Path) -> Option<u64>,
) -> Result<(), Why> {
    let plain = plain.filter(|&(_, bytes)| bytes > 0);
    let vise = vise.filter(|&(_, bytes)| bytes > 0);
    if let (Some((p_dir, p_bytes)), Some((v_dir, v_bytes))) = (plain, vise)
        && volume_key(p_dir).is_some()
        && volume_key(p_dir) == volume_key(v_dir)
    {
        let needed = p_bytes.saturating_add(v_bytes).saturating_add(MIN_FREE_HEADROOM);
        if let Some(free) = free_of(p_dir)
            && free < needed
        {
            return Err(Why::NoSpace);
        }
        return Ok(());
    }
    for (dir, bytes) in plain.into_iter().chain(vise) {
        let needed = bytes.saturating_add(MIN_FREE_HEADROOM);
        if let Some(free) = free_of(dir)
            && free < needed
        {
            return Err(Why::NoSpace);
        }
    }
    Ok(())
}

fn new_temp_path(path: &Path) -> PathBuf {
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    PathBuf::from(new)
}

fn parse_staging(text: &str) -> Option<(String, Vec<OwnedFile>)> {
    let mut lines = text.lines();
    if lines.next()?.trim() != MANIFEST_VERSION {
        return None;
    }
    let mut name = String::new();
    let mut files = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else { continue };
        match key {
            "name" => name = val.to_owned(),
            "file" => {
                let mut parts = val.splitn(3, '|');
                let (Some(r), Some(rel), Some(role)) = (parts.next(), parts.next(), parts.next()) else { continue };
                let (Some(root), Some(role)) = (Root::from_tag(r), FileRole::from_tag(role)) else { continue };
                if safe_rel_parts(rel).is_some() {
                    files.push(OwnedFile { root, rel: rel.to_owned(), role });
                }
            }
            _ => {}
        }
    }
    (!name.is_empty()).then_some((name, files))
}

/// Whether a file came into being while the list `stage` was written. One that did not is the player's, who may have unpacked the same pack by hand after an install
/// that broke off: that one stays. (Where Windows says nothing of either, it stays too.)
fn made_with(stage: &Path) -> impl Fn(&Path) -> bool + use<> {
    /// (Drives of other kinds keep these times by two seconds.)
    const ABOUT: std::time::Duration = std::time::Duration::from_secs(10);
    let span = std::fs::metadata(stage).and_then(|about| Ok((about.created()?, about.modified()?))).ok();
    move |file: &Path| {
        let made = std::fs::metadata(file).and_then(|about| about.created()).ok();
        span.zip(made).is_some_and(|((from, to), made)| made + ABOUT >= from && made <= to + ABOUT)
    }
}

/// Runs [`cleanup_unfinished`] once per process when no background pack job is in flight.
pub(super) fn cleanup_unfinished_once(plain: Option<&Path>, vise: Option<&Path>) {
    if !job_in_flight() && !CLEANED_ONCE.swap(true, Ordering::AcqRel) {
        let _ = cleanup_unfinished(plain, vise);
    }
}

/// Cleans up any interrupted pack install (`.packs\<id>.staging`) left behind by a killed or
/// crashed process, removing only files recorded in the staging journal and never touching a
/// player's own files.
pub(super) fn cleanup_unfinished(plain: Option<&Path>, vise: Option<&Path>) -> Vec<String> {
    let mut cleaned = Vec::new();
    if job_in_flight() {
        return cleaned;
    }
    let root_for = |root: Root| -> Option<&Path> {
        match root {
            Root::Plain => plain,
            Root::Vise => vise,
        }
    };
    for root in [plain, vise].into_iter().flatten() {
        let dir = root.join(PACKS_DIR);
        if !is_a_folder(&dir) {
            continue;
        }
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        for item in read.flatten() {
            let path = item.path();
            let Ok(fname) = item.file_name().into_string() else { continue };
            let lower = fname.to_ascii_lowercase();
            if !lower.ends_with(STAGING_EXT) || !is_a_file(&path) {
                continue;
            }
            let pack_id = &fname[..fname.len() - STAGING_EXT.len()];
            // If the final manifest already landed before the crash, only drop the leftover journal.
            if is_a_file(&manifest_path(root, pack_id)) {
                let _ = std::fs::remove_file(&path);
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                let _ = std::fs::remove_file(&path);
                continue;
            };
            if let Some((name, files)) = parse_staging(&text) {
                // (Some of it lies in a folder nobody looks into at this start: the list waits for one that does.)
                if files.iter().any(|f| root_for(f.root).is_none()) {
                    continue;
                }
                let ours = made_with(&path);
                let mut removed = 0usize;
                for f in files.into_iter().rev() {
                    let Some(root_dir) = root_for(f.root) else { continue };
                    let dst = rel_to_path(root_dir, &f.rel);
                    let tmp = new_temp_path(&dst);
                    if is_a_file(&tmp) {
                        let _ = std::fs::remove_file(&tmp);
                    }
                    if is_a_file(&dst) && ours(&dst) && std::fs::remove_file(&dst).is_ok() {
                        removed += 1;
                    }
                    prune_empty_dirs(&dst, root_dir);
                }
                let shown_name = shown(&name);
                tracing::warn!(
                    "mods: cleaned up unfinished pack {shown_name} from an earlier interrupted run ({removed} file(s) removed)"
                );
                cleaned.push(shown_name.clone());
                CLEANED_NAMES.lock().unwrap_or_else(|e| e.into_inner()).push(shown_name);
            }
            let _ = std::fs::remove_file(&path);
        }
    }
    cleaned
}

fn pack_exists(pack_id: &str, plain: Option<&Path>, vise: Option<&Path>) -> bool {
    let lower = format!("{pack_id}{MANIFEST_EXT}").to_lowercase();
    for dir in [plain, vise].into_iter().flatten() {
        let packs = dir.join(PACKS_DIR);
        if let Ok(entries) = std::fs::read_dir(&packs)
            && entries
                .flatten()
                .any(|e| e.file_name().to_string_lossy().to_lowercase() == lower)
        {
            return true;
        }
    }
    false
}

fn format_manifest(m: &Manifest) -> String {
    let mut out = String::new();
    out.push_str(MANIFEST_VERSION);
    out.push('\n');
    out.push_str("name=");
    out.push_str(&m.name.replace(['\r', '\n'], " "));
    out.push('\n');
    out.push_str("state=");
    out.push_str(if m.on { "on" } else { "off" });
    out.push('\n');
    out.push_str("needs_vise=");
    out.push_str(if m.needs_vise { "1" } else { "0" });
    out.push('\n');
    out.push_str(&format!("skipped_batch={}\n", m.skipped_batch));
    for f in &m.files {
        out.push_str("file=");
        out.push_str(f.root.tag());
        out.push('|');
        out.push_str(&f.rel);
        out.push('|');
        out.push_str(f.role.tag());
        out.push('\n');
    }
    out
}

fn parse_manifest(text: &str) -> Option<Manifest> {
    let mut lines = text.lines();
    if lines.next()?.trim() != MANIFEST_VERSION {
        return None;
    }
    let mut name = String::new();
    let mut on = true;
    let mut needs_vise = false;
    let mut skipped_batch = 0usize;
    let mut files = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let (key, val) = line.split_once('=')?;
        match key {
            "name" => name = val.to_owned(),
            "state" => {
                on = match val {
                    "on" => true,
                    "off" => false,
                    _ => return None,
                };
            }
            "needs_vise" => needs_vise = val == "1",
            "skipped_batch" => skipped_batch = val.parse().ok()?,
            "file" => {
                let mut parts = val.splitn(3, '|');
                let root = Root::from_tag(parts.next()?)?;
                let rel = parts.next()?;
                let role = FileRole::from_tag(parts.next()?)?;
                if safe_rel_parts(rel).is_none() {
                    return None;
                }
                files.push(OwnedFile { root, rel: rel.to_owned(), role });
            }
            _ => {}
        }
    }
    if name.is_empty() {
        return None;
    }
    Some(Manifest { name, on, needs_vise, skipped_batch, files })
}

fn is_protected_dir(dir: &Path, root: &Path) -> bool {
    let protected = [
        root.to_path_buf(),
        root.join("scripts"),
        root.join("scripts").join("lib"),
        root.join("plugins"),
        root.join("packages"),
        root.join("textures"),
        root.join("mods"),
        root.join("mods").join("textures"),
        root.join("mods").join("stream"),
        root.join(PACKS_DIR),
    ];
    protected.iter().any(|p| p == dir)
}

/// Removes empty ancestor directories of `file` up to `stop_root`, never removing protected roots
/// or any directory that still contains another file.
fn prune_empty_dirs(file: &Path, stop_root: &Path) {
    let mut cur = file.parent();
    while let Some(dir) = cur {
        if !dir.starts_with(stop_root) || is_protected_dir(dir, stop_root) {
            break;
        }
        if std::fs::remove_dir(dir).is_err() {
            break;
        }
        cur = dir.parent();
    }
}

/// Whether a package lies there, or something that is no folder. (What one that was removed has left behind, a plugin's log or the player's notes, is no package.)
fn is_taken(path: &Path) -> bool {
    let what = if is_a_folder(path) { path.join(PACKAGE_SAYS) } else { path.to_path_buf() };
    std::fs::symlink_metadata(what).is_ok()
}

/// Whether a file that is there already has the same in it as the pack's. (One too large to be read whole is not called another one.)
fn is_the_same(there: &Path, item: &PlannedFile, backend: &mut SourceBackend<'_>) -> bool {
    let Ok(about) = std::fs::symlink_metadata(there) else { return true };
    if !about.file_type().is_file() || about.len() != item.size {
        return false;
    }
    if item.size > LARGEST {
        return true;
    }
    let Ok(theirs) = std::fs::read(there) else { return true };
    match &item.cached {
        Some(ours) => *ours == theirs,
        None => backend.read_bytes(&item.src, LARGEST).map_or(true, |ours| ours == theirs),
    }
}

fn install_plan(
    plan: PackPlan,
    backend: &mut SourceBackend<'_>,
    plain: Option<&Path>,
    vise: Option<&Path>,
    progress: Option<&Progress>,
) -> Result<Added, Why> {
    if pack_exists(&plan.pack_id, plain, vise) {
        return Err(Why::Taken);
    }
    // (Of two versions of one package laid into each other neither would be left.)
    if let Some(id) = plan.packages.iter().find(|id| vise.is_some_and(|vise| is_taken(&vise.join("packages").join(id)))) {
        tracing::warn!("mods: {} has VISE's package {id}, and that one is there already", shown(&plan.display_name));
        return Err(Why::Taken);
    }
    // (Nor of two versions of VISE: what is there would stay, and only what it lacks would come. Its core or one of its plugins, on or off, is enough.)
    if plan.is_vises_own
        && let Some(vise) = vise
        && let Some(part) = plan.files.iter().filter(|file| file.root == Root::Vise && file.role == FileRole::Plugin).find(|file| {
            [file.rel.clone(), format!("{}{}", file.rel, super::OFF)].iter().any(|rel| std::fs::symlink_metadata(rel_to_path(vise, rel)).is_ok())
        })
    {
        tracing::warn!("mods: {} has VISE itself, and {} of one is there already: remove that one first", shown(&plan.display_name), shown(&part.rel));
        return Err(Why::Taken);
    }
    let manifest_root = if plan.needs_plain {
        plain.ok_or(Why::PlainOff)?
    } else {
        vise.ok_or(Why::ViseOff)?
    };
    let resolve_root = |root: Root| -> Result<&Path, Why> {
        match root {
            Root::Plain => plain.ok_or(Why::PlainOff),
            Root::Vise => vise.ok_or(Why::ViseOff),
        }
    };

    // Pre-flight disk space check: require the pack's unpacked bytes plus 2 GiB free before writing.
    let (mut plain_bytes, mut vise_bytes) = (0u64, 0u64);
    for item in &plan.files {
        let root_dir = resolve_root(item.root)?;
        let dst = rel_to_path(root_dir, &item.rel);
        let mut off_name = dst.as_os_str().to_owned();
        off_name.push(super::OFF);
        if std::fs::symlink_metadata(&dst).is_ok() || std::fs::symlink_metadata(PathBuf::from(off_name)).is_ok() {
            continue;
        }
        match item.root {
            Root::Plain => plain_bytes = plain_bytes.saturating_add(item.size),
            Root::Vise => vise_bytes = vise_bytes.saturating_add(item.size),
        }
    }
    check_disk_space_with(
        plain.map(|p| (p, plain_bytes)),
        vise.map(|v| (v, vise_bytes)),
        free_disk_bytes,
    )?;

    if progress.is_some_and(Progress::is_cancelled) {
        return Err(Why::Cancelled);
    }

    let manifest_dir = manifest_root.join(PACKS_DIR);
    made(&manifest_dir)?;
    let stage = staging_path(manifest_root, &plan.pack_id);
    if std::fs::symlink_metadata(&stage).is_ok() {
        return Err(Why::Taken);
    }
    let mut stage_file = OpenOptions::new().write(true).create_new(true).open(&stage)?;
    let stage_header = format!("{MANIFEST_VERSION}\nname={}\n", plan.display_name.replace(['\r', '\n'], " "));
    if let Err(why) = stage_file.write_all(stage_header.as_bytes()).and_then(|()| stage_file.flush()) {
        drop(stage_file);
        let _ = std::fs::remove_file(&stage);
        return Err(why.into());
    }

    if let Some(p) = progress {
        p.set_total(plan.files.len());
    }

    let mut written: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut owned: Vec<OwnedFile> = Vec::new();
    let mut kept = false;
    let mut others: Vec<String> = Vec::new();

    let result: Result<(), Why> = (|| {
        for item in &plan.files {
            if progress.is_some_and(Progress::is_cancelled) {
                return Err(Why::Cancelled);
            }
            let root_dir = resolve_root(item.root)?;
            let dst = rel_to_path(root_dir, &item.rel);
            let mut off_name = dst.as_os_str().to_owned();
            off_name.push(super::OFF);
            let dst_off = PathBuf::from(off_name);
            // Never overwrite an existing file (on or .off), and never claim ownership of it.
            if std::fs::symlink_metadata(&dst).is_ok() || std::fs::symlink_metadata(&dst_off).is_ok() {
                kept = true;
                // (Settings are the player's, and meant to be another's than the pack's. All else the pack was made for as it has it.)
                let there = if std::fs::symlink_metadata(&dst).is_ok() { &dst } else { &dst_off };
                if !COMPANIONS.contains(&&*ext_lower(&item.rel)) && !is_the_same(there, item, backend) {
                    tracing::warn!("mods: {} of {} is there already in another version, and that one stays", shown(&item.rel), shown(&plan.display_name));
                    // (Without its first folder, which says nothing here: `lib/ui_kit.luau`.)
                    others.push(item.rel.split_once('/').map_or(&*item.rel, |(_, rest)| rest).to_owned());
                }
                if let Some(p) = progress {
                    p.inc();
                }
                continue;
            }
            // (What is written has this name first. A file that has it already is the player's.)
            if std::fs::symlink_metadata(new_temp_path(&dst)).is_ok() {
                tracing::warn!("mods: {}.new is there already, and {} would be written over it", shown(&item.rel), shown(&plan.display_name));
                return Err(Why::Taken);
            }
            // For zip .dgtex entries, inflate once and validate the 512-byte DGTX header before writing.
            let zip_bytes = match (&item.cached, &item.src) {
                (None, SourceItem::Zip(_)) => {
                    let bytes = backend.read_bytes(&item.src, MAX_ZIP_ENTRY)?;
                    if item.role == FileRole::Texture && !is_valid_dgtex_header(&bytes, bytes.len() as u64) {
                        tracing::warn!("mods: skipping invalid .dgtex {} in {}", shown(&item.rel), shown(&plan.display_name));
                        if let Some(p) = progress {
                            p.inc();
                        }
                        continue;
                    }
                    Some(bytes)
                }
                _ => None,
            };
            if progress.is_some_and(Progress::is_cancelled) {
                return Err(Why::Cancelled);
            }
            // Record in the crash-recovery journal BEFORE creating the destination file.
            let line = format!("file={}|{}|{}\n", item.root.tag(), item.rel, item.role.tag());
            stage_file.write_all(line.as_bytes())?;
            stage_file.flush()?;
            if let Some(parent) = dst.parent() {
                made(parent)?;
            }
            // Register before writing so a mid-file failure (e.g. disk full) still removes any temp file and empty dir.
            written.push((dst.clone(), root_dir.to_path_buf()));
            match (&item.cached, &zip_bytes, &item.src) {
                (Some(bytes), _, _) | (_, Some(bytes), _) => whole_bytes(bytes, &dst)?,
                (None, None, SourceItem::Disk(src_path)) => whole(src_path, &dst)?,
                (None, None, SourceItem::Zip(_)) => return Err(Why::BadZip),
            }
            owned.push(OwnedFile { root: item.root, rel: item.rel.clone(), role: item.role });
            if let Some(p) = progress {
                p.inc();
            }
        }
        Ok(())
    })();

    drop(stage_file);

    if let Err(why) = result {
        for (path, root_dir) in written.into_iter().rev() {
            let _ = std::fs::remove_file(new_temp_path(&path));
            let _ = std::fs::remove_file(&path);
            prune_empty_dirs(&path, &root_dir);
        }
        let _ = std::fs::remove_file(&stage);
        return Err(why);
    }

    if owned.is_empty() {
        let _ = std::fs::remove_file(&stage);
        return Err(if kept { Why::Taken } else { Why::EmptyPack });
    }

    if progress.is_some_and(Progress::is_cancelled) {
        for (path, root_dir) in written.into_iter().rev() {
            let _ = std::fs::remove_file(&path);
            prune_empty_dirs(&path, &root_dir);
        }
        let _ = std::fs::remove_file(&stage);
        return Err(Why::Cancelled);
    }

    let manifest = Manifest {
        name: plan.display_name.clone(),
        on: true,
        needs_vise: plan.needs_vise,
        skipped_batch: plan.skipped_batch,
        files: owned,
    };
    let mpath = manifest_path(manifest_root, &plan.pack_id);
    if let Err(why) = whole_bytes(format_manifest(&manifest).as_bytes(), &mpath) {
        for (path, root_dir) in written.into_iter().rev() {
            let _ = std::fs::remove_file(&path);
            prune_empty_dirs(&path, &root_dir);
        }
        let _ = std::fs::remove_file(&stage);
        return Err(why.into());
    }
    let _ = std::fs::remove_file(&stage);

    if plan.skipped_batch > 0 {
        tracing::warn!(
            "mods: skipped {} .cmd/.bat file(s) in {} (batch files are never run)",
            plan.skipped_batch,
            shown(&plan.display_name)
        );
    }
    tracing::info!(
        "mods: added pack {} ({} file(s), vise={}, kept_existing={})",
        shown(&plan.display_name),
        manifest.files.len(),
        plan.needs_vise,
        kept
    );

    Ok(Added {
        name: plan.display_name,
        kind: Kind::Pack,
        kept,
        others,
        needs_vise: plan.needs_vise,
        skipped_batch: plan.skipped_batch,
    })
}

pub(super) fn add_zip(source: &Path, plain: Option<&Path>, vise: Option<&Path>, progress: Option<&Progress>) -> Result<Added, Why> {
    if !is_a_file(source) {
        return Err(Why::Gone);
    }
    let stem = source.file_stem().and_then(|s| s.to_str()).ok_or(Why::Name)?;
    let pack_id = clean_stem(stem).ok_or(Why::Name)?;
    let display_name = pack_id.clone();

    let mut file = File::open(source)?;
    let archive = ZipArchive::open(&mut file).map_err(|why| {
        tracing::warn!("mods: refused zip {}: {why}", shown(stem));
        Why::BadZip
    })?;

    let items: Vec<RawItem> = archive
        .entries
        .iter()
        .enumerate()
        .map(|(i, e)| RawItem { parts: e.parts.clone(), size: e.size, src: SourceItem::Zip(i) })
        .collect();
    let mut backend = SourceBackend::Zip(&archive, &mut file);
    let plan = plan_pack(pack_id, display_name, items, &mut backend, plain.is_some(), vise.is_some(), progress)?;
    install_plan(plan, &mut backend, plain, vise, progress)
}

pub(super) fn add_dir(source: &Path, plain: Option<&Path>, vise: Option<&Path>, progress: Option<&Progress>) -> Result<Added, Why> {
    if !is_a_folder(source) {
        return Err(Why::Gone);
    }
    // Refuse copying a mods/VISE folder into itself.
    if let Ok(src_canon) = std::fs::canonicalize(source) {
        for target in [plain, vise].into_iter().flatten() {
            if let Ok(dst_canon) = std::fs::canonicalize(target)
                && dst_canon.starts_with(&src_canon)
            {
                return Err(Why::Taken);
            }
        }
    }
    let folder_name = source.file_name().and_then(|s| s.to_str()).ok_or(Why::Name)?;
    let pack_id = clean_stem(folder_name).ok_or(Why::Name)?;
    let display_name = pack_id.clone();

    let mut items = Vec::new();
    let mut total_bytes = 0u64;
    collect_dir_items(source, &[], &mut items, &mut total_bytes, progress)?;
    let mut backend = SourceBackend::Disk;
    let plan = plan_pack(pack_id, display_name, items, &mut backend, plain.is_some(), vise.is_some(), progress)?;
    install_plan(plan, &mut backend, plain, vise, progress)
}

// ---- Listing, switching, and removing packs ----------------------------------------------------------------------------------------------

fn pack_is_loaded(manifest: &Manifest, vise: Option<&Path>) -> bool {
    let loaded_plain = here().plain.clone();
    let luau_loaded = vise_runs() && vise.is_some_and(|v| is_loaded(&v.join("plugins").join("vise-luau.asi")));
    manifest.files.iter().any(|f| match f.role {
        FileRole::Plain => {
            let fname = f.rel.rsplit('/').next().unwrap_or(&f.rel);
            loaded_plain.iter().any(|there| there.eq_ignore_ascii_case(fname))
        }
        FileRole::Plugin => vise.is_some_and(|v| is_loaded(&rel_to_path(v, &f.rel))),
        FileRole::Script => manifest.on && luau_loaded,
        FileRole::Texture => {
            let root = if f.root == Root::Plain { super::folder() } else { vise.map(Path::to_path_buf) };
            root.is_some_and(|root| crate::system::mod_textures::is_used(&rel_to_path(&root, &f.rel)))
        }
        FileRole::Asset => false,
    })
}

/// Lists all installed packs from `plain\.packs` and `vise\.packs`, along with the set of
/// lowercased absolute paths of top-level loose files owned by those packs so they are hidden
/// from the individual loose-file list.
pub(super) fn list(plain: Option<&Path>, vise: Option<&Path>) -> (Vec<Entry>, HashSet<String>) {
    let mut entries = Vec::new();
    let mut owned_paths = HashSet::new();
    let mut seen_ids = HashSet::new();

    for root in [plain, vise].into_iter().flatten() {
        let dir = root.join(PACKS_DIR);
        if !is_a_folder(&dir) {
            continue;
        }
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        for item in read.flatten() {
            let path = item.path();
            let Ok(fname) = item.file_name().into_string() else { continue };
            let lower = fname.to_ascii_lowercase();
            // Hide files being written by an in-flight staging job so no partial loose entry flashes in F1.
            if lower.ends_with(STAGING_EXT) && is_a_file(&path) {
                if let Ok(text) = std::fs::read_to_string(&path)
                    && let Some((_, files)) = parse_staging(&text)
                {
                    for f in files {
                        let target_root = match f.root {
                            Root::Plain => plain,
                            Root::Vise => vise,
                        };
                        if let Some(target_root) = target_root {
                            owned_paths.insert(path_key(&rel_to_path(target_root, &f.rel)));
                        }
                    }
                }
                continue;
            }
            if !lower.ends_with(MANIFEST_EXT) || !is_a_file(&path) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let Some(manifest) = parse_manifest(&text) else { continue };
            if !seen_ids.insert(manifest.name.to_ascii_lowercase()) {
                continue;
            }
            // (Of one that is off nothing lies there: a file of that name is the player's, and is shown.)
            for f in manifest.files.iter().filter(|_| manifest.on) {
                let target_root = match f.root {
                    Root::Plain => plain,
                    Root::Vise => vise,
                };
                if let Some(target_root) = target_root {
                    let full = rel_to_path(target_root, &f.rel);
                    owned_paths.insert(path_key(&full));
                }
            }
            let loaded = pack_is_loaded(&manifest, vise);
            entries.push(Entry {
                id: manifest.name,
                path,
                kind: Kind::Pack,
                on: manifest.on,
                loaded,
            });
        }
    }
    entries.sort_by_cached_key(|e| e.id.to_lowercase());
    (entries, owned_paths)
}

fn pack_id_from_manifest_path(path: &Path) -> Option<String> {
    let fname = path.file_name()?.to_str()?;
    let lower = fname.to_ascii_lowercase();
    lower.ends_with(MANIFEST_EXT).then(|| fname[..fname.len() - MANIFEST_EXT.len()].to_owned())
}

/// Switches a pack on or off as one unit. Switching off moves ONLY the files recorded in the
/// pack's manifest into `<root>\.packs\<id>.off\...` and prunes empty folders; any file of the
/// player's is never touched.
pub(super) fn set_on(
    entry: &Entry,
    on: bool,
    plain: Option<&Path>,
    vise: Option<&Path>,
    progress: Option<&Progress>,
) -> Result<(), Why> {
    if !is_a_file(&entry.path) {
        return Err(Why::Gone);
    }
    let pack_id = pack_id_from_manifest_path(&entry.path).ok_or(Why::Gone)?;
    let text = std::fs::read_to_string(&entry.path)?;
    let manifest = parse_manifest(&text).ok_or(Why::Gone)?;
    if manifest.on == on {
        return Ok(());
    }

    let root_for = |root: Root| -> Option<&Path> {
        match root {
            Root::Plain => plain,
            Root::Vise => vise,
        }
    };

    // (While it was off another version of its package of VISE's, or of VISE itself, may have come into that place: laid into each other neither would be left. One
    // that only broke off half way has what says so either here or there, and goes on.)
    let has_another = |f: &OwnedFile| {
        let says = f.rel.strip_prefix("packages/").and_then(|rel| rel.split_once('/')).is_some_and(|(_, name)| name.eq_ignore_ascii_case(PACKAGE_SAYS));
        (says || f.rel.eq_ignore_ascii_case(crate::vise::CORE))
            && f.root == Root::Vise
            && root_for(f.root).is_some_and(|root| {
                is_a_file(&rel_to_path(&stash_root(root, &pack_id), &f.rel)) && std::fs::symlink_metadata(rel_to_path(root, &f.rel)).is_ok()
            })
    };
    if on && manifest.files.iter().any(has_another) {
        tracing::warn!("mods: {} stays off: another version of its package of VISE's, or of VISE itself, is there", shown(&manifest.name));
        return Err(Why::Taken);
    }

    if let Some(p) = progress {
        p.set_total(manifest.files.len());
    }

    let mut moved: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::new();
    let step: Result<(), Why> = (|| {
        for f in &manifest.files {
            if progress.is_some_and(Progress::is_cancelled) {
                return Err(Why::Cancelled);
            }
            let Some(root_dir) = root_for(f.root) else {
                if let Some(p) = progress {
                    p.inc();
                }
                continue;
            };
            let live = rel_to_path(root_dir, &f.rel);
            let stashed = rel_to_path(&stash_root(root_dir, &pack_id), &f.rel);
            if !on {
                // Turning OFF: move live owned file -> stash.
                // (Where the pack's own still lies in the stash, the one in its place is the player's.)
                if !is_a_file(&live) || std::fs::symlink_metadata(&stashed).is_ok() {
                    if let Some(p) = progress {
                        p.inc();
                    }
                    continue;
                }
                if let Some(parent) = stashed.parent() {
                    made(parent)?;
                }
                move_file(&live, &stashed)?;
                prune_empty_dirs(&live, root_dir);
                moved.push((stashed, live, root_dir.to_path_buf()));
            } else {
                // Turning ON: move stashed owned file -> live (never overwriting a player's file).
                if !is_a_file(&stashed) {
                    if let Some(p) = progress {
                        p.inc();
                    }
                    continue;
                }
                if std::fs::symlink_metadata(&live).is_ok() {
                    tracing::warn!(
                        "mods: kept player's file {} while switching {} back on",
                        shown(&f.rel),
                        shown(&manifest.name)
                    );
                    if let Some(p) = progress {
                        p.inc();
                    }
                    continue;
                }
                if let Some(parent) = live.parent() {
                    made(parent)?;
                }
                move_file(&stashed, &live)?;
                prune_empty_dirs(&stashed, &root_dir.join(PACKS_DIR));
                moved.push((live, stashed, root_dir.to_path_buf()));
            }
            if let Some(p) = progress {
                p.inc();
            }
        }
        if progress.is_some_and(Progress::is_cancelled) {
            return Err(Why::Cancelled);
        }
        // (Written with the rest: where that fails the files go back.)
        whole_bytes(format_manifest(&Manifest { on, ..manifest.clone() }).as_bytes(), &entry.path)?;
        Ok(())
    })();

    if let Err(why) = step {
        for (now_at, was_at, root_dir) in moved.into_iter().rev() {
            if let Some(parent) = was_at.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = move_file(&now_at, &was_at);
            prune_empty_dirs(&now_at, &root_dir);
        }
        return Err(why);
    }

    if on {
        for root_dir in [plain, vise].into_iter().flatten() {
            let s = stash_root(root_dir, &pack_id);
            let _ = std::fs::remove_dir(&s);
        }
    }

    tracing::info!("mods: pack {} is {} from the next start on", shown(&manifest.name), if on { "on" } else { "off" });
    Ok(())
}

/// Moves a pack's manifest and every owned file (active or stashed) into `removed-<date>/<id>/`.
/// Nothing is deleted, and no file of the player's is touched.
pub(super) fn remove(
    entry: &Entry,
    date: &str,
    plain: Option<&Path>,
    vise: Option<&Path>,
    progress: Option<&Progress>,
) -> Result<String, Why> {
    if !is_a_file(&entry.path) {
        return Err(Why::Gone);
    }
    let pack_id = pack_id_from_manifest_path(&entry.path).ok_or(Why::Gone)?;
    let manifest_root = entry.path.parent().and_then(Path::parent).ok_or(Why::Gone)?;
    let text = std::fs::read_to_string(&entry.path)?;
    let manifest = parse_manifest(&text).ok_or(Why::Gone)?;

    let removed_name = format!("removed-{date}");
    let removed_root = manifest_root.join(&removed_name);
    made(&removed_root)?;
    let dest_dir = free_dir(&removed_root, &pack_id)?;
    made(&dest_dir)?;

    let root_for = |root: Root| -> Option<&Path> {
        match root {
            Root::Plain => plain,
            Root::Vise => vise,
        }
    };

    if let Some(p) = progress {
        p.set_total(manifest.files.len());
    }

    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let step: Result<(), Why> = (|| {
        for f in &manifest.files {
            if progress.is_some_and(Progress::is_cancelled) {
                return Err(Why::Cancelled);
            }
            let Some(root_dir) = root_for(f.root) else {
                if let Some(p) = progress {
                    p.inc();
                }
                continue;
            };
            let live = rel_to_path(root_dir, &f.rel);
            let stashed = rel_to_path(&stash_root(root_dir, &pack_id), &f.rel);
            // (The stash first: where the pack's own lies there, or the pack is off, the one in its place is the player's.)
            let src = if is_a_file(&stashed) {
                Some((stashed, root_dir))
            } else if manifest.on && is_a_file(&live) {
                Some((live, root_dir))
            } else {
                None
            };
            if let Some((src_path, stop_dir)) = src {
                let dst = rel_to_path(&dest_dir.join(f.root.tag()), &f.rel);
                if let Some(parent) = dst.parent() {
                    made(parent)?;
                }
                if let Err(why) = move_file(&src_path, &dst) {
                    tracing::warn!("mods: file {} of pack {} stays: {why}", shown(&f.rel), shown(&manifest.name));
                } else {
                    moved.push((dst, src_path.clone()));
                    prune_empty_dirs(&src_path, stop_dir);
                }
            }
            if let Some(p) = progress {
                p.inc();
            }
        }
        if progress.is_some_and(Progress::is_cancelled) {
            return Err(Why::Cancelled);
        }
        move_file(&entry.path, &dest_dir.join(format!("{pack_id}{MANIFEST_EXT}")))?;
        Ok(())
    })();

    if let Err(why) = step {
        for (dst, orig) in moved.into_iter().rev() {
            if let Some(parent) = orig.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = move_file(&dst, &orig);
            prune_empty_dirs(&dst, &removed_root);
        }
        let _ = std::fs::remove_dir(&dest_dir);
        return Err(why);
    }

    for root_dir in [plain, vise].into_iter().flatten() {
        let _ = std::fs::remove_dir(stash_root(root_dir, &pack_id));
    }
    tracing::info!(
        "mods: pack {} is in {removed_name} now ({} file(s) moved)",
        shown(&manifest.name),
        moved.len()
    );
    Ok(removed_name)
}

fn free_dir(folder: &Path, name: &str) -> Result<PathBuf, Why> {
    let numbered = (2..1000).map(|n| format!("{name} ({n})"));
    std::iter::once(name.to_owned())
        .chain(numbered)
        .map(|candidate| folder.join(candidate))
        .find(|path| std::fs::symlink_metadata(path).is_err())
        .ok_or(Why::Taken)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::zip as zip_writer;

    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("xiaohu-native-pack-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Temp(path)
        }

        fn put(&self, rel: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, bytes).unwrap();
            path
        }

        fn has(&self, rel: &str) -> bool {
            self.0.join(rel).is_file()
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sample_dgtex() -> Vec<u8> {
        let mut buf = vec![0u8; DGTX_HEADER_LEN + 4096];
        buf[0..4].copy_from_slice(b"DGTX");
        buf[0x04..0x08].copy_from_slice(&2u32.to_le_bytes()); // version 2
        buf[0x08..0x0C].copy_from_slice(&1u32.to_le_bytes()); // replace
        buf[0x0C..0x10].copy_from_slice(&4096u32.to_le_bytes()); // alignment
        buf[0x28..0x2C].copy_from_slice(&4096u32.to_le_bytes()); // data_size
        buf[0x2C..0x30].copy_from_slice(&1u32.to_le_bytes()); // piece_count
        buf[0x30..0x34].copy_from_slice(&4096u32.to_le_bytes()); // piece 0
        let pool = b"data\\ttdb\\props\\test.ttpf";
        buf[0xB0..0xB2].copy_from_slice(&(pool.len() as u16).to_le_bytes());
        buf[0xB2..0xB2 + pool.len()].copy_from_slice(pool);
        buf[DGTX_HEADER_LEN] = 0xAA;
        buf
    }

    fn sample_dll() -> Vec<u8> {
        std::fs::read(r"C:\Windows\System32\version.dll").unwrap()
    }

    #[test]
    fn textures_go_where_somebody_looks_for_them() {
        use Root::{Plain, Vise};
        for (plain_on, vise_on, native, root) in [
            (true, true, true, Plain),
            (true, false, true, Plain),
            (false, true, true, Vise),
            // Native's own way with them is off: VISE's plugin is the only one that is left.
            (true, true, false, Vise),
            (false, true, false, Vise),
            (true, false, false, Plain),
        ] {
            assert_eq!(root_of_textures(plain_on, vise_on, native), root, "{plain_on} {vise_on} {native}");
        }
    }

    #[test]
    fn dgtex_header_validation_checks_bounds_and_fields() {
        let good = sample_dgtex();
        assert!(is_valid_dgtex_header(&good, good.len() as u64));
        assert!(!is_valid_dgtex_header(&good, (DGTX_HEADER_LEN + 100) as u64));
        let mut bad_magic = good.clone();
        bad_magic[0] = b'X';
        assert!(!is_valid_dgtex_header(&bad_magic, bad_magic.len() as u64));
        let mut bad_pieces = good.clone();
        bad_pieces[0x30..0x34].copy_from_slice(&8192u32.to_le_bytes());
        assert!(!is_valid_dgtex_header(&bad_pieces, bad_pieces.len() as u64));
    }

    #[test]
    fn multipart_zip_adds_as_one_entry_skips_batch_and_toggles_without_touching_player_files() {
        let tmp = Temp::new("multipart-zip");
        let mods = tmp.0.join("mods");
        let vise = tmp.0.join("VISE");

        // Pre-existing player files that must NEVER be overwritten or removed.
        tmp.put("VISE/scripts/lib/shared_kit.luau", b"-- player's own library\nreturn {}\n");
        tmp.put("mods/FilterMod.ini", b"player_setting=1\n");

        let zip_bytes = zip_writer::write(
            &[
                ("SamplePack/Link textures.cmd".into(), b"@echo off\nmklink /D x y\n".to_vec()),
                ("SamplePack/install.bat".into(), b"echo nope\n".to_vec()),
                ("SamplePack/scripts/visuals.luau".into(), b"vise.log('hi')\n".to_vec()),
                ("SamplePack/scripts/lib/shared_kit.luau".into(), b"-- pack copy\nreturn {}\n".to_vec()),
                ("SamplePack/scripts/lib/phone/app.luau".into(), b"return { ok = true }\n".to_vec()),
                ("SamplePack/plugins/helper.asi".into(), sample_dll()),
                ("SamplePack/plugins/helper.ini".into(), b"[helper]\non=1\n".to_vec()),
                ("SamplePack/mods/textures/ground/road.dgtex".into(), sample_dgtex()),
                ("SamplePack/FilterMod.dll".into(), sample_dll()),
                ("SamplePack/FilterMod.ini".into(), b"pack_default=0\n".to_vec()),
            ],
            (0, 0),
        )
        .unwrap();
        let zip_path = tmp.put("downloads/SamplePack.zip", &zip_bytes);

        let added = add_zip(&zip_path, Some(&mods), Some(&vise), None).unwrap();
        assert_eq!(added.name, "SamplePack");
        assert_eq!(added.kind, Kind::Pack);
        assert!(added.kept, "existing player files must be reported as kept");
        assert!(added.needs_vise);
        assert_eq!(added.skipped_batch, 2);

        // Scripts + subfolders landed in VISE\scripts, plugins in VISE\plugins, textures in mods\textures\<pack>, plain dll in mods\.
        assert!(tmp.has("VISE/scripts/visuals.luau"));
        assert!(tmp.has("VISE/scripts/lib/phone/app.luau"));
        assert!(tmp.has("VISE/plugins/helper.asi"));
        assert!(tmp.has("VISE/plugins/helper.ini"));
        assert!(tmp.has("mods/textures/SamplePack/ground/road.dgtex"));
        assert!(tmp.has("mods/FilterMod.dll"));
        // Batch files were never extracted anywhere.
        assert!(!tmp.has("mods/Link textures.cmd") && !tmp.has("VISE/Link textures.cmd") && !tmp.has("mods/install.bat"));
        // Player's pre-existing files stayed intact.
        assert_eq!(std::fs::read(vise.join("scripts/lib/shared_kit.luau")).unwrap(), b"-- player's own library\nreturn {}\n");
        assert_eq!(std::fs::read(mods.join("FilterMod.ini")).unwrap(), b"player_setting=1\n");

        // Listed as ONE pack entry; loose list hides owned files.
        let all = super::super::list_all(Some(&mods), Some(&vise));
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].kind, Kind::Pack);
        assert_eq!(all[0].id, "SamplePack");
        assert!(all[0].on);

        // Switch OFF: every file placed by the pack is gone from live folders, while player's own files stay untouched!
        set_on(&all[0], false, Some(&mods), Some(&vise), None).unwrap();
        assert!(!tmp.has("VISE/scripts/visuals.luau"));
        assert!(!tmp.has("VISE/scripts/lib/phone/app.luau"));
        assert!(!tmp.has("VISE/plugins/helper.asi"));
        assert!(!tmp.has("VISE/plugins/helper.ini"));
        assert!(!tmp.has("mods/textures/SamplePack/ground/road.dgtex"));
        assert!(!tmp.has("mods/FilterMod.dll"));
        assert_eq!(std::fs::read(vise.join("scripts/lib/shared_kit.luau")).unwrap(), b"-- player's own library\nreturn {}\n");
        assert_eq!(std::fs::read(mods.join("FilterMod.ini")).unwrap(), b"player_setting=1\n");

        let off_list = super::super::list_all(Some(&mods), Some(&vise));
        assert_eq!(off_list.len(), 1);
        assert!(!off_list[0].on);

        // Switch ON again: every owned file comes back cleanly.
        set_on(&off_list[0], true, Some(&mods), Some(&vise), None).unwrap();
        assert!(tmp.has("VISE/scripts/visuals.luau"));
        assert!(tmp.has("VISE/scripts/lib/phone/app.luau"));
        assert!(tmp.has("mods/textures/SamplePack/ground/road.dgtex"));
        assert!(tmp.has("mods/FilterMod.dll"));

        // Remove: moves everything to removed-<date> without touching player's files.
        let on_list = super::super::list_all(Some(&mods), Some(&vise));
        assert_eq!(remove(&on_list[0], "2026-12-30", Some(&mods), Some(&vise), None).unwrap(), "removed-2026-12-30");
        assert!(super::super::list_all(Some(&mods), Some(&vise)).is_empty());
        assert!(!tmp.has("VISE/scripts/visuals.luau"));
        assert!(tmp.has("mods/removed-2026-12-30/SamplePack/vise/scripts/visuals.luau"));
        assert!(tmp.has("mods/removed-2026-12-30/SamplePack/plain/FilterMod.dll"));
        assert_eq!(std::fs::read(vise.join("scripts/lib/shared_kit.luau")).unwrap(), b"-- player's own library\nreturn {}\n");
        assert_eq!(std::fs::read(mods.join("FilterMod.ini")).unwrap(), b"player_setting=1\n");
    }

    /// A library that is there in another version is named, for the pack was made for its own; the same one is not, nor are settings, which are the player's.
    #[test]
    fn what_is_there_in_another_version_is_named() {
        let t = Temp::new("another-version");
        let (mods, vise) = (t.0.join("mods"), t.0.join("VISE"));
        t.put("VISE/scripts/lib/ui_kit.luau", b"-- version 2\nreturn 2\n");
        t.put("VISE/scripts/lib/same.luau", b"return 0\n");
        t.put("VISE/scripts/hud.luau.off", b"-- switched off\n");
        t.put("VISE/scripts/lib/look.json", b"{ \"mine\": 1 }");
        t.put("mods/Tool.dll", b"an older one");
        let files = [
            ("scripts/lib/ui_kit.luau", b"-- version 1\nreturn 1\n".to_vec()),
            ("scripts/lib/same.luau", b"return 0\n".to_vec()),
            ("scripts/lib/look.json", b"{ \"mine\": 0 }".to_vec()),
            ("scripts/hud.luau", b"-- the pack's\nreturn 1\n".to_vec()),
            ("scripts/new.luau", b"return 3\n".to_vec()),
            ("mods/Tool.dll", sample_dll()),
        ];
        for (name, bytes) in &files {
            t.put(&format!("src/Dir/{name}"), bytes);
        }
        let zip = zip_writer::write(&files.map(|(name, bytes)| (name.to_owned(), bytes)), (0, 0)).unwrap();
        let zip = t.put("src/Zip.zip", &zip);
        for from_zip in [false, true] {
            let added = if from_zip { add_zip(&zip, Some(&mods), Some(&vise), None) } else { add_dir(&t.0.join("src/Dir"), Some(&mods), Some(&vise), None) }.unwrap();
            assert!(added.kept);
            let mut others = added.others;
            others.sort();
            assert_eq!(others, ["Tool.dll", "hud.luau", "lib/ui_kit.luau"], "{from_zip}");
            // None of them is touched, neither now nor as the pack goes.
            remove(&list(Some(&mods), Some(&vise)).0[0], "2026-12-30", Some(&mods), Some(&vise), None).unwrap();
            assert_eq!(std::fs::read(vise.join("scripts/lib/ui_kit.luau")).unwrap(), b"-- version 2\nreturn 2\n");
            assert!(std::fs::read(mods.join("Tool.dll")).unwrap() == b"an older one" && t.has("VISE/scripts/hud.luau.off") && !t.has("VISE/scripts/new.luau"));
        }
    }

    /// VISE's own download is laid out as docs/VISE.md has it, without its way into Classic, and is one entry like any pack; a mod's pack beside it keeps its own.
    #[test]
    fn vises_own_download_goes_into_its_folder() {
        let t = Temp::new("vises-own");
        let (mods, vise) = (t.0.join("mods"), t.0.join("VISE"));
        let top = "VISE-Runner-Bundle-9.9.9-windows-x64";
        let files = [
            "vise_core.dll", "ViceHook.dll", "xinput1_4.dll", "vise.ini", "vise-bundle.json", "README.md", "Install-VISE.cmd", "Install-VISE.ps1", "Install-VISE.sh",
            "profiles/1.0.2.1.json", "plugins/vise-luau.asi", "plugins/vise-mnk.asi", "plugins/.disabled/hello.asi", "plugins/locales/de.json", "scripts/lib/game_ui.luau",
            "scripts/examples/heartbeat.luau", "tools/vise-manage.py", "optional/kerosene.zip", "mods/README.txt", "mods/stream/README.txt", "sdk/luau/vise.d.luau",
        ];
        let zip = zip_writer::write(&files.map(|name| (format!("{top}/{name}"), name.as_bytes().to_vec())), (0, 0)).unwrap();
        let zip = t.put(&format!("downloads/{top}.zip"), &zip);
        assert!(matches!(add_zip(&zip, Some(&mods), None, None), Err(Why::ViseOff)));
        let added = add_zip(&zip, Some(&mods), Some(&vise), None).unwrap();
        assert!(added.needs_vise && !added.kept && added.skipped_batch == 1);
        for name in ["vise_core.dll", "ViceHook.dll", "vise.ini", "vise-bundle.json", "profiles/1.0.2.1.json", "plugins/vise-luau.asi", "plugins/vise-mnk.asi.off", "plugins/locales/de.json", "scripts/lib/game_ui.luau"] {
            assert!(t.has(&format!("VISE/{name}")), "{name}");
        }
        let there = list(Some(&mods), Some(&vise));
        assert_eq!((there.0.len(), there.1.len()), (1, 9), "and nothing else came");
        assert!(!mods.exists());

        // A mod made with an older copy of a library: VISE's stays, and the mod's own files come.
        let pack = zip_writer::write(&[("scripts/look.luau".into(), b"return 1\n".to_vec()), ("scripts/lib/game_ui.luau".into(), b"return 0\n".to_vec())], (0, 0)).unwrap();
        let added = add_zip(&t.put("downloads/Look.zip", &pack), Some(&mods), Some(&vise), None).unwrap();
        assert_eq!(added.others, ["lib/game_ui.luau"]);
        let entry = |id: &str| list(Some(&mods), Some(&vise)).0.into_iter().find(|entry| entry.id == id).unwrap();
        remove(&entry("Look"), "2026-12-31", Some(&mods), Some(&vise), None).unwrap();
        remove(&entry(top), "2026-12-31", Some(&mods), Some(&vise), None).unwrap();
        assert!(!t.has("VISE/vise_core.dll") && !t.has("VISE/scripts/lib/game_ui.luau"));
    }

    /// Two versions of VISE are never laid into each other, and a mod that comes in one zip with VISE keeps all of its own.
    #[test]
    fn vise_is_there_once_and_a_mod_beside_it_stays_whole() {
        let t = Temp::new("vises-own-twice");
        let (mods, vise) = (t.0.join("mods"), t.0.join("VISE"));
        let zip = |name: &str, more: &[(&str, Vec<u8>)]| {
            let own = ["vise_core.dll", "vise-bundle.json", "plugins/vise-luau.asi", "plugins/xinput1_4.dll", "mods/README.txt"];
            let own = own.iter().map(|file| ((*file).to_owned(), format!("{file} of {name}").into_bytes()));
            let all: Vec<(String, Vec<u8>)> = own.chain(more.iter().map(|(file, bytes)| ((*file).to_owned(), bytes.clone()))).collect();
            t.put(&format!("downloads/{name}.zip"), &zip_writer::write(&all, (0, 0)).unwrap())
        };
        let add = |zip: &Path| add_zip(zip, Some(&mods), Some(&vise), None);
        let entry = |id: &str| list(Some(&mods), Some(&vise)).0.into_iter().find(|entry| entry.id == id).unwrap();
        let (one, two) = (zip("One", &[]), zip("Two", &[]));
        assert!(add(&one).is_ok() && !t.has("VISE/plugins/xinput1_4.dll") && !t.has("mods/README.txt"));
        assert!(matches!(add(&two), Err(Why::Taken)));
        set_on(&entry("One"), false, Some(&mods), Some(&vise), None).unwrap();
        add(&two).unwrap();
        assert!(matches!(set_on(&entry("One"), true, Some(&mods), Some(&vise), None), Err(Why::Taken)));
        assert_eq!(std::fs::read(vise.join("plugins/vise-luau.asi")).unwrap(), b"plugins/vise-luau.asi of Two");
        remove(&entry("Two"), "2026-12-31", Some(&mods), Some(&vise), None).unwrap();
        // (4.2.1 laid its plugins in without its core.)
        let plugin = t.put("VISE/plugins/vise-luau.asi.off", b"an older one");
        assert!(matches!(add(&two), Err(Why::Taken)));
        std::fs::remove_file(plugin).unwrap();

        let both = zip("Both", &[("mods/textures/road.dgtex", sample_dgtex()), ("packages/look/vise.mod.json", b"{ \"id\": \"look\" }".to_vec())]);
        add(&both).unwrap();
        assert!(t.has("VISE/vise_core.dll") && t.has("mods/textures/Both/road.dgtex") && t.has("VISE/packages/look/vise.mod.json"));
    }

    /// One step of a player's way with a real pack, by the code behind F1 > Mods, for a script that starts the game between the steps. The folder is named by
    /// `XIAOHU_TEST_PACK_PROGRAM` and has `nxiaohu.exe` and, so that it is never somebody's own, a file `.test-pack`. `XIAOHU_TEST_PACK_STEP` is `add`, `off`, `on`,
    /// `remove` or `list`; `XIAOHU_TEST_PACK` the file to add, else the entry's name.
    #[test]
    #[ignore = "works in a folder that a script names"]
    fn a_step_with_a_real_pack() {
        let said = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
        let program = PathBuf::from(said("XIAOHU_TEST_PACK_PROGRAM"));
        assert!(program.join("nxiaohu.exe").is_file() && program.join(".test-pack").is_file(), "{} is no folder for tests", program.display());
        let (mods, vise) = (program.join("mods"), program.join("VISE"));
        let (plain, theirs) = (Some(&*mods), Some(&*vise));
        let (step, what) = (said("XIAOHU_TEST_PACK_STEP"), std::env::var("XIAOHU_TEST_PACK").unwrap_or_default());
        let entry = || {
            let all = super::super::list_all(plain, theirs);
            all.into_iter().find(|entry| entry.kind == Kind::Pack && entry.id == what).unwrap_or_else(|| panic!("there is no pack {what}"))
        };
        match &*step {
            "add" => {
                let added = super::super::add(Path::new(&what), plain, Some(&vise.join("plugins")), Some(&vise.join("scripts")));
                let added = added.unwrap_or_else(|why| panic!("REFUSED: {}", why.in_english()));
                println!("ADDED {} | kept {} | in another version {:?} | batch files left out {}", added.name, added.kept, added.others, added.skipped_batch);
            }
            "off" | "on" => set_on(&entry(), step == "on", plain, theirs, None).unwrap(),
            "remove" => println!("REMOVED to {}", remove(&entry(), "test", plain, theirs, None).unwrap()),
            "list" => {}
            other => panic!("no such step: {other}"),
        }
        for entry in super::super::list_all(plain, theirs) {
            println!("ENTRY {} | {:?} | {}", entry.id, entry.kind, if entry.on { "on" } else { "off" });
        }
    }

    #[test]
    fn batch_only_folder_and_path_traversal_zip_are_refused() {
        let tmp = Temp::new("refused");
        let mods = tmp.0.join("mods");
        let vise = tmp.0.join("VISE");

        let batch_dir = tmp.0.join("downloads/OnlyBatch");
        tmp.put("downloads/OnlyBatch/Link textures.cmd", b"echo no\n");
        assert!(matches!(add_dir(&batch_dir, Some(&mods), Some(&vise), None), Err(Why::Batch)));

        let evil_zip = zip_writer::write(&[("../escape.dll".into(), sample_dll())], (0, 0)).unwrap();
        let evil_path = tmp.put("downloads/Evil.zip", &evil_zip);
        assert!(matches!(add_zip(&evil_path, Some(&mods), Some(&vise), None), Err(Why::BadZip)));
    }

    #[test]
    fn zip_attacker_vectors_are_all_refused() {
        let tmp = Temp::new("attacker");
        let mods = tmp.0.join("mods");
        let vise = tmp.0.join("VISE");

        // Path traversal, drive letters, NTFS streams, long names, reserved Windows device names, BiDi spoofing.
        let long_seg = format!("scripts/{}.luau", "a".repeat(120));
        let long_path = format!("scripts/{}/{}.luau", "d".repeat(95), "f".repeat(95));
        for bad_name in [
            "../x.luau",
            "scripts/../../x.luau",
            "C:evil.luau",
            "C:/evil.luau",
            "scripts/foo.luau:stream",
            "scripts/foo.luau::$DATA",
            "scripts/CON.luau",
            "scripts/NUL.dll",
            "scripts/COM1.luau",
            "scripts/LPT9.luau",
            "scripts/CONIN$.luau",
            "scripts/aux .luau",
            "scripts/bad.luau.",
            "scripts/spoof\u{202E}uaul.cmd",
            &long_seg,
            &long_path,
        ] {
            let z = zip_writer::write(&[(bad_name.to_owned(), b"return 1\n".to_vec())], (0, 0)).unwrap();
            let p = tmp.put("z_bad_name.zip", &z);
            assert!(matches!(add_zip(&p, Some(&mods), Some(&vise), None), Err(Why::BadZip)), "must refuse {bad_name:?}");
        }

        // Case-only duplicates (ASCII and Unicode) and file-vs-directory case collision.
        for pair in [
            ("scripts/Mod.luau", "scripts/mod.luau"),
            ("scripts/\u{041C}\u{043E}\u{0434}.luau", "scripts/\u{043C}\u{043E}\u{0434}.luau"),
            ("scripts/lib", "scripts/LIB/kit.luau"),
        ] {
            let z = zip_writer::write(
                &[(pair.0.into(), b"return 1\n".to_vec()), (pair.1.into(), b"return 2\n".to_vec())],
                (0, 0),
            )
            .unwrap();
            let p = tmp.put("z_dup.zip", &z);
            assert!(matches!(add_zip(&p, Some(&mods), Some(&vise), None), Err(Why::BadZip)), "must refuse pair {pair:?}");
        }

        // Lying local header size (disagrees with central directory).
        let mut lying_local = zip_writer::write(&[("scripts/a.luau".into(), b"return 1\n".to_vec())], (0, 0)).unwrap();
        lying_local[22..26].copy_from_slice(&999u32.to_le_bytes());
        let p = tmp.put("z_lying_local.zip", &lying_local);
        assert!(matches!(add_zip(&p, Some(&mods), Some(&vise), None), Err(Why::BadZip)));

        // Lying central directory size (inflated stream differs from claimed size).
        let mut lying_cd = zip_writer::write(&[("scripts/big.luau".into(), vec![b'x'; 2048])], (0, 0)).unwrap();
        let cd_pos = lying_cd.windows(4).position(|w| w == [0x50, 0x4B, 0x01, 0x02]).unwrap();
        lying_cd[cd_pos + 24..cd_pos + 28].copy_from_slice(&1024u32.to_le_bytes());
        lying_cd[22..26].copy_from_slice(&1024u32.to_le_bytes());
        let p = tmp.put("z_lying_cd.zip", &lying_cd);
        assert!(matches!(add_zip(&p, Some(&mods), Some(&vise), None), Err(Why::BadZip)));

        // Quoted-overlap zip bomb: two central directory entries pointing to the same local header offset.
        let mut overlap = zip_writer::write(
            &[("scripts/one.luau".into(), b"return 1\n".to_vec()), ("scripts/two.luau".into(), b"return 2\n".to_vec())],
            (0, 0),
        )
        .unwrap();
        let first_cd = overlap.windows(4).position(|w| w == [0x50, 0x4B, 0x01, 0x02]).unwrap();
        let second_cd = first_cd + 4 + overlap[first_cd + 4..].windows(4).position(|w| w == [0x50, 0x4B, 0x01, 0x02]).unwrap();
        overlap[second_cd + 42..second_cd + 46].copy_from_slice(&0u32.to_le_bytes());
        let p = tmp.put("z_overlap.zip", &overlap);
        assert!(matches!(add_zip(&p, Some(&mods), Some(&vise), None), Err(Why::BadZip)));
    }

    #[test]
    fn unpacked_folder_pack_requires_vise_when_carrying_scripts_and_installs_cleanly() {
        let tmp = Temp::new("folder-pack");
        let mods = tmp.0.join("mods");
        let vise = tmp.0.join("VISE");

        let pack_dir = tmp.0.join("downloads/CityPack");
        tmp.put("downloads/CityPack/scripts/light.luau", b"vise.log('ok')\n");
        tmp.put("downloads/CityPack/scripts/lib/ui_lib.luau", b"return {}\n");
        tmp.put("downloads/CityPack/mods/textures/city.dgtex", &sample_dgtex());
        tmp.put("downloads/CityPack/run_me.bat", b"echo never\n");

        // With VISE switched off, a pack carrying scripts is refused cleanly without writing anything.
        assert!(matches!(add_dir(&pack_dir, Some(&mods), None, None), Err(Why::ViseOff)));
        assert!(!mods.exists() && !vise.exists());

        // With both on, it installs as one entry, skips .bat, and preserves VISE\scripts\lib\.
        let added = add_dir(&pack_dir, Some(&mods), Some(&vise), None).unwrap();
        assert_eq!(added.kind, Kind::Pack);
        assert!(added.needs_vise);
        assert_eq!(added.skipped_batch, 1);
        assert!(tmp.has("VISE/scripts/light.luau"));
        assert!(tmp.has("VISE/scripts/lib/ui_lib.luau"));
        assert!(tmp.has("mods/textures/CityPack/city.dgtex"));
        assert!(!tmp.has("mods/run_me.bat") && !tmp.has("VISE/run_me.bat"));
    }

    /// A full pack and a small one in one zip: neither is laid in, and the page says which there are. The folder of one of them goes in as ever.
    #[test]
    fn several_packs_side_by_side_are_refused_by_their_names() {
        let t = Temp::new("several");
        let (mods, vise) = (t.0.join("mods"), t.0.join("VISE"));
        let pack = |folder: &str, files: &[&str]| -> Vec<(String, Vec<u8>)> {
            files.iter().map(|name| (format!("{folder}/{name}"), if name.ends_with(".dgtex") { sample_dgtex() } else if name.ends_with(".luau") { b"return 1\n".to_vec() } else { sample_dll() })).collect()
        };
        let refused = |entries: Vec<(String, Vec<u8>)>| {
            let zip = t.put("downloads/Two.zip", &zip_writer::write(&entries, (0, 0)).unwrap());
            let names = match add_zip(&zip, Some(&mods), Some(&vise), None) {
                Err(Why::Several(names)) => Some(names),
                _ => None,
            };
            assert!(names.is_none() || (!mods.exists() && !vise.exists()), "nothing is written");
            names
        };
        let notes = [("KZ 3.3/readme.txt".to_owned(), b"take one".to_vec()), ("KZ 3.3/install.cmd".to_owned(), b"echo".to_vec())];
        let full = pack("KZ 3.3/FULL", &["scripts/light.luau", "mods/textures/a.dgtex"]);
        let lite = pack("KZ 3.3/LITE", &["scripts/light.luau"]);
        assert_eq!(refused([full, lite, notes.to_vec()].concat()).as_deref(), Some("FULL, LITE"));
        // Laid out like packs, with nothing in common; and not laid out, but with the same library or texture.
        assert_eq!(refused([pack("A", &["plugins/a.asi"]), pack("B", &["mods/b.dll"])].concat()).as_deref(), Some("A, B"));
        assert_eq!(refused([pack("x64", &["Menu.dll"]), pack("x86", &["Menu.dll"])].concat()).as_deref(), Some("x64, x86"));
        assert_eq!(refused([pack("Day", &["textures/sky.dgtex"]), pack("Night", &["textures/Sky.dgtex"])].concat()).as_deref(), Some("Day, Night"));
        assert_eq!(refused(["a", "b", "c", "d", "e", "f"].iter().flat_map(|name| pack(name, &["scripts/x.luau"])).collect()).as_deref(), Some("a, b, c, d, +2"));

        // The one that is wanted, by its folder.
        t.put("src/KZ/LITE/scripts/light.luau", b"return 1\n");
        t.put("src/KZ/FULL/scripts/light.luau", b"return 2\n");
        assert!(matches!(add_dir(&t.0.join("src/KZ"), Some(&mods), Some(&vise), None), Err(Why::Several(_))));
        add_dir(&t.0.join("src/KZ/LITE"), Some(&mods), Some(&vise), None).unwrap();
        assert_eq!(std::fs::read(vise.join("scripts/light.luau")).unwrap(), b"return 1\n");
    }

    /// What only sorts a pack is no pack: such ones go in as before.
    #[test]
    fn folders_that_sort_a_pack_are_not_several_packs() {
        let names = |files: &[&str]| -> Vec<String> {
            let mut items: Vec<RawItem> = files.iter().map(|name| RawItem { parts: name.split('/').map(str::to_owned).collect(), size: 1, src: SourceItem::Zip(0) }).collect();
            find_pack(&mut items).unwrap();
            items.iter().map(|item| item.parts.join("/")).collect()
        };
        for as_it_is in [
            &["Roads/a.dgtex", "Cars/a.dgtex"][..],
            &["Roads/textures/a.dgtex", "Cars/textures/b.dgtex"],
            &["phone/init.luau", "bank/init.luau"],
            &["scripts/main.luau", "optional/scripts/more.luau", "extra/scripts/more.luau"],
            &["Menu.dll", "Menu/scripts/a.dat", "Data/scripts/a.dat"],
            &["One/scripts/a.luau", "Pictures/b.dgtex"],
        ] {
            assert_eq!(names(as_it_is), as_it_is);
        }
        // One pack beside notes, sources and a batch file: the folder it lies in is only a wrapper.
        let one = ["readme.txt", "go.cmd", "My Mod/scripts/a.luau", "My Mod/scripts/lib/b.luau", "My Mod/pic.png", "src/c.luau", "pictures/d.png"];
        assert_eq!(names(&one), ["go.cmd", "scripts/a.luau", "scripts/lib/b.luau", "pic.png"]);
        assert_eq!(names(&["readme.txt", "Out/In/notes.txt", "Out/In/mods/stream/a.zdr"]), ["notes.txt", "mods/stream/a.zdr"]);
    }

    /// Textures an author has put aside stay out, as they do for whoever unpacks the pack by hand. Their folder by itself is a pack that can be switched.
    #[test]
    fn textures_beside_the_folder_for_them_stay_out() {
        let t = Temp::new("put-aside");
        let mods = t.0.join("mods");
        for name in ["mods/textures/road.dgtex", "mods/Menu/icon.dgtex", "faces-off/face.dgtex"] {
            t.put(&format!("src/Look/{name}"), &sample_dgtex());
        }
        add_dir(&t.0.join("src/Look"), Some(&mods), None, None).unwrap();
        assert!(t.has("mods/textures/Look/road.dgtex") && t.has("mods/textures/Look/mods/Menu/icon.dgtex"));
        assert!(!mods.join("textures/Look/faces-off").exists());
        add_dir(&t.0.join("src/Look/faces-off"), Some(&mods), None, None).unwrap();
        assert!(t.has("mods/textures/faces-off/face.dgtex") && list(Some(&mods), None).0.len() == 2);
        // Where there is no such folder, all of them come, whatever theirs are called.
        t.put("src/All/Roads/a.dgtex", &sample_dgtex());
        t.put("src/All/Cars/b.dgtex", &sample_dgtex());
        add_dir(&t.0.join("src/All"), Some(&mods), None, None).unwrap();
        assert!(t.has("mods/textures/All/Roads/a.dgtex") && t.has("mods/textures/All/Cars/b.dgtex"));
    }

    /// A package comes with its own folders and with what says that it is one, and goes again without the player's.
    #[test]
    fn a_package_of_vises_stays_whole() {
        let t = Temp::new("package");
        let (mods, vise) = (t.0.join("mods"), t.0.join("VISE"));
        t.put("VISE/packages/mine/vise.mod.json", br#"{ "id": "mine" }"#);
        let says = |id: &str| format!(r#"{{ "schema": "vise.mod.v1", "id": "{id}", "entry": "scripts/main.luau" }}"#).into_bytes();
        let entries = |at: &str, id: &str| -> Vec<(String, Vec<u8>)> {
            let files = [
                ("vise.mod.json", says(id)),
                ("scripts/main.luau", b"return 1\n".to_vec()),
                ("scripts/lib/a.luau", b"return 2\n".to_vec()),
                ("plugins/car.asi", sample_dll()),
                ("plugins/car.dll", sample_dll()),
                ("textures/a.dgtex", sample_dgtex()),
                ("stream/car.zdr", b"car".to_vec()),
                ("tests/run.cmd", b"echo".to_vec()),
                ("broken.dll", b"none".to_vec()),
            ];
            files.map(|(name, bytes)| (format!("{at}{name}"), bytes)).into()
        };
        let whole = ["vise.mod.json", "scripts/main.luau", "scripts/lib/a.luau", "plugins/car.asi", "plugins/car.dll", "textures/a.dgtex", "stream/car.zdr"];
        // In `packages`, alone and beside another part of the pack; in a folder that is called otherwise, as a zip of the sources is; and at the top.
        for (at, more) in [("packages/car/", None), ("Car 1.0/packages/car/", Some("Car 1.0/scripts/car.luau")), ("car-main/", Some("readme.txt")), ("car-main/", None), ("", None)] {
            let more = more.map(|name| (name.to_owned(), b"return 3\n".to_vec()));
            let zip = zip_writer::write(&entries(at, "car").into_iter().chain(more).collect::<Vec<_>>(), (0, 0)).unwrap();
            let zip = t.put("downloads/Car.zip", &zip);
            assert!(matches!(add_zip(&zip, Some(&mods), None, None), Err(Why::ViseOff)), "{at}");
            let added = add_zip(&zip, Some(&mods), Some(&vise), None).unwrap();
            assert!(added.needs_vise && added.skipped_batch == 1 && !added.kept, "{at}");
            let has = |name: &&str| t.has(&format!("VISE/packages/car/{name}"));
            assert!(whole.iter().all(has), "{at}");
            assert!(!has(&"tests/run.cmd") && !has(&"broken.dll") && !t.has("VISE/scripts/main.luau") && !vise.join("plugins").exists() && !mods.exists(), "{at}");
            assert_eq!(t.has("VISE/scripts/car.luau"), at.contains("1.0"), "{at}");

            // It is not laid into itself, whatever the zip is called.
            let again = t.put("downloads/Other.zip", &std::fs::read(&zip).unwrap());
            assert!(matches!(add_zip(&again, Some(&mods), Some(&vise), None), Err(Why::Taken)), "{at}");

            let entry = || list(Some(&mods), Some(&vise)).0.remove(0);
            set_on(&entry(), false, Some(&mods), Some(&vise), None).unwrap();
            assert!(!vise.join("packages/car").exists(), "{at}");
            set_on(&entry(), true, Some(&mods), Some(&vise), None).unwrap();
            assert!(whole.iter().all(has), "{at}");
            t.put("VISE/packages/car/notes.txt", b"the player's");
            remove(&entry(), "2026-12-30", Some(&mods), Some(&vise), None).unwrap();
            assert!(!whole.iter().any(has) && t.has("VISE/packages/car/notes.txt") && t.has("VISE/packages/mine/vise.mod.json"), "{at}");
            std::fs::remove_dir_all(vise.join("packages/car")).unwrap();
        }

        // Two of different names in `packages` belong together; a full and a small one side by side do not, nor do two that call themselves the same.
        let zip = |entries: Vec<(String, Vec<u8>)>| t.put("downloads/Two.zip", &zip_writer::write(&entries, (0, 0)).unwrap());
        for (one, two) in [("FULL/", "LITE/"), ("packages/one/", "packages/two/")] {
            let both = zip([entries(one, "car"), entries(two, "car")].concat());
            assert!(matches!(add_zip(&both, Some(&mods), Some(&vise), None), Err(Why::Several(_))), "{one}");
        }
        // (What lies in `packages` and is no package's, as one that is switched off, stays out.)
        let off = vec![("packages/.disabled/old/scripts/old.luau".to_owned(), b"return 1\n".to_vec())];
        let both = zip([entries("packages/one/", "one"), entries("packages/two/", "two"), off].concat());
        add_zip(&both, Some(&mods), Some(&vise), None).unwrap();
        assert!(["one", "two"].iter().all(|id| t.has(&format!("VISE/packages/{id}/vise.mod.json"))));
        assert!(!vise.join("scripts/packages").exists());
    }

    /// A new version comes while the old one is off, and the old one cannot come back into it. What a package leaves behind does not keep the next one out.
    #[test]
    fn two_versions_of_a_package_are_not_laid_into_each_other() {
        let t = Temp::new("package-versions");
        let vise = t.0.join("VISE");
        let zip = |name: &str, own: &str| {
            let files = [("packages/car/vise.mod.json", r#"{ "id": "car" }"#), ("packages/car/scripts/main.luau", "return 1\n"), (own, "return 2\n")];
            let files = files.map(|(name, text)| (name.to_owned(), text.as_bytes().to_vec()));
            t.put(&format!("downloads/{name}.zip"), &zip_writer::write(&files, (0, 0)).unwrap())
        };
        let (old, new) = (zip("Old", "packages/car/scripts/old.luau"), zip("New", "packages/car/scripts/new.luau"));
        let pack = |name: &str| list(None, Some(&vise)).0.into_iter().find(|entry| entry.id == name).unwrap();
        let has = |name: &str| t.has(&format!("VISE/packages/car/{name}"));

        add_zip(&old, None, Some(&vise), None).unwrap();
        set_on(&pack("Old"), false, None, Some(&vise), None).unwrap();
        add_zip(&new, None, Some(&vise), None).unwrap();
        assert!(matches!(set_on(&pack("Old"), true, None, Some(&vise), None), Err(Why::Taken)));
        assert!(!pack("Old").on && has("scripts/new.luau") && !has("scripts/old.luau"));

        t.put("VISE/packages/car/plugin.log", b"a plugin's own");
        remove(&pack("New"), "2026-12-30", None, Some(&vise), None).unwrap();
        // (It broke off half way: one file is there already.)
        t.put("VISE/packages/car/vise.mod.json", br#"{ "id": "car" }"#);
        std::fs::remove_file(vise.join(".packs/Old.off/packages/car/vise.mod.json")).unwrap();
        set_on(&pack("Old"), true, None, Some(&vise), None).unwrap();
        assert!(pack("Old").on && has("vise.mod.json") && has("scripts/old.luau") && !has("scripts/new.luau"));

        remove(&pack("Old"), "2026-12-30", None, Some(&vise), None).unwrap();
        assert!(has("plugin.log") && !has("vise.mod.json"));
        assert!(!add_zip(&new, None, Some(&vise), None).unwrap().kept && has("scripts/new.luau") && has("plugin.log"));
    }

    /// What a package says of itself leads to no other folder, and without a name for it the folder's own counts.
    #[test]
    fn a_packages_name_leads_nowhere_else() {
        let t = Temp::new("package-name");
        let vise = t.0.join("VISE");
        let long = "x".repeat(65);
        for (n, id) in ["../../out", "..", "C:/x", r"a\\b", "nul", "COM1.x", "lib", "a.", "", "a b", &long].iter().enumerate() {
            let folder = format!("ok-{n}");
            let files = [("vise.mod.json", format!(r#"{{ "id": "{id}" }}"#)), ("scripts/a.luau", "return 1\n".to_owned())];
            let files = files.map(|(name, text)| (format!("{folder}/{name}"), text.into_bytes()));
            let zip = t.put(&format!("downloads/P{n}.zip"), &zip_writer::write(&files, (0, 0)).unwrap());
            add_zip(&zip, None, Some(&vise), None).unwrap();
            assert!(t.has(&format!("VISE/packages/{folder}/scripts/a.luau")), "{id}");
        }
        assert_eq!(std::fs::read_dir(vise.join("packages")).unwrap().count(), 11);
        for name in ["packages/car/../../out.luau", "packages/car/aux.luau", "packages/../vise.mod.json", "/packages/car/vise.mod.json", "packages/car/C:/a.luau"] {
            let zip = t.put("downloads/Bad.zip", &zip_writer::write(&[(name.into(), b"return 1\n".to_vec())], (0, 0)).unwrap());
            assert!(matches!(add_zip(&zip, None, Some(&vise), None), Err(Why::BadZip)), "{name}");
        }
        // A link in a package, and a file in one that is larger than any may be.
        let good = zip_writer::write(&[("packages/car/vise.mod.json".into(), br#"{ "id": "car" }"#.to_vec())], (0, 0)).unwrap();
        let list_at = good.windows(4).position(|four| four == [0x50, 0x4B, 0x01, 0x02]).unwrap();
        let (mut link, mut large) = (good.clone(), good);
        link[list_at + 5] = 3;
        link[list_at + 38..list_at + 42].copy_from_slice(&(0o120777u32 << 16).to_le_bytes());
        large[list_at + 24..list_at + 28].copy_from_slice(&(MAX_ZIP_ENTRY as u32 + 1).to_le_bytes());
        for bad in [link, large] {
            let zip = t.put("downloads/Bad.zip", &bad);
            assert!(matches!(add_zip(&zip, None, Some(&vise), None), Err(Why::BadZip)));
        }
        assert!(!vise.join("packages/car").exists());
    }

    /// VISE reads these in its own folder alone, so they go there; and they come out again without what the player has there.
    #[test]
    fn files_for_vises_file_plugin_lie_where_it_reads_them() {
        let t = Temp::new("vise-mods");
        let (mods, vise) = (t.0.join("mods"), t.0.join("VISE"));
        t.put("VISE/mods/stream/README.txt", b"VISE's own");
        t.put("VISE/mods/common/data/mine.meta", b"mine");
        t.put("src/Cars/mods/stream/adder/adder.zdr", b"car");
        t.put("src/Cars/mods/stream/README.txt", b"the pack's");
        t.put("src/Cars/mods/Common/data/handling.meta", b"handling");
        t.put("src/Cars/mods/platform/x.dat", b"x");
        t.put("src/Cars/mods/g/common.rpf", b"rpf");
        t.put("src/Cars/mods/Menu/settings.dat", b"a plain mod's");
        let pack = t.0.join("src/Cars");

        // VISE is off: said, and nothing is laid anywhere.
        assert!(matches!(add_dir(&pack, Some(&mods), None, None), Err(Why::ViseOff)));
        assert!(!mods.exists());

        let added = add_dir(&pack, Some(&mods), Some(&vise), None).unwrap();
        assert!(added.needs_vise);
        let theirs = ["VISE/mods/stream/adder/adder.zdr", "VISE/mods/common/data/handling.meta", "VISE/mods/platform/x.dat", "VISE/mods/g/common.rpf"];
        assert!(theirs.iter().all(|name| t.has(name)) && t.has("mods/Menu/settings.dat"));
        assert!(!["stream", "common", "platform", "g"].iter().any(|name| mods.join(name).exists()), "nobody reads them there");
        assert_eq!(std::fs::read(vise.join("mods/stream/README.txt")).unwrap(), b"VISE's own");

        let entry = || list(Some(&mods), Some(&vise)).0.remove(0);
        set_on(&entry(), false, Some(&mods), Some(&vise), None).unwrap();
        assert!(!theirs.iter().any(|name| t.has(name)) && t.has("VISE/mods/common/data/mine.meta"));
        set_on(&entry(), true, Some(&mods), Some(&vise), None).unwrap();
        assert!(theirs.iter().all(|name| t.has(name)));
        remove(&entry(), "2026-12-30", Some(&mods), Some(&vise), None).unwrap();
        assert!(!theirs.iter().any(|name| t.has(name)) && !vise.join("mods/g").exists());
        assert!(t.has("VISE/mods/common/data/mine.meta") && t.has("VISE/mods/stream/README.txt"));
    }

    /// Such files alone are a pack, too, with "Load mods" off as well; notes alone are none.
    #[test]
    fn a_pack_of_streamed_files_alone_needs_only_vise() {
        let t = Temp::new("stream-alone");
        let vise = t.0.join("VISE");
        let zip = zip_writer::write(&[("Car/mods/stream/adder.zdr".into(), b"car".to_vec())], (0, 0)).unwrap();
        let zip = t.put("downloads/Car.zip", &zip);
        assert!(add_zip(&zip, None, Some(&vise), None).unwrap().needs_vise);
        assert!(t.has("VISE/mods/stream/adder.zdr") && t.has("VISE/.packs/Car.pack"));
        remove(&list(None, Some(&vise)).0[0], "2026-12-30", None, Some(&vise), None).unwrap();
        assert!(!t.has("VISE/mods/stream/adder.zdr") && vise.join("mods/stream").is_dir(), "VISE looks for that folder");
        t.put("src/Notes/mods/stream/README.txt", b"notes");
        assert!(matches!(add_dir(&t.0.join("src/Notes"), None, Some(&vise), None), Err(Why::EmptyPack)));

        // A way out of the folder is refused here as everywhere.
        for name in ["mods/stream/../../out.zdr", "mods/g/C:/out.rpf", "mods/common/NUL.meta", "mods/platform//out.dat"] {
            let zip = t.put("downloads/Bad.zip", &zip_writer::write(&[(name.into(), b"x".to_vec())], (0, 0)).unwrap());
            assert!(matches!(add_zip(&zip, None, Some(&vise), None), Err(Why::BadZip)), "{name}");
        }
    }

    fn library(name: &str, lies: Beside, asks: &[&str], later: &[&str]) -> Library {
        let owned = |all: &[&str]| all.iter().map(|name| (*name).to_owned()).collect();
        Library { name: name.into(), lies, asks: owned(asks), later: owned(later) }
    }

    #[test]
    fn a_library_is_for_others_only_where_an_import_table_says_so() {
        use Beside::{Mods, Plugins};
        let of = |all: &[Library]| helpers(all).into_iter().collect::<Vec<_>>();
        let is = |all: &[(&str, bool)]| all.iter().map(|(name, plugin)| ((*name).to_owned(), *plugin)).collect::<Vec<_>>();
        // Over several steps, and for whom.
        let chain = |lies| [library("menu.asi", lies, &["hook.dll", "kernel32.dll"], &[]), library("hook.dll", Mods, &["base.dll"], &[]), library("base.dll", Mods, &[], &[])];
        assert_eq!(of(&chain(Mods)), is(&[("base.dll", false), ("hook.dll", false)]));
        assert_eq!(of(&chain(Plugins)), is(&[("base.dll", true), ("hook.dll", true)]));
        // A known name is no proof, nor is one that is asked for only later: such a one is found because it is loaded.
        assert!(of(&[library("filter.asi", Mods, &[], &[]), library("directml.dll", Mods, &[], &[])]).is_empty());
        assert!(of(&[library("filter.asi", Mods, &["directml.dll"], &[]), library("b.dll", Mods, &[], &["directml.dll"]), library("directml.dll", Mods, &[], &[])]).is_empty());
        // Two that ask only for one another, beside a mod that knows neither; an `.asi`; and one whose plugin has its own.
        assert!(of(&[library("a.dll", Mods, &["b.dll"], &[]), library("b.dll", Mods, &["a.dll"], &[]), library("menu.asi", Mods, &[], &[])]).is_empty());
        assert!(of(&[library("a.dll", Mods, &["b.asi"], &[]), library("b.asi", Mods, &[], &[])]).is_empty());
        assert!(of(&[library("a.asi", Plugins, &["b.dll"], &[]), library("b.dll", Plugins, &[], &[]), library("b.dll", Mods, &[], &[])]).is_empty());
    }

    #[test]
    fn what_a_plugin_asks_for_lies_beside_it_too_and_nothing_else_moves() {
        let file = |root, rel: &str, role| PlannedFile { root, rel: rel.into(), role, size: 1, src: SourceItem::Zip(0), cached: None };
        for for_a_plugin in [false, true] {
            let mut files = vec![file(Root::Plain, "Hook.dll", FileRole::Plain), file(Root::Plain, "Other.dll", FileRole::Plain), file(Root::Vise, "plugins/hook.dll.txt", FileRole::Asset)];
            mark_helpers(&mut files, &BTreeMap::from([("hook.dll".to_owned(), for_a_plugin)]), "Look");
            let now: Vec<_> = files.iter().map(|file| (file.root, &*file.rel, file.role)).collect();
            assert_eq!(now[..3], [(Root::Plain, "Hook.dll", FileRole::Asset), (Root::Plain, "Other.dll", FileRole::Plain), (Root::Vise, "plugins/hook.dll.txt", FileRole::Asset)]);
            assert_eq!(now[3..], [(Root::Vise, "plugins/Hook.dll", FileRole::Asset)][..usize::from(for_a_plugin)]);
        }
    }

    /// Only of packs that are on, and never a file of the player's.
    #[test]
    fn what_packs_brought_along_is_read_from_their_lists() {
        let t = Temp::new("along");
        let mods = t.0.join("mods");
        assert!(brought_along(&mods).is_empty());
        let list = |state: &str| format!("v1\nname=Look\nstate={state}\nneeds_vise=0\nskipped_batch=0\nfile=plain|Menu.asi|plain\nfile=plain|Hook.dll|asset\nfile=plain|data/Deep.dll|asset\nfile=plain|look.ini|asset\nfile=vise|plugins/Hook2.dll|asset\n");
        t.put("mods/.packs/Look.pack", list("on").as_bytes());
        assert_eq!(brought_along(&mods), HashSet::from(["hook.dll".to_owned()]));
        t.put("mods/.packs/Look.pack", list("off").as_bytes());
        assert!(brought_along(&mods).is_empty());
        // Without the switch a pack is laid in as ever.
        let zip = t.put("downloads/ML.zip", &zip_writer::write(&[("Menu.asi".into(), sample_dll()), ("DirectML.dll".into(), sample_dll())], (0, 0)).unwrap());
        add_zip(&zip, Some(&mods), None, None).unwrap();
        assert!(t.has("mods/DirectML.dll") && t.has("mods/Menu.asi") && brought_along(&mods).is_empty());
    }

    /// A file is written as `<its name>.new` first: one of the player's that is called so is neither written over nor taken away.
    #[test]
    fn a_new_file_of_the_players_stays() {
        let t = Temp::new("new-files");
        let vise = t.0.join("VISE");
        let mine = t.put("VISE/mods/common/b.meta.new", b"mine");
        let zip = zip_writer::write(&[("mods/common/a.meta".into(), b"a".to_vec()), ("mods/common/b.meta".into(), b"b".to_vec())], (0, 0)).unwrap();
        let zip = t.put("downloads/Cars.zip", &zip);
        assert!(matches!(add_zip(&zip, None, Some(&vise), None), Err(Why::Taken)));
        assert_eq!(std::fs::read(&mine).unwrap(), b"mine");
        assert!(!t.has("VISE/mods/common/a.meta") && !t.has("VISE/.packs/Cars.staging") && list(None, Some(&vise)).0.is_empty());
    }

    /// An install broke off, and the player unpacked the pack by hand afterwards: what is theirs stays. Without VISE's folder the list waits.
    #[test]
    fn what_was_unpacked_by_hand_after_a_broken_install_stays() {
        let t = Temp::new("by-hand");
        let mods = t.0.join("mods");
        let stage = t.put("mods/.packs/Cars.staging", b"v1\nname=Cars\nfile=plain|car.dll|plain\nfile=plain|half.dll|plain\n");
        t.put("mods/half.dll", b"ours");
        let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        let times = |created| {
            use std::os::windows::fs::FileTimesExt;
            std::fs::FileTimes::new().set_created(created).set_modified(created)
        };
        for file in [&stage, &mods.join("half.dll")] {
            File::options().write(true).open(file).unwrap().set_times(times(long_ago)).unwrap();
        }
        t.put("mods/car.dll", b"by hand");
        assert_eq!(cleanup_unfinished(Some(&mods), None), ["Cars"]);
        assert!(t.has("mods/car.dll") && !t.has("mods/half.dll") && !t.has("mods/.packs/Cars.staging"));
        t.put("mods/.packs/Two.staging", b"v1\nname=Two\nfile=vise|scripts/a.luau|script\n");
        assert!(cleanup_unfinished(Some(&mods), None).is_empty() && t.has("mods/.packs/Two.staging"));
    }

    /// A file the player puts where one of a pack's was stays there, whatever is done with the pack; and a pack cannot say that files of others are its own.
    #[test]
    fn a_file_of_the_players_in_a_packs_place_stays() {
        let t = Temp::new("players");
        let mods = t.0.join("mods");
        t.put("src/Cars/mods/car.dll", &sample_dll());
        t.put("src/Cars/mods/.packs/other.pack", b"v1\nname=other\nstate=on\nfile=plain|mine.dll|plain\n");
        add_dir(&t.0.join("src/Cars"), Some(&mods), None, None).unwrap();
        assert!(t.has("mods/car.dll") && !t.has("mods/.packs/other.pack"));
        let pack = || list(Some(&mods), None);
        assert_eq!((pack().0.len(), pack().1.len()), (1, 1));
        set_on(&pack().0[0], false, Some(&mods), None, None).unwrap();
        let mine = t.put("mods/car.dll", b"mine");
        let stays = || std::fs::read(&mine).unwrap() == b"mine" && t.has("mods/.packs/Cars.off/car.dll");
        assert!(pack().1.is_empty(), "the player's own is shown");
        set_on(&pack().0[0], true, Some(&mods), None, None).unwrap();
        assert!(pack().0[0].on && stays());
        set_on(&pack().0[0], false, Some(&mods), None, None).unwrap();
        assert!(!pack().0[0].on && stays());
        remove(&pack().0[0], "2026-12-30", Some(&mods), None, None).unwrap();
        assert!(std::fs::read(&mine).unwrap() == b"mine" && t.has("mods/removed-2026-12-30/Cars/plain/car.dll") && pack().0.is_empty());
    }

    #[test]
    fn disk_space_check_requires_pack_size_plus_two_gib() {
        let tmp = Temp::new("space");
        let mods = tmp.0.join("mods");
        let vise = tmp.0.join("VISE");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::create_dir_all(&vise).unwrap();

        let pack_bytes: u64 = 1_100 << 20;
        let exact = pack_bytes + MIN_FREE_HEADROOM;
        // Just below pack + 2 GiB is refused.
        assert!(matches!(
            check_disk_space_with(Some((&mods, pack_bytes)), None, |_| Some(exact - 1)),
            Err(Why::NoSpace)
        ));
        // Exactly pack + 2 GiB succeeds.
        assert!(check_disk_space_with(Some((&mods, pack_bytes)), None, |_| Some(exact)).is_ok());
        // Same volume sums both plain and vise bytes against the shared headroom.
        assert!(matches!(
            check_disk_space_with(Some((&mods, 600 << 20)), Some((&vise, 600 << 20)), |_| Some((1199 << 20) + MIN_FREE_HEADROOM)),
            Err(Why::NoSpace)
        ));
        // Zero plain bytes with non-zero vise bytes still checks vise volume.
        assert!(matches!(
            check_disk_space_with(Some((&mods, 0)), Some((&vise, 100 << 20)), |_| Some((99 << 20) + MIN_FREE_HEADROOM)),
            Err(Why::NoSpace)
        ));
    }

    #[test]
    fn cancelled_install_leaves_no_half_pack_or_staging() {
        let tmp = Temp::new("cancel-install");
        let mods = tmp.0.join("mods");
        let vise = tmp.0.join("VISE");
        tmp.put("VISE/scripts/mine.luau", b"-- player\nreturn 1\n");

        let zip_bytes = zip_writer::write(
            &[
                ("AbortPack/scripts/a.luau".into(), b"vise.log('a')\n".to_vec()),
                ("AbortPack/mods/textures/t.dgtex".into(), sample_dgtex()),
            ],
            (0, 0),
        )
        .unwrap();
        let zip_path = tmp.put("downloads/AbortPack.zip", &zip_bytes);

        let progress = Progress::new();
        progress.cancel();
        assert!(matches!(add_zip(&zip_path, Some(&mods), Some(&vise), Some(&progress)), Err(Why::Cancelled)));
        assert!(!tmp.has("VISE/scripts/a.luau"));
        assert!(!tmp.has("mods/textures/AbortPack/t.dgtex"));
        assert!(!tmp.has("mods/.packs/AbortPack.pack"));
        assert!(!tmp.has("mods/.packs/AbortPack.staging"));
        assert_eq!(std::fs::read(vise.join("scripts/mine.luau")).unwrap(), b"-- player\nreturn 1\n");
    }

    #[test]
    fn cleanup_unfinished_removes_crashed_staging_files_only_and_keeps_player_files() {
        let tmp = Temp::new("cleanup-staging");
        let mods = tmp.0.join("mods");
        let vise = tmp.0.join("VISE");

        // Simulate a process killed mid-install: two staged files + a .new temp + one player file.
        tmp.put("mods/textures/HalfPack/road.dgtex", b"half");
        tmp.put("mods/textures/HalfPack/road.dgtex.new", b"tmp");
        tmp.put("VISE/scripts/half.luau", b"vise.log('half')\n");
        tmp.put("VISE/scripts/player.luau", b"-- player\nreturn 1\n");
        tmp.put(
            "mods/.packs/HalfPack.staging",
            b"v1\nname=HalfPack\nfile=plain|textures/HalfPack/road.dgtex|texture\nfile=vise|scripts/half.luau|script\n",
        );

        // Also simulate a crash AFTER .pack already landed: only .staging goes, pack stays!
        tmp.put("mods/GoodMod.dll", &sample_dll());
        tmp.put("mods/.packs/GoodPack.pack", b"v1\nname=GoodPack\nstate=on\nneeds_vise=0\nskipped_batch=0\nfile=plain|GoodMod.dll|plain\n");
        tmp.put("mods/.packs/GoodPack.staging", b"v1\nname=GoodPack\nfile=plain|GoodMod.dll|plain\n");

        // While staging exists, list() hides the staged files and never lists HalfPack as an entry.
        let (before_entries, before_owned) = list(Some(&mods), Some(&vise));
        assert_eq!(before_entries.len(), 1);
        assert_eq!(before_entries[0].id, "GoodPack");
        assert!(before_owned.contains(&path_key(&vise.join("scripts/half.luau"))));

        let cleaned = cleanup_unfinished(Some(&mods), Some(&vise));
        assert!(!tmp.has("mods/textures/HalfPack/road.dgtex"));
        assert!(!tmp.has("mods/textures/HalfPack/road.dgtex.new"));
        assert!(!tmp.has("VISE/scripts/half.luau"));
        assert!(!tmp.has("mods/.packs/HalfPack.staging"));
        assert_eq!(std::fs::read(vise.join("scripts/player.luau")).unwrap(), b"-- player\nreturn 1\n");
        assert!(tmp.has("mods/GoodMod.dll") && tmp.has("mods/.packs/GoodPack.pack") && !tmp.has("mods/.packs/GoodPack.staging"));
        assert_eq!(cleaned, vec!["HalfPack".to_owned()]);
        let _ = take_cleaned_note();
    }

    #[test]
    fn progress_counts_files_for_add_switch_and_remove_and_skips_corrupt_zip_dgtex() {
        let tmp = Temp::new("progress");
        let mods = tmp.0.join("mods");
        let vise = tmp.0.join("VISE");

        let mut bad_dgtex = sample_dgtex();
        bad_dgtex[0] = b'B';
        let zip_bytes = zip_writer::write(
            &[
                ("ProgPack/scripts/one.luau".into(), b"vise.log('1')\n".to_vec()),
                ("ProgPack/mods/textures/good.dgtex".into(), sample_dgtex()),
                ("ProgPack/mods/textures/bad.dgtex".into(), bad_dgtex),
            ],
            (0, 0),
        )
        .unwrap();
        let zip_path = tmp.put("downloads/ProgPack.zip", &zip_bytes);

        let p_add = Progress::new();
        add_zip(&zip_path, Some(&mods), Some(&vise), Some(&p_add)).unwrap();
        assert_eq!(p_add.snapshot(), (3, 3));
        assert!(tmp.has("mods/textures/ProgPack/good.dgtex"));
        assert!(!tmp.has("mods/textures/ProgPack/bad.dgtex"));

        let entry = list(Some(&mods), Some(&vise)).0.remove(0);
        let p_off = Progress::new();
        set_on(&entry, false, Some(&mods), Some(&vise), Some(&p_off)).unwrap();
        assert_eq!(p_off.snapshot(), (2, 2));

        let entry = list(Some(&mods), Some(&vise)).0.remove(0);
        let p_rm = Progress::new();
        remove(&entry, "2026-12-30", Some(&mods), Some(&vise), Some(&p_rm)).unwrap();
        assert_eq!(p_rm.snapshot(), (2, 2));
    }
}
