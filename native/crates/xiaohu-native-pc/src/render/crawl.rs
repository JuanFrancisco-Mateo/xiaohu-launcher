//! A card that reads what the processor wrote into its memory hundreds of times too slowly (`docs/PC_RENDER.md`, "Crawling").
//!
//! On a few PCs a frame takes the card a second or two where it should take twenty milliseconds, and all of that is in programs that read buffers.
//! One of them had half a frame a second, and 54 once what the processor writes went to the card by copies ([`super::carry`]). Why such a PC is so
//! is not known, and nothing it says of itself tells it apart. So it is seen by what the card takes: the next start on that PC goes by copies, and if
//! that does not help, none after it does. Another driver or Windows is tried anew.
//!
//! Such a PC is so from the first picture of the world on. A card that went well for minutes and then crawls is a full one: copies are no help there,
//! so nothing is written down. And NVIDIA's cards under Wine never go by copies for a note's sake: the frames' data is ordinary memory then, which
//! they can read wrong in places (`XIAOHU_NATIVE_CRAWL_WELL_GUARD=0` reverts both guards).
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};

/// A frame that takes the card so many milliseconds is no slow card's. (One such PC had 3.5 to 4 frames a second, whatever the picture's size, and 30
/// with the same version an hour later.)
const CRAWLS: f64 = 180.0;

/// After so many looks without a crawl it is not the kind of PC that reads badly. (A look every few seconds; the menu's count too.)
const WELL: u32 = 30;

static FILE: OnceLock<PathBuf> = OnceLock::new();
/// What the note counts for: the card (the last one looked at is the one taken), its driver and Windows.
static PC: Mutex<String> = Mutex::new(String::new());
/// This run goes by copies for the note's sake.
static COPIES: AtomicBool = AtomicBool::new(false);
/// This run writes the card's memory in place.
static IN_PLACE: AtomicBool = AtomicBool::new(false);
/// Copies are not for this card, whatever the note says.
static NEVER: AtomicBool = AtomicBool::new(false);
/// Looks of this run at which the card did not crawl.
static WENT_WELL: AtomicU32 = AtomicU32::new(0);

fn well_guard_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("XIAOHU_NATIVE_CRAWL_WELL_GUARD").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")))
}

/// `XIAOHU_NATIVE_CRAWL_STRAYED_GUARD=1` treats WDDM-demoted card memory (`super::strayed`) as a full-card stall so copies are not written down (OFF by default).
/// Strayed-memory crawl guard (OreoFR, after ka1qux, GPL-3.0-or-later).
fn strayed_guard_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_CRAWL_STRAYED_GUARD"))
}

/// What the note says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Note {
    Copies,
    /// They were no better.
    NoUse,
}

impl Note {
    fn word(self) -> &'static str {
        match self {
            Note::Copies => "copies",
            Note::NoUse => "no use",
        }
    }

    /// The note in `text`, if it is one for this PC as it is now.
    fn of(text: &str, pc: &str) -> Option<Note> {
        let (word, of) = text.trim_end().split_once(": ")?;
        [Note::Copies, Note::NoUse].into_iter().find(|n| n.word() == word && of == pc)
    }

    /// What is to be written down when the card takes so long for a frame.
    fn then(took: f64, copies: bool, in_place: bool, before: Option<Note>, went_well: u32) -> Option<Note> {
        match () {
            _ if took < CRAWLS || went_well >= WELL => None,
            _ if copies => Some(Note::NoUse),
            _ if in_place && before.is_none() => Some(Note::Copies),
            _ => None,
        }
    }
}

fn read(pc: &str) -> Option<Note> {
    Note::of(&std::fs::read_to_string(FILE.get()?).ok()?, pc)
}

/// The note lies beside the settings. Before the card is chosen.
pub(crate) fn beside(settings: &Path) {
    let _ = FILE.set(settings.with_file_name("card-by-copies.txt"));
}

