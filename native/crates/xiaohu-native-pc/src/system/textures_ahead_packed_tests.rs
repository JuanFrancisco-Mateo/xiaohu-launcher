//! What the command makes where the pieces are to lie there packed.
use super::*;

/// Bytes in which the same comes again and again.
fn alike(n: usize, seed: u32) -> Vec<u8> {
    bytes(700, seed).into_iter().cycle().take(n).collect()
}

/// The map's textures can be packed, the people's cannot.
fn game(name: &str) -> Game {
    let game = Game::new(name);
    game.put("maps/ttdb_maps_0_7.ttpf", &pool_of(&Game::MAPS, 1, alike));
    game
}

fn job(game: &Game, what: What, choice: Option<Choice>) -> Job {
    Job { form: Form::Packed, ..game.job(what, choice) }
}

fn own(game: &Game) -> PathBuf {
    Form::Packed.folder(&game.at.0.join("ahead"))
}

/// What lies there of both kinds: raw, and packed.
fn both(game: &Game) -> [u64; 2] {
    [store::state(&game.at.0.join("ahead")).pieces, store::state_of(&own(game), Form::Packed).pieces]
}

/// A folder as the version before this one leaves it, and the player wants it to take less room: all of it is there to the byte, in less room, and what lay there goes. Then the other way.
#[test]
fn a_folder_changes_its_kind_and_back() {
    let game = game("ahead-packed");
    let raw = game.job(What::Prepare, Some(Choice::Everything));
    let packed = job(&game, What::Prepare, Some(Choice::Everything));
    let state = |choice| job(&game, What::State, choice).state().unwrap();
    assert_eq!((raw.does(), game.right(), both(&game)), (Ok(None), 10, [10, 0]));
    let large = store::state(&raw.folder).bytes;
    // Whoever only wants to know whether there is something for the game hears of what there is; whoever wants it packed that nothing is, and what will go.
    let [play, wants] = [None, Some(Choice::Everything)].map(state);
    assert!(play.contains(r#""state":"ready""#) && !play.contains("beside"), "{play}");
    assert!(wants.contains(r#""state":"none""#) && wants.contains(&format!(r#""beside":{large}"#)), "{wants}");

    assert_eq!((packed.does(), both(&game)), (Ok(None), [0, 10]));
    let small = store::state_of(&own(&game), Form::Packed).bytes;
    assert_eq!(game.right_of(Form::Packed), 10);
    assert!(small < large / 2 && !raw.folder.join("part-000.bin").exists() && !raw.folder.join(NOTE).exists(), "{small} of {large}");
    for said in [None, Some(Choice::Everything)].map(state) {
        let wants = [r#""state":"ready""#.to_owned(), r#""needs":0,"#.to_owned(), format!(r#""bytes":{small},"#), format!(r#""planned":{small},"#)];
        assert!(wants.iter().all(|word| said.contains(word)) && !said.contains("beside"), "{said}");
    }
    assert_eq!(job(&game, What::Check, None).does(), Ok(None));
    // The version before this one sees an empty folder, and no old one.
    assert_eq!(store::state(&raw.folder), store::There::default());
    // Once more: there is nothing to do.
    let written = || std::fs::metadata(own(&game).join("part-000.idx")).unwrap().modified().unwrap();
    let before = written();
    assert_eq!((packed.does(), written() == before, both(&game)), (Ok(None), true, [0, 10]));

    assert_eq!((raw.does(), game.right(), both(&game), own(&game).exists()), (Ok(None), 10, [10, 0], false));
    assert_eq!((packed.does(), both(&game)), (Ok(None), [0, 10]));
    assert_eq!((game.job(What::Delete, None).does(), both(&game), own(&game).exists()), (Ok(None), [0, 0], false));
}

/// It takes no more room than it was given, and in the same room there is more than there would be otherwise.
#[test]
fn packed_there_is_more_in_the_same_room() {
    let game = game("ahead-packed-room");
    for room in [30 << 10, 200 << 10, 420 << 10, 10 << 20] {
        assert_eq!(game.job(What::Prepare, Some(Choice::Room(room))).does(), Ok(None));
        let raw = game.right();
        let choice = Some(Choice::Room(room));
        assert_eq!(job(&game, What::Prepare, choice).does(), Ok(None));
        let there = store::state_of(&own(&game), Form::Packed);
        assert!(there.bytes <= room && there.pieces as usize == game.right_of(Form::Packed), "{room}: {there:?}");
        assert!(if room == 200 << 10 { there.pieces as usize > raw } else { there.pieces as usize >= raw }, "{room}: {there:?}, {raw}");
        let said = job(&game, What::State, choice).state().unwrap();
        assert!(said.contains(r#""state":"ready""#), "{room}: {said}");
    }
    assert_eq!(both(&game), [0, 10]);
}

/// Broken off in the middle: what was there of the first kind still is, all of both is right, and the next one goes on.
#[test]
fn until_it_is_through_the_first_kind_stays() {
    let game = game("ahead-packed-stop");
    // (Between two pools it looks whether it is to end.)
    let textures: Vec<&[usize]> = vec![&[96 * KIB, 32 * KIB]; 15];
    for (i, seed) in [(0, 8000), (1, 9000)] {
        game.put(&format!("props/ttdb_props_{i}_3.ttpf"), &pool(&textures, seed));
    }
    assert_eq!(game.job(What::Prepare, Some(Choice::Everything)).does(), Ok(None));
    let packed = job(&game, What::Prepare, Some(Choice::Everything));
    let laid = || std::fs::metadata(own(&game).join("part-000.bin")).map_or(0, |part| part.len());
    let mut asked = || (laid() > 512 << 10).then_some(Ends::Asked);
    assert_eq!(packed.prepares(Choice::Everything, &mut asked), Ok(Some(Ends::Asked)));
    let [raw, some] = both(&game);
    assert!(raw == 70 && (1..70).contains(&some) && game.right() == 70 && game.right_of(Form::Packed) as u64 == some, "{raw}, {some}");
    let said = job(&game, What::State, Some(Choice::Everything)).state().unwrap();
    assert!(said.contains(r#""state":"part""#) && said.contains("beside"), "{said}");
    assert_eq!(job(&game, What::Check, None).does(), Ok(None));
    assert_eq!((packed.does(), both(&game), game.right_of(Form::Packed)), (Ok(None), [0, 70], 70));
}

/// `--check` sees a changed byte in what lies there packed.
#[test]
fn check_looks_at_what_lies_there_packed() {
    let game = game("ahead-packed-check");
    assert_eq!(job(&game, What::Prepare, Some(Choice::Everything)).does(), Ok(None));
    let part = own(&game).join("part-000.bin");
    let good = std::fs::read(&part).unwrap();
    // (Behind the beginning of the part and the first piece's own.)
    for at in [64 + 5, 64 + 100] {
        let mut bad = good.clone();
        bad[at] ^= 0x41;
        std::fs::write(&part, &bad).unwrap();
        let why = job(&game, What::Check, None).does().unwrap_err();
        assert!(why.contains("not what the game's files say"), "{at}: {why}");
    }
    std::fs::write(&part, &good).unwrap();
    assert_eq!(job(&game, What::Check, None).does(), Ok(None));
}

/// What packing gives on this PC with the game's own bytes, one thread; nothing is written. THIS decides whether it is worth it: `packed.rs` was reckoned, never measured on them.
/// `XIAOHU_NATIVE_TEST_GAME=<the game's folder> cargo test --release -p xiaohu-native-pc -- --ignored --nocapture what_packing_gives` (and `XIAOHU_TEST_PREPARED=<the folder textures-ahead>`
/// for the world, by the lists of its archives that are there).
#[test]
#[ignore = "a measurement; needs the game's folder"]
fn what_packing_gives() {
    /// So many pieces of each, from all over.
    const SOME: usize = 3000;
    let game = PathBuf::from(std::env::var("XIAOHU_NATIVE_TEST_GAME").unwrap());
    let folder = std::env::var_os("XIAOHU_TEST_PREPARED").map(PathBuf::from);
    let has_world = folder.is_some();
    let job = Job { what: What::Check, choice: None, world: None, form: Form::Raw, game, folder: folder.unwrap_or_default(), program: "no program has this name.exe".into(), waits: None };
    let (mut open, mut pieces) = job.open(&job.files().unwrap().0, false).unwrap();
    job.adds_the_world(has_world, &mut open, &mut pieces);
    let (textures, world) = pieces.split_at(of_pools(&open, &pieces).len());
    let tables = Tables::builtin().unwrap();
    let (mut unpacker, mut packer) = (Unpacker::new(&tables), packed::Packer::default());
    for (name, pieces) in [("textures", textures), ("the world", world)] {
        // Bytes in the game's files, unpacked, packed here, and by the guess; and the times to unpack the game's, to look at the sum of what is raw, to pack, and to unpack ours with its sum.
        let (mut sums, mut times, mut n) = ([0u64; 4], [Duration::ZERO; 4], 0u32);
        for piece in pieces.iter().step_by((pieces.len() / SOME).max(1)) {
            let mut stored = vec![0; piece.stored as usize];
            if open[usize::from(piece.pool)].file.read(piece.at, &mut stored).is_err() {
                continue;
            }
            let began = Instant::now();
            let Ok(says) = unpacker.unpack(piece.packing, &stored, piece.bytes) else { continue };
            times[0] += began.elapsed();
            let began = Instant::now();
            let sum = crc32(0, &says);
            times[1] += began.elapsed();
            let began = Instant::now();
            let Some(ours) = packer.pack(&says) else { continue };
            times[2] += began.elapsed();
            let mut out = vec![0; says.len()];
            let began = Instant::now();
            let came = packed::unpack(&ours, &mut out, sum);
            times[3] += began.elapsed();
            assert!(came == Some(says.len()) && out == says);
            let takes = [u64::from(piece.stored), says.len() as u64, store::takes(ours.len() as u32), store::takes(packed::guess(piece.stored, piece.bytes))];
            sums.iter_mut().zip(takes).for_each(|(sum, bytes)| *sum += bytes);
            n += 1;
        }
        let raw = sums[1].max(1) as f64;
        let [stored, _, ours, guess] = sums.map(|sum| sum as f64 * 100.0 / raw);
        let [today, plain, packs, quick] = times.map(|time| time.as_secs_f64() * 1e3 * 1048576.0 / raw);
        println!("{name}: {n} pieces, {:.0} MiB unpacked. Of 100 bytes the game's files have {stored:.0}, packed here {ours:.0} (the guess says {guess:.0})", raw / 1048576.0);
        println!("  ms for a MiB: {today:.2} from the game's files, {quick:.2} from here ({plain:.2} for the sum alone); {packs:.0} to pack it");
    }
}
