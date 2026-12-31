use std::fs::OpenOptions;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

use zlib_rs::crc32::crc32;

use super::super::super::files::File;
use super::super::super::files::tests::{Folder, bytes, stream};
use super::super::super::reads::{Packing, Read, Source};
use super::super::super::store::write_at;
use super::super::packed::Packer;
use super::super::{
    Entry, Form, HEAD, Kept, LEAST, PARTS, Prepared, Reader, UNIT, UNITS, Writer, id, index_as, index_of, name_of, numbers, sealed, start, takes, wide,
};
use super::{id_of, lay, piece, there, writer};

/// A changed byte at the very start or end of a piece is caught; padding behind it in the same unit is not part of it.
#[test]
fn a_changed_byte_at_the_ends_of_a_piece_is_caught() {
    let folder = Folder::new("prepared-ends-byte");
    let mut to = writer(&folder);
    lay(&mut to, 0..3);
    to.seal().unwrap();
    drop(to);
    let from = Reader::open(&folder.0).unwrap();
    let entry = *from.index.find(id_of(1)).unwrap();
    let want = piece(1);
    let data = OpenOptions::new().write(true).open(name_of(&folder.0, 0, "bin")).unwrap();
    for offset in [0usize, want.len() / 2, want.len() - 1] {
        let at = entry.at() + offset as u64;
        write_at(&data, &[want[offset] ^ 1], at).unwrap();
        assert!(there(&from, 0) && !there(&from, 1) && there(&from, 2), "offset {offset}");
        write_at(&data, &[want[offset]], at).unwrap();
    }
    assert!(there(&from, 1));
    assert!(want.len() < takes(want.len() as u32) as usize);
    write_at(&data, &[0xFF], entry.at() + want.len() as u64).unwrap();
    assert!(there(&from, 0) && there(&from, 1) && there(&from, 2));
}

/// A part whose data or index is cut to nothing, cut inside its header, or missing altogether is skipped while other parts stay good, and the next writer repairs it.
#[test]
fn a_cut_or_missing_part_file_is_ignored_and_repaired() {
    let folder = Folder::new("prepared-cut");
    let fill = || {
        let mut to = writer(&folder);
        for i in 0..30 {
            if !to.has(id_of(i)) {
                lay(&mut to, i..i + 1);
            }
        }
        to.seal().unwrap();
        numbers(&folder.0).unwrap()
    };
    let how_many = || (0..30).filter(|&i| there(&Reader::open(&folder.0).unwrap(), i)).count();
    let parts = fill();
    assert!(parts.len() >= 3 && how_many() == 30);
    let idx_path = name_of(&folder.0, 1, "idx");
    let bin_path = name_of(&folder.0, 1, "bin");
    let idx = std::fs::read(&idx_path).unwrap();
    let bin = std::fs::read(&bin_path).unwrap();
    let restore = || {
        std::fs::write(&idx_path, &idx).unwrap();
        std::fs::write(&bin_path, &bin).unwrap();
        assert_eq!(how_many(), 30);
    };
    for len in [0usize, UNIT as usize] {
        std::fs::write(&bin_path, &bin[..len]).unwrap();
        assert!((10..30).contains(&how_many()), "bin len {len}");
        restore();
    }
    std::fs::remove_file(&bin_path).unwrap();
    assert!((10..30).contains(&how_many()), "missing bin");
    restore();
    for len in [0usize, HEAD - 1] {
        std::fs::write(&idx_path, &idx[..len]).unwrap();
        assert!((10..30).contains(&how_many()), "idx len {len}");
        restore();
    }
    std::fs::remove_file(&idx_path).unwrap();
    assert!((10..30).contains(&how_many()), "missing idx");
    fill();
    assert_eq!(how_many(), 30);
}

