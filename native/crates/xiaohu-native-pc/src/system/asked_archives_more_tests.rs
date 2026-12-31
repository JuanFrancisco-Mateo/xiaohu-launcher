use std::os::windows::ffi::OsStrExt;
use std::time::SystemTime;

use super::super::super::files::tests::{Folder, bytes};
use super::super::*;

/// Encodes a kind-2 piece word (`Piece::of(_, 2)`).
pub(in crate::system) fn word_kind2(stored: u32, step: u32, bytes: u32, packed: bool) -> u64 {
    debug_assert!(step >= stored && step - stored < 16 && step % 16 == 0 && bytes % 16 == 0);
    let unused = u64::from(step - stored);
    let how = if packed { 3u64 } else { 0 };
    (u64::from(bytes) >> 4) | (u64::from(step) << 28) | (unused << 58) | (how << 62)
}

/// Encodes a kind-3 piece word (`Piece::of(_, 3)`, compact 64 KiB format with implicit 16-byte step padding).
pub(in crate::system) fn word_kind3(stored: u32, bytes: u32, packed: bool) -> u64 {
    debug_assert!((1..=0x1_0000).contains(&stored) && (1..=0x1_0000).contains(&bytes));
    let low = u64::from((0x1_0000 - bytes) & 0xFFFF);
    let mid = u64::from((0x1_0000 - stored) & 0xFFFF);
    let how = if packed { 3u64 } else { 0 };
    low | (mid << 16) | (how << 60)
}

/// Encodes a kind-4 piece word (`Piece::of(_, 4)`, unaligned `bytes` up to 256 MiB - 1).
pub(in crate::system) fn word_kind4(stored: u32, step: u32, bytes: u32, packed: bool) -> u64 {
    debug_assert!(step >= stored && step - stored < 16 && step % 16 == 0 && bytes <= 0xFFF_FFFF);
    let unused = u64::from(step - stored);
    let how = if packed { 3u64 } else { 0 };
    u64::from(bytes) | (u64::from(step) << 24) | (unused << 52) | (how << 56)
}

/// Records things with explicit word `kind` (2, 3, or 4) into `<folder>\archives\asked-rpf.bin` and `asked.bin`.
pub(in crate::system) fn written_down_kind(folder: &Path, file: &'static File, things: &[(u64, Vec<u64>, u8, usize)]) {
    let mut hand = Hand::open(folder.join(FOLDER));
    for (place, words, kind, often) in things {
        for _ in 0..*often {
            hand.record(Ask::of(file, *place, words, *kind).unwrap());
        }
    }
    hand.save();
}

/// Word kinds 3 and 4, leading unpacked pieces, and upgrading a partial ask to a whole thing on the same first packed piece.
#[test]
fn kinds_3_and_4_unpacked_leading_piece_and_partial_to_whole_upgrade() {
    let folder = Folder::new("asked-kinds-34");
    let ahead = folder.0.join("ahead");
    let file = folder.file("x64a.rpf", &bytes(1 << 20, 11)).file();

    // Unpacked-only requests are never recorded for any kind.
    for (kind, word) in [(2u8, word_kind2(0x1000, 0x1000, 0x1000, false)), (3, word_kind3(0x1000, 0x1000, false)), (4, word_kind4(0x1000, 0x1000, 0x1000, false))] {
        assert!(Ask::of(file, 0x1000, &[word], kind).is_none(), "kind {kind}");
    }

    // Kind 3 with leading unpacked piece, non-16-aligned stored length (pad 0xB), and < 16 KiB trailing packed piece.
    let k3_words = vec![
        word_kind3(0x1000, 0x1000, false),
        word_kind3(0x3FF5, 0x8000, true),
        word_kind3(0x1FF3, 0x3000, true),
    ];
    let k3_place = 0x2000u64;
    let ask_partial = Ask::of(file, k3_place, &k3_words[..2], 3).unwrap();
    let ask_whole = Ask::of(file, k3_place, &k3_words, 3).unwrap();
    assert_eq!((ask_whole.at, ask_whole.stored, ask_whole.bytes, ask_whole.whole_bytes), (k3_place + 0x1000, 0x3FF5, 0x8000, 0x8000));
    assert_eq!((ask_partial.at, ask_partial.stored, ask_partial.bytes), (ask_whole.at, ask_whole.stored, ask_whole.bytes));

    // Kind 4 with non-16-aligned unpacked bytes and non-zero pad.
    let k4_words = vec![word_kind4(0x4003, 0x4010, 0x1_2345, true)];
    let k4_place = 0x2_0000u64;

    // Ask partial (2 words) twice, then whole (3 words) once: upgrades stored words and keeps count == 3.
    let mut hand = Hand::open(ahead.join(FOLDER));
    hand.record(Ask::of(file, k3_place, &k3_words[..2], 3).unwrap());
    hand.record(Ask::of(file, k3_place, &k3_words[..2], 3).unwrap());
    hand.record(Ask::of(file, k3_place, &k3_words, 3).unwrap());
    hand.record(Ask::of(file, k4_place, &k4_words, 4).unwrap());
    hand.save();

    let all = lists(&ahead);
    let [list] = &all[..] else { panic!("expected one list") };
    assert_eq!(list.things.iter().map(|t| (t.place, t.first, t.count)).collect::<Vec<_>>(), [(k3_place, 0, 3), (k4_place, 3, 1)]);
    assert_eq!(
        list.pieces.iter().map(|p| (p.stored(), p.step(), p.bytes(), p.packed())).collect::<Vec<_>>(),
        [
            (0x1000, 0x1000, 0x1000, false),
            (0x3FF5, 0x4000, 0x8000, true),
            (0x1FF3, 0x2000, 0x3000, true),
            (0x4003, 0x4010, 0x1_2345, true),
        ]
    );
    let id_k3 = prepared::id(file, k3_place + 0x1000, 0x3FF5, 0x8000, Packing::Stream).unwrap();
    let id_k4 = prepared::id(file, k4_place, 0x4003, 0x1_2345, Packing::Stream).unwrap();
    let flat = prepared::asked(&ahead.join(FOLDER));
    assert_eq!((flat.get(&id_k3).copied(), flat.get(&id_k4).copied()), (Some(3), Some(1)));
}

