use super::super::super::archives::tests::{Made, made, word_of, written_down};
use super::super::super::asked_archives::tests::written_down as asked_for;
use super::*;

/// What is in the game's folder of the made archive, and where. (Behind another archive's beginning, as one that lies in another.)
const NAME: &str = r"levels\a.rpf";
const ALL: Option<u64> = Some(1 << 30);

/// A game with its pools and an archive, whose list the game has written down.
fn game(name: &str) -> (Game, Made) {
    let (game, made) = (Game::new(name), made(4096));
    let path = game.at.0.join("game").join(NAME);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, &made.file).unwrap();
    written_down(&game.at.0.join("ahead"), &game.at.0.join("game"), NAME, &made);
    (game, made)
}

fn job(game: &Game, what: What, choice: Option<Choice>, world: Option<u64>) -> Job {
    Job { world, ..game.job(what, choice) }
}

fn open(game: &Game) -> (Vec<Open>, Vec<Piece>, [usize; 2]) {
    let job = job(game, What::State, None, ALL);
    let (mut open, mut pieces) = job.open(&job.files().unwrap().0, false).unwrap();
    let lists = job.adds_the_world(true, &mut open, &mut pieces);
    (open, pieces, lists)
}

/// How many pieces there are in the store.
fn there(game: &Game) -> u64 {
    store::state(&game.at.0.join("ahead")).pieces as u64
}

/// The packed pieces of the archive, with the numbers the engine asks with.
fn wanted(made: &Made) -> Vec<(u64, u32, u32)> {
    made.things.iter().flatten().filter(|(_, piece, _)| piece.packed).map(|(at, piece, _)| (*at, piece.stored, piece.bytes)).collect()
}

