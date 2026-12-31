use std::fs::OpenOptions;
use std::os::windows::ffi::OsStrExt;
use std::sync::Arc;
use std::sync::atomic::Ordering::{Relaxed, SeqCst};
use std::time::Duration;

use super::super::super::files::{Block, File};
use super::super::super::files::tests::{Folder, bytes, open_at, open_over, stream};
use super::super::super::mod_textures::tests::over_pool;
use super::super::super::prepared::{self, Prepared, Writer};
use super::super::{Lanes, Left, Packing, Read, Reads, Room, SOON, Source, Underway};
use super::read_from;

/// Every supported kind of packing (BC1, BC3, BC4, BC5, BC6H, BC7, zlib stream) comes back from the prepared store identical to normal unpacking, both one by one
/// and coalesced in one read; `Packing::None` is never taken from the store.
#[test]
fn every_kind_of_packing_matches_unpacking_to_the_byte() {
    let unhex = |s: &str| -> Vec<u8> { (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect() };
    let kind = |k: u64| Block::between(k << 26, (1 << 26) | (1 << 30) | 1).packing;
    assert_eq!(kind(0), Some(Packing::None));
    for bc in 1..=7u8 {
        assert_eq!(kind(u64::from(bc)), Some(Packing::Blocks(bc)));
    }
    for k in [8, 10, 14, 15] {
        assert_eq!(kind(k), Some(Packing::Stream));
    }

    // Synthetic GDK-verified BCPack streams (from `xiaohu-native-formats`'s bcpack tests), plus a zlib stream and raw bytes.
    let stream_raw = bytes(20_000, 91);
    let plain_raw = bytes(4096, 92);
    let cases: Vec<(Packing, Vec<u8>, usize, usize)> = vec![
        (
            Packing::Blocks(1),
            unhex(concat!(
                "1010101010101010030303030303030301012040202040200101041004041004",
                "0000000000000000020205110505110510101010030303030101010101010101",
                "0000000002020202",
            )),
            8,
            8,
        ),
        (
            Packing::Blocks(3),
            unhex(concat!(
                "dbdbdedddddddddc030303030303030301010101010101010404481010101008",
                "0c0ceb8d8d8d8d262626a2e2e2e2e2aedddcdede030303030101010110084848",
                "8d26ebebe2aea2a2",
            )),
            4112,
            4112,
        ),
        (
            Packing::Blocks(4),
            unhex(concat!(
                "1010101010101010030303030303030301010101404040400101010110101010",
                "0000000000000000020202021111111110101010030303034040404010101010",
                "0000000011111111",
            )),
            8,
            8,
        ),
        (
            Packing::Blocks(5),
            unhex(concat!(
                "90dbdededddddddd030303030303030304010101010101010001101004040404",
                "80007c7c0606060600826060a0a0a0a0ddddddddd00303030312010101018004",
                "0404042d0606060601a0a0a0a0cfa1a1a1a1a1a1a1a1a1a1a1a01ff31e",
            )),
            1024,
            1024,
        ),
        (
            Packing::Blocks(6),
            unhex(concat!(
                "1c11dedededcdcdc060303030303030344fe010101010101232e080808010101",
                "ffdb1d1d1d000000f835404040444444ffdddddddede9fdeec03030303030503",
                "0101010101010111020202080810082a0101011d1dff1d165050504040ea40bb",
                "39187fb297276fd00a402c84237eaa2098847e5e8afad82f7e0c355329f27a82",
                "e4d89df1ba68702b5da49f5025d596e92060acc67e6c6f231a",
            )),
            512,
            512,
        ),
        (
            Packing::Blocks(7),
            unhex(concat!(
                "1c10dededededede060303030303030301100101010101010c00080808080804",
                "ffc01d1d1d1d1d06f900404040404080fcdedcdddededede50d0030303030303",
                "0a010101010101038004010208080801590600011d1d1d08848044504040401d",
                "23405023010077a7a7277ea7a7a7a77ea7a7a7a77ea7a7a7a77aa7a7a7a7baa7",
                "a7a7a79fa7a7a7a720a7a7a7a7a0a000",
            )),
            512,
            512,
        ),
        (Packing::Stream, stream(&stream_raw), stream_raw.len(), stream_raw.len() + 128),
        (Packing::None, plain_raw.clone(), plain_raw.len(), plain_raw.len()),
    ];

    let folder = Folder::new("prepared-all-packing");
    let (mut blob, mut places) = (bytes(256, 3), Vec::new());
    for (_, packed, _, _) in &cases {
        places.push((blob.len() as u64, packed.len()));
        blob.extend_from_slice(packed);
        blob.resize(blob.len().next_multiple_of(256), 0);
    }
    let file = folder.file("all.ttpf", &blob).file();

    // Normal unpacking baseline (no prepared store).
    let baseline = Reads::new(1, None);
    let mut expected: Vec<Vec<u8>> = cases.iter().map(|(_, _, _, out_len)| vec![0xAA; *out_len]).collect();
    for (i, ((packing, _, _, _), out)) in cases.iter().zip(&mut expected).enumerate() {
        let left = Arc::new(Left::default());
        left.add(1);
        let r = read_from(Source::File(file, places[i].0), places[i].1, *packing, out);
        baseline.finish(Underway::new(r, left.clone()), None, &mut Room::default());
        assert!(left.none() && left.failed.load(SeqCst) == 0, "baseline case {i} ({packing:?})");
    }
    assert_eq!(expected[0], [0, 0, 0, 0, 0xaa, 0xaa, 0xaa, 0xaa]);
    assert_eq!(expected[2], [0x80, 0x80, 0x49, 0x92, 0x24, 0x49, 0x92, 0x24]);
    assert!(expected[6][..stream_raw.len()] == stream_raw && expected[6][stream_raw.len()..].iter().all(|&b| b == 0));
    assert_eq!(expected[7], plain_raw);

    // Lay every packed case into the prepared store; `Packing::None` has no Id.
    let kept = folder.0.join("kept");
    {
        let mut to = Writer::open(&kept).unwrap();
        for (i, (packing, _, unpacked_len, out_len)) in cases.iter().enumerate() {
            let (packing, unpacked_len, out_len) = (*packing, *unpacked_len, *out_len);
            let maybe = prepared::id(file, places[i].0, places[i].1 as u32, out_len as u32, packing);
            if packing == Packing::None {
                assert_eq!(maybe, None);
            } else {
                assert!(to.lay(maybe.unwrap(), &expected[i][..unpacked_len]).unwrap(), "lay {i}");
            }
        }
        to.seal().unwrap();
    }

    let ours = Reads::new(1, None);
    let prepared = Prepared::new(kept, 0);
    drop(prepared.begin());
    assert!(ours.prepared.set(prepared).is_ok());

    // Pass 1: one by one.
    let mut got: Vec<Vec<u8>> = cases.iter().map(|(_, _, _, out_len)| vec![0xCC; *out_len]).collect();
    for (i, ((packing, _, _, _), out)) in cases.iter().zip(&mut got).enumerate() {
        let r = read_from(Source::File(file, places[i].0), places[i].1, *packing, out);
        let kept = ours.prepared.get().and_then(|p| p.look(&r));
        assert_eq!(kept.is_some(), *packing != Packing::None, "look {i} ({packing:?})");
        let left = Arc::new(Left::default());
        left.add(1);
        ours.finish(Underway::new(Read { kept, ..r }, left.clone()), None, &mut Room::default());
        assert!(left.none() && left.failed.load(SeqCst) == 0, "prepared {i}");
        assert_eq!(*out, expected[i], "byte mismatch for case {i} ({packing:?})");
    }
    assert_eq!(ours.counts.kept.load(Relaxed), 7);

    // Pass 2: all 7 packed kinds coalesced into one read of `part-000.bin` via `Lanes::behind`.
    let mut joined: Vec<Vec<u8>> = cases[..7].iter().map(|(_, _, _, out_len)| vec![0xDD; *out_len]).collect();
    let left = Arc::new(Left::default());
    left.add(joined.len());
    let reads: Vec<Underway> = joined
        .iter_mut()
        .enumerate()
        .map(|(i, out)| {
            let r = read_from(Source::File(file, places[i].0), places[i].1, cases[i].0, out);
            let kept = ours.prepared.get().and_then(|p| p.look(&r));
            assert!(kept.is_some(), "joined look {i}");
            Underway::new(Read { kept, ..r }, left.clone())
        })
        .collect();
    let mut lanes = Lanes::default();
    lanes.add(SOON, reads.into_iter());
    let (lane, first) = lanes.take().unwrap();
    let behind = lanes.behind(lane, &first.read);
    assert_eq!(behind.len(), 6);
    ours.finish_all(first, behind, &mut Room::default());
    assert!(left.none() && left.failed.load(SeqCst) == 0);
    for (i, out) in joined.iter().enumerate() {
        assert_eq!(*out, expected[i], "coalesced byte mismatch for case {i} ({:?})", cases[i].0);
    }
    assert_eq!((ours.counts.kept.load(Relaxed), ours.counts.together.load(Relaxed)), (14, 6));
}

/// A pool with a mod's texture laid over it returns the mod's bytes for the replaced texture (never the prepared vanilla bytes), while unmodified textures in the
/// same pool still come from the prepared store.
#[test]
fn a_mod_over_a_pool_never_gets_prepared_vanilla_bytes() {
    let folder = Folder::new("prepared-mod-over-pool");
    let vanilla = [(10u64, 1u8, bytes(8192, 1)), (20, 2, bytes(4096, 2)), (30, 1, bytes(8192, 3)), (40, 3, bytes(12_288, 4))];
    let mod_pic = bytes(12_288, 99);
    let (path, laid) = over_pool(&folder, &vanilla, &[(20, 3, &[8192, 4096], &mod_pic)]);

    // Prepare every vanilla texture from the raw pool (without mods, as `textures-ahead` does).
    let raw = open_at(&path);
    let kept = folder.0.join("kept");
    {
        let plain = Reads::new(1, None);
        let mut to = Writer::open(&kept).unwrap();
        let mut at = 4096u64;
        for (_, _, pic) in &vanilla {
            let mut buf = vec![0u8; pic.len()];
            let reads = raw.reads(at, buf.as_mut_ptr() as usize, pic.len() as u64).unwrap();
            assert_eq!(reads.len(), 1);
            let r = reads[0];
            let left = Arc::new(Left::default());
            left.add(1);
            plain.finish(Underway::new(r, left.clone()), None, &mut Room::default());
            assert!(left.none() && left.failed.load(SeqCst) == 0 && buf == *pic);
            let Source::File(file, place) = r.from else { unreachable!() };
            let id = prepared::id(file, place, r.stored, r.bytes, r.packing).unwrap();
            assert!(to.lay(id, &buf).unwrap());
            at += pic.len() as u64;
        }
        to.seal().unwrap();
        assert_eq!(to.pieces(), 4);
    }

    let modded = open_over(&path, laid);
    let ours = Reads::new(1, None);
    let prepared = Prepared::new(kept, 0);
    drop(prepared.begin());
    assert!(ours.prepared.set(prepared).is_ok());

    let get = |at: u64, n: usize| {
        let mut out = vec![0xCCu8; n];
        let reads = modded.reads(at, out.as_mut_ptr() as usize, n as u64).unwrap();
        let left = Arc::new(Left::default());
        left.add(reads.len());
        for r in reads {
            let kept = ours.prepared.get().and_then(|p| p.look(&r));
            ours.finish(Underway::new(Read { kept, ..r }, left.clone()), None, &mut Room::default());
        }
        assert!(left.none() && left.failed.load(SeqCst) == 0);
        out
    };

    // Block 0 (ETPF records) reflects the mod's redirect and never comes from the prepared store.
    let records = get(16, 4 * 16);
    assert_eq!(ours.counts.kept.load(Relaxed), 0);
    let page = |i: usize| u64::from(u32::from_le_bytes(std::array::from_fn(|k| records[16 * i + 8 + k])) & 0x1F_FFFF);

    // Replaced texture (key 20, record 1): returns the mod's bytes, zero prepared hits.
    assert_eq!(get(page(1) * 4096, mod_pic.len()), mod_pic);
    assert_eq!(ours.counts.kept.load(Relaxed), 0);

    // Unmodified textures (keys 10, 30, 40): still hit the prepared store and match vanilla to the byte.
    for i in [0usize, 2, 3] {
        assert_eq!(get(page(i) * 4096, vanilla[i].2.len()), vanilla[i].2, "unmodified texture {i}");
    }
    assert_eq!(ours.counts.kept.load(Relaxed), 3);
}

/// Reads that were already told of a prepared piece before the store switched itself off skip the cut part file and unpack cleanly from the pool.
#[test]
fn queued_reads_skip_the_store_once_it_is_off() {
    let folder = Folder::new("prepared-queued-off");
    let whole: Vec<Vec<u8>> = (0..6).map(|i| bytes(16_384 + i * 512, i as u32 + 60)).collect();
    let (mut all, mut places) = (bytes(256, 5), Vec::new());
    for says in &whole {
        let packed = stream(says);
        places.push((all.len() as u64, packed.len()));
        all.extend(packed);
        all.resize(all.len().next_multiple_of(256), 0);
    }
    let file = folder.file("a.ttpf", &all).file();
    let kept = folder.0.join("kept");
    {
        let mut to = Writer::open(&kept).unwrap();
        for (i, says) in whole.iter().enumerate() {
            let id = prepared::id(file, places[i].0, places[i].1 as u32, says.len() as u32, Packing::Stream).unwrap();
            assert!(to.lay(id, says).unwrap());
        }
        to.seal().unwrap();
    }

    let ours = Reads::new(1, None);
    let prepared = Prepared::new(kept.clone(), 0);
    drop(prepared.begin());
    assert!(ours.prepared.set(prepared).is_ok());

    let queue = |out: &mut [Vec<u8>], left: &Arc<Left>| -> Vec<Underway> {
        out.iter_mut()
            .enumerate()
            .map(|(i, buf)| {
                let r = read_from(Source::File(file, places[i].0), places[i].1, Packing::Stream, buf);
                let k = ours.prepared.get().and_then(|p| p.look(&r));
                assert!(k.is_some(), "queued {i}");
                Underway::new(Read { kept: k, ..r }, left.clone())
            })
            .collect()
    };

    let mut out_joined: Vec<Vec<u8>> = whole.iter().map(|s| vec![0xCC; s.len()]).collect();
    let mut out_single: Vec<Vec<u8>> = whole.iter().map(|s| vec![0xCC; s.len()]).collect();
    let left_joined = Arc::new(Left::default());
    let left_single = Arc::new(Left::default());
    left_joined.add(whole.len());
    left_single.add(whole.len());
    let queued_joined = queue(&mut out_joined, &left_joined);
    let queued_single = queue(&mut out_single, &left_single);
    let first_kept = queued_joined[0].read.kept.unwrap();

    // Cut the data file to nothing and switch the store off while both batches are already queued.
    OpenOptions::new().write(true).open(kept.join("part-000.bin")).unwrap().set_len(0).unwrap();
    let prepared = ours.prepared.get().unwrap();
    (0..4).for_each(|_| prepared.was_wrong(&first_kept, false));
    assert!(prepared.is_off());

    let mut lanes = Lanes::default();
    lanes.add(SOON, queued_joined.into_iter());
    let (lane, first) = lanes.take().unwrap();
    let behind = lanes.behind(lane, &first.read);
    assert_eq!(behind.len(), whole.len() - 1);
    ours.finish_all(first, behind, &mut Room::default());
    queued_single.into_iter().for_each(|one| ours.finish(one, None, &mut Room::default()));

    assert!(left_joined.none() && left_joined.failed.load(SeqCst) == 0);
    assert!(left_single.none() && left_single.failed.load(SeqCst) == 0);
    assert_eq!(ours.counts.kept.load(Relaxed), 0);
    assert!(out_joined == whole && out_single == whole);
}

/// Real zlib block kinds (stored, fixed Huffman, dynamic Huffman with short repeat distances 1..=16, 32 KiB window boundary matches, real source, incompressible data)
/// and broken streams match `zlib_rs` to the byte through `xiaohu_native_deflate::Decompressor`, never overrun output guards, and recover after errors.
#[test]
fn deflate_real_kinds_and_broken_streams_match_reference_and_recover() {
    use xiaohu_native_deflate::{Decompressor, Error};

    const GUARD: usize = 64;
    const FILL: u8 = 0xA5;

    let pack = |data: &[u8], level: i32| -> Vec<u8> {
        let mut buf = vec![0u8; zlib_rs::compress_bound(data.len()).max(32)];
        let cfg = zlib_rs::DeflateConfig { window_bits: 15, ..zlib_rs::DeflateConfig::new(level) };
        let (packed, rc) = zlib_rs::compress_slice(&mut buf, data, cfg);
        assert_eq!(rc, zlib_rs::ReturnCode::Ok);
        packed.to_vec()
    };
    let ref_unpack = |packed: &[u8], len: usize| -> Vec<u8> {
        let mut out = vec![0u8; len.max(1)];
        let (got, rc) = zlib_rs::decompress_slice(&mut out, packed, zlib_rs::InflateConfig { window_bits: 15 });
        assert_eq!(rc, zlib_rs::ReturnCode::Ok);
        got.to_vec()
    };

    // Short repeat distances 1..=16 (exercises SIMD repeat-copy tables) + 32 KiB window-spanning matches.
    let mut short_repeats = Vec::new();
    for dist in 1..=16usize {
        let pat: Vec<u8> = (0..dist).map(|i| ((dist * 17 + i * 31) & 0xFF) as u8).collect();
        for _ in 0..40 {
            short_repeats.extend_from_slice(&pat);
        }
    }
    let mut window_span = bytes(32_768, 701);
    let prefix = window_span[..16_384].to_vec();
    window_span.extend_from_slice(&prefix);

    let mut d = Decompressor::new().unwrap();
    let cases: [(&str, Vec<u8>, &[i32]); 8] = [
        ("empty", Vec::new(), &[0, 1, 6]),
        ("one-byte", vec![0x7F], &[0, 1, 6]),
        ("fixed-small", b"xiaohu-native-deflate-fixed".to_vec(), &[1]),
        ("stored-multi-block", bytes(96 << 10, 702), &[0]),
        ("short-repeats-1..16", short_repeats, &[1, 6, 9]),
        ("window-32k-span", window_span, &[6, 9]),
        ("real-source", include_bytes!("prepared.rs").to_vec(), &[1, 6, 9]),
        ("incompressible", bytes(40 << 10, 703), &[1, 6, 9]),
    ];

    for (name, raw, levels) in &cases {
        for &level in *levels {
            let mut packed = pack(raw, level);
            assert_eq!(ref_unpack(&packed, raw.len()), *raw, "ref {name} L{level}");

            // Exact-fit output + trailing guard bytes + trailing junk after zlib stream.
            packed.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
            let mut out = vec![FILL; raw.len() + GUARD];
            assert_eq!(d.zlib(&packed, &mut out[..raw.len()]), Ok(raw.len()), "{name} L{level}");
            assert_eq!(&out[..raw.len()], raw.as_slice(), "{name} L{level}");
            assert!(out[raw.len()..].iter().all(|&b| b == FILL), "overrun {name} L{level}");

            // Short output buffer must return Error(3) and leave guard bytes untouched.
            if !raw.is_empty() {
                let mut short = vec![FILL; raw.len() - 1 + GUARD];
                assert_eq!(d.zlib(&packed, &mut short[..raw.len() - 1]), Err(Error(3)), "short {name} L{level}");
                assert!(short[raw.len() - 1..].iter().all(|&b| b == FILL), "short overrun {name} L{level}");
            }
        }
    }

    // Hand-built minimal fixed-Huffman zlib streams (empty and "hello").
    for (raw, fixed) in [
        (&b""[..], &[0x78u8, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01][..]),
        (&b"hello"[..], &[0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, 0x06, 0x2c, 0x02, 0x15][..]),
    ] {
        let mut out = vec![FILL; raw.len() + GUARD];
        assert_eq!(d.zlib(fixed, &mut out[..raw.len()]), Ok(raw.len()));
        assert_eq!(&out[..raw.len()], raw);
        assert!(out[raw.len()..].iter().all(|&b| b == FILL));
    }

    // Broken streams: header errors, FDICT preset dictionary, invalid BTYPE=11, truncations, flipped payload, flipped Adler-32 bytes.
    let valid_raw = include_bytes!("prepared.rs").to_vec();
    let valid = pack(&valid_raw, 6);
    let mut bad_payload = valid.clone();
    bad_payload[valid.len() / 2] ^= 0x55;
    let mut bad_adlers: Vec<Vec<u8>> = (1..=4)
        .map(|back| {
            let mut v = valid.clone();
            let idx = v.len() - back;
            v[idx] ^= 0x01;
            v
        })
        .collect();
    let mut broken: Vec<Vec<u8>> = vec![
        Vec::new(),
        vec![0x78],
        vec![0x78, 0x9c],
        vec![0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        vec![0x78, 0x9d, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01],
        vec![0x78, 0xbb, 0x00, 0x00, 0x00, 0x01, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01],
        vec![0x78, 0x9c, 0x06, 0x00, 0x00, 0x00, 0x01],
        valid[..valid.len() / 4].to_vec(),
        valid[..valid.len() / 2].to_vec(),
        valid[..valid.len() - 4].to_vec(),
        valid[..valid.len() - 1].to_vec(),
        bad_payload,
    ];
    broken.append(&mut bad_adlers);

    let mut out = vec![FILL; valid_raw.len() + GUARD];
    for (i, bad) in broken.iter().enumerate() {
        out.fill(FILL);
        assert!(d.zlib(bad, &mut out[..valid_raw.len()]).is_err(), "accepted broken #{i}");
        assert!(out[valid_raw.len()..].iter().all(|&b| b == FILL), "overrun on broken #{i}");
        // Same decompressor recovers immediately on a valid stream.
        out.fill(FILL);
        assert_eq!(d.zlib(&valid, &mut out[..valid_raw.len()]), Ok(valid_raw.len()), "recovery after #{i}");
        assert_eq!(&out[..valid_raw.len()], valid_raw.as_slice());
        assert!(out[valid_raw.len()..].iter().all(|&b| b == FILL));
    }
}

/// End-to-end `.rpf` reads with `Prepared(rpf = true)`: broken streams fail cleanly without poisoning the store, valid streams coalesce and cache across kinds, a changed archive misses stale pieces, and a modded archive never gets vanilla bytes.
#[test]
fn rpf_reads_handle_broken_streams_changed_archive_and_mod_overlay() {
    let pack = |data: &[u8], level: i32| -> Vec<u8> {
        let mut buf = vec![0u8; zlib_rs::compress_bound(data.len()).max(32)];
        let cfg = zlib_rs::DeflateConfig { window_bits: 15, ..zlib_rs::DeflateConfig::new(level) };
        let (packed, rc) = zlib_rs::compress_slice(&mut buf, data, cfg);
        assert_eq!(rc, zlib_rs::ReturnCode::Ok);
        packed.to_vec()
    };
    let open_named = |path: &std::path::Path, name: &str| -> &'static File {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        Box::leak(Box::new(File::open(&wide, name).unwrap()))
    };

    let folder = Folder::new("reads-rpf-tx46");
    let kept = folder.0.join("kept");
    let rpf_path = folder.0.join("city.rpf");

    // 3 valid streams (stored, dynamic, repeating) >= 20 KiB + 1 broken stream.
    let v1_raws = [
        bytes(20_480, 101),
        bytes(24_576, 102),
        (0..22_528usize).map(|i| ((i % 7) * 29) as u8).collect::<Vec<u8>>(),
    ];
    let mut bad_stream = pack(&bytes(20_480, 103), 6);
    let mid = bad_stream.len() / 2;
    bad_stream[mid] ^= 0x55;
    *bad_stream.last_mut().unwrap() ^= 0x01;

    let build_rpf = |packed_list: &[Vec<u8>]| -> (Vec<u8>, Vec<(u64, usize)>) {
        let (mut blob, mut places) = (bytes(256, 7), Vec::new());
        for p in packed_list {
            places.push((blob.len() as u64, p.len()));
            blob.extend_from_slice(p);
            blob.resize(blob.len().next_multiple_of(256), 0);
        }
        (blob, places)
    };

    let v1_packed = vec![pack(&v1_raws[0], 0), pack(&v1_raws[1], 6), pack(&v1_raws[2], 9), bad_stream];
    let (blob_v1, places_v1) = build_rpf(&v1_packed);
    std::fs::write(&rpf_path, &blob_v1).unwrap();
    let city_v1 = open_named(&rpf_path, r"g:\data\levels\city.rpf");

    let ours = Reads::new(1, None);
    let prepared = Prepared::new(kept.clone(), 4 << 20).with_rpf();
    let mut hand = prepared.begin();
    assert!(ours.prepared.set(prepared).is_ok());

    // First pass: 3 valid streams unpack and queue into Prepared; the broken stream fails cleanly and is not cached.
    let mut outs: Vec<Vec<u8>> = [20_480, 24_576, 22_528, 20_480].into_iter().map(|n| vec![0xCC; n]).collect();
    let left = Arc::new(Left::default());
    left.add(4);
    for (i, out) in outs.iter_mut().enumerate() {
        let r = read_from(Source::File(city_v1, places_v1[i].0), places_v1[i].1, Packing::Stream, out);
        ours.finish(Underway::new(r, left.clone()), None, &mut Room::default());
    }
    assert!(left.none() && left.failed.load(SeqCst) == 1);
    for i in 0..3 {
        assert_eq!(outs[i], v1_raws[i], "v1 valid stream {i}");
    }
    assert!(outs[3].iter().all(|&b| b == 0), "broken stream output must be zeroed");

    let prep = ours.prepared.get().unwrap();
    prep.turn(&mut hand, Duration::ZERO);
    hand.seal_now();
    assert_eq!(prep.laid_count(), 3, "only the 3 valid streams may be laid in");
    assert!(prep.look(&read_from(Source::File(city_v1, places_v1[3].0), places_v1[3].1, Packing::Stream, &mut outs[3])).is_none());

    // Second pass (one-by-one and coalesced): all 3 valid streams come from Prepared to the byte.
    for together in [false, true] {
        let before = ours.counts.kept.load(Relaxed);
        let left = Arc::new(Left::default());
        left.add(3);
        let mut check: Vec<Vec<u8>> = v1_raws.iter().map(|s| vec![0xCC; s.len()]).collect();
        let reads: Vec<Underway> = check
            .iter_mut()
            .enumerate()
            .map(|(i, out)| {
                let r = read_from(Source::File(city_v1, places_v1[i].0), places_v1[i].1, Packing::Stream, out);
                let k = prep.look(&r);
                assert!(k.is_some(), "expected hit for stream {i}");
                Underway::new(Read { kept: k, ..r }, left.clone())
            })
            .collect();
        if together {
            let mut lanes = Lanes::default();
            lanes.add(SOON, reads.into_iter());
            while let Some((lane, first)) = lanes.take() {
                let behind = lanes.behind(lane, &first.read);
                ours.finish_all(first, behind, &mut Room::default());
            }
        } else {
            reads.into_iter().for_each(|one| ours.finish(one, None, &mut Room::default()));
        }
        assert!(left.none() && left.failed.load(SeqCst) == 0);
        assert_eq!(ours.counts.kept.load(Relaxed), before + 3);
        for i in 0..3 {
            assert_eq!(check[i], v1_raws[i], "cached stream {i} together={together}");
        }
    }

    // Changed archive: replace city.rpf on disk with new bytes + newer mtime -> zero stale hits, fresh bytes unpacked.
    let v2_raws = [bytes(20_480, 201), bytes(24_576, 202), bytes(22_528, 203)];
    let v2_packed = vec![pack(&v2_raws[0], 6), pack(&v2_raws[1], 6), pack(&v2_raws[2], 6)];
    let (blob_v2, places_v2) = build_rpf(&v2_packed);
    std::fs::write(&rpf_path, &blob_v2).unwrap();
    OpenOptions::new()
        .write(true)
        .open(&rpf_path)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    let city_v2 = open_named(&rpf_path, r"g:\data\levels\city.rpf");
    let before_v2 = ours.counts.kept.load(Relaxed);
    let left = Arc::new(Left::default());
    left.add(3);
    let mut out_v2: Vec<Vec<u8>> = v2_raws.iter().map(|s| vec![0xCC; s.len()]).collect();
    for (i, out) in out_v2.iter_mut().enumerate() {
        let r = read_from(Source::File(city_v2, places_v2[i].0), places_v2[i].1, Packing::Stream, out);
        assert!(prep.look(&r).is_none(), "changed archive must miss stale entry {i}");
        ours.finish(Underway::new(r, left.clone()), None, &mut Room::default());
    }
    assert!(left.none() && left.failed.load(SeqCst) == 0);
    assert_eq!(ours.counts.kept.load(Relaxed), before_v2);
    for i in 0..3 {
        assert_eq!(out_v2[i], v2_raws[i], "changed archive stream {i}");
    }
    prep.turn(&mut hand, Duration::ZERO);
    hand.seal_now();
    assert_eq!(prep.laid_count(), 6);

    // Mod over an archive: non-game mod path and Source::Memory unpack the mod's bytes with zero prepared hits and zero writes.
    let mod_raw = bytes(20_480, 303);
    let mod_packed = pack(&mod_raw, 6);
    let mod_path = folder.0.join("mod_city.rpf");
    std::fs::write(&mod_path, &mod_packed).unwrap();
    let mod_file = open_named(&mod_path, r"m:\mods\city.rpf");
    let laid_before = prep.laid_count();
    for src in [Source::File(mod_file, 0), Source::Memory(mod_packed.as_ptr() as usize)] {
        let mut out = vec![0xCC; mod_raw.len()];
        let r = read_from(src, mod_packed.len(), Packing::Stream, &mut out);
        assert!(prep.look(&r).is_none());
        let left = Arc::new(Left::default());
        left.add(1);
        ours.finish(Underway::new(r, left.clone()), None, &mut Room::default());
        assert!(left.none() && left.failed.load(SeqCst) == 0 && out == mod_raw);
    }
    prep.turn(&mut hand, Duration::ZERO);
    assert_eq!(prep.laid_count(), laid_before);
    drop(hand);
}

/// A prepared `.rpf` archive piece with one flipped byte in `part-000.bin` is rejected by CRC, never served (falls back to unpacking the real archive), and blacklisted while sibling pieces keep serving.
#[test]
fn rpf_piece_with_changed_byte_is_not_served_and_falls_back_to_unpacking() {
    let open_named = |path: &std::path::Path, name: &str| -> &'static File {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        Box::leak(Box::new(File::open(&wide, name).unwrap()))
    };

    let folder = Folder::new("reads-rpf-bad-byte");
    let kept = folder.0.join("kept");
    let rpf_path = folder.0.join("city.rpf");
    let raws = [bytes(20_480, 401), bytes(24_576, 402), bytes(22_528, 403)];
    let (mut blob, mut places) = (bytes(256, 9), Vec::new());
    for raw in &raws {
        let p = stream(raw);
        places.push((blob.len() as u64, p.len()));
        blob.extend_from_slice(&p);
        blob.resize(blob.len().next_multiple_of(256), 0);
    }
    std::fs::write(&rpf_path, &blob).unwrap();
    let city = open_named(&rpf_path, r"g:\data\levels\city.rpf");

    // Populate the store with all 3 archive pieces.
    {
        let mut w = Writer::open(&kept).unwrap();
        for (i, raw) in raws.iter().enumerate() {
            let id = prepared::id(city, places[i].0, places[i].1 as u32, raw.len() as u32, Packing::Stream).unwrap();
            assert!(w.lay(id, raw).unwrap());
        }
        w.seal().unwrap();
    }

    // Locate piece 1 in `part-000.bin` and flip 1 byte in it.
    let offset1 = {
        let prep = Prepared::new(kept.clone(), 0).with_rpf();
        let _hand = prep.begin();
        let mut dummy = [0u8; 8];
        let r1 = read_from(Source::File(city, places[1].0), places[1].1, Packing::Stream, &mut dummy);
        let r1 = Read { bytes: raws[1].len() as u32, ..r1 };
        prep.look(&r1).unwrap().at
    };
    let part = kept.join("part-000.bin");
    let mut disk = std::fs::read(&part).unwrap();
    disk[offset1 as usize + 100] ^= 0xFF;
    std::fs::write(&part, &disk).unwrap();

    // Both single and coalesced reads must return the exact uncorrupted bytes and blacklist only piece 1.
    for together in [false, true] {
        let ours = Reads::new(1, None);
        let prep = Prepared::new(kept.clone(), 0).with_rpf();
        let _hand = prep.begin();
        assert!(ours.prepared.set(prep).is_ok());
        let prep = ours.prepared.get().unwrap();

        let run = |ours: &Reads, prep: &Prepared| {
            let left = Arc::new(Left::default());
            left.add(3);
            let mut outs: Vec<Vec<u8>> = raws.iter().map(|s| vec![0xCC; s.len()]).collect();
            let reads: Vec<Underway> = outs
                .iter_mut()
                .enumerate()
                .map(|(i, out)| {
                    let r = read_from(Source::File(city, places[i].0), places[i].1, Packing::Stream, out);
                    let k = prep.look(&r);
                    Underway::new(Read { kept: k, ..r }, left.clone())
                })
                .collect();
            if together {
                let mut lanes = Lanes::default();
                lanes.add(SOON, reads.into_iter());
                while let Some((lane, first)) = lanes.take() {
                    let behind = lanes.behind(lane, &first.read);
                    ours.finish_all(first, behind, &mut Room::default());
                }
            } else {
                reads.into_iter().for_each(|one| ours.finish(one, None, &mut Room::default()));
            }
            assert!(left.none() && left.failed.load(SeqCst) == 0);
            for i in 0..3 {
                assert_eq!(outs[i], raws[i], "piece {i} together={together}");
            }
        };

        // Pass 1: piece 1 fails CRC and falls back to unpacking; pieces 0 and 2 come from Prepared.
        run(&ours, prep);
        assert_eq!(ours.counts.kept.load(Relaxed), 2);
        let mut dummy = vec![0u8; raws[1].len()];
        assert!(prep.look(&read_from(Source::File(city, places[1].0), places[1].1, Packing::Stream, &mut dummy)).is_none());

        // Pass 2: piece 1 stays blacklisted; pieces 0 and 2 continue serving from Prepared.
        run(&ours, prep);
        assert_eq!(ours.counts.kept.load(Relaxed), 4);
    }
}

