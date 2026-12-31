//! What Windows can still promise of memory (its "commit"): the PC's own and the page files, for all programs together. At its end every request for
//! memory fails, and the game ends soon after.
//!
//! What lies on the card counts there as well, byte for byte: Windows keeps a place for it, in case it has to go. So textures that are only kept for the
//! next one who wants them ([`super::files`]) can take the last of a PC's memory while a large card has plenty. Here is how much of them may stay.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::time::Instant;

use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;
/// So much of it is left to what cannot wait, by the textures nobody shows.
const FLOOR: u64 = 4 * GIB;
/// The player is told from here on.
const LITTLE: u64 = 3 * GIB / 2;
/// After a request that failed, only what is there at the moment counts, for so long: Windows takes its time to make a page file larger.
const DOUBT: u64 = 60_000;

/// Milliseconds since the first question.
fn now() -> u64 {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    BEGAN.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Until then the page files' growth does not count.
static DOUBTED: AtomicU64 = AtomicU64::new(0);
/// A request failed for good and nobody has told the player yet.
static REFUSED: AtomicBool = AtomicBool::new(false);
/// Until then one that failed for good counts ([`is_out`]).
static OUT: AtomicU64 = AtomicU64::new(0);

/// Windows had no memory for somebody at that moment: what is only kept goes at once, as far as it has to. Whoever wanted it asks again, and as a rule gets it.
pub(crate) fn refused() {
    DOUBTED.store(now() + DOUBT, Relaxed);
    // (What archives gave is only kept, too. It goes by a thread of its own.)
    crate::system::let_go_of_hot_rpf();
}

/// Somebody asked again for as long as anybody does, and got none.
pub(crate) fn in_vain() {
    OUT.store(now() + DOUBT, Relaxed);
    REFUSED.store(true, Relaxed);
}

/// Whether somebody lately got none however often he asked.
pub(super) fn is_out() -> bool {
    now() < OUT.load(Relaxed)
}

/// Whether Windows refused somebody lately.
pub(super) fn is_in_doubt() -> bool {
    now() < DOUBTED.load(Relaxed)
}

/// `XIAOHU_NATIVE_MEMORY_AGAIN=0`: what is refused for want of memory is asked for once, as before.
fn asks_again() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::system::ram::on("XIAOHU_NATIVE_MEMORY_AGAIN"))
}

/// Has something made that takes memory. Where Windows or the driver has none left for it, those who keep some give it back ([`refused`]; the threads
/// that do so are others than this one), and it is asked for again, for half a second in all. Without it a frame is drawn with what is not there, and that
/// can take the card down. After it was in vain nobody waits like that for a while: the game would stand still.
pub(super) fn again<T>(make: impl Fn() -> windows::core::Result<T>) -> windows::core::Result<T> {
    asked_again(make, |e| e.code() == windows::Win32::Foundation::E_OUTOFMEMORY, || (), &VAIN, [&refused, &in_vain])
}

/// The same of something that says why in words. `gives`: what this thread itself can give back before each time; it holds none of the locks for that.
pub(super) fn again_in_words<T>(make: impl Fn() -> Result<T, String>, gives: impl Fn()) -> Result<T, String> {
    asked_again(make, |why| why.contains("0x8007000E"), gives, &VAIN, [&refused, &in_vain])
}

/// Until then nobody waits: it was in vain just now.
static VAIN: AtomicU64 = AtomicU64::new(0);

fn asked_again<T, E>(make: impl Fn() -> Result<T, E>, none: impl Fn(&E) -> bool, gives: impl Fn(), vain: &AtomicU64, [refused, in_vain]: [&dyn Fn(); 2]) -> Result<T, E> {
    const WAITS: [u64; 4] = [15, 60, 150, 300];
    let is_none = |made: &Result<T, E>| made.as_ref().is_err_and(&none);
    let mut made = make();
    if !is_none(&made) || !asks_again() {
        return made;
    }
    refused();
    if now() < vain.load(Relaxed) {
        return made;
    }
    let began = Instant::now();
    for wait in WAITS {
        std::thread::sleep(std::time::Duration::from_millis(wait));
        gives();
        made = make();
        if !is_none(&made) {
            tracing::warn!("PC renderer: there was no memory left for {} ms", began.elapsed().as_millis());
            return made;
        }
    }
    vain.store(now() + 20_000, Relaxed);
    in_vain();
    made
}

/// Bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Promise {
    /// What can still be promised as things are, and all that can be.
    left: u64,
    all: u64,
    /// What the page files may still grow by.
    more: u64,
}

