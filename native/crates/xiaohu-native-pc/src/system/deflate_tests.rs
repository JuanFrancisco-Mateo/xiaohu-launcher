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
