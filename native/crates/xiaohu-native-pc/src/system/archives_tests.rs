use std::os::windows::ffi::OsStrExt;

use super::super::files::tests::{Folder, bytes, stream};
use super::*;

#[path = "archives_more_tests.rs"]
mod more;

/// What something in a made archive is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Is {
    Resource(u8),
    Plain,
    Locked,
}

/// A made archive: the file, where the archive begins in it, its list once it is unlocked, where the words of the pieces are in that; and what is in it, piece by piece: where it lies, what
/// the engine says of it, and its bytes.
pub(in crate::system) struct Made {
    pub(in crate::system) file: Vec<u8>,
    base: usize,
    list: Vec<u8>,
    words: usize,
    pub(in crate::system) things: Vec<Vec<(u64, Piece, Vec<u8>)>>,
}

/// The word that describes a piece, of kind 2. (Both lengths are multiples of 16.)
pub(in crate::system) fn word_of(piece: &Piece) -> u64 {
    let (step, unused) = (u64::from(piece.step), u64::from(piece.step - piece.stored));
    let how = if piece.packed { 3u64 } else { 0 };
    u64::from(piece.bytes) >> 4 | step << 28 | unused << 58 | how << 62
}

/// The list of these: what each is, where it lies in the archive, and its pieces.
fn list(things: &[(Is, u64, Vec<Piece>)]) -> (Vec<u8>, usize) {
    let n = things.len();
    // Three kinds of rows in the first part, that of the pieces in the second. (There is a row for each entry; whether it has one its cell says.)
    let cells = HEAD + 4 * KIND;
    let rows = (cells + n * 3).next_multiple_of(8);
    let offsets = [0, n * 24, n * 48];
    let first = rows + n * 56;
    let second = (first + n).next_multiple_of(8);
    let words = second + n * 8;
    let count: usize = things.iter().map(|(_, _, pieces)| pieces.len()).sum();
    let mut out = vec![0u8; words + count * 8];
    let mut put = |at: usize, bytes: &[u8]| out[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, &LETTERS);
    put(4, &((words + count * 8) as u32).to_le_bytes());
    put(8, &(first as u32).to_le_bytes());
    put(0x20, &[4, 0, 1, 0]);
    put(0x24, &(n as u32).to_le_bytes());
    put(0x2C, &[1, 1]);
    for (i, (kind, offset, long)) in [(RESOURCE, offsets[0], 24u16), (PLAIN, offsets[1], 24), (LOCKED, offsets[2], 8), (PIECES, 0, 8)].into_iter().enumerate() {
        let at = HEAD + i * KIND;
        put(at, &KINDS[kind].0.to_le_bytes());
        put(at + 8, &(n as u32).to_le_bytes());
        put(at + 12, &(offset as u32).to_le_bytes());
        put(at + 16, &long.to_le_bytes());
    }
    let mut next = words;
    for (i, (is, place, pieces)) in things.iter().enumerate() {
        let has = |yes: bool| if yes { i as u8 } else { 0xFF };
        put(cells + i * 3, &[has(matches!(is, Is::Resource(_))), has(!matches!(is, Is::Resource(_))), has(*is == Is::Locked)]);
        put(first + i, &[has(!pieces.is_empty())]);
        let long: u64 = pieces.iter().map(|piece| u64::from(piece.step)).sum();
        if let Is::Resource(kind) = is {
            let at = rows + offsets[0] + i * 24;
            for (n, number) in [0x100u32, 0x200, ((long + 16) / 16) as u32, (place / 16) as u32].into_iter().enumerate() {
                put(at + n * 4, &number.to_le_bytes());
            }
            put(at + 16, &[*kind]);
        } else {
            let at = rows + offsets[1] + i * 24;
            put(at, &(place / 16).to_le_bytes());
            put(at + 8, &(long / 16).to_le_bytes());
        }
        let at = second + i * 8;
        put(at, &((next - at) as u32).to_le_bytes());
        put(at + 4, &(pieces.len() as u16).to_le_bytes());
        put(at + 7, &[2]);
        for piece in pieces {
            put(next, &word_of(piece).to_le_bytes());
            next += 8;
        }
    }
    (out, words)
}

