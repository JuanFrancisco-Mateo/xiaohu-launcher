use super::super::files::tests::{Folder, bytes, open_over, packed, threads};
use super::super::reads;
use super::*;

/// The pool of the tests, as a mod's file may spell it.
const POOL: &str = "data/ttdb/props\\Props_0_1.ttpf";

/// A texture's key, its size and format (one byte stands for all eight), and its picture.
type One = (u64, u8, Vec<u8>);

/// A record: what is behind the size and format follows from them, as in the game.
fn record(kind: u8, page: u64) -> [u8; RECORD] {
    moved([kind; RECORD], page)
}

/// A pool of the game's with these.
fn pool(textures: &[One]) -> Vec<u8> {
    let list = (16 + textures.len() * 24).next_multiple_of(PAGE as usize);
    let (mut records, mut keys, mut page) = (Vec::new(), Vec::new(), list as u64 / PAGE);
    for (key, kind, picture) in textures {
        records.extend(record(*kind, page));
        keys.extend(key.to_le_bytes());
        page += picture.len() as u64 / PAGE;
    }
    let mut first = [b"ETPF".as_slice(), &634u32.to_le_bytes(), &(textures.len() as u32).to_le_bytes(), &[0; 4], &records, &keys].concat();
    first.resize(list, 0);
    let blocks: Vec<(u64, Vec<u8>)> = std::iter::once((0, first)).chain(textures.iter().map(|(_, _, picture)| (8, picture.clone()))).collect();
    packed(&blocks)
}

/// A mod's file.
fn dgtex(pool: &str, key: u64, kind: u8, pieces: &[u32], picture: &[u8]) -> Vec<u8> {
    let mut file = vec![0; HEAD];
    let mut put = |at: usize, bytes: &[u8]| file[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, b"DGTX");
    for (at, number) in [(4, 2), (8, 1), (12, 4096), (40, picture.len() as u32), (44, pieces.len() as u32)] {
        put(at, &number.to_le_bytes());
    }
    put(16, &key.to_le_bytes());
    put(24, &record(kind, 0));
    for (i, piece) in pieces.iter().enumerate() {
        put(48 + 4 * i, &piece.to_le_bytes());
    }
    put(176, &(pool.len() as u16).to_le_bytes());
    put(178, pool.as_bytes());
    file.extend(picture);
    file
}

fn put(folder: &Folder, name: &str, bytes: &[u8]) -> PathBuf {
    let path = folder.0.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    path
}

/// Four textures of the game's: two of one kind, and one each of two others.
fn four() -> [One; 4] {
    [(10, 1, bytes(8192, 1)), (20, 2, bytes(4096, 2)), (30, 1, bytes(8192, 3)), (40, 3, bytes(12_288, 4))]
}

fn plan_of(folder: &Folder, every: bool) -> Plan {
    Plan::of(&files_in(&[folder.0.join("mods")]), 0, &folder.0.join("game"), every)
}

