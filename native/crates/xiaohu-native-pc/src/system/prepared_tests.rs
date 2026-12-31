use super::super::files::tests::{Folder, bytes, stream};
use super::*;

#[path = "prepared_more_tests.rs"]
mod more;

fn id_of(i: u32) -> Id {
    let sum = blake3::hash(&i.to_le_bytes());
    let sum = sum.as_bytes();
    Id(u64::from_le_bytes(std::array::from_fn(|n| sum[n])), i)
}

/// How long piece `i` is, and what it says.
fn piece(i: u32) -> Vec<u8> {
    bytes(1000 + i as usize * 37, i)
}

fn there(from: &Reader, i: u32) -> bool {
    let mut out = vec![9; piece(i).len() + 3];
    let n = from.get(id_of(i), &mut out);
    n.is_some_and(|n| out[..n] == piece(i) && out[n..] == [9; 3])
}

/// Parts of so few bytes that a few pieces fill one.
const SMALL: u64 = 16 << 10;

fn writer(folder: &Folder) -> Writer {
    Writer::open_with(&folder.0, SMALL, true).unwrap()
}

fn lay(to: &mut Writer, pieces: std::ops::Range<u32>) {
    pieces.for_each(|i| assert!(to.lay(id_of(i), &piece(i)).unwrap(), "{i}"));
}

/// The line says of the pieces that were not there how large they were and whose; and names the first of those that should have been.
#[test]
fn what_was_missing_is_said() {
    let folder = Folder::new("prepared-missing");
    let file = folder.file("a.ttpf", &bytes(100, 1)).file();
    let mut there = [0; 8];
    let to = there.as_mut_ptr() as usize;
    let read = |at: u64, bytes: u32| Read { from: Source::File(file, at), stored: 90, packing: Packing::Stream, to, bytes, kept: None };
    let ours = Prepared::new(folder.0.join("kept"), 0);
    assert!(ours.look(&read(0, 100)).is_none());
    {
        let mut to = Writer::open(&folder.0.join("kept")).unwrap();
        assert!(to.lay(id(file, 256, 90, 20_000, Packing::Stream).unwrap(), &bytes(20_000, 2)).unwrap());
        to.seal().unwrap();
    }
    let _hand = ours.begin();
    assert!(ours.look(&read(256, 20_000)).is_some());
    for (at, bytes) in [(512, 4095), (512, 4096), (512, 16_383), (512, 16_384), (512, 65_536), (256, 20_001)] {
        assert!(ours.look(&read(at, bytes)).is_none(), "{at} {bytes}");
    }
    let line = ours.line();
    assert!(line.contains("; missing: 1 under 4 KiB and 2 under 16 (0.0 MiB), 2 under 64 and 1 larger (0.1 MiB; 0 of these in pools of packs); 0 there but unpacked to compare, 0 there but wrong, 1 before the index was read"), "{line}");
    assert!(line.contains("the first from 16 KiB on: g:\\a.ttpf at 0x200, 90 bytes, 16384 unpacked, Stream | ") && line.matches(" | ").count() == 2, "{line}");
    // One that was wrong before is counted as such.
    ours.was_wrong(&ours.look(&read(256, 20_000)).unwrap(), true);
    assert!(ours.look(&read(256, 20_000)).is_none() && ours.line().contains("1 there but wrong"));
}

#[test]
fn a_name_is_the_same_however_it_is_written() {
    for name in [r"g:\data\ttdb\maps\a.ttpf", "g:/data/ttdb/maps/a.ttpf", r"xg:\Data\.\ttdb\\maps\x\..\A.ttpf", r"\??\g:\data\ttdb\maps\a.ttpf", r"data\ttdb\maps\a.ttpf"] {
        assert_eq!(plain(name), r"data\ttdb\maps\a.ttpf", "{name}");
    }
    let sum = sum_of(r"g:\a.ttpf", 5, 7);
    assert!(sum == sum_of("g:/A.ttpf", 5, 7) && ![sum_of("g:/b.ttpf", 5, 7), sum_of("g:/a.ttpf", 6, 7), sum_of("g:/a.ttpf", 5, 8)].contains(&sum));
}

/// Whatever is another in a read makes another Id, and what is not packed has none.
#[test]
fn an_id_says_all_of_a_read() {
    let folder = Folder::new("prepared-id");
    let [a, b] = ["a.ttpf", "b.ttpf"].map(|name| folder.file(name, &bytes(500, 1)).file());
    let ids: Vec<Id> = [
        id(a, 256, 100, 200, Packing::Stream),
        id(b, 256, 100, 200, Packing::Stream),
        id(a, 512, 100, 200, Packing::Stream),
        id(a, 256, 101, 200, Packing::Stream),
        id(a, 256, 100, 201, Packing::Stream),
        id(a, 256, 100, 200, Packing::Blocks(0)),
        id(a, 256, 100, 200, Packing::Blocks(1)),
        id(a, 256, 100, 200, Packing::Blocks(7)),
    ]
    .map(Option::unwrap)
    .to_vec();
    assert_eq!(ids.iter().collect::<HashSet<_>>().len(), ids.len());
    assert_eq!(id(a, 256, 100, 200, Packing::Stream), Some(ids[0]));
    assert_eq!(id(a, 256, 100, 100, Packing::None), None);
}

/// What is sealed is there the next time, over several parts, and one goes on where the last one ended.
#[test]
fn what_is_sealed_is_there_the_next_time() {
    let folder = Folder::new("prepared");
    {
        let mut to = writer(&folder);
        lay(&mut to, 0..20);
        assert!(to.has(id_of(3)) && !to.has(id_of(20)) && !to.lay(id_of(3), &piece(3)).unwrap());
        assert!(!to.lay(id_of(99), &[]).unwrap() && !to.lay(id_of(99), &vec![1; SMALL as usize]).unwrap(), "nothing, and too much for a part");
        to.seal().unwrap();
        // (Beside the one who writes.)
        assert!((0..20).all(|i| there(&Reader::open(&folder.0).unwrap(), i)));
        assert_eq!(state(&folder.0), There { pieces: 20, bytes: to.bytes(), old: false });
        assert!(numbers(&folder.0).unwrap().len() > 1);
        // Not sealed: it does not count.
        lay(&mut to, 20..21);
        assert_eq!(to.pieces(), 21);
    }
    let mut to = writer(&folder);
    assert!(to.pieces() == 20 && !to.has(id_of(20)));
    lay(&mut to, 20..40);
    to.seal().unwrap();
    let from = Reader::open(&folder.0).unwrap();
    assert!((0..40).all(|i| there(&from, i)) && !there(&from, 40));
    assert_eq!(from.get(id_of(5), &mut [0; 10]), None, "there is no room for it");
    let taken: u64 = (0..40).map(|i| takes(piece(i).len() as u32)).sum();
    let parts = numbers(&folder.0).unwrap();
    assert_eq!(to.bytes(), taken + parts.len() as u64 * UNIT);
    for part in parts {
        let there = std::fs::metadata(name_of(&folder.0, part, "bin")).unwrap().len();
        assert!(there <= SMALL && there.is_multiple_of(UNIT));
    }
}

