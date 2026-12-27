//! Unbuffered (`FILE_FLAG_NO_BUFFERING`) SSD reads on low-RAM Windows PCs so
//! once-read streamed assets do not push the title's working set out of RAM
//! through Windows' file cache.

use std::cell::RefCell;
use std::io;
use std::os::windows::fs::FileExt;
use std::sync::{Arc, OnceLock};

/// Largest logical sector on standard Windows volumes, and a page size.
const SECTOR: usize = 4096;
/// Maximum unbuffered read size per call (1 MiB thread-local aligned scratch).
const PIECE: usize = 1 << 20;
/// Auto-enable below 22 GiB reported physical RAM (16 GB reports ~15 GiB;
/// 24 GB reports ~23 GiB and stays cached).
const ENOUGH_RAM_GIB: u64 = 22;

fn wanted(asked: Option<bool>, ram_gib: Option<u64>, wine: bool) -> bool {
    asked.unwrap_or(!wine && ram_gib.is_some_and(|gib| gib < ENOUGH_RAM_GIB))
}

/// Whether SSD reads bypass Windows' file cache (`XIAOHU_DSTORAGE_DIRECT` /
/// `VICTORY_DSTORAGE_DIRECT`; default ON on native Windows with <22 GiB RAM).
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let ram_gib = super::total_ram_gib();
        let on = wanted(
            xiaohu_core::switch::asked_either("XIAOHU_DSTORAGE_DIRECT", "VICTORY_DSTORAGE_DIRECT"),
            ram_gib,
            xiaohu_core::commit::on_wine(),
        );
        if on {
            tracing::info!(
                ram_gib,
                "dstorage: SSD reads bypass Windows' file cache to preserve RAM for the title \
                 (XIAOHU_DSTORAGE_DIRECT=0 reads through the file cache)"
            );
        }
        on
    })
}

/// Reopens an open file handle with independent `share` and `flags`.
pub(super) fn reopen(file: &std::fs::File, share: u32, flags: u32) -> io::Result<std::fs::File> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::ReOpenFile;
    const GENERIC_READ: u32 = 0x8000_0000;
    // SAFETY: `file` is a live handle; the returned handle belongs solely to the caller.
    let handle = unsafe { ReOpenFile(file.as_raw_handle(), GENERIC_READ, share, flags) };
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: freshly created handle owned exclusively by this `File`.
    Ok(unsafe { std::fs::File::from_raw_handle(handle) })
}

/// Returns `true` when `error` indicates a permanent refusal of unbuffered I/O
/// rather than a transient scratch OOM, kernel resource shortage, or transient
/// device error.
pub(super) fn refused(error: &io::Error) -> bool {
    let code = error.raw_os_error();
    !(code.is_none() && error.kind() == io::ErrorKind::OutOfMemory)
        && !super::is_transient_resource_error(code)
        && !super::is_transient_device_error(code)
}

/// [`refused`] for a read of `size` bytes at `offset`: reads extending past
/// EOF are not treated as driver refusals.
pub(super) fn refused_read(
    error: &io::Error,
    offset: u64,
    size: usize,
    file_len: impl FnOnce() -> io::Result<u64>,
) -> bool {
    let end = offset.checked_add(size as u64);
    refused(error) && file_len().is_ok_and(|len| end.is_some_and(|end| end <= len))
}

/// Lazily opened unbuffered handle alongside a primary cached handle.
pub(super) enum Beside {
    No,
    Wanted,
    Open(Arc<std::fs::File>),
}

impl Beside {
    pub(super) fn of_seeks(seeks: Option<bool>, wanted: bool) -> Self {
        if wanted && seeks == Some(false) { Self::Wanted } else { Self::No }
    }

    pub(super) fn of(file: &std::fs::File, wanted: bool) -> Self {
        Self::of_seeks(wanted.then(|| super::seek_penalty(file)).flatten(), wanted)
    }

    pub(super) fn get(&mut self, open: impl FnOnce() -> io::Result<std::fs::File>) -> Option<Arc<std::fs::File>> {
        if matches!(self, Self::Wanted) {
            match open() {
                Ok(file) => *self = Self::Open(Arc::new(file)),
                Err(error) if refused(&error) => self.stop(&error, "dstorage"),
                Err(_) => {}
            }
        }
        match self {
            Self::Open(file) => Some(Arc::clone(file)),
            Self::No | Self::Wanted => None,
        }
    }

    pub(super) fn stop(&mut self, error: &io::Error, label: &str) {
        if !matches!(self, Self::No) {
            tracing::debug!(%error, "{label}: unbuffered reads disabled for this file; using file cache");
            *self = Self::No;
        }
    }
}

