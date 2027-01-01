//! The game's side of the system: what it asked of the console, asked of Windows (docs/PC_SYSTEM.md).
mod absent;
mod access_keys;
mod aim;
mod alone;
mod archives;
mod asked_archives;
pub mod census;
mod classic;
pub(crate) mod comfort;
pub(crate) mod cores;
mod doubles;
pub(crate) mod ending;
pub(crate) mod file_reads;
mod files;
mod heap_check;
mod heap_watch;
mod hot_rpf;
mod icon;
mod imports;
mod layouts;
pub(crate) mod memory;
pub(crate) mod mod_textures;
mod movies;
mod network;
mod packed;
pub(crate) mod pieces;
mod prepared;
pub(crate) mod priority;
pub mod program;
pub(crate) mod ram;
mod reads;
mod reads_waits;
mod saves;
pub(crate) mod screens;
mod services;
mod skip;
mod storage;
mod store;
mod streamed;
mod streams;
mod tasks;
mod textures_ahead;
mod threads;
mod title;
#[cfg(xiaohu_native_profile_train)]
mod training;
pub(crate) mod trim;
mod unpack_cost;
mod user;
pub(crate) mod window;

use std::ffi::{CStr, c_char};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

use windows::Win32::Foundation::{E_INVALIDARG, S_OK};
use windows::core::HRESULT;

pub use alone::alone;
pub(crate) use classic::keep_classic_out;
pub use ending::{after_the_one_before, end};
pub(crate) use ending::{again, before_an_abort, broken, end_here, gone, is_ending, log_beside, lost};
pub(crate) use hot_rpf::{drop_all as drop_hot_rpf, let_go as let_go_of_hot_rpf};
pub(crate) use imports::Ours;
pub(crate) use memory::{Allocate, Free, allocator};
pub use movies::libraries;
pub use prepared::Fill;
pub(crate) use xiaohu_native_core::patience::Patience;
pub(crate) use reads_waits::{frame as reads_frame, line as waits_at_reads};
pub(crate) use saves::{busy as saves_busy, free_on_disk, hold as hold_saves, roomy, settle as saves_settle};
pub(crate) use skip::skip_films;
pub use textures_ahead::run as textures_ahead;
pub(crate) use title::by_a_name_that_fits;
pub(crate) use threads::{ThreadIsFor, hold_render_threads, on_battery, somebody_waits, thread_is_for};
pub use window::Messages;

/// The game as the system knows it.
pub struct Game {
    pub id: u32,
    /// The folder with its files, and the one for what it needs only for a while.
    pub folder: PathBuf,
    pub temporary: PathBuf,
    /// Where textures are kept as they are once unpacked, and how many bytes of them; nothing: they are unpacked each time.
    pub unpacked: Option<(PathBuf, u64)>,
    /// Where textures lie that were prepared in advance (`prepared.rs`), and how much the game lays in there itself; nothing: they are not used.
    pub prepared: Option<(PathBuf, Fill)>,
    /// The same folder, if the game is to write down there which packed pieces its archives have (`archives.rs`); nothing: it does not.
    pub lists: Option<PathBuf>,
    /// The same folder, if the game is to note which `.rpf` archive entries it asks for (`asked_archives.rs`, off by default).
    pub asked_archives: Option<PathBuf>,
    /// The folders for its saves and for what else it keeps, and how much the latter may hold.
    pub saves: PathBuf,
    pub storage: PathBuf,
    pub storage_bytes: u64,
    /// The machine it takes this one for.
    pub model: &'static str,
    /// Where copies of the libraries go that come with the game.
    pub copies: PathBuf,
    /// What else the program asks others for and gets from us: of gamepads and of sound.
    pub answers: Vec<(&'static str, &'static str, usize)>,
    /// Who gets the window's messages for keys and the mouse, and what stops gamepads at the end.
    pub messages: Messages,
    pub stop: fn(),
    /// What the sound has to say in the log every ten seconds.
    pub says: fn() -> String,
    /// How many bytes of the world the game should aim to have in memory; nothing: as many as it wants to.
    pub stream_budget: Option<u64>,
}