/// However the last run ended: a part is as its index says, or it is none.
#[test]
fn what_is_torn_is_not_there() {
    let folder = Folder::new("prepared-torn");
    let all = || {
        let mut to = writer(&folder);
        (0..30).filter(|&i| !to.has(id_of(i))).collect::<Vec<_>>().into_iter().for_each(|i| lay(&mut to, i..i + 1));
        to.seal().unwrap();
        numbers(&folder.0).unwrap()
    };
    let how_many = || (0..30).filter(|&i| there(&Reader::open(&folder.0).unwrap(), i)).count();
    let parts = all();
    assert!(parts.len() >= 3 && how_many() == 30);
    // Data behind the last piece, and an index that was not put in its place.
    {
        use std::io::Write;
        let last = name_of(&folder.0, *parts.last().unwrap(), "bin");
        OpenOptions::new().append(true).open(&last).unwrap().write_all(&[7; 999]).unwrap();
        std::fs::write(name_of(&folder.0, 0, "new"), b"half").unwrap();
        let was = state(&folder.0).bytes;
        assert!(how_many() == 30 && writer(&folder).bytes() == was && std::fs::metadata(&last).unwrap().len().is_multiple_of(UNIT));
    }
    // An index with one other byte, wherever that is; one that ends too soon; data that ends too soon; none of either.
    let index = std::fs::read(name_of(&folder.0, 1, "idx")).unwrap();
    for at in [0, 20, 48, 52, 56, HEAD, index.len() - 1] {
        let mut bad = index.clone();
        bad[at] ^= 1;
        std::fs::write(name_of(&folder.0, 1, "idx"), bad).unwrap();
        assert!((10..30).contains(&how_many()), "{at}");
    }
    std::fs::write(name_of(&folder.0, 1, "idx"), &index[..index.len() - 5]).unwrap();
    assert!((10..30).contains(&how_many()));
    std::fs::write(name_of(&folder.0, 1, "idx"), &index).unwrap();
    assert_eq!(how_many(), 30);
    let data = OpenOptions::new().write(true).open(name_of(&folder.0, 1, "bin")).unwrap();
    data.set_len(data.metadata().unwrap().len() - 1).unwrap();
    drop(data);
    assert!((10..30).contains(&how_many()));
    // The next one who writes takes away what is left of it, and lays all of it in once more.
    all();
    assert_eq!(how_many(), 30);
}

/// A piece that is not what was laid in is not given out, and its neighbours are.
#[test]
fn wrong_bytes_are_not_given_out() {
    let folder = Folder::new("prepared-wrong");
    let mut to = writer(&folder);
    lay(&mut to, 0..3);
    to.seal().unwrap();
    drop(to);
    let from = Reader::open(&folder.0).unwrap();
    let entry = *from.index.find(id_of(1)).unwrap();
    let data = OpenOptions::new().write(true).open(name_of(&folder.0, 0, "bin")).unwrap();
    write_at(&data, &[!piece(1)[500]], entry.at() + 500).unwrap();
    assert!(there(&from, 0) && !there(&from, 1) && there(&from, 2));
}

/// Another way to unpack: nothing of the old one is used, it is told of, and who writes begins anew.
#[test]
fn another_number_makes_all_of_it_void() {
    let folder = Folder::new("prepared-old");
    let mut to = writer(&folder);
    lay(&mut to, 0..3);
    to.seal().unwrap();
    drop(to);
    let index = OpenOptions::new().write(true).open(name_of(&folder.0, 0, "idx")).unwrap();
    write_at(&index, &[!made_by()[4]], 20).unwrap();
    drop(index);
    assert_eq!(state(&folder.0), There { pieces: 0, bytes: 0, old: true });
    assert!(!there(&Reader::open(&folder.0).unwrap(), 1));
    let mut to = writer(&folder);
    assert_eq!((to.pieces(), to.bytes(), state(&folder.0).old), (0, 0, false));
    lay(&mut to, 0..3);
    to.seal().unwrap();
    assert!(there(&Reader::open(&folder.0).unwrap(), 1));
}

#[test]
fn one_writes_at_a_time_and_all_of_it_can_go() {
    let folder = Folder::new("prepared-goes");
    let mut to = writer(&folder);
    assert!(Writer::open(&folder.0).is_err_and(|why| why.kind() == io::ErrorKind::WouldBlock) && delete(&folder.0).is_err_and(|why| why.kind() == io::ErrorKind::WouldBlock));
    lay(&mut to, 0..40);
    let (all, parts) = (to.bytes(), numbers(&folder.0).unwrap().len());
    // The last ones go first, and there is room for others then.
    to.shrink(all - 1).unwrap();
    assert!(to.bytes() < all && numbers(&folder.0).unwrap().len() == parts - 1 && to.has(id_of(0)) && !to.has(id_of(39)));
    assert!(there(&Reader::open(&folder.0).unwrap(), 0));
    lay(&mut to, 39..40);
    // Many at once, and none more than has to.
    lay(&mut to, 100..130);
    let (most, parts) = (to.bytes() / 2, numbers(&folder.0).unwrap().len());
    to.shrink(most).unwrap();
    assert!(to.bytes() <= most && to.bytes() + SMALL > most && numbers(&folder.0).unwrap().len() < parts - 1);
    assert!(to.has(id_of(0)) && !to.has(id_of(129)) && there(&Reader::open(&folder.0).unwrap(), 0));
    to.shrink(0).unwrap();
    assert_eq!((to.bytes(), to.pieces(), numbers(&folder.0).unwrap()), (0, 0, vec![]));
    lay(&mut to, 0..2);
    to.seal().unwrap();
    drop(to);
    for name in ["plan.txt", "stop", "asked.bin"] {
        std::fs::write(folder.0.join(name), b"x").unwrap();
    }
    delete(&folder.0).unwrap();
    let left = |folder: &Path| std::fs::read_dir(folder).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap()).collect::<BTreeSet<_>>();
    assert!(left(&folder.0).iter().eq(["asked.bin", "stop"]));
    forget(&folder.0).unwrap();
    forget(&folder.0).unwrap();
    assert!(left(&folder.0).iter().eq(["stop"]));
    delete(&folder.0.join("none")).unwrap();
    assert_eq!(state(&folder.0.join("none")), There::default());
}

/// However many there are, each is found, and none that is not there.
#[test]
fn an_index_finds_each_of_many() {
    for n in [0, 1, 7, 100, 50_000] {
        let index = Index::new((0..n).map(|i| Entry { id: id_of(i), sum: i, place: i, bytes: 1 }).collect());
        assert!((0..n).all(|i| index.find(id_of(i)).is_some_and(|entry| entry.sum == i)));
        assert!((n..n + 1000).all(|i| index.find(id_of(i)).is_none()));
        // (The same first half is not enough.)
        assert!(n == 0 || index.find(Id(id_of(0).0, 1)).is_none());
        let most = index.first.windows(2).map(|two| two[1] - two[0]).max().unwrap();
        assert!(most < 48, "{most} of {n} in one place");
    }
}

