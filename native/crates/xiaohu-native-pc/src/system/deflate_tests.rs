use std::time::Instant;

use xiaohu_native_deflate::{Decompressor, Error, has_bmi2};

fn zlib_pack(data: &[u8], level: i32) -> Vec<u8> {
    let mut buf = vec![0u8; zlib_rs::compress_bound(data.len()).max(32)];
    let config = zlib_rs::DeflateConfig { window_bits: 15, ..zlib_rs::DeflateConfig::new(level) };
    let (packed, rc) = zlib_rs::compress_slice(&mut buf, data, config);
    assert_eq!(rc, zlib_rs::ReturnCode::Ok);
    packed.to_vec()
}

fn rand_bytes(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

/// Realistic ~2.2x-compressible binary payload mixing repeated structs, short-offset runs (1..=15), and high-entropy tail bytes.
fn game_like_block(n: usize, seed: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(n);
    let mut x = seed | 1;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    while out.len() < n {
        let kind = next() % 6;
        match kind {
            // Short-offset repeating patterns (offsets 1..=15 -> exercises SSSE3/VEX pshufb repeat table).
            0 => {
                let pat_len = (next() as usize % 15) + 1;
                let pat: Vec<u8> = (0..pat_len).map(|_| (next() >> 16) as u8).collect();
                let reps = (next() as usize % 12) + 3;
                for _ in 0..reps {
                    for &b in &pat {
                        if out.len() < n {
                            out.push(b);
                        }
                    }
                }
            }
            // Structured 32-byte records with shared headers and deltas (mesh / map data).
            1 | 2 => {
                let base = next() as u32;
                for k in 0..8u32 {
                    let rec = [
                        base.to_le_bytes(),
                        (base.wrapping_add(k * 4)).to_le_bytes(),
                        0x3F80_0000u32.to_le_bytes(),
                        ((k & 3) * 0x0101_0101).to_le_bytes(),
                    ];
                    for w in rec {
                        for b in w {
                            if out.len() < n {
                                out.push(b);
                            }
                        }
                    }
                }
            }
            // Longer back-reference matches (offset >= 16).
            3 | 4 if out.len() > 64 => {
                let off = 16 + (next() as usize % out.len().min(8192).saturating_sub(16).max(1));
                let len = 16 + (next() as usize % 180);
                let start = out.len() - off;
                for i in 0..len {
                    if out.len() < n {
                        let b = out[start + (i % off)];
                        out.push(b);
                    }
                }
            }
            // High-entropy literal burst.
            _ => {
                let len = 8 + (next() as usize % 48);
                for _ in 0..len {
                    if out.len() < n {
                        out.push((next() >> 24) as u8);
                    }
                }
            }
        }
    }
    out.truncate(n);
    out
}

/// Plain and BMI2/AVX2 paths give byte-identical output on real and random streams, never write past the end, and both reject broken streams.
#[test]
fn bmi2_and_plain_zlib_match_on_real_and_random_streams() {
    const GUARD: usize = 64;
    const FILL: u8 = 0xA5;
    let mut d = Decompressor::new().unwrap();

    let mut payloads: Vec<(&str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("one", vec![0x42]),
        ("short-zeros", vec![0u8; 64]),
        ("real-source", include_bytes!("reads.rs").to_vec()),
        ("game-like-16k", game_like_block(16 << 10, 101)),
        ("game-like-64k", game_like_block(64 << 10, 202)),
        ("game-like-256k", game_like_block(256 << 10, 303)),
    ];
    for (idx, &size) in [7usize, 15, 255, 4096, 16384, 65536].iter().enumerate() {
        payloads.push(("rand-full", rand_bytes(size, 1000 + idx as u64)));
        let biased: Vec<u8> = rand_bytes(size, 2000 + idx as u64).into_iter().map(|b| b & 0x0F).collect();
        payloads.push(("rand-biased", biased));
    }

    for (name, raw) in &payloads {
        for level in [1, 6, 9] {
            let packed = zlib_pack(raw, level);

            let check_path = |d: &mut Decompressor, use_bmi2: bool| {
                // Exact fit + trailing guard bytes that must stay untouched.
                let mut exact = vec![FILL; raw.len() + GUARD];
                let res = if use_bmi2 {
                    d.zlib_bmi2(&packed, &mut exact[..raw.len()]).unwrap()
                } else {
                    d.zlib_plain(&packed, &mut exact[..raw.len()])
                };
                assert_eq!(res, Ok(raw.len()), "{name} L{level} bmi2={use_bmi2}");
                assert_eq!(&exact[..raw.len()], raw.as_slice(), "{name} L{level} bmi2={use_bmi2}");
                assert!(exact[raw.len()..].iter().all(|&b| b == FILL), "overrun exact {name} L{level} bmi2={use_bmi2}");

                // Oversized buffer + trailing guard bytes.
                let mut wide = vec![FILL; raw.len() + 4096 + GUARD];
                let res = if use_bmi2 {
                    d.zlib_bmi2(&packed, &mut wide[..raw.len() + 4096]).unwrap()
                } else {
                    d.zlib_plain(&packed, &mut wide[..raw.len() + 4096])
                };
                assert_eq!(res, Ok(raw.len()), "wide {name} L{level} bmi2={use_bmi2}");
                assert_eq!(&wide[..raw.len()], raw.as_slice());
                // (Up to 47 bytes behind the last match are written over where the buffer goes on: that is how both copy. Behind its end nothing is.)
                assert!(wide[raw.len() + 4096..].iter().all(|&b| b == FILL), "overrun wide {name} L{level} bmi2={use_bmi2}");

                // Short output buffer: must return InsufficientSpace (3) and never touch guard bytes past its slice.
                if !raw.is_empty() {
                    let short_len = raw.len() - 1;
                    let mut short = vec![FILL; short_len + GUARD];
                    let res = if use_bmi2 {
                        d.zlib_bmi2(&packed, &mut short[..short_len]).unwrap()
                    } else {
                        d.zlib_plain(&packed, &mut short[..short_len])
                    };
                    assert_eq!(res, Err(Error(3)), "short {name} L{level} bmi2={use_bmi2}");
                    assert!(short[short_len..].iter().all(|&b| b == FILL), "overrun short {name} L{level} bmi2={use_bmi2}");
                }
            };

            check_path(&mut d, false);
            if has_bmi2() {
                check_path(&mut d, true);
            }
            // Runtime-dispatched default matches too.
            let mut out = vec![FILL; raw.len() + GUARD];
            assert_eq!(d.zlib(&packed, &mut out[..raw.len()]), Ok(raw.len()));
            assert_eq!(&out[..raw.len()], raw.as_slice());
            assert!(out[raw.len()..].iter().all(|&b| b == FILL));
        }
    }

    // Broken streams must fail cleanly in both paths and leave the decompressor reusable.
    let valid_raw = game_like_block(64 << 10, 777);
    let valid = zlib_pack(&valid_raw, 6);
    let mut bad_hdr = valid.clone();
    bad_hdr[0] ^= 0xFF;
    let mut bad_mid = valid.clone();
    bad_mid[valid.len() / 2] ^= 0x55;
    let mut bad_adler = valid.clone();
    *bad_adler.last_mut().unwrap() ^= 0x01;
    let broken: [&[u8]; 7] = [
        &[],
        &[0u8; 32],
        &valid[..valid.len() / 4],
        &valid[..valid.len() - 1],
        &bad_hdr,
        &bad_mid,
        &bad_adler,
    ];
    let mut out = vec![FILL; valid_raw.len() + GUARD];
    for (i, bad) in broken.iter().enumerate() {
        let p = d.zlib_plain(bad, &mut out[..valid_raw.len()]);
        assert!(p.is_err(), "plain accepted broken #{i}");
        assert!(out[valid_raw.len()..].iter().all(|&b| b == FILL), "plain overran on broken #{i}");
        if has_bmi2() {
            let b = d.zlib_bmi2(bad, &mut out[..valid_raw.len()]).unwrap();
            assert_eq!(b, p, "error mismatch on broken #{i}");
            assert!(out[valid_raw.len()..].iter().all(|&b| b == FILL), "bmi2 overran on broken #{i}");
        }
    }
    // Recovery after errors on both paths.
    assert_eq!(d.zlib_plain(&valid, &mut out[..valid_raw.len()]), Ok(valid_raw.len()));
    assert_eq!(&out[..valid_raw.len()], valid_raw.as_slice());
    if has_bmi2() {
        out.fill(FILL);
        assert_eq!(d.zlib_bmi2(&valid, &mut out[..valid_raw.len()]).unwrap(), Ok(valid_raw.len()));
        assert_eq!(&out[..valid_raw.len()], valid_raw.as_slice());
    }
}

/// Stored blocks, fixed Huffman, 13..=15-bit dynamic Huffman subtables, full 32 KiB window boundary matches,
/// trailing junk bytes, cross-TU `static_codes_loaded` reuse, and broken-stream error codes match byte for byte.
#[test]
fn bmi2_and_plain_match_on_every_block_kind_and_cross_reuse() {
    const GUARD: usize = 64;
    const FILL: u8 = 0x5A;

    let ref_unpack = |packed: &[u8], len: usize| -> Vec<u8> {
        let mut out = vec![0u8; len.max(1)];
        let (got, rc) = zlib_rs::decompress_slice(&mut out, packed, zlib_rs::InflateConfig { window_bits: 15 });
        assert_eq!(rc, zlib_rs::ReturnCode::Ok);
        got.to_vec()
    };

    // Skewed symbol frequencies force 14..=15-bit Huffman codewords (exercises litlen subtables > 12 bits).
    let mut subtable_raw = Vec::with_capacity(64 << 10);
    for b in 0u8..128 {
        subtable_raw.push(b);
    }
    for b in 128u8..192 {
        subtable_raw.extend_from_slice(&[b; 2]);
    }
    for b in 192u8..224 {
        subtable_raw.extend_from_slice(&[b; 8]);
    }
    for b in 224u8..240 {
        subtable_raw.extend_from_slice(&[b; 64]);
    }
    for b in 240u8..248 {
        subtable_raw.extend_from_slice(&[b; 512]);
    }
    subtable_raw.resize(64 << 10, 0xFF);

    // Full 32 KiB sliding-window boundary match (distance = 32,768).
    let mut window_span = rand_bytes(32_768, 404);
    let prefix = window_span[..16_384].to_vec();
    window_span.extend_from_slice(&prefix);

    let cases: [(&str, Vec<u8>, &[i32]); 5] = [
        ("stored-empty", Vec::new(), &[0]),
        ("stored-one", vec![0x7E], &[0]),
        ("stored-multi-96k", rand_bytes(96 << 10, 505), &[0]),
        ("subtable-15bit", subtable_raw, &[1, 6, 9]),
        ("window-32k-span", window_span, &[6, 9]),
    ];

    let mut d = Decompressor::new().unwrap();
    let assert_all_match = |d: &mut Decompressor, label: &str, packed: &[u8], expected: &[u8]| {
        let mut with_tail = packed.to_vec();
        with_tail.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);

        let mut plain_out = vec![FILL; expected.len() + GUARD];
        assert_eq!(d.zlib_plain(&with_tail, &mut plain_out[..expected.len()]), Ok(expected.len()), "{label} plain");
        assert_eq!(&plain_out[..expected.len()], expected, "{label} plain bytes");
        assert!(plain_out[expected.len()..].iter().all(|&b| b == FILL), "{label} plain overrun");

        let mut def_out = vec![FILL; expected.len() + GUARD];
        assert_eq!(d.zlib(&with_tail, &mut def_out[..expected.len()]), Ok(expected.len()), "{label} default");
        assert_eq!(&def_out[..expected.len()], expected, "{label} default bytes");
        assert!(def_out[expected.len()..].iter().all(|&b| b == FILL), "{label} default overrun");

        if has_bmi2() {
            let mut bmi2_out = vec![FILL; expected.len() + GUARD];
            assert_eq!(d.zlib_bmi2(&with_tail, &mut bmi2_out[..expected.len()]).unwrap(), Ok(expected.len()), "{label} bmi2");
            assert_eq!(&bmi2_out[..expected.len()], &plain_out[..expected.len()], "{label} bmi2 != plain");
            assert!(bmi2_out[expected.len()..].iter().all(|&b| b == FILL), "{label} bmi2 overrun");
        }
    };

    for (name, raw, levels) in &cases {
        for &level in *levels {
            let packed = zlib_pack(raw, level);
            assert_eq!(ref_unpack(&packed, raw.len()), *raw, "ref {name} L{level}");
            assert_all_match(&mut d, &format!("{name} L{level}"), &packed, raw);
        }
    }

    // Hand-built fixed Huffman streams, alternated across TUs on one Decompressor (`static_codes_loaded` cross-TU reuse).
    let fixed_empty: &[u8] = &[0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01];
    let fixed_hello: &[u8] = &[0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, 0x06, 0x2c, 0x02, 0x15];
    let dyn_raw = game_like_block(32 << 10, 808);
    let dyn_packed = zlib_pack(&dyn_raw, 6);
    for _ in 0..3 {
        assert_all_match(&mut d, "fixed-empty", fixed_empty, b"");
        assert_all_match(&mut d, "fixed-hello", fixed_hello, b"hello");
        assert_all_match(&mut d, "dynamic-mid", &dyn_packed, &dyn_raw);
    }

    // Broken stream error-code parity: header, FDICT, invalid BTYPE=11, truncations, payload flip, every Adler-32 byte.
    let mut bad_payload = dyn_packed.clone();
    bad_payload[dyn_packed.len() / 2] ^= 0x55;
    let mut broken: Vec<Vec<u8>> = vec![
        Vec::new(),
        vec![0x78],
        vec![0x78, 0x9c],
        vec![0x78, 0x9d, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01],
        vec![0x78, 0xbb, 0x00, 0x00, 0x00, 0x01, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01],
        vec![0x78, 0x9c, 0x06, 0x00, 0x00, 0x00, 0x01],
        dyn_packed[..dyn_packed.len() / 3].to_vec(),
        dyn_packed[..dyn_packed.len() - 4].to_vec(),
        dyn_packed[..dyn_packed.len() - 1].to_vec(),
        bad_payload,
    ];
    for back in 1..=4 {
        let mut flipped = dyn_packed.clone();
        let idx = flipped.len() - back;
        flipped[idx] ^= 0x01;
        broken.push(flipped);
    }
    let mut out = vec![FILL; dyn_raw.len() + GUARD];
    for (i, bad) in broken.iter().enumerate() {
        out.fill(FILL);
        let p = d.zlib_plain(bad, &mut out[..dyn_raw.len()]);
        assert!(p.is_err(), "plain accepted broken #{i}");
        assert!(out[dyn_raw.len()..].iter().all(|&b| b == FILL), "plain overrun broken #{i}");
        if has_bmi2() {
            out.fill(FILL);
            let b = d.zlib_bmi2(bad, &mut out[..dyn_raw.len()]).unwrap();
            assert_eq!(b, p, "bmi2 broken #{i} error mismatch");
            assert!(out[dyn_raw.len()..].iter().all(|&b| b == FILL), "bmi2 overrun broken #{i}");
        }
    }
    assert_all_match(&mut d, "recover-after-broken", &dyn_packed, &dyn_raw);
}

