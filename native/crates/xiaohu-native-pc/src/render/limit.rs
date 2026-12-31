//! How much of the card's memory the game may take, and what goes beside it when that is not enough (`docs/PC_RENDER.md`, "A limit for the card's
//! memory").
//!
//! Windows says what it gives us of the card. The player may want the game to stay under less ([`set_most`]). And with [`set_beside`] the textures of the
//! files go into ordinary memory where the card would come nearer than a tenth to that: the card reads them there over the bus, which is slow, but
//! what it draws into and its structures for rays keep their places. (Without it Windows chooses what goes, and brings it back late.)
use std::sync::{Mutex, OnceLock, PoisonError};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{D3D12_CPU_PAGE_PROPERTY_NOT_AVAILABLE, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_CUSTOM, D3D12_MEMORY_POOL_L0};

/// Bytes the player lets the game have (0: what Windows gives).
static MOST: AtomicU64 = AtomicU64::new(0);
static BESIDE: AtomicBool = AtomicBool::new(false);
/// So much stays free under the limit at the least.
const FREE: u64 = 512 << 20;
/// So much of the PC's memory, and of what Windows can promise of it, is left to others.
const OTHERS: u64 = 2 << 30;
/// Smaller system-RAM reserve when the automatic VRAM guard spills textures on 16 GB PCs.
const OTHERS_GUARDED: u64 = 768 << 20;

/// Opt-in automatic VRAM spill guard (`XIAOHU_NATIVE_VRAM_GUARD=1`, OFF by default).
const GUARD_SWITCH: &str = "XIAOHU_NATIVE_VRAM_GUARD";
/// Opt-in automatic 1-level texture step-down when VRAM stays over budget (`XIAOHU_NATIVE_AUTO_TEXTURE_STEP=1`, OFF by default).
const STEP_SWITCH: &str = "XIAOHU_NATIVE_AUTO_TEXTURE_STEP";
/// Opt-in calm budget-floor tiers for 4 GB and 6 GB cards (`XIAOHU_NATIVE_VRAM_TIERS=1`, OFF by default).
const TIERS_SWITCH: &str = "XIAOHU_NATIVE_VRAM_TIERS";

/// Calm 4 GB and 6 GB card tiers (disabled under Wine or for 30 s after WDDM demotion).
const FOUR_ROOM: u64 = 3584 << 20;
const FOUR_CARDS: std::ops::RangeInclusive<u64> = 3584 << 20..=4608 << 20;
const FOUR_LEAST: u64 = 3200 << 20;
const SIX_ROOM: u64 = 5632 << 20;
const SIX_CARDS: std::ops::RangeInclusive<u64> = 5888 << 20..=6400 << 20;
const SIX_LEAST: u64 = 5 << 30;
const TIER_AWAY_MS: u64 = 30_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CardTier {
    Other,
    Six,
    Four,
}

fn tiers_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on(TIERS_SWITCH))
}

fn tier_calm(outside: u64, now_ms: u64, until: &AtomicU64) -> bool {
    if outside >= super::strayed::WORTH_A_WORD {
        until.store(now_ms.saturating_add(TIER_AWAY_MS), Relaxed);
        return false;
    }
    now_ms >= until.load(Relaxed)
}

fn active_tier() -> CardTier {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    static WINE: OnceLock<bool> = OnceLock::new();
    static UNTIL: AtomicU64 = AtomicU64::new(0);
    if !tiers_enabled() {
        return CardTier::Other;
    }
    let Some(card) = super::card::get() else { return CardTier::Other };
    let candidate = if SIX_CARDS.contains(&card.memory) {
        CardTier::Six
    } else if FOUR_CARDS.contains(&card.memory) {
        CardTier::Four
    } else {
        return CardTier::Other;
    };
    let now_ms = BEGAN.get_or_init(Instant::now).elapsed().as_millis() as u64;
    if !*WINE.get_or_init(crate::panels::on_wine) && tier_calm(super::strayed::bytes(), now_ms, &UNTIL) {
        candidate
    } else {
        CardTier::Other
    }
}

