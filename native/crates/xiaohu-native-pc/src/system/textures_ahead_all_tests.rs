use std::os::windows::ffi::OsStrExt;
use std::time::{Duration, SystemTime};

use super::super::super::super::archives::tests::{Made, made, written_down};
use super::super::super::super::asked_archives::tests::more::{word_kind2, word_kind3, word_kind4, written_down_kind};
use super::super::super::super::files::File;
use super::super::super::super::files::tests::{bytes, stream};
use super::super::super::super::prepared::Prepared;
use super::super::super::*;
use super::super::Game;
use super::{ALL, NAME, game, job, open, there};

fn add_archive(game: &Game, rel: &str, base: usize) -> Made {
    let m = made(base);
    let path = game.at.0.join("game").join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, &m.file).unwrap();
    written_down(&game.at.0.join("ahead"), &game.at.0.join("game"), rel, &m);
    m
}

fn open_archive_file(game: &Game, rel: &str) -> &'static File {
    let path = game.at.0.join("game").join(rel);
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    Box::leak(Box::new(File::open(&wide, &format!(r"g:\{rel}")).unwrap()))
}

/// Torn and old-version `lists.bin` files keep their valid prefix on `--state` and `Prepare` without deleting `lists.bin` (left for `Lists::open` to trim on next start), never block texture pools, and mismatched/missing/mod/shader archive entries fall out cleanly.
#[test]
fn torn_or_old_archive_list_keeps_valid_prefix_and_never_blocks_pools() {
    let game = Game::new("ahead-tx49-torn-old");
    let _a = add_archive(&game, r"levels\a.rpf", 0);
    let _b = add_archive(&game, r"levels\b.rpf", 0);
    let lists_path = game.at.0.join("ahead").join(archives::FOLDER).join("lists.bin");
    let good = std::fs::read(&lists_path).unwrap();

    // Tear record 2 at the tail: `--state` sees valid record 1 and leaves `lists.bin` in place.
    std::fs::write(&lists_path, &good[..good.len() - 5]).unwrap();
    let st = job(&game, What::State, Some(Choice::Everything), ALL).state().unwrap();
    assert!(st.contains(r#""lists":1"#), "{st}");
    assert!(lists_path.exists(), "--state must not delete lists.bin");

    // `Prepare` uses valid record 1 (pools 10 + archive a 6 = 16) and leaves `lists.bin` in place for `Lists::open` to trim on next start.
    assert_eq!(job(&game, What::Prepare, Some(Choice::Everything), ALL).does(), Ok(None));
    assert_eq!((game.right(), there(&game)), (10, 16));
    assert!(lists_path.exists(), "Prepare must leave lists.bin for Lists::open to trim");

    // Old format version byte (2) in `lists.bin`: pools still prepare cleanly and `lists.bin` stays for `Lists::open` to trim on next start.
    assert_eq!(job(&game, What::Delete, None, None).does(), Ok(None));
    let mut old_ver = good.clone();
    old_ver[14] = 2;
    std::fs::write(&lists_path, &old_ver).unwrap();
    assert_eq!(job(&game, What::Prepare, Some(Choice::Everything), ALL).does(), Ok(None));
    assert_eq!((game.right(), there(&game)), (10, 10));
    assert!(lists_path.exists());

    // Next start (`add_archive` -> `Lists::open`) trims the old-version file cleanly and records 6 mixed-version archives:
    // 1 current + 1 changed mtime + 1 changed size + 1 missing + 1 shaders.rpf + 1 mods\ archive.
    let _ok = add_archive(&game, r"levels\good.rpf", 0);
    let _t = add_archive(&game, r"levels\old_time.rpf", 0);
    let _s = add_archive(&game, r"levels\old_size.rpf", 0);
    let _gone = add_archive(&game, r"levels\gone.rpf", 0);
    let _sh = add_archive(&game, "shaders.rpf", 0);
    let _md = add_archive(&game, r"mods\modded.rpf", 0);
    assert!(archives::lists(&game.at.0.join("ahead")).1, "Lists::open must have trimmed old-version prefix before appending");

    let time_path = game.at.0.join("game").join(r"levels\old_time.rpf");
    std::fs::File::options()
        .write(true)
        .open(&time_path)
        .unwrap()
        .set_modified(SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    let size_path = game.at.0.join("game").join(r"levels\old_size.rpf");
    let mut grown = std::fs::read(&size_path).unwrap();
    grown.resize(grown.len() + 4096, 0);
    std::fs::write(&size_path, &grown).unwrap();
    std::fs::remove_file(game.at.0.join("game").join(r"levels\gone.rpf")).unwrap();

    let (_, pieces, counts) = open(&game);
    assert_eq!(counts, [1, 5], "only levels\\good.rpf should match");
    assert_eq!(pieces.len(), 16, "10 pool pieces + 6 pieces of levels\\good.rpf");
}

/// Preparing pools + multiple archives can be stopped mid-way, reports `part` with byte-exact partial pieces, and resumes cleanly to `ready` and `--check` green.
#[test]
fn world_preparation_stops_midway_and_resumes_to_byte_exact_ready() {
    let game = Game::new("ahead-tx49-stop-go");
    let mut archives_made = Vec::new();
    for i in 0..10usize {
        let rel = format!(r"levels\w{i}.rpf");
        let m = add_archive(&game, &rel, 0);
        archives_made.push((rel, m));
    }
    let prep = job(&game, What::Prepare, Some(Choice::Everything), ALL);
    let laid = || std::fs::metadata(prep.folder.join("part-000.bin")).map_or(0, |part| part.len());

    // Break off after pools (~1 MiB) plus a few archives (> 1.5 MiB) are laid in.
    let mut ends = || (laid() > 1_500_000).then_some(Ends::Asked);
    assert_eq!(prep.prepares(Choice::Everything, &mut ends), Ok(Some(Ends::Asked)));
    let mid = there(&game);
    assert!((11..70).contains(&mid), "expected partial archive progress, got {mid}");
    let st_part = job(&game, What::State, Some(Choice::Everything), ALL).state().unwrap();
    assert!(st_part.contains(r#""state":"part""#) && !st_part.contains(r#""world_needs":0"#), "{st_part}");

    // Stop file with `game` is recognized immediately, and cleared when the resumed preparation starts.
    std::fs::write(prep.folder.join(STOP), b"game").unwrap();
    assert_eq!(prep.ends(), Some(Ends::Game));

    // Resume to completion.
    assert_eq!(prep.prepares(Choice::Everything, &mut || None), Ok(None));
    assert_eq!((game.right(), there(&game)), (10, 70));
    let st_ready = job(&game, What::State, Some(Choice::Everything), ALL).state().unwrap();
    assert!(st_ready.contains(r#""state":"ready""#) && st_ready.contains(r#""world_needs":0"#), "{st_ready}");

    // Verify every packed piece of all 10 archives to the byte, plus `--check`.
    let from = Reader::open(&prep.folder).unwrap();
    for (rel, m) in &archives_made {
        let file = open_archive_file(&game, rel);
        for (at, piece, says) in m.things.iter().flatten().filter(|(_, piece, _)| piece.packed) {
            let mut out = vec![0xAA; piece.bytes as usize];
            let got = from.get(store::id(file, *at, piece.stored, piece.bytes, Packing::Stream).unwrap(), &mut out);
            assert!(got == Some(out.len()) && out == *says, "{rel} at {at:#x}");
        }
    }
    drop(from);
    assert_eq!(job(&game, What::Check, None, None).does(), Ok(None));
}

/// When one prepared archive changes on disk, it falls out of both the store lookup and command lists while unchanged archives and pools keep working.
#[test]
fn changed_archive_falls_out_while_unchanged_archives_and_pools_stay() {
    let game = Game::new("ahead-tx49-changed");
    let ma = add_archive(&game, r"levels\a.rpf", 0);
    let mb = add_archive(&game, r"levels\b.rpf", 0);

    assert_eq!(job(&game, What::Prepare, Some(Choice::Everything), ALL).does(), Ok(None));
    assert_eq!((game.right(), there(&game)), (10, 22));
    assert_eq!(job(&game, What::Check, None, None).does(), Ok(None));

    // Change archive A on disk (same bytes, newer mtime); archive B stays untouched.
    let path_a = game.at.0.join("game").join(r"levels\a.rpf");
    std::fs::File::options()
        .write(true)
        .open(&path_a)
        .unwrap()
        .set_modified(SystemTime::now() + Duration::from_secs(60))
        .unwrap();

    // Command lists drop archive A and keep archive B.
    let (_, pieces, counts) = open(&game);
    assert_eq!((counts, pieces.len()), ([1, 1], 16));

    // Runtime Prepared(rpf=true) misses every piece of changed archive A and still serves every piece of unchanged archive B.
    let folder = game.at.0.join("ahead");
    let prep = Prepared::new(folder.clone(), 0).with_rpf();
    let _hand = prep.begin();
    let file_a = open_archive_file(&game, r"levels\a.rpf");
    let file_b = open_archive_file(&game, r"levels\b.rpf");
    let mut dummy = [0u8; 8];
    let to = dummy.as_mut_ptr() as usize;
    for (at, piece, _) in ma.things.iter().flatten().filter(|(_, piece, _)| piece.packed) {
        let r = Read { from: Source::File(file_a, *at), stored: piece.stored, packing: Packing::Stream, to, bytes: piece.bytes, kept: None };
        assert!(prep.look(&r).is_none(), "changed archive A piece at {at:#x} must not hit");
    }
    for (at, piece, says) in mb.things.iter().flatten().filter(|(_, piece, _)| piece.packed) {
        let r = Read { from: Source::File(file_b, *at), stored: piece.stored, packing: Packing::Stream, to, bytes: piece.bytes, kept: None };
        let kept = prep.look(&r).expect("unchanged archive B piece must hit");
        let mut out = vec![0u8; kept.bytes as usize];
        kept.file.read_once(kept.at, &mut out).unwrap();
        assert!(kept.is(&out) && out == *says);
    }

    // `--check` over remaining valid lists and pools stays green.
    assert_eq!(job(&game, What::Check, None, None).does(), Ok(None));
}

/// Flipping a single byte of a prepared archive piece makes `--check` fail, rejects it via CRC in `Reader`/`Kept`, and blacklists only that piece in `Prepared`.
#[test]
fn corrupted_archive_piece_fails_check_and_is_never_served_in_play() {
    let (game, m) = game("ahead-tx49-bad-byte");
    assert_eq!(job(&game, What::Prepare, Some(Choice::Everything), ALL).does(), Ok(None));
    assert_eq!(there(&game), 16);

    let folder = game.at.0.join("ahead");
    let file = open_archive_file(&game, NAME);
    let packed: Vec<_> = m.things.iter().flatten().filter(|(_, piece, _)| piece.packed).map(|(at, p, s)| (*at, *p, s)).collect();
    let (at0, p0, _) = packed[0];
    let (at1, p1, says1) = packed[1];
    let mut dummy = [0u8; 8];
    let to = dummy.as_mut_ptr() as usize;
    let r0 = Read { from: Source::File(file, at0), stored: p0.stored, packing: Packing::Stream, to, bytes: p0.bytes, kept: None };
    let r1 = Read { from: Source::File(file, at1), stored: p1.stored, packing: Packing::Stream, to, bytes: p1.bytes, kept: None };

    let offset0 = {
        let prep = Prepared::new(folder.clone(), 0).with_rpf();
        let _hand = prep.begin();
        prep.look(&r0).unwrap().at
    };

    // Flip 1 byte in `part-000.bin` inside archive piece 0.
    let part_path = folder.join("part-000.bin");
    let mut raw = std::fs::read(&part_path).unwrap();
    raw[offset0 as usize + 64] ^= 0xFF;
    std::fs::write(&part_path, &raw).unwrap();

    // `--check` must catch the single corrupted piece.
    let err = job(&game, What::Check, None, None).does().unwrap_err();
    assert!(err.contains("1 of "), "{err}");

    // `Reader::get` rejects piece 0 (CRC mismatch) and still returns piece 1 to the byte.
    let reader = Reader::open(&folder).unwrap();
    let id0 = store::id(file, at0, p0.stored, p0.bytes, Packing::Stream).unwrap();
    let id1 = store::id(file, at1, p1.stored, p1.bytes, Packing::Stream).unwrap();
    let mut buf0 = vec![0u8; p0.bytes as usize];
    let mut buf1 = vec![0u8; p1.bytes as usize];
    assert!(reader.get(id0, &mut buf0).is_none());
    assert!(reader.get(id1, &mut buf1) == Some(buf1.len()) && buf1 == *says1);
    drop(reader);

    // `Prepared`: `kept.is(&buf0)` is false, `was_wrong` blacklists piece 0 permanently, and piece 1 keeps serving.
    let prep = Prepared::new(folder, 0).with_rpf();
    let _hand = prep.begin();
    let k0 = prep.look(&r0).unwrap();
    k0.file.read_once(k0.at, &mut buf0).unwrap();
    assert!(!k0.is(&buf0));
    prep.was_wrong(&k0, true);
    assert!(prep.look(&r0).is_none());
    let k1 = prep.look(&r1).unwrap();
    k1.file.read_once(k1.at, &mut buf1).unwrap();
    assert!(k1.is(&buf1) && buf1 == *says1);
}

/// Size limits: `--gb` + `--world` stays within its combined budget, growing `--world` adds pieces, 250 GiB cap never errors, ticking off removes world while keeping textures, and `--delete` keeps `archives\lists.bin`.
#[test]
fn size_limits_cap_world_at_250_gib_shrink_on_tick_off_and_preserve_lists_on_delete() {
    let (game, _) = game("ahead-tx49-limits");
    let (all, pieces, _) = open(&game);

    // Tiny world budget (smaller than any archive piece) picks 0 archive pieces without error.
    let (best_tiny, _) = job(&game, What::State, None, Some(1024)).best(&all, &pieces, &HashMap::new(), 1.0, Choice::Room(300 << 10), false);
    assert!(best_tiny.iter().all(|piece| !is_of_the_world(&all, piece)));

    // Asking for > 250 GiB world alongside Everything caps cleanly at <= 250 GiB + OWN and never errors.
    let (_, most_huge) = job(&game, What::State, None, Some(300 << 30)).best(&all, &pieces, &HashMap::new(), 1.0, Choice::Everything, false);
    assert!(most_huge <= (250 << 30) + (16 << 10), "{most_huge}");

    // Prepare with bounded texture + world rooms, then grow world room.
    assert_eq!(job(&game, What::Prepare, Some(Choice::Room(300 << 10)), Some(80 << 10)).does(), Ok(None));
    let small_pieces = there(&game);
    let small_bytes = store::state(&game.at.0.join("ahead")).bytes;
    assert!(small_bytes <= (300 << 10) + (80 << 10) + (16 << 10), "{small_bytes}");
    let st_small = job(&game, What::State, Some(Choice::Room(300 << 10)), Some(80 << 10)).state().unwrap();
    assert!(st_small.contains(r#""state":"ready""#) && st_small.contains(r#""world_needs":0"#), "{st_small}");

    let st_grow = job(&game, What::State, Some(Choice::Room(300 << 10)), Some(500 << 10)).state().unwrap();
    assert!(st_grow.contains(r#""state":"part""#) && !st_grow.contains(r#""world_needs":0"#), "{st_grow}");
    assert_eq!(job(&game, What::Prepare, Some(Choice::Room(300 << 10)), Some(500 << 10)).does(), Ok(None));
    assert!(there(&game) > small_pieces);

    // Prepare everything + world, then tick off world (keeps textures), then `--delete` (preserves `archives\lists.bin`).
    assert_eq!(job(&game, What::Prepare, Some(Choice::Everything), ALL).does(), Ok(None));
    assert_eq!((game.right(), there(&game)), (10, 16));
    assert_eq!(job(&game, What::Prepare, Some(Choice::Everything), None).does(), Ok(None));
    assert_eq!((game.right(), there(&game)), (10, 10));
    assert_eq!(job(&game, What::Delete, None, None).does(), Ok(None));
    assert_eq!(there(&game), 0);
    let (kept_lists, whole) = archives::lists(&game.at.0.join("ahead"));
    assert!(whole && kept_lists.len() == 1, "--delete must keep archives\\lists.bin");
}

/// Pure Way 3 (`asked-rpf.bin` only, no `lists.bin`): prepares kinds 2, 3 (with leading unpacked + `< 16 KiB` trailing piece), and 4 (unaligned length), orders whole things by ask count under tight `--world` budgets, passes `--check` + runtime `Prepared::with_rpf`, and preserves `asked-rpf.bin` on `--delete`.
#[test]
fn way3_asked_rpf_only_prepares_kinds_2_3_4_orders_by_count_and_checks_green() {
    let game = Game::new("ahead-tx79-way3-kinds");
    let ahead = game.at.0.join("ahead");

    // Archive 1 (`levels\k3.rpf`): Thing A (kind 3, asked 2x: unpacked + 32 KiB + 12 KiB) and Thing B (kind 2, asked 9x: 24 KiB + 20 KiB).
    let raw_u = bytes(0x1000, 101);
    let raw_a1 = bytes(0x8000, 102);
    let raw_a2 = bytes(0x3000, 103);
    let raw_b1 = bytes(0x6000, 104);
    let raw_b2 = bytes(0x5000, 105);
    let pak_a1 = stream(&raw_a1);
    let pak_a2 = stream(&raw_a2);
    let pak_b1 = stream(&raw_b1);
    let pak_b2 = stream(&raw_b2);
    let step_a1 = pak_a1.len().next_multiple_of(16);
    let step_a2 = pak_a2.len().next_multiple_of(16);
    let step_b1 = pak_b1.len().next_multiple_of(16);
    let step_b2 = pak_b2.len().next_multiple_of(16);

    let place_a = 0x1000usize;
    let at_a1 = place_a + 0x1000;
    let at_a2 = at_a1 + step_a1;
    let place_b = (at_a2 + step_a2).next_multiple_of(4096);
    let at_b1 = place_b;
    let at_b2 = place_b + step_b1;
    let mut k3_bytes = vec![0u8; (at_b2 + step_b2).next_multiple_of(16)];
    k3_bytes[place_a..place_a + raw_u.len()].copy_from_slice(&raw_u);
    k3_bytes[at_a1..at_a1 + pak_a1.len()].copy_from_slice(&pak_a1);
    k3_bytes[at_a2..at_a2 + pak_a2.len()].copy_from_slice(&pak_a2);
    k3_bytes[at_b1..at_b1 + pak_b1.len()].copy_from_slice(&pak_b1);
    k3_bytes[at_b2..at_b2 + pak_b2.len()].copy_from_slice(&pak_b2);

    let k3_path = game.at.0.join("game").join(r"levels\k3.rpf");
    std::fs::create_dir_all(k3_path.parent().unwrap()).unwrap();
    std::fs::write(&k3_path, &k3_bytes).unwrap();
    let file_k3 = open_archive_file(&game, r"levels\k3.rpf");

    // Archive 2 (`levels\k4.rpf`): Thing C (kind 4, asked 5x: non-16-aligned 36,869 bytes).
    let raw_c = bytes(36_869, 106);
    let pak_c = stream(&raw_c);
    let step_c = pak_c.len().next_multiple_of(16);
    let place_c = 0x1000usize;
    let mut k4_bytes = vec![0u8; (place_c + step_c).next_multiple_of(16)];
    k4_bytes[place_c..place_c + pak_c.len()].copy_from_slice(&pak_c);

    let k4_path = game.at.0.join("game").join(r"levels\k4.rpf");
    std::fs::write(&k4_path, &k4_bytes).unwrap();
    let file_k4 = open_archive_file(&game, r"levels\k4.rpf");

    let words_a = vec![
        word_kind3(0x1000, 0x1000, false),
        word_kind3(pak_a1.len() as u32, raw_a1.len() as u32, true),
        word_kind3(pak_a2.len() as u32, raw_a2.len() as u32, true),
    ];
    let words_b = vec![
        word_kind2(pak_b1.len() as u32, step_b1 as u32, raw_b1.len() as u32, true),
        word_kind2(pak_b2.len() as u32, step_b2 as u32, raw_b2.len() as u32, true),
    ];
    let words_c = vec![word_kind4(pak_c.len() as u32, step_c as u32, raw_c.len() as u32, true)];

    written_down_kind(&ahead, file_k3, &[(place_a as u64, words_a, 3, 2), (place_b as u64, words_b, 2, 9)]);
    written_down_kind(&ahead, file_k4, &[(place_c as u64, words_c, 4, 5)]);
    assert!(!ahead.join(archives::FOLDER).join("lists.bin").exists());

    let (all, pieces, lists) = open(&game);
    assert_eq!(lists, [2, 0]);
    let world_pieces = &pieces[of_pools(&all, &pieces).len()..];
    assert_eq!(world_pieces.len(), 5);

    // Order by ask count: Thing B (9x) -> Thing C (5x) -> Thing A (2x).
    let (best_all, _) = best_of_the_world(&all, world_pieces, u64::MAX);
    assert_eq!(
        best_all.iter().map(|p| (p.at, p.bytes)).collect::<Vec<_>>(),
        [
            (at_b1 as u64, raw_b1.len() as u32),
            (at_b2 as u64, raw_b2.len() as u32),
            (place_c as u64, raw_c.len() as u32),
            (at_a1 as u64, raw_a1.len() as u32),
            (at_a2 as u64, raw_a2.len() as u32),
        ]
    );

    // Tight budget fits Thing B + Thing C plus enough for A2 alone (not all of Thing A): Thing A is never split.
    let room_bc_plus_partial = store::takes(raw_b1.len() as u32)
        + store::takes(raw_b2.len() as u32)
        + store::takes(raw_c.len() as u32)
        + store::takes(raw_a2.len() as u32);
    let (best_tight, _) = best_of_the_world(&all, world_pieces, room_bc_plus_partial);
    assert_eq!(best_tight.len(), 3);

    // Full prepare, byte-exact check via Reader, runtime Prepared::with_rpf, and What::Check.
    assert_eq!(job(&game, What::Prepare, Some(Choice::Everything), ALL).does(), Ok(None));
    assert_eq!((game.right(), there(&game)), (10, 15));

    let expected: [(&'static File, u64, u32, &[u8]); 5] = [
        (file_k3, at_a1 as u64, pak_a1.len() as u32, &raw_a1),
        (file_k3, at_a2 as u64, pak_a2.len() as u32, &raw_a2),
        (file_k3, at_b1 as u64, pak_b1.len() as u32, &raw_b1),
        (file_k3, at_b2 as u64, pak_b2.len() as u32, &raw_b2),
        (file_k4, place_c as u64, pak_c.len() as u32, &raw_c),
    ];
    let reader = Reader::open(&ahead).unwrap();
    for &(file, at, stored, says) in &expected {
        let mut out = vec![0xAAu8; says.len()];
        let id = store::id(file, at, stored, says.len() as u32, Packing::Stream).unwrap();
        assert_eq!(reader.get(id, &mut out), Some(says.len()));
        assert_eq!(out, says);
    }
    drop(reader);

    let prep = Prepared::new(ahead.clone(), 0).with_rpf();
    let _hand = prep.begin();
    let mut dummy = [0u8; 8];
    let to = dummy.as_mut_ptr() as usize;
    for &(file, at, stored, says) in &expected {
        let r = Read { from: Source::File(file, at), stored, packing: Packing::Stream, to, bytes: says.len() as u32, kept: None };
        let kept = prep.look(&r).expect("way3 piece must hit at runtime");
        let mut out = vec![0u8; kept.bytes as usize];
        kept.file.read_once(kept.at, &mut out).unwrap();
        assert!(kept.is(&out) && out == says);
    }
    drop(_hand);
    drop(prep);

    assert_eq!(job(&game, What::Check, None, None).does(), Ok(None));

    // `--delete` empties the prepared store while keeping `archives\asked-rpf.bin`.
    assert_eq!(job(&game, What::Delete, None, None).does(), Ok(None));
    assert_eq!(there(&game), 0);
    assert_eq!(asked_archives::lists(&ahead).len(), 2);
}

/// Pure Way 3 (`asked-rpf.bin` only, no `lists.bin`): stop mid-way, resume to `ready` + `--check`, and an updated archive falls out while unchanged archives stay.
#[test]
fn way3_asked_rpf_stop_resume_and_changed_archive_without_lists_bin() {
    let game = Game::new("ahead-tx79-way3-stop");
    let ahead = game.at.0.join("ahead");
    let mut made_all = Vec::new();
    for i in 0..8usize {
        let rel = format!(r"levels\a{i}.rpf");
        let m = made(0);
        let path = game.at.0.join("game").join(&rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &m.file).unwrap();
        let file = open_archive_file(&game, &rel);
        let things: Vec<_> = m
            .things
            .iter()
            .map(|thing| {
                let words: Vec<u64> = thing.iter().map(|(_, p, _)| word_kind2(p.stored, p.step, p.bytes, p.packed)).collect();
                (thing[0].0, words, 2u8, 2 + i)
            })
            .collect();
        written_down_kind(&ahead, file, &things);
        made_all.push((rel, m));
    }
    assert!(!ahead.join(archives::FOLDER).join("lists.bin").exists());

    let prep = job(&game, What::Prepare, Some(Choice::Everything), ALL);
    let laid = || std::fs::metadata(prep.folder.join("part-000.bin")).map_or(0, |part| part.len());
    let mut ends = || (laid() > 1_300_000).then_some(Ends::Asked);
    assert_eq!(prep.prepares(Choice::Everything, &mut ends), Ok(Some(Ends::Asked)));
    let mid = there(&game);
    assert!((11..58).contains(&mid), "expected partial way3 progress, got {mid}");

    assert_eq!(prep.prepares(Choice::Everything, &mut || None), Ok(None));
    assert_eq!((game.right(), there(&game)), (10, 58));
    assert_eq!(job(&game, What::Check, None, None).does(), Ok(None));

    // Updating a0.rpf's mtime drops only a0.rpf; a1..a7 stay valid in both command lists and runtime store.
    let path_a0 = game.at.0.join("game").join(&made_all[0].0);
    std::fs::File::options()
        .write(true)
        .open(&path_a0)
        .unwrap()
        .set_modified(SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    let (_, pieces, counts) = open(&game);
    assert_eq!((counts, pieces.len()), ([7, 1], 52));
    assert_eq!(job(&game, What::Check, None, None).does(), Ok(None));

    let runtime = Prepared::new(ahead, 0).with_rpf();
    let _hand = runtime.begin();
    let file_a0 = open_archive_file(&game, &made_all[0].0);
    let file_a1 = open_archive_file(&game, &made_all[1].0);
    let mut dummy = [0u8; 8];
    let to = dummy.as_mut_ptr() as usize;
    let (at0, p0, _) = made_all[0].1.things[0].iter().find(|(_, p, _)| p.packed).unwrap();
    let (at1, p1, says1) = made_all[1].1.things[0].iter().find(|(_, p, _)| p.packed).unwrap();
    let r0 = Read { from: Source::File(file_a0, *at0), stored: p0.stored, packing: Packing::Stream, to, bytes: p0.bytes, kept: None };
    let r1 = Read { from: Source::File(file_a1, *at1), stored: p1.stored, packing: Packing::Stream, to, bytes: p1.bytes, kept: None };
    assert!(runtime.look(&r0).is_none());
    let k1 = runtime.look(&r1).expect("unchanged a1.rpf must still hit");
    let mut out = vec![0u8; k1.bytes as usize];
    k1.file.read_once(k1.at, &mut out).unwrap();
    assert!(k1.is(&out) && out == *says1);
}