/// Three million pieces: what the index takes of memory and time.
#[test]
#[ignore = "takes some seconds, and says how long"]
fn an_index_of_three_million() {
    let all: Vec<Entry> = (0..3_000_000).map(|i| Entry { id: id_of(i), sum: i, place: i, bytes: 1 }).collect();
    let began = Instant::now();
    let index = Index::new(all);
    let made = began.elapsed();
    let ids: Vec<Id> = (0..1_000_000).map(|i| id_of(i * 6)).collect();
    let began = Instant::now();
    let found = ids.iter().filter(|&&id| index.find(id).is_some()).count();
    let each = began.elapsed().as_nanos() / ids.len() as u128;
    assert_eq!(found, 500_000);
    let memory = index.all.len() * size_of::<Entry>() + index.first.len() * 4;
    println!("{} MiB, sorted in {} ms, one is found in {each} ns", memory >> 20, made.as_millis());
    assert!(memory < 100 << 20);
}

#[test]
fn what_was_asked_for_is_counted() {
    let folder = Folder::new("prepared-asked");
    assert!(asked(&folder.0).is_empty());
    let mut hand = Hand { to: None, files: HashMap::new(), asked: HashMap::new(), changed: false, filled: 0, filled_changed: false, saved: Instant::now(), sealed: Instant::now() };
    hand.count(&[id_of(1), id_of(2), id_of(1)]);
    hand.count(&vec![id_of(3); 1000]);
    hand.save(&folder.0);
    let there = asked(&folder.0);
    assert_eq!([1, 2, 3, 4].map(|i| there.get(&id_of(i)).copied()), [Some(2), Some(1), Some(255), None]);
    // One other byte: nobody knows.
    let file = folder.0.join("asked.bin");
    let mut bad = std::fs::read(&file).unwrap();
    bad[30] ^= 1;
    std::fs::write(&file, bad).unwrap();
    assert!(asked(&folder.0).is_empty());
}

/// Only what is clearly slower is not used, only when there was enough of both, and only against pieces as long.
#[test]
fn a_slow_drive_is_seen() {
    let took = |all: &[(usize, u64, u64)]| {
        let took = Took::default();
        for &(bytes, n, micros) in all {
            (0..n).for_each(|_| _ = took.add(bytes, Duration::from_micros(micros)));
        }
        took.all()
    };
    let slower = |here: &[(usize, u64, u64)], instead: &[(usize, u64, u64)]| is_slower(&took(here), &took(instead));
    const KB: usize = 1 << 10;
    assert!(slower(&[(100 * KB, 5000, 2000)], &[(100 * KB, 5000, 1000)]));
    assert!(!slower(&[(100 * KB, 5000, 1100)], &[(100 * KB, 5000, 1000)]) && !slower(&[(100 * KB, 5000, 600)], &[(100 * KB, 5000, 1000)]));
    // Too few of either, and a drive that is quick with all of them.
    assert!(!slower(&[(100 * KB, 100, 2000)], &[(100 * KB, 5000, 1000)]) && !slower(&[(100 * KB, 5000, 2000)], &[(100 * KB, 100, 1000)]));
    assert!(!slower(&[(100 * KB, 5000, 200)], &[(100 * KB, 5000, 100)]));
    // Many short ones here and long ones there: for its bytes a short one costs more on every drive.
    assert!(!slower(&[(8 * KB, 9000, 600), (900 * KB, 300, 900)], &[(8 * KB, 300, 700), (900 * KB, 9000, 1200)]));
    // The small ones, which are quick everywhere, do not hide a slow drive.
    assert!(slower(&[(8 * KB, 9000, 100), (100 * KB, 5000, 900)], &[(8 * KB, 9000, 100), (100 * KB, 5000, 450)]));
    assert_eq!([0, 1, 2047, 2048, 100 * KB, 8 << 20, 1 << 30].map(Took::kind), [0, 0, 0, 1, 6, 13, 13]);
    let one = Took::default();
    assert_eq!((one.add(5, Duration::from_micros(10)), one.add(1 << 20, Duration::from_micros(30)), one.each()), (1, 2, [2, 20]));
}

/// Somebody looks into a file and lets nobody else at it for a moment: what is written whole is in its place all the same.
#[test]
fn whoever_looks_into_a_file_does_not_stop_the_writer() {
    const SHARE_READ: u32 = 1;
    let folder = Folder::new("prepared-held");
    let mut to = writer(&folder);
    lay(&mut to, 0..3);
    to.seal().unwrap();
    lay(&mut to, 3..5);
    let held = OpenOptions::new().read(true).share_mode(SHARE_READ).open(name_of(&folder.0, 0, "idx")).unwrap();
    std::thread::scope(|s| {
        s.spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            drop(held);
        });
        to.seal().unwrap();
    });
    assert!((0..5).all(|i| there(&Reader::open(&folder.0).unwrap(), i)));
}

/// The game ends a moment after something was asked for and laid in: both are there the next time, and nobody waits longer than it takes. One that never began to
/// work is not waited for without an end.
#[test]
fn what_was_asked_for_last_is_written_at_the_end() {
    let folder = Folder::new("prepared-ends");
    let says = bytes(LEAST, 5);
    let file = folder.file("a.ttpf", &stream(&says)).file();
    let mut place = [0; 8];
    let read = Read { from: Source::File(file, 0), stored: 900, packing: Packing::Stream, to: place.as_mut_ptr() as usize, bytes: says.len() as u32, kept: None };
    let kept = folder.0.join("kept");
    std::fs::create_dir_all(&kept).unwrap();
    let ours = Prepared::new(kept.clone(), 1 << 30);
    // (Nobody complains before the thread is through: it would work for ever.)
    let said = std::thread::scope(|s| {
        s.spawn(|| ours.work());
        let began = Instant::now();
        while ours.there.get().is_none() && began.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let before = ours.look(&read).is_some();
        // (The older store had it: it is laid in, and says nothing of how long unpacking takes.)
        ours.keep(&read, &says, None);
        while ours.fresh.read().unwrap().is_empty() && began.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let after = ours.look(&read).is_some();
        [before, after, ours.ends(Duration::from_secs(10)), ours.ends(Duration::ZERO)]
    });
    assert_eq!(said, [false, true, true, true]);
    assert_eq!(ours.instead.each(), [0, 0]);
    // (Who asks waits for nobody: just as the other one counts, one may be missed.)
    assert!(matches!(asked(&kept).values().copied().collect::<Vec<_>>()[..], [1 | 2]));
    assert_eq!(state(&kept).pieces, 1);
    let never = Prepared::new(folder.0.join("never"), 0);
    let began = Instant::now();
    assert!(!never.ends(Duration::from_millis(20)) && began.elapsed() < Duration::from_secs(2));
}

