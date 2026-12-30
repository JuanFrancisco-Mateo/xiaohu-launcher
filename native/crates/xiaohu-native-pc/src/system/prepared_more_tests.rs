use std::fs::OpenOptions;
use std::io;

use zlib_rs::crc32::crc32;

use super::super::super::files::tests::{Folder, bytes};
use super::super::super::store::write_at;
use super::super::{Entry, HEAD, PARTS, Reader, UNIT, UNITS, Writer, index_of, name_of, numbers, start, takes};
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

/// When no more parts may be opened (`PARTS`), `lay` returns `StorageFull` and everything already sealed stays intact.
#[test]
fn running_out_of_parts_returns_storage_full_and_keeps_what_was_sealed() {
    let folder = Folder::new("prepared-full");
    let last = PARTS - 1;
    let payload = bytes(128, 7);
    let units = 4u32;
    let mut data = vec![0u8; units as usize * UNIT as usize];
    data[..48].copy_from_slice(&start());
    data[UNIT as usize..UNIT as usize + payload.len()].copy_from_slice(&payload);
    std::fs::write(name_of(&folder.0, last, "bin"), &data).unwrap();
    let entry = Entry { id: id_of(0), sum: crc32(0, &payload), place: (last << UNITS) | 1, bytes: payload.len() as u32 };
    std::fs::write(name_of(&folder.0, last, "idx"), index_of(&[entry], units)).unwrap();
    let mut to = Writer::open_with(&folder.0, u64::from(units) * UNIT, false).unwrap();
    assert!(to.pieces() == 1 && to.has(id_of(0)));
    let err = to.lay(id_of(1), &payload).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::StorageFull);
    drop(to);
    let from = Reader::open(&folder.0).unwrap();
    let mut out = vec![0u8; payload.len()];
    assert_eq!(from.get(id_of(0), &mut out), Some(payload.len()));
    assert_eq!(out, payload);
}