/// The game reads a pool as it always does, its list and then what the records name, and finds the pictures of mods.
#[test]
fn the_game_finds_the_pictures_of_mods() {
    threads();
    let folder = Folder::new("mod-textures");
    let stock = pool(&four());
    let path = put(&folder, r"game\data\ttdb\props\props_0_1.ttpf", &stock);
    let (one, two) = (bytes(8192, 11), bytes(12_288, 12));
    put(&folder, r"mods\textures\Ground\one.dgtex", &dgtex(POOL, 30, 1, &[4096, 4096], &one));
    // (Larger than the game's own, and as large as another one in the pool.)
    put(&folder, r"mods\Car\deeper\Two.DGTEX", &dgtex(POOL, 20, 3, &[8192, 4096], &two));
    let plan = plan_of(&folder, false);
    assert!(plan.left.is_empty() && plan.doubles == 0, "{:?}", plan.left);
    let (name, laid) = plan.pools.into_iter().next().unwrap();
    assert_eq!((name.as_str(), laid.records.len(), laid.all), (r"data\ttdb\props\props_0_1.ttpf", 2, 4096 + 32_768 + 20_480));
    let laid: &'static Laid = Box::leak(Box::new(laid));
    let file = open_over(&path, laid);
    let get = |at: u64, n: usize| {
        let mut out = vec![0xCC; n];
        assert!(reads::now(file.reads(at, out.as_mut_ptr() as usize, n as u64).unwrap()), "{at:#x} {n}");
        out
    };
    let head = get(0, 16);
    assert_eq!((&head[..4], head[8]), (b"ETPF".as_slice(), 4));
    let keys: Vec<u8> = get(16 + 4 * 16, 4 * 8).chunks_exact(8).map(|key| key[0]).collect();
    assert_eq!(keys, [10, 20, 30, 40]);
    let records = get(16, 4 * 16);
    let [first, .., last] = four();
    for (i, (kind, picture)) in [(1, &first.2), (3, &two), (1, &one), (3, &last.2)].into_iter().enumerate() {
        let its: [u8; RECORD] = std::array::from_fn(|k| records[16 * i + k]);
        assert_eq!(its, record(kind, page(&its)), "{i}: all but its place is as in others of its kind");
        assert!(get(page(&its) * PAGE, picture.len()) == *picture, "{i}");
    }
    // A level of one, across the blocks it is cut into; and nothing behind the last.
    let its: [u8; RECORD] = std::array::from_fn(|k| records[32 + k]);
    assert!(get(page(&its) * PAGE + 100, 5000) == one[100..5100]);
    assert!(file.reads(laid.all - 4096, 0, 8192).is_none());

    // Any bytes of it, however they are read.
    let mut whole = stock.clone();
    for (place, record) in &laid.records {
        whole[*place as usize..][..RECORD].copy_from_slice(record);
    }
    for picture in &laid.pictures {
        assert_eq!(picture.at, whole.len() as u64);
        whole.extend(&std::fs::read(&picture.path).unwrap()[HEAD..]);
    }
    assert_ne!(whole[..stock.len()], stock[..]);
    let (own, n) = (file.file(), whole.len());
    let list = laid.records[0].0 as usize;
    for (at, bytes) in [(0, n), (list - 5, 40), (list + 3, 1), (list + 9, 2), (list + 15, 18), (stock.len() - 5, 10), (stock.len(), 1), (stock.len() + 12_280, 20), (n - 1, 1), (n, 0)] {
        let mut out = vec![0; bytes];
        own.read(at as u64, &mut out).unwrap();
        assert!(out == whole[at..at + bytes], "{at} {bytes}");
    }
    assert_eq!(own.read(n as u64 - 1, &mut [0; 2]).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
}

#[test]
fn what_does_not_fit_is_left_out_and_the_rest_counts() {
    let folder = Folder::new("mod-textures-left");
    put(&folder, r"game\data\ttdb\props\props_0_1.ttpf", &pool(&four()));
    put(&folder, r"game\data\ttdb\props\broken.ttpf", &pool(&four())[..4000]);
    let picture = bytes(8192, 5);
    let good = dgtex(POOL, 10, 1, &[8192], &picture);
    let with = |at: usize, byte: u8| {
        let mut file = good.clone();
        file[at] = byte;
        file
    };
    let of = |pool: &str| dgtex(pool, 10, 1, &[8192], &picture);
    let wrong = [
        ("text", b"no texture at all".to_vec(), "too few"),
        ("empty", Vec::new(), "too few"),
        ("cut", good[..good.len() - 1].to_vec(), "no whole"),
        ("longer", [&good[..], &[0; 4]].concat(), "and says"),
        ("another version", with(4, 3), "no whole"),
        ("a piece too many", with(44, 2), "no whole"),
        ("adds", with(8, 2), "it adds"),
        ("no such key", dgtex(POOL, 11, 1, &[8192], &picture), "has no texture 000000000000000B"),
        ("no such kind", dgtex(POOL, 20, 9, &[8192], &picture), "size and format"),
        ("too short", dgtex(POOL, 30, 1, &[4096], &picture[..4096]), "has 8192"),
        ("no such pool", of(r"data\ttdb\props\none.ttpf"), "none.ttpf"),
        ("a broken pool", of(r"data\ttdb\props\broken.ttpf"), "broken.ttpf"),
        ("no pool", of(r"data\levels.rpf"), "names no pool"),
        ("out of the folder", of(r"..\game\data\ttdb\props\props_0_1.ttpf"), "names no pool"),
    ];
    put(&folder, r"mods\good.dgtex", &good);
    for (name, file, _) in &wrong {
        put(&folder, &format!(r"mods\{name}.dgtex"), file);
    }
    let plan = plan_of(&folder, false);
    for (name, _, why) in &wrong {
        let left = plan.left.iter().find(|(file, _)| *file == format!("{name}.dgtex"));
        assert!(left.is_some_and(|(_, said)| said.contains(why)), "{name}: {left:?}");
    }
    assert_eq!(plan.left.len(), wrong.len());
    assert_eq!(plan.pools.values().map(|laid| laid.records.len()).collect::<Vec<_>>(), [1], "the good one counts all the same");
}

/// The folder of plain mods and that of VISE are looked through with all below them, each file once; what is switched off or removed stays out of it.
#[test]
fn every_file_counts_once_and_the_later_one_wins() {
    let folder = Folder::new("mod-textures-twice");
    put(&folder, r"game\data\ttdb\props\props_0_1.ttpf", &pool(&four()));
    let [a, b, c] = [21, 22, 23].map(|seed| bytes(8192, seed));
    let of = |key, picture: &[u8]| dgtex(POOL, key, 1, &[8192], picture);
    put(&folder, r"VISE\mods\textures\a\x.dgtex", &of(10, &a));
    let last = put(&folder, r"mods\textures\b\y.dgtex", &of(10, &b));
    put(&folder, r"mods\textures\UPPER.DGTEX", &of(30, &c));
    for aside in [r"mods\.packs\c.off\z.dgtex", r"mods\Car.off\z.dgtex", r"mods\removed-2026-12-30\z.dgtex", r"mods\textures\q.dgtex.off", r"mods\textures\q.dds"] {
        put(&folder, aside, &of(30, &a));
    }
    let folders = [r"VISE\mods\textures", "mods", r"mods\textures", "nowhere"].map(|name| folder.0.join(name));
    let files = files_in(&folders);
    assert_eq!(files.len(), 3, "{files:?}");
    let plan = Plan::of(&files, 0, &folder.0.join("game"), false);
    let laid = &plan.pools[r"data\ttdb\props\props_0_1.ttpf"];
    assert_eq!((plan.left.len(), plan.doubles, laid.records.len(), laid.pictures.len()), (0, 1, 2, 2));
    assert_eq!(laid.pictures[0].path, last);
    // Nobody looks where nothing is, and nothing is said of it.
    assert_eq!((begin(&[], &[], false, &folder.0), begin(&folders[3..], &folders[3..], false, &folder.0), is_used(&last)), (0, 0, false));
}

/// Whose picture stands for each texture that is replaced, by the names of the files, in the order in which they lie behind the pool.
fn whose(plan: &Plan) -> Vec<(u64, String)> {
    let pictures = plan.pools.values().flat_map(|laid| &laid.pictures);
    pictures.map(|picture| (u64::from(std::fs::read(&picture.path).unwrap()[16]), picture.name.clone())).collect()
}

fn named(all: &[(u64, &str)]) -> Vec<(u64, String)> {
    all.iter().map(|&(key, name)| (key, format!("{name}.dgtex"))).collect()
}

/// Packages of VISE count with single files, which win over them, the later package over the one before it; and they are left to VISE's plugin as long as nothing
/// keeps that one out, for it adds textures, too.
#[test]
fn packages_come_behind_single_files_and_only_where_nobody_else_brings_them() {
    let folder = Folder::new("mod-textures-packages");
    put(&folder, r"game\data\ttdb\props\props_0_1.ttpf", &pool(&four()));
    let of = |key, seed| dgtex(POOL, key, 1, &[8192], &bytes(8192, seed));
    let adds = |key| {
        let mut file = of(key, 1);
        file[8] = 2;
        file
    };
    put(&folder, r"VISE\packages\z\textures\z10.dgtex", &of(10, 51));
    put(&folder, r"VISE\packages\z\textures\deeper\z30.dgtex", &of(30, 52));
    put(&folder, r"VISE\packages\a\textures\a30.dgtex", &of(30, 53));
    put(&folder, r"VISE\packages\a\textures\new.dgtex", &adds(11));
    // (What a package has elsewhere is not given to us at all: `vise::packages`. The order is that one's, too, and not that of the names.)
    let packages = ["z", "a"].map(|id| folder.0.join(r"VISE\packages").join(id).join("textures"));
    let folders = [r"VISE\mods\textures", "mods"].map(|name| folder.0.join(name));
    let game = folder.0.join("game");
    let made = |packages: &[PathBuf], theirs| Plan::made(&folders, packages, theirs, &game, false);

    // Packages alone: VISE's plugin has them, with what they add; without it they come all the same.
    assert!(made(&packages, true).is_none());
    let plan = made(&packages, false).unwrap();
    assert_eq!((whose(&plan), plan.left.len(), plan.doubles, plan.files, plan.packed), (named(&[(10, "z10"), (30, "a30")]), 1, 1, 4, 4));
    assert_eq!(plan.left[0], ("new.dgtex".to_owned(), ADDS.to_owned()));

    // A single file that replaces nothing keeps nobody out: all is as without packages.
    put(&folder, r"mods\textures\none.dgtex", &of(99, 54));
    put(&folder, r"VISE\mods\textures\adds.dgtex", &adds(12));
    let plan = made(&packages, true).unwrap();
    assert_eq!((plan.pools.len(), plan.left.len(), plan.files, plan.packed), (0, 2, 2, 0));

    // One that replaces something does, and from there on the packages come with it. It wins over them, wherever it lies.
    for single in [r"VISE\mods\textures\own.dgtex", r"mods\own.dgtex"] {
        let single = put(&folder, single, &of(10, 55));
        for theirs in [true, false] {
            let plan = made(&packages, theirs).unwrap();
            assert_eq!((whose(&plan), plan.left.len(), plan.doubles, plan.files, plan.packed), (named(&[(10, "own"), (30, "a30")]), 3, 2, 7, 4), "{theirs}");
        }
        let plan = made(&[], true).unwrap();
        assert_eq!((whose(&plan), plan.files, plan.packed), (named(&[(10, "own")]), 3, 0), "with the packages switched off");
        std::fs::remove_file(single).unwrap();
    }
}

/// A size and format that only another pool of the game has counts where all of its record is known, and its bytes have to be right as ever.
#[test]
fn a_size_and_format_of_another_pool_counts_if_its_record_is_known() {
    let folder = Folder::new("mod-textures-elsewhere");
    let [here, there] = ["here.ttpf", "there.ttpf"].map(|name| put(&folder, name, &pool(&four())));
    let open = |path: &Path| Pool::of(&File::open(&wide(path), "").unwrap()).unwrap();
    // (The kind of texture 20 there, one page long: with nought behind it as the game's plain ones have it.)
    let plain: Kind = [7, 7, 7, 7, 7, 7, 7, 0];
    let mut other = open(&there);
    let its_page = page(&other.records[1]);
    let mut record = [0; RECORD];
    record[..8].copy_from_slice(&plain);
    other.records[1] = moved(record, its_page);
    assert!(is_plain(&plain) && !is_plain(&[7; 8]));
    let wanted = HashSet::from([plain, [9; 8]]);
    let elsewhere = kinds_elsewhere(&wanted, [&open(&here), &other].into_iter());
    assert_eq!(elsewhere, HashMap::from([(plain, 4096)]));

    let texture = |name: &str, bytes_of_it: usize| {
        let mut file = dgtex(POOL, 30, 7, &[bytes_of_it as u32], &bytes(bytes_of_it, 71));
        file[31] = 0;
        let path = put(&folder, name, &file);
        BTreeMap::from([(30, Texture::open(&path, name).unwrap())])
    };
    let (laid, left) = open(&here).under(texture("a", 4096), false);
    assert!(laid.is_none() && left[0].1.contains("size and format"), "nobody has looked elsewhere: {left:?}");
    let with = || Pool { elsewhere: elsewhere.clone(), ..open(&here) };
    let (laid, left) = with().under(texture("b", 4096), false);
    let laid = laid.unwrap();
    assert!(left.is_empty());
    let [(_, its)] = laid.records[..] else { panic!("one record") };
    assert_eq!((&its[..8], page(&its), &its[12..]), (&plain[..], open(&here).all / PAGE, &[0; 4][..]));
    let (laid, left) = with().under(texture("c", 8192), false);
    assert!(laid.is_none() && left[0].1.contains("has 4096"), "{left:?}");
}

/// Where there is no room for all, what stays out is of a package: in the pool, and among the files.
#[test]
fn packages_take_no_room_from_single_files() {
    let folder = Folder::new("mod-textures-room");
    let path = put(&folder, "a.ttpf", &pool(&four()));
    let texture = |key, name: &str, packed| {
        let path = put(&folder, name, &dgtex(POOL, key, 1, &[8192], &bytes(8192, 61)));
        (key, Texture { packed, ..Texture::open(&path, name).unwrap() })
    };
    let mut pool = Pool::of(&File::open(&wide(&path), "").unwrap()).unwrap();
    // (As if the pool were so large that one more goes in.)
    pool.all = PAGES * PAGE - 8192;
    let (laid, left) = pool.under(BTreeMap::from([texture(10, "package", true), texture(30, "single", false)]), false);
    assert_eq!(laid.unwrap().pictures.iter().map(|picture| &*picture.name).collect::<Vec<_>>(), ["single"]);
    assert_eq!(left, [("package".to_owned(), "its pool cannot be any larger".to_owned())]);

    let packages = [folder.0.join("p")];
    let files = ["1", "2"].map(|name| put(&folder, &format!(r"p\{name}.dgtex"), b""));
    let many = |n: usize| (0..n).map(|i| PathBuf::from(format!("{i}.dgtex"))).collect::<Vec<_>>();
    for (single, room) in [(0, 2), (FILES - 1, 1), (FILES, 0)] {
        let (all, packed) = with_packages(&packages, &many(single));
        assert_eq!((all.len(), packed), (single + room, room));
        assert!(all[..room] == files[files.len() - room..] && all[room..] == many(single), "of two packages the later one stays");
    }
    // One that is found as a single file, too, is one.
    assert_eq!(with_packages(&packages, &files[1..]), (files.to_vec(), 1));
}

/// A mod's file may be put elsewhere while the game runs, and another one come in its place: the picture stays what it was at the start, for as many as read it
/// at once. And one that somebody is still writing is not taken.
#[test]
fn a_picture_stays_what_it_was() {
    let folder = Folder::new("mod-textures-stays");
    let picture = bytes(8192, 41);
    let path = put(&folder, r"mods\a.dgtex", &dgtex(POOL, 10, 1, &[8192], &picture));
    let writes = || std::fs::OpenOptions::new().write(true).open(&path);
    let writer = writes().unwrap();
    assert!(Texture::open(&path, "a.dgtex").is_err());
    drop(writer);
    let texture = Texture::open(&path, "a.dgtex").unwrap();
    assert!(writes().is_err());
    std::fs::rename(&path, folder.0.join("elsewhere")).unwrap();
    put(&folder, r"mods\a.dgtex", &dgtex(POOL, 10, 1, &[8192], &bytes(8192, 42)));
    let begin = std::sync::Barrier::new(4);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                begin.wait();
                for _ in 0..50 {
                    let mut out = vec![0; 8192];
                    texture.file.read(HEAD as u64, &mut out).unwrap();
                    assert!(out == picture);
                }
            });
        }
    });
}