/// The game lays in what it has unpacked, if it may: while several threads ask, each finds it from then on, also after the next start, and never more than there may be.
#[test]
fn the_game_lays_in_what_it_unpacked() {
    let folder = Folder::new("prepared-fills");
    let whole: Vec<Vec<u8>> = (0..40).map(|i| bytes(LEAST + i * 100, i as u32)).collect();
    let file = folder.file("a.ttpf", &whole.iter().flat_map(|says| stream(says)).collect::<Vec<_>>()).file();
    let other = folder.file("a.rpf", &[1; 100]).file();
    let mut there = [0; 8];
    let read = |i: usize, to: usize| Read { from: Source::File(file, i as u64 * 1000), stored: 900, packing: Packing::Stream, to, bytes: whole[i].len() as u32, kept: None };
    let to = there.as_mut_ptr() as usize;
    let kept = folder.0.join("kept");
    // (Room for the first thirty or so.)
    let most = whole[..30].iter().map(|says| takes(says.len() as u32)).sum::<u64>() + UNIT;
    let ours = Prepared::new(kept.clone(), most);
    assert!(ours.look(&read(0, to)).is_none(), "nobody has looked yet");
    let mut hand = ours.begin();
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                for (i, says) in whole.iter().enumerate() {
                    ours.keep(&read(i, to), says, Some(Duration::from_micros(300)));
                    if let Some(kept) = ours.look(&read(i, to)) {
                        let mut out = vec![0; kept.bytes as usize];
                        kept.file.read_once(kept.at, &mut out).unwrap();
                        assert!(kept.is(&out) && out == *says);
                    }
                }
            });
        }
        (0..20).for_each(|_| ours.turn(&mut hand, Duration::from_millis(5)));
    });
    ours.turn(&mut hand, Duration::ZERO);
    let found = |ours: &Prepared| (0..whole.len()).filter(|&i| ours.look(&read(i, to)).is_some()).count();
    assert!((29..=31).contains(&found(&ours)), "{}", found(&ours));
    assert_eq!(lock(&ours.queue).bytes, 0);
    // What is no piece of a pool, or is small, or is not packed, is neither asked for nor laid in.
    let asks = ours.asks.load(Relaxed);
    assert!(ours.look(&Read { from: Source::File(other, 0), ..read(0, to) }).is_none() && ours.look(&Read { packing: Packing::None, ..read(0, to) }).is_none());
    assert_eq!(ours.asks.load(Relaxed), asks);
    let was = found(&ours);
    hand.seal();
    drop(hand);
    println!("{}", ours.line());
    // The next start, which lays nothing in.
    let next = Prepared::new(kept, 0);
    let _hand = next.begin();
    assert_eq!(found(&next), was);
    // One in eight is unpacked all the same after a while, until there are enough to compare with: 40 were asked for, and now up to 3240.
    let missing = || (0..3200).filter(|_| next.look(&read(0, to)).is_none()).count();
    assert_eq!(missing(), (2048..3240).filter(|n| n % 8 == 0).count());
    (0..OF_A_KIND).for_each(|_| _ = next.instead.add(whole[0].len(), Duration::ZERO));
    assert!(missing() == 0 && !next.is_off());
    // One that is wrong is not given out again; four that cannot be read, and none is.
    let one = next.look(&read(0, to)).unwrap();
    next.was_wrong(&one, true);
    assert!(next.look(&read(0, to)).is_none() && next.look(&read(1, to)).is_some());
    // (Three now and three much later are no lost drive.)
    (0..3).for_each(|_| next.was_wrong(&one, false));
    (0..EACH).for_each(|_| next.was_there(&one, Duration::ZERO));
    (0..3).for_each(|_| next.was_wrong(&one, false));
    assert!(!next.is_off());
    (0..4).for_each(|_| next.was_wrong(&one, false));
    assert!(next.look(&read(1, to)).is_none() && next.is_off());
}

/// A failed atomic write cleans up its `.new` file, and `clear` removes parts and plan files directly while holding the writer lock.
#[test]
fn write_whole_cleans_up_and_clear_keeps_the_lock() {
    let folder = Folder::new("prepared-clear-05b");
    let temp = folder.0.join("temp.new");
    assert!(write_whole(&temp, &folder.0, b"abc", false).is_err() && !temp.exists());
    let mut to = writer(&folder);
    lay(&mut to, 0..20);
    to.seal().unwrap();
    assert!(numbers(&folder.0).unwrap().len() >= 2);
    std::fs::write(folder.0.join("plan.txt"), b"x").unwrap();
    std::fs::write(folder.0.join("asked.bin"), b"y").unwrap();
    to.clear().unwrap();
    assert_eq!((to.pieces(), to.bytes(), numbers(&folder.0).unwrap().is_empty(), folder.0.join("plan.txt").exists(), folder.0.join("asked.bin").exists()), (0, 0, true, false, true));
    assert!(Writer::open(&folder.0).is_err_and(|why| why.kind() == io::ErrorKind::WouldBlock));
}