/// A part whose index somebody holds for himself is left out, and the others are there.
#[test]
fn one_part_that_cannot_be_read_leaves_the_others() {
    let folder = Folder::new("prepared-held");
    let mut to = writer(&folder);
    lay(&mut to, 0..30);
    to.seal().unwrap();
    drop(to);
    let how_many = || {
        let from = Reader::open(&folder.0).unwrap();
        (0..30).filter(|&i| there(&from, i)).count()
    };
    let held = OpenOptions::new().read(true).share_mode(0).open(name_of(&folder.0, 1, "idx")).unwrap();
    assert!((10..30).contains(&how_many()));
    drop(held);
    assert_eq!(how_many(), 30);
}

/// When every number a part may have is taken (`PARTS`), `lay` returns `StorageFull` and everything already sealed stays intact. While one is free, whichever it
/// is, the store is not full, though its last number is taken.
#[test]
fn running_out_of_parts_returns_storage_full_and_keeps_what_was_sealed() {
    const FREE: u32 = 7;
    let folder = Folder::new("prepared-full");
    // (Room for one piece in each part, and not for a second.)
    let payload = |i: u32| bytes(128, 2 * i);
    let units = 4u32;
    for part in (0..PARTS).filter(|&part| part != FREE) {
        let says = payload(part);
        let mut data = vec![0u8; units as usize * UNIT as usize];
        data[..48].copy_from_slice(&start());
        data[UNIT as usize..UNIT as usize + says.len()].copy_from_slice(&says);
        std::fs::write(name_of(&folder.0, part, "bin"), &data).unwrap();
        let entry = Entry { id: id_of(part), sum: crc32(0, &says), place: (part << UNITS) | 1, bytes: says.len() as u32 };
        std::fs::write(name_of(&folder.0, part, "idx"), index_of(&[entry], units)).unwrap();
    }
    let mut to = Writer::open_with(&folder.0, u64::from(units) * UNIT, false).unwrap();
    assert!(to.pieces() == u64::from(PARTS) - 1 && to.has(id_of(PARTS - 1)));
    assert!(to.lay(id_of(PARTS), &payload(PARTS)).unwrap());
    let err = to.lay(id_of(PARTS + 1), &payload(PARTS + 1)).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::StorageFull);
    assert!(!to.has(id_of(PARTS + 1)));
    drop(to);
    assert_eq!(numbers(&folder.0).unwrap(), (0..PARTS).collect::<Vec<_>>());
    let from = Reader::open(&folder.0).unwrap();
    assert_eq!(from.index.find(id_of(PARTS)).unwrap().part(), FREE);
    for i in (0..=PARTS).filter(|&i| i != FREE) {
        let mut out = vec![0u8; 128];
        assert_eq!(from.get(id_of(i), &mut out), Some(out.len()), "{i}");
        assert_eq!(out, payload(i), "{i}");
    }
}

/// What the mods of the tests below have done by now.
static HAND_IN: [AtomicBool; 3] = [const { AtomicBool::new(false) }; 3];

/// A pool and an archive of the game's, each with one packed piece, and reads of these.
fn pool_and_archive(folder: &Folder, to: usize) -> [(Read, Vec<u8>); 2] {
    [("a.ttpf", r"g:\data\ttdb\a.ttpf"), ("city.rpf", r"g:\data\levels\city.rpf")].map(|(there, name)| {
        let (path, says) = (folder.0.join(there), bytes(LEAST + 512, name.len() as u32));
        let packed = stream(&says);
        std::fs::write(&path, &packed).unwrap();
        let file: &'static File = Box::leak(Box::new(File::open(&wide(&path), name).unwrap()));
        (Read { from: Source::File(file, 0), stored: packed.len() as u32, packing: Packing::Stream, to, bytes: says.len() as u32, kept: None }, says)
    })
}

/// Lays both in, as a start without mods does.
fn prepared_for(folder: &Folder, both: &[(Read, Vec<u8>); 2]) -> std::path::PathBuf {
    let kept = folder.0.join("kept");
    let mut to = Writer::open(&kept).unwrap();
    for (read, says) in both {
        let Source::File(file, at) = read.from else { unreachable!() };
        assert!(to.lay(id(file, at, read.stored, read.bytes, read.packing).unwrap(), says).unwrap());
    }
    to.seal().unwrap();
    kept
}