/// A test's word: a picture stands for all of its kind that have none of their own.
#[test]
fn a_picture_can_stand_for_all_of_its_kind() {
    let folder = Folder::new("mod-textures-every");
    put(&folder, r"game\data\ttdb\props\props_0_1.ttpf", &pool(&four()));
    put(&folder, r"mods\a.dgtex", &dgtex(POOL, 30, 1, &[8192], &bytes(8192, 31)));
    let of = |every| {
        let plan = plan_of(&folder, every);
        let laid = plan.pools.into_values().next().unwrap();
        let list = laid.records[0].0;
        (list, laid.records.iter().map(|(place, record)| (place - list, page(record))).collect::<Vec<_>>(), laid.pictures.len())
    };
    let (own, all) = (of(false), of(true));
    let behind = (4096 + 32_768) / PAGE;
    assert_eq!((own.1, own.2), (vec![(0, behind)], 1));
    assert_eq!((all.0 + 32, all.1, all.2), (own.0, vec![(0, behind), (32, behind)], 1), "the first and the third are of one kind");
}

#[test]
fn a_pool_is_known_by_its_place_in_the_games_folder() {
    let there = Some(r"data\ttdb\props\a_1_3.ttpf");
    assert_eq!(pool_of("data/TTDB/props\\A_1_3.ttpf").as_deref(), there);
    for other in ["", ".rpf", r"data\a.rpf", r"\data\a.ttpf", r"data\\a.ttpf", r"..\a.ttpf", r"data\..\a.ttpf", r"data\.\a.ttpf", r"C:\a.ttpf", "data/a.ttpf/", "data/é.ttpf", r"data \a.ttpf"] {
        assert_eq!(pool_of(other), None, "{other}");
    }
    for name in [r"g:\data\ttdb\props\a_1_3.ttpf", r"\??\g:\data\ttdb\props\a_1_3.ttpf", r"\\?\g:\\data\ttdb\props\a_1_3.ttpf", r"g:\.\data\ttdb\ui\..\props\\a_1_3.ttpf"] {
        assert_eq!(opened_as(name).as_deref(), there, "{name}");
    }
    assert_eq!([r"t:\data\ttdb\a.ttpf", r"g:\levels.rpf", r"data\ttdb\a.ttpf"].map(opened_as), [None, None, None]);
    assert!(is_off(" Off ") && is_off("0") && !is_off("") && !is_off("1") && !is_off("every"));
}