/// Read-only game `.rpf` streams are kept and served only with `rpf = true`, leave `asked.bin` alone, and ignore startup shaders or non-game paths.
#[test]
fn rpf_streams_are_kept_only_when_asked() {
    for yes in [r"g:\data\levels\a.rpf", r"xg:\pack\dlc1\x.RPF", r"\??\g:\common.rpf", "/??/XG:/Data/Common.RPF", "//?/G:/pack/dlc1/x.RPF", r"g:\data\foo_shaders.rpf"] {
        assert!(is_game_rpf(yes), "{yes}");
    }
    for no in [r"g:\shaders.rpf", r"g:\data\shaders.rpf", r"t:\temp.rpf", r"c:\users\a.rpf", "a.rpf", r"g:\data\a.ttpf"] {
        assert!(!is_game_rpf(no), "{no}");
    }
    let folder = Folder::new("prepared-rpf");
    let says = bytes(LEAST + 512, 42);
    let open_as = |disk: &str, name: &str| -> &'static File {
        let path = folder.0.join(disk);
        std::fs::write(&path, stream(&says)).unwrap();
        Box::leak(Box::new(File::open(&wide(&path), name).unwrap()))
    };
    let city = open_as("city.rpf", r"g:\data\levels\city.rpf");
    let shaders = open_as("shaders.rpf", r"g:\shaders.rpf");
    let temp = open_as("temp.rpf", r"t:\temp.rpf");
    let mut place = [0u8; 8];
    let to = place.as_mut_ptr() as usize;
    let mk = |file: &'static File, packing| Read { from: Source::File(file, 0), stored: 900, packing, to, bytes: says.len() as u32, kept: None };
    let rpf_read = mk(city, Packing::Stream);
    let kept = folder.0.join("kept");

    // Off by default: nothing is asked or laid in.
    let off = Prepared::new(kept.clone(), 1 << 20);
    let mut hand = off.begin();
    assert!(off.look(&rpf_read).is_none());
    off.keep(&rpf_read, &says, Some(Duration::from_micros(200)));
    off.turn(&mut hand, Duration::ZERO);
    hand.seal();
    drop(hand);
    assert_eq!((off.laid.load(Relaxed), off.rpf_asks.load(Relaxed), off.line().contains("; rpf:")), (0, 0, false));

    // On: game `.rpf` Packing::Stream is laid in and served; shaders, temp, non-stream, and Memory are ignored; asked.bin stays empty.
    let mut on = Prepared::new(kept.clone(), 1 << 20);
    on.rpf = true;
    let mut hand = on.begin();
    for skip in [
        mk(shaders, Packing::Stream),
        mk(temp, Packing::Stream),
        mk(city, Packing::None),
        mk(city, Packing::Blocks(1)),
        Read { from: Source::Memory(to), ..rpf_read },
    ] {
        assert!(on.look(&skip).is_none());
        on.keep(&skip, &says, Some(Duration::from_micros(200)));
    }
    assert_eq!(on.rpf_asks.load(Relaxed), 0);
    assert!(on.look(&rpf_read).is_none());
    on.keep(&rpf_read, &says, Some(Duration::from_micros(200)));
    on.turn(&mut hand, Duration::ZERO);
    let got = on.look(&rpf_read).unwrap();
    let mut out = vec![0u8; got.bytes as usize];
    got.file.read_once(got.at, &mut out).unwrap();
    assert!(!got.pool && got.is(&out) && out == says && on.line().contains("; rpf:"));
    hand.save(&kept);
    hand.seal();
    drop(hand);
    assert!(asked(&kept).is_empty());

    // Persists across restart when `rpf = true`.
    let mut next = Prepared::new(kept, 0);
    next.rpf = true;
    let _hand = next.begin();
    assert!(next.look(&rpf_read).is_some_and(|got| !got.pool));
}

/// Runtime filling has its own budget on top of an offline-prepared store, persists it in `filled.bin`, and a slow-drive cutoff for `.rpf` leaves textures on.
#[test]
fn fill_budget_counts_its_own_bytes_and_rpf_cutoff_keeps_textures_on() {
    let folder = Folder::new("prepared-rpf-fill");
    let kept = folder.0.join("kept");
    let says = bytes(LEAST + 128, 7);
    let open_as = |disk: &str, name: &str| -> &'static File {
        let path = folder.0.join(disk);
        std::fs::write(&path, stream(&says)).unwrap();
        Box::leak(Box::new(File::open(&wide(&path), name).unwrap()))
    };
    let pool_file = open_as("maps.ttpf", r"g:\data\ttdb\maps\a.ttpf");
    let rpf_file = open_as("city.rpf", r"g:\data\levels\city.rpf");
    let mut place = [0u8; 8];
    let to_addr = place.as_mut_ptr() as usize;
    let pool_read = Read { from: Source::File(pool_file, 0), stored: 900, packing: Packing::Stream, to: to_addr, bytes: says.len() as u32, kept: None };
    let rpf_read = |i: u64| Read { from: Source::File(rpf_file, i * 1000), stored: 900, packing: Packing::Stream, to: to_addr, bytes: says.len() as u32, kept: None };

    // Simulate an offline-prepared store larger than the runtime fill cap.
    {
        let mut w = Writer::open_with(&kept, PART, true).unwrap();
        let pid = id(pool_file, 0, 900, says.len() as u32, Packing::Stream).unwrap();
        assert!(w.lay(pid, &says).unwrap());
        for i in 1..20u32 {
            assert!(w.lay(id_of(i), &says).unwrap());
        }
        w.seal().unwrap();
        std::fs::write(kept.join("plan.txt"), "pools x\nchoice everything\nslower 1.5\nplanned 0\ndone 1\n").unwrap();
    }
    let one = takes(says.len() as u32);
    let cap = one * 3;
    assert!(state(&kept).bytes > cap * 5);

    // Runtime fill lays in 3 `.rpf` pieces on top of the offline store and writes `filled.bin`.
    let mut ours = Prepared::new(kept.clone(), cap);
    ours.rpf = true;
    let mut hand = ours.begin();
    for i in 0..6u64 {
        ours.keep(&rpf_read(i), &says, Some(Duration::from_micros(250)));
    }
    ours.turn(&mut hand, Duration::ZERO);
    hand.seal();
    drop(hand);
    assert_eq!((ours.laid.load(Relaxed), read_filled(&kept)), (3, Some(cap)));
    assert_eq!((0..6u64).filter(|&i| ours.look(&rpf_read(i)).is_some()).count(), 3);

    // Next start respects `filled.bin` and lays in nothing more until the cap grows.
    let mut next = Prepared::new(kept.clone(), cap);
    next.rpf = true;
    let mut hand = next.begin();
    next.keep(&rpf_read(6), &says, Some(Duration::from_micros(250)));
    next.turn(&mut hand, Duration::ZERO);
    assert_eq!(next.laid.load(Relaxed), 0);
    drop(hand);

    // Slow `.rpf` reads turn off `.rpf` alone; prepared textures keep serving.
    let rpf_kept = next.look(&rpf_read(0)).unwrap();
    assert!(!rpf_kept.pool && next.look(&pool_read).is_some_and(|got| got.pool));
    for _ in 0..OF_A_KIND {
        next.rpf_instead.add(says.len(), Duration::from_micros(1000));
    }
    for _ in 0..3072 {
        next.was_there(&rpf_kept, Duration::from_micros(2000));
    }
    assert!(next.rpf_off.load(Relaxed) && !next.is_off());
    assert!(next.look(&rpf_read(0)).is_none() && next.look(&pool_read).is_some());
    let line = next.line();
    assert!(line.contains("; rpf not used any more") && !line.contains("; not used any more"), "{line}");

    let del = folder.0.join("del");
    std::fs::create_dir_all(&del).unwrap();
    write_filled(&del, 1234).unwrap();
    assert_eq!(read_filled(&del), Some(1234));
    delete(&del).unwrap();
    assert_eq!(read_filled(&del), None);
}

