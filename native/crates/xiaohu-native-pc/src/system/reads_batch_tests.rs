use super::super::files::tests::{Folder, bytes, stream};
use super::*;

fn mk_read(from: Source, stored: usize, packing: Packing, out: &mut [u8]) -> Read {
    Read { from, stored: stored as u32, packing, to: out.as_mut_ptr() as usize, bytes: out.len() as u32, kept: None }
}

/// A coalesced batch lowers priority once before unpacking and restores `READS_AT` once after the batch (never per piece),
/// skips OS calls when already at `READS_AT` or on non-worker threads, and still raises to `READS_AT` for fallback disk reads.
#[test]
fn priority_is_set_once_for_a_batch_and_protects_disk_reads() {
    let folder = Folder::new("reads-batch-prio");
    let whole: Vec<Vec<u8>> = (0..6).map(|i| bytes(18_000 + i * 500, i as u32 + 50)).collect();
    let (mut all, mut places) = (bytes(31, 9), Vec::new());
    for (i, says) in whole.iter().enumerate() {
        let (packed, packing) = if i == 2 { (says.clone(), Packing::None) } else { (stream(says), Packing::Stream) };
        places.push((all.len() as u64, packed.len(), packing));
        all.extend(packed);
        all.extend([0xEE; 8]);
    }
    all.truncate(all.len() - 8);
    let file = folder.file("batch.bin", &all).file();
    let ours = Reads::new(1, None);

    let run_batch = |room: &mut Room, src: &'static File| {
        let left = Arc::new(Left::default());
        left.add(whole.len());
        let mut out: Vec<Vec<u8>> = whole.iter().map(|says| vec![0; says.len()]).collect();
        let mut reads = out.iter_mut().zip(&places).map(|(out, &(at, stored, packing))| {
            Underway::new(mk_read(Source::File(src, at), stored, packing, out), left.clone())
        });
        let first = reads.next().unwrap();
        ours.finish_all(first, reads.collect(), room);
        assert!(left.none());
        (out, left.failed.load(SeqCst))
    };

    // Helper worker at BELOW_NORMAL: 5 packed pieces + 1 plain piece -> exactly 2 transitions (down once, back up once).
    let mut helper = Room::for_worker();
    helper.unpacks_at = Some(THREAD_PRIORITY_BELOW_NORMAL);
    let (out, failed) = run_batch(&mut helper, file);
    assert_eq!((failed, helper.now_at, helper.transitions), (0, Some(READS_AT), 2));
    assert!(out.iter().enumerate().all(|(i, got)| *got == whole[i]));

    // Worker whose unpack priority already equals READS_AT (e.g. late primary under eight_as_four): 0 transitions.
    let mut same = Room::for_worker();
    same.unpacks_at = Some(READS_AT);
    let (_, failed) = run_batch(&mut same, file);
    assert_eq!((failed, same.now_at, same.transitions), (0, Some(READS_AT), 0));

    // Non-worker thread (reads::now()): never changes thread priority (0 transitions).
    let mut caller = Room::default();
    let (_, failed) = run_batch(&mut caller, file);
    assert_eq!((failed, caller.now_at, caller.transitions), (0, None, 0));

    // Single damaged piece inside a batch triggers a fallback Source::File read at READS_AT, then returns cleanly to READS_AT.
    let mut bad = all.clone();
    bad[places[3].0 as usize + 500] ^= 0x40;
    let bad_file = folder.file("bad.bin", &bad).file();
    let mut retry = Room::for_worker();
    retry.unpacks_at = Some(THREAD_PRIORITY_BELOW_NORMAL);
    let (_, failed) = run_batch(&mut retry, bad_file);
    assert_eq!((failed, retry.now_at), (1, Some(READS_AT)));
    assert!(retry.transitions > 2, "fallback disk read must raise back to READS_AT");
}

