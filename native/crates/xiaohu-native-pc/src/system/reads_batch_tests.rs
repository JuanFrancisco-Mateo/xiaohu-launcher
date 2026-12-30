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