/// Mod `.rpf` folders are ignored, `writing` stops queueing once full or on a second start, `is_off_for` isolates `rpf_off`, rollover persists `filled.bin`, and `shrink` adjusts it.
#[test]
fn rpf_store_guards_mod_paths_rollover_shrink_and_queue_stop() {
    for no in [r"g:\mods\common.rpf", r"xg:\mods\update.rpf", r"g:\pack\mods\a.rpf", "g:/MODS/city.rpf"] {
        assert!(!is_game_rpf(no), "{no}");
    }
    let folder = Folder::new("prepared-rpf-guards");
    let kept = folder.0.join("kept");
    let says = bytes(LEAST + 64, 19);
    let one = takes(says.len() as u32);
    let rpf_path = folder.0.join("city.rpf");
    std::fs::write(&rpf_path, stream(&says)).unwrap();
    let rpf_file: &'static File = Box::leak(Box::new(File::open(&wide(&rpf_path), r"g:\data\levels\city.rpf").unwrap()));
    let mut place = [0u8; 8];
    let to_addr = place.as_mut_ptr() as usize;
    let rpf_read = |i: u64| Read { from: Source::File(rpf_file, i * 1000), stored: 900, packing: Packing::Stream, to: to_addr, bytes: says.len() as u32, kept: None };

    // Part rollover inside `lay_in` writes `filled.bin` immediately (before `Hand::seal`), so a crash cannot leak past the cap.
    let mut ours = Prepared::new(kept.clone(), one * 3);
    ours.rpf = true;
    let writer = Writer::open_with(&kept, UNIT + one * 2, false).unwrap();
    let mut hand = Hand { to: Some(writer), files: HashMap::new(), asked: HashMap::new(), changed: false, filled: 0, filled_changed: false, saved: Instant::now(), sealed: Instant::now() };
    ours.lay_in(&mut hand, id_of(1), &says, false);
    ours.lay_in(&mut hand, id_of(2), &says, false);
    assert_eq!(read_filled(&kept), None, "still in part 0 before rollover");
    ours.lay_in(&mut hand, id_of(3), &says, false);
    assert_eq!(read_filled(&kept), Some(one * 2), "part 0 sealed on rollover and recorded immediately");
    assert!(!ours.writing.load(Relaxed), "cap reached: stop copying into queue");

    // Second start while `hand` holds `writing` disables `writing` and never enqueues.
    let mut second = Prepared::new(kept.clone(), one * 3);
    second.rpf = true;
    let _hand2 = second.begin();
    assert!(!second.writing.load(Relaxed));
    second.keep(&rpf_read(9), &says, Some(Duration::from_micros(200)));
    assert!(lock(&second.queue).new.is_empty());

    // `is_off_for` turns off `.rpf` alone when `rpf_off` trips.
    let pool_kept = Kept { file: rpf_file, at: 0, bytes: 16, stored: 16, form: Form::Raw, id: id_of(1), sum: 0, pool: true };
    let rpf_kept = Kept { pool: false, ..pool_kept };
    second.rpf_off.store(true, Relaxed);
    assert!(second.is_off_for(&rpf_kept) && !second.is_off_for(&pool_kept));

    // `Writer::shrink` reconciles `filled.bin` when trailing parts are removed.
    hand.seal();
    let mut w = hand.to.take().unwrap();
    assert_eq!(read_filled(&kept), Some(one * 3));
    w.shrink(UNIT + one * 2).unwrap();
    assert!(read_filled(&kept).unwrap_or(0) <= w.bytes() && read_filled(&kept).unwrap_or(0) < one * 3);
    w.shrink(0).unwrap();
    assert_eq!(read_filled(&kept), None);
}

/// Updating an `.rpf` archive (same size with a newer timestamp, or a new size) invalidates its Ids so stale bytes are never served; corrupted `filled.bin` files fall back safely.
#[test]
fn changed_rpf_archive_never_serves_stale_bytes_and_broken_filled_bin_falls_back() {
    let folder = Folder::new("prepared-rpf-changed");
    let kept = folder.0.join("kept");
    let path = folder.0.join("city.rpf");
    let v1 = bytes(LEAST + 512, 11);
    let v2_same_len = bytes(LEAST + 512, 22);
    let v2_longer = bytes(LEAST + 1024, 33);
    let p1 = stream(&v1);
    let p2_same = {
        let mut p = stream(&v2_same_len);
        p.resize(p1.len().max(p.len()), 0);
        p
    };
    let p1_sized = {
        let mut p = p1;
        p.resize(p2_same.len(), 0);
        p
    };
    std::fs::write(&path, &p1_sized).unwrap();
    let open = || -> &'static File { Box::leak(Box::new(File::open(&wide(&path), r"g:\data\levels\city.rpf").unwrap())) };

    let mut place = [0u8; 8];
    let to = place.as_mut_ptr() as usize;
    let mk = |file: &'static File, stored: usize, len: usize| Read {
        from: Source::File(file, 0),
        stored: stored as u32,
        packing: Packing::Stream,
        to,
        bytes: len as u32,
        kept: None,
    };

    let f1 = open();
    let r1 = mk(f1, p1_sized.len(), v1.len());
    let cap = takes(v1.len() as u32) * 4;
    let ours = Prepared::new(kept.clone(), cap).with_rpf();
    let mut hand = ours.begin();
    ours.keep(&r1, &v1, Some(Duration::from_micros(250)));
    ours.turn(&mut hand, Duration::ZERO);
    hand.seal();
    drop(hand);
    assert_eq!(ours.laid.load(Relaxed), 1);

    // Same file size, new content and newer mtime: stale v1 piece must never be returned.
    std::fs::write(&path, &p2_same).unwrap();
    OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    let f2 = open();
    assert_eq!(f2.bytes, f1.bytes);
    assert_ne!(f2.time, f1.time);
    let r2 = mk(f2, p2_same.len(), v2_same_len.len());
    let next = Prepared::new(kept.clone(), cap).with_rpf();
    let mut hand = next.begin();
    assert!(next.look(&r2).is_none(), "changed archive mtime must miss stale entry");
    next.keep(&r2, &v2_same_len, Some(Duration::from_micros(250)));
    next.turn(&mut hand, Duration::ZERO);
    let got = next.look(&r2).unwrap();
    let mut out = vec![0u8; got.bytes as usize];
    got.file.read_once(got.at, &mut out).unwrap();
    assert!(got.is(&out) && out == v2_same_len);
    hand.seal();
    drop(hand);

    // Different file size: must also miss stale entries.
    let mut p3 = stream(&v2_longer);
    p3.resize(p2_same.len() + 4096, 0);
    std::fs::write(&path, &p3).unwrap();
    let f3 = open();
    assert_ne!(f3.bytes, f2.bytes);
    let r3 = mk(f3, p3.len(), v2_longer.len());
    let third = Prepared::new(kept.clone(), 0).with_rpf();
    let _hand = third.begin();
    assert!(third.look(&r3).is_none(), "changed archive size must miss stale entry");

    // Corrupted filled.bin (truncated, wrong magic, bad CRC) must read as None and fall back cleanly.
    let filled_path = kept.join("filled.bin");
    let good = std::fs::read(&filled_path).unwrap();
    assert_eq!(good.len(), 28);
    std::fs::write(&filled_path, &good[..12]).unwrap();
    assert_eq!(read_filled(&kept), None);
    let mut bad_magic = good.clone();
    bad_magic[0] ^= 0xFF;
    std::fs::write(&filled_path, &bad_magic).unwrap();
    assert_eq!(read_filled(&kept), None);
    let mut bad_crc = good.clone();
    bad_crc[27] ^= 0x01;
    std::fs::write(&filled_path, &bad_crc).unwrap();
    assert_eq!(read_filled(&kept), None);
    // Without plan.txt, fallback uses to.bytes(), so a cap smaller than existing bytes lays nothing more in.
    let tight = Prepared::new(kept.clone(), takes(v1.len() as u32)).with_rpf();
    let mut hand = tight.begin();
    tight.keep(&r3, &v2_longer, Some(Duration::from_micros(250)));
    tight.turn(&mut hand, Duration::ZERO);
    assert_eq!(tight.laid.load(Relaxed), 0);
    drop(hand);
}