/// An archive that begins `base` bytes behind the beginning of its file, with a resource of four pieces (one of them not packed), a plain file of two, one that is locked by itself, a
/// resource without pieces, and a small one.
pub(in crate::system) fn made(base: usize) -> Made {
    let of = |all: &[(usize, bool)], seed: u32| -> Vec<(Piece, Vec<u8>, Vec<u8>)> {
        let one = |(i, &(n, packed)): (usize, &(usize, bool))| {
            let says = bytes(n, seed + i as u32);
            let stored = if packed { stream(&says) } else { says.clone() };
            let piece = Piece { stored: stored.len() as u32, step: stored.len().next_multiple_of(16) as u32, bytes: n as u32, packed };
            (piece, stored, says)
        };
        all.iter().enumerate().map(one).collect()
    };
    let all = [
        (Is::Resource(2), of(&[(0x1_0000, false), (0x1_0000, true), (0x1_0000, true), (0x2A40, true)], 1)),
        (Is::Plain, of(&[(0x8000, true), (0x5000, true)], 20)),
        (Is::Locked, of(&[(0x8000, true)], 30)),
        (Is::Resource(0x49), Vec::new()),
        (Is::Resource(0x10), of(&[(0x4000, true)], 40)),
    ];
    let places = |begins: u64| {
        let mut at = begins;
        let things: Vec<(Is, u64, Vec<Piece>)> = all
            .iter()
            .map(|(is, pieces)| {
                let place = at;
                at += 16 + pieces.iter().map(|(piece, ..)| u64::from(piece.step)).sum::<u64>();
                (*is, place, pieces.iter().map(|(piece, ..)| *piece).collect())
            })
            .collect();
        (things, at)
    };
    // (How long the list is does not go by the places.)
    let begins = list(&places(0).0).0.len().next_multiple_of(16) as u64;
    let (things, end) = places(begins);
    let (list, words) = list(&things);
    let mut file = bytes(base, 77);
    file.resize(base + end as usize, 0xEE);
    file[base..base + list.len()].copy_from_slice(&list);
    let mut there = Vec::new();
    for ((is, place, _), (_, pieces)) in things.iter().zip(&all) {
        let mut at = base as u64 + place + if matches!(is, Is::Resource(_)) { 16 } else { 0 };
        let mut own = Vec::new();
        for (piece, stored, says) in pieces {
            file[at as usize..at as usize + stored.len()].copy_from_slice(stored);
            own.push((at, *piece, says.clone()));
            at += u64::from(piece.step);
        }
        if *is != Is::Locked && !own.is_empty() {
            there.push(own);
        }
    }
    Made { file, base, list, words, things: there }
}

/// As the running game does it: the archive `name` in the folder `game` is written down in `folder`, that for what is prepared.
pub(in crate::system) fn written_down(folder: &Path, game: &Path, name: &str, made: &Made) {
    let path: Vec<u16> = game.join(name).as_os_str().encode_wide().chain([0]).collect();
    let file = File::open(&path, &format!(r"g:\{name}")).unwrap();
    let (things, pieces) = Table::of(&made.list, Head::of(&made.list).unwrap()).unwrap().things(made.base as u64, file.bytes).unwrap();
    Lists::open(&folder.join(FOLDER)).unwrap().add(&file, made.base as u64, &things, &pieces).unwrap();
}
fn is_right(things: &[Thing], pieces: &[Piece], made: &Made) {
    assert_eq!(things.len(), made.things.len());
    for (thing, own) in things.iter().zip(&made.things) {
        let mut at = thing.place;
        assert_eq!(thing.count as usize, own.len());
        for (piece, (place, is, _)) in pieces[thing.first as usize..].iter().zip(own) {
            assert_eq!((at, piece), (*place, is));
            at += u64::from(piece.step);
        }
    }
}