/// A mod that changes what is read goes before everything prepared, of pools and archives, whenever it comes: before the index is read, behind it, and between the moment
/// a read is told of its piece and the one in which it is done. And nothing that it may have changed is laid in.
#[test]
fn a_mod_in_the_reads_goes_first_whenever_it_comes() {
    let folder = Folder::new("prepared-mods-order");
    let mut place = [0u8; 8];
    let both = pool_and_archive(&folder, place.as_mut_ptr() as usize);
    let kept = prepared_for(&folder, &both);
    let new = |mods: fn() -> bool, fills| Prepared::new(kept.clone(), fills).with_rpf().with_mods(mods);
    let has = |ours: &Prepared| both.each_ref().map(|(read, _)| ours.look(read).is_some());

    // There before the index was read.
    HAND_IN[0].store(true, Relaxed);
    let early = new(|| HAND_IN[0].load(Relaxed), 0);
    assert_eq!(has(&early), [false; 2]);
    drop(early.begin());
    assert_eq!(has(&early), [false; 2]);

    // Behind it, while reads that were told of their pieces wait for their turn.
    let late = new(|| HAND_IN[1].load(Relaxed), 0);
    drop(late.begin());
    let told = both.each_ref().map(|(read, _)| late.look(read).unwrap());
    assert!(told.iter().all(|kept| !late.is_off_for(kept)));
    HAND_IN[1].store(true, Relaxed);
    assert!(told.iter().all(|kept| late.is_off_for(kept)));
    assert_eq!(has(&late), [false; 2]);
    // (It may take its hand out again. What it has shown the game by then nobody knows.)
    HAND_IN[1].store(false, Relaxed);
    assert!(has(&late) == [false; 2] && told.iter().all(|kept| late.is_off_for(kept)));

    // While the game lays in what it unpacks: nothing of a mod's comes to the store, and the next start without mods finds what there was.
    let store = folder.0.join("filled");
    let fills = Prepared::new(store.clone(), 1 << 20).with_rpf().with_mods(|| HAND_IN[2].load(Relaxed));
    let mut hand = fills.begin();
    let changed = bytes(LEAST + 512, 1234);
    fills.keep(&both[0].0, &both[0].1, Some(Duration::from_micros(250)));
    fills.turn(&mut hand, Duration::ZERO);
    HAND_IN[2].store(true, Relaxed);
    for (read, _) in &both {
        fills.keep(read, &changed, Some(Duration::from_micros(250)));
    }
    fills.turn(&mut hand, Duration::ZERO);
    assert_eq!(fills.laid_count(), 1);
    hand.seal_now();
    drop(hand);
    let next = Prepared::new(store, 0).with_rpf();
    drop(next.begin());
    assert_eq!(has(&next), [true, false]);
    let piece = next.look(&both[0].0).unwrap();
    let mut out = vec![0; piece.bytes as usize];
    piece.file.read_once(piece.at, &mut out).unwrap();
    assert!(piece.is(&out) && out == both[0].1);
}