/// Mods over `.rpf` archives (loose/mod-folder paths, memory redirects, in-place edited archives) never receive vanilla prepared bytes and never pollute the store.
#[test]
fn mod_over_rpf_archive_never_uses_vanilla_prepared_bytes() {
    for no in [
        r"m:\mods\city.rpf",
        r"c:\game\mods\city.rpf",
        r"mods\city.rpf",
        r"g:\Shaders.RPF",
        r"xg:/data/SHADERS.rpf",
        r"g:\data\city.rpf.bak",
        r"g:\data\city.rpf2",
    ] {
        assert!(!is_game_rpf(no), "{no}");
    }
    assert!(is_game_rpf(r"xg:\pack\dlc\city.rpf"));

    let folder = Folder::new("prepared-rpf-mod");
    let kept = folder.0.join("kept");
    let vanilla = bytes(LEAST + 512, 40);
    let modded = bytes(LEAST + 512, 99);
    let van_path = folder.0.join("vanilla.rpf");
    let mod_path = folder.0.join("modded.rpf");
    let van_packed = stream(&vanilla);
    let mod_packed = stream(&modded);
    std::fs::write(&van_path, &van_packed).unwrap();
    std::fs::write(&mod_path, &mod_packed).unwrap();

    let van_file: &'static File = Box::leak(Box::new(File::open(&wide(&van_path), r"g:\data\levels\city.rpf").unwrap()));
    let mod_drive: &'static File = Box::leak(Box::new(File::open(&wide(&mod_path), r"m:\mods\city.rpf").unwrap()));
    let mut place = [0u8; 8];
    let to = place.as_mut_ptr() as usize;
    let mk = |file: &'static File, stored: usize, len: usize| Read {
        from: Source::File(file, 0),
        stored: stored as u32,
        packing: Packing::Stream,
        to,
        bytes: len as u32,
        kept: None,
    };

    let ours = Prepared::new(kept.clone(), 1 << 20).with_rpf();
    let mut hand = ours.begin();
    let van_read = mk(van_file, van_packed.len(), vanilla.len());
    ours.keep(&van_read, &vanilla, Some(Duration::from_micros(250)));
    ours.turn(&mut hand, Duration::ZERO);
    assert!(ours.look(&van_read).is_some());
    assert_eq!(ours.laid.load(Relaxed), 1);

    // Mod-folder .rpf and Source::Memory are neither served from the store nor laid into it.
    let mod_drive_read = mk(mod_drive, mod_packed.len(), modded.len());
    let mem_read = Read { from: Source::Memory(mod_packed.as_ptr() as usize), ..mod_drive_read };
    for r in [mod_drive_read, mem_read] {
        assert!(ours.look(&r).is_none());
        ours.keep(&r, &modded, Some(Duration::from_micros(250)));
    }
    ours.turn(&mut hand, Duration::ZERO);
    assert_eq!(ours.laid.load(Relaxed), 1);

    // In-place modded .rpf (different file bytes/size/mtime) misses the vanilla Id.
    let mut mod_big = mod_packed;
    mod_big.resize(van_packed.len() + 2048, 0);
    std::fs::write(&mod_path, &mod_big).unwrap();
    let mod_inplace: &'static File = Box::leak(Box::new(File::open(&wide(&mod_path), r"g:\data\levels\city.rpf").unwrap()));
    assert_ne!((mod_inplace.bytes, mod_inplace.time), (van_file.bytes, van_file.time));
    let mod_inplace_read = mk(mod_inplace, mod_big.len(), modded.len());
    assert!(ours.look(&mod_inplace_read).is_none(), "modded archive must never hit vanilla entry");
    hand.seal();
    drop(hand);
}

/// `Fill::Plan` and `Fill::Total` fill `.rpf` pieces strictly within the player's chosen size, stop without opening the writer when full, and write nothing without `plan.txt`.
#[test]
fn fill_plan_and_total_stay_within_chosen_size_and_keep_rpf_pieces() {
    let folder = Folder::new("prepared-fill-plan");
    let kept = folder.0.join("kept");
    let says = bytes(LEAST + 128, 77);
    let one = takes(says.len() as u32);
    let rpf_path = folder.0.join("city.rpf");
    std::fs::write(&rpf_path, stream(&says)).unwrap();
    let rpf_file: &'static File = Box::leak(Box::new(File::open(&wide(&rpf_path), r"g:\data\levels\city.rpf").unwrap()));
    let mut place = [0u8; 8];
    let to_addr = place.as_mut_ptr() as usize;
    let rpf_read = |i: u64| Read { from: Source::File(rpf_file, i * 1000), stored: 900, packing: Packing::Stream, to: to_addr, bytes: says.len() as u32, kept: None };

    // `plan_limit` parses choice, optional world, everything, and missing/broken files.
    assert_eq!(plan_limit(&kept), 0);
    std::fs::create_dir_all(&kept).unwrap();
    std::fs::write(kept.join("plan.txt"), "pools x\nchoice everything\nslower 1.5\nplanned 7000\ndone 1\n").unwrap();
    assert_eq!(plan_limit(&kept), 7000);
    std::fs::write(kept.join("plan.txt"), "pools x\nchoice 1000\nworld 500\nslower 1.5\nplanned 0\ndone 1\n").unwrap();
    assert_eq!(plan_limit(&kept), 1500);
    std::fs::write(kept.join("plan.txt"), format!("pools x\nchoice {STORE_CAP}\nworld 999999\nslower 1.5\nplanned 0\ndone 1\n")).unwrap();
    assert_eq!(plan_limit(&kept), STORE_CAP);

    // Without `plan.txt`, `Fill::Plan` lays in nothing.
    std::fs::remove_file(kept.join("plan.txt")).unwrap();
    let no_plan = Prepared::with_fill(kept.clone(), Fill::Plan).with_rpf();
    let mut hand = no_plan.begin();
    no_plan.keep(&rpf_read(0), &says, Some(Duration::from_micros(250)));
    no_plan.turn(&mut hand, Duration::ZERO);
    assert_eq!((no_plan.laid.load(Relaxed), no_plan.lays_in()), (0, false));
    drop(hand);

    // Offline store has 2 pieces (`UNIT + 2 * one`); `plan.txt` has room for 2 more (`choice + world = UNIT + 4 * one`).
    {
        let mut w = Writer::open_with(&kept, PART, true).unwrap();
        assert!(w.lay(id_of(1), &says).unwrap() && w.lay(id_of(2), &says).unwrap());
        w.seal().unwrap();
    }
    let base = state(&kept).bytes;
    assert_eq!(base, UNIT + one * 2);
    std::fs::write(kept.join("plan.txt"), format!("pools x\nchoice {base}\nworld {}\nslower 1.5\nplanned {base}\ndone 1\n", one * 2)).unwrap();

    // First drive fills 2 `.rpf` pieces right up to `base + 2 * one`, records `filled.bin`, and stops `writing`.
    let ours = Prepared::with_fill(kept.clone(), Fill::Plan).with_rpf();
    let mut hand = ours.begin();
    for i in 0..5u64 {
        ours.keep(&rpf_read(i), &says, Some(Duration::from_micros(250)));
    }
    ours.turn(&mut hand, Duration::ZERO);
    hand.seal();
    drop(hand);
    assert_eq!((ours.laid.load(Relaxed), state(&kept).bytes, read_filled(&kept), ours.lays_in()), (2, base + one * 2, Some(one * 2), false));

    // Store is now full for `plan.txt`: next start skips opening the writer and lays in nothing.
    let full = Prepared::with_fill(kept.clone(), Fill::Plan).with_rpf();
    let mut hand = full.begin();
    assert!(!full.lays_in() && hand.to.is_none());
    full.keep(&rpf_read(9), &says, Some(Duration::from_micros(250)));
    full.turn(&mut hand, Duration::ZERO);
    assert_eq!(full.laid.load(Relaxed), 0);
    drop(hand);

    // `Fill::Total` (`upto:<GB>`) allows filling up to the larger chosen cap even before `plan.txt` is renewed.
    let wider = Prepared::with_fill(kept.clone(), Fill::Total(base + one * 3)).with_rpf();
    let mut hand = wider.begin();
    for i in 10..13u64 {
        wider.keep(&rpf_read(i), &says, Some(Duration::from_micros(250)));
    }
    wider.turn(&mut hand, Duration::ZERO);
    hand.seal();
    drop(hand);
    assert_eq!((wider.laid.load(Relaxed), state(&kept).bytes, read_filled(&kept), wider.lays_in()), (1, base + one * 3, Some(one * 3), false));
}

