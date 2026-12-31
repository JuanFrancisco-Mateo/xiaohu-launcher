use super::super::files::tests::{Folder, bytes};
use super::super::prepared::{self, Form, Id, Reader, There, Writer};
use super::*;

/// What piece `i` says: every third one cannot be packed.
fn piece(i: usize) -> Vec<u8> {
    let n = 900 + i * 4100;
    if i.is_multiple_of(3) { bytes(n, i as u32) } else { bytes(200 + i, i as u32).into_iter().cycle().take(n).collect() }
}

/// Each piece comes back to the byte, and what is behind it in its place is left alone. One that cannot be packed takes no more than its head besides.
#[test]
fn a_piece_comes_back() {
    let mut packer = Packer::default();
    for i in 0..30 {
        let says = piece(i);
        let (stored, sum) = (packer.pack(&says).unwrap(), crc32(0, &says));
        let is_plain = stored[..4] == PLAIN;
        assert_eq!(is_plain, i.is_multiple_of(3), "{i}");
        assert!(if is_plain { stored.len() == says.len() + HEAD } else { stored.len() < says.len() / 2 }, "{i}: {} of {}", stored.len(), says.len());
        let mut out = vec![9; says.len() + 3];
        assert_eq!(unpack(&stored, &mut out, sum), Some(says.len()), "{i}");
        assert!(out[..says.len()] == says[..] && out[says.len()..] == [9; 3], "{i}");
        assert_eq!(unpack(&stored, &mut out[..says.len() - 1], sum), None, "there is no room for it");
        assert_eq!(unpack(&stored, &mut out, sum ^ 1), None, "these are other bytes than were laid in");
    }
    assert_eq!(packer.pack(&[]), None);
}

/// Cut anywhere, or with something behind it: nothing. With any byte of it changed: nothing, or what was laid in to the byte (where a thing comes again and again, a copy from further
/// back is the same one).
#[test]
fn what_is_no_whole_piece_gives_nothing() {
    for i in [1, 3] {
        let says = piece(i);
        let (good, sum) = (Packer::default().pack(&says).unwrap(), crc32(0, &says));
        let mut out = vec![0; says.len() + 500];
        for n in (0..good.len()).step_by(if i == 1 { 1 } else { 37 }).chain([good.len() - 1]) {
            assert_eq!(unpack(&good[..n], &mut out, sum), None, "{i}: cut at {n}");
        }
        for more in [&[0][..], &[0; 2], &[0; 3], &[255; 64]] {
            assert_eq!(unpack(&[&good[..], more].concat(), &mut out, sum), None, "{i}: {} more", more.len());
        }
        for at in (0..good.len()).step_by(if i == 1 { 1 } else { 37 }).chain(0..HEAD) {
            for change in [1, 0x10, 0x80, 0xFF] {
                let mut bad = good.clone();
                bad[at] ^= change;
                match unpack(&bad, &mut out, sum) {
                    None => {}
                    Some(n) => assert!(at >= HEAD && out[..n] == says[..], "{i}: {change:#x} at {at}"),
                }
            }
        }
    }
}

/// Made by somebody who means harm: whatever length one says, nothing is written behind its place, and nobody takes memory for it.
#[test]
fn a_length_is_looked_at_before_it_is_believed() {
    let head = |letters: [u8; 4], long: u32| [letters, long.to_le_bytes()].concat();
    let endless = [&[0xFF][..], &[255; 5000], &[1]].concat();
    for letters in [PLAIN, QUICK, *b"XPK2", *b"part"] {
        for long in [0, 1, 15, 16, 17, 100, 101, 5000, u32::MAX] {
            for body in [&[][..], &[0], &[0x10, 7], &[0x10, 7, 0, 0, 0], &[0x10, 7, 2, 0, 0x50, 1, 2, 3, 4, 5], &[0xF0, 255, 255, 255], &endless, &[0x1F, 7, 1, 0, 255, 255, 255]] {
                let mut out = [9; 116];
                // (None of them has the sum of what is said to be in it.)
                assert_eq!(unpack(&[&head(letters, long)[..], body].concat(), &mut out[..100], 0x1234_5678), None, "{letters:?}, {long}, {} bytes", body.len());
                assert_eq!(out[100..], [9; 16], "{letters:?}, {long}, {} bytes", body.len());
            }
        }
    }
    // What is right but for the letters is of a way nobody here knows.
    let good = Packer::default().pack(&[7; 100]).unwrap();
    let mut other = good.clone();
    other[3] = b'2';
    let mut out = [0; 100];
    assert_eq!([&good, &other].map(|stored| unpack(stored, &mut out, crc32(0, &[7; 100]))), [Some(100), None]);
}

#[test]
fn a_guess_is_never_more_than_as_it_is() {
    assert_eq!(guess(1000, 4000), 1375 + 8);
    assert_eq!(guess(3900, 4000), 4000 + 8);
    assert_eq!(guess(u32::MAX, u32::MAX), u32::MAX);
}

/// A version that knows only the first kind sees nothing of the other in the same folder. If somebody lays its files beside the first ones all the same they are "old" there, and void; and so
/// it is the other way round.
#[test]
fn neither_kind_is_taken_for_the_other() {
    let id = |i: u8| Id::from_bytes([i; 12]);
    let (folder, says) = (Folder::new("packed-two-kinds"), piece(4));
    let sum = crc32(0, &says);
    let own = Form::Packed.folder(&folder.0);
    let stored = Packer::default().pack(&says).unwrap();
    {
        let mut to = Writer::open(&folder.0).unwrap();
        assert!(to.lay(id(1), &says).unwrap());
        to.seal().unwrap();
        let mut to = Writer::open_as(&own, Form::Packed).unwrap();
        assert!(to.lay_sum(id(2), &stored, sum).unwrap() && !to.lay_sum(id(2), &stored, sum).unwrap());
        assert_eq!(to.stored(id(2)), None);
        to.settle().unwrap();
        assert_eq!((to.stored(id(2)), to.pieces()), (Some(stored.len() as u32), 1));
        to.seal().unwrap();
    }
    let both = || [(folder.0.clone(), Form::Raw), (own.clone(), Form::Packed)].map(|(folder, form)| (Reader::open_as(&folder, form).unwrap(), prepared::state_of(&folder, form)));
    let mut out = vec![0; says.len()];
    let [(raw, raws), (packed, packs)] = both();
    assert_eq!((raws.pieces, raws.old, packs.pieces, packs.old), (1, false, 1, false));
    assert_eq!((raw.has(id(1)), raw.has(id(2)), packed.has(id(1)), packed.has(id(2))), (true, false, false, true));
    for (from, i) in [(&raw, 1), (&packed, 2)] {
        out.fill(0);
        assert!(from.get(id(i), &mut out) == Some(says.len()) && out == says);
    }
    drop((raw, packed));

    // The files change places.
    for end in ["idx", "bin"] {
        let [one, other, aside] = [folder.0.join(format!("part-000.{end}")), own.join(format!("part-000.{end}")), folder.0.join("aside")];
        std::fs::rename(&one, &aside).unwrap();
        std::fs::rename(&other, &one).unwrap();
        std::fs::rename(&aside, &other).unwrap();
    }
    for (from, state) in both() {
        assert!(!from.has(id(1)) && !from.has(id(2)));
        assert_eq!(state, There { pieces: 0, bytes: 0, old: true });
    }
    // "Delete" takes both.
    prepared::delete(&folder.0).unwrap();
    assert!(!own.exists() && !folder.0.join("part-000.bin").exists());
}
