use super::super::super::files::File;
use super::super::super::files::tests::{Folder, bytes, stream};
use super::super::*;
use super::open_as;

fn same_shard_reads(file: &'static File, to: usize, piece_bytes: u32, count: usize) -> Vec<Read> {
    let mut out = Vec::with_capacity(count);
    for at in 0..2_000u64 {
        let r = Read { from: Source::File(file, at * 64), stored: 1000, packing: Packing::Stream, to, bytes: piece_bytes, kept: None };
        let id = prepared::id(file, at * 64, 1000, piece_bytes, Packing::Stream).unwrap();
        if (id.to_bytes()[0] as usize) & (SHARDS - 1) == 0 {
            out.push(r);
            if out.len() == count {
                break;
            }
        }
    }
    assert_eq!(out.len(), count);
    out
}

/// RAM gating edge cases, soft trimming between 6 GiB and 8 GiB free (`drops == 0`), and hard drop on low commit headroom (`promise < 4 GiB`).
#[test]
fn ram_gating_edge_cases_soft_trim_and_low_promise_drop() {
    let ram = |all, free, promise| Some(Ram { all, free, promise, promises: promise * 2 });
    assert_eq!(choose_cap(Choice::Auto, None, false), 0);
    assert_eq!(choose_cap(Choice::Fixed(GIB), None, false), 0);
    assert_eq!(choose_cap(Choice::Auto, ram(0, 20 * GIB, 20 * GIB), false), 0);
    assert_eq!(choose_cap(Choice::Auto, ram(32 * GIB, 20 * GIB, 5 * GIB), false), 0);
    assert_eq!(choose_cap(Choice::Fixed(GIB), ram(32 * GIB, 20 * GIB, 5 * GIB), false), 0);
    assert_eq!(choose_cap(Choice::Auto, ram(32 * GIB, 8 * GIB, 6 * GIB), false), GIB);
    assert_eq!(choose_cap(Choice::Auto, ram(32 * GIB, 12 * GIB, 6 * GIB), false), 2 * GIB);
    assert_eq!(choose_cap(Choice::Auto, ram(64 * GIB, 16 * GIB, 6 * GIB), false), 3 * GIB);
    // By what is built in, as Windows says it: 16, 24, 32, 48 and 64 GB, with all but 5 GiB of it free at the start.
    let built = |gb: u64| choose_cap(Choice::Auto, ram(gb * GIB - GIB / 2, (gb - 5) * GIB, 30 * GIB), gb <= 16);
    assert_eq!([16, 24, 32, 48, 64].map(built), [0, GIB, 2 * GIB, 3 * GIB, 3 * GIB]);
    // What the player says counts.
    assert_eq!(choose_cap(Choice::Fixed(3 * GIB), ram(24 * GIB, 18 * GIB, 30 * GIB), false), 3 * GIB);
    assert_eq!(choose_cap(Choice::Fixed(GIB), ram(16 * GIB, 10 * GIB, 8 * GIB), true), GIB);

    let folder = Folder::new("hot-rpf-soft-trim");
    let p0 = bytes(32_000, 11);
    let p1 = bytes(32_000, 12);
    let p2 = bytes(32_000, 13);
    let file = open_as(&folder, "levels.rpf", r"g:\levels.rpf", &stream(&p0));
    let mut out = vec![0u8; 32_000];
    let reads = same_shard_reads(file, out.as_mut_ptr() as usize, 32_000, 3);

    // 96,000 bytes per shard holds all 3 entries.
    let cache = HotRpf::new((96_000 * SHARDS) as u64);
    for (r, p) in [(&reads[0], &p0), (&reads[1], &p1), (&reads[2], &p2)] {
        cache.put(r, p);
        cache.put(r, p);
    }
    assert_eq!(cache.used_bytes.load(Relaxed), 96_000);
    // Touch entry 2 so it is most recently used; entries 0 and 1 are older.
    assert_eq!(cache.get(&reads[2], &mut out), Some(32_000));

    // Moderate RAM pressure (`6 GiB <= free < 8 GiB`): soft-trims to 1 entry per shard (`target = 32_000 * SHARDS`) with `drops == 0`.
    let free_for_one = 7 * GIB + (32_000 * SHARDS) as u64 - 96_000;
    cache.apply_ram(Ram { all: 32 * GIB, free: free_for_one, promise: 10 * GIB, promises: 20 * GIB }, 10_000);
    assert_eq!((cache.drops.load(Relaxed), cache.evicted.load(Relaxed), cache.used_bytes.load(Relaxed)), (0, 2, 32_000));
    assert_eq!(cache.get(&reads[0], &mut out), None);
    assert_eq!(cache.get(&reads[1], &mut out), None);
    assert_eq!(cache.get(&reads[2], &mut out), Some(32_000));
    assert_eq!(out, p2);

    // Low commit charge (`promise < 4 GiB`) triggers an immediate hard drop even with plenty of free physical RAM.
    cache.apply_ram(Ram { all: 32 * GIB, free: 12 * GIB, promise: 3 * GIB, promises: 20 * GIB }, 20_000);
    assert_eq!((cache.drops.load(Relaxed), cache.cap_bytes.load(Relaxed), cache.used_bytes.load(Relaxed)), (1, 0, 0));
    assert_eq!(cache.get(&reads[2], &mut out), None);
}