/// Pieces that lie there packed come as unpacking gives them, to the byte, with the noughts behind them, of pools and of archives: by themselves and with one read for several. Without the
/// switch nobody sees them; and what was changed, or is cut off while the game runs, comes from the game's own file.
#[test]
fn what_lies_there_packed_is_what_unpacking_gives() {
    use super::super::super::packed::Packer;
    use super::super::super::prepared::Form;
    use zlib_rs::crc32::crc32;

    /// Each has more room than it has bytes.
    const MORE: usize = 100;
    for name in ["maps.ttpf", "city.rpf"] {
        let folder = Folder::new(&format!("reads-packed-{}", &name[..4]));
        // (Every third one cannot be packed.)
        let whole: Vec<Vec<u8>> = (0..9u32).map(|i| if i % 3 == 2 { bytes(20_000, i) } else { bytes(500 + i as usize, i).repeat(50) }).collect();
        let (mut all, mut places) = (bytes(512, 3), Vec::new());
        for says in &whole {
            let packed = stream(says);
            places.push((all.len() as u64, packed.len()));
            all.extend(packed);
        }
        let path = folder.0.join(name);
        std::fs::write(&path, &all).unwrap();
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let file: &'static File = Box::leak(Box::new(File::open(&wide, &format!(r"g:\data\{name}")).unwrap()));
        let kept = folder.0.join("kept");
        let inner = Form::Packed.folder(&kept);
        {
            // The first store itself has to be there. It knows nothing of these.
            Writer::open(&kept).unwrap();
            let (mut to, mut packer) = (Writer::open_as(&inner, Form::Packed).unwrap(), Packer::default());
            for (says, place) in whole.iter().zip(&places) {
                let id = prepared::id(file, place.0, place.1 as u32, (says.len() + MORE) as u32, Packing::Stream).unwrap();
                assert!(to.lay_sum(id, &packer.pack(says).unwrap(), crc32(0, says)).unwrap());
            }
            to.seal().unwrap();
            assert!(to.bytes() < whole.iter().map(|says| says.len() as u64).sum::<u64>() / 2);
        }
        assert_eq!((prepared::state(&kept).pieces, prepared::state_of(&inner, Form::Packed).pieces), (0, 9));

        // Reads all of them; says how many were found, and how many came from there. `cut`: behind the moment in which they were found.
        let data = inner.join("part-000.bin");
        let run = |with: bool, together: bool, cut: bool| {
            let ours = Reads::new(1, None);
            let prepared = Prepared::new(kept.clone(), 0).with_rpf();
            let prepared = if with { prepared.with_packed() } else { prepared };
            drop(prepared.begin());
            assert!(ours.prepared.set(prepared).is_ok());
            let left = Arc::new(Left::default());
            left.add(whole.len());
            let mut out: Vec<Vec<u8>> = whole.iter().map(|says| vec![1; says.len() + MORE]).collect();
            let reads = out.iter_mut().zip(&places).map(|(out, place)| {
                let read = read_from(Source::File(file, place.0), place.1, Packing::Stream, out);
                Underway::new(Read { kept: ours.prepared.get().and_then(|prepared| prepared.look(&read)), ..read }, left.clone())
            });
            let reads: Vec<Underway> = reads.collect();
            let found = reads.iter().filter(|one| one.read.kept.is_some_and(|kept| kept.form == Form::Packed)).count();
            if cut {
                OpenOptions::new().write(true).open(&data).unwrap().set_len(64 + 20).unwrap();
            }
            if together {
                let mut lanes = Lanes::default();
                lanes.add(SOON, reads.into_iter());
                while let Some((lane, first)) = lanes.take() {
                    let behind = lanes.behind(lane, &first.read);
                    ours.finish_all(first, behind, &mut Room::for_worker());
                }
                assert!(ours.counts.together.load(Relaxed) > 0);
            } else {
                reads.into_iter().for_each(|one| ours.finish(one, None, &mut Room::default()));
            }
            assert!(left.none() && left.failed.load(SeqCst) == 0);
            for (i, (out, says)) in out.iter().zip(&whole).enumerate() {
                assert!(out[..says.len()] == says[..] && out[says.len()..] == [0; MORE], "{name}: {i}, {with}, {together}");
            }
            [found as u64, ours.counts.kept.load(Relaxed)]
        };
        assert_eq!([run(true, false, false), run(true, true, false)], [[9, 9]; 2]);
        assert_eq!([run(false, false, false), run(false, true, false)], [[0, 0]; 2]);
        // The first one: a byte of its beginning, that says how long it is, and one of what is in it.
        let good = std::fs::read(&data).unwrap();
        for at in [64 + 6, 64 + 100] {
            let mut bad = good.clone();
            bad[at] ^= 0x40;
            std::fs::write(&data, &bad).unwrap();
            assert_eq!([run(true, false, false), run(true, true, false)], [[9, 8]; 2], "{name}: {at}");
        }
        for together in [false, true] {
            std::fs::write(&data, &good).unwrap();
            assert_eq!(run(true, together, true), [9, 0], "{name}, {together}");
        }
        std::fs::write(&data, &good).unwrap();
        assert_eq!(run(true, false, false), [9, 9]);
    }
}