/// `ahead` restores the caller's thread priority even when the closure unwinds with a panic.
#[test]
fn ahead_restores_priority_even_after_a_panic() {
    // SAFETY: this thread's own priority.
    let at = || unsafe { GetThreadPriority(GetCurrentThread()) };
    let restored = std::thread::spawn(move || {
        assert!(stand(THREAD_PRIORITY_BELOW_NORMAL));
        let panicked = std::panic::catch_unwind(|| {
            ahead(|| {
                assert_eq!(at(), READS_AT);
                panic!("simulated panic under lock");
            });
        });
        assert!(panicked.is_err());
        at()
    })
    .join()
    .unwrap();
    assert_eq!(restored, THREAD_PRIORITY_BELOW_NORMAL);
}

/// A coalesced prepared batch matches single-piece reads byte for byte,
/// and raises back to `READS_AT` before `from_prepared` if an earlier piece failed CRC and unpacked at `BELOW_NORMAL`.
#[test]
fn prepared_batch_after_crc_failure_restores_priority_and_matches_single_reads() {
    use super::super::prepared::{self, Prepared, Writer};

    let folder = Folder::new("reads-batch-prep-prio");
    let whole: Vec<Vec<u8>> = (0..4).map(|i| bytes(20_480 + i * 512, i as u32 + 70)).collect();
    let (mut all, mut places) = (bytes(512, 4), Vec::new());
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
    // Corrupt piece 0 in `part-000.bin` so piece 0 fails CRC and falls back to unpacking at `BELOW_NORMAL`,
    // while pieces 1..4 remain valid in the same coalesced `finish_all` batch.
    let part = kept.join("part-000.bin");
    let mut disk = std::fs::read(&part).unwrap();
    disk[64 + 128] ^= 0xFF;
    std::fs::write(&part, &disk).unwrap();

    let run = |together: bool, batches: bool| {
        let ours = Reads { batches, ..Reads::new(1, None) };
        let prep = Prepared::new(kept.clone(), 0);
        drop(prep.begin());
        assert!(ours.prepared.set(prep).is_ok());
        let prep = ours.prepared.get().unwrap();
        let left = Arc::new(Left::default());
        left.add(whole.len());
        let mut out: Vec<Vec<u8>> = whole.iter().map(|s| vec![0xCC; s.len()]).collect();
        let reads: Vec<Underway> = out
            .iter_mut()
            .enumerate()
            .map(|(i, buf)| {
                let r = mk_read(Source::File(file, places[i].0), places[i].1, Packing::Stream, buf);
                Underway::new(Read { kept: prep.look(&r), ..r }, left.clone())
            })
            .collect();
        let mut helper = Room::for_worker();
        helper.unpacks_at = Some(THREAD_PRIORITY_BELOW_NORMAL);
        if together {
            let mut lanes = Lanes::default();
            lanes.add(SOON, reads.into_iter());
            let (lane, first) = lanes.take().unwrap();
            let behind = lanes.behind(lane, &first.read);
            assert_eq!(behind.len(), whole.len() - 1);
            ours.finish_all(first, behind, &mut helper);
        } else {
            reads.into_iter().for_each(|one| ours.finish(one, None, &mut helper));
        }
        assert!(left.none() && left.failed.load(SeqCst) == 0);
        assert_eq!(helper.now_at, Some(READS_AT));
        (out, helper.transitions, ours.counts.kept.load(Relaxed))
    };

    let (single_out, _, single_kept) = run(false, false);
    assert_eq!((&single_out, single_kept), (&whole, 3));
    for batches in [false, true] {
        let (batch_out, batch_transitions, batch_kept) = run(true, batches);
        assert_eq!((&batch_out, batch_kept), (&whole, 3), "{batches}");
        // Piece 0 lowers to BELOW_NORMAL to unpack fallback, then piece 1 restores READS_AT before `from_prepared`.
        assert_eq!(batch_transitions, 2, "{batches}");
    }
}