/// When all `MOST` entries have count >= 2, halving leaves `total == MOST` (never exceeds `MOST` so `decode` always succeeds), and the next new ask evicts the halved 1x entries; counts saturate at 255.
#[test]
fn all_hot_cap_halves_without_exceeding_most_and_saturates_at_255() {
    let folder = Folder::new("asked-all-hot");
    let ahead = folder.0.join("ahead");
    let dir = ahead.join(FOLDER);
    let file = folder.file("x64a.rpf", &bytes(1 << 20, 22)).file();
    let word = word_kind2(0x40, 0x40, 0x40, true);
    let mut hand = Hand::open(dir.clone());

    for i in 0..MOST {
        let place = i as u64 * 0x40;
        hand.record(Ask::of(file, place, &[word], 2).unwrap());
        hand.record(Ask::of(file, place, &[word], 2).unwrap());
    }
    assert_eq!(hand.total, MOST);

    // Every entry halves 2 -> 1 (none dropped); new entry stays out so `total` never exceeds `MOST`.
    let overflow_place = MOST as u64 * 0x40;
    hand.record(Ask::of(file, overflow_place, &[word], 2).unwrap());
    assert_eq!(hand.total, MOST);
    hand.save();

    let raw = std::fs::read(dir.join(STATE_FILE)).unwrap();
    let (decoded, total) = decode(&raw);
    assert_eq!((decoded.len(), total), (1, MOST), "saved file at cap must always decode back");
    let flat = prepared::asked(&dir);
    assert_eq!(flat.len(), MOST);
    assert!(flat.values().all(|&c| c == 1), "all counts should have halved from 2 to 1");
    assert!(flat.get(&prepared::id(file, overflow_place, 0x40, 0x40, Packing::Stream).unwrap()).is_none());

    // Next new entry halves all 1 -> 0 (evicted) and enters cleanly.
    let fresh_place = (MOST as u64 + 1) * 0x40;
    hand.record(Ask::of(file, fresh_place, &[word], 2).unwrap());
    assert_eq!(hand.total, 1);

    // Repeated hits saturate at u8::MAX (never wrap to 0).
    for _ in 0..260 {
        hand.record(Ask::of(file, fresh_place, &[word], 2).unwrap());
    }
    hand.save();
    let id_fresh = prepared::id(file, fresh_place, 0x40, 0x40, Packing::Stream).unwrap();
    assert_eq!(prepared::asked(&dir).get(&id_fresh).copied(), Some(u8::MAX));
    let all = lists(&ahead);
    assert_eq!((all.len(), all[0].things.len(), all[0].things[0].place), (1, 1, fresh_place));
}