#[derive(Clone, Copy)]
#[repr(align(4096))]
struct Sector(#[allow(dead_code)] [u8; SECTOR]);

thread_local! {
    static ROOM: RefCell<Vec<Sector>> = const { RefCell::new(Vec::new()) };
}

fn read_with(
    out: &mut [u8],
    offset: u64,
    read: impl FnMut(&mut [u8], u64) -> io::Result<usize>,
) -> io::Result<()> {
    ROOM.with_borrow_mut(|room| {
        if room.is_empty() {
            room.try_reserve_exact(PIECE / SECTOR).map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
            room.resize(PIECE / SECTOR, Sector([0; SECTOR]));
        }
        // SAFETY: contiguous initialized `[u8; 4096]` elements with no padding.
        let buf = unsafe { std::slice::from_raw_parts_mut(room.as_mut_ptr().cast::<u8>(), size_of_val(&room[..])) };
        fill(buf, out, offset, read)
    })
}

/// Fills `out` from `offset` on an overlapped `FILE_FLAG_NO_BUFFERING` handle.
pub(super) fn read_overlapped(file: &std::fs::File, out: &mut [u8], offset: u64) -> io::Result<()> {
    read_with(out, offset, |buf, at| super::read_overlapped(file, buf, at))
}

/// Fills `out` from `offset` on a synchronous `FILE_FLAG_NO_BUFFERING` handle.
pub(super) fn read_sync(file: &std::fs::File, out: &mut [u8], offset: u64) -> io::Result<()> {
    read_with(out, offset, |buf, at| file.seek_read(buf, at))
}

/// Fills `out` from `offset` with reads of whole sectors into `room` (whose
/// length is a non-zero multiple of `SECTOR`). The last sector of a file may
/// come back short.
fn fill(
    room: &mut [u8],
    out: &mut [u8],
    offset: u64,
    mut read: impl FnMut(&mut [u8], u64) -> io::Result<usize>,
) -> io::Result<()> {
    let mut done = 0;
    while done < out.len() {
        let at = offset.checked_add(done as u64).ok_or(io::ErrorKind::UnexpectedEof)?;
        let skip = (at % SECTOR as u64) as usize;
        let want = (skip + (out.len() - done).min(room.len())).next_multiple_of(SECTOR).min(room.len());
        let got = read(&mut room[..want], at - skip as u64)?.min(want);
        let new = got.saturating_sub(skip).min(out.len() - done);
        if new == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        out[done..done + new].copy_from_slice(&room[skip..skip + new]);
        done += new;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_low_ram_native_windows_enables_direct_reads_by_default() {
        for (ram, expected) in [
            (Some(7), true),
            (Some(15), true),
            (Some(16), true),
            (Some(19), true),
            (Some(23), false),
            (Some(31), false),
            (None, false),
        ] {
            assert_eq!(wanted(None, ram, false), expected, "{ram:?} GiB");
            assert!(!wanted(None, ram, true), "{ram:?} GiB under Wine");
            for wine in [false, true] {
                assert!(wanted(Some(true), ram, wine));
                assert!(!wanted(Some(false), ram, wine));
            }
        }
    }

    #[test]
    fn transient_errors_do_not_permanently_disable_direct_reads() {
        let oom = io::Error::from(io::ErrorKind::OutOfMemory);
        assert_eq!(oom.raw_os_error(), None);
        assert!(!refused_read(&oom, 0, 100, || panic!("should not query len")));
        for code in [1450, 8, 14, 1451, 1452, 1453, 1455, 21, 170, 1117] {
            assert!(!refused_read(&io::Error::from_raw_os_error(code), 0, 100, || Ok(100)), "code {code}");
        }
        let refusal = io::Error::from_raw_os_error(87);
        assert!(refused_read(&refusal, 0, 100, || Ok(100)));
        assert!(!refused_read(&refusal, 1, 100, || Ok(100)));
    }

    fn content(len: usize) -> Vec<u8> {
        (0..len as u32).map(|i| i.wrapping_mul(2_654_435_761).to_be_bytes()[0]).collect()
    }

    fn drive(content: &[u8], most: usize) -> impl FnMut(&mut [u8], u64) -> io::Result<usize> + '_ {
        move |buf, at| {
            assert!(at.is_multiple_of(SECTOR as u64) && buf.len().is_multiple_of(SECTOR) && !buf.is_empty());
            let from = &content[content.len().min(at as usize)..];
            let n = from.len().min(buf.len()).min(most);
            buf[..n].copy_from_slice(&from[..n]);
            Ok(n)
        }
    }

    #[test]
    fn any_range_comes_from_whole_sectors() {
        let data = content(12 * SECTOR + 100);
        let end = data.len();
        let mut room = vec![0xEE; 4 * SECTOR];
        for most in [usize::MAX, SECTOR, SECTOR + 512, 3 * SECTOR + 1] {
            for (at, len) in [
                (0, 0),
                (0, 1),
                (0, SECTOR),
                (1, SECTOR),
                (SECTOR - 1, 2),
                (511, 513),
                (SECTOR, 4 * SECTOR),
                (3, 4 * SECTOR),
                (4 * SECTOR - 1, 2),
                (100, 9 * SECTOR),
                (end - 1, 1),
                (end - 5000, 5000),
                (0, end),
            ] {
                let mut out = vec![0xA5; len];
                fill(&mut room, &mut out, at as u64, drive(&data, most)).unwrap();
                assert_eq!(out, data[at..at + len], "most {most}, {len} bytes at {at}");
            }
            let err = fill(&mut room, &mut [0; 2], end as u64 - 1, drive(&data, most)).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
        }
    }

    #[test]
    fn beside_only_activates_on_no_seek_penalty_and_stops_on_refusal() {
        assert!(matches!(Beside::of_seeks(Some(true), true), Beside::No));
        assert!(matches!(Beside::of_seeks(None, true), Beside::No));
        assert!(matches!(Beside::of_seeks(Some(false), false), Beside::No));
        let mut beside = Beside::of_seeks(Some(false), true);
        assert!(matches!(beside, Beside::Wanted));
        // Transient error leaves it Wanted so a later read can retry.
        assert!(beside.get(|| Err(io::Error::from_raw_os_error(1450))).is_none());
        assert!(matches!(beside, Beside::Wanted));
        // Permanent driver refusal transitions to No.
        assert!(beside.get(|| Err(io::Error::from_raw_os_error(87))).is_none());
        assert!(matches!(beside, Beside::No));
    }
}