/// Whether what the processor writes goes to this card by copies because it crawled without. (Who sets the variable decides himself.)
pub(super) fn before(card: &str, driver: &str, nvidia: bool) {
    let never = well_guard_on() && never(nvidia, crate::panels::on_wine());
    NEVER.store(never, Relaxed);
    let pc = format!("{card}, driver {driver}, Windows {}", crate::panels::windows_build().unwrap_or(0));
    let copies = std::env::var_os("XIAOHU_NATIVE_PC_RENDER_GPU_UPLOAD").is_none() && !never && read(&pc) == Some(Note::Copies);
    COPIES.store(copies, Relaxed);
    *PC.lock().unwrap_or_else(PoisonError::into_inner) = pc;
    if copies {
        tracing::info!(
            "PC renderer: this card took far too long to read what the processor wrote into its memory, so that goes there by copies ({}; XIAOHU_NATIVE_PC_RENDER_GPU_UPLOAD=1: not)",
            FILE.get().map_or(String::new(), |f| f.display().to_string())
        );
    }
}

/// Whether copies would lose the card (see the module).
fn never(nvidia: bool, wine: bool) -> bool {
    nvidia && wine
}

pub(super) fn by_copies() -> bool {
    COPIES.load(Relaxed)
}

pub(super) fn chosen(in_place: bool) {
    IN_PLACE.store(in_place, Relaxed);
}

/// Whether far more is on the card than it has room for: that makes for such frames too (14 of 10 GiB, at 3840x2160: one a second), and copies are no
/// help there.
fn is_over([used, room]: [u64; 2]) -> bool {
    used > room + room / 10
}

/// Whether memory is why a frame takes long: far more in use than there is room for, or (with `XIAOHU_NATIVE_CRAWL_STRAYED_GUARD=1`) so much `outside`
/// the card, put there by Windows ([`super::strayed`]), that every read of it goes over the bus.
fn is_memory(used: Option<[u64; 2]>, outside: u64, guard_strayed: bool) -> bool {
    used.is_some_and(is_over) || (guard_strayed && outside >= super::strayed::WORTH_A_WORD)
}

/// The card took so many milliseconds for each of the frames that were looked at.
pub(super) fn took(ms: f64) {
    let Some(file) = FILE.get() else { return };
    let went_well = if ms < CRAWLS { WENT_WELL.fetch_add(1, Relaxed) + 1 } else { WENT_WELL.load(Relaxed) };
    if NEVER.load(Relaxed) {
        return;
    }
    if is_memory(super::card::memory_used(), super::strayed::bytes(), strayed_guard_on()) {
        return;
    }
    let pc = PC.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let seen_well = if well_guard_on() { went_well } else { 0 };
    let Some(note) = Note::then(ms, by_copies(), IN_PLACE.load(Relaxed), read(&pc), seen_well) else { return };
    if std::env::var_os("XIAOHU_NATIVE_PC_RENDER_GPU_UPLOAD").is_some() {
        return;
    }
    if let Err(e) = std::fs::write(file, format!("{}: {pc}\n", note.word())) {
        tracing::warn!("PC renderer: the card crawls ({ms:.0} ms a frame), and the next start does not know: {e}");
        return;
    }
    match note {
        Note::Copies => {
            tracing::warn!("PC renderer: the card crawls ({ms:.0} ms a frame): from the next start on what the processor writes goes to it by copies");
            crate::panels::lasting_notice("Very slow graphics card", "It reads Xiaohu Native's data far too slowly. Restart the game: Xiaohu Native then works another way.");
        }
        Note::NoUse => tracing::warn!("PC renderer: the card crawls ({ms:.0} ms a frame) by copies too: the next start is without them again"),
    }
}

