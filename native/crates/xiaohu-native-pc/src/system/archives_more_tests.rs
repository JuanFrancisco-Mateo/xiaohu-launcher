use std::os::windows::ffi::OsStrExt;
use std::time::{Duration, SystemTime};

use super::super::super::files::File;
use super::super::super::files::tests::Folder;
use super::super::*;
use super::{Is, at_once, is_right, list, made, plain_read, word_of};

fn open_named(path: &std::path::Path, name: &str) -> &'static File {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    Box::leak(Box::new(File::open(&wide, name).unwrap()))
}

/// Nested archives at distinct bases in one file, torn/old-format/out-of-bounds records in `lists.bin`, and another game version of the same `.rpf` path.
#[test]
fn nested_archives_torn_lists_old_format_and_updated_game_version() {
    let folder = Folder::new("archives-tx49-lists");
    let kept = folder.0.join(FOLDER);
    let m0 = made(0);
    let offset = m0.file.len().next_multiple_of(4096);
    let mut m1 = made(offset);
    m1.file[..m0.file.len()].copy_from_slice(&m0.file);

    let combo_path = folder.0.join("combo.rpf");
    std::fs::write(&combo_path, &m1.file).unwrap();
    let combo = open_named(&combo_path, r"g:\levels\combo.rpf");
    assert_ne!(number(combo, 0), number(combo, offset as u64));

    let (t0, p0) = Table::of(&m0.list, Head::of(&m0.list).unwrap()).unwrap().things(0, combo.bytes).unwrap();
    let (t1, p1) = Table::of(&m1.list, Head::of(&m1.list).unwrap()).unwrap().things(offset as u64, combo.bytes).unwrap();
    let mut to = Lists::open(&kept).unwrap();
    to.add(combo, 0, &t0, &p0).unwrap();
    let first_end = to.end;
    to.add(combo, offset as u64, &t1, &p1).unwrap();
    drop(to);

    let (all, whole) = lists(&folder.0);
    assert!(whole && all.len() == 2);
    assert_eq!((all[0].name.as_str(), all[1].name.as_str()), (r"levels\combo.rpf", r"levels\combo.rpf"));
    let to_pieces = |list: &List| list.pieces.iter().map(|one| Piece { stored: one.stored(), step: one.step(), bytes: one.bytes(), packed: one.packed() }).collect::<Vec<_>>();
    is_right(&all[0].things, &to_pieces(&all[0]), &m0);
    is_right(&all[1].things, &to_pieces(&all[1]), &m1);
    assert_eq!(Lists::open(&kept).unwrap().known.len(), 2);

    let path = kept.join(FILE);
    let good = std::fs::read(&path).unwrap();

    // Empty lists.bin is whole and empty.
    std::fs::write(&path, b"").unwrap();
    let (empty, whole) = lists(&folder.0);
    assert!(whole && empty.is_empty());

    // Torn mid-header (< RECORD_HEAD): rejected and truncated to 0 by Lists::open.
    std::fs::write(&path, &good[..RECORD_HEAD - 1]).unwrap();
    let (torn, whole) = lists(&folder.0);
    assert!(!whole && torn.is_empty());
    let reopened = Lists::open(&kept).unwrap();
    assert_eq!((reopened.end, reopened.known.len()), (0, 0));
    drop(reopened);

    // Torn mid-record 2: keeps valid record 1, marks !whole, and Lists::open trims back to record 1.
    std::fs::write(&path, &good[..first_end as usize + RECORD_HEAD + 4]).unwrap();
    let (part, whole) = lists(&folder.0);
    assert!(!whole && part.len() == 1);
    let reopened = Lists::open(&kept).unwrap();
    assert_eq!((reopened.end, reopened.known.len()), (first_end, 1));
    drop(reopened);

    // Old or future record version byte (0 or 2): rejected and truncated to 0.
    for ver in [0u8, 2u8] {
        let mut old_ver = good.clone();
        old_ver[14] = ver;
        std::fs::write(&path, &old_ver).unwrap();
        let (got, whole) = lists(&folder.0);
        assert!(!whole && got.is_empty(), "version {ver}");
        let reopened = Lists::open(&kept).unwrap();
        assert_eq!((reopened.end, reopened.known.len()), (0, 0), "version {ver}");
    }

    // Corrupted CRC in record 1 header: rejected and truncated to 0.
    let mut bad_crc = good.clone();
    bad_crc[20] ^= 0x01;
    std::fs::write(&path, &bad_crc).unwrap();
    let (got, whole) = lists(&folder.0);
    assert!(!whole && got.is_empty());
    let reopened = Lists::open(&kept).unwrap();
    assert_eq!((reopened.end, reopened.known.len()), (0, 0));
    drop(reopened);

    // Structurally out-of-bounds thing (`first + count > pieces`) even with a matching CRC: rejected.
    let mut oob = record(combo, 0, &t0, &p0);
    let name_len = word(&oob, 56) as usize;
    let thing0 = (RECORD_HEAD + name_len).next_multiple_of(8);
    oob[thing0 + 12..thing0 + 16].copy_from_slice(&((p0.len() as u32) + 5).to_le_bytes());
    let sum = crc32(0, &oob[SUMMED..]);
    oob[20..SUMMED].copy_from_slice(&sum.to_le_bytes());
    assert!(list_of(&oob).is_none());
    std::fs::write(&path, &oob).unwrap();
    let (got, whole) = lists(&folder.0);
    assert!(!whole && got.is_empty());

    // Another game version of the same archive (changed mtime, then changed size) gets a fresh list entry.
    forget(&folder.0).unwrap();
    let ver_path = folder.0.join("ver.rpf");
    std::fs::write(&ver_path, &m0.file).unwrap();
    let f1 = open_named(&ver_path, r"g:\levels\ver.rpf");
    let watch = Watch::new();
    watch.on.store(true, Relaxed);
    let mut hand = Hand::new(&kept).unwrap();
    watch.was_read(&plain_read(f1, 0, &m0.list), &m0.list);
    at_once(&watch);
    hand.turn(&watch);
    assert_eq!(hand.to.known.len(), 1);

    std::fs::File::options()
        .write(true)
        .open(&ver_path)
        .unwrap()
        .set_modified(SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    let f2 = open_named(&ver_path, r"g:\levels\ver.rpf");
    assert!(f2.bytes == f1.bytes && f2.time != f1.time);
    watch.was_read(&plain_read(f2, 0, &m0.list), &m0.list);
    at_once(&watch);
    hand.turn(&watch);
    assert_eq!(hand.to.known.len(), 2);

    let mut bigger = m0.file.clone();
    bigger.resize(bigger.len() + 4096, 0);
    std::fs::write(&ver_path, &bigger).unwrap();
    let f3 = open_named(&ver_path, r"g:\levels\ver.rpf");
    assert_ne!(f3.bytes, f2.bytes);
    assert_ne!(number(f3, 0), number(f1, 0));
    assert_ne!(number(f3, 0), number(f2, 0));
    watch.was_read(&plain_read(f3, 0, &m0.list), &m0.list);
    at_once(&watch);
    hand.turn(&watch);
    assert_eq!(hand.to.known.len(), 3);
    drop(hand);

    let (all, whole) = lists(&folder.0);
    assert!(whole && all.len() == 3);
    assert_eq!(
        all.iter().map(|l| (l.bytes, l.time)).collect::<Vec<_>>(),
        vec![(f1.bytes, f1.time), (f2.bytes, f2.time), (f3.bytes, f3.time)]
    );
}

/// Non-`.rpf` files are ignored even with an RPF9 header, and a list that stays locked through all retries is given up cleanly.
#[test]
fn non_rpf_files_are_ignored_and_permanently_locked_list_gives_up() {
    let folder = Folder::new("archives-tx49-locked");
    let kept = folder.0.join(FOLDER);
    let m = made(0);

    let pool_file = folder.file("a.ttpf", &m.file).file();
    let rpf_file = folder.file("locked.rpf", &m.file).file();
    let locked: Vec<u8> = m.list.iter().enumerate().map(|(i, byte)| if i < HEAD { *byte } else { byte ^ 0x5A }).collect();

    let watch = Watch::new();
    watch.on.store(true, Relaxed);
    watch.was_read(&plain_read(pool_file, 0, &m.list), &m.list);
    assert!(lock(&watch.seen).is_empty(), "non-rpf file must be ignored");

    watch.was_read(&plain_read(rpf_file, 0, &locked), &locked);
    assert_eq!(lock(&watch.seen).len(), 1);
    let mut hand = Hand::new(&kept).unwrap();
    for _ in 0..WAITS.len() {
        at_once(&watch);
        hand.turn(&watch);
    }
    assert!(lock(&watch.seen).is_empty(), "permanently locked list must stop retrying");
    assert_eq!((hand.to.known.len(), hand.vain), (0, 1));
}

/// Builds a synthetic RPF9 table with arbitrary `cell` width (`1`, `2`, `4`), arbitrary first-part row kinds, and optional second-part `PIECES` rows.
fn build_custom_table(
    cell: usize,
    entries: usize,
    first_kinds: &[(u64, u16, Vec<Option<Vec<u8>>>)],
    include_pieces: bool,
    piece_entries: &[(usize, u8, Vec<u64>)],
) -> Vec<u8> {
    let own = first_kinds.len();
    let second_count = usize::from(include_pieces);
    let kinds = own + second_count;
    let cells_at = (HEAD + kinds * KIND).next_multiple_of(cell);
    let first_data_at = (cells_at + cell * entries * own).next_multiple_of(8);

    let mut first_cells = vec![0xFFu8; cell * entries * own];
    let mut first_buf = Vec::new();
    let mut first_meta = Vec::with_capacity(own);
    for (k, (_, stride, rows)) in first_kinds.iter().enumerate() {
        assert_eq!(rows.len(), entries);
        let offset = first_buf.len() as u32;
        let mut count = 0u32;
        for (e, row_opt) in rows.iter().enumerate() {
            if let Some(row) = row_opt {
                assert_eq!(row.len(), usize::from(*stride));
                let idx_bytes = count.to_le_bytes();
                let pos = cell * (e * own + k);
                first_cells[pos..pos + cell].copy_from_slice(&idx_bytes[..cell]);
                first_buf.extend_from_slice(row);
                count += 1;
            }
        }
        first_meta.push((count, offset));
    }
    let first_end = first_data_at + first_buf.len();

    let (second_cells_at, second_data_at, total_bytes) = if include_pieces {
        let sc = first_end.next_multiple_of(cell);
        let sd = (sc + cell * entries).next_multiple_of(8);
        let words_at = sd + piece_entries.len() * 8;
        let total_words: usize = piece_entries.iter().map(|(_, _, words)| words.len()).sum();
        (sc, sd, words_at + total_words * 8)
    } else {
        (first_end, first_end, first_end)
    };

    let mut out = vec![0u8; total_bytes];
    out[..4].copy_from_slice(&LETTERS);
    out[4..8].copy_from_slice(&(total_bytes as u32).to_le_bytes());
    out[8..12].copy_from_slice(&(first_end as u32).to_le_bytes());
    out[0x20..0x22].copy_from_slice(&(kinds as u16).to_le_bytes());
    out[0x22..0x24].copy_from_slice(&(second_count as u16).to_le_bytes());
    out[0x24..0x28].copy_from_slice(&(entries as u32).to_le_bytes());
    out[0x2C] = cell as u8;
    out[0x2D] = 1;

    for (k, ((hash, stride, _), &(count, offset))) in first_kinds.iter().zip(&first_meta).enumerate() {
        let at = HEAD + k * KIND;
        out[at..at + 8].copy_from_slice(&hash.to_le_bytes());
        out[at + 8..at + 12].copy_from_slice(&count.to_le_bytes());
        out[at + 12..at + 16].copy_from_slice(&offset.to_le_bytes());
        out[at + 16..at + 18].copy_from_slice(&stride.to_le_bytes());
    }
    out[cells_at..cells_at + first_cells.len()].copy_from_slice(&first_cells);
    out[first_data_at..first_data_at + first_buf.len()].copy_from_slice(&first_buf);

    if include_pieces {
        let at = HEAD + own * KIND;
        out[at..at + 8].copy_from_slice(&KINDS[PIECES].0.to_le_bytes());
        out[at + 8..at + 12].copy_from_slice(&(piece_entries.len() as u32).to_le_bytes());
        out[at + 12..at + 16].copy_from_slice(&0u32.to_le_bytes());
        out[at + 16..at + 18].copy_from_slice(&8u16.to_le_bytes());
        out[second_cells_at..second_cells_at + cell * entries].fill(0xFF);

        let mut next_word = second_data_at + piece_entries.len() * 8;
        for (r, (e, how, words)) in piece_entries.iter().enumerate() {
            let idx_bytes = (r as u32).to_le_bytes();
            let cpos = second_cells_at + cell * e;
            out[cpos..cpos + cell].copy_from_slice(&idx_bytes[..cell]);
            let rpos = second_data_at + r * 8;
            out[rpos..rpos + 4].copy_from_slice(&((next_word - rpos) as u32).to_le_bytes());
            out[rpos + 4..rpos + 6].copy_from_slice(&(words.len() as u16).to_le_bytes());
            out[rpos + 7] = *how;
            for &word in words {
                out[next_word..next_word + 8].copy_from_slice(&word.to_le_bytes());
                next_word += 8;
            }
        }
    }
    out
}

fn resource_row(place: u64, stored: u64, kind: u8) -> Vec<u8> {
    let mut row = vec![0u8; 24];
    row[0..4].copy_from_slice(&0x100u32.to_le_bytes());
    row[4..8].copy_from_slice(&0x200u32.to_le_bytes());
    row[8..12].copy_from_slice(&((stored / 16) as u32).to_le_bytes());
    row[12..16].copy_from_slice(&((place / 16) as u32).to_le_bytes());
    row[16] = kind;
    row
}

/// Every `Head::read` rejection reason, `in_words`, unaligned magic skip, file-bound rejection, and `Notes::turns` cap at 12.
#[test]
fn head_read_rejection_reasons_notes_cap_and_unaligned_skip() {
    let m = made(0);
    let good = m.list[..HEAD].to_vec();
    assert!(Head::read(&good).is_ok());
    assert!(in_words(&good).contains("cell 1 flags 0x01"));
    assert_eq!(in_words(&good[..10]), "too short");

    assert_eq!(Head::read(&good[..HEAD - 1]), Err("the read ends within its head"));

    let mut bad_magic = good.clone();
    bad_magic[0] ^= 1;
    assert_eq!(Head::read(&bad_magic), Err("other letters"));

    let mut no_kinds_flag = good.clone();
    no_kinds_flag[0x2D] &= !1;
    assert_eq!(Head::read(&no_kinds_flag), Err("it has no table of kinds"));

    for bad_cell in [0u8, 3, 8] {
        let mut h = good.clone();
        h[0x2C] = bad_cell;
        assert_eq!(Head::read(&h), Err("its cells have another length"), "cell {bad_cell}");
    }

    let mut first_gt_bytes = good.clone();
    first_gt_bytes[8..12].copy_from_slice(&((m.list.len() as u32) + 16).to_le_bytes());
    assert_eq!(Head::read(&first_gt_bytes), Err("its numbers do not fit each other"));

    let mut too_long = good.clone();
    too_long[4..8].copy_from_slice(&((LONGEST as u32) + 16).to_le_bytes());
    assert_eq!(Head::read(&too_long), Err("its numbers do not fit each other"));

    let mut second_gt_kinds = good.clone();
    second_gt_kinds[0x22..0x24].copy_from_slice(&9u16.to_le_bytes());
    assert_eq!(Head::read(&second_gt_kinds), Err("its numbers do not fit each other"));

    // Watch::was_read skips unaligned magic (offset 8), logs "longer than its file" at offset 16, and caps stored diagnostics at 12.
    let folder = Folder::new("archives-head-reasons");
    let mut buf = vec![0u8; 4096];
    buf[8..12].copy_from_slice(&LETTERS);
    let mut past_end = good.clone();
    past_end[4..8].copy_from_slice(&(8192u32).to_le_bytes());
    buf[16..16 + HEAD].copy_from_slice(&past_end);
    for i in 0..15usize {
        let at = 256 + i * 128;
        buf[at..at + HEAD].copy_from_slice(&no_kinds_flag);
    }
    let file = folder.file("diag.rpf", &buf).file();
    let watch = Watch::new();
    watch.on.store(true, Relaxed);
    watch.was_read(&plain_read(file, 0, &buf), &buf);

    assert!(lock(&watch.seen).is_empty());
    assert_eq!(watch.notes.turned.load(Relaxed), 16);
    assert_eq!(lock(&watch.notes.first).len(), 12);
    let line = watch.notes.line();
    assert!(line.contains("16 began like one and are none: ") && line.contains("it is longer than its file"), "{line}");
}

/// `Table::of` and `Table::things` diagnostics: `THIRD` kind (`0x4EAA16DD829995BC`), >1% vs <=1% error threshold, bad cells/words/zero-byte pieces, and cell widths 2 and 4.
#[test]
fn table_rejection_reasons_third_kind_one_percent_threshold_and_wide_cells() {
    let valid_piece = Piece { stored: 0x1000, step: 0x1000, bytes: 0x4000, packed: true };
    let valid_word = word_of(&valid_piece);
    let third_row = vec![0x11, 0, 0, 0, 0x20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x02, 0x01];

    // Table with only THIRD + PIECES (no RESOURCE/PLAIN): recognized as open, NOT "locked still".
    let only_third = build_custom_table(
        1,
        1,
        &[(THIRD, 16, vec![Some(third_row.clone())])],
        true,
        &[(0, 2, vec![valid_word])],
    );
    let head_third = Head::read(&only_third).unwrap();
    assert_eq!(Table::of(&only_third[..only_third.len() - 1], head_third).err(), Some("it is not whole"));
    assert_eq!(
        Table::of(&only_third, head_third).err(),
        Some("it is open, and has neither of the two kinds of rows that say where something lies")
    );

    // Table with unknown hashes only: reported as "it is locked still".
    let unknown_only = build_custom_table(1, 1, &[(0x1122_3344_5566_7788, 16, vec![Some(vec![0; 16])])], false, &[]);
    assert_eq!(Table::of(&unknown_only, Head::read(&unknown_only).unwrap()).err(), Some("it is locked still"));

    // 2 entries: 1 valid RESOURCE + 1 THIRD-only with PIECES (50% > 1%) -> fails naming THIRD hash and kinds list.
    let two_bad = build_custom_table(
        1,
        2,
        &[
            (KINDS[RESOURCE].0, 24, vec![Some(resource_row(0x1000, 0x1010, 2)), None]),
            (THIRD, 16, vec![None, Some(third_row.clone())]),
        ],
        true,
        &[(0, 2, vec![valid_word]), (1, 2, vec![valid_word])],
    );
    let err = Table::of(&two_bad, Head::read(&two_bad).unwrap()).unwrap().things(0, 1 << 20).unwrap_err();
    assert!(
        err.contains("1 of its 2 entries do not add up")
            && err.contains("it has pieces, and lies nowhere")
            && err.contains("0x4eaa16dd829995bc")
            && err.contains("its kinds of rows:"),
        "{err}"
    );

    // 100 entries: 99 valid RESOURCE + 1 THIRD-only with PIECES (1% <= 1%) -> succeeds with 99 things.
    let mut res_rows = Vec::with_capacity(100);
    let mut third_rows = Vec::with_capacity(100);
    let mut p_entries = Vec::with_capacity(100);
    for i in 0..100usize {
        if i == 99 {
            res_rows.push(None);
            third_rows.push(Some(third_row.clone()));
        } else {
            res_rows.push(Some(resource_row(0x2000 + (i as u64) * 0x2000, 0x1010, 2)));
            third_rows.push(None);
        }
        p_entries.push((i, 2, vec![valid_word]));
    }
    let hundred = build_custom_table(
        1,
        100,
        &[(KINDS[RESOURCE].0, 24, res_rows), (THIRD, 16, third_rows)],
        true,
        &p_entries,
    );
    let (ok_things, _) = Table::of(&hundred, Head::read(&hundred).unwrap()).unwrap().things(0, 1 << 22).unwrap();
    assert_eq!(ok_things.len(), 99);

    // Zero-byte piece, piece words behind list, and cell pointing behind list.
    let zero_piece = build_custom_table(
        1,
        1,
        &[(KINDS[RESOURCE].0, 24, vec![Some(resource_row(0x1000, 0x1010, 2))])],
        true,
        &[(0, 2, vec![0u64])],
    );
    let err_zero = Table::of(&zero_piece, Head::read(&zero_piece).unwrap()).unwrap().things(0, 1 << 20).unwrap_err();
    assert!(err_zero.contains("a piece of it has no bytes"), "{err_zero}");

    let mut bad_words = build_custom_table(
        1,
        1,
        &[(KINDS[RESOURCE].0, 24, vec![Some(resource_row(0x1000, 0x1010, 2))])],
        true,
        &[(0, 2, vec![valid_word])],
    );
    let head_bw = Head::read(&bad_words).unwrap();
    let second_data = (head_bw.first.next_multiple_of(1) + 1).next_multiple_of(8);
    bad_words[second_data..second_data + 4].copy_from_slice(&(0x0010_0000u32).to_le_bytes());
    let err_words = Table::of(&bad_words, head_bw).unwrap().things(0, 1 << 20).unwrap_err();
    assert!(err_words.contains("its pieces are behind the list"), "{err_words}");

    let mut bad_cell = build_custom_table(
        1,
        1,
        &[(KINDS[RESOURCE].0, 24, vec![Some(resource_row(0x1000, 0x1010, 2))])],
        true,
        &[(0, 2, vec![valid_word])],
    );
    let head_bc = Head::read(&bad_cell).unwrap();
    let first_cells = head_bc.table + head_bc.kinds * KIND;
    bad_cell[first_cells] = 0xFE;
    let err_cell = Table::of(&bad_cell, head_bc).unwrap().things(0, 1 << 20).unwrap_err();
    assert!(err_cell.contains("it points behind the list"), "{err_cell}");

    // Cell widths 2 and 4 parse accurately.
    for cell in [2usize, 4] {
        let rows = (0..3u64).map(|i| Some(resource_row(0x2000 + i * 0x2000, 0x1010, 0x49))).collect();
        let pieces: Vec<_> = (0..3usize).map(|i| (i, 2u8, vec![valid_word])).collect();
        let tbl = build_custom_table(cell, 3, &[(KINDS[RESOURCE].0, 24, rows)], true, &pieces);
        let head = Head::read(&tbl).unwrap();
        assert_eq!((head.cell, head.entries), (cell, 3));
        let (things, got_pieces) = Table::of(&tbl, head).unwrap().things(0, 1 << 20).unwrap();
        assert_eq!((things.len(), got_pieces.len()), (3, 3));
        assert_eq!(things.iter().map(|t| (t.place, t.kind)).collect::<Vec<_>>(), [(0x2010, 0x49), (0x4010, 0x49), (0x6010, 0x49)]);
    }
}

/// Outer list discovery (`Table::inner` + `Hand::looks_into`) keeps only valid nested `.rpf` entries, skips locked/short/piece-bearing/garbage/oversized entries, re-scans without duplicating known outer records, and stops on `watch.ending`.
#[test]
fn nested_inner_discovery_filters_candidates_rescans_known_outer_and_stops_on_ending() {
    let folder = Folder::new("archives-tx79-inner-filter");
    let inner = made(0);
    let inner_len = inner.file.len().next_multiple_of(16);
    let sample_piece = Piece { stored: 0x100, step: 0x100, bytes: 0x200, packed: true };

    let mk_outer = |places: [u64; 6]| {
        let entries = [
            (Is::Plain, places[0], Vec::new()),
            (Is::Plain, places[1], vec![sample_piece]),
            (Is::Locked, places[2], Vec::new()),
            (Is::Plain, places[3], Vec::new()),
            (Is::Plain, places[4], Vec::new()),
            (Is::Plain, places[5], Vec::new()),
        ];
        let (mut out, _) = list(&entries);
        let n = entries.len();
        let cells = HEAD + 4 * KIND;
        let rows = (cells + n * 3).next_multiple_of(8);
        let plain_base = rows + n * 24;
        for (idx, stored_bytes) in [(0usize, inner_len), (2, inner_len), (3, 32usize), (4, 0x100), (5, 0x100)] {
            let r = plain_base + idx * 24;
            out[r + 8..r + 16].copy_from_slice(&(stored_bytes as u64 / 16).to_le_bytes());
        }
        out
    };

    let outer_len = mk_outer([0; 6]).len().next_multiple_of(4096);
    let p0 = outer_len;
    let p1 = (p0 + inner_len).next_multiple_of(4096);
    let p2 = (p1 + 0x100).next_multiple_of(4096);
    let p3 = (p2 + inner_len).next_multiple_of(4096);
    let p4 = (p3 + 0x100).next_multiple_of(4096);
    let p5 = (p4 + 0x100).next_multiple_of(4096);
    let total_len = (p5 + 0x200).next_multiple_of(16);

    let outer = mk_outer([p0 as u64, p1 as u64, p2 as u64, p3 as u64, p4 as u64, p5 as u64]);
    let mut all = vec![0u8; total_len];
    all[..outer.len()].copy_from_slice(&outer);
    // Entry 0: real nested .rpf (locked after HEAD on disk).
    all[p0..p0 + inner.file.len()].copy_from_slice(&inner.file);
    all[p0 + HEAD..p0 + inner.list.len()].iter_mut().for_each(|b| *b ^= 0x5A);
    // Entry 2: locked entry with a valid RPF9 header on disk (must be ignored by Table::inner).
    all[p2..p2 + inner.file.len()].copy_from_slice(&inner.file);
    // Entry 4: non-RPF9 garbage bytes >= 64 (must be skipped by looks_into).
    all[p4..p4 + 0x100].fill(0x55);
    // Entry 5: RPF9 header claiming head.bytes = 16 MiB > file.bytes (must be skipped by looks_into).
    let mut oversize_head = inner.list[..HEAD].to_vec();
    oversize_head[4..8].copy_from_slice(&(16u32 << 20).to_le_bytes());
    all[p5..p5 + HEAD].copy_from_slice(&oversize_head);

    let file = folder.file("outer.rpf", &all).file();
    let watch = Watch::new();
    watch.on.store(true, Relaxed);
    watch.was_read(&plain_read(file, 0, &outer), &outer);

    let mut hand = Hand::new(&folder.0.join(FOLDER)).unwrap();
    at_once(&watch);
    hand.turn(&watch);

    // Outer list is written once, and ONLY entry 0 (p0) is discovered as a nested archive.
    assert_eq!(hand.to.known.len(), 1);
    assert_eq!(lock(&watch.seen).values().map(|s| (s.base, s.parts.len())).collect::<Vec<_>>(), [(p0 as u64, 0)]);

    // Re-seeing the already-known outer list still scans inner archives without duplicating the outer record in lists.bin.
    lock(&watch.seen).clear();
    watch.was_read(&plain_read(file, 0, &outer), &outer);
    at_once(&watch);
    hand.turn(&watch);
    assert_eq!(lists(&folder.0).0.len(), 1);
    assert_eq!(lock(&watch.seen).values().map(|s| s.base).collect::<Vec<_>>(), [p0 as u64]);

    // When `watch.ending` is set, `looks_into` stops early without adding candidates.
    lock(&watch.seen).clear();
    watch.ending.store(true, Relaxed);
    hand.looks_into(&watch, file, 0, &[p0 as u64]);
    assert!(lock(&watch.seen).is_empty());
}