/// They are prepared beside the pools, to the byte, and found by what the engine asks with, each thing with its small last piece; and only for whoever asks for them.
#[test]
fn the_world_is_prepared_too() {
    // (Its folder stands in the line of the state: so not the word that is looked for there.)
    let (game, made) = game("ahead-archives");
    let (all, pieces, lists) = open(&game);
    let archive = all.last().unwrap();
    assert_eq!((archive.name.as_str(), all.len(), lists), (r"archive levels\a.rpf", 3, [1, 0]));
    let own: Vec<_> = pieces.iter().filter(|piece| is_of_the_world(&all, piece)).map(|piece| (piece.at, piece.stored, piece.bytes)).collect();
    assert_eq!((own.len(), &own), (6, &wanted(&made)));
    assert_eq!(of_pools(&all, &pieces), game.open().1);

    // Without a word of it: the textures alone, and nothing said of a world.
    assert_eq!(job(&game, What::Prepare, Some(Choice::Everything), None).does(), Ok(None));
    assert_eq!((game.right(), there(&game)), (10, 10));
    let note = || Note::read(&game.at.0.join("ahead")).unwrap();
    assert!(!note().text().contains("world"));
    let state = |world| job(&game, What::State, Some(Choice::Everything), world).state().unwrap();
    let without = state(None);
    assert!(without.contains(r#""state":"ready""#) && !without.contains("world"), "{without}");
    let with = state(ALL);
    assert!(with.contains(r#""state":"part""#) && with.contains(r#""lists":1"#) && !with.contains(r#""world_needs":0"#), "{with}");

    // With it: all of both.
    assert_eq!(job(&game, What::Prepare, Some(Choice::Everything), ALL).does(), Ok(None));
    assert_eq!((game.right(), there(&game), note().world), (10, 16, ALL));
    let from = Reader::open(&game.at.0.join("ahead")).unwrap();
    for (at, piece, says) in made.things.iter().flatten().filter(|(_, piece, _)| piece.packed) {
        let mut out = vec![0; piece.bytes as usize];
        let got = from.get(store::id(archive.file, *at, piece.stored, piece.bytes, Packing::Stream).unwrap(), &mut out);
        assert!(got == Some(out.len()) && out == *says);
    }
    drop(from);
    assert_eq!(job(&game, What::Check, None, None).does(), Ok(None));
    let with = state(ALL);
    assert!(with.contains(r#""state":"ready""#) && with.contains(r#""world_needs":0"#), "{with}");
    assert_eq!(Note::of(&note().text()), Some(note()));

    // Nobody wants it any more: it goes, and the textures stay.
    assert_eq!(job(&game, What::Prepare, Some(Choice::Everything), None).does(), Ok(None));
    assert_eq!((game.right(), there(&game), note().world), (10, 10, None));
}

/// The world has room of its own: what it gets is taken from no texture, and it gets no more.
#[test]
fn the_world_has_room_of_its_own() {
    let (game, _) = game("ahead-world-room");
    let (all, pieces, _) = open(&game);
    let bytes = |pieces: &[Piece]| pieces.iter().map(|piece| store::takes(piece.bytes)).sum::<u64>();
    let textures = 200 << 10;
    let alone = chosen(&ordered(&all, of_pools(&all, &pieces), &HashMap::new(), 1.0), |_| false, textures).0;
    for (room, things) in [(0, 0), (20 << 10, 1), (80 << 10, 2), (1 << 30, 3)] {
        let (best, most) = job(&game, What::State, None, Some(room)).best(&all, &pieces, &HashMap::new(), 1.0, Choice::Room(textures), false);
        let (of_textures, world) = best.split_at(alone.len());
        assert_eq!(of_textures, alone);
        assert!(world.iter().all(|piece| is_of_the_world(&all, piece)) && bytes(world) <= room && bytes(&best) <= most, "{room}");
        assert_eq!(world.iter().map(|piece| piece.texture).collect::<HashSet<_>>().len(), things, "{room}");
    }
}

/// What the game has asked for goes first, and all of it: it asks for a thing whole, and it is counted by its first packed piece. The others by what they are, and none is torn apart.
#[test]
fn a_thing_goes_as_a_whole() {
    let (game, made) = game("ahead-things");
    let of = |pieces: &[Piece]| pieces.iter().map(|piece| piece.texture).collect::<Vec<_>>();
    let best = |(all, pieces, _): (Vec<Open>, Vec<Piece>, [usize; 2])| of(&best_of_the_world(&all, &pieces[of_pools(&all, &pieces).len()..], u64::MAX).0);
    // (A model of three packed pieces, a plain file of two, and structures of one.)
    assert_eq!(best(open(&game)), [0, 0, 0, 2, 1, 1]);
    let (at, piece, _) = made.things[1].iter().find(|(_, piece, _)| piece.packed).unwrap();
    let file = open(&game).0[2].file;
    let kept = game.at.0.join("ahead").join(archives::FOLDER);
    store::write_asked(&kept, &HashMap::from([(store::id(file, *at, piece.stored, piece.bytes, Packing::Stream).unwrap(), 7)])).unwrap();
    assert_eq!(best(open(&game)), [1, 1, 0, 0, 0, 2]);
}

/// A list of another file than the one that is there says nothing; without lists there are the textures, and that is no fault.
#[test]
fn an_archive_that_is_another_one_is_left_out() {
    let (game, _) = game("ahead-other-archive");
    let path = game.at.0.join("game").join(NAME);
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(std::time::SystemTime::now() + Duration::from_secs(60)).unwrap();
    let count = || {
        let (_, pieces, lists) = open(&game);
        (pieces.len(), lists)
    };
    assert_eq!(count(), (10, [0, 1]));
    std::fs::remove_file(&path).unwrap();
    assert_eq!(count(), (10, [0, 1]));
    archives::forget(&game.at.0.join("ahead")).unwrap();
    assert_eq!(count(), (10, [0, 0]));
    assert_eq!(job(&game, What::Prepare, Some(Choice::Everything), ALL).does(), Ok(None));
    assert_eq!((game.right(), there(&game)), (10, 10));
    let state = job(&game, What::State, Some(Choice::Everything), ALL).state().unwrap();
    assert!(state.contains(r#""state":"ready""#) && state.contains(r#""lists":0,"world":0,"world_needs":0"#), "{state}");
}

/// Its textures are others now, and nobody says a word of the world this time: what is still good of both stays.
#[test]
fn a_changed_pool_does_not_cost_the_world() {
    let (game, _) = game("ahead-world-stays");
    assert_eq!(job(&game, What::Prepare, Some(Choice::Everything), ALL).does(), Ok(None));
    let (all, pieces, _) = open(&game);
    let from = Reader::open(&game.at.0.join("ahead")).unwrap();
    let bytes = |pieces: &[Piece]| pieces.iter().map(|piece| store::takes(piece.bytes)).sum::<u64>();
    let job = job(&game, What::State, None, None);
    assert!(job.stays(bytes(&pieces), &all, &pieces, |id| from.has(id)));
    // (Known by the textures alone a sixth of it would be of no use.)
    assert!(!job.stays(bytes(&pieces), &all, of_pools(&all, &pieces), |id| from.has(id)));
}

/// Without any list of the archives: what the game has asked for is enough. Whole things, the oftenest first, the small ones too, found by what the engine asks with; and nothing else.
#[test]
fn what_was_asked_for_needs_no_list() {
    let (game, made) = (Game::new("ahead-asked"), made(4096));
    let path = game.at.0.join("game").join(NAME);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, &made.file).unwrap();
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let file: &'static File = Box::leak(Box::new(File::open(&wide, &format!(r"g:\{NAME}")).unwrap()));
    let words = |thing: usize| made.things[thing].iter().map(|(_, piece, _)| word_of(piece)).collect::<Vec<_>>();
    // The structures of one piece four times, the model once, and one of its pieces by itself; nobody has asked for the plain file.
    let (at, small, _) = &made.things[0][3];
    let things = [(made.things[0][0].0, words(0), 1), (*at, vec![word_of(small)], 2), (made.things[2][0].0, words(2), 4)];
    asked_for(&game.at.0.join("ahead"), file, &things);
    let (all, pieces, lists) = open(&game);
    assert_eq!(lists, [1, 0]);
    let (best, _) = best_of_the_world(&all, &pieces[of_pools(&all, &pieces).len()..], u64::MAX);
    let own: Vec<_> = best.iter().map(|piece| (piece.at, piece.stored, piece.bytes)).collect();
    let packed = |thing: usize| made.things[thing].iter().filter(|(_, piece, _)| piece.packed).map(|(at, piece, _)| (*at, piece.stored, piece.bytes)).collect::<Vec<_>>();
    assert_eq!(own, [packed(2), packed(0)].concat());
    assert_eq!(job(&game, What::Prepare, Some(Choice::Everything), ALL).does(), Ok(None));
    assert_eq!((game.right(), there(&game)), (10, 14));
    let from = Reader::open(&game.at.0.join("ahead")).unwrap();
    for (at, piece, says) in made.things[0].iter().chain(&made.things[2]).filter(|(_, piece, _)| piece.packed) {
        let mut out = vec![0; piece.bytes as usize];
        let got = from.get(store::id(file, *at, piece.stored, piece.bytes, Packing::Stream).unwrap(), &mut out);
        assert!(got == Some(out.len()) && out == *says);
    }
    drop(from);
    let state = job(&game, What::State, Some(Choice::Everything), ALL).state().unwrap();
    assert!(state.contains(r#""state":"ready""#) && state.contains(r#""lists":1"#), "{state}");
    // The archive's own list beside it: each thing once.
    written_down(&game.at.0.join("ahead"), &game.at.0.join("game"), NAME, &made);
    let (all, pieces, lists) = open(&game);
    assert_eq!((lists, pieces.iter().filter(|piece| is_of_the_world(&all, piece)).count()), ([2, 0], 6));
}

/// What the starter hands over.
#[test]
fn the_world_stands_behind_the_choice() {
    let of = |choice: &str| {
        let given: Vec<OsString> = ["prepare", "game", "ahead", choice, "game.exe", "-"].map(OsString::from).to_vec();
        Job::of(&given).map(|job| (job.choice, job.world))
    };
    assert_eq!(of("21474836480"), Some((Some(Choice::Room(20 << 30)), None)));
    assert_eq!(of("21474836480+53687091200"), Some((Some(Choice::Room(20 << 30)), Some(50 << 30))));
    assert_eq!(of("everything+53687091200"), Some((Some(Choice::Everything), Some(50 << 30))));
    assert_eq!(of("-"), Some((None, None)));
    assert!(["+1", "everything+", "everything+x", "1+-1"].iter().all(|choice| of(choice).is_none()));
}

/// A list entry spelled with uppercase, forward slashes, or a leading slash still opens the game's archive and never escapes the game folder.
#[test]
fn archive_list_with_upper_case_or_other_slashes_still_matches() {
    let (game, _) = game("ahead-world-case");
    let (mut lists, _) = archives::lists(&game.at.0.join("ahead"));
    assert_eq!(lists.len(), 1);
    lists[0].name = "/Levels/./A.RPF".into();
    let (mut open, mut pieces) = (Vec::new(), Vec::new());
    let counts = with_archives(&game.at.0.join("game"), lists, &HashMap::new(), &mut open, &mut pieces);
    assert_eq!((counts, open.len(), open[0].name.as_str(), pieces.len()), ([1, 0], 1, r"archive levels\a.rpf", 6));
}

#[path = "textures_ahead_all_tests.rs"]
mod all_more;

/// Packed, the world lies beside the textures in the same store: found there by what the engine asks with, to the byte. It goes when nobody wants it any more, and the textures stay.
#[test]
fn the_world_is_packed_with_the_textures() {
    // (Its folder stands in the line of the state: so not the word that is looked for there.)
    let (game, made) = game("ahead-packed-archives");
    let own = Form::Packed.folder(&game.at.0.join("ahead"));
    let packed = |what, world| Job { form: Form::Packed, ..job(&game, what, Some(Choice::Everything), world) };
    let there = || store::state_of(&own, Form::Packed).pieces;
    let state = |world| packed(What::State, world).state().unwrap();
    assert_eq!((packed(What::Prepare, None).does(), there()), (Ok(None), 10));
    let before = state(ALL);
    assert!(before.contains(r#""state":"part""#) && before.contains(r#""lists":1"#) && !before.contains(r#""world_needs":0"#), "{before}");

    assert_eq!((packed(What::Prepare, ALL).does(), there(), game.right_of(Form::Packed)), (Ok(None), 16, 10));
    let file = open(&game).0[2].file;
    let from = Reader::open_as(&own, Form::Packed).unwrap();
    for (at, piece, says) in made.things.iter().flatten().filter(|(_, piece, _)| piece.packed) {
        let mut out = vec![0; piece.bytes as usize];
        let got = from.get(store::id(file, *at, piece.stored, piece.bytes, Packing::Stream).unwrap(), &mut out);
        assert!(got == Some(out.len()) && out == *says);
    }
    drop(from);
    let after = state(ALL);
    assert!(after.contains(r#""state":"ready""#) && after.contains(r#""world_needs":0"#), "{after}");
    assert_eq!(packed(What::Check, None).does(), Ok(None));
    assert_eq!((packed(What::Prepare, None).does(), there(), game.right_of(Form::Packed)), (Ok(None), 10, 10));
}