static GAME: OnceLock<Game> = OnceLock::new();

/// The machine the game takes this one for (nothing before there is a game).
pub(crate) fn model() -> &'static str {
    GAME.get().map_or("", |game| game.model)
}

/// A window of the game's gets our icon.
pub(crate) fn iconed(window: windows_sys::Win32::Foundation::HWND) {
    icon::dress(window);
}

/// Where the game's program is mapped.
static BASE: AtomicUsize = AtomicUsize::new(0);
fn base() -> usize {
    BASE.load(Relaxed)
}

#[cfg(not(test))]
fn game() -> &'static Game {
    GAME.get().expect("the services are installed with a game")
}
#[cfg(test)]
fn game() -> &'static Game {
    GAME.get_or_init(|| {
        let folder = std::env::temp_dir().join(format!("xiaohu-native-system-{}", std::process::id()));
        Game {
            id: 0x1234_ABCD,
            folder: folder.join("game"),
            temporary: folder.join("temporary"),
            unpacked: None,
            prepared: None,
            lists: None,
            asked_archives: None,
            saves: folder.join("saves"),
            storage: folder.join("storage"),
            storage_bytes: 1000,
            model: "A PC",
            copies: folder.join("copies"),
            answers: Vec::new(),
            messages: |_, _, _, _| None,
            stop: || {},
            says: String::new,
            stream_budget: None,
        }
    })
}

/// Ours in the place of a function of the game's. Another program's hook that was there first (a mod's, an overlay's) goes, for ours needs nothing of
/// what was there; the log says so. `what`: for the log and for an error.
///
/// # Safety
/// As for [`xiaohu_native_loader::take`].
unsafe fn take(what: &str, base: usize, rva: usize, entry: &[u8], ours: usize) -> Result<(), String> {
    // SAFETY: by this function's contract.
    let was = unsafe { xiaohu_native_loader::take(base + rva, entry, ours) }.map_err(|e| format!("{what} at +{rva:x}: {e}"))?;
    if let Some(was) = was {
        tracing::warn!("{what} at +{rva:x}: another program's hook was there first (it began {was:02x?}); ours is in its place, and what a mod did there does not work");
    }
    Ok(())
}

/// What the program asks others for and gets from us.
fn ours(base: usize) -> Vec<Ours> {
    let lists = [
        memory::imports(base),
        files::imports(),
        title::imports(),
        window::imports(),
        ending::imports(),
        threads::imports(),
        network::imports(),
        layouts::imports(),
        crate::render::libraries::imports(),
    ];
    lists.concat()
}

/// What the process asks of Windows for as long as it runs. On its first thread, before there is a window.
pub fn process() {
    threads::process();
}