/// A piece that went bad in memory is not given out: it goes, and the next reading brings it back.
#[test]
fn a_piece_that_went_bad_in_memory_is_never_given_out() {
    let folder = Folder::new("hot-rpf-spoilt");
    let payload = bytes(32_000, 51);
    let file = open_as(&folder, "levels.rpf", r"g:\levels.rpf", &stream(&payload));
    let mut out = vec![0u8; 32_000];
    let r = same_shard_reads(file, out.as_mut_ptr() as usize, 32_000, 1)[0];
    let cache = HotRpf::new(16 * MIB);
    assert!(!cache.has(&r));
    cache.put(&r, &payload);
    cache.put(&r, &payload);
    assert!(cache.has(&r) && cache.get(&r, &mut out) == Some(32_000));
    {
        let mut shard = cache.shards[0].lock().unwrap();
        let mut bad = payload.clone();
        bad[20_000] ^= 1;
        shard.entries.values_mut().for_each(|entry| entry.data = Arc::from(bad.as_slice()));
    }
    out.fill(0xEE);
    assert_eq!(cache.get(&r, &mut out), None);
    assert!(out.iter().all(|&byte| byte == 0xEE), "nothing of it was given out");
    assert_eq!((cache.has(&r), cache.used_bytes.load(Relaxed), cache.spoilt.load(Relaxed)), (false, 0, 1));
    assert!(cache.shards[0].lock().unwrap().order.is_empty());
    assert!(cache.line().contains("1 went bad in memory"));
    // (It was seen before, so one reading is enough.)
    cache.put(&r, &payload);
    assert_eq!(cache.get(&r, &mut out), Some(32_000));
    assert_eq!(out, payload);
}

/// Hits make the line of entries no longer, and what was asked for since it came stays longer than what was not.
#[test]
fn hits_do_not_lengthen_the_line_and_count_for_who_stays() {
    let folder = Folder::new("hot-rpf-line");
    let payload = bytes(32_000, 61);
    let file = open_as(&folder, "levels.rpf", r"g:\levels.rpf", &stream(&payload));
    let mut out = vec![0u8; 32_000];
    let reads = same_shard_reads(file, out.as_mut_ptr() as usize, 32_000, 5);
    let cache = HotRpf::new((96_000 * SHARDS) as u64);
    let lays = |r: &Read| {
        cache.put(r, &payload);
        cache.put(r, &payload);
    };
    let there = |all: &[usize]| all.iter().map(|&i| cache.has(&reads[i])).collect::<Vec<_>>();
    reads[..3].iter().for_each(lays);
    for _ in 0..100 {
        assert!(cache.get(&reads[0], &mut out).is_some() && cache.get(&reads[1], &mut out).is_some());
    }
    assert_eq!(cache.shards[0].lock().unwrap().order.len(), 3);
    // The one nobody asked for goes first; then the one that stands in the line for the longest time without having been asked for again.
    lays(&reads[3]);
    assert_eq!(there(&[0, 1, 2, 3]), [true, true, false, true]);
    lays(&reads[4]);
    assert_eq!(there(&[0, 1, 3, 4]), [false, true, true, true]);
    let shard = cache.shards[0].lock().unwrap();
    assert_eq!((shard.order.len(), shard.entries.len(), shard.bytes), (3, 3, 96_000));
}