fn raised_for_tier(bytes: u64, tier: CardTier) -> u64 {
    match tier {
        CardTier::Six if bytes >= SIX_LEAST => bytes.max(SIX_ROOM),
        CardTier::Four if bytes >= FOUR_LEAST => bytes.max(FOUR_ROOM),
        _ => bytes,
    }
}

#[allow(dead_code)]
fn short_margin_for(fg: bool, tier: CardTier) -> u64 {
    match (tier, fg) {
        (CardTier::Four, false) => 384 << 20,
        (CardTier::Four, true) | (CardTier::Six, false) => 512 << 20,
        (CardTier::Six, true) | (CardTier::Other, false) => 768 << 20,
        (CardTier::Other, true) => 1024 << 20,
    }
}

/// Short-memory margin for `room`, taking the active 4 GB / 6 GB calm tier into account when enabled.
pub(super) fn short_margin(room: u64, fg: bool) -> u64 {
    let active = match active_tier() {
        CardTier::Six if (SIX_LEAST..=SIX_ROOM).contains(&room) => CardTier::Six,
        CardTier::Four if (FOUR_LEAST..=FOUR_ROOM).contains(&room) => CardTier::Four,
        _ => CardTier::Other,
    };
    if active == CardTier::Other { super::card::SHORT } else { short_margin_for(fg, active) }
}

static GUARD_ACTIVE: AtomicBool = AtomicBool::new(false);
static STEP_ACTIVE: AtomicBool = AtomicBool::new(false);

const GUARD_NEAR_FULL: u64 = 96 << 20;
const GUARD_TARGET_FREE: u64 = 256 << 20;
const GUARD_RELEASE_FREE: i64 = 576 << 20;
const GUARD_HOLD: Duration = Duration::from_secs(2);

const STEP_OVER_BY: u64 = 64 << 20;
const STEP_OVER_HOLD: Duration = Duration::from_secs(5);
const STEP_RECOVER_FREE: u64 = 1200 << 20;
const STEP_RECOVER_HOLD: Duration = Duration::from_secs(30);

#[derive(Default)]
struct SpillGuard {
    near_since: Option<Instant>,
    active: bool,
}

impl SpillGuard {
    fn update(&mut self, [used, room]: [u64; 2], now: Instant) -> bool {
        if room == 0 {
            return self.active;
        }
        if self.active {
            self.active = left_for(false, [used, room]) < GUARD_RELEASE_FREE;
            self.near_since = None;
        } else if used.saturating_add(GUARD_NEAR_FULL) >= room {
            let since = *self.near_since.get_or_insert(now);
            if now.saturating_duration_since(since) >= GUARD_HOLD {
                self.active = true;
                self.near_since = None;
            }
        } else {
            self.near_since = None;
        }
        self.active
    }
}

#[derive(Default)]
struct MipStepGuard {
    since: Option<Instant>,
    stepped: bool,
}

impl MipStepGuard {
    fn update(&mut self, [used, room]: [u64; 2], now: Instant) -> bool {
        if room == 0 {
            return self.stepped;
        }
        let (should_flip, hold) = if self.stepped {
            (used.saturating_add(STEP_RECOVER_FREE) < room, STEP_RECOVER_HOLD)
        } else {
            (used > room.saturating_add(STEP_OVER_BY), STEP_OVER_HOLD)
        };
        if !should_flip {
            self.since = None;
        } else {
            let since = *self.since.get_or_insert(now);
            if now.saturating_duration_since(since) >= hold {
                self.stepped = !self.stepped;
                self.since = None;
            }
        }
        self.stepped
    }
}

fn guard_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on(GUARD_SWITCH))
}

fn step_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on(STEP_SWITCH))
}