/// Each of the game's pools is as it has to be, and its textures of one size and format all have the same number of bytes.
#[test]
#[ignore = "needs the game's folder (XIAOHU_NATIVE_TEST_GAME)"]
fn the_games_own_pools_are_as_they_are_known() {
    let (mut folders, mut pools, mut textures) = (vec![PathBuf::from(std::env::var("XIAOHU_NATIVE_TEST_GAME").unwrap()).join(r"data\ttdb")], 0, 0);
    let mut kinds: HashMap<[u8; 8], ([u8; RECORD], u64)> = HashMap::new();
    while let Some(folder) = folders.pop() {
        for item in std::fs::read_dir(folder).unwrap().map(|item| item.unwrap()) {
            let path = item.path();
            if item.file_type().unwrap().is_dir() {
                folders.push(path);
                continue;
            }
            let pool = Pool::of(&File::open(&wide(&path), "").unwrap()).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
            let pages = pool.pages();
            for record in &pool.records {
                let from = page(record);
                let bytes = pages[pages.partition_point(|&page| page <= from)] - from;
                let kind = std::array::from_fn(|i| record[i]);
                assert_eq!(*kinds.entry(kind).or_insert((moved(*record, 0), bytes)), (moved(*record, 0), bytes), "{}", path.display());
            }
            (pools, textures) = (pools + 1, textures + pool.records.len());
        }
    }
    println!("{pools} pools, {textures} textures of {} kinds", kinds.len());
    assert!(pools > 40 && textures > 300_000);
}