/// `complete_all` matches single-piece `complete` byte for byte across multiple `Left` streams, clears every `places` entry,
/// and reports identical counts including failures.
#[test]
fn batch_completion_matches_single_reads_across_streams_and_clears_places() {
    let folder = Folder::new("reads-batch-complete");
    let whole: Vec<Vec<u8>> = (0..6).map(|i| bytes(16_384 + i * 256, i as u32 + 90)).collect();
    let (mut all, mut places) = (bytes(32, 8), Vec::new());
    for says in &whole {
        let packed = stream(says);
        places.push((all.len() as u64, packed.len()));
        all.extend(packed);
        all.extend([0xEE; 8]);
    }
    all.truncate(all.len() - 8);
    // Corrupt piece 4 (in stream B) to verify per-stream failure accounting.
    all[places[4].0 as usize + 400] ^= 0x40;
    let file = folder.file("multi.bin", &all).file();

    let run = |together: bool| {
        let ours = Reads { batches: true, ..Reads::new(1, None) };
        let (left_a, left_b) = (Arc::new(Left::default()), Arc::new(Left::default()));
        left_a.add(3);
        left_b.add(3);
        let mut out: Vec<Vec<u8>> = whole.iter().map(|s| vec![0xAA; s.len()]).collect();
        let mut reads: Vec<Underway> = out
            .iter_mut()
            .enumerate()
            .map(|(i, buf)| {
                let left = if i < 3 { left_a.clone() } else { left_b.clone() };
                let mut u = Underway::new(mk_read(Source::File(file, places[i].0), places[i].1, Packing::Stream, buf), left);
                u.number = i as u64 + 1;
                ours.places().add(u.read.to, u.number, u.read.bytes as usize);
                u
            })
            .collect();
        let mut room = Room::for_worker();
        room.unpacks_at = Some(THREAD_PRIORITY_BELOW_NORMAL);
        if together {
            let first = reads.remove(0);
            ours.finish_all(first, reads, &mut room);
        } else {
            reads.into_iter().for_each(|one| ours.finish(one, None, &mut room));
        }
        assert!(left_a.none() && left_b.none());
        assert_eq!(room.now_at, Some(READS_AT));
        for buf in &out {
            assert!(!ours.places().any_in(buf.as_ptr() as usize, buf.len()), "places entry leaked");
        }
        (
            out,
            left_a.failed.load(SeqCst),
            left_b.failed.load(SeqCst),
            ours.counts.reads.load(Relaxed),
            ours.counts.failed.load(Relaxed),
        )
    };

    let single = run(false);
    let batch = run(true);
    assert_eq!(batch, single);
    assert_eq!((batch.1, batch.2, batch.3, batch.4), (0, 1, 6, 1));
    for i in [0, 1, 2, 3, 5] {
        assert_eq!(batch.0[i], whole[i], "piece {i}");
    }
    assert!(batch.0[4].iter().all(|&b| b == 0));
}

/// What is read past Windows' memory for files is the same right in its sectors, from any byte on, and nobody is handed what lies behind the file's end.
#[test]
fn sectors_hold_what_a_read_gives() {
    let folder = Folder::new("reads-sectors");
    let all = bytes(3 * 4096 + 700, 17);
    let at = folder.0.join("s.bin");
    std::fs::write(&at, &all).unwrap();
    let path: Vec<u16> = at.to_str().unwrap().encode_utf16().chain([0]).collect();
    for past in [false, true] {
        let file = File::open(&path, "s.bin").unwrap();
        let file = if past { file.past_the_cache() } else { file };
        let mut sectors = Sectors::default();
        for (at, n) in [(0, 1), (0, all.len()), (4095, 2), (5000, 4096), (4096, 4096), (all.len() - 1, 1)] {
            assert_eq!(sectors.read_once(&file, at as u64, n).unwrap(), &all[at..at + n], "{past}, {at}, {n}");
        }
        for (at, n) in [(all.len() - 1, 2), (0, all.len() + 1), (4096, 3 * 4096), (4 * 4096, 1)] {
            assert!(sectors.read_once(&file, at as u64, n).is_err(), "{past}, {at}, {n}");
        }
    }
}
