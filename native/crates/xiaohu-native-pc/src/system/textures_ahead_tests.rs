use super::super::files::tests::{Folder, bytes, packed};
use super::*;

#[path = "textures_ahead_more_tests.rs"]
mod more;

#[path = "textures_ahead_archives_tests.rs"]
mod archives_too;

#[path = "textures_ahead_packed_tests.rs"]
mod packed_too;

const KIB: usize = 1 << 10;

/// A pool with textures of these blocks: how many bytes each has. All of them are streams.
fn pool(textures: &[&[usize]], seed: u32) -> Vec<u8> {
    pool_of(textures, seed, bytes)
}

/// The same with other bytes in the blocks: `says` has so many, and another number for each block.
fn pool_of(textures: &[&[usize]], seed: u32, says: fn(usize, u32) -> Vec<u8>) -> Vec<u8> {
    let list = (16 + textures.len() * 24).next_multiple_of(PAGE as usize);
    let (mut records, mut keys, mut page) = (Vec::new(), Vec::new(), list as u64 / PAGE);
    for (i, blocks) in textures.iter().enumerate() {
        // (Of a texture's record only the page it begins with counts here.)
        let mut record = [1u8; 16];
        record[8..12].copy_from_slice(&(page as u32).to_le_bytes());
        records.extend(record);
        keys.extend((i as u64 + 1).to_le_bytes());
        page += blocks.iter().sum::<usize>() as u64 / PAGE;
    }
    let mut first = [b"ETPF".as_slice(), &634u32.to_le_bytes(), &(textures.len() as u32).to_le_bytes(), &[0; 4], &records, &keys].concat();
    first.resize(list, 0);
    let mut blocks = vec![(0, first)];
    blocks.extend(textures.iter().copied().flatten().enumerate().map(|(i, &n)| (8, says(n, seed + i as u32))));
    packed(&blocks)
}

/// A game with two pools: one of the map, whose textures have three, two and one blocks and one, and one of people.
struct Game {
    at: Folder,
}

impl Game {
    const MAPS: [&[usize]; 4] = [&[256 * KIB, 64 * KIB, 20 * KIB], &[128 * KIB, 32 * KIB], &[64 * KIB], &[96 * KIB]];
    const PEDS: [&[usize]; 2] = [&[256 * KIB, 64 * KIB, 16 * KIB], &[8 * KIB, 4 * KIB]];

    fn new(name: &str) -> Game {
        let game = Game { at: Folder::new(name) };
        game.put("maps/ttdb_maps_0_7.ttpf", &pool(&Game::MAPS, 1));
        game.put("peds/ttdb_peds_0_3.TTPF", &pool(&Game::PEDS, 100));
        // (Neither is a pool, though one says so.)
        game.put("maps/ttdb_maps_0_7.txt", b"x");
        game.put("maps/broken.ttpf", b"RDS5 and nothing more");
        game
    }

