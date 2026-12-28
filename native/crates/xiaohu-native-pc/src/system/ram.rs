//! The memory of the PC as every part of this program that goes by it sees it: how much there is, how much of it is free, and how much Windows can still
//! promise (memory and page file together, for everybody).
//!
//! `XIAOHU_NATIVE_PRETEND_RAM_MB=<n>`: a PC with more takes itself for one with so many, and what is free counts as if the rest were not built in. For trying what
//! a small PC does on a large one. (What Windows itself does when it runs short does not come with it: for that, something else has to hold the memory.)
use std::sync::OnceLock;

use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// Bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ram {
    pub(crate) all: u64,
    pub(crate) free: u64,
    /// What Windows can still promise as things are, and all that it could.
    pub(crate) promise: u64,
    pub(crate) promises: u64,
}

/// None: Windows does not say.
pub(crate) fn now() -> Option<Ram> {
    // SAFETY: a plain question with a structure that says how large it is.
    let said = unsafe {
        let mut all: MEMORYSTATUSEX = std::mem::zeroed();
        all.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut all) != 0).then_some(all)
    }?;
    let is = Ram { all: said.ullTotalPhys, free: said.ullAvailPhys, promise: said.ullAvailPageFile, promises: said.ullTotalPageFile };
    Some(pretended().map_or(is, |most| is.with_only(most)))
}

/// How much the PC has. (That does not change.)
pub(crate) fn all() -> u64 {
    static ALL: OnceLock<u64> = OnceLock::new();
    *ALL.get_or_init(|| now().map_or(0, |ram| ram.all))
}

/// Whether it is one with 16 GB or less. (Windows says a little less than what is built in, and with graphics in the processor up to 4 GB less.)
pub(crate) fn is_small() -> bool {
    small(all())
}

/// Whether we keep less in memory for later, as a PC with 16 GB or less wants it (`XIAOHU_NATIVE_SMALL_PC=0`: as much as on any other).
pub(crate) fn is_careful() -> bool {
    static IS: OnceLock<bool> = OnceLock::new();
    *IS.get_or_init(|| {
        let is = is_small() && on("XIAOHU_NATIVE_SMALL_PC");
        if is {
            tracing::info!("system: a PC with little memory: less is kept for later");
        }
        is
    })
}

fn small(all: u64) -> bool {
    (1..20 << 30).contains(&all)
}

fn pretended() -> Option<u64> {
    static MOST: OnceLock<Option<u64>> = OnceLock::new();
    *MOST.get_or_init(|| {
        let mib: u64 = std::env::var("XIAOHU_NATIVE_PRETEND_RAM_MB").ok()?.trim().parse().ok().filter(|mib| *mib >= 2048)?;
        tracing::info!("system: this PC is taken for one with {mib} MiB of memory");
        Some(mib << 20)
    })
}

impl Ram {
    fn with_only(self, most: u64) -> Ram {
        let less = self.all.saturating_sub(most);
        let [all, free, promise, promises] = [self.all, self.free, self.promise, self.promises].map(|bytes| bytes.saturating_sub(less));
        Ram { all, free, promise, promises }
    }
}

/// Whether a part of this program that is on by itself is not turned off (`<name>=0`).
pub(crate) fn on(name: &str) -> bool {
    std::env::var_os(name).is_none() || xiaohu_native_core::switch::on(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    #[test]
    fn a_large_pc_can_take_itself_for_a_small_one() {
        let is = Ram { all: 32 * GIB, free: 20 * GIB, promise: 30 * GIB, promises: 48 * GIB };
        assert_eq!(is.with_only(16 * GIB), Ram { all: 16 * GIB, free: 4 * GIB, promise: 14 * GIB, promises: 32 * GIB });
        assert_eq!(is.with_only(8 * GIB).free, 0);
        assert_eq!(is.with_only(64 * GIB), is, "not for a larger one");
    }

    #[test]
    fn a_pc_with_sixteen_is_a_small_one() {
        assert!(small(16 * GIB) && small(12 * GIB) && !small(24 * GIB) && !small(31 * GIB));
        assert!(!small(0), "nobody knows");
        assert!(now().is_some_and(|ram| ram.free <= ram.all && ram.promise <= ram.promises));
    }
}