/// Pieces larger than `shard_cap` or empty slices are skipped without evicting hot entries, and an undersized output buffer misses safely without panicking or counting as a hit.
#[test]
fn oversized_piece_and_undersized_output_buffer_never_evict_or_panic() {
    let folder = Folder::new("hot-rpf-bounds");
    let hot_payload = bytes(32_000, 21);
    let huge_payload = bytes(70_000, 22);
    let file = open_as(&folder, "levels.rpf", r"g:\levels.rpf", &stream(&hot_payload));
    let mut out = vec![0u8; 32_000];
    let to = out.as_mut_ptr() as usize;
    let r_hot = Read { from: Source::File(file, 0), stored: 1000, packing: Packing::Stream, to, bytes: 32_000, kept: None };
    let r_huge = Read { from: Source::File(file, 64), stored: 1000, packing: Packing::Stream, to, bytes: 70_000, kept: None };

    // 64,000 bytes per shard: accepts 32,000-byte piece, rejects 70,000-byte piece.
    let cache = HotRpf::new((64_000 * SHARDS) as u64);
    cache.put(&r_hot, &hot_payload);
    cache.put(&r_hot, &hot_payload);
    assert_eq!(cache.used_bytes.load(Relaxed), 32_000);

    for _ in 0..3 {
        cache.put(&r_huge, &huge_payload);
        cache.put(&r_hot, &[]);
    }
    assert_eq!((cache.used_bytes.load(Relaxed), cache.evicted.load(Relaxed)), (32_000, 0));

    // Undersized output buffer returns None and does not increment hits.
    let mut short = vec![0xEEu8; 16_000];
    assert_eq!(cache.get(&r_hot, &mut short), None);
    assert_eq!(cache.hits.load(Relaxed), 0);

    // Full-sized buffer still hits to the byte.
    assert_eq!(cache.get(&r_hot, &mut out), Some(32_000));
    assert_eq!(out, hot_payload);
    assert_eq!(cache.hits.load(Relaxed), 1);
}

/// A shard locked during `drop_all_no_alloc` clears lazily via `sync_drop` without deadlocking, resets 2-hit `seen` state, and keeps `order` short under heavy repeat hits.
#[test]
fn lazy_drop_sync_clears_contended_shard_and_compacts_order_queue() {
    let folder = Folder::new("hot-rpf-lazy-drop");
    let payload = bytes(32_000, 31);
    let file = open_as(&folder, "levels.rpf", r"g:\levels.rpf", &stream(&payload));
    let mut out = vec![0u8; 32_000];
    let r = Read { from: Source::File(file, 0), stored: 1000, packing: Packing::Stream, to: out.as_mut_ptr() as usize, bytes: 32_000, kept: None };
    let id = prepared::id(file, 0, 1000, 32_000, Packing::Stream).unwrap();

    let cache = HotRpf::new(16 * MIB);
    cache.put(&r, &payload);
    cache.put(&r, &payload);
    assert_eq!(cache.used_bytes.load(Relaxed), 32_000);

    // Hold this shard's lock during `drop_all_no_alloc`: non-blocking `try_lock` skips it and bumps `drop_epoch`.
    let guard = cache.shard_of(id).lock().unwrap();
    cache.drop_all_no_alloc();
    assert_eq!((cache.drops.load(Relaxed), cache.cap_bytes.load(Relaxed), cache.used_bytes.load(Relaxed)), (1, 0, 32_000));
    drop(guard);

    // Once cap recovers, the next `get` runs `sync_drop`, freeing the stale shard entry and subtracting `used_bytes` to 0.
    cache.cap_bytes.store(16 * MIB, Relaxed);
    assert_eq!(cache.get(&r, &mut out), None);
    assert_eq!(cache.used_bytes.load(Relaxed), 0);

    // Because `sync_drop` cleared `seen`, re-admission requires 2 fresh sightings.
    cache.put(&r, &payload);
    assert_eq!(cache.used_bytes.load(Relaxed), 0);
    cache.put(&r, &payload);
    assert_eq!(cache.used_bytes.load(Relaxed), 32_000);

    // Repeated hits do not lengthen `order`.
    for _ in 0..1_500 {
        assert_eq!(cache.get(&r, &mut out), Some(32_000));
    }
    let order_len = cache.shard_of(id).lock().unwrap().order.len();
    assert!(order_len <= 1028, "order queue should have compacted, got {order_len}");
    assert_eq!(out, payload);
}