/// Where each piece lies, exactly as the engine asks for it: what is there unpacks to what was packed.
#[test]
fn a_list_says_where_each_piece_lies() {
    for base in [0, 4096] {
        let made = made(base);
        let head = Head::of(&made.file[base..]).unwrap();
        assert_eq!((head.bytes, head.entries), (made.list.len(), 5));
        let (things, pieces) = Table::of(&made.list, head).unwrap().things(base as u64, made.file.len() as u64).unwrap();
        is_right(&things, &pieces, &made);
        assert_eq!(things.iter().map(|thing| (thing.kind, thing.objects)).collect::<Vec<_>>(), [(2, 0x100), (NO_TYPE, 0), (0x10, 0x100)]);
        let mut unpacker = xiaohu_native_deflate::Decompressor::new().unwrap();
        for (at, piece, says) in made.things.iter().flatten().filter(|(_, piece, _)| piece.packed) {
            let mut out = vec![0; piece.bytes as usize];
            assert_eq!(unpacker.zlib(&made.file[*at as usize..][..piece.stored as usize], &mut out).unwrap(), out.len());
            assert!(out == *says);
        }
    }
}

/// Neither what is no list, nor one that is locked, nor one whose numbers do not fit each other.
#[test]
fn what_does_not_add_up_is_not_believed() {
    let made = made(0);
    let end = made.file.len() as u64;
    assert!(Head::of(&made.file[..HEAD - 1]).is_none() && Head::of(&made.file[16..]).is_none());
    let head = Head::of(&made.list).unwrap();
    let locked: Vec<u8> = made.list.iter().enumerate().map(|(i, byte)| if i < HEAD { *byte } else { byte ^ 0x5A }).collect();
    assert!(Table::of(&locked, head).is_err());
    assert!(Table::of(&made.list[..head.bytes - 8], head).is_err());
    let things = |list: &[u8], end: u64| Table::of(list, head).unwrap().things(0, end);
    assert!(things(&made.list, end).is_ok() && things(&made.list, end - 17).is_err(), "the last one lies behind the end of the file");
    // One bit of one word: that piece has another length, and the thing it is of does not end where it should.
    let mut other = made.list.clone();
    other[made.words + 8 + 4] ^= 1;
    assert!(things(&other, end).unwrap_err().contains("not as long as it is"));
}

fn plain_read(file: &'static File, at: usize, to: &[u8]) -> Read {
    Read { from: Source::File(file, at as u64), stored: to.len() as u32, packing: Packing::None, to: to.as_ptr() as usize, bytes: to.len() as u32, kept: None }
}

fn at_once(watch: &Watch) {
    lock(&watch.seen).values_mut().for_each(|list| list.due = Instant::now());
}