fn promise() -> Option<Promise> {
    let ram = crate::system::ram::now()?;
    Some(Promise { left: ram.promise, all: ram.promises, more: growth(ram.promises, ram.all) })
}

/// Whether there is so little left that what nobody needs is not to keep any.
pub(super) fn is_low() -> bool {
    promise().is_some_and(|p| p.left + if is_in_doubt() { 0 } else { p.more } < FLOOR)
}

/// How many bytes of textures nobody shows may stay, of `kept` that there are. `spare`: what is free already in heaps that have not gone back yet.
pub(super) fn may_stay(kept: u64, spare: u64) -> u64 {
    let Some(p) = promise() else { return u64::MAX };
    let left = p.left + if now() < DOUBTED.load(Relaxed) { 0 } else { p.more };
    tell(left);
    stays(kept, spare, left)
}

fn stays(kept: u64, spare: u64, left: u64) -> u64 {
    kept.saturating_add(spare).saturating_add(left).saturating_sub(FLOOR)
}

/// How many bytes of textures nobody shows a PC keeps at the most, whatever its card and its page file have room for.
///
/// `XIAOHU_NATIVE_KEPT_TEXTURES_MB=auto`: on a PC with 16 GB or less a gigabyte, and less while Windows could promise hardly any more without a larger page
/// file, for they are part of what makes that grow (as if there were none of them: else some would go, and come again by turns); `<n>`: so many MiB on any
/// PC; `0` or nothing said: as many as there is room for. `XIAOHU_NATIVE_KEPT_TIGHT=1` (off by default): on a PC with 16 GB or less, when
/// `XIAOHU_NATIVE_KEPT_TEXTURES_MB` is unset, caps by the tighter of free physical RAM (with 512 MiB step-up hysteresis) and commit without them, so a large
/// system-managed page file does not hide physical RAM pressure.
/// `kept` and `spare`: as in [`may_stay`].
pub(super) fn may_be_kept(kept: u64, spare: u64) -> u64 {
    static ASKED: OnceLock<Kept> = OnceLock::new();
    let asked = *ASKED.get_or_init(|| {
        let asked = kept_as_with(
            std::env::var("XIAOHU_NATIVE_KEPT_TEXTURES_MB").ok().as_deref(),
            crate::system::ram::is_careful(),
            super::files::kept_tight(),
        );
        if asked != Kept::All {
            let why = if asked == Kept::ByRamAndCommit { "XIAOHU_NATIVE_KEPT_TIGHT" } else { "XIAOHU_NATIVE_KEPT_TEXTURES_MB" };
            tracing::info!("PC renderer: textures nobody shows: {asked:?} ({why})");
        }
        asked
    });
    match asked {
        Kept::All => u64::MAX,
        Kept::Most(bytes) => bytes,
        Kept::ByWhatIsLeft => promise().map_or(GIB, |p| by_what_is_left(without_them(p.left, kept, spare))),
        Kept::ByRamAndCommit => {
            static PHYS_TIER: AtomicU8 = AtomicU8::new(2);
            crate::system::ram::now().map_or(GIB / 2, |ram| {
                let (phys, bytes) = by_ram_and_commit(PHYS_TIER.load(Relaxed), ram.free, ram.promise, kept, spare);
                PHYS_TIER.store(phys, Relaxed);
                bytes
            })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kept {
    All,
    /// Bytes.
    Most(u64),
    ByWhatIsLeft,
    ByRamAndCommit,
}

#[cfg(test)]
fn kept_as(said: Option<&str>, careful: bool) -> Kept {
    kept_as_with(said, careful, false)
}

fn kept_as_with(said: Option<&str>, careful: bool, by_ram: bool) -> Kept {
    match said.map(str::trim) {
        None | Some("") => {
            if by_ram && careful { Kept::ByRamAndCommit } else { Kept::All }
        }
        Some(word) if word.eq_ignore_ascii_case("auto") => {
            if careful { Kept::ByWhatIsLeft } else { Kept::All }
        }
        Some(n) => match n.parse::<u64>() {
            Ok(0) => Kept::All,
            Ok(n) => Kept::Most(n.saturating_mul(MIB)),
            Err(_) => {
                tracing::warn!("PC renderer: XIAOHU_NATIVE_KEPT_TEXTURES_MB={n} says nothing: auto, or how many MiB");
                Kept::All
            }
        },
    }
}

/// What Windows could promise, without a larger page file, if there were none of them: they and the free room in their heaps count in its promise.
fn without_them(left: u64, kept: u64, spare: u64) -> u64 {
    left.saturating_add(kept).saturating_add(spare)
}

fn tier_bytes(tier: u8) -> u64 {
    match tier {
        0 => GIB / 4,
        1 => GIB / 2,
        _ => GIB,
    }
}

fn commit_tier(left: u64) -> u8 {
    match left / GIB {
        0..2 => 0,
        2..4 => 1,
        _ => 2,
    }
}

/// `left`: [`without_them`].
fn by_what_is_left(left: u64) -> u64 {
    tier_bytes(commit_tier(left))
}

/// Tier for physical free RAM with 512 MiB step-up hysteresis so freeing card-backed commit never bounces across the 2 GiB or 4 GiB line.
fn phys_tier_after(was: u8, free: u64) -> u8 {
    const HYSTERESIS: u64 = 512 * MIB;
    if free < 2 * GIB {
        0
    } else if free < 4 * GIB {
        if was == 0 && free < 2 * GIB + HYSTERESIS { 0 } else { 1 }
    } else if was < 2 && free < 4 * GIB + HYSTERESIS {
        1
    } else {
        2
    }
}

fn by_ram_and_commit(was_phys: u8, free_phys: u64, left_commit: u64, kept: u64, spare: u64) -> (u8, u64) {
    let phys = phys_tier_after(was_phys, free_phys);
    let tier = commit_tier(without_them(left_commit, kept, spare)).min(phys);
    (phys, tier_bytes(tier))
}

/// The player hears once that there is hardly any left.
fn tell(left: u64) {
    static TOLD: AtomicBool = AtomicBool::new(false);
    if (left < LITTLE || REFUSED.load(Relaxed)) && !TOLD.swap(true, Relaxed) {
        crate::panels::notice("Memory", "Windows has almost none left to give. Close other programs or make the page file larger.");
    }
}

/// For the log.
pub(crate) fn line() -> Option<String> {
    let p = promise()?;
    // SAFETY: a question about this program with a structure that says how large it is.
    let ours = unsafe {
        let mut game: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        game.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        (K32GetProcessMemoryInfo(GetCurrentProcess(), &mut game, game.cb) != 0).then_some(game.PagefileUsage as u64)
    }?;
    Some(said(p, ours))
}

fn said(p: Promise, ours: u64) -> String {
    let [left, all, more, ours] = [p.left, p.all, p.more, ours].map(|bytes| bytes >> 20);
    format!("Windows' memory with the page file: {left} MB left of {all} MB (the page file may grow by {more} MB), this program has {ours} MB, the card's included")
}

// ---- The page files ------------------------------------------------------------------------------------------------------------------------

/// What the page files may still grow by. (The space on their drives is looked at every few seconds.)
fn growth(all: u64, memory: u64) -> u64 {
    static FILES: OnceLock<Vec<PageFile>> = OnceLock::new();
    static NEXT: AtomicU64 = AtomicU64::new(0);
    static LAST: AtomicU64 = AtomicU64::new(0);
    let files = FILES.get_or_init(page_files);
    let (now, next) = (now(), NEXT.load(Relaxed));
    if now >= next && NEXT.compare_exchange(next, now + 5000, Relaxed, Relaxed).is_ok() {
        let drives: Vec<_> = files.iter().map(|f| drive(&f.root)).collect();
        LAST.store(growth_of(all, memory, files, &drives), Relaxed);
    }
    LAST.load(Relaxed)
}

/// Its drive (`C:\`) and the most it may have in MiB; none: Windows decides.
#[derive(Debug, PartialEq)]
struct PageFile {
    root: String,
    most: Option<u64>,
}

/// Windows makes a page file it looks after itself up to three times the memory large, and an eighth of its drive. `drives`: size and free space of each
/// file's.
fn growth_of(all: u64, memory: u64, files: &[PageFile], drives: &[Option<(u64, u64)>]) -> u64 {
    let (mut most, mut room, mut roots) = (0u64, 0u64, Vec::new());
    for (file, drive) in files.iter().zip(drives) {
        let Some((size, free)) = *drive else { continue };
        most += file.most.map_or((3 * memory).max(4 * GIB).min(size / 8), |mib| mib * MIB);
        if !roots.contains(&&file.root) {
            roots.push(&file.root);
            room += free.saturating_sub(8 * GIB);
        }
    }
    most.saturating_sub(all.saturating_sub(memory)).min(room)
}

fn page_files() -> Vec<PageFile> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_MULTI_SZ, RRF_RT_REG_SZ, RegGetValueW};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, name) = (wide(r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management"), wide("PagingFiles"));
    let mut buffer = vec![0u16; 4096];
    let mut bytes = (2 * buffer.len()) as u32;
    // SAFETY: two texts with an end, and room for as many bytes as is said.
    let said = unsafe {
        let kinds = RRF_RT_REG_MULTI_SZ | RRF_RT_REG_SZ;
        RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), name.as_ptr(), kinds, std::ptr::null_mut(), buffer.as_mut_ptr().cast(), &mut bytes)
    };
    if said != 0 {
        return Vec::new();
    }
    let windows = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let text = String::from_utf16_lossy(&buffer[..(bytes as usize / 2).min(buffer.len())]);
    text.split('\0').filter_map(|entry| page_file(entry, &windows)).collect()
}