/// Puts ours in the place of the console's, before any code of the game's runs. On the process's first thread, which the game goes on with.
///
/// # Safety
/// `base` is where the program whose BLAKE3 is `hash` is mapped.
pub unsafe fn install(hash: &str, base: usize, game: Game) -> Result<(), String> {
    if hash != crate::title::BUILD {
        return Err("the system's side is known for one build of the game, and this is another".into());
    }
    let own = program::own().ok_or("this is not the game's own PC program")?;
    BASE.store(base, Relaxed);
    let card_bytes = crate::render::card_memory();
    let asked = streamed::Asked {
        target: game.stream_budget.or_else(|| small_card(crate::render::limit::of(card_bytes))),
        // (What the player says, counts.)
        follows: game.stream_budget.is_none(),
        falls: game.stream_budget.is_none() && crate::render::guards_the_card(),
        small_card: small_card(card_bytes).is_some(),
        awaited: reads::into,
    };
    let store = game.unpacked.as_ref().filter(|_| !file_reads::changed()).and_then(|(folder, bytes)| {
        let store = store::Store::open(folder, *bytes);
        store.inspect_err(|why| tracing::warn!("files: textures are unpacked each time, for {} cannot be used: {why}", folder.display())).ok()
    });
    reads::install(reading_threads(), store)?;
    if !file_reads::changed() {
        hot_rpf::install();
    }
    if let Some((folder, fills)) = game.prepared.clone().filter(|_| !file_reads::changed()) {
        reads::uses_prepared(folder, fills);
    }
    if let Some(folder) = game.lists.as_ref().filter(|_| !file_reads::changed()) {
        archives::begins(folder);
    }
    if let Some(folder) = game.asked_archives.as_ref().filter(|_| !file_reads::changed()) {
        asked_archives::begins(folder);
    }
    let _ = SAYS.set(game.says);
    window::tell(game.messages);
    ending::stops(game.stop);
    ending::install();
    let mut places = imports::places(&own.info, &[ours(base), game.answers.clone()].concat())?;
    places.extend(absent::places(&own.info)?);
    places.extend(movies::places(&own.info, &game.folder, &game.copies, &[memory::imports(base), threads::imports()].concat())?);
    // SAFETY: the build all of these are for, by its hash.
    unsafe {
        window::watched(base);
        files::install(base, &game.folder, &game.temporary, &game.storage)?;
        streams::install(base)?;
        services::install(base, game)?;
        memory::install(base)?;
        heap_check::install(base)?;
        heap_watch::install(base)?;
        streamed::install(base, asked)?;
        crate::render::read_back::install(base)?;
        imports::fill(base, &places)?;
        let empty = imports::empty(base, &own.info);
        if empty.is_empty() { Ok(()) } else { Err(format!("nobody has what the program asks for: {}", empty.join(", "))) }
    }
}

/// How many threads read the game's files: a quarter of what the processor has, for the game wants most of it.
fn reading_threads() -> usize {
    (xiaohu_native_core::processors::usable() / 4).clamp(2, 6)
}

/// How much of the world the game should aim for at first with a card of so many bytes: for one with less than 10 GiB, a third of them.
fn small_card(bytes: u64) -> Option<u64> {
    static LINE: OnceLock<u64> = OnceLock::new();
    let line = *LINE.get_or_init(|| {
        let on = xiaohu_native_core::switch::on("XIAOHU_NATIVE_CARD10_WHOLE");
        if on {
            tracing::info!("streamed memory: a card sold with 10 GB counts as one with room for the console's budgets (XIAOHU_NATIVE_CARD10_WHOLE=1)");
        }
        small_below(on)
    });
    third_of_a_small(bytes, line)
}

/// A card with less than this is a small one. A card sold with 10 GB shows a little less than 10 GiB (an RTX 3080 has 10,053 MiB), so by the plain
/// number it is one, too: its textures begin at a third and give way with a tenth of the card still free. `whole` (`XIAOHU_NATIVE_CARD10_WHOLE=1`, off by
/// itself) draws the line where F1's presets have it (`panels/f1/picture.rs`).
fn small_below(whole: bool) -> u64 {
    if whole { 19 << 29 } else { 10 << 30 }
}

fn third_of_a_small(bytes: u64, line: u64) -> Option<u64> {
    (bytes != 0 && bytes < line).then_some(bytes / 3)
}

/// The engine begins a frame: once a second what it aims to have follows the room on the card, if that has little memory.
pub(crate) fn frame() {
    streamed::follow();
}

/// More memory for what is streamed, where the engine would stop itself for want of it: whether there is some.
pub(crate) fn more_streamed_memory() -> bool {
    streamed::more_room()
}

/// Whether the detail of textures hangs on the room there is on the card, as on one with little memory.
pub(crate) fn budgets_follow() -> bool {
    streamed::budgets_follow()
}

/// How many bytes of textures the engine may have more before it makes none finer; nothing before there is a pool.
pub(crate) fn textures_left() -> Option<u64> {
    streamed::textures_left()
}