/// The game reads a list as it is on the drive and unlocks it where it lies; and somebody else's bytes of the same file are no list.
#[test]
fn a_list_is_taken_from_where_the_game_read_it_to() {
    let folder = Folder::new("archives-memory");
    let made = made(4096);
    let file = folder.file("a.rpf", &made.file).file();
    let watch = Watch::new();
    let head = made.list[..HEAD].to_vec();
    let mut rest: Vec<u8> = made.list[HEAD..].iter().map(|byte| byte ^ 0x5A).collect();
    let beside = vec![1; 500];
    let reads = |watch: &Watch, rest: &[u8]| {
        for (at, some) in [(4096, &head[..]), (4096 + HEAD, rest), (4096 + made.list.len() + 100, &beside), (0, &beside)] {
            watch.was_read(&plain_read(file, at, some), some);
        }
    };
    reads(&watch, &rest);
    assert!(lock(&watch.seen).is_empty(), "nobody has asked for it");
    watch.on.store(true, Relaxed);
    reads(&watch, &rest);
    assert_eq!(lock(&watch.seen).values().map(|list| list.parts.len()).collect::<Vec<_>>(), [2]);
    let kept = folder.0.join(FOLDER);
    let mut hand = Hand::new(&kept).unwrap();
    // (Not before the game had a moment for it, and again later if it had not.)
    hand.turn(&watch);
    assert_eq!((hand.to.known.len(), lock(&watch.seen).len()), (0, 1));
    at_once(&watch);
    hand.turn(&watch);
    assert_eq!((hand.to.known.len(), lock(&watch.seen).len()), (0, 1), "it is locked still");
    rest.copy_from_slice(&made.list[HEAD..]);
    at_once(&watch);
    hand.turn(&watch);
    assert_eq!((hand.to.known.len(), lock(&watch.seen).len()), (1, 0));
    let (all, whole) = lists(&folder.0);
    assert!(whole && all.len() == 1);
    assert_eq!((&*all[0].name, all[0].bytes, all[0].time), ("a.rpf", file.bytes, file.time));
    let pieces: Vec<Piece> = all[0].pieces.iter().map(|one| Piece { stored: one.stored(), step: one.step(), bytes: one.bytes(), packed: one.packed() }).collect();
    is_right(&all[0].things, &pieces, &made);
    // Read once more, and at the next start: it is there.
    reads(&watch, &rest);
    at_once(&watch);
    let end = hand.to.end;
    hand.turn(&watch);
    assert_eq!((hand.to.end, lock(&watch.seen).len()), (end, 0));
    drop(hand);
    assert_eq!(Hand::new(&kept).unwrap().to.known.len(), 1);
}

/// One read brings what is before an archive, its list and what is in it; and something with a list's letters is told of when it is none.
#[test]
fn a_list_within_a_read_is_seen_too() {
    let folder = Folder::new("archives-within");
    let made = made(8192);
    let mut all = made.file.clone();
    all[4096..4100].copy_from_slice(&LETTERS);
    let file = folder.file("a.rpf", &all).file();
    let watch = Watch::new();
    watch.on.store(true, Relaxed);
    watch.was_read(&plain_read(file, 0, &all), &all);
    assert_eq!(lock(&watch.seen).values().map(|list| (list.base, list.parts.len())).collect::<Vec<_>>(), [(8192, 1)]);
    let line = watch.notes.line();
    assert!(line.contains("1 plain reads") && line.contains("1 lists began there, 1 of these not at a read's beginning; 1 began like one and are none: ") && line.contains(r"g:\a.rpf at 0x1000: "), "{line}");
    at_once(&watch);
    let mut hand = Hand::new(&folder.0.join(FOLDER)).unwrap();
    hand.turn(&watch);
    assert_eq!((hand.to.known.len(), lists(&folder.0).0[0].things.len()), (1, 3));
}

