use std::path::PathBuf;

use xiaohu_native_deflate::Decompressor;
use xiaohu_native_formats::bcpack::{self, Tables};

use super::super::super::files::tests::{Folder, bytes, stream, threads};
use super::super::super::prepared::{self as store, Form, Reader, Writer};
use super::super::super::reads::{self, Packing, Read, Source};
use super::super::{Choice, Ends, Job, Note, STOP, Unpacker, What};
use super::{Game, KIB, pool};

/// `Unpacker::unpack` matches direct `bcpack::decode` and `Decompressor::zlib` to the byte for every supported packing kind, and refuses unpacked or unsupported kinds.
#[test]
fn unpacker_handles_every_packing_kind() {
    let unhex = |s: &str| -> Vec<u8> { (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect() };
    let tables = Tables::builtin().unwrap();
    let mut unpacker = Unpacker::new(&tables);
    let bc_cases: [(u8, Vec<u8>, u32); 6] = [
        (
            1,
            unhex(concat!(
                "1010101010101010030303030303030301012040202040200101041004041004",
                "0000000000000000020205110505110510101010030303030101010101010101",
                "0000000002020202",
            )),
            8,
        ),
        (
            3,
            unhex(concat!(
                "dbdbdedddddddddc030303030303030301010101010101010404481010101008",
                "0c0ceb8d8d8d8d262626a2e2e2e2e2aedddcdede030303030101010110084848",
                "8d26ebebe2aea2a2",
            )),
            4112,
        ),
        (
            4,
            unhex(concat!(
                "1010101010101010030303030303030301010101404040400101010110101010",
                "0000000000000000020202021111111110101010030303034040404010101010",
                "0000000011111111",
            )),
            8,
        ),
        (
            5,
            unhex(concat!(
                "90dbdededddddddd030303030303030304010101010101010001101004040404",
                "80007c7c0606060600826060a0a0a0a0ddddddddd00303030312010101018004",
                "0404042d0606060601a0a0a0a0cfa1a1a1a1a1a1a1a1a1a1a1a01ff31e",
            )),
            1024,
        ),
        (
            6,
            unhex(concat!(
                "1c11dedededcdcdc060303030303030344fe010101010101232e080808010101",
                "ffdb1d1d1d000000f835404040444444ffdddddddede9fdeec03030303030503",
                "0101010101010111020202080810082a0101011d1dff1d165050504040ea40bb",
                "39187fb297276fd00a402c84237eaa2098847e5e8afad82f7e0c355329f27a82",
                "e4d89df1ba68702b5da49f5025d596e92060acc67e6c6f231a",
            )),
            512,
        ),
        (
            7,
            unhex(concat!(
                "1c10dededededede060303030303030301100101010101010c00080808080804",
                "ffc01d1d1d1d1d06f900404040404080fcdedcdddededede50d0030303030303",
                "0a010101010101038004010208080801590600011d1d1d08848044504040401d",
                "23405023010077a7a7277ea7a7a7a77ea7a7a7a77ea7a7a7a77aa7a7a7a7baa7",
                "a7a7a79fa7a7a7a720a7a7a7a7a0a000",
            )),
            512,
        ),
    ];
    for (bc, packed, size) in bc_cases {
        let mut expected = vec![0u8; size as usize];
        bcpack::decode(bc, &packed, &mut expected, &tables).unwrap();
        let got = unpacker.unpack(Packing::Blocks(bc), &packed, size).unwrap();
        assert_eq!(got, expected, "BC{bc}");
    }
    let raw = bytes(20_000, 55);
    let packed = stream(&raw);
    let mut expected = vec![0u8; raw.len() + 64];
    let n = Decompressor::new().unwrap().zlib(&packed, &mut expected).unwrap();
    expected.truncate(n);
    assert_eq!(unpacker.unpack(Packing::Stream, &packed, (raw.len() + 64) as u32).unwrap(), expected);
    assert!(unpacker.unpack(Packing::None, &raw, raw.len() as u32).is_err());
    assert!(unpacker.unpack(Packing::Blocks(2), &[0; 128], 16).is_err());
}

/// `--check` fails if even one byte of a prepared piece was changed on the drive, and passes again once restored.
#[test]
fn check_catches_a_changed_byte_in_the_store() {
    let game = Game::new("ahead-check-bad");
    let job = game.job(What::Prepare, Some(Choice::Everything));
    assert_eq!(job.does(), Ok(None));
    assert_eq!(game.job(What::Check, None).does(), Ok(None));
    let part = job.folder.join("part-000.bin");
    let good = std::fs::read(&part).unwrap();
    let mut bad = good.clone();
    bad[64 + 100] ^= 0x01;
    std::fs::write(&part, &bad).unwrap();
    let why = game.job(What::Check, None).does().unwrap_err();
    assert!(why.contains("not what the game's files say"), "{why}");
    std::fs::write(&part, &good).unwrap();
    assert_eq!(game.job(What::Check, None).does(), Ok(None));
}

/// Stopping via the `stop` file or because room runs out (`Ends::Room`) leaves a valid partial store (`part`) that goes on to `ready`; shrinking to a smaller room
/// drops excess parts and keeps valid pieces within the new limit.
#[test]
fn stopping_by_file_or_room_keeps_progress_and_goes_on() {
    let game = Game::new("ahead-stop-room");
    let textures: Vec<&[usize]> = vec![&[160 * KIB, 32 * KIB]; 80];
    game.put("props/ttdb_props_0_3.ttpf", &pool(&textures, 8000));
    let job = game.job(What::Prepare, Some(Choice::Everything));
    let laid = || std::fs::metadata(job.folder.join("part-000.bin")).map_or(0, |part| part.len());

    // Stop via the `stop` file mid-run, then resume to completion.
    let mut stopped_by_file = false;
    let mut ends_file = || {
        if !stopped_by_file && laid() > (1 << 20) {
            stopped_by_file = true;
            let _ = std::fs::write(job.folder.join(STOP), b"");
        }
        job.ends()
    };
    assert_eq!(job.prepares(Choice::Everything, &mut ends_file), Ok(Some(Ends::Asked)));
    let mid = store::state(&job.folder).pieces;
    assert!(mid > 0 && mid < 170 && game.right() as u64 == mid && game.state() == "part");
    assert!(Note::read(&job.folder).is_some_and(|note| !note.done));
    assert_eq!((job.does(), game.right(), game.state().as_str()), (Ok(None), 170, "ready"));

    // Room runs out mid-run (`Ends::Room`), then resumes once room is back.
    assert_eq!(game.job(What::Delete, None).does(), Ok(None));
    let mut ends_room = || (laid() > (1 << 20)).then_some(Ends::Room);
    assert_eq!(job.prepares(Choice::Everything, &mut ends_room), Ok(Some(Ends::Room)));
    let mid = store::state(&job.folder).pieces;
    assert!(mid > 0 && mid < 170 && game.right() as u64 == mid && game.state() == "part");
    assert!(Note::read(&job.folder).is_some_and(|note| !note.done));
    assert_eq!((job.does(), game.right(), game.state().as_str()), (Ok(None), 170, "ready"));

    // Asking for a smaller room shrinks the store and leaves valid pieces within the new limit.
    let small_room = 4 << 20;
    let small = game.job(What::Prepare, Some(Choice::Room(small_room)));
    assert_eq!(small.does(), Ok(None));
    let there = store::state(&small.folder);
    assert!(there.pieces > 0 && there.pieces < 170 && there.bytes <= small_room + 64);
    assert_eq!(game.right() as u64, there.pieces);
    assert!(game.job(What::State, Some(Choice::Room(small_room))).state().unwrap().contains(r#""state":"ready""#));
}

/// Across the real game's pools, a sample of every packing kind prepared into the store matches normal `reads::now` unpacking to the byte.
#[test]
#[ignore = "needs the game's folder (XIAOHU_NATIVE_TEST_GAME)"]
fn the_games_own_pools_match_normal_unpacking_for_every_packing() {
    threads();
    let game = PathBuf::from(std::env::var("XIAOHU_NATIVE_TEST_GAME").unwrap());
    let work = Folder::new("ahead-game-packing");
    let job = Job { what: What::Check, choice: None, world: None, form: Form::Raw, game, folder: work.0.join("ahead"), program: "no program has this name.exe".into(), waits: None };
    let (files, _) = job.files().unwrap();
    let (open, pieces) = job.open(&files, false).unwrap();
    let tables = Tables::builtin().unwrap();
    let mut unpacker = Unpacker::new(&tables);
    let mut seen = [0usize; 9];
    let mut sample = Vec::new();
    for piece in &pieces {
        let slot = match piece.packing {
            Packing::None => continue,
            Packing::Stream => 8,
            Packing::Blocks(bc @ 1..=7) => usize::from(bc),
            Packing::Blocks(_) => continue,
        };
        if seen[slot] < 24 {
            seen[slot] += 1;
            sample.push(*piece);
        }
    }
    {
        let mut to = Writer::open(&job.folder).unwrap();
        for piece in &sample {
            let pool = &open[usize::from(piece.pool)];
            let mut packed = vec![0u8; piece.stored as usize];
            pool.file.read(piece.at, &mut packed).unwrap();
            let unpacked = unpacker.unpack(piece.packing, &packed, piece.bytes).unwrap();
            assert!(to.lay(pool.id(piece).unwrap(), &unpacked).unwrap());
        }
        to.seal().unwrap();
    }
    let from = Reader::open(&job.folder).unwrap();
    for piece in &sample {
        let pool = &open[usize::from(piece.pool)];
        let mut prepared_out = vec![0xCCu8; piece.bytes as usize];
        let got = from.get(pool.id(piece).unwrap(), &mut prepared_out).unwrap();
        let mut normal_out = vec![0xAAu8; piece.bytes as usize];
        let read = Read { from: Source::File(pool.file, piece.at), stored: piece.stored, packing: piece.packing, to: normal_out.as_mut_ptr() as usize, bytes: piece.bytes, kept: None };
        assert!(reads::now(vec![read]), "{} at {:#x} ({:?})", pool.file.name, piece.at, piece.packing);
        assert!(prepared_out[..got] == normal_out[..got] && normal_out[got..].iter().all(|&b| b == 0), "{} at {:#x} ({:?})", pool.file.name, piece.at, piece.packing);
    }
    let kinds = seen.iter().filter(|&&n| n > 0).count();
    println!("checked {} pieces across {kinds} packing kinds ({seen:?})", sample.len());
    assert!(kinds >= 2 && !sample.is_empty());
}