/// `<path> [<least> <most>]`: without sizes, or with a most of nought, Windows looks after it; `?:\pagefile.sys` lies where Windows does.
fn page_file(entry: &str, windows: &str) -> Option<PageFile> {
    let mut parts = entry.split_whitespace();
    let drive = parts.next()?.get(..2).filter(|d| d.ends_with(':'))?;
    let drive = if drive.starts_with('?') { windows.get(..2)? } else { drive };
    let most = parts.nth(1).and_then(|n| n.parse().ok()).filter(|&n| n > 0);
    Some(PageFile { root: format!(r"{}\", drive.to_ascii_uppercase()), most })
}

/// A drive's size and free space.
fn drive(root: &str) -> Option<(u64, u64)> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = root.encode_utf16().chain([0]).collect();
    let (mut free, mut size) = (0, 0);
    // SAFETY: a text with an end and two places for the answers.
    (unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut size, std::ptr::null_mut()) } != 0).then_some((size, free))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn textures_nobody_shows_go_before_windows_has_nothing_left() {
        // Plenty: all may stay, and more.
        assert!(stays(13 * GIB, 0, 20 * GIB) >= 13 * GIB);
        // A large card, little else: so many go that the floor is free again.
        assert_eq!(stays(13 * GIB, 0, GIB), 10 * GIB);
        assert_eq!(stays(13 * GIB, 0, 0), 9 * GIB);
        // What is free in heaps already is on its way back: not twice.
        assert_eq!(stays(10 * GIB, 3 * GIB, GIB), 10 * GIB);
        assert_eq!(stays(2 * GIB, 0, GIB), 0, "no more than there is");
    }

    #[test]
    fn a_small_pc_keeps_fewer_of_them_if_it_is_asked_to() {
        assert_eq!([None, Some(""), Some("0"), Some("many")].map(|said| kept_as(said, true)), [Kept::All; 4]);
        assert_eq!([true, false].map(|careful| kept_as(Some(" auto "), careful)), [Kept::ByWhatIsLeft, Kept::All]);
        assert_eq!(kept_as(Some("AUTO"), true), Kept::ByWhatIsLeft);
        assert_eq!([true, false].map(|careful| kept_as(Some("768"), careful)), [Kept::Most(768 * MIB); 2]);
        assert_eq!([9 * GIB, 4 * GIB, 4 * GIB - 1, 2 * GIB, GIB, 0].map(by_what_is_left), [GIB, GIB, GIB / 2, GIB / 2, GIB / 4, GIB / 4]);
        // As they come they take from what is left, and that changes nothing.
        for before in [4700 * MIB, 2300 * MIB, 1000 * MIB] {
            let most = by_what_is_left(before);
            assert!((0..=most / MIB).step_by(16).all(|kept| by_what_is_left(without_them(before - kept * MIB, kept * MIB, 0)) == most));
        }
    }

    #[test]
    fn kept_tight_tracks_physical_ram_and_commit_with_hysteresis() {
        // Off by default, and never touches >= 20 GiB PCs; explicit KEPT_TEXTURES_MB always wins.
        assert_eq!(kept_as_with(None, true, false), Kept::All);
        assert_eq!(kept_as_with(None, false, true), Kept::All);
        assert_eq!(kept_as_with(None, true, true), Kept::ByRamAndCommit);
        assert_eq!(kept_as_with(Some(""), true, true), Kept::ByRamAndCommit);
        assert_eq!(kept_as_with(Some("0"), true, true), Kept::All);
        assert_eq!(kept_as_with(Some("768"), true, true), Kept::Most(768 * MIB));
        assert_eq!(kept_as_with(Some("auto"), true, true), Kept::ByWhatIsLeft);

        // Large page file (38 GiB commit left): physical RAM drives the cap with 512 MiB step-up hysteresis.
        let mut phys = 2u8;
        for (free, want_tier, want_bytes) in [
            (5 * GIB, 2, GIB),
            (4 * GIB, 2, GIB),
            (4 * GIB - 1, 1, GIB / 2),
            (4 * GIB + 512 * MIB - 1, 1, GIB / 2),
            (4 * GIB + 512 * MIB, 2, GIB),
            (2 * GIB - 1, 0, GIB / 4),
            (2 * GIB + 512 * MIB - 1, 0, GIB / 4),
            (2 * GIB + 512 * MIB, 1, GIB / 2),
            (4 * GIB + 256 * MIB, 1, GIB / 2),
            (4 * GIB + 512 * MIB, 2, GIB),
        ] {
            let (next, bytes) = by_ram_and_commit(phys, free, 38 * GIB, 512 * MIB, 64 * MIB);
            assert_eq!((next, bytes), (want_tier, want_bytes), "free={free}");
            phys = next;
        }

        // Small/fixed page file: low commit headroom still tightens even when physical RAM is free.
        assert_eq!(by_ram_and_commit(2, 6 * GIB, 1500 * MIB, 0, 0), (2, GIB / 4));
        assert_eq!(by_ram_and_commit(2, 6 * GIB, 3 * GIB, 0, 0), (2, GIB / 2));
    }

    #[test]
    fn what_is_refused_for_want_of_memory_is_asked_for_again() {
        use windows::Win32::Foundation::{E_INVALIDARG, E_OUTOFMEMORY};
        let (asked, vain) = (std::cell::Cell::new(0), AtomicU64::new(0));
        // How often others were to give back, and how often it was for good.
        let told = [const { std::cell::Cell::new(0) }; 2];
        let after = |many: u32, why: windows::core::HRESULT| {
            asked.set(0);
            let make = || {
                asked.set(asked.get() + 1);
                if asked.get() > many { Ok(asked.get()) } else { Err(windows::core::Error::from(why)) }
            };
            // (The other tests of this program are not to hear of it.)
            asked_again(make, |e| e.code() == E_OUTOFMEMORY, || (), &vain, [&|| told[0].set(told[0].get() + 1), &|| told[1].set(told[1].get() + 1)])
        };
        let told = || told.each_ref().map(std::cell::Cell::get);
        assert_eq!((after(0, E_OUTOFMEMORY).unwrap(), told()), (1, [0, 0]));
        // One that passes is no reason to tell the player, nor for frame generation to rest.
        assert_eq!((after(2, E_OUTOFMEMORY).unwrap(), told()), (3, [1, 0]));
        // Another reason does not pass.
        assert!(after(2, E_INVALIDARG).is_err() && asked.get() == 1 && told() == [1, 0]);
        // In vain: the next one does not wait.
        assert!(after(u32::MAX, E_OUTOFMEMORY).is_err() && asked.get() == 5 && told() == [2, 1]);
        assert!(after(2, E_OUTOFMEMORY).is_err() && asked.get() == 1 && told() == [3, 1]);
    }

    #[test]
    fn page_files_grow_as_far_as_they_may() {
        let of = |entry: &str| page_file(entry, "C:").unwrap();
        assert_eq!(of(r"?:\pagefile.sys"), PageFile { root: r"C:\".into(), most: None });
        assert_eq!(of(r"d:\pagefile.sys 0 0"), PageFile { root: r"D:\".into(), most: None });
        assert_eq!(of(r"C:\pagefile.sys 16384 49152"), PageFile { root: r"C:\".into(), most: Some(49152) });
        assert_eq!(page_file("", "C:"), None);
        let (own, chosen) = ([of(r"C:\pagefile.sys")], [of(r"C:\pagefile.sys 16384 16384")]);
        let roomy = [Some((1000 * GIB, 500 * GIB))];
        // 32 GiB of memory and a file of 16: up to 96.
        assert_eq!(growth_of(48 * GIB, 32 * GIB, &own, &roomy), 80 * GIB);
        assert_eq!(growth_of(48 * GIB, 32 * GIB, &chosen, &roomy), 0, "the player's own size");
        assert_eq!(growth_of(48 * GIB, 32 * GIB, &own, &[Some((1000 * GIB, 10 * GIB))]), 2 * GIB, "a full drive");
        assert_eq!(growth_of(48 * GIB, 32 * GIB, &own, &[None]), 0);
        assert_eq!(growth_of(32 * GIB, 32 * GIB, &[], &[]), 0);
    }

    #[test]
    fn the_log_says_how_much_is_left() {
        let p = Promise { left: 900 * MIB, all: 48_742 * MIB, more: 0 };
        let text = "Windows' memory with the page file: 900 MB left of 48742 MB (the page file may grow by 0 MB), this program has 41000 MB, the card's included";
        assert_eq!(said(p, 41_000 * MIB), text);
        let p = promise().expect("Windows' figures");
        assert!(p.left <= p.all && line().is_some());
    }
}