/// An archive in an archive whose list never came by: the outer list says where it lies, and the words of its own things where its list is.
#[test]
fn an_archive_in_an_archive_is_found_by_the_outer_list() {
    let folder = Folder::new("archives-inner");
    let within = made(0);
    // (The outer one has nothing but the inner one, as a plain file without pieces. How long its list is does not go by the place.)
    let outer = |place: usize| {
        let (mut outer, _) = list(&[(Is::Plain, place as u64, Vec::new())]);
        let row = (HEAD + 4 * KIND + 3).next_multiple_of(8) + 24;
        outer[row + 8..row + 16].copy_from_slice(&(within.file.len().next_multiple_of(16) as u64 / 16).to_le_bytes());
        outer
    };
    let place = outer(0).len().next_multiple_of(4096);
    let outer = outer(place);
    let mut all = outer.clone();
    all.resize(place, 0);
    all.extend_from_slice(&within.file);
    // (On the drive it is locked.)
    all[place + HEAD..place + within.list.len()].iter_mut().for_each(|byte| *byte ^= 0x5A);
    all.resize(all.len().next_multiple_of(16), 0);
    let file = folder.file("a.rpf", &all).file();
    let watch = Watch::new();
    watch.on.store(true, Relaxed);
    watch.was_read(&plain_read(file, 0, &outer), &outer);
    let mut hand = Hand::new(&folder.0.join(FOLDER)).unwrap();
    at_once(&watch);
    hand.turn(&watch);
    assert_eq!(lock(&watch.seen).values().map(|list| (list.base, list.parts.len())).collect::<Vec<_>>(), [(place as u64, 0)]);
    at_once(&watch);
    hand.turn(&watch);
    assert_eq!((hand.to.known.len(), lock(&watch.seen).len()), (1, 1), "there is no trace of it yet, and it is not given up");
    let list = within.list.chunks_exact(8).map(|one| long(one, 0));
    let elsewhere: Vec<u64> = std::iter::repeat_n(7, 900).chain(list).chain(std::iter::repeat_n(9, 900)).collect();
    watch.asks(file, place as u64 + within.things[0][0].0, &elsewhere[900 + within.words / 8..][..4], 2);
    at_once(&watch);
    hand.turn(&watch);
    let (all, _) = lists(&folder.0);
    assert_eq!(all.iter().map(|list| list.things.len()).collect::<Vec<_>>(), [0, 3]);
    assert_eq!(all[1].things[0].place, place as u64 + within.things[0][0].0);
}

/// Two archives in one file, both unlocked elsewhere: each is found by the words of its own things, whichever was asked for last.
#[test]
fn the_words_of_another_archive_do_not_count() {
    let folder = Folder::new("archives-two");
    let [one, two] = [0, 4096].map(made);
    let far = one.file.len().next_multiple_of(16);
    let mut all = one.file.clone();
    all.resize(far, 0);
    all.extend_from_slice(&two.file);
    let file = folder.file("a.rpf", &all).file();
    let locked = |made: &Made| made.list.iter().enumerate().map(|(i, byte)| if i < HEAD { *byte } else { byte ^ 0x5A }).collect::<Vec<u8>>();
    let watch = Watch::new();
    watch.on.store(true, Relaxed);
    let both = [(0, locked(&one)), (far + 4096, locked(&two))];
    both.iter().for_each(|(at, list)| watch.was_read(&plain_read(file, *at, list), list));
    let elsewhere = [&one, &two].map(|made| -> Vec<u64> {
        let list = made.list.chunks_exact(8).map(|one| long(one, 0));
        std::iter::repeat_n(7, 900).chain(list).chain(std::iter::repeat_n(9, 900)).collect()
    });
    for (i, made) in [(0, &one), (1, &two)] {
        watch.asks(file, [0, far as u64][i] + made.things[0][0].0, &elsewhere[i][900 + made.words / 8..][..4], 2);
    }
    let mut hand = Hand::new(&folder.0.join(FOLDER)).unwrap();
    at_once(&watch);
    hand.turn(&watch);
    let (all, _) = lists(&folder.0);
    assert_eq!(all.iter().map(|list| (list.things.len(), list.things[0].place)).collect::<Vec<_>>(), [(3, one.things[0][0].0), (3, far as u64 + two.things[0][0].0)]);
}

