//! Notes of which `.rpf` archive entries the player's game asks for (`XIAOHU_NATIVE_ARCHIVES_ASKED=1`, off by default).
//!
//! Counts by entry (the first packed piece of each `streams.rs` `read`/`read_many` call), keeps where it lies and the engine's words for its pieces, and groups entries by archive
//! `(plain_name, file.bytes, file.time)` in
//! `<cache>\textures-ahead\archives\asked-rpf.bin`, while also writing `<cache>\textures-ahead\archives\asked.bin` in `prepared::write_asked`'s exact format for
//! offline archive preparation (`TX\42`). When a game update changes an archive's size or write time, only that archive's stale entries are pruned so dead Ids
//! never crowd out the cap while unchanged archives keep their heat counts. Flushes cleanly on exit via `ending.rs` and logs the 50 % / 80 % hot-set curve.
//!
//! **So this is a list of what is worth preparing** ([`lists`]): the engine says of each thing where its pieces lie and how large they are when it asks for it, and these are the numbers it is
//! found by again. Nobody has to read the archives' own lists for it.
#![allow(dead_code, reason = "some helpers are for tests and offline tools")]

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
use zlib_rs::crc32::crc32;

use super::Patience;
use super::archives::{self, List, Short, Thing};
use super::files::File;
use super::prepared::{self, Id};
use super::reads::Packing;
use super::streams::Piece;

/// Subfolder inside `<cache>\textures-ahead` shared with `archives.rs` (`TX\41`/`42`).
pub(super) const FOLDER: &str = "archives";
const STATE_FILE: &str = "asked-rpf.bin";
const MAGIC: &[u8; 16] = b"xiaohu rpfask\x02\0\0";
/// 16 magic + 4 archive count + 4 crc32.
const HEAD: usize = 24;
/// Id (12) + count (1) + unpacked whole bytes (4) + where it lies (8) + of which kind its words are (1) + how many (2). Behind each its words (8 each).
const ENTRY: usize = 28;
/// Same 16 KiB floor as `prepared` and `textures_ahead`.
const LEAST: u32 = 16 << 10;
/// Cap on distinct asked archive entries (~5.2 MiB in `asked.bin`, ~23 MiB in `asked-rpf.bin`, some 45 MiB in memory).
const MOST: usize = 400_000;
const MOST_QUEUED: usize = 1 << 16;