/// Mods are wanted at this start, and none of them is there yet.
pub(crate) fn mods_come() {
    file_reads::before_mods();
    storage::come();
}

/// They are in, and nothing of the game has run. `textures`: one of them brings some, and may need a moment more. `ours`: so does Native itself, from a
/// place that one does not know. Then Native brings all of them, for two that change the same file would undo each other's work: the mod finds no way to
/// the game's files. Does nothing without [`mods_come`].
pub(crate) fn mods_are_in(textures: bool, ours: bool) {
    file_reads::look_again();
    if !ours {
        storage::are_in(base(), textures);
    }
}

/// Whether a mod has its hand in the game's texture files (known once the game has opened the first of them).
pub(crate) fn textures_are_a_mods() -> bool {
    storage::taken()
}

/// How long the read has waited for its turn that waits the longest now.
pub(crate) fn reads_wait() -> std::time::Duration {
    reads::longest_now()
}

/// How many pieces of textures were asked for since the start, and how many of them were prepared; nothing: nothing prepared is used.
pub(crate) fn prepared_so_far() -> Option<[u64; 2]> {
    reads::prepared_so_far()
}

/// Whether `XIAOHU_NATIVE_PC_AHEAD_MEASURE=1` is on (off by default).
pub(crate) fn ahead_measure() -> bool {
    reads::ahead_measure()
}

/// How the game's memory stands, for the log; nothing if it is not ours.
pub(crate) fn line() -> Option<String> {
    let trap = heap_check::line().or_else(heap_watch::line).map_or_else(String::new, |trap| format!("; {trap}"));
    (base() != 0).then(|| format!("system: {}{}; {}; {}{trap}", streamed::line(), doubles::line(), reads::line(), memory::line()))
}

static SAYS: OnceLock<fn() -> String> = OnceLock::new();

/// What the rest of the system has to say there.
pub(crate) fn others() -> Option<String> {
    SAYS.get().map(|says| says())
}

/// The caller's place for an answer, if it gave one.
fn put<T>(out: *mut T, value: T) -> HRESULT {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the game's place for a value of this type.
    unsafe { out.write(value) };
    S_OK
}

/// A text with its end into `size` bytes; `used` hears how many it took.
fn put_text(text: &str, size: usize, buffer: *mut u8, used: *mut usize) -> HRESULT {
    const TOO_SMALL: HRESULT = HRESULT(0x8007_007A_u32 as i32);
    if buffer.is_null() || size <= text.len() {
        return TOO_SMALL;
    }
    // SAFETY: the game's room, which holds this.
    unsafe {
        buffer.copy_from_nonoverlapping(text.as_ptr(), text.len());
        buffer.add(text.len()).write(0);
    }
    if !used.is_null() {
        let _ = put(used, text.len() + 1);
    }
    S_OK
}

/// A text of the game's, if it gave one.
fn text(at: *const c_char) -> Option<String> {
    // SAFETY: nothing, or a text with an end.
    (!at.is_null()).then(|| unsafe { CStr::from_ptr(at) }.to_string_lossy().into_owned())
}

/// The number of a registration for something that never happens here.
fn registration() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Relaxed)
}

#[cfg(test)]
mod small_card_tests {
    use super::{small_below, third_of_a_small};

    #[test]
    fn a_card_sold_with_10_gb_is_no_small_one_where_that_is_wanted() {
        // Nobody knows; cards of 6, 8, 10 and 12 GB as Windows shows them.
        let small = |whole| [0u64, 5_991, 7_891, 10_053, 11_943].map(|mib| third_of_a_small(mib << 20, small_below(whole)).is_some());
        assert_eq!(small(false), [false, true, true, true, false], "as it was");
        assert_eq!(small(true), [false, true, true, false, false]);
        assert_eq!(third_of_a_small(7_890 << 20, small_below(true)), Some(2_630 << 20));
    }
}