/// Samples current local VRAM `[used, room]` for the automatic spill guard and mip step-down.
pub(super) fn observe(usage: [u64; 2]) {
    let now = Instant::now();
    if guard_enabled() && !BESIDE.load(Relaxed) {
        static STATE: Mutex<SpillGuard> = Mutex::new(SpillGuard { near_since: None, active: false });
        let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
        let active = state.update(usage, now);
        if GUARD_ACTIVE.swap(active, Relaxed) != active {
            tracing::info!(
                "PC renderer: automatic VRAM spill guard {} ({} of {} MiB; {GUARD_SWITCH}=1)",
                if active { "engaged" } else { "released" },
                usage[0] >> 20,
                usage[1] >> 20
            );
        }
    } else if GUARD_ACTIVE.swap(false, Relaxed) {
        tracing::info!("PC renderer: automatic VRAM spill guard yielded to manual setting");
    }

    if step_enabled() {
        static STATE: Mutex<MipStepGuard> = Mutex::new(MipStepGuard { since: None, stepped: false });
        let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
        let stepped = state.update(usage, now);
        if STEP_ACTIVE.swap(stepped, Relaxed) != stepped {
            crate::engine::set_auto_coarser(u32::from(stepped));
            tracing::info!(
                "PC renderer: automatic texture step {} ({} of {} MiB; {STEP_SWITCH}=1)",
                if stepped { "dropped 1 mip level" } else { "restored full requested detail" },
                usage[0] >> 20,
                usage[1] >> 20
            );
        }
    }
}

/// The game is to stay under so many MiB of the card's memory; none: under what Windows gives it. Counts at once.
pub(crate) fn set_most(mib: Option<u64>) {
    let bytes = mib.unwrap_or(0) << 20;
    if MOST.swap(bytes, Relaxed) != bytes {
        tracing::info!("PC renderer: the card's memory: {}", mib.map_or("as much as Windows gives".into(), |mib| format!("{mib} MiB at the most")));
    }
}

/// Textures of the files go into ordinary memory when the card's comes near its limit. Counts at once.
pub(crate) fn set_beside(on: bool) {
    if BESIDE.swap(on, Relaxed) != on {
        tracing::info!("PC renderer: textures go beside the card when its memory comes near the limit: {}", if on { "yes" } else { "no" });
    }
}

pub(crate) fn beside() -> bool {
    BESIDE.load(Relaxed) || GUARD_ACTIVE.load(Relaxed) || super::leave::active()
}

/// The player wants them there, or the older guard does: then those say how much has to go, and not [`super::leave`].
pub(super) fn is_asked_for() -> bool {
    BESIDE.load(Relaxed) || GUARD_ACTIVE.load(Relaxed)
}

/// Whether the player set an explicit video memory limit (`card_budget` / `XIAOHU_NATIVE_CARD_BUDGET_MB`).
pub(crate) fn limited() -> bool {
    MOST.load(Relaxed) != 0
}

/// Of so many bytes that there are, those the game may have.
pub(crate) fn of(bytes: u64) -> u64 {
    let tier = active_tier();
    let whole = raised_for_tier(bytes, tier);
    if whole > bytes {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            let gb = if tier == CardTier::Four { 4 } else { 6 };
            tracing::info!(
                "PC renderer: calm {gb} GB card tier: Windows gives {} MiB, using {} MiB ({TIERS_SWITCH}=1)",
                bytes >> 20,
                whole >> 20
            );
        });
    }
    match MOST.load(Relaxed) {
        0 => whole,
        most => whole.min(most),
    }
}

const SET: &str = "XIAOHU_NATIVE_CARD8_SET";
/// The set is for a card, or a limit of the player's, with less than this.
const SET_BELOW: u64 = 9 << 30;

/// What [`SET`] turns on.
const FOUR: &[&str] = &["XIAOHU_NATIVE_FREE_DEAD_TARGETS", "XIAOHU_NATIVE_FIXED_ROOM_SMALL", "XIAOHU_NATIVE_RAY_NORMALS", "XIAOHU_NATIVE_RAY_LIST_SHORT"];