/// It unlocks a list elsewhere: there it is found round the words the game asks with.
#[test]
fn a_list_elsewhere_is_found_by_its_words() {
    let folder = Folder::new("archives-words");
    let made = made(0);
    let file = folder.file("a.rpf", &made.file).file();
    let locked: Vec<u8> = made.list.iter().enumerate().map(|(i, byte)| if i < HEAD { *byte } else { byte ^ 0x5A }).collect();
    let watch = Watch::new();
    watch.on.store(true, Relaxed);
    watch.was_read(&plain_read(file, 0, &locked), &locked);
    // (Without its beginning, which nobody needs any more.)
    let mut there = vec![7u64; 700];
    there.extend(made.list.chunks_exact(8).enumerate().map(|(i, one)| if i < HEAD / 8 { 0 } else { long(one, 0) }));
    there.extend([9; 50]);
    let words = &there[700 + made.words / 8..][..4];
    let mut hand = Hand::new(&folder.0.join(FOLDER)).unwrap();
    at_once(&watch);
    hand.turn(&watch);
    assert_eq!(hand.to.known.len(), 0, "nobody has asked for anything of it");
    // (One word by itself says nothing of where the list is.)
    let places = [0, 1, 2].map(|i| made.things[0][i].0);
    watch.asks(file, places[0], &words[..1], 2);
    assert!(lock(&watch.words).is_empty());
    watch.asks(file, places[0], words, 2);
    at_once(&watch);
    hand.turn(&watch);
    assert_eq!((hand.to.known.len(), hand.asked), (1, [0; 3]), "asked for before there was a list");
    // From now on what the game asks for is held against it: a thing from its beginning, only its third piece, and something that is on no list.
    for (at, words) in [(places[0], words), (places[0], words), (places[2], &words[2..3]), (16, words)] {
        watch.asks(file, at, words, 2);
    }
    hand.turn(&watch);
    assert_eq!((hand.asked, hand.kinds.clone()), ([2, 1, 1], BTreeMap::from([(2, [3, 3 * (0x2_0000 + 0x2A40)])])));
    assert!(hand.line().contains("asked 4 times: 2 with the same numbers, 1 at another piece of a thing, 1 where no list has anything;"), "{}", hand.line());
    let (all, _) = lists(&folder.0);
    assert_eq!((all[0].things.len(), all[0].things[0].place), (3, made.things[0][0].0));
}

/// Memory that is not there is no end of the game.
#[test]
fn what_is_gone_is_not_read() {
    let mut out = [0; 64];
    assert!(!copy(0x1_0000 - 64, &mut out));
    let there = [5; 64];
    assert!(copy(there.as_ptr() as usize, &mut out) && out == there);
}