/// Fast zero-allocation filter for the streaming hot path.
fn is_game_rpf(name: &str) -> bool {
    let bare = [r"\??\", r"\\?\", r"\?\"].iter().find_map(|prefix| name.strip_prefix(prefix)).unwrap_or(name);
    let on_game = bare.get(..2).is_some_and(|s| s.eq_ignore_ascii_case("g:")) || bare.get(..3).is_some_and(|s| s.eq_ignore_ascii_case("xg:"));
    on_game && name.len() >= 4 && name.as_bytes()[name.len() - 4..].eq_ignore_ascii_case(b".rpf")
}

/// Plain relative path for a read-only game `.rpf` archive (never `t:`, saves, or startup-only `shaders.rpf`).
fn plain_rpf(name: &str) -> Option<String> {
    let bare = [r"\??\", r"\\?\", r"\?\"].iter().find_map(|prefix| name.strip_prefix(prefix)).unwrap_or(name);
    let rest = if bare.get(..2).is_some_and(|s| s.eq_ignore_ascii_case("g:")) {
        &bare[2..]
    } else if bare.get(..3).is_some_and(|s| s.eq_ignore_ascii_case("xg:")) {
        &bare[3..]
    } else {
        return None;
    };
    let mut steps = Vec::new();
    for step in rest.to_lowercase().split(['\\', '/']) {
        match step {
            "" | "." => {}
            ".." => _ = steps.pop(),
            step => steps.push(step.to_owned()),
        }
    }
    let joined = steps.join("\\");
    if !joined.ends_with(".rpf")
        || joined == "shaders.rpf"
        || joined.ends_with(r"\shaders.rpf")
        || joined.starts_with(r"mods\")
        || joined.contains(r"\mods\")
    {
        return None;
    }
    Some(joined)
}

/// Something the game asks for: its first packed piece, by which it is known, and how many bytes its larger ones have.
struct Ask {
    file: &'static File,
    at: u64,
    stored: u32,
    bytes: u32,
    whole_bytes: u32,
    /// Where its first piece lies, the engine's words for all of them, and of which kind these are ([`Piece::of`]).
    place: u64,
    words: Box<[u64]>,
    kind: u8,
}

struct Watch {
    on: AtomicBool,
    ending: AtomicBool,
    queue: Mutex<Vec<Ask>>,
    wake: Condvar,
    ended: (Mutex<bool>, Condvar),
}

static WATCH: Watch = Watch {
    on: AtomicBool::new(false),
    ending: AtomicBool::new(false),
    queue: Mutex::new(Vec::new()),
    wake: Condvar::new(),
    ended: (Mutex::new(false), Condvar::new()),
};

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

impl Ask {
    /// What these words describe, one piece behind the other from `place` on; nothing if none of them is packed.
    fn of(file: &'static File, place: u64, words: &[u64], kind: u8) -> Option<Ask> {
        let (mut at, mut first, mut whole_bytes) = (place, None, 0u32);
        for &word in words {
            let piece = Piece::of(word, kind);
            if piece.packed {
                if first.is_none() {
                    first = Some((at, piece.stored, piece.bytes));
                }
                if piece.bytes >= LEAST {
                    whole_bytes = whole_bytes.saturating_add(piece.bytes);
                }
            }
            at += u64::from(piece.step);
        }
        let (at, stored, bytes) = first?;
        Some(Ask { file, at, stored, bytes, whole_bytes, place, words: words.into(), kind })
    }
}

/// Called from `streams.rs` (`read` and `read_many`). Records each archive entry by its first packed piece: how often, its total packed bytes (`>= LEAST`), where it lies, and its pieces.
pub(super) fn asks(file: &'static File, at: u64, words: &[u64], kind: u8) {
    if !WATCH.on.load(Relaxed) || file.each_by_itself() || !is_game_rpf(&file.name) {
        return;
    }
    let Some(ask) = Ask::of(file, at, words, kind) else { return };
    if let Ok(mut queue) = WATCH.queue.try_lock()
        && queue.len() < MOST_QUEUED
    {
        queue.push(ask);
    }
}

/// What is known of something that was asked for.
struct Known {
    /// How often: 1 to 255.
    count: u8,
    /// Unpacked bytes of its pieces from [`LEAST`] on.
    bytes: u32,
    /// As in [`Ask`].
    place: u64,
    words: Box<[u64]>,
    kind: u8,
}

#[derive(Default)]
struct Archive {
    bytes: u64,
    time: u64,
    /// By their first packed pieces.
    entries: HashMap<Id, Known>,
}

struct Hand {
    folder: PathBuf,
    archives: BTreeMap<String, Archive>,
    total: usize,
    changed: bool,
    saved: Instant,
    logged: Instant,
}

impl Hand {
    fn open(folder: PathBuf) -> Hand {
        let raw = std::fs::read(folder.join(STATE_FILE)).unwrap_or_default();
        let (archives, total) = decode(&raw);
        Hand { folder, archives, total, changed: false, saved: Instant::now(), logged: Instant::now() }
    }

    fn record(&mut self, ask: Ask) {
        let Some(name) = plain_rpf(&ask.file.name) else { return };
        let Some(id) = prepared::id(ask.file, ask.at, ask.stored, ask.bytes, Packing::Stream) else { return };
        let archive = self.archives.entry(name).or_insert_with(|| Archive { bytes: ask.file.bytes, time: ask.file.time, entries: HashMap::new() });
        if (archive.bytes, archive.time) != (ask.file.bytes, ask.file.time) {
            // (The archive changed on disk: drop its stale Ids so they never crowd out the cap.)
            self.total = self.total.saturating_sub(archive.entries.len());
            archive.entries.clear();
            (archive.bytes, archive.time) = (ask.file.bytes, ask.file.time);
            self.changed = true;
        }
        if ask.words.len() > usize::from(u16::MAX) {
            return;
        }
        if let Some(known) = archive.entries.get_mut(&id) {
            self.changed |= known.count < u8::MAX || ask.whole_bytes > known.bytes;
            known.count = known.count.saturating_add(1);
            known.bytes = known.bytes.max(ask.whole_bytes);
            // (Some are asked for by the piece as well as whole.)
            if ask.words.len() > known.words.len() {
                (known.place, known.words, known.kind) = (ask.place, ask.words, ask.kind);
                self.changed = true;
            }
        } else if self.total < MOST {
            archive.entries.insert(id, Known { count: 1, bytes: ask.whole_bytes, place: ask.place, words: ask.words, kind: ask.kind });
            self.total += 1;
            self.changed = true;
        }
    }

    fn flat_asked(&self) -> HashMap<Id, u8> {
        let mut flat: HashMap<Id, u8> = HashMap::with_capacity(self.total);
        for archive in self.archives.values() {
            for (&id, &Known { count, .. }) in &archive.entries {
                if count > 0 {
                    flat.entry(id).and_modify(|n| *n = (*n).max(count)).or_insert(count);
                }
            }
        }
        flat
    }

    fn save(&mut self) {
        self.saved = Instant::now();
        if !std::mem::take(&mut self.changed) {
            return;
        }
        if let Err(why) = std::fs::create_dir_all(&self.folder) {
            tracing::warn!("archives asked: cannot create {}: {why}", self.folder.display());
            return;
        }
        let encoded = encode(&self.archives);
        let tmp = self.folder.join("asked-rpf.new");
        let dst = self.folder.join(STATE_FILE);
        let wrote = Patience::of(Duration::from_secs(2)).with(|| std::fs::write(&tmp, &encoded)).and_then(|()| Patience::of(Duration::from_secs(2)).with(|| std::fs::rename(&tmp, &dst)));
        if let Err(why) = wrote {
            tracing::warn!("archives asked: cannot write {}: {why}", dst.display());
        }
        if let Err(why) = prepared::write_asked(&self.folder, &self.flat_asked()) {
            tracing::warn!("archives asked: cannot write asked.bin: {why}");
        }
    }

    /// One-line hot-set summary: unique & weighted read GiB, 50 % / 80 % cutoffs, and top archives.
    fn summary(&self) -> String {
        let mut all: Vec<(u64, u64)> = Vec::with_capacity(self.total);
        let mut by_archive: Vec<(&str, u64, u64)> = Vec::with_capacity(self.archives.len());
        let (mut unique_bytes, mut read_bytes) = (0u64, 0u64);
        for (name, archive) in &self.archives {
            let (mut arch_unique, mut arch_read) = (0u64, 0u64);
            for &Known { count, bytes, .. } in archive.entries.values() {
                let b = u64::from(bytes);
                let w = u64::from(count) * b;
                all.push((w, b));
                arch_unique += b;
                arch_read += w;
            }
            if arch_unique > 0 || !archive.entries.is_empty() {
                unique_bytes += arch_unique;
                read_bytes += arch_read;
                by_archive.push((name.as_str(), arch_read, arch_unique));
            }
        }
        all.sort_unstable_by(|(w1, b1), (w2, b2)| w2.cmp(w1).then(b1.cmp(b2)));
        let cut = |pct: u64| -> (usize, u64) {
            let target = read_bytes.saturating_mul(pct).div_ceil(100);
            let (mut seen_read, mut seen_unique) = (0u64, 0u64);
            for (i, &(w, b)) in all.iter().enumerate() {
                seen_read += w;
                seen_unique += b;
                if seen_read >= target {
                    return (i + 1, seen_unique);
                }
            }
            (all.len(), seen_unique)
        };
        let ((n50, b50), (n80, b80)) = (cut(50), cut(80));
        by_archive.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let gib = |bytes: u64| bytes as f64 / (1u64 << 30) as f64;
        let top: Vec<String> = by_archive.iter().take(6).map(|(name, r, u)| format!("{name} {:.2}/{:.2} GiB", gib(*r), gib(*u))).collect();
        format!(
            "archives asked: {} things ({:.2} GiB unique, {:.2} GiB read); 50% in {:.2} GiB ({n50} things), 80% in {:.2} GiB ({n80} things); top: {}",
            all.len(),
            gib(unique_bytes),
            gib(read_bytes),
            gib(b50),
            gib(b80),
            top.join(", ")
        )
    }
}

fn encode(archives: &BTreeMap<String, Archive>) -> Vec<u8> {
    let live: Vec<(&String, &Archive)> = archives.iter().filter(|(name, a)| !a.entries.is_empty() && u16::try_from(name.len()).is_ok()).collect();
    let mut out = Vec::with_capacity(HEAD + live.len() * 48);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(live.len() as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    for (name, archive) in live {
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&archive.bytes.to_le_bytes());
        out.extend_from_slice(&archive.time.to_le_bytes());
        out.extend_from_slice(&(archive.entries.len() as u32).to_le_bytes());
        for (&id, known) in &archive.entries {
            out.extend_from_slice(&id.to_bytes());
            out.push(known.count);
            out.extend_from_slice(&known.bytes.to_le_bytes());
            out.extend_from_slice(&known.place.to_le_bytes());
            out.push(known.kind);
            out.extend_from_slice(&(known.words.len() as u16).to_le_bytes());
            known.words.iter().for_each(|word| out.extend_from_slice(&word.to_le_bytes()));
        }
    }
    let sum = crc32(0, &out[HEAD..]);
    out[20..HEAD].copy_from_slice(&sum.to_le_bytes());
    out
}

fn decode(raw: &[u8]) -> (BTreeMap<String, Archive>, usize) {
    let empty = || (BTreeMap::new(), 0);
    if raw.len() < HEAD || raw[..16] != MAGIC[..] {
        return empty();
    }
    let word = |at: usize| u32::from_le_bytes(std::array::from_fn(|i| raw[at + i]));
    if crc32(0, &raw[HEAD..]) != word(20) {
        return empty();
    }
    let count = word(16) as usize;
    let (mut archives, mut total, mut at) = (BTreeMap::new(), 0usize, HEAD);
    for _ in 0..count {
        let Some(name_len) = raw.get(at..at + 2).map(|b| usize::from(u16::from_le_bytes([b[0], b[1]]))) else { return empty() };
        at += 2;
        let Some(name) = raw.get(at..at + name_len).and_then(|b| std::str::from_utf8(b).ok()) else { return empty() };
        at += name_len;
        let Some(meta) = raw.get(at..at + 20) else { return empty() };
        at += 20;
        let file_bytes = u64::from_le_bytes(std::array::from_fn(|i| meta[i]));
        let file_time = u64::from_le_bytes(std::array::from_fn(|i| meta[8 + i]));
        let n = u32::from_le_bytes(std::array::from_fn(|i| meta[16 + i])) as usize;
        if total.saturating_add(n) > MOST {
            return empty();
        }
        let mut entries = HashMap::with_capacity(n);
        for _ in 0..n {
            let Some(one) = raw.get(at..at + ENTRY) else { return empty() };
            at += ENTRY;
            let words = usize::from(u16::from_le_bytes([one[26], one[27]])) * 8;
            let Some(words) = raw.get(at..at + words) else { return empty() };
            at += words.len();
            let known = Known {
                count: one[12],
                bytes: u32::from_le_bytes(std::array::from_fn(|i| one[13 + i])),
                place: u64::from_le_bytes(std::array::from_fn(|i| one[17 + i])),
                kind: one[25],
                words: words.chunks_exact(8).map(|word| u64::from_le_bytes(std::array::from_fn(|i| word[i]))).collect(),
            };
            if known.count != 0 && entries.insert(Id::from_bytes(std::array::from_fn(|i| one[i])), known).is_none() {
                total += 1;
            }
        }
        archives.insert(name.to_owned(), Archive { bytes: file_bytes, time: file_time, entries });
    }
    if at != raw.len() {
        return empty();
    }
    (archives, total)
}

impl Archive {
    /// As the command wants it: whole things, in the order of the file.
    fn list(&self, name: String) -> List {
        let mut all: Vec<&Known> = self.entries.values().collect();
        all.sort_unstable_by_key(|known| (known.place, std::cmp::Reverse(known.words.len())));
        let (mut things, mut pieces, mut end) = (Vec::with_capacity(all.len()), Vec::new(), 0);
        for known in all {
            let (first, mut at) = (pieces.len(), known.place);
            for &word in known.words.iter() {
                let piece = Piece::of(word, known.kind);
                at += u64::from(piece.step);
                pieces.push(Short::of(&piece));
            }
            // (Some are asked for by the piece as well as whole. And nothing lies behind the end of the file.)
            if at <= end || at > self.bytes {
                pieces.truncate(first);
                continue;
            }
            end = at;
            things.push(Thing { place: known.place, first: first as u32, count: known.words.len() as u32, objects: 0, kind: archives::NO_TYPE });
        }
        List { name, bytes: self.bytes, time: self.time, things, pieces }
    }
}

/// What the player's game has asked for, one list for each archive, with the numbers it asked with. ([`archives::lists`] has the same of what archives say of themselves.) `folder`: that
/// for what is prepared.
pub(super) fn lists(folder: &Path) -> Vec<List> {
    /// (The game's scripts stay what they are.)
    const NOT_THESE: &str = "script.rpf";
    let raw = std::fs::read(folder.join(FOLDER).join(STATE_FILE)).unwrap_or_default();
    decode(&raw).0.into_iter().filter(|(name, _)| !name.ends_with(NOT_THESE)).map(|(name, archive)| archive.list(name)).collect()
}

/// Starts the low-overhead recorder thread (`XIAOHU_NATIVE_ARCHIVES_ASKED=1`, off by default).
pub(super) fn begins(folder: &Path) {
    const SAVES: Duration = Duration::from_secs(60);
    const LOGS: Duration = Duration::from_secs(60);
    let folder = folder.join(FOLDER);
    WATCH.ending.store(false, Relaxed);
    *lock(&WATCH.ended.0) = false;
    WATCH.on.store(true, Relaxed);
    let work = move || {
        // SAFETY: a plain order for this thread itself. (It writes some MiB a minute, and nobody waits for that.)
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
        let mut hand = Hand::open(folder);
        tracing::info!("archives asked: recording into {} ({} entries loaded; XIAOHU_NATIVE_ARCHIVES_ASKED=1)", hand.folder.display(), hand.total);
        while !WATCH.ending.load(Relaxed) {
            let batch = {
                let mut queue = lock(&WATCH.queue);
                if queue.is_empty() && !WATCH.ending.load(Relaxed) {
                    queue = WATCH.wake.wait_timeout(queue, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner()).0;
                }
                std::mem::take(&mut *queue)
            };
            for ask in batch {
                hand.record(ask);
            }
            if hand.saved.elapsed() >= SAVES {
                hand.save();
            }
            if hand.total > 0 && hand.logged.elapsed() >= LOGS {
                hand.logged = Instant::now();
                tracing::info!("{}", hand.summary());
            }
        }
        let rest = std::mem::take(&mut *lock(&WATCH.queue));
        for ask in rest {
            hand.record(ask);
        }
        hand.save();
        if hand.total > 0 {
            tracing::info!("{}", hand.summary());
        }
        *lock(&WATCH.ended.0) = true;
        WATCH.ended.1.notify_all();
    };
    if let Err(why) = std::thread::Builder::new().name("pc-rpf-asked".into()).spawn(work) {
        WATCH.on.store(false, Relaxed);
        tracing::warn!("archives asked: recorder thread did not start: {why}");
    }
}

/// Flushes what was asked for last when the game ends, waiting at most `limit`.
pub(super) fn ends(limit: Duration) {
    if !WATCH.on.load(Relaxed) {
        return;
    }
    {
        let _queue = lock(&WATCH.queue);
        WATCH.ending.store(true, Relaxed);
    }
    WATCH.wake.notify_all();
    let ended = lock(&WATCH.ended.0);
    let _ = WATCH.ended.1.wait_timeout_while(ended, limit, |done| !*done);
}

/// Removes both `asked-rpf.bin` and `archives/asked.bin`.
pub(super) fn forget(folder: &Path) -> io::Result<()> {
    let dir = folder.join(FOLDER);
    for name in [STATE_FILE, "asked.bin"] {
        match std::fs::remove_file(dir.join(name)) {
            Ok(()) => {}
            Err(why) if why.kind() == io::ErrorKind::NotFound => {}
            Err(why) => return Err(why),
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::files::tests::{Folder, bytes};
    use super::*;

    /// As the running game does it: these things of a file are asked for, each so often (where it lies, the engine's words of kind 2 for its pieces), and that is written down in `folder`,
    /// the one for what is prepared.
    pub(in crate::system) fn written_down(folder: &Path, file: &'static File, things: &[(u64, Vec<u64>, usize)]) {
        let mut hand = Hand::open(folder.join(FOLDER));
        for (place, words, often) in things {
            for _ in 0..*often {
                hand.record(Ask::of(file, *place, words, 2).unwrap());
            }
        }
        hand.save();
    }

    /// The command gets whole things in the order of the file, each once, with the numbers they were asked for with.
    #[test]
    fn what_was_asked_for_is_a_list_of_whole_things() {
        let folder = Folder::new("asked-lists");
        let ahead = folder.0.join("ahead");
        let file = folder.file("x64a.rpf", &bytes(1 << 20, 1)).file();
        // (Both lengths are multiples of 16; the two highest bits say that it is packed.)
        let word = |stored: u64, bytes: u64| bytes >> 4 | stored << 28 | 3 << 62;
        let whole = vec![word(0x4000, 0x1_0000), word(0x2000, 0x1_0000), word(0x100, 0x200)];
        let things = [
            (0x2_0000, vec![word(0x40, 0x80)], 1),
            // One of its pieces by itself, and all of it.
            (0x8010, whole[1..2].to_vec(), 2),
            (0x4010, whole.clone(), 3),
            // Behind the end of the file.
            (0xF_FFF0, vec![word(0x4000, 0x1_0000)], 1),
        ];
        written_down(&ahead, file, &things);
        let all = lists(&ahead);
        let [list] = &all[..] else { panic!("one archive, one list") };
        assert_eq!((list.name.as_str(), list.bytes, list.time), ("x64a.rpf", file.bytes, file.time));
        assert_eq!(list.things.iter().map(|thing| (thing.place, thing.first, thing.count)).collect::<Vec<_>>(), [(0x4010, 0, 3), (0x2_0000, 3, 1)]);
        assert_eq!(list.pieces.iter().map(|piece| (piece.stored(), piece.bytes(), piece.packed())).collect::<Vec<_>>(), [(0x4000, 0x1_0000, true), (0x2000, 0x1_0000, true), (0x100, 0x200, true), (0x40, 0x80, true)]);
        // How often each was: by its first packed piece, as the command looks for it.
        assert_eq!(prepared::asked(&ahead.join(FOLDER)).get(&prepared::id(file, 0x4010, 0x4000, 0x1_0000, Packing::Stream).unwrap()), Some(&3));
        // What the version before wrote down has no places: it counts as nothing.
        let state = ahead.join(FOLDER).join(STATE_FILE);
        let mut old = std::fs::read(&state).unwrap();
        old[13] = 1;
        std::fs::write(&state, old).unwrap();
        assert!(lists(&ahead).is_empty());
    }

    #[test]
    fn plain_rpf_accepts_game_archives_only() {
        assert_eq!(plain_rpf(r"g:\x64a.rpf").as_deref(), Some("x64a.rpf"));
        assert_eq!(plain_rpf("xg:/Data/./levels/Map.RPF").as_deref(), Some(r"data\levels\map.rpf"));
        assert_eq!(plain_rpf(r"\??\g:\pack\dlc\a.rpf").as_deref(), Some(r"pack\dlc\a.rpf"));
        for no in [r"g:\shaders.rpf", r"g:\data\shaders.rpf", r"t:\temp.rpf", r"c:\saves\a.rpf", r"g:\data\ttdb\a.ttpf", ""] {
            assert_eq!(plain_rpf(no), None, "{no}");
        }
    }

    #[test]
    fn asked_archives_round_trip_prunes_updated_archive_and_survives_damage() {
        let folder = Folder::new("asked-archives");
        let dir = folder.0.join("ahead").join(FOLDER);
        let a1 = folder.file("x64a.rpf", &bytes(4096, 1)).file();
        let b1 = folder.file("x64b.rpf", &bytes(4096, 2)).file();
        let mut hand = Hand::open(dir.clone());
        let id_a0 = prepared::id(a1, 0, 1000, 65536, Packing::Stream).unwrap();
        let id_b0 = prepared::id(b1, 0, 1000, 65536, Packing::Stream).unwrap();
        for _ in 0..4 {
            hand.record(Ask { file: a1, at: 0, stored: 1000, bytes: 65536, whole_bytes: 512 << 10, place: 0, words: Box::default(), kind: 2 });
        }
        hand.record(Ask { file: b1, at: 0, stored: 1000, bytes: 65536, whole_bytes: 256 << 10, place: 0, words: Box::default(), kind: 2 });
        hand.save();
        // Written in prepared::asked format for TX\42, and round-trips cleanly through asked-rpf.bin.
        let flat = prepared::asked(&dir);
        assert_eq!((flat.get(&id_a0).copied(), flat.get(&id_b0).copied()), (Some(4), Some(1)));
        let summary = hand.summary();
        assert!(summary.contains("2 things") && summary.contains("50% in ") && summary.contains("x64a.rpf"), "{summary}");
        // Reload and simulate a game update that changes x64a.rpf's size: stale x64a entries are pruned while x64b stays.
        let mut next = Hand::open(dir.clone());
        assert_eq!(next.total, 2);
        let a2 = folder.file("x64a.rpf", &bytes(8192, 3)).file();
        let id_a2 = prepared::id(a2, 64, 900, 65536, Packing::Stream).unwrap();
        next.record(Ask { file: a2, at: 64, stored: 900, bytes: 65536, whole_bytes: 128 << 10, place: 64, words: Box::default(), kind: 2 });
        next.save();
        let flat2 = prepared::asked(&dir);
        assert_eq!((flat2.get(&id_a0), flat2.get(&id_a2).copied(), flat2.get(&id_b0).copied()), (None, Some(1), Some(1)));
        assert_eq!(next.total, 2);
        // Empty, truncated, wrong-magic, or flipped-CRC state files never fail or panic.
        let state = dir.join(STATE_FILE);
        let good = std::fs::read(&state).unwrap();
        let mut flipped = good.clone();
        flipped[HEAD] ^= 0xFF;
        for bad in [&b""[..], &b"not rpfask"[..], &good[..good.len() - 3], &flipped[..]] {
            assert_eq!(decode(bad).1, 0);
        }
        forget(&folder.0.join("ahead")).unwrap();
        assert!(!state.exists() && !dir.join("asked.bin").exists());
    }
}