const ALL: &str = "XIAOHU_NATIVE_CARD_SET";
/// Opt-in 8 GB non-FG package (`XIAOHU_NATIVE_EIGHT_GB_PACK=1`, off by default): activates the zero-loss parts of
/// `CARD_SET` (without `CARD_LINE` unless explicitly requested) together with `FIXED_ROOM_SMALL`, `KEPT_BY_ROOM`,
/// `VRAM_HEADROOM`, and `VRAM_PRESSURE` on NVIDIA cards (or `XIAOHU_NATIVE_CARD_BUDGET_MB` caps) under 9 GiB even
/// when frame generation is off.
pub(crate) const EIGHT_GB_PACK: &str = "XIAOHU_NATIVE_EIGHT_GB_PACK";
/// Cards sold with 10 and 12 GB show less than this, one of 16 more.
const ALL_BELOW: u64 = 25 << 29;
/// What [`ALL`] turns on with less than 9 GiB. None of it but the last is seen: the first three take less from the start, the next two let old targets go before a
/// texture loses detail, and Windows is asked to take from other programs first.
const EIGHT: &[&str] = &[
    "XIAOHU_NATIVE_FIXED_ROOM_SMALL",
    "XIAOHU_NATIVE_RAY_NORMALS",
    "XIAOHU_NATIVE_RAY_LIST_SHORT",
    "XIAOHU_NATIVE_FREE_DEAD_TARGETS",
    "XIAOHU_NATIVE_DEAD_BY_PAGES",
    "XIAOHU_NATIVE_FG_SPARE_BACK",
    "XIAOHU_NATIVE_VRAM_RESERVE",
    // (The one that can be seen, and it acts last: only once Windows has moved something out, far textures can be a step coarser.)
    "XIAOHU_NATIVE_CARD_LINE",
];
/// The same from 9 GiB on, up to a card of 12 GB. (Such a card has all the textures of the console, and there it is old targets and corners that are many.)
const TWELVE: &[&str] = &[
    "XIAOHU_NATIVE_RAY_NORMALS",
    "XIAOHU_NATIVE_RAY_LIST_SHORT",
    "XIAOHU_NATIVE_FREE_DEAD_TARGETS",
    "XIAOHU_NATIVE_DEAD_BY_PAGES",
    "XIAOHU_NATIVE_FG_SPARE_BACK",
    "XIAOHU_NATIVE_VRAM_RESERVE",
];

/// Whether the part with this switch is on: as its own switch says; without a word of its own, where a set it belongs to is on.
pub(super) fn in_set(switch: &str) -> bool {
    decided(std::env::var_os(switch).is_some().then(|| xiaohu_native_core::switch::on(switch)), || all().contains(&switch) || FOUR.contains(&switch) && set())
}

const MODE: &str = "XIAOHU_NATIVE_EIGHT_GB_MODE";
/// What [`MODE`] asks for: the set by the size of the card, on every maker's, and that Windows is told which textures matter least. The textures do not move into new
/// memory by themselves then ([`super::strayed`], `comes_back`), and so the set's `CARD_LINE` is left out ([`super::line`]).
/// (Not that textures leave by our own hand, [`super::leave`], nor that new structures for rays wait, `XIAOHU_NATIVE_RAYS_WAIT`: neither has done anything in a
/// run yet.)
const MODE_PARTS: [&str; 2] = [ALL, super::files_heat::SWITCH];

/// `XIAOHU_NATIVE_EIGHT_GB_MODE=1`, the row "8 GB mode" of F1 (off by itself, from the next start on): [`MODE_PARTS`] together. Nobody has measured yet what it
/// brings. (Nothing is kept of the answer: somebody may ask before the menu's file has said the word.)
pub(super) fn mode() -> bool {
    static SAID: std::sync::Once = std::sync::Once::new();
    let on = xiaohu_native_core::switch::on(MODE);
    if on {
        SAID.call_once(|| tracing::info!("PC renderer: the mode for cards that run full asks for {} ({MODE}=1; a word of their own goes before it)", MODE_PARTS.map(|name| name.trim_start_matches("XIAOHU_NATIVE_")).join(", ")));
    }
    on
}