/// Everything goes though one shard was in somebody's hands and nothing is read any more, and it does not come back while it rests.
#[test]
fn memory_goes_back_without_anybody_reading_and_stays_away_for_a_while() {
    let folder = Folder::new("hot-rpf-gives-back");
    let payload = bytes(32_000, 41);
    let file = open_as(&folder, "levels.rpf", r"g:\levels.rpf", &stream(&payload));
    let mut out = vec![0u8; 32_000];
    let r = Read { from: Source::File(file, 0), stored: 1000, packing: Packing::Stream, to: out.as_mut_ptr() as usize, bytes: 32_000, kept: None };
    let id = prepared::id(file, 0, 1000, 32_000, Packing::Stream).unwrap();
    let full = 16 * MIB;
    let cache = HotRpf::new(full);
    let state = || (cache.cap_bytes.load(Relaxed), cache.used_bytes.load(Relaxed));
    let fill = || {
        cache.put(&r, &payload);
        cache.put(&r, &payload);
    };
    let plenty = Ram { all: 32 * GIB, free: 20 * GIB, promise: 20 * GIB, promises: 40 * GIB };
    fill();
    assert_eq!(state(), (full, 32_000));

    // One shard was busy: the look behind that empties it, with no `get` and no `put`.
    let guard = cache.shard_of(id).lock().unwrap();
    cache.apply_ram(Ram { free: 5 * GIB, ..plenty }, 10_000);
    assert_eq!(state(), (0, 32_000));
    drop(guard);
    cache.finish_drop();
    assert_eq!(state(), (0, 0));

    // It rests: neither much free memory nor a little less than much lets it grow before.
    cache.apply_ram(plenty, 39_999);
    cache.apply_ram(Ram { free: MIN_FREE - 1, ..plenty }, 39_999);
    assert_eq!(state(), (0, 0));
    cache.apply_ram(plenty, 40_000);
    assert_eq!(state(), (full, 0));

    // Whoever may wait for nobody only says that it is gone; then it rests for a minute.
    fill();
    assert_eq!(state(), (full, 32_000));
    cache.rests();
    cache.closes();
    assert_eq!(state(), (0, 32_000));
    assert_eq!(cache.get(&r, &mut out), None);
    cache.finish_drop();
    cache.apply_ram(plenty, REFUSED_MS - 1);
    assert_eq!(state(), (0, 0));
}

/// What Windows can still promise is a bound of its own: the cache does not take the last of it, though much memory is free.
#[test]
fn what_windows_can_promise_bounds_it_too() {
    let cache = HotRpf::new(3 * GIB);
    let ram = |free, promise| Ram { all: 32 * GIB, free, promise, promises: 40 * GIB };
    let cap = || cache.cap_bytes.load(Relaxed);
    cache.apply_ram(ram(20 * GIB, 5 * GIB + GIB / 2), 0);
    assert_eq!(cap(), GIB / 2);
    // (Not again at once: only when there is more than it was made smaller for.)
    cache.apply_ram(ram(20 * GIB, 6 * GIB + GIB / 2), 0);
    assert_eq!(cap(), GIB / 2);
    cache.apply_ram(ram(20 * GIB, 8 * GIB), 0);
    assert_eq!(cap(), 2 * GIB);
    cache.apply_ram(ram(20 * GIB, 20 * GIB), 0);
    assert_eq!((cap(), cache.drops.load(Relaxed)), (3 * GIB, 0));
}

/// A concurrent OOM close is never undone by a trim or left open while resting.
#[test]
fn trim_and_rest_never_reopen_a_closed_cache() {
    let cache = HotRpf::new(2 * GIB);
    cache.closes();
    cache.trim_to(GIB);
    assert_eq!(cache.cap_bytes.load(Relaxed), 0);

    let cache = HotRpf::new(2 * GIB);
    cache.rests();
    cache.apply_ram(Ram { all: 32 * GIB, free: 20 * GIB, promise: 20 * GIB, promises: 40 * GIB }, 0);
    assert_eq!((cache.cap_bytes.load(Relaxed), cache.drops.load(Relaxed)), (0, 1));
}