/// `Fill::Learn` gates on 2nd asking, writes into `<store>\world\` without touching offline textures, serves on restart, and rotates oldest parts.
#[test]
fn fill_learn_gates_second_ask_separates_world_and_rotates_ring() {
    let folder = Folder::new("prepared-fill-learn");
    let kept = folder.0.join("kept");
    let says = bytes(LEAST + 128, 77);
    let one = takes(says.len() as u32);
    let rpf_path = folder.0.join("city.rpf");
    std::fs::write(&rpf_path, stream(&says)).unwrap();
    let rpf_file: &'static File = Box::leak(Box::new(File::open(&wide(&rpf_path), r"g:\data\levels\city.rpf").unwrap()));
    let mut place = [0u8; 8];
    let to_addr = place.as_mut_ptr() as usize;
    let rpf_read = |i: u64| Read { from: Source::File(rpf_file, i * 1000), stored: 900, packing: Packing::Stream, to: to_addr, bytes: says.len() as u32, kept: None };

    // 1st asking does not write; 2nd asking writes into `<kept>\world\` and leaves `<kept>` untouched.
    let cap = UNIT + one * 3;
    let learn = Prepared::with_fill(kept.clone(), Fill::Learn(cap)).with_rpf();
    let mut hand = learn.begin();
    learn.keep(&rpf_read(0), &says, Some(Duration::from_micros(250)));
    learn.turn(&mut hand, Duration::ZERO);
    assert_eq!(learn.laid.load(Relaxed), 0, "1st asking must not write to SSD");
    learn.keep(&rpf_read(0), &says, Some(Duration::from_micros(250)));
    learn.turn(&mut hand, Duration::ZERO);
    assert_eq!(learn.laid.load(Relaxed), 1, "2nd asking lays into world\\");
    assert!(learn.look(&rpf_read(0)).is_some());
    hand.seal();
    drop(hand);
    assert_eq!(state(&kept).pieces, 0, "main texture store stays untouched");
    assert_eq!(state(&kept.join(WORLD_LEARN)).pieces, 1);

    // Restart serves learned piece from `learned` reader and skips re-laying it.
    let next = Prepared::with_fill(kept.clone(), Fill::Learn(cap)).with_rpf();
    let _hand = next.begin();
    assert!(next.look(&rpf_read(0)).is_some_and(|got| !got.pool));

    // Ring rotation deletes oldest parts when >= 90 % full across >= 2 parts and `Writer::another` reuses freed part numbers.
    let ring = folder.0.join("ring");
    let part_cap = UNIT + one;
    {
        let mut w = Writer::open_with(&ring, part_cap, true).unwrap();
        for i in 0..3u32 {
            assert!(w.lay(id_of(100 + i), &says).unwrap());
        }
        w.seal().unwrap();
    }
    assert_eq!(numbers(&ring).unwrap(), vec![0, 1, 2]);
    let removed = trim_ring(&ring, part_cap * 3).unwrap();
    assert_eq!((removed, numbers(&ring).unwrap()), (1, vec![1, 2]));
    // (Behind the last number there may be, the first one goes on that is free.)
    let mut w = Writer::open_with(&ring, part_cap, true).unwrap();
    w.next = PARTS;
    assert!(w.lay(id_of(200), &says).unwrap());
    w.seal().unwrap();
    assert_eq!(numbers(&ring).unwrap(), vec![0, 1, 2]);
    drop(w);
    let there = Reader::open(&ring).unwrap();
    assert_eq!([100, 101, 102, 200].map(|i| there.has(id_of(i))), [false, true, true, true]);
}

/// Whoever deletes what was prepared has all of the room again: what the game learned goes with it, and nothing goes while the game writes there.
#[test]
fn what_was_learned_goes_with_the_rest() {
    let folder = Folder::new("prepared-learned-goes");
    let (kept, learned) = (folder.0.join("kept"), folder.0.join("kept").join(WORLD_LEARN));
    for at in [&kept, &learned] {
        let mut to = Writer::open(at).unwrap();
        lay(&mut to, 0..3);
        to.seal().unwrap();
    }
    // (The game that learns, and the command that prepares.)
    for at in [&learned, &kept] {
        let writes = Writer::open(at).unwrap();
        assert!(delete(&kept).is_err_and(|why| why.kind() == io::ErrorKind::WouldBlock));
        assert_eq!([&kept, &learned].map(|at| state(at).pieces), [3, 3]);
        drop(writes);
    }
    delete(&kept).unwrap();
    assert_eq!((state(&kept), learned.exists()), (There::default(), false));
}