/// A pool that a mod shows the game through the storage service, a file of a mod's in the place of the game's, and what a mod has in memory: nothing prepared stands for
/// any of these, whichever came first.
#[test]
fn what_a_mod_shows_is_never_taken_for_the_games_own() {
    let folder = Folder::new("prepared-mods-kinds");
    let mut place = [0u8; 8];
    let both = pool_and_archive(&folder, place.as_mut_ptr() as usize);
    let kept = prepared_for(&folder, &both);
    let ours = Prepared::new(kept, 1 << 20).with_rpf();
    let mut hand = ours.begin();
    for (i, (read, says)) in both.iter().enumerate() {
        assert!(ours.look(read).is_some());
        let Source::File(own, _) = read.from else { unreachable!() };
        let path = folder.0.join(["a.ttpf", "city.rpf"][i]);
        // Through the storage service: the same file, by the same name.
        let mut through = File::open(&wide(&path), &own.name).unwrap();
        assert_eq!((through.bytes, through.time), (own.bytes, own.time));
        through.others = true;
        // In its place, a byte longer than it was. (The one that is open stays what it was.)
        let theirs = folder.0.join("theirs");
        std::fs::write(&theirs, [&stream(&bytes(LEAST + 512, 77))[..], &[0]].concat()).unwrap();
        let instead = File::open(&wide(&theirs), &own.name).unwrap();
        for file in [through, instead] {
            let read = Read { from: Source::File(Box::leak(Box::new(file)), 0), ..*read };
            assert!(ours.look(&read).is_none(), "{i}");
        }
        let memory = Read { from: Source::Memory(says.as_ptr() as usize), ..*read };
        assert!(ours.look(&memory).is_none());
        ours.keep(&memory, says, Some(Duration::from_micros(250)));
        // The game's own, beside them, is there as before.
        assert!(ours.look(read).is_some());
    }
    ours.turn(&mut hand, Duration::ZERO);
    assert_eq!(ours.laid_count(), 0);
}

/// Of a packed piece both lengths and the sum are looked at: that of the index, which is another one here though the index is whole, and that at its beginning. A part that is cut is not there.
#[test]
fn a_packed_piece_with_a_false_length_is_not_given_out() {
    let folder = Folder::new("prepared-packed-false");
    let own = Form::Packed.folder(&folder.0);
    let says = bytes(300, 5).repeat(20);
    let sum = crc32(0, &says);
    let mut to = Writer::open_as(&own, Form::Packed).unwrap();
    assert!(to.lay_sum(id_of(0), &Packer::default().pack(&says).unwrap(), sum).unwrap());
    to.seal().unwrap();
    drop(to);
    let (entries, units) = sealed(&own, 0, Form::Packed).unwrap().unwrap();
    let entry = entries[0];
    let get = || {
        let mut out = vec![0; says.len() + 50];
        let n = Reader::open_as(&own, Form::Packed).unwrap().get(id_of(0), &mut out)?;
        assert!(out[..n] == says[..]);
        Some(n)
    };
    assert_eq!(get(), Some(says.len()));
    let index = name_of(&own, 0, "idx");
    let good = std::fs::read(&index).unwrap();
    for (bytes, sum) in [(0, sum), (1, sum), (7, sum), (8, sum), (9, sum), (entry.bytes - 1, sum), (entry.bytes + 1, sum), (entry.bytes + 64, sum), (u32::MAX, sum), (entry.bytes, !sum)] {
        std::fs::write(&index, index_as(Form::Packed, &[Entry { bytes, sum, ..entry }], units)).unwrap();
        assert_eq!(get(), None, "{bytes}");
    }
    std::fs::write(&index, &good).unwrap();
    assert_eq!(get(), Some(says.len()));

    // One read has room for so many bytes: what has more in the store than its head besides cannot be for it, and no memory is taken for it.
    let from: &'static Reader = Box::leak(Box::new(Reader::open_as(&own, Form::Packed).unwrap()));
    let (file, entry) = from.find(id_of(0)).unwrap();
    let kept = |bytes: u32| Kept::of_packed(file, Entry { bytes, ..entry }, true, 6000);
    assert!([9, 6000, 6008].iter().all(|&bytes| kept(bytes).is_some_and(|kept| (kept.stored, kept.bytes) == (bytes, 6000))));
    assert!([0, 8, 6009, u32::MAX].iter().all(|&bytes| kept(bytes).is_none()));

    // (The reader above holds no lock that would keep others from writing, so the part can be cut.)
    OpenOptions::new().write(true).open(name_of(&own, 0, "bin")).unwrap().set_len(takes(64) + 32).unwrap();
    assert_eq!(get(), None);
    let mut out = vec![0; says.len()];
    assert_eq!(from.get(id_of(0), &mut out), None);
}