/// Measures plain vs BMI2/AVX2 zlib decompression throughput (MiB/s) on 64 KiB game-like streams in a few seconds.
#[test]
#[ignore = "timing comparison for plain vs BMI2/AVX2 zlib; run with --release -- --ignored --nocapture"]
fn bmi2_zlib_speed_comparison() {
    assert!(has_bmi2(), "processor does not report AVX2 + BMI2");
    const CHUNK: usize = 64 << 10;
    const STREAMS: usize = 128; // 8 MiB unpacked corpus
    const ROUNDS: usize = 4;
    const PASSES_PER_ROUND: usize = 8; // 256 MiB unpacked per implementation

    let corpus: Vec<(Vec<u8>, Vec<u8>)> = (0..STREAMS)
        .map(|i| {
            let raw = if i.is_multiple_of(8) {
                let src = include_bytes!("reads.rs");
                src.iter().copied().cycle().take(CHUNK).collect()
            } else {
                game_like_block(CHUNK, 0x1000 + i as u64)
            };
            let packed = zlib_pack(&raw, 6);
            (packed, raw)
        })
        .collect();
    let total_raw: usize = corpus.iter().map(|(_, r)| r.len()).sum();
    let total_packed: usize = corpus.iter().map(|(p, _)| p.len()).sum();
    let mut d = Decompressor::new().unwrap();
    let mut out = vec![0u8; CHUNK];

    // Warm up both paths and verify byte-exact parity on the benchmark corpus.
    for (packed, raw) in &corpus {
        assert_eq!(d.zlib_plain(packed, &mut out), Ok(raw.len()));
        assert_eq!(&out[..raw.len()], raw.as_slice());
        assert_eq!(d.zlib_bmi2(packed, &mut out).unwrap(), Ok(raw.len()));
        assert_eq!(&out[..raw.len()], raw.as_slice());
    }

    let (mut plain_ns, mut bmi2_ns) = (0u128, 0u128);
    let mut sink = 0u64;
    for round in 0..ROUNDS {
        let order = if round.is_multiple_of(2) { [false, true] } else { [true, false] };
        for use_bmi2 in order {
            let began = Instant::now();
            for _ in 0..PASSES_PER_ROUND {
                for (packed, raw) in &corpus {
                    let n = if use_bmi2 {
                        d.zlib_bmi2(packed, &mut out).unwrap().unwrap()
                    } else {
                        d.zlib_plain(packed, &mut out).unwrap()
                    };
                    sink = sink.wrapping_add(out[n - 1] as u64 + raw.len() as u64);
                }
            }
            let elapsed = began.elapsed().as_nanos();
            if use_bmi2 { bmi2_ns += elapsed; } else { plain_ns += elapsed; }
        }
    }
    std::hint::black_box(sink);

    let mib = (total_raw * PASSES_PER_ROUND * ROUNDS) as f64 / (1024.0 * 1024.0);
    let plain_mibs = mib / (plain_ns as f64 * 1e-9);
    let bmi2_mibs = mib / (bmi2_ns as f64 * 1e-9);
    let pct = (bmi2_mibs / plain_mibs - 1.0) * 100.0;
    println!(
        "libdeflate 64 KiB streams ({:.2}x ratio, {:.0} MiB each): plain = {plain_mibs:.1} MiB/s, bmi2/avx2 = {bmi2_mibs:.1} MiB/s ({pct:+.1} %)",
        total_raw as f64 / total_packed as f64,
        mib,
    );
}