/// What the switch itself says, if it says anything.
fn own_word(switch: &str) -> Option<bool> {
    std::env::var_os(switch).is_some_and(|v| !v.is_empty()).then(|| xiaohu_native_core::switch::on(switch))
}

fn asked(own: Option<bool>, switch: &str, mode: bool) -> bool {
    decided(own, || mode && MODE_PARTS.contains(&switch))
}

/// Whether the part with this switch is on: as its own switch says; without a word of its own, where [`MODE`] asks for it.
pub(super) fn by_mode(switch: &str) -> bool {
    asked(own_word(switch), switch, mode())
}

/// The parts for a card, or a limit, of so many bytes (0: nobody knows).
fn parts_for(bytes: u64) -> &'static [&'static str] {
    match bytes {
        0 => &[],
        _ if is_for(bytes) => EIGHT,
        _ if bytes < ALL_BELOW => TWELVE,
        _ => &[],
    }
}

/// Whether `XIAOHU_NATIVE_EIGHT_GB_PACK=1` applies to a card of `maker` and effective `bytes` (< 9 GiB on NVIDIA, regardless of FG).
pub(crate) fn eight_gb_pack_for(maker: Option<u32>, bytes: u64) -> bool {
    maker == Some(0x10de) && is_for(bytes)
}

/// What the player says about `XIAOHU_NATIVE_EIGHT_GB_PACK`, if anything.
pub(crate) fn eight_gb_pack_word() -> Option<bool> {
    own_word(EIGHT_GB_PACK)
}

/// Whether `XIAOHU_NATIVE_EIGHT_GB_PACK=1` is requested by the environment.
pub(crate) fn eight_gb_pack_wanted() -> bool {
    xiaohu_native_core::switch::on(EIGHT_GB_PACK)
}

/// `XIAOHU_NATIVE_CARD_SET=1`: one word for all that gives memory of a card of 6 to 12 GB back and is meant not to be seen,
/// by the size of the card or of the player's limit. By itself on an NVIDIA card with less than 9 GiB where the
/// start asks for generated pictures ([`by_itself`]; `=0`: nowhere). The own switch of each part goes before it, so one can be left out (`docs/PC_RENDER.md`, "A full card").
fn all() -> &'static [&'static str] {
    static PARTS: OnceLock<&'static [&'static str]> = OnceLock::new();
    *PARTS.get_or_init(|| {
        let bytes = there_is();
        let said = own_word(ALL);
        let by_mode = said.is_none() && by_mode(ALL);
        let maker = super::first_card().map(|(maker, _)| maker);
        let by_pack = said.is_none() && eight_gb_pack_wanted() && eight_gb_pack_for(maker, bytes);
        let generates = super::generate::is_on();
        if !said.unwrap_or_else(|| by_mode || by_pack || by_itself(maker, bytes, generates)) {
            if said.is_none() && is_for(bytes) {
                tracing::info!("PC renderer: {ALL} is off by itself on {} MiB: it is for NVIDIA's cards, and where frame generation is asked for at the start (asked for: {generates})", bytes >> 20);
            }
            return &[];
        }
        let parts = if by_pack { &EIGHT[..EIGHT.len() - 1] } else { parts_for(bytes) };
        let names: Vec<&str> = parts.iter().map(|name| name.trim_start_matches("XIAOHU_NATIVE_")).collect();
        let what = if names.is_empty() { "nothing, it is for cards of 6 to 12 GB".into() } else { names.join(", ") };
        let why = match (said.is_some(), by_mode, by_pack) {
            (true, _, _) => "=1",
            (_, true, _) => ", which the mode for cards that run full asks for (=0: not),",
            (_, _, true) => ", enabled by XIAOHU_NATIVE_EIGHT_GB_PACK=1 without CARD_LINE (even with FG off),",
            _ => " by itself, as frame generation is asked for (=0: not),",
        };
        tracing::info!("PC renderer: {ALL}{why} on {} MiB turns on: {what}", bytes >> 20);
        parts
    })
}