/// Makes a pool `pool.ttpf` with `textures` and lays `replaced` (key, kind, piece sizes, picture) over it as a mod.
pub(in crate::system) fn over_pool(folder: &Folder, textures: &[(u64, u8, Vec<u8>)], replaced: &[(u64, u8, &[u32], &[u8])]) -> (PathBuf, &'static Laid) {
    const NAME: &str = r"data\ttdb\props\pool.ttpf";
    let path = put(folder, &format!(r"game\{NAME}"), &pool(textures));
    for (i, &(key, kind, pieces, picture)) in replaced.iter().enumerate() {
        put(folder, &format!(r"mods\mod_{i}.dgtex"), &dgtex(NAME, key, kind, pieces, picture));
    }
    let plan = plan_of(folder, false);
    assert!(plan.left.is_empty(), "{:?}", plan.left);
    let laid = plan.pools.into_values().next().unwrap();
    (path, Box::leak(Box::new(laid)))
}

/// A pack of hundreds that does not fit says why in one line, and not only for the first few.
#[test]
fn the_reasons_are_counted_by_their_kind() {
    let left: Vec<Left> = [
        r"data\ttdb\a.ttpf has no texture 00000000000000AB",
        "it adds a texture",
        r"data\ttdb\b.ttpf has no texture 1234567890ABCDEF",
        "its picture has 8192 bytes, and one of this size and format has 4096",
        r"data\ttdb\a.ttpf has no texture 00000000000000AC",
        "it adds a texture",
    ]
    .map(|why| ("x.dgtex".to_owned(), why.to_owned()))
    .into();
    assert_eq!(reasons(&left), "3 x ... has no texture ...; 2 x it adds a texture; 1 x its picture has ... bytes, and one of this size and format has ...");
    assert_eq!(reasons(&[]), "");
}