/// `lists()` rejects `script.rpf`, `mods\`, `shaders.rpf`, traversal, and non-normalized names; `decode()` rejects trailing bytes and `> MOST`, skips zero-count entries; mtime-only archive updates prune stale entries.
#[test]
fn lists_filters_bad_names_decode_rejects_trailing_and_mtime_change_prunes() {
    assert_eq!(plain_rpf(r"g:\mods\a.rpf"), None);
    assert_eq!(plain_rpf(r"g:\pack\mods\a.rpf"), None);
    assert_eq!(plain_rpf(r"g:\levels\sub\..\a.rpf").as_deref(), Some(r"levels\a.rpf"));

    let folder = Folder::new("asked-filter-decode");
    let ahead = folder.0.join("ahead");
    let dir = ahead.join(FOLDER);
    std::fs::create_dir_all(&dir).unwrap();
    let file_a = folder.file("a.rpf", &bytes(64 << 10, 31)).file();
    let file_b = folder.file("b.rpf", &bytes(64 << 10, 32)).file();
    let word = word_kind2(0x400, 0x400, 0x4000, true);
    let id0 = prepared::id(file_a, 0x1000, 0x400, 0x4000, Packing::Stream).unwrap();
    let id1 = prepared::id(file_a, 0x2000, 0x400, 0x4000, Packing::Stream).unwrap();

    let mk_archive = || {
        let mut entries = HashMap::new();
        entries.insert(id0, Known { count: 3, bytes: 0x4000, place: 0x1000, words: vec![word].into_boxed_slice(), kind: 2 });
        entries.insert(id1, Known { count: 0, bytes: 0x4000, place: 0x2000, words: vec![word].into_boxed_slice(), kind: 2 });
        Archive { bytes: file_a.bytes, time: file_a.time, entries }
    };

    let mut map = BTreeMap::new();
    for name in [r"levels\good.rpf", "script.rpf", r"sub\script.rpf", r"mods\bad.rpf", "shaders.rpf", r"..\escape.rpf", r"Levels\Upper.rpf"] {
        map.insert(name.to_owned(), mk_archive());
    }
    let raw = encode(&map);
    std::fs::write(dir.join(STATE_FILE), &raw).unwrap();

    // Only `levels\good.rpf` survives name filtering, and the zero-count entry (`id1`) is skipped on decode.
    let kept = lists(&ahead);
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].name.as_str(), kept[0].things.len(), kept[0].things[0].place), (r"levels\good.rpf", 1, 0x1000));

    // Trailing byte after valid payload is rejected even with a matching CRC.
    let mut trailing = raw.clone();
    trailing.push(0xAA);
    let sum = crc32(0, &trailing[HEAD..]);
    trailing[20..HEAD].copy_from_slice(&sum.to_le_bytes());
    assert_eq!(decode(&trailing).1, 0);

    // Header claiming `n > MOST` is rejected even with a matching CRC.
    let mut single = BTreeMap::new();
    single.insert("a.rpf".to_owned(), mk_archive());
    let mut too_many = encode(&single);
    let n_at = HEAD + 2 + "a.rpf".len() + 16;
    too_many[n_at..n_at + 4].copy_from_slice(&((MOST as u32) + 1).to_le_bytes());
    let sum = crc32(0, &too_many[HEAD..]);
    too_many[20..HEAD].copy_from_slice(&sum.to_le_bytes());
    assert_eq!(decode(&too_many).1, 0);

    // Changing only `file.time` (same `file.bytes`) prunes stale entries of `a.rpf` while keeping `b.rpf`.
    let dir2 = folder.0.join("ahead2").join(FOLDER);
    let mut hand = Hand::open(dir2.clone());
    hand.record(Ask::of(file_a, 0x1000, &[word], 2).unwrap());
    hand.record(Ask::of(file_b, 0x1000, &[word], 2).unwrap());
    hand.save();

    let path_a = folder.0.join("a.rpf");
    std::fs::File::options()
        .write(true)
        .open(&path_a)
        .unwrap()
        .set_modified(SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    let wide: Vec<u16> = path_a.as_os_str().encode_wide().chain([0]).collect();
    let file_a2: &'static File = Box::leak(Box::new(File::open(&wide, r"g:\a.rpf").unwrap()));
    assert!(file_a2.bytes == file_a.bytes && file_a2.time != file_a.time);

    let mut hand2 = Hand::open(dir2.clone());
    hand2.record(Ask::of(file_a2, 0x3000, &[word], 2).unwrap());
    hand2.save();
    let flat = prepared::asked(&dir2);
    let id_a_old = prepared::id(file_a, 0x1000, 0x400, 0x4000, Packing::Stream).unwrap();
    let id_a_new = prepared::id(file_a2, 0x3000, 0x400, 0x4000, Packing::Stream).unwrap();
    let id_b = prepared::id(file_b, 0x1000, 0x400, 0x4000, Packing::Stream).unwrap();
    assert_eq!((flat.get(&id_a_old), flat.get(&id_a_new).copied(), flat.get(&id_b).copied()), (None, Some(1), Some(1)));
}