/// Whether the set is on without a word of the player's: held to 8 GB, an RTX 4070 with DLSS 2x lost its made pictures for half of ten minutes without it,
/// because the card was full, and never with it: 63 shown frames a second against 80, though 44 real ones against 40 (30 Dec 2026). So without
/// generated pictures it stays off. Nobody has tried it on other makers' cards, nor what it brings a card of 10 or 12 GB.
fn by_itself(maker: Option<u32>, bytes: u64, generates: bool) -> bool {
    maker == Some(0x10de) && is_for(bytes) && generates
}

/// The bytes of the card, or of the player's limit. (The first parts are asked for before the renderer has its card.)
fn there_is() -> u64 {
    of(match super::card_memory() {
        0 => super::card_memory_to_be(),
        bytes => bytes,
    })
}

fn decided(own: Option<bool>, set: impl FnOnce() -> bool) -> bool {
    own.unwrap_or_else(set)
}

/// `XIAOHU_NATIVE_CARD8_SET=1` (off until runs have shown it): what gives memory of a card of 8 GB back and is meant to take nothing from the picture, all
/// together. Old targets go ([`super::textures`]), the rooms set aside for good are small ([`super::space`]), and rays keep normals in place of corners and,
/// where they are off, no long list ([`super::rays`]).
fn set() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if !xiaohu_native_core::switch::on(SET) {
            return false;
        }
        let bytes = there_is();
        let on = is_for(bytes);
        let why = if on { "" } else { ": it is for less than 9 GiB" };
        tracing::info!("PC renderer: the set for small cards is {} ({SET}, {} MiB){why}", if on { "on" } else { "off" }, bytes >> 20);
        on
    })
}

fn is_for(bytes: u64) -> bool {
    bytes != 0 && bytes < SET_BELOW
}

fn left_for(manual: bool, [used, room]: [u64; 2]) -> i64 {
    let line = if manual {
        room.saturating_sub((room / 10).max(FREE))
    } else {
        room.saturating_sub(GUARD_TARGET_FREE)
    };
    line as i64 - used as i64
}

/// What is left until textures go beside the card (below nought: what is over), with `used` bytes of a limit of `room`.
pub(super) fn left([used, room]: [u64; 2]) -> i64 {
    left_for(BESIDE.load(Relaxed) || !GUARD_ACTIVE.load(Relaxed), [used, room])
}

/// Memory of the PC's own that only the card uses.
pub(super) fn ordinary() -> D3D12_HEAP_PROPERTIES {
    D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_CUSTOM,
        CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_NOT_AVAILABLE,
        MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
        ..Default::default()
    }
}

/// Whether the PC has so many bytes of its memory for the card, with enough left for everybody else.
pub(super) fn ordinary_has(bytes: u64) -> bool {
    // (What leaves the card by our own hand, [`super::leave`], leaves others as much as what the player sends there.)
    let reserve = if BESIDE.load(Relaxed) || !GUARD_ACTIVE.load(Relaxed) { OTHERS } else { OTHERS_GUARDED };
    crate::system::ram::now().is_some_and(|ram| stays_free([ram.free, ram.promise], bytes, reserve))
}