/// The marked page at the end of a thread's stack keeps its mark.
#[test]
fn the_end_of_a_stack_is_not_touched() {
    use windows_sys::Win32::System::Memory::{MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
    let mut out = [0; 64];
    // SAFETY: two pages of our own, the second one marked; only `copy` looks at them, and they go again.
    unsafe {
        let base = VirtualAlloc(std::ptr::null(), 8192, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) as usize;
        assert_ne!(base, 0);
        assert!(!VirtualAlloc((base + 4096) as *const _, 4096, MEM_COMMIT, PAGE_READWRITE | PAGE_GUARD).is_null());
        (base as *mut u8).write_volatile(7);
        assert!(is_in_use(base, 4096) && copy(base, &mut out) && out[0] == 7);
        assert!(!is_in_use(base, 4097) && !is_in_use(base + 4096, 1));
        assert!(!copy(base + 4096, &mut out) && !copy(base + 4096 - 32, &mut out));
        let mut said: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
        assert_ne!(VirtualQuery((base + 4096) as *const _, &mut said, size_of::<MEMORY_BASIC_INFORMATION>()), 0);
        assert_ne!(said.Protect & PAGE_GUARD, 0);
        assert_ne!(VirtualFree(base as *mut _, 0, MEM_RELEASE), 0);
    }
}

/// What was not written whole is cut off, and what was changed is not believed.
#[test]
fn what_is_written_down_is_whole_or_not_there() {
    let folder = Folder::new("archives-lists");
    let made = made(0);
    let [one, two] = ["one.rpf", "two.rpf"].map(|name| folder.file(name, &made.file).file());
    let (things, pieces) = Table::of(&made.list, Head::of(&made.list).unwrap()).unwrap().things(0, made.file.len() as u64).unwrap();
    let kept = folder.0.join(FOLDER);
    let mut to = Lists::open(&kept).unwrap();
    to.add(one, 0, &things, &pieces).unwrap();
    let first = to.end;
    to.add(two, 0, &things, &pieces).unwrap();
    drop(to);
    let names = |all: &[List]| all.iter().map(|list| list.name.clone()).collect::<Vec<_>>();
    let (all, whole) = lists(&folder.0);
    assert_eq!((names(&all), whole), (vec!["one.rpf".to_owned(), "two.rpf".to_owned()], true));
    let path = kept.join(FILE);
    let all = std::fs::read(&path).unwrap();
    std::fs::write(&path, &all[..all.len() - 1]).unwrap();
    assert_eq!((names(&lists(&folder.0).0), lists(&folder.0).1), (vec!["one.rpf".to_owned()], false));
    let to = Lists::open(&kept).unwrap();
    assert!(to.end == first && to.known.len() == 1);
    drop(to);
    let mut other = all.clone();
    other[first as usize + RECORD_HEAD + 40] ^= 1;
    std::fs::write(&path, &other).unwrap();
    assert_eq!((names(&lists(&folder.0).0), lists(&folder.0).1), (vec!["one.rpf".to_owned()], false));
    forget(&folder.0).unwrap();
    assert!(lists(&folder.0).0.is_empty() && lists(&folder.0).1);
}

/// A full-length record with a damaged body (as after a power loss mid-write) is cut off by `Lists::open`, and a second writer or `forget` cannot race the open handle.
#[test]
fn lists_open_truncates_corrupt_crc_tail_and_blocks_second_writer() {
    let folder = Folder::new("archives-lists-crc-lock");
    let made = made(0);
    let [one, two] = ["one.rpf", "two.rpf"].map(|name| folder.file(name, &made.file).file());
    let (things, pieces) = Table::of(&made.list, Head::of(&made.list).unwrap()).unwrap().things(0, made.file.len() as u64).unwrap();
    let kept = folder.0.join(FOLDER);
    let mut to = Lists::open(&kept).unwrap();
    to.add(one, 0, &things, &pieces).unwrap();
    let first = to.end;
    to.add(two, 0, &things, &pieces).unwrap();
    // While held open, a second writer and `forget` are refused, while read-only `lists()` still works.
    assert!(Lists::open(&kept).is_err());
    assert!(forget(&folder.0).is_err());
    assert_eq!(lists(&folder.0).0.len(), 2);
    drop(to);
    // Flip a byte in the second record's body: `Lists::open` truncates it instead of keeping it in `known`.
    let path = kept.join(FILE);
    let mut other = std::fs::read(&path).unwrap();
    other[first as usize + RECORD_HEAD + 16] ^= 0xFF;
    std::fs::write(&path, &other).unwrap();
    let to = Lists::open(&kept).unwrap();
    assert_eq!((to.end, to.known.len()), (first, 1));
    drop(to);
    let (all, whole) = lists(&folder.0);
    assert!(whole && all.len() == 1 && all[0].name == "one.rpf");
}

/// Two spellings of one archive map to the same normalized name and record number, while mod/non-game archives are rejected.
#[test]
fn archive_names_normalize_and_reject_mods_or_other_drives() {
    assert_eq!(plain(r"g:\data\.\levels\..\a.rpf"), r"data\a.rpf");
    assert_eq!(plain(r"xg:\\Data/a.RPF"), r"data\a.rpf");
    assert_eq!(plain(r"g:a.rpf"), "a.rpf");
    let folder = Folder::new("archives-two-names");
    let made = made(0);
    let path = folder.0.join("a.rpf");
    std::fs::write(&path, &made.file).unwrap();
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let first = File::open(&wide, r"g:\data\a.rpf").unwrap();
    let alias = File::open(&wide, r"xg:/Data/./sub/../a.RPF").unwrap();
    let modded = File::open(&wide, r"g:\mods\a.rpf").unwrap();
    let temp = File::open(&wide, r"t:\a.rpf").unwrap();
    assert!(is_archive(&first) && is_archive(&alias) && !is_archive(&modded) && !is_archive(&temp));
    assert_eq!(number(&first, 0), number(&alias, 0));
}