/// Records the copy-staging note when [`super::astray`] detects stray WDDM demotion of GPU upload heaps.
pub(super) fn record_stray_copies(away: u64, free: u64) {
    if NEVER.load(Relaxed) || std::env::var_os("XIAOHU_NATIVE_PC_RENDER_GPU_UPLOAD").is_some() {
        return;
    }
    let Some(file) = FILE.get() else { return };
    let pc = PC.lock().unwrap_or_else(PoisonError::into_inner).clone();
    if pc.is_empty() || read(&pc).is_some() {
        return;
    }
    let (away_mib, free_mib) = (away >> 20, free >> 20);
    if let Err(e) = std::fs::write(file, format!("{}: {pc}\n", Note::Copies.word())) {
        tracing::warn!("PC renderer: Windows keeps {away_mib} MiB outside the card with {free_mib} MiB free, and could not save workaround ({e})");
        return;
    }
    tracing::warn!(
        "PC renderer: Windows keeps {away_mib} MiB of the card's memory outside it with {free_mib} MiB free and frames crawl: the next start copies buffers to the card (XIAOHU_NATIVE_PC_RENDER_GPU_UPLOAD=1 keeps upload heaps)"
    );
    crate::panels::lasting_notice("Graphics memory", "Windows moved the game's memory off the graphics card. Restart the game: it then works around this.");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_tried_once_where_the_card_crawls() {
        let then = |took, copies, in_place, before| Note::then(took, copies, in_place, before, 7);
        // A slow card is none that crawls.
        assert_eq!(then(120.0, false, true, None), None);
        assert_eq!(then(1906.0, false, true, None), Some(Note::Copies));
        // Without Resizable BAR all goes by copies as it is.
        assert_eq!(then(1906.0, false, false, None), None);
        // It is as slow by copies: never again, and not in turns.
        assert_eq!(then(1906.0, true, false, Some(Note::Copies)), Some(Note::NoUse));
        assert_eq!(then(1906.0, false, true, Some(Note::NoUse)), None);
        // They help: the note stays as it is.
        assert_eq!(then(18.5, true, false, Some(Note::Copies)), None);
    }

    #[test]
    fn a_card_that_went_well_for_minutes_is_not_one_that_reads_badly() {
        if std::env::var_os("XIAOHU_NATIVE_CRAWL_WELL_GUARD").is_none() {
            assert!(well_guard_on());
        }
        assert_eq!(Note::then(204.0, false, true, None, 400), None);
        // The menu's looks alone do not hide such a PC (7 of 67 on one).
        assert_eq!(Note::then(190.0, false, true, None, 7), Some(Note::Copies));
    }

    #[test]
    fn nvidias_cards_under_wine_never_go_by_copies_for_a_note() {
        assert!(never(true, true));
        assert!(!never(true, false) && !never(false, true) && !never(false, false));
    }

    #[test]
    fn a_card_that_is_over_full_is_slow_for_that() {
        let mib = |used: u64, room: u64| is_over([used << 20, room << 20]);
        assert!(mib(14091, 10312) && mib(14485, 10342));
        assert!(!mib(6293, 7065) && !mib(7200, 7065) && !mib(0, 0));
    }

    /// A card with room to spare by its own count, of which Windows has moved a part out: copies are no help there either.
    #[test]
    fn a_card_whose_memory_lies_outside_is_slow_for_that() {
        if std::env::var_os("XIAOHU_NATIVE_CRAWL_STRAYED_GUARD").is_none() {
            assert!(!strayed_guard_on());
        }
        let mib = |used: u64, room: u64, outside: u64, on: bool| is_memory(Some([used << 20, room << 20]), outside << 20, on);
        assert!(mib(6200, 7030, 192, true) && mib(6200, 7030, 64, true) && is_memory(None, 192 << 20, true));
        assert!(mib(14091, 10312, 0, true) && mib(14091, 10312, 0, false));
        assert!(!mib(6200, 7030, 0, true) && !mib(6200, 7030, 63, true) && !is_memory(None, 0, true));
        assert!(!mib(6200, 7030, 192, false) && !is_memory(None, 192 << 20, false));
    }

    #[test]
    fn a_note_counts_for_the_pc_it_was_written_on_alone() {
        let pc = "A card: 16, driver 32.0.16.2147, Windows 29728";
        for note in [Note::Copies, Note::NoUse] {
            assert_eq!(Note::of(&format!("{}: {pc}\r\n", note.word()), pc), Some(note));
            assert_eq!(Note::of(&format!("{}: {pc}", note.word()), "A card: 16, driver 32.0.16.2200, Windows 29728"), None);
        }
        for text in ["", "copies", "something: else", "copies: "] {
            assert_eq!(Note::of(text, pc), None, "{text}");
        }
    }
}