    fn put(&self, name: &str, bytes: &[u8]) {
        let path = self.at.0.join("game").join(POOLS).join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn job(&self, what: What, choice: Option<Choice>) -> Job {
        // (The game's own program may well run on a PC with these tests.)
        Job { what, choice, world: None, form: Form::Raw, game: self.at.0.join("game"), folder: self.at.0.join("ahead"), program: "no program has this name.exe".into(), waits: None }
    }

    /// What it says of what there is, if there is to be all of it.
    fn state(&self) -> String {
        let said = self.job(What::State, Some(Choice::Everything)).state().unwrap();
        said.split_once(r#""state":""#).unwrap().1.split_once('"').unwrap().0.to_owned()
    }

    fn open(&self) -> (Vec<Open>, Vec<Piece>) {
        let job = self.job(What::State, None);
        job.open(&job.files().unwrap().0, false).unwrap()
    }

    /// Whether what is prepared of each piece is to the byte what the game's file says, and how many there are.
    fn right(&self) -> usize {
        self.right_of(Form::Raw)
    }

    /// The same of one kind of store.
    fn right_of(&self, form: Form) -> usize {
        let (open, pieces) = self.open();
        let Ok(from) = Reader::open_as(&form.folder(&self.at.0.join("ahead")), form) else { return 0 };
        let tables = Tables::builtin().unwrap();
        let mut unpacker = Unpacker::new(&tables);
        let mut n = 0;
        for piece in &pieces {
            let pool = &open[usize::from(piece.pool)];
            let mut out = vec![0xCC; piece.bytes as usize];
            if let Some(got) = from.get(pool.id(piece).unwrap(), &mut out) {
                let mut packed = vec![0; piece.stored as usize];
                pool.file.read(piece.at, &mut packed).unwrap();
                assert!(out[..got] == unpacker.unpack(piece.packing, &packed, piece.bytes).unwrap()[..], "{piece:?}");
                n += 1;
            }
        }
        n
    }
}

/// With the small blocks a pool has all of its packed ones, and in the order of the file each texture's lie together again.
#[test]
fn whole_textures_lie_as_in_their_pool() {
    let game = Game::new("ahead-whole");
    let (open, _) = game.open();
    let (mut large, mut all) = (Vec::new(), Vec::new());
    for (i, one) in open.iter().enumerate() {
        let pool = Pool::of(one.file).unwrap();
        large.extend(pieces_from(i as u16, &pool, LEAST));
        all.extend(pieces_from(i as u16, &pool, 1));
    }
    assert_eq!((large.len(), all.len()), (10, 12));
    let was = all.clone();
    let mut other = ordered(&open, &all, &HashMap::new(), 2.0);
    assert_ne!(other, was);
    as_they_lie(&mut other);
    assert_eq!(other, was);
    assert!(other.windows(2).all(|two| two[0].pool != two[1].pool || two[0].at + u64::from(two[0].stored) <= two[1].at));
}

#[test]
fn the_levels_of_a_texture_are_told_apart() {
    use Level::*;
    assert_eq!(levels(&[256, 64, 20, 4]), [Finest, Second, Tail, Tail]);
    assert_eq!(levels(&[4, 256, 64]), [Tail, Finest, Second], "it goes by how large they are");
    assert_eq!(levels(&[64, 64]), [Finest, Second]);
    assert_eq!((levels(&[64 << 10]), levels(&[(64 << 10) + 1]), levels(&[])), (vec![Tail], vec![Finest], vec![]));
}

#[test]
fn a_pool_is_worth_what_its_name_says() {
    let all = ["ttdb_maps_0_7", "ttdb_terrain_3_7", "ttdb_terrain_image_based_0_1", "ttdb_vehicles_loose_1_1", "ttdb_vehicles", "peds_loose", "decorations_0_3", "platform"];
    assert_eq!(all.map(group), [1.0, 1.0, 0.8, 0.7, 0.7, 0.5, 0.05, ANOTHER]);
    // The coarse end of anything that is on the street goes before the finest level of the map.
    assert!(value("ttdb_vehicles", Level::Tail, Packing::Stream, 1.0) > value("ttdb_maps_0_7", Level::Finest, Packing::Stream, 1.0));
    assert_eq!(value("ttdb_maps_0_7", Level::Second, Packing::Blocks(1), 3.0), 0.85 * 3.0);
}

/// Every block but the lists and what is too small; and the best first, always in the same order.
#[test]
fn the_best_goes_first() {
    let game = Game::new("ahead-order");
    let (open, pieces) = game.open();
    assert_eq!(open.iter().map(|pool| pool.name.as_str()).collect::<Vec<_>>(), ["ttdb_maps_0_7", "ttdb_peds_0_3"]);
    let of = |pieces: &[Piece]| pieces.iter().map(|piece| (piece.pool, piece.texture, piece.bytes as usize / KIB)).collect::<Vec<_>>();
    assert_eq!(of(&pieces), [(0, 0, 256), (0, 0, 64), (0, 0, 20), (0, 1, 128), (0, 1, 32), (0, 2, 64), (0, 3, 96), (1, 0, 256), (1, 0, 64), (1, 0, 16)]);
    let none = HashMap::new();
    let best = ordered(&open, &pieces, &none, 1.0);
    assert_eq!(of(&best), [(0, 0, 20), (0, 2, 64), (0, 1, 32), (0, 0, 64), (1, 0, 16), (1, 0, 64), (0, 3, 96), (0, 1, 128), (0, 0, 256), (1, 0, 256)]);
    // What the player's game has asked for goes before all of it, the oftenest first; then the rest of those textures, but not their finest level.
    let id = |i: usize| open[usize::from(pieces[i].pool)].id(&pieces[i]).unwrap();
    let asked = HashMap::from([(id(9), 3), (id(3), 200)]);
    let best = ordered(&open, &pieces, &asked, 1.0);
    assert_eq!(of(&best)[..4], [(0, 1, 128), (1, 0, 16), (0, 1, 32), (1, 0, 64)]);
    assert_eq!(of(&best)[4..], [(0, 0, 20), (0, 2, 64), (0, 0, 64), (0, 3, 96), (0, 0, 256), (1, 0, 256)]);
}

/// No more than there is room for, nothing twice, and in the order of the files.
#[test]
fn what_is_chosen_fits_into_the_room() {
    let game = Game::new("ahead-room");
    let (open, pieces) = game.open();
    let best = ordered(&open, &pieces, &HashMap::new(), 1.0);
    let all: u64 = pieces.iter().map(|piece| store::takes(piece.bytes)).sum();
    let (everything, sum) = chosen(&best, |_| false, u64::MAX);
    assert!(sum == all && everything.len() == pieces.len() && everything.is_sorted_by_key(|piece| (piece.pool, piece.at)));
    for room in (0..all + 9000).step_by(9000) {
        let (some, sum) = chosen(&best, |_| false, room);
        assert!(sum <= room && sum == some.iter().map(|piece| store::takes(piece.bytes)).sum::<u64>(), "{room}");
        // Nothing was left out that would have fitted.
        assert!(best.iter().all(|piece| some.contains(piece) || sum + store::takes(piece.bytes) > room), "{room}");
        let (rest, _) = chosen(&best, |piece| some.contains(piece), u64::MAX);
        assert_eq!(rest.len() + some.len(), pieces.len());
    }
}

/// Threads get neighbours of one pool, all of them once.
#[test]
fn a_run_has_neighbours_of_one_pool() {
    let one = |pool: u16, at: u64, bytes: u32| Piece { pool, texture: 0, level: Level::Tail, at, stored: 1, bytes, packing: Packing::Stream };
    const MIB: u32 = 1 << 20;
    let all = [one(0, 10, 5 * MIB), one(0, 20, 3 * MIB), one(0, 30, 1), one(1, 40, 1), one(1, 50, 20 * MIB), one(1, 60, 1), one(1, 5, 1)];
    assert_eq!(runs(&all), [0..2, 2..3, 3..4, 4..5, 5..6, 6..7]);
    assert!(runs(&[]).is_empty());
}

#[test]
fn a_note_says_the_next_time_what_it_said() {
    let note = Note { pools: "abc".into(), choice: Choice::Room(20 << 30), world: None, slower: 2.25, planned: 12_345, done: false };
    for note in [note.clone(), Note { choice: Choice::Everything, done: true, ..note.clone() }] {
        assert_eq!(Note::of(&note.text()), Some(note));
    }
    for (is, wrong) in [("slower 2.25", "slower 0"), ("slower 2.25", "slower NaN"), ("choice 21474836480", "choice some"), ("pools", "fools"), ("planned 12345", "")] {
        assert_eq!(Note::of(&note.text().replace(is, wrong)), None, "{wrong}");
    }
}

#[test]
fn what_is_said_is_json() {
    assert_eq!(quoted("C:\\a \"b\"\n\u{e9}"), r#""C:\\a \"b\"\u000a"#.to_owned() + "\u{e9}\"");
    let word = |word: &str| OsString::from(word);
    let given = ["prepare", r"D:\game", r"C:\ahead", "1000", r"C:\nxiaohu.exe", "-"].map(word);
    let job = Job::of(&given).unwrap();
    assert!((job.what, job.choice) == (What::Prepare, Some(Choice::Room(1000))) && job.game == Path::new(r"D:\game") && job.waits.is_none());
    for (i, wrong) in [(0, "stop"), (3, "ten"), (3, "-5"), (5, "me")] {
        let mut given = given.clone();
        given[i] = word(wrong);
        assert!(Job::of(&given).is_none(), "{wrong}");
    }
    assert!(Job::of(&given[1..]).is_none());
}

/// All of it is prepared, to the byte, and the next time there is nothing left to do. Another version of the game's files: anew.
#[test]
fn everything_is_prepared_to_the_byte() {
    let game = Game::new("ahead-everything");
    let everything = game.job(What::Prepare, Some(Choice::Everything));
    assert_eq!(game.state(), "none");
    assert_eq!(everything.does(), Ok(None));
    assert_eq!((game.right(), game.state().as_str()), (10, "ready"));
    let note = Note::read(&everything.folder).unwrap();
    let there = store::state(&everything.folder);
    // (A part of the store has some bytes of its own at its beginning.)
    assert!(note.done && note.choice == Choice::Everything && there.bytes - note.planned < 1024 && there.pieces == 10 && !there.old);
    assert_eq!((everything.does(), game.right(), store::state(&everything.folder).pieces), (Ok(None), 10, 10));
    assert_eq!(game.job(What::Check, None).does(), Ok(None));
    assert_eq!(game.job(What::State, Some(Choice::Everything)).does(), Ok(None));
    // As long as before, and other pictures in it.
    game.put("maps/ttdb_maps_0_7.ttpf", &pool(&Game::MAPS, 500));
    let path = game.at.0.join("game").join(POOLS).join("maps/ttdb_maps_0_7.ttpf");
    std::fs::File::options().write(true).open(path).unwrap().set_modified(std::time::SystemTime::now() + Duration::from_secs(60)).unwrap();
    assert_eq!((game.right(), game.state().as_str()), (3, "old"), "the people's are as they were, and of the map's nothing is found");
    assert_eq!((everything.does(), game.right(), store::state(&everything.folder).pieces), (Ok(None), 10, 10));
    assert_eq!(game.job(What::Delete, None).does(), Ok(None));
    assert_eq!((game.right(), store::state(&everything.folder).pieces), (0, 0));
}

/// An update of the game that changes one small pool: what was prepared of the others stays where it is, and that one alone is prepared anew. (Where more of it is another one all
/// begins anew: the test before this one.)
#[test]
fn a_small_update_of_the_game_costs_little() {
    let game = Game::new("ahead-update");
    let ui = |seed| game.put("ui/ttdb_ui.ttpf", &pool(&[&[32 * KIB]], seed));
    ui(900);
    let everything = game.job(What::Prepare, Some(Choice::Everything));
    assert_eq!((everything.does(), game.right()), (Ok(None), 11));
    let part = everything.folder.join("part-000.bin");
    let before = std::fs::read(&part).unwrap();
    ui(950);
    let path = game.at.0.join("game").join(POOLS).join("ui/ttdb_ui.ttpf");
    std::fs::File::options().write(true).open(path).unwrap().set_modified(std::time::SystemTime::now() + Duration::from_secs(60)).unwrap();
    assert_eq!((game.right(), game.state().as_str()), (10, "part"));
    assert_eq!((everything.does(), game.right(), store::state(&everything.folder).pieces, game.state().as_str()), (Ok(None), 11, 12, "ready"));
    let after = std::fs::read(&part).unwrap();
    assert!(after.len() == before.len() + 32 * KIB && after[..before.len()] == before[..], "what was there is where it was");
}

/// The same with a size that is full: it ends, takes no more room than was chosen, and the card hears how much is still good. (Here all lies in one part. How much stays where there are many is
/// [`beside`]'s doing, below.)
#[test]
fn a_small_update_costs_little_with_a_size_too() {
    let game = Game::new("ahead-update-size");
    let ui = |seed| game.put("ui/ttdb_ui.ttpf", &pool(&[&[32 * KIB]], seed));
    ui(900);
    let there = |job: &Job| store::state(&job.folder).bytes;
    let everything = game.job(What::Prepare, Some(Choice::Everything));
    assert_eq!(everything.does(), Ok(None));
    // (Just as much as all of it: then there is no room for both files.)
    let size = game.job(What::Prepare, Some(Choice::Room(there(&everything))));
    assert_eq!((size.does(), game.right()), (Ok(None), 11));
    let state = || game.job(What::State, size.choice).state().unwrap();
    assert!(!state().contains("changed"), "{}", state());
    let before = there(&size);
    ui(950);
    let path = game.at.0.join("game").join(POOLS).join("ui/ttdb_ui.ttpf");
    std::fs::File::options().write(true).open(path).unwrap().set_modified(std::time::SystemTime::now() + Duration::from_secs(60)).unwrap();
    // (Nor is the beginning of the part a piece.)
    let good = before - store::takes(32 << 10) - store::takes(1);
    assert!(state().contains(&format!(r#""changed":true,"good":{good}"#)), "{}", state());
    assert_eq!(size.does(), Ok(None));
    assert!(there(&size) <= before && game.right() >= 10, "{} of {before}, {} right", there(&size), game.right());
    assert!(!state().contains("changed"), "{}", state());
}

#[test]
fn what_is_gone_takes_its_room_from_the_least() {
    assert_eq!([beside(1000, 900, 0), beside(1000, 900, 90), beside(1000, 900, 91), beside(u64::MAX, 900, 90), beside(50, 900, 90)], [1000, 910, 1000, u64::MAX, 0]);
}

/// It ends when it is asked to, keeps what is done, and goes on there; and with more room later it only adds.
#[test]
fn it_ends_when_it_is_asked_to_and_goes_on() {
    let game = Game::new("ahead-stop");
    let small = game.job(What::Prepare, Some(Choice::Room(200 << 10)));
    // The game runs. (Here this program stands for it. Nobody who only has its name at the end of another one is it.)
    let runs = std::env::current_exe().unwrap();
    for what in [What::Prepare, What::Delete] {
        assert_eq!(Job { program: runs.clone(), ..game.job(what, small.choice) }.does(), Ok(Some(Ends::Game)));
    }
    assert!(!runs_now(&runs.with_file_name(format!("a{}", runs.file_name().unwrap().to_string_lossy()))));
    assert_eq!((small.does(), store::state(&small.folder).pieces > 0), (Ok(None), true));
    let some = game.right();
    assert!((3..10).contains(&some) && store::state(&small.folder).bytes <= 200 << 10);
    // Asked for by the file: before anything is unpacked, and by whom.
    for (says, ends) in [(&b""[..], Ends::Asked), (b"game", Ends::Game)] {
        std::fs::write(small.folder.join(STOP), says).unwrap();
        assert_eq!(small.ends(), Some(ends));
    }
    // (One from before does not stop the next.)
    let large = game.job(What::Prepare, Some(Choice::Room(10 << 20)));
    assert_eq!((large.does(), game.right()), (Ok(None), 10));
    // Two at once: the second one says so.
    let first = Writer::open(&large.folder).unwrap();
    assert!(large.does().unwrap_err().starts_with("another preparation is under way"));
    drop(first);
    assert_eq!(large.does(), Ok(None));
}

/// What the player's game has asked for since the last time gets its room, though all of that was used; and with nothing new nothing is written.
#[test]
fn what_the_game_asked_for_since_gets_its_room() {
    let game = Game::new("ahead-renewed");
    let job = game.job(What::Prepare, Some(Choice::Room(300 << 10)));
    let ready = || job.state().map(|said| said.contains(r#""state":"ready""#) && said.contains(r#""needs":0,"#));
    let (open, pieces) = game.open();
    let id = |i: usize| open[usize::from(pieces[i].pool)].id(&pieces[i]).unwrap();
    let has = || {
        let there = Reader::open(&job.folder).unwrap();
        (0..pieces.len()).filter(|&i| there.has(id(i))).collect::<Vec<_>>()
    };
    assert_eq!((job.does(), has(), ready()), (Ok(None), vec![1, 2, 4, 5, 8, 9], Ok(true)));
    // The finest level of one of the people's: by the table that goes last.
    store::write_asked(&job.folder, &HashMap::from([(id(7), 9)])).unwrap();
    assert_eq!(ready(), Ok(false), "it is ready, and something is wanted that is not there");
    assert_eq!((job.does(), has(), ready()), (Ok(None), vec![2, 7, 9], Ok(true)));
    assert!(game.right() == 3 && store::state(&job.folder).bytes <= 300 << 10);
    let written = || std::fs::metadata(job.folder.join("part-000.idx")).unwrap().modified().unwrap();
    let before = written();
    assert_eq!((job.does(), has(), written() == before), (Ok(None), vec![2, 7, 9], true));
}

/// Broken off in the middle, twice: what is there is right each time, and the next one goes on until all of it is.
#[test]
fn one_that_is_broken_off_goes_on() {
    let game = Game::new("ahead-broken");
    let textures: Vec<&[usize]> = vec![&[160 * KIB, 32 * KIB]; 120];
    game.put("props/ttdb_props_0_3.ttpf", &pool(&textures, 7000));
    let job = game.job(What::Prepare, Some(Choice::Everything));
    let laid = || std::fs::metadata(job.folder.join("part-000.bin")).map_or(0, |part| part.len());
    let mut there = 0;
    for _ in 0..2 {
        let before = laid();
        // (As soon as a run is laid in. The threads have the next ones in hand then, and those are let go.)
        let mut ends = || (laid() > before + (1 << 20)).then_some(Ends::Asked);
        assert_eq!(job.prepares(Choice::Everything, &mut ends), Ok(Some(Ends::Asked)));
        let now = game.right();
        assert!((there + 1..250).contains(&now) && now as u64 == store::state(&job.folder).pieces, "{there}, then {now}");
        assert_eq!(game.state(), "part");
        there = now;
    }
    assert_eq!((job.does(), game.right(), game.state().as_str()), (Ok(None), 250, "ready"));
}

/// Whoever waited for it is gone, and it ends.
#[test]
fn it_ends_with_whoever_started_it() {
    let game = Game::new("ahead-waits");
    let mut other = std::process::Command::new("cmd").args(["/c", "pause"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
    let job = Job { waits: Process::of(other.id()), ..game.job(What::Prepare, Some(Choice::Everything)) };
    assert!(job.waits.is_some() && job.ends().is_none());
    other.kill().unwrap();
    other.wait().unwrap();
    assert_eq!((job.ends(), job.does()), (Some(Ends::Asked), Ok(Some(Ends::Asked))));
}

/// A block that is damaged in the game's file is left out, and the others are not.
#[test]
fn a_damaged_block_is_left_out() {
    let game = Game::new("ahead-damaged");
    let (_, pieces) = game.open();
    let mut maps = pool(&Game::MAPS, 1);
    maps[pieces[1].at as usize + 3000] ^= 0x40;
    game.put("maps/ttdb_maps_0_7.ttpf", &maps);
    assert_eq!(game.job(What::Prepare, Some(Choice::Everything)).does(), Ok(None));
    let (open, pieces) = game.open();
    let from = Reader::open(&game.at.0.join("ahead")).unwrap();
    let there = pieces.iter().map(|piece| from.get(open[usize::from(piece.pool)].id(piece).unwrap(), &mut vec![0; piece.bytes as usize]).is_some());
    assert_eq!(there.collect::<Vec<_>>(), [true, false, true, true, true, true, true, true, true, true]);
}

/// The drive with the folder for temporary files is there, and either turns or does not. (One that says nothing of it is none of a PC a game runs on.)
#[test]
fn a_drive_says_whether_it_turns() {
    println!("the drive for temporary files turns: {:?}", turns(&std::env::temp_dir()));
    assert_eq!(turns(Path::new(r"\\nobody\nothing")), None);
    let desc = |removable: u8, bus: u32| {
        let mut raw = [0u8; 40];
        raw[10] = removable;
        raw[28..32].copy_from_slice(&bus.to_le_bytes());
        raw
    };
    assert!(!is_usb_or_removable(&desc(0, 17)), "NVMe");
    assert!(!is_usb_or_removable(&desc(0, 11)), "SATA");
    assert!(is_usb_or_removable(&desc(0, 7)), "USB");
    assert!(is_usb_or_removable(&desc(1, 11)), "removable media");
    assert!(!is_usb_or_removable(&[0u8; 31]), "short descriptor");
}

/// Neighbouring pieces within `READ_GAP` and `READ_MAX` are read together, while large skipped gaps split the read; a piece larger than `READ_MAX` stands alone.
#[test]
fn read_spans_coalesces_neighbours_and_skips_large_gaps() {
    let one = |at: u64, stored: u32| Piece { pool: 0, texture: 0, level: Level::Tail, at, stored, bytes: stored, packing: Packing::Stream };
    let big = READ_MAX as u32 + 1024;
    let run = [
        one(0, 1000),
        one(1000 + READ_GAP, 2000),
        one(1000 + READ_GAP + 2000 + READ_GAP + 1, 1500),
        one(10 << 20, big),
        one((10 << 20) + u64::from(big), 500),
    ];
    assert_eq!(read_spans(&run), [0..2, 2..3, 3..4, 4..5]);
    assert!(read_spans(&[]).is_empty());
}

/// On a resumed run and on the first tick, pace and remaining seconds come from the bytes laid in this run, not what was already there.
#[test]
fn says_pace_uses_session_delta_from_the_first_tick() {
    let gib = 1u64 << 30;
    let mut says = Says::new(10 * gib, 4 * gib);
    let t0 = says.began;
    // Too soon: no spurious spike.
    assert_eq!(says.pace_and_seconds(t0 + Duration::from_millis(100), 4 * gib + (100 << 20)), (0, 0));
    // Half a second in, 500 MiB laid since start -> ~1000 MiB/s, ~5.5 GiB left -> ~5 s.
    let (pace, seconds) = says.pace_and_seconds(t0 + Duration::from_millis(500), 4 * gib + (500 << 20));
    assert!((999 << 20..=1001 << 20).contains(&pace), "{pace}");
    assert!((5..=6).contains(&seconds), "{seconds}");
}

/// A drive that takes at least twice as long as unpacking (and >= 1 ms) is refused before writing, while SATA-range drives only warn; the unbuffered probe reads past Windows' cache and leaves no file behind.
#[test]
fn a_slow_drive_is_refused_and_a_probe_leaves_nothing() {
    let took = |all: &[u64]| usual(all.iter().map(|&us| Duration::from_micros(us)).collect()).as_micros();
    assert_eq!([took(&[400; 64]), took(&[&[400; 60][..], &[60_000; 4]].concat()), took(&[7]), took(&[])], [400, 400, 7, 0]);
    assert!(too_slow(500, 1000) && too_slow(1000, 2000) && too_slow(800, 2500));
    assert!(!too_slow(1000, 1999) && !too_slow(560, 450) && !too_slow(400, 900) && !too_slow(0, 2000));
    let game = Game::new("ahead-probe");
    let job = game.job(What::Prepare, Some(Choice::Everything));
    std::fs::create_dir_all(&job.folder).unwrap();
    let (probe, file, total) = make_probe(&job.folder, 16 * KIB as u64).unwrap();
    assert_eq!(total, 16 * KIB as u64);
    let mut buf = vec![Sector([0; PAGE as usize]); 4];
    let first = read_unbuffered(&file, 0, PAGE as usize, &mut buf).unwrap().to_vec();
    let second = read_unbuffered(&file, PAGE + 17, 64, &mut buf).unwrap().to_vec();
    assert!(first.iter().any(|&b| b != 0) && second != first[17..17 + 64]);
    drop(file);
    drop(probe);
    assert!(!job.folder.join("plan.probe").exists());
    // Works on a fresh folder before any part-000.bin exists, and leaves no probe file behind.
    let (open, pieces) = game.open();
    let tables = Tables::builtin().unwrap();
    assert_eq!(job.helps(&open, &tables, &pieces), Ok(()));
    assert!(!job.folder.join("plan.probe").exists());
}

/// An empty, old or broken asked.bin does no harm, and a zero-count entry never promotes a block ahead of the table.
#[test]
fn an_empty_old_or_broken_asked_list_does_no_harm() {
    let game = Game::new("ahead-asked-bad");
    let (open, pieces) = game.open();
    let base = ordered(&open, &pieces, &HashMap::new(), 1.0);
    let last_id = open[usize::from(pieces[7].pool)].id(&pieces[7]).unwrap();
    assert_eq!(ordered(&open, &pieces, &HashMap::from([(last_id, 0)]), 1.0), base);
    let job = game.job(What::Prepare, Some(Choice::Room(200 << 10)));
    std::fs::create_dir_all(&job.folder).unwrap();
    let asked_file = job.folder.join("asked.bin");
    let stale_file = game.at.file("old.ttpf", &bytes(64, 9)).file();
    let old_id = store::id(stale_file, 0, 32, 64, Packing::Stream).unwrap();
    let prepared_ids = || {
        let from = Reader::open(&job.folder).unwrap();
        pieces.iter().enumerate().filter(|(_, piece)| from.has(open[usize::from(piece.pool)].id(piece).unwrap())).map(|(i, _)| i).collect::<Vec<_>>()
    };
    let mut expected = Vec::new();
    for kind in 0..4 {
        let _ = store::delete(&job.folder);
        match kind {
            0 => std::fs::write(&asked_file, b"").unwrap(),
            1 => std::fs::write(&asked_file, b"broken asked list").unwrap(),
            2 => {
                store::write_asked(&job.folder, &HashMap::from([(last_id, 5)])).unwrap();
                let mut raw = std::fs::read(&asked_file).unwrap();
                raw[24] ^= 0xFF;
                std::fs::write(&asked_file, raw).unwrap();
            }
            _ => store::write_asked(&job.folder, &HashMap::from([(old_id, 200)])).unwrap(),
        }
        assert_eq!(job.does(), Ok(None), "{kind}");
        let got = prepared_ids();
        if kind == 0 {
            expected = got;
            assert!(!expected.is_empty() && !expected.contains(&7));
        } else {
            assert_eq!(got, expected, "{kind}");
        }
        assert!(game.right() == expected.len() && store::state(&job.folder).bytes <= 200 << 10, "{kind}");
    }
}

/// A second launcher does not eat the first one's stop file, stop is heard during pool scanning and unpacking, one bad sector (1117) is not treated as a lost drive, and unknown free space maps to `-1`.
#[test]
fn second_writer_keeps_stop_file_and_stop_is_heard_early() {
    let game = Game::new("ahead-break-05b");
    let job = game.job(What::Prepare, Some(Choice::Everything));
    let held = Writer::open(&job.folder).unwrap();
    std::fs::write(job.folder.join(STOP), b"game").unwrap();
    assert!(job.does().unwrap_err().starts_with("another preparation is under way"));
    assert_eq!(std::fs::read(job.folder.join(STOP)).unwrap(), b"game");
    drop(held);
    assert_eq!(job.prepares(Choice::Everything, &mut || Some(Ends::Game)), Ok(Some(Ends::Game)));
    assert_eq!(store::state(&job.folder).pieces, 0);
    let (open, pieces) = game.open();
    let tables = Tables::builtin().unwrap();
    let mut unpacker = Unpacker::new(&tables);
    assert_eq!(unpacker.run(open[0].file, &pieces[..1], &AtomicBool::new(true)), Err(None));
    assert!(drive_gone(&io::Error::from_raw_os_error(433)) && drive_gone(&io::Error::from_raw_os_error(1167)) && !drive_gone(&io::Error::from_raw_os_error(1117)));
    assert_eq!([0, 1024, u64::MAX].map(json_free), [0, 1024, -1]);
}

/// Pools under `pack\*\data\ttdb` are discovered too, and adding a pack later keeps what was already prepared and only prepares the new pieces.
#[test]
fn pack_pools_are_prepared_too() {
    let game = Game::new("ahead-packs");
    let everything = game.job(What::Prepare, Some(Choice::Everything));
    assert_eq!((everything.does(), game.right(), game.state().as_str()), (Ok(None), 10, "ready"));
    let pack = game.at.0.join("game").join(PACKS).join("dlc1").join(POOLS).join("ttdb_dlc_0_1.ttpf");
    std::fs::create_dir_all(pack.parent().unwrap()).unwrap();
    std::fs::write(&pack, pool(&[&[128 * KIB, 32 * KIB]], 900)).unwrap();
    assert_eq!((game.right(), game.state().as_str()), (10, "part"));
    let said = game.job(What::State, Some(Choice::Everything)).state().unwrap();
    let needs: u64 = said.split_once(r#""needs":"#).unwrap().1.split_once(',').unwrap().0.parse().unwrap();
    assert_eq!(needs, store::takes((128 * KIB) as u32) + store::takes((32 * KIB) as u32));
    assert_eq!((everything.does(), game.right(), store::state(&everything.folder).pieces, game.state().as_str()), (Ok(None), 12, 12, "ready"));
    assert_eq!(game.job(What::Check, None).does(), Ok(None));
}

/// Runtime-filled `.rpf` bytes do not count as dead pool bytes when checking whether a store survives a small update.
#[test]
fn stays_ignores_runtime_filled_bytes_when_pools_update() {
    let gib = 1u64 << 30;
    assert!(stays_with(179 * gib, 40 * gib, 139 * gib, 100 * gib));
    assert!(stays_with(179 * gib, 40 * gib, 130 * gib, 100 * gib));
    assert!(!stays_with(179 * gib, 40 * gib, 109 * gib, 100 * gib));
    assert!(!stays_with(40 * gib, 40 * gib, 0, 100 * gib));
}

/// After an update, or with other times of writing alone, --state with a choice (the launcher's card) says old where most of it is of no use any more. Without one (PLAY, which waits for
/// the answer) no pool is opened, and what still fits goes on being used.
#[test]
fn an_update_is_told_to_the_card_and_never_holds_up_play() {
    let game = Game::new("ahead-state-none-update");
    let ui = |seed| game.put("ui/ttdb_ui.ttpf", &pool(&[&[32 * KIB]], seed));
    ui(900);
    let everything = game.job(What::Prepare, Some(Choice::Everything));
    assert_eq!(everything.does(), Ok(None));
    let state_none = || game.job(What::State, None).state().unwrap();
    assert!(state_none().contains(r#""state":"ready""#));
    // Touch only the small pool's write time (<= 10% of the store): still usable (part).
    let ui_path = game.at.0.join("game").join(POOLS).join("ui/ttdb_ui.ttpf");
    std::fs::File::options().write(true).open(&ui_path).unwrap().set_modified(std::time::SystemTime::now() + Duration::from_secs(60)).unwrap();
    assert!(state_none().contains(r#""state":"part""#));
    // Touch the large map pool's write time alone (> 10% of the store): old for the card, and PLAY is not held up.
    let map_path = game.at.0.join("game").join(POOLS).join("maps/ttdb_maps_0_7.ttpf");
    std::fs::File::options().write(true).open(&map_path).unwrap().set_modified(std::time::SystemTime::now() + Duration::from_secs(60)).unwrap();
    assert!(game.job(What::State, Some(Choice::Everything)).state().unwrap().contains(r#""state":"old""#));
    assert!(state_none().contains(r#""state":"part""#));
}

/// Updating a small pack pool (`gone <= bytes / 10`) keeps the existing store in place and prepares only the changed pack; updating a large pool (`gone > bytes / 10`) rebuilds cleanly so dead pieces stay bounded.
#[test]
fn tenth_limit_and_pack_pool_update_keep_or_rebuild_cleanly() {
    let game = Game::new("ahead-tenth-pack");
    game.put("big/ttdb_big_0_1.ttpf", &pool(&[&[512 * KIB, 512 * KIB]], 300));
    let pack = game.at.0.join("game").join(PACKS).join("dlc1").join(POOLS).join("ttdb_dlc_0_1.ttpf");
    std::fs::create_dir_all(pack.parent().unwrap()).unwrap();
    std::fs::write(&pack, pool(&[&[32 * KIB]], 900)).unwrap();

    let everything = game.job(What::Prepare, Some(Choice::Everything));
    assert_eq!((everything.does(), game.right(), store::state(&everything.folder).pieces, game.state().as_str()), (Ok(None), 13, 13, "ready"));
    let part = everything.folder.join("part-000.bin");
    let before = std::fs::read(&part).unwrap();

    // Small update in pack\dlc1 (32 KiB <= total / 10): keeps unchanged pieces intact and appends only the new pack piece.
    std::fs::write(&pack, pool(&[&[32 * KIB]], 950)).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&pack)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    assert_eq!((game.right(), game.state().as_str()), (12, "part"));
    assert_eq!((everything.does(), game.right(), store::state(&everything.folder).pieces, game.state().as_str()), (Ok(None), 13, 14, "ready"));
    let after = std::fs::read(&part).unwrap();
    assert!(after.len() == before.len() + 32 * KIB && after[..before.len()] == before[..]);
    assert_eq!(game.job(What::Check, None).does(), Ok(None));

    // Large update (> 10% of the store): marks old and rebuilds cleanly so dead pieces are reclaimed.
    game.put("big/ttdb_big_0_1.ttpf", &pool(&[&[512 * KIB, 512 * KIB]], 400));
    let big_path = game.at.0.join("game").join(POOLS).join("big/ttdb_big_0_1.ttpf");
    std::fs::File::options()
        .write(true)
        .open(&big_path)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + Duration::from_secs(120))
        .unwrap();
    assert_eq!(game.state().as_str(), "old");
    assert_eq!((everything.does(), game.right(), store::state(&everything.folder).pieces, game.state().as_str()), (Ok(None), 13, 13, "ready"));
    assert_eq!(game.job(What::Check, None).does(), Ok(None));
}

/// A pool or archive replaced while preparing is never stamped under its old Id, and plan.txt is not marked done.
#[test]
fn a_file_replaced_while_preparing_stops_cleanly() {
    let game = Game::new("ahead-replaced-midrun");
    let job = game.job(What::Prepare, Some(Choice::Everything));
    let map_path = game.at.0.join("game").join(POOLS).join("maps/ttdb_maps_0_7.ttpf");
    let mut touched = false;
    let mut ends = || {
        if !touched && job.folder.join(NOTE).exists() {
            touched = true;
            std::fs::File::options().write(true).open(&map_path).unwrap().set_modified(std::time::SystemTime::now() + Duration::from_secs(60)).unwrap();
        }
        None
    };
    let err = job.prepares(Choice::Everything, &mut ends).unwrap_err();
    assert!(err.contains("changed while preparing"), "{err}");
    assert!(Note::read(&job.folder).is_some_and(|note| !note.done));
}