/// Whether `reserve` bytes are still there for others, free and to be promised, when `bytes` are taken.
fn stays_free([free, promise]: [u64; 2], bytes: u64, reserve: u64) -> bool {
    free.min(promise) >= bytes.saturating_add(reserve)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mode_asks_for_two_and_a_word_of_their_own_goes_before_it() {
        assert_eq!(MODE_PARTS, ["XIAOHU_NATIVE_CARD_SET", "XIAOHU_NATIVE_TEXTURE_HEAT"]);
        for part in MODE_PARTS {
            assert!(asked(None, part, true) && !asked(None, part, false), "{part}");
            assert!(!asked(Some(false), part, true) && asked(Some(true), part, false), "{part}: its own word goes first");
        }
        // For nothing else: not for what has not run yet, nor for the textures' move into new memory.
        for other in ["XIAOHU_NATIVE_TEXTURES_LEAVE", "XIAOHU_NATIVE_RAYS_WAIT", "XIAOHU_NATIVE_FETCH_BACK", "XIAOHU_NATIVE_VRAM_GUARD", "XIAOHU_NATIVE_AUTO_TEXTURE_STEP", MODE] {
            assert!(!asked(None, other, true), "{other}");
        }
        // The set goes by the size of the card, so cards of 8, 10 and 12 GB have one, and one of 16 has none.
        assert_eq!([7_891, 10_053, 12_086, 16_376].map(|mib: u64| parts_for(mib << 20).is_empty()), [false, false, false, true]);
        if [MODE, "XIAOHU_NATIVE_TEXTURE_HEAT"].iter().all(|name| std::env::var_os(name).is_none()) {
            assert!(!mode() && !by_mode("XIAOHU_NATIVE_TEXTURE_HEAT"), "nobody asked for it");
        }
    }

    #[test]
    fn two_gigabytes_of_the_pcs_memory_stay_free() {
        const MIB: u64 = 1 << 20;
        assert_eq!(OTHERS, 2_048 * MIB);
        let one = |free: u64, promise: u64| stays_free([free * MIB, promise * MIB], 32 * MIB, OTHERS);
        assert!(one(2_080, 40_000) && !one(2_079, 40_000) && !one(1_200, 40_000));
        // Free alone is not enough where Windows can promise no more.
        assert!(!one(8_000, 2_000) && !one(0, 0));
    }

    #[test]
    fn a_tenth_stays_free_and_half_a_gigabyte_at_the_least() {
        const GIB: u64 = 1 << 30;
        assert_eq!(left([4 * GIB, 10 * GIB]), 5 * GIB as i64);
        assert_eq!(left([4 * GIB, 4 * GIB]), -(FREE as i64));
        assert_eq!(left([GIB, 0]), -(GIB as i64));
    }

    #[test]
    fn the_set_is_for_small_cards_and_a_parts_own_switch_goes_before_it() {
        // An RTX 5060 Ti of 8 GB, the limit of 8 GB on a larger card, a card of 6; one of 10, one of 12, and nobody knows.
        assert_eq!([7_891, 8_192, 6_141, 10_053, 11_995, 0].map(|mib: u64| is_for(mib << 20)), [true, true, true, false, false, false]);
        assert!(!decided(Some(false), || true) && decided(Some(true), || false) && decided(None, || true) && !decided(None, || false));
        if std::env::var_os(SET).is_none() {
            assert!(!set() && !in_set("XIAOHU_NATIVE_TEST_NOBODY_SETS_THIS"), "nobody asked for it");
        }
    }

    #[test]
    fn one_word_picks_the_parts_by_the_size_of_the_card() {
        // Cards of 6, 8, 10 and 12 GB (an RTX 4070, an RTX 3080 Ti), the limits of 8 and 12 GB on a larger one; one of 16, and nobody knows.
        let sizes = [6_141, 7_891, 10_053, 11_995, 12_086, 8_192, 12_288, 16_376, 0];
        let many = sizes.map(|mib: u64| parts_for(mib << 20).len());
        assert_eq!(many, [EIGHT.len(), EIGHT.len(), TWELVE.len(), TWELVE.len(), TWELVE.len(), EIGHT.len(), TWELVE.len(), 0, 0]);
        // The larger card's are all among the smaller one's, and so is the older set.
        assert!(TWELVE.iter().chain(FOUR).all(|part| EIGHT.contains(part)));
        // By itself on small ones of NVIDIA's alone.
        assert_eq!([(Some(0x10de), 7_891), (Some(0x10de), 6_141), (Some(0x10de), 10_053), (Some(0x1002), 8_176), (None, 7_891), (Some(0x10de), 0)].map(|(maker, mib): (Option<u32>, u64)| by_itself(maker, mib << 20, true)), [true, true, false, false, false, false]);
        assert!(!by_itself(Some(0x10de), 7_891 << 20, false), "without generated pictures it only costs");
    }

    #[test]
    fn vram_guard_and_mip_step_apply_hysteresis() {
        const MIB: u64 = 1 << 20;
        let t0 = Instant::now();
        let room = 7200 * MIB;

        let mut spill = SpillGuard::default();
        assert!(!spill.update([7150 * MIB, room], t0));
        assert!(!spill.update([7150 * MIB, room], t0 + Duration::from_secs(1)));
        assert!(spill.update([7150 * MIB, room], t0 + Duration::from_secs(2)));
        assert!(spill.update([6800 * MIB, room], t0 + Duration::from_secs(3)));
        assert!(!spill.update([6300 * MIB, room], t0 + Duration::from_secs(4)));

        let mut mip = MipStepGuard::default();
        assert!(!mip.update([7300 * MIB, room], t0));
        assert!(!mip.update([7300 * MIB, room], t0 + Duration::from_secs(4)));
        assert!(mip.update([7300 * MIB, room], t0 + Duration::from_secs(5)));
        assert!(mip.update([5900 * MIB, room], t0 + Duration::from_secs(10)));
        assert!(mip.update([5900 * MIB, room], t0 + Duration::from_secs(39)));
        assert!(!mip.update([5900 * MIB, room], t0 + Duration::from_secs(40)));
    }

    #[test]
    fn four_and_six_gb_calm_tiers_raise_budget_and_yield_on_demotion() {
        const MIB: u64 = 1 << 20;
        if std::env::var_os(TIERS_SWITCH).is_none() {
            assert!(!tiers_enabled());
        }
        assert_eq!(raised_for_tier(3300 * MIB, CardTier::Four), FOUR_ROOM);
        assert_eq!(raised_for_tier(3000 * MIB, CardTier::Four), 3000 * MIB);
        assert_eq!(raised_for_tier(5152 * MIB, CardTier::Six), SIX_ROOM);
        assert_eq!(raised_for_tier(4800 * MIB, CardTier::Six), 4800 * MIB);
        assert_eq!(raised_for_tier(5152 * MIB, CardTier::Other), 5152 * MIB);
        assert_eq!(short_margin_for(false, CardTier::Four), 384 * MIB);
        assert_eq!(short_margin_for(true, CardTier::Four), 512 * MIB);
        assert_eq!(short_margin_for(false, CardTier::Six), 512 * MIB);
        assert_eq!(short_margin_for(true, CardTier::Six), 768 * MIB);

        let until = AtomicU64::new(0);
        assert!(tier_calm(0, 1_000, &until));
        assert!(!tier_calm(super::super::strayed::WORTH_A_WORD, 1_000, &until));
        assert!(!tier_calm(0, 30_999, &until));
        assert!(tier_calm(0, 31_000, &until));
    }

    #[test]
    fn eight_gb_pack_switch_is_off_by_default_and_matches_under_9gib_nvidia_without_fg() {
        if std::env::var_os(EIGHT_GB_PACK).is_none() {
            assert!(!eight_gb_pack_wanted());
        }
        // Applies to 6 GB / 8 GB / 8192 MiB capped NVIDIA cards regardless of FG; stays off on 10/12 GB or AMD.
        assert!(eight_gb_pack_for(Some(0x10de), 8_192 << 20));
        assert!(eight_gb_pack_for(Some(0x10de), 7_891 << 20));
        assert!(eight_gb_pack_for(Some(0x10de), 6_141 << 20));
        assert!(!eight_gb_pack_for(Some(0x10de), 10_053 << 20));
        assert!(!eight_gb_pack_for(Some(0x10de), 12_288 << 20));
        assert!(!eight_gb_pack_for(Some(0x1002), 8_192 << 20));
        assert!(!eight_gb_pack_for(None, 8_192 << 20));
        // Zero-loss slice omits only CARD_LINE.
        assert_eq!(EIGHT.last(), Some(&"XIAOHU_NATIVE_CARD_LINE"));
        assert!(!EIGHT[..EIGHT.len() - 1].contains(&"XIAOHU_NATIVE_CARD_LINE"));
    }
}
